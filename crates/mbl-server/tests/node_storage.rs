//! A real `mbl-node` shares a folder: its files appear as an MBL library, play directly
//! (relayed) and through HLS transcoding, and disappear when removed or when the node is revoked.
#![allow(clippy::unwrap_used)]
mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use mbl_core::{Actor, LibraryKind, NodeId, UserId};
use mbl_node::Unreadable;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn make_clip(path: &std::path::Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let status = tokio::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=160x90:r=24:d=8"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=8"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "24", "-c:a", "aac"])
        .arg(path)
        .status()
        .await
        .unwrap();
    assert!(status.success());
}

/// A server on a real port, a paired node with its file server running, and the admin's token.
struct Pair {
    app: TestApp,
    db: mbl_db::Db,
    services: mbl_service::Services,
    admin: String,
    config: mbl_node::NodeConfigFile,
    files: tokio::task::JoinHandle<()>,
    unreadable: Unreadable,
}

impl Pair {
    async fn new(share: impl FnOnce(&mut mbl_node::NodeConfigFile)) -> Self {
        let (app, db, services) = TestApp::new_with_services().await;
        let admin = app.setup_admin().await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let node = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server_url = format!("http://{}", server.local_addr().unwrap());
        let service = app.router.clone().into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(server, service).await });
        let paired = pair(&app, &admin, &node, None).await;
        let mut config = mbl_node::NodeConfigFile {
            server_url,
            node_id: NodeId(paired["nodeId"].as_i64().unwrap()),
            auth_token: paired["authToken"].as_str().unwrap().to_owned(),
            name: "test node".into(),
            base_url: node,
            stream_secret: paired["streamSecret"].as_str().map(str::to_owned),
            listen: None,
            libraries: Vec::new(),
            last_library_id: 0,
            transcoding: None,
        };
        share(&mut config);
        let router = mbl_node::file_router(&config).unwrap();
        let files = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let unreadable = Unreadable::default();
        Self { app, db, services, admin, config, files, unreadable }
    }

    async fn sync(&mut self) -> usize {
        let tools = mbl_probe::FfTools::locate_ffprobe("").await.unwrap();
        mbl_node::sync_once(&self.config, &tools, &reqwest::Client::new(), &mut self.unreadable)
            .await
            .unwrap()
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.db.read).await.unwrap()
    }

    async fn missing(&self) -> i64 {
        self.count("SELECT COUNT(*) FROM media_parts WHERE missing_since IS NOT NULL").await
    }

    async fn node(&self) -> serde_json::Value {
        self.app.call(Method::GET, "/api/v1/nodes", Some(&self.admin), None).await.body[0].clone()
    }
}

async fn pair(
    app: &TestApp,
    admin: &str,
    base_url: &str,
    previous: Option<&str>,
) -> serde_json::Value {
    let code = app.call(Method::POST, "/api/v1/nodes/pairing-code", Some(admin), None).await;
    let mut request = json!({
        "pairingCode": code.body["code"],
        "name": "test node",
        "baseUrl": "ftp://10.0.0.2",
        "previousToken": previous,
        "capabilities": {"supportedVideoEncoders": [], "supportsHardwareTranscode": false}
    });
    // A wrong address does not use up the code.
    let wrong = app.call(Method::POST, "/api/v1/nodes/pair", None, Some(request.clone())).await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", wrong.body);
    request["baseUrl"] = base_url.into();
    let paired = app.call(Method::POST, "/api/v1/nodes/pair", None, Some(request)).await;
    assert_eq!(paired.status, StatusCode::OK, "{}", paired.body);
    paired.body
}

#[tokio::test]
async fn a_drive_that_is_not_connected_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let share = dir.path().join("share");
    make_clip(&share.join("Heat (1995)/Heat (1995).mp4")).await;
    make_clip(&share.join("Up (2009)/Up (2009).mp4")).await;
    std::fs::write(share.join("broken.mp4"), b"not a film").unwrap();
    let mut pair = Pair::new(|c| {
        c.add_library("Movies", LibraryKind::Movie, &share).unwrap();
    })
    .await;
    assert_eq!(pair.sync().await, 2);
    assert_eq!(pair.sync().await, 0);
    let node = pair.node().await;
    assert_eq!(node["status"], "online", "{node}");
    assert!(node["capabilities"]["storageTotalBytes"].as_u64().unwrap() > 0, "{node}");
    assert_eq!(node["capabilities"]["version"], env!("CARGO_PKG_VERSION"));

    // Gone, then there but empty (a mount point without its disk): both keep the films.
    let away = dir.path().join("away");
    std::fs::rename(&share, &away).unwrap();
    pair.sync().await;
    assert_eq!(pair.missing().await, 0);
    let libraries = format!("/api/v1/nodes/{}/libraries", pair.config.node_id.0);
    let told = pair.app.call(Method::GET, &libraries, Some(&pair.admin), None).await.body;
    assert_eq!(told[0]["unavailable"], true, "{told}");
    assert_eq!(told[0]["itemCount"], 3, "{told}");
    std::fs::create_dir(&share).unwrap();
    pair.sync().await;
    assert_eq!(pair.missing().await, 0);

    // One film really removed is marked missing.
    std::fs::remove_dir(&share).unwrap();
    std::fs::rename(&away, &share).unwrap();
    std::fs::remove_dir_all(share.join("Up (2009)")).unwrap();
    pair.sync().await;
    assert_eq!(pair.missing().await, 1);

    // Nothing shared any more, also when it was the last folder.
    assert!(pair.config.remove_library(1));
    pair.sync().await;
    assert_eq!(pair.missing().await, 2);

    // A new folder does not end up in the old library.
    pair.config.add_library("Clips", LibraryKind::HomeVideo, &share).unwrap();
    pair.sync().await;
    assert_eq!(pair.count("SELECT COUNT(*) FROM libraries").await, 2);
}

