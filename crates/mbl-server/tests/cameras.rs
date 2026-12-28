//! The home's cameras, against a pretend Frigate with sign-in and a pretend RTSP restream.
#![allow(clippy::unwrap_used)]
mod common;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use common::TestApp;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

#[derive(Default)]
struct Seen {
    sign_ins: AtomicUsize,
    /// Sign-ins so far when the token in use was made; tokens before it are refused.
    valid_from: AtomicUsize,
    asked: Mutex<Vec<String>>,
}

type Pretend = Arc<Seen>;

fn token(n: usize) -> String {
    format!("header-header.payload{n}.signature")
}

async fn sign_in(State(seen): State<Pretend>, Json(body): Json<Value>) -> Response {
    let n = seen.sign_ins.fetch_add(1, Ordering::SeqCst) + 1;
    if body != json!({ "user": "viewer", "password": "only-for-this-test" }) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let cookie = format!("own_name={}; HttpOnly; Path=/", token(n));
    ([(header::SET_COOKIE, cookie)], "{}").into_response()
}

async fn answer(
    State(seen): State<Pretend>,
    Path(path): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let given = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("");
    let valid = seen.valid_from.load(Ordering::SeqCst)..=seen.sign_ins.load(Ordering::SeqCst);
    if !valid.clone().any(|n| n > 0 && given == format!("Bearer {}", token(n))) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    seen.asked.lock().unwrap().push(format!("{path}?{}", query.unwrap_or_default()));
    match path.as_str() {
        "api/version" => "0.18.3-test".into_response(),
        "api/config" => Json(json!({
            "go2rtc": { "streams": { "Yard": [], "Yard_sub": [] } },
            "cameras": {
                "Yard": { "enabled": true, "friendly_name": "The yard",
                    "detect": { "width": 640, "height": 360 },
                    "live": { "streams": { "Main": "Yard", "Sub": "Yard_sub" } } },
                "Shed": { "enabled": true, "live": { "streams": { "Shed": "Shed" } } }
            }
        }))
        .into_response(),
        "api/Yard/latest.jpg" => "a still".into_response(),
        "api/events" => Json(json!([{
            "id": "1766700000.5-abc", "camera": "Yard", "label": "person", "sub_label": null,
            "start_time": 1766700000.5, "end_time": 1766700010.0, "has_clip": true,
            "data": { "top_score": 0.9 }
        }]))
        .into_response(),
        "api/events/1766700000.5-abc/thumbnail.jpg" => "a thumbnail".into_response(),
        "api/Yard/recordings/summary" => {
            Json(json!([{ "day": "2025-12-25", "hours": [{ "hour": "23", "events": 1 }] }]))
                .into_response()
        }
        "vod/event/1766700000.5-abc/master.m3u8" => {
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nhttp://frigate/vod/x/index-v1.m3u8\n"
                .into_response()
        }
        // 2026-10-24 23:59:50 UTC, before Stockholm's clocks go back, and on the other side of it.
        "api/vod/Yard/start/1792886390/end/1792893600" => Json(json!({
            "durations": [10_000, 10_000, 10_000],
            "sequences": [{ "clips": [
                { "type": "source", "path": "/media/frigate/recordings/2026-10-24/23/Yard/59.50.mp4" },
                { "type": "source", "path": "/media/frigate/recordings/2026-10-25/00/Yard/00.00.mp4" },
                { "type": "source", "path": "/media/frigate/recordings/2026-10-25/01/Yard/00.00.mp4" }
            ] }]
        }))
        .into_response(),
        "vod/Yard/start/1792886390/end/1792893600/master.m3u8" => "#EXTM3U\n".into_response(),
        "vod/event/slow/master.m3u8" => "#EXTM3U\n".into_response(),
        "api/vod/event/slow" => std::future::pending().await,
        "vod/event/1766700000.5-abc/seg-1-v1.m4s" => "a segment".into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn frigate() -> (Pretend, String) {
    let seen = Pretend::default();
    let router = Router::new()
        .route("/api/login", post(sign_in))
        .route("/{*path}", get(answer))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (seen, url)
}

/// Characters that mean something in an address, to see that they arrive as they were typed.
const STREAM_LOGIN: (&str, &str) = ("looker", "p%41 s/s+@:å");
/// The same as RTSP sends it.
const STREAM_LOGIN_SENT: &str = "Authorization: Basic bG9va2VyOnAlNDEgcy9zK0A6w6U=";

/// A minimal RTSP server over TCP: every viewer gets a test picture made by FFmpeg.
async fn restream() -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
    restream_for(false).await
}

async fn restream_for(login: bool) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("rtsp://{}", listener.local_addr().unwrap());
    let open = Arc::new(AtomicUsize::new(0));
    let paths = Arc::new(Mutex::new(Vec::new()));
    let (now_open, asked) = (open.clone(), paths.clone());
    tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let (open, asked) = (now_open.clone(), asked.clone());
            tokio::spawn(async move {
                open.fetch_add(1, Ordering::SeqCst);
                let _ = serve_rtsp(socket, asked, login).await;
                open.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    (url, open, paths)
}

async fn serve_rtsp(
    socket: tokio::net::TcpStream,
    asked: Arc<Mutex<Vec<String>>>,
    login: bool,
) -> std::io::Result<()> {
    let rtp = tokio::net::UdpSocket::bind("127.0.0.1:0").await?;
    let folder = tempfile::tempdir()?;
    let sdp = folder.path().join("camera.sdp");
    let port = rtp.local_addr()?.port();
    let mut camera = tokio::process::Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-re", "-f", "lavfi"])
        .args(["-i", "testsrc=size=320x180:rate=10", "-pix_fmt", "yuv420p", "-c:v", "libx264"])
        .args(["-preset", "ultrafast", "-tune", "zerolatency", "-g", "10", "-f", "rtp"])
        // Parameter sets before every key frame, as a viewer joins in the middle.
        .args(["-bsf:v", "dump_extra", "-sdp_file"])
        .arg(&sdp)
        .arg(format!("rtp://127.0.0.1:{port}?pkt_size=1200"))
        .stdout(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let (read, mut write) = socket.into_split();
    let mut read = BufReader::new(read);
    loop {
        let mut request = String::new();
        while !request.ends_with("\r\n\r\n") {
            if read.read_line(&mut request).await? == 0 {
                return camera.kill().await;
            }
        }
        let mut words = request.split_whitespace();
        let (method, url) = (words.next().unwrap_or(""), words.next().unwrap_or("").to_owned());
        let number =
            request.lines().find_map(|line| line.strip_prefix("CSeq: ")).unwrap_or("0").to_owned();
        if login && method != "OPTIONS" && !request.lines().any(|line| line == STREAM_LOGIN_SENT) {
            let refused = format!(
                "RTSP/1.0 401 Unauthorized\r\nCSeq: {number}\r\nWWW-Authenticate: Basic realm=\"go2rtc\"\r\n\r\n"
            );
            write.write_all(refused.as_bytes()).await?;
            continue;
        }
        let (extra, body) = match method {
            "OPTIONS" => ("Public: OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN\r\n".into(), None),
            "DESCRIBE" => {
                asked.lock().unwrap().push(url);
                let text = loop {
                    match tokio::fs::read_to_string(&sdp).await {
                        Ok(text) if text.contains("a=fmtp") => break text,
                        _ => tokio::time::sleep(Duration::from_millis(20)).await,
                    }
                };
                let mut text = text.replace(&format!("m=video {port}"), "m=video 0");
                text.push_str("a=control:track\r\n");
                ("Content-Type: application/sdp\r\n".into(), Some(text))
            }
            "SETUP" => (
                "Transport: RTP/AVP/TCP;unicast;interleaved=0-1\r\nSession: 1\r\n".to_owned(),
                None,
            ),
            _ => ("Session: 1\r\n".to_owned(), None),
        };
        let body = body.unwrap_or_default();
        let head = format!(
            "RTSP/1.0 200 OK\r\nCSeq: {number}\r\n{extra}Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        write.write_all(head.as_bytes()).await?;
        if method == "PLAY" {
            break;
        }
    }
    let mut packet = [0u8; 65_535];
    let mut ignored = [0u8; 1024];
    loop {
        tokio::select! {
            size = rtp.recv(&mut packet) => {
                let size = size?;
                let length = (size as u16).to_be_bytes();
                write.write_all(&[b'$', 0, length[0], length[1]]).await?;
                write.write_all(&packet[..size]).await?;
            }
            size = read.read(&mut ignored) => if size? == 0 { return camera.kill().await; },
        }
    }
}

struct Home {
    app: TestApp,
    services: mbl_service::Services,
    seen: Pretend,
    admin: String,
    kim: String,
    alex: String,
    settings: Value,
}

/// Kim may see the cameras, Alex may not.
async fn home(streams: &str) -> Home {
    let (seen, url) = frigate().await;
    let (app, _db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let kim = app.create_user(&admin, "Kim").await;
    let alex = app.create_user(&admin, "Alex").await;
    let id = services.auth.authenticate(&kim).await.unwrap().actor.user_id;
    let settings = json!({
        "enabled": true, "url": url, "user": "viewer", "password": "only-for-this-test",
        "streamUrl": streams, "viewers": [id, 9999]
    });
    let saved =
        app.call(Method::PUT, "/api/v1/cameras/settings", Some(&admin), Some(settings.clone()));
    let saved = saved.await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["viewers"], json!([id]), "an account that does not exist");
    assert_eq!(saved.body["hasPassword"], true);
    assert!(!saved.body.to_string().contains("only-for-this-test"));
    Home { app, services, seen, admin, kim, alex, settings }
}

impl Home {
    async fn get(&self, path: &str, who: &str) -> common::Res {
        self.app.call(Method::GET, path, Some(who), None).await
    }
    async fn post(&self, path: &str, who: &str, body: Value) -> common::Res {
        self.app.call(Method::POST, path, Some(who), Some(body)).await
    }
}

#[tokio::test]
async fn only_chosen_accounts_see_the_cameras() {
    let home = home("").await;
    let list = home.get("/api/v1/cameras", &home.kim).await;
    assert_eq!(list.body["available"], true);
    assert_eq!(
        list.body["cameras"],
        json!([
            { "id": "Shed", "name": "Shed", "width": null, "height": null, "live": false, "smallLive": false },
            { "id": "Yard", "name": "The yard", "width": 640, "height": 360, "live": true, "smallLive": true }
        ])
    );
    let hidden = home.get("/api/v1/cameras", &home.alex).await;
    assert_eq!(hidden.body, json!({ "available": false, "cameras": [], "problem": null }));
    for path in [
        "/api/v1/cameras/Yard/still",
        "/api/v1/cameras/events",
        "/api/v1/cameras/events/1766700000.5-abc/picture",
        "/api/v1/cameras/Yard/recordings",
    ] {
        assert_eq!(home.get(path, &home.alex).await.status, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(home.get(path, &home.kim).await.status, StatusCode::OK, "{path}");
        let anonymous = home.app.call(Method::GET, path, None, None).await;
        assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED, "{path}");
    }
    for path in ["/api/v1/cameras/Yard/live", "/api/v1/cameras/events/1766700000.5-abc/play"] {
        let refused = home.post(path, &home.alex, json!({})).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{path}");
    }
    let settings = home.get("/api/v1/cameras/settings", &home.kim).await;
    assert_eq!(settings.status, StatusCode::FORBIDDEN);
    assert_eq!(
        home.get("/api/v1/cameras/Attic/still", &home.kim).await.status,
        StatusCode::NOT_FOUND
    );
    // One sign-in for all of it.
    assert_eq!(home.seen.sign_ins.load(Ordering::SeqCst), 1);

    let mut off = home.settings.clone();
    off["enabled"] = json!(false);
    home.app.call(Method::PUT, "/api/v1/cameras/settings", Some(&home.admin), Some(off)).await;
    assert_eq!(home.get("/api/v1/cameras", &home.admin).await.body["available"], false);
}

#[tokio::test]
async fn a_token_that_ran_out_is_renewed_and_a_wrong_password_is_not_tried_again() {
    let home = home("").await;
    assert_eq!(home.get("/api/v1/cameras/Yard/still", &home.kim).await.status, StatusCode::OK);
    home.seen.valid_from.store(2, Ordering::SeqCst);
    assert_eq!(home.get("/api/v1/cameras/events", &home.kim).await.status, StatusCode::OK);
    assert_eq!(home.seen.sign_ins.load(Ordering::SeqCst), 2);

    let mut wrong = home.settings.clone();
    wrong["password"] = json!("something else");
    home.app.call(Method::PUT, "/api/v1/cameras/settings", Some(&home.admin), Some(wrong)).await;
    let list = home.get("/api/v1/cameras", &home.kim).await;
    assert_eq!(list.body["available"], true);
    assert!(list.body["problem"].as_str().unwrap().contains("did not accept"), "{}", list.body);
    for _ in 0..3 {
        let events = home.get("/api/v1/cameras/events", &home.kim).await;
        assert_eq!(events.status, StatusCode::SERVICE_UNAVAILABLE, "{}", events.body);
    }
    assert_eq!(home.seen.sign_ins.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn the_connection_can_be_tried_and_the_password_stays_with_its_machine() {
    let home = home("").await;
    let mut input = home.settings.clone();
    input.as_object_mut().unwrap().remove("password");
    let report = home.post("/api/v1/cameras/test", &home.admin, input.clone()).await;
    assert_eq!(report.status, StatusCode::OK, "{}", report.body);
    assert_eq!(report.body["version"], "0.18.3-test");
    assert_eq!(report.body["cameras"].as_array().unwrap().len(), 2);
    input["url"] = json!("http://localhost:1");
    let elsewhere = home.post("/api/v1/cameras/test", &home.admin, input).await;
    assert_eq!(elsewhere.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", elsewhere.body);
}

#[tokio::test]
async fn events_and_recordings_play_from_this_server() {
    let home = home("").await;
    let events = home
        .get(
            "/api/v1/cameras/events?camera=Yard&label=person&before=1766700020000&limit=5",
            &home.kim,
        )
        .await;
    assert_eq!(events.body[0]["start"], 1_766_700_000_500_i64);
    let asked = home.seen.asked.lock().unwrap().last().unwrap().clone();
    assert!(
        asked.contains(
            "limit=5&include_thumbnails=0&cameras=Yard&labels=person&before=1766700020.000"
        ),
        "{asked}"
    );
    let days = home.get("/api/v1/cameras/Yard/recordings?timezone=Europe/Stockholm", &home.kim);
    assert_eq!(days.await.body[0]["hours"], json!([{ "hour": 23, "events": 1 }]));

    let play =
        home.post("/api/v1/cameras/events/1766700000.5-abc/play", &home.kim, json!({})).await;
    assert_eq!(play.status, StatusCode::OK, "{}", play.body);
    let address = play.body["streamUrl"].as_str().unwrap().to_owned();
    // The address works without signing in, and leads nowhere but here.
    let master = home.app.call(Method::GET, &address, None, None).await;
    assert_eq!(master.status, StatusCode::OK);
    assert!(!master.body.to_string().contains("frigate"), "{}", master.body);
    let part = |name: &str| address.replace("master.m3u8", name);
    let segment = home.app.call(Method::GET, &part("seg-1-v1.m4s"), None, None).await;
    assert_eq!(segment.status, StatusCode::OK);
    let config = home.app.call(Method::GET, &part("..%2F..%2F..%2Fapi%2Fconfig"), None, None).await;
    assert_eq!(config.status, StatusCode::NOT_FOUND);

    let empty = home
        .post(
            "/api/v1/cameras/Yard/recordings/play",
            &home.kim,
            json!({ "start": 1_000_000, "end": 2_000_000 }),
        )
        .await;
    assert_eq!(empty.status, StatusCode::NOT_FOUND, "{}", empty.body);

    // Taking the permission away ends what is being watched.
    let mut without = home.settings.clone();
    without["viewers"] = json!([]);
    home.app.call(Method::PUT, "/api/v1/cameras/settings", Some(&home.admin), Some(without)).await;
    let gone = home.app.call(Method::GET, &address, None, None).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_recording_says_what_time_it_was() {
    let home = home("").await;
    let hour = json!({ "start": 1_792_886_390_000_i64, "end": 1_792_893_600_000_i64 });
    let play = home.post("/api/v1/cameras/Yard/recordings/play", &home.kim, hour).await;
    assert_eq!(play.status, StatusCode::OK, "{}", play.body);
    assert_eq!(
        play.body["parts"],
        json!([
            { "position": 0, "start": 1_792_886_390_000_i64, "duration": 20_000 },
            { "position": 20_000, "start": 1_792_890_000_000_i64, "duration": 10_000 }
        ])
    );
    assert!(!play.body.to_string().contains("media/frigate"), "{}", play.body);
    // Frigate says nothing about this one: it plays all the same.
    let event =
        home.post("/api/v1/cameras/events/1766700000.5-abc/play", &home.kim, json!({})).await;
    assert_eq!(event.status, StatusCode::OK, "{}", event.body);
    assert_eq!(event.body.get("parts"), None);
    // And it is not waited for when it never answers.
    let slow = home.post("/api/v1/cameras/events/slow/play", &home.kim, json!({}));
    let slow = tokio::time::timeout(Duration::from_secs(8), slow).await.unwrap();
    assert_eq!(slow.status, StatusCode::OK, "{}", slow.body);
    assert_eq!(slow.body.get("parts"), None);
}

#[tokio::test]
async fn signing_out_ends_the_viewing() {
    let home = home("").await;
    let play =
        home.post("/api/v1/cameras/events/1766700000.5-abc/play", &home.kim, json!({})).await;
    let address = play.body["streamUrl"].as_str().unwrap().to_owned();
    home.post("/api/v1/auth/logout", &home.kim, json!({})).await;
    let gone = home.app.call(Method::GET, &address, None, None).await;
    assert_eq!(gone.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn viewers_share_one_live_stream_that_stops_with_the_last() {
    let (streams, open, paths) = restream().await;
    let home = home(&streams).await;
    let (first, second) = tokio::join!(
        home.post("/api/v1/cameras/Yard/live", &home.kim, json!({})),
        home.post("/api/v1/cameras/Yard/live", &home.admin, json!({})),
    );
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(open.load(Ordering::SeqCst), 1);
    assert_eq!(*paths.lock().unwrap(), [format!("{streams}/Yard")]);
    // Repackaging needs no video encoder.
    assert_eq!(home.services.stream.hls_manager().unwrap().active_video_transcode_count(), 0);

    let address = first.body["streamUrl"].as_str().unwrap().to_owned();
    for name in ["index.m3u8", "init.mp4"] {
        let part = address.replace("index.m3u8", name);
        let file = home.app.call(Method::GET, &part, None, None).await;
        assert_eq!(file.status, StatusCode::OK, "{name}");
    }
    let stop = |res: &common::Res| {
        format!("/api/v1/cameras/viewings/{}", res.body["viewingId"].as_str().unwrap())
    };
    // Somebody else's viewing cannot be stopped.
    home.app.call(Method::DELETE, &stop(&first), Some(&home.admin), None).await;
    let still_there = home.app.call(Method::GET, &address, None, None).await;
    assert_eq!(still_there.status, StatusCode::OK);
    home.app.call(Method::DELETE, &stop(&first), Some(&home.kim), None).await;
    assert_eq!(
        home.app.call(Method::GET, &address, None, None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(open.load(Ordering::SeqCst), 1, "the other one still watches");
    home.app.call(Method::DELETE, &stop(&second), Some(&home.admin), None).await;
    for _ in 0..100 {
        if open.load(Ordering::SeqCst) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(open.load(Ordering::SeqCst), 0);

    let small = home.post("/api/v1/cameras/Yard/live?small=true", &home.kim, json!({})).await;
    assert_eq!(small.status, StatusCode::OK, "{}", small.body);
    assert_eq!(paths.lock().unwrap().last().unwrap(), &format!("{streams}/Yard_sub"));
    let none = home.post("/api/v1/cameras/Shed/live", &home.kim, json!({})).await;
    assert_eq!(none.status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn streams_with_their_own_sign_in_play_and_keep_the_password_here() {
    let (streams, _open, paths) = restream_for(true).await;
    let home = home(&streams).await;
    let (user, password) = STREAM_LOGIN;
    let save = async |settings: &Value| {
        let settings = Some(settings.clone());
        home.app.call(Method::PUT, "/api/v1/cameras/settings", Some(&home.admin), settings).await
    };
    let live = async || home.post("/api/v1/cameras/Yard/live", &home.kim, json!({})).await;

    // Without the name, or with a wrong password, the streams stay closed.
    let closed = live().await;
    assert_eq!(closed.status, StatusCode::SERVICE_UNAVAILABLE, "{}", closed.body);
    let mut settings = home.settings.clone();
    settings["streamUser"] = json!(user);
    let missing = save(&settings).await;
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", missing.body);
    settings["streamPassword"] = json!("wrong-for-this-test");
    assert_eq!(save(&settings).await.status, StatusCode::OK);
    let refused = live().await;
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE);
    let said = refused.body.to_string();
    assert!(!said.contains("wrong-for-this-test") && !said.contains(user), "{said}");
    assert!(paths.lock().unwrap().is_empty());

    settings["streamPassword"] = json!(password);
    let saved = save(&settings).await;
    assert_eq!(saved.body["streamUser"], user);
    assert_eq!(saved.body["hasStreamPassword"], true);
    // A password that is not typed again is kept.
    settings.as_object_mut().unwrap().remove("streamPassword");
    let kept = save(&settings).await;
    assert_eq!(kept.status, StatusCode::OK, "{}", kept.body);
    let playing = live().await;
    assert_eq!(playing.status, StatusCode::OK, "{}", playing.body);
    assert_eq!(*paths.lock().unwrap(), [format!("{streams}/Yard")]);
    let read = home.get("/api/v1/cameras/settings", &home.admin).await;
    for answer in [&saved.body, &kept.body, &playing.body, &read.body] {
        assert!(!answer.to_string().contains("p%41"), "{answer}");
    }

    // It stays with the machine it was saved for.
    settings["streamUrl"] = json!("rtsp://localhost:1");
    let elsewhere = save(&settings).await;
    assert_eq!(elsewhere.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", elsewhere.body);
    let mut trial = settings.clone();
    trial.as_object_mut().unwrap().remove("viewers");
    trial.as_object_mut().unwrap().remove("enabled");
    let trial = home.post("/api/v1/cameras/test", &home.admin, trial).await;
    assert_eq!(trial.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", trial.body);

    // Taking the name away takes the password too.
    settings["streamUrl"] = json!(streams);
    settings["streamUser"] = json!("");
    assert_eq!(save(&settings).await.body["hasStreamPassword"], false);
}