#[tokio::test]
async fn a_node_paired_again_keeps_its_libraries_and_one_that_is_off_says_so() {
    let share = tempfile::tempdir().unwrap();
    make_clip(&share.path().join("Heat (1995)/Heat (1995).mp4")).await;
    let mut node = Pair::new(|c| {
        c.add_library("Movies", LibraryKind::Movie, share.path()).unwrap();
    })
    .await;
    assert_eq!(node.sync().await, 1);
    let old = node.config.auth_token.clone();
    let again = pair(&node.app, &node.admin, &node.config.base_url, Some(&old)).await;
    assert_eq!(again["nodeId"], node.config.node_id.0);
    assert_ne!(again["authToken"], old.as_str());
    node.config.auth_token = again["authToken"].as_str().unwrap().to_owned();
    assert_eq!(node.sync().await, 0);
    assert_eq!(node.count("SELECT COUNT(*) FROM libraries").await, 1);

    // The file server still has the old key: refused, and the message says what to do.
    let item = node.count("SELECT item_id FROM media_versions").await;
    let part = node.count("SELECT id FROM media_parts").await;
    let play = json!({"itemId": item, "waitForReady": true, "maxBitrate": 300000});
    let direct = format!("/api/v1/stream/direct/{part}");
    for (words, status) in [("pair it again", "online"), ("does not answer", "unreachable")] {
        let play =
            node.app.call(Method::POST, "/api/v1/playback", Some(&node.admin), Some(play.clone()));
        let play = play.await;
        let file = node.app.call(Method::GET, &direct, Some(&node.admin), None).await;
        for answer in [play, file] {
            assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE, "{}", answer.body);
            let text = answer.body.to_string();
            assert!(text.contains(words) && text.contains("test node"), "{text}");
            assert!(!text.contains("sig=") && !text.contains("127.0.0.1"), "{text}");
        }
        assert_eq!(node.node().await["status"], status);
        node.files.abort();
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    sqlx::query("UPDATE remote_nodes SET last_seen_at = 1").execute(&node.db.write).await.unwrap();
    assert_eq!(node.node().await["status"], "offline");
}

/// Install, start, press Add in MBL, choose a folder: no terminal.
#[tokio::test]
async fn a_waiting_node_is_added_and_given_folders_from_mbl() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let actor = Actor::admin(UserId(1));
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_port = server.local_addr().unwrap().port();
    let service = app.router.clone().into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(server, service).await });

    let dir = tempfile::tempdir().unwrap();
    let films = dir.path().join("films");
    make_clip(&films.join("Heat (1995)/Heat (1995).mp4")).await;
    let config = dir.path().join("node.json");
    // Free for both: Windows keeps ranges of UDP ports to itself that are open for TCP.
    let free = std::iter::repeat_with(|| {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap()
    })
    .take(1000)
    .find(|port| std::net::UdpSocket::bind(port).is_ok())
    .unwrap();
    let stop = tokio_util::sync::CancellationToken::new();
    let node = tokio::spawn({
        let (config, stop) = (config.clone(), stop.clone());
        async move {
            let tools = mbl_probe::FfTools::locate_ffprobe("").await.unwrap();
            let often = std::time::Duration::from_secs(1);
            mbl_node::run(&config, tools, often, free, stop).await
        }
    });
    let http = reqwest::Client::new();
    let page = format!("http://{free}/");
    for _ in 0..50 {
        if http.get(&page).send().await.is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(http.get(&page).send().await.unwrap().text().await.unwrap().contains("ready"));

    // It answers a server that searches, and refuses a web page that got a name to point at it.
    let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    udp.send_to(mbl_core::NODE_QUESTION, free).await.unwrap();
    let mut answer = [0u8; 512];
    let wait = std::time::Duration::from_secs(5);
    let (size, _) = tokio::time::timeout(wait, udp.recv_from(&mut answer)).await.unwrap().unwrap();
    let found: mbl_core::FoundNode = serde_json::from_slice(&answer[..size]).unwrap();
    assert_eq!(found.port, free.port());
    let invitation = json!({"pairingCode": "N-AAAA-AAAA", "serverPort": server_port});
    let invite = |host: &'static str| {
        http.post(format!("{page}pair")).header("host", host).json(&invitation).send()
    };
    assert_eq!(invite("evil.example:8430").await.unwrap().status(), 403);
    // A code the server does not know: the node goes on waiting.
    assert_eq!(invite("127.0.0.1:1").await.unwrap().status(), 502);

    let nodes = &services.nodes;
    let added = nodes.add_waiting(&actor, &free.to_string(), server_port).await.unwrap();
    assert_eq!(added.base_url, format!("http://{free}"));
    assert_eq!(added.status, "online");
    let twice = nodes.add_waiting(&actor, &free.to_string(), server_port).await.unwrap_err();
    assert!(twice.to_string().contains("belongs to a server"), "{twice}");

    // Folders, through the web app's routes.
    let base = format!("/api/v1/nodes/{}", added.id.0);
    let drives = app.call(Method::GET, &format!("{base}/browse"), Some(&admin), None).await;
    assert!(!drives.body["entries"].as_array().unwrap().is_empty(), "{}", drives.body);
    let listing = nodes
        .browse(&actor, added.id, Some(dir.path().to_str().unwrap().to_owned()))
        .await
        .unwrap();
    assert_eq!(listing.entries.len(), 1, "{listing:?}");
    let own = mbl_db::repo::libraries::LibrariesRepo::new(db.clone());
    let root = dir.path().join("server");
    std::fs::create_dir(&root).unwrap();
    let library = own
        .insert("Mine", LibraryKind::Movie, &[root.to_str().unwrap().to_owned()], 1)
        .await
        .unwrap();
    let share = json!({"name": "Films", "kind": "show", "path": listing.entries[0].path,
                       "libraryId": library});
    let shares = format!("{base}/libraries");
    let shared = app.call(Method::POST, &shares, Some(&admin), Some(share.clone())).await;
    assert_eq!(shared.status, StatusCode::NO_CONTENT, "{}", shared.body);
    let again = app.call(Method::POST, &shares, Some(&admin), Some(share)).await;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(again.body.to_string().contains("overlaps"), "{}", again.body);
    let count = |sql: &'static str| {
        let db = db.clone();
        async move {
            for _ in 0..100 {
                let n: i64 = sqlx::query_scalar(sql).fetch_one(&db.read).await.unwrap();
                if n == 1 {
                    return true;
                }
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            }
            false
        }
    };
    assert!(count("SELECT COUNT(*) FROM media_parts WHERE missing_since IS NULL").await);
    // In the library that was chosen, and a scan of that one leaves the node's files alone.
    assert!(count("SELECT COUNT(*) FROM libraries").await);
    let tools = mbl_probe::FfTools::locate_ffprobe("").await.unwrap();
    let scanner = mbl_scanner::Scanner::new(
        db.clone(),
        Some(tools),
        mbl_core::events::EventBus::default(),
        None,
        1,
    );
    scanner.scan(library, &tokio_util::sync::CancellationToken::new(), |_| {}).await.unwrap();
    assert!(count("SELECT COUNT(*) FROM media_parts WHERE missing_since IS NULL").await);
    // What the node began to send before the folder was removed does not bring it back.
    let late: mbl_core::NodeCatalogSyncRequest = serde_json::from_value(json!({"libraries": [
        {"remoteLibraryId": 1, "name": "Films", "kind": "movie", "itemCount": 0, "files": []}
    ]}))
    .unwrap();
    let gone = app.call(Method::DELETE, &format!("{shares}/1"), Some(&admin), None).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    nodes.sync_catalog(added.id, late).await.unwrap();
    let names: Vec<String> =
        sqlx::query_scalar("SELECT name FROM libraries").fetch_all(&db.read).await.unwrap();
    assert_eq!(names, ["Mine"]);
    let left: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM media_items").fetch_one(&db.read).await.unwrap();
    assert_eq!(left, 0);

    // The same computer converts video too, with one press, and stops again.
    let transcoding = format!("{base}/transcoding");
    let turn = |enabled: bool| {
        app.call(Method::PUT, &transcoding, Some(&admin), Some(json!({"enabled": enabled})))
    };
    let on = turn(true).await;
    assert_eq!(on.status, StatusCode::NO_CONTENT, "{}", on.body);
    let worker = services.workers.list_workers(&actor).await.unwrap().remove(0);
    let named = nodes.get_node(&actor, added.id).await.unwrap().capabilities.worker_id;
    assert_eq!(named, Some(worker.id));
    // A sync that began before it was turned on does not undo that.
    let report = mbl_node::capabilities(&[]);
    mbl_db::repo::nodes::set_node_capabilities(&db, added.id, &report).await.unwrap();
    let named = nodes.get_node(&actor, added.id).await.unwrap().capabilities.worker_id;
    assert_eq!(named, Some(worker.id));
    // Turned on again: a new worker instead of the old one, not two.
    assert_eq!(turn(true).await.status, StatusCode::NO_CONTENT);
    assert_eq!(services.workers.list_workers(&actor).await.unwrap().len(), 1);
    let saved = || mbl_node::NodeConfigFile::load(&config).unwrap();
    assert!(saved().transcoding.is_some());
    // Removed as a worker in MBL: the computer notices and forgets it, and stays a node.
    let id = services.workers.list_workers(&actor).await.unwrap()[0].id;
    services.workers.delete_worker(&actor, id).await.unwrap();
    let named = nodes.get_node(&actor, added.id).await.unwrap().capabilities.worker_id;
    assert_eq!(named, None);
    for _ in 0..300 {
        if saved().transcoding.is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    assert!(saved().transcoding.is_none());
    assert_eq!(turn(true).await.status, StatusCode::NO_CONTENT);
    assert_eq!(turn(false).await.status, StatusCode::NO_CONTENT);
    assert!(services.workers.list_workers(&actor).await.unwrap().is_empty());
    assert!(saved().transcoding.is_none());

    // A command nobody signed is refused.
    let forged = http.post(format!("{page}command")).body(r#"{"do":"browse"}"#);
    assert_eq!(forged.send().await.unwrap().status(), 403);

    // Removed in MBL: it waits again, and can be added again.
    nodes.delete_node(&actor, added.id).await.unwrap();
    let mut back = nodes.add_waiting(&actor, &free.to_string(), server_port).await;
    for _ in 0..50 {
        if back.is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        back = nodes.add_waiting(&actor, &free.to_string(), server_port).await;
    }
    back.unwrap();
    stop.cancel();
    tokio::time::timeout(wait * 2, node).await.unwrap().unwrap().unwrap();
}

#[tokio::test]
async fn subtitles_beside_a_film_and_covers_inside_music_come_along() {
    let share = tempfile::tempdir().unwrap();
    let film = share.path().join("films/Heat (1995)/Heat (1995).mp4");
    make_clip(&film).await;
    let words = b"1\n00:00:01,000 --> 00:00:02,000\nHello from the node\n";
    std::fs::write(film.with_extension("en.srt"), words).unwrap();
    let song = share.path().join("music/Band/Album/01 Song.mp3");
    std::fs::create_dir_all(song.parent().unwrap()).unwrap();
    let made = tokio::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=duration=2"])
        .args(["-f", "lavfi", "-i", "color=red:s=64x64", "-map", "0", "-map", "1"])
        .args(["-frames:v", "1", "-c:v", "mjpeg", "-disposition:v", "attached_pic"])
        .args(["-metadata", "title=Song", "-metadata", "artist=Band", "-metadata", "album=Album"])
        .arg(&song)
        .status()
        .await
        .unwrap();
    assert!(made.success());
    let mut pair = Pair::new(|c| {
        c.add_library("Films", LibraryKind::Movie, &share.path().join("films")).unwrap();
        c.add_library("Music", LibraryKind::Music, &share.path().join("music")).unwrap();
    })
    .await;
    assert_eq!(pair.sync().await, 2);
    assert_eq!(pair.sync().await, 0);

    let sql = "SELECT part_id, idx FROM streams WHERE external_path LIKE 'mblnode://%.en.srt'";
    let (part, index): (i64, i64) = sqlx::query_as(sql).fetch_one(&pair.db.read).await.unwrap();
    let request = Request::builder()
        .uri(format!("/api/v1/stream/subtitles/{part}/{index}.vtt"))
        .header(header::AUTHORIZATION, format!("Bearer {}", pair.admin))
        .body(Body::empty())
        .unwrap();
    let answer = pair.app.send(request).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert!(answer.body.to_string().contains("Hello from the node"), "{}", answer.body);

    let art = pair.count("SELECT id FROM artwork WHERE source_url LIKE 'embedded:mblnode:%'").await;
    let image = pair
        .app
        .call(Method::GET, &format!("/api/v1/images/{art}?w=160"), Some(&pair.admin), None)
        .await;
    assert_eq!(image.status, StatusCode::OK, "{}", image.body);

    // Another subtitle file is noticed although the film is the same.
    std::fs::write(film.with_extension("sv.srt"), words).unwrap();
    assert_eq!(pair.sync().await, 1);
    let subtitles = "SELECT COUNT(*) FROM streams WHERE external_path IS NOT NULL";
    assert_eq!(pair.count(subtitles).await, 2);
}

/// About 11 MB with a subtitle track inside.
async fn make_film_with_subtitles(path: &std::path::Path, words: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = path.with_extension("txt");
    std::fs::write(&text, format!("1\n00:00:01,000 --> 00:00:02,000\n{words}\n")).unwrap();
    let made = tokio::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=160x90:r=5:d=60"])
        .args(["-f", "lavfi", "-i", "sine=sample_rate=48000:duration=60", "-f", "srt", "-i"])
        .arg(&text)
        .args(["-map", "0", "-map", "1", "-map", "2", "-c:v", "libx264", "-preset", "ultrafast"])
        .args(["-c:a", "pcm_s16le", "-ac", "2", "-c:s", "srt"])
        .arg(path)
        .status()
        .await
        .unwrap();
    assert!(made.success());
    std::fs::remove_file(text).unwrap();
}

/// A film's subtitles are spread over the whole file: the node takes them out, and only the text
/// goes over the network.
#[tokio::test]
async fn subtitles_inside_a_film_on_a_node_do_not_need_the_whole_film() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let share = dir.path().join("films");
    make_film_with_subtitles(&share.join("Heat (1995)/Heat (1995).mkv"), "Hello from Heat").await;
    let mut pair = Pair::new(|c| {
        c.add_library("Films", LibraryKind::Movie, &share).unwrap();
    })
    .await;
    assert_eq!(pair.sync().await, 1);
    let get = async |pair: &Pair, name: &str, query: &str| {
        let sql = "SELECT s.part_id, s.idx FROM streams s JOIN media_parts p ON p.id = s.part_id
                   WHERE s.kind = 'subtitle' AND p.path LIKE '%' || ? || '%'";
        let (part, index): (i64, i64) =
            sqlx::query_as(sql).bind(name).fetch_one(&pair.db.read).await.unwrap();
        let request = Request::builder()
            .uri(format!("/api/v1/stream/subtitles/{part}/{index}.{query}"))
            .header(header::AUTHORIZATION, format!("Bearer {}", pair.admin))
            .body(Body::empty())
            .unwrap();
        pair.app.send(request).await
    };
    // A node from before this only gives files: the server reads the film, as it did.
    let old = get(&pair, "Heat", "vtt").await;
    assert_eq!(old.status, StatusCode::OK, "{}", old.body);
    assert!(old.body.to_string().contains("Hello from Heat"), "{}", old.body);

    // The node of today, with everything that it sends counted on the way.
    for film in ["Up (2009)", "Alien (1979)"] {
        make_film_with_subtitles(&share.join(format!("{film}/{film}.mkv")), "Hello again").await;
    }
    pair.files.abort();
    let outside = pair.config.base_url.trim_start_matches("http://").to_owned();
    let inside = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    pair.config.listen = Some(inside.to_string());
    let config = dir.path().join("node.json");
    pair.config.save(&config).unwrap();
    let stop = tokio_util::sync::CancellationToken::new();
    let node = tokio::spawn({
        let stop = stop.clone();
        async move {
            let tools = mbl_probe::FfTools::locate_ffprobe("").await.unwrap();
            let often = std::time::Duration::from_secs(1);
            mbl_node::run(&config, tools, often, inside, stop).await
        }
    });
    let mut listener = tokio::net::TcpListener::bind(&outside).await;
    for _ in 0..50 {
        if listener.is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        listener = tokio::net::TcpListener::bind(&outside).await;
    }
    let (listener, sent) = (listener.unwrap(), Arc::new(AtomicU64::new(0)));
    let counted = sent.clone();
    tokio::spawn(async move {
        while let Ok((near, _)) = listener.accept().await {
            let counted = counted.clone();
            tokio::spawn(async move {
                let Ok(far) = tokio::net::TcpStream::connect(inside).await else { return };
                let (mut question, mut out) = near.into_split();
                let (mut film, mut ask) = far.into_split();
                tokio::spawn(async move { tokio::io::copy(&mut question, &mut ask).await });
                let mut buffer = vec![0u8; 64 * 1024];
                while let Ok(n @ 1..) = film.read(&mut buffer).await {
                    counted.fetch_add(n as u64, Ordering::Relaxed);
                    if out.write_all(&buffer[..n]).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    for _ in 0..300 {
        if pair.count("SELECT COUNT(*) FROM streams WHERE kind = 'subtitle'").await == 3 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    sent.store(0, Ordering::Relaxed);
    // Moved to the speech too, which needs the sound of the whole film; and with its own styles.
    for (film, query) in [("Up (2009).mkv", "vtt?sync=true"), ("Alien", "ass")] {
        let new = get(&pair, film, query).await;
        assert_eq!(new.status, StatusCode::OK, "{}", new.body);
        assert!(new.body.to_string().contains("Hello again"), "{}", new.body);
        let sent = sent.load(Ordering::Relaxed);
        assert!(sent < 1 << 20, "{film}: {sent} bytes went over the network");
    }
    stop.cancel();
    let _ = node.await;
}

#[tokio::test]
async fn node_folder_becomes_a_playable_library() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;

    // The node's shared folder, outside every server library root.
    let share = tempfile::tempdir().unwrap();
    let clip = share.path().join("Heat (1995)").join("Heat (1995).mp4");
    make_clip(&clip).await;

    let node_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let node_addr = node_listener.local_addr().unwrap();
    let server_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_addr = server_listener.local_addr().unwrap();
    let service = app.router.clone().into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(server_listener, service).await });

    // Pair exactly like `mbl-node pair`.
    let code = app.call(Method::POST, "/api/v1/nodes/pairing-code", Some(&admin), None).await;
    let paired = app
        .call(
            Method::POST,
            "/api/v1/nodes/pair",
            None,
            Some(json!({
                "pairingCode": code.body["code"],
                "name": "test node",
                "baseUrl": format!("http://{node_addr}"),
                "capabilities": {"supportedVideoEncoders": [], "supportsHardwareTranscode": false}
            })),
        )
        .await;
    assert_eq!(paired.status, StatusCode::OK, "{}", paired.body);
    let mut config = mbl_node::NodeConfigFile {
        server_url: format!("http://{server_addr}"),
        node_id: NodeId(paired.body["nodeId"].as_i64().unwrap()),
        auth_token: paired.body["authToken"].as_str().unwrap().to_owned(),
        name: "test node".into(),
        base_url: format!("http://{node_addr}"),
        stream_secret: paired.body["streamSecret"].as_str().map(str::to_owned),
        listen: None,
        libraries: Vec::new(),
        last_library_id: 0,
        transcoding: None,
    };
    assert!(config.stream_secret.is_some());
    config.add_library("Movies", LibraryKind::Movie, share.path()).unwrap();
    let router = mbl_node::file_router(&config).unwrap();
    tokio::spawn(async move { axum::serve(node_listener, router).await });

    let tools = mbl_probe::FfTools::locate("", "").await.unwrap();
    let client = reqwest::Client::new();
    assert_eq!(
        mbl_node::sync_once(&config, &tools, &client, &mut Unreadable::default()).await.unwrap(),
        1
    );
    // A second sync finds nothing new.
    assert_eq!(
        mbl_node::sync_once(&config, &tools, &client, &mut Unreadable::default()).await.unwrap(),
        0
    );

    let libraries = app.call(Method::GET, "/api/v1/libraries", Some(&admin), None).await;
    let library = libraries
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"] == "Movies (test node)")
        .unwrap()
        .clone();
    let items = app
        .call(
            Method::GET,
            &format!("/api/v1/libraries/{}/items", library["id"]),
            Some(&admin),
            None,
        )
        .await;
    assert!(items.body.to_string().contains("Heat"), "{}", items.body);
    let (part_id, item_id): (i64, i64) = sqlx::query_as(
        "SELECT p.id, v.item_id FROM media_parts p JOIN media_versions v ON v.id = p.version_id
         WHERE p.path LIKE 'mblnode://%'",
    )
    .fetch_one(&db.read)
    .await
    .unwrap();

    // Direct play is relayed byte for byte, with ranges.
    let request = Request::builder()
        .uri(format!("/api/v1/stream/direct/{part_id}"))
        .header(header::AUTHORIZATION, format!("Bearer {admin}"))
        .header(header::RANGE, "bytes=0-15")
        .body(Body::empty())
        .unwrap();
    let relayed = app.send(request).await;
    assert_eq!(relayed.status, StatusCode::PARTIAL_CONTENT);
    let total = std::fs::metadata(&clip).unwrap().len();
    assert_eq!(relayed.headers[header::CONTENT_RANGE], format!("bytes 0-15/{total}").as_str());

    let preview = app
        .call(
            Method::GET,
            &format!("/api/v1/items/{item_id}/playback-preview?max_bitrate=300000"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(preview.body["remoteLibrary"], true, "{}", preview.body);
    assert_eq!(preview.body["remoteTranscoding"], false, "{}", preview.body);

    // Transcoding reads the node file through a signed URL.
    let start = app
        .call(
            Method::POST,
            "/api/v1/playback",
            Some(&admin),
            Some(json!({"itemId": item_id, "waitForReady": true, "maxBitrate": 300000})),
        )
        .await;
    assert_eq!(start.status, StatusCode::OK, "{}", start.body);
    assert_eq!(start.body["method"], "transcode", "{}", start.body);
    let session = services.stream.hls_session(start.body["sessionId"].as_str().unwrap()).unwrap();
    let fragment = session.request_segment("0", 0).await.unwrap();
    assert!(std::fs::metadata(fragment).unwrap().len() > 0);
    app.call(
        Method::POST,
        &format!("/api/v1/playback/{}/stop", start.body["sessionId"].as_str().unwrap()),
        Some(&admin),
        None,
    )
    .await;

    // LAN handover gives a signed URL straight to the node; forged or altered URLs are refused.
    let handover = app
        .call(
            Method::GET,
            &format!("/api/v1/nodes/{}/stream/handover/{item_id}", config.node_id.0),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(handover.status, StatusCode::OK, "{}", handover.body);
    let direct = handover.body["directPlayUrl"].as_str().unwrap().to_owned();
    assert!(direct.starts_with(&format!("http://{node_addr}/files/1/Heat%20(1995)/")), "{direct}");
    assert_eq!(client.head(&direct).send().await.unwrap().status(), 200);
    let forged = direct.replace("sig=", "sig=AA");
    assert_eq!(client.head(&forged).send().await.unwrap().status(), 403);
    let unsigned = format!("http://{node_addr}/files/1/Heat%20(1995)/Heat%20(1995).mp4");
    assert!(client.head(&unsigned).send().await.unwrap().status().is_client_error());

    // Removing the file marks it missing at the next sync.
    std::fs::remove_file(&clip).unwrap();
    mbl_node::sync_once(&config, &tools, &client, &mut Unreadable::default()).await.unwrap();
    let missing: Option<i64> =
        sqlx::query_scalar("SELECT missing_since FROM media_parts WHERE id = ?")
            .bind(part_id)
            .fetch_one(&db.read)
            .await
            .unwrap();
    assert!(missing.is_some());

    // Revoking the node removes its library and refuses its token.
    let revoke = app
        .call(Method::DELETE, &format!("/api/v1/nodes/{}", config.node_id.0), Some(&admin), None)
        .await;
    assert_eq!(revoke.status, StatusCode::NO_CONTENT);
    let libraries = app.call(Method::GET, "/api/v1/libraries", Some(&admin), None).await;
    assert!(!libraries.body.to_string().contains("test node"));
    assert!(
        mbl_node::sync_once(&config, &tools, &client, &mut Unreadable::default()).await.is_err()
    );
}

async fn put(pair: &Pair, folder: i64, library: i64) -> common::Res {
    let path = format!("/api/v1/nodes/{}/libraries/{folder}", pair.config.node_id.0);
    pair.app.call(Method::PUT, &path, Some(&pair.admin), Some(json!({"libraryId": library}))).await
}

/// Folders of one node share a library, move between libraries with what was watched, and take
/// only their own titles along when they go.
#[tokio::test]
async fn folders_go_into_a_chosen_library_and_leave_nothing_behind() {
    let share = tempfile::tempdir().unwrap();
    let dirs = ["one", "two", "three"].map(|name| share.path().join(name));
    make_clip(&dirs[0].join("Heat (1995)/Heat (1995).mp4")).await;
    for (dir, film) in [(1, "Heat (1995)"), (1, "Ronin (1998)"), (2, "Alien (1979)")] {
        let to = dirs[dir].join(film).join(format!("{film}.mp4"));
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(dirs[0].join("Heat (1995)/Heat (1995).mp4"), to).unwrap();
    }
    let mut pair = Pair::new(|config| {
        for (dir, name) in dirs.iter().zip(["One", "Two", "Three"]) {
            config.add_library(name, LibraryKind::Movie, dir).unwrap();
        }
    })
    .await;
    assert_eq!(pair.sync().await, 4);
    let node = pair.config.node_id;
    let shared = pair.db.clone();
    let id = |name: &'static str| {
        let db = shared.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT id FROM libraries WHERE name = ?")
                .bind(format!("{name} (test node)"))
                .fetch_one(&db.read)
                .await
                .unwrap()
        }
    };
    let (one, two) = (id("One").await, id("Two").await);
    let folders = format!("/api/v1/nodes/{}/libraries", node.0);
    let item = |library: i64, title: &'static str| {
        let db = shared.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT id FROM media_items WHERE library_id = ? AND title = ?",
            )
            .bind(library)
            .bind(title)
            .fetch_one(&db.read)
            .await
            .unwrap()
        }
    };
    let (heat, ronin) = (item(two, "Heat").await, item(two, "Ronin").await);
    for film in [heat, ronin] {
        sqlx::query(
            "INSERT INTO watch_state (user_id, item_id, view_offset_ms, view_count, last_viewed_at)
             VALUES (1, ?, 4000, 1, 1)",
        )
        .bind(film)
        .execute(&pair.db.write)
        .await
        .unwrap();
    }

    // Two into One: Heat becomes one film with two versions, Ronin keeps its id.
    let moved = put(&pair, 2, one).await;
    assert_eq!(moved.status, StatusCode::NO_CONTENT, "{}", moved.body);
    assert_eq!(pair.count("SELECT COUNT(*) FROM libraries").await, 2);
    assert_eq!(item(one, "Ronin").await, ronin);
    let kept = item(one, "Heat").await;
    let versions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_versions WHERE item_id = ?")
        .bind(kept)
        .fetch_one(&pair.db.read)
        .await
        .unwrap();
    assert_eq!(versions, 2);
    assert_eq!(pair.count("SELECT COUNT(*) FROM watch_state WHERE view_offset_ms = 4000").await, 2);
    let rows = pair.app.call(Method::GET, &folders, Some(&pair.admin), None).await.body;
    assert_eq!(rows[1]["libraryId"], one);
    assert_eq!(rows[1]["libraryName"], "One (test node)");
    assert_eq!([&rows[0]["movable"], &rows[2]["movable"]], [false, true]);
    // Not out of a library it shares.
    assert_eq!(put(&pair, 2, id("Three").await).await.status, StatusCode::CONFLICT);
    // The next sync finds everything where it was put.
    assert_eq!(pair.sync().await, 0);
    assert_eq!(pair.missing().await, 0);
    assert_eq!(pair.count("SELECT COUNT(*) FROM libraries").await, 2);

    // The first folder goes: its copy of Heat with it, not the other's.
    mbl_db::repo::nodes::delete_node_library(&pair.db, node, 1).await.unwrap();
    assert_eq!(pair.count("SELECT COUNT(*) FROM media_parts").await, 3);
    assert_eq!(pair.count("SELECT COUNT(*) FROM media_items").await, 3);
    assert_eq!(item(one, "Heat").await, kept);
    // The last one takes the library along.
    mbl_db::repo::nodes::delete_node_library(&pair.db, node, 2).await.unwrap();
    assert_eq!(pair.count("SELECT COUNT(*) FROM libraries").await, 1);
    assert_eq!(pair.count("SELECT COUNT(*) FROM media_items").await, 1);
}

/// A node goes on with the list it began with until every file in it is read. A folder added
/// meanwhile is not in that list, and stays in the library it was put in all the same.
#[tokio::test]
async fn a_folder_added_while_the_node_reads_others_stays_in_its_library() {
    let pair = Pair::new(|_| {}).await;
    let node = pair.config.node_id;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    sqlx::query("UPDATE remote_nodes SET base_url = ? WHERE id = ?")
        .bind(format!("http://{}", listener.local_addr().unwrap()))
        .bind(node.0)
        .execute(&pair.db.write)
        .await
        .unwrap();
    let answer = || async { axum::Json(json!({"id": 9})) };
    let commands = axum::Router::new().route("/command", axum::routing::post(answer));
    tokio::spawn(async move { axum::serve(listener, commands).await });

    let root = tempfile::tempdir().unwrap();
    let library = mbl_db::repo::libraries::LibrariesRepo::new(pair.db.clone())
        .insert("Mine", LibraryKind::Movie, &[root.path().to_str().unwrap().to_owned()], 1)
        .await
        .unwrap();
    let share = json!({"name": "Films", "kind": "movie", "path": "D:/films", "libraryId": library});
    let shares = format!("/api/v1/nodes/{}/libraries", node.0);
    let shared = pair.app.call(Method::POST, &shares, Some(&pair.admin), Some(share)).await;
    assert_eq!(shared.status, StatusCode::NO_CONTENT, "{}", shared.body);

    let list = |folders: serde_json::Value| {
        let list = serde_json::from_value(json!({"libraries": folders})).unwrap();
        pair.services.nodes.sync_catalog(node, list)
    };
    let films = json!([{"remoteLibraryId": 9, "name": "Films", "kind": "movie", "itemCount": 0,
                        "files": []}]);
    list(json!([])).await.unwrap();
    list(films).await.unwrap();
    assert_eq!(pair.count("SELECT COUNT(*) FROM libraries").await, 1);
    assert_eq!(pair.count("SELECT COUNT(*) FROM remote_node_library_links").await, 1);
    // Once the node has named it, a list without it means that it is gone.
    list(json!([])).await.unwrap();
    assert_eq!(pair.count("SELECT COUNT(*) FROM remote_node_library_links").await, 0);
    assert_eq!(pair.count("SELECT COUNT(*) FROM libraries").await, 1);
}

/// A connection that carries about 2.5 Mbit/s.
async fn slow_way_to(node: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let node = node.trim_start_matches("http://").to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let node = tokio::net::TcpStream::connect(&node).await.unwrap();
            let (mut from_client, mut to_client) = client.into_split();
            let (mut from_node, mut to_node) = node.into_split();
            tokio::spawn(async move { tokio::io::copy(&mut from_client, &mut to_node).await });
            tokio::spawn(async move {
                let mut piece = vec![0; 16 << 10];
                while let Ok(read @ 1..) = from_node.read(&mut piece).await {
                    if to_client.write_all(&piece[..read]).await.is_err() {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            });
        }
    });
    address
}

/// In automatic quality a film that is too heavy for the connection to its node is converted
/// there from the start, if that computer can.
#[tokio::test]
async fn a_slow_connection_to_the_node_lowers_the_automatic_quality() {
    let share = tempfile::tempdir().unwrap();
    let film = share.path().join("Heat (1995)/Heat (1995).mp4");
    make_clip(&film).await;
    let mut bytes = std::fs::read(&film).unwrap();
    bytes.resize(3 << 20, 0);
    std::fs::write(&film, bytes).unwrap();
    let mut pair = Pair::new(|config| {
        config.add_library("Movies", LibraryKind::Movie, share.path()).unwrap();
    })
    .await;
    assert_eq!(pair.sync().await, 1);
    // A heavier film than the clip is.
    sqlx::query(
        "UPDATE media_parts SET probe = json_set(probe, '$.bitrate', 20000000,
         '$.streams[0].profile', 'High')",
    )
    .execute(&pair.db.write)
    .await
    .unwrap();
    let item: i64 = sqlx::query_scalar("SELECT item_id FROM media_versions")
        .fetch_one(&pair.db.read)
        .await
        .unwrap();
    let preview = async |more: &str| {
        let path = format!("/api/v1/items/{item}/playback-preview?profile=chrome{more}");
        pair.app.call(Method::GET, &path, Some(&pair.admin), None).await.body
    };
    let slow = slow_way_to(&pair.config.base_url).await;
    sqlx::query("UPDATE remote_nodes SET base_url = ?")
        .bind(&slow)
        .execute(&pair.db.write)
        .await
        .unwrap();
    // Converting on the server would fetch all of the film just the same.
    let original = preview("").await;
    assert_eq!(original["method"], "directPlay", "{original}");

    let workers = pair.services.workers.dispatcher().unwrap();
    let ready = |node_url: Option<String>| {
        workers.register_poll(
            mbl_core::WorkerId(1),
            &mbl_core::WorkerPollRequest {
                encoders: vec![mbl_core::WorkerEncoder {
                    backend: "nvenc".into(),
                    codec: "h264".into(),
                }],
                max_jobs: 1,
                paused: false,
                active_job_ids: Vec::new(),
                node_url,
            },
        );
    };
    ready(None);
    assert_eq!(preview("").await["method"], "directPlay", "another computer");
    ready(Some(slow));
    let lighter = preview("").await;
    assert_eq!(lighter["method"], "transcode", "{lighter}");
    assert_eq!(lighter["remoteTranscoding"], true, "{lighter}");
    assert!(lighter["video"]["bitrate"].as_u64().unwrap() <= 2_000_000, "{lighter}");
    let chosen = preview("&max_bitrate=40000000").await;
    assert_eq!(chosen["method"], "directPlay", "a chosen quality is kept: {chosen}");
}
