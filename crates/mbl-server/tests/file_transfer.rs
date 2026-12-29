//! What MBL made on one server is taken along to another, where the same songs and films have
//! other numbers, folders and file names.
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Read;
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const VIDEO: &str = "youtube:Sj_9CiNkkn4";
const KARAOKE: &str = "#TITLE:First Tune\n#ARTIST:Nobody\n#MP3:PrivateName.flac\n#COVER:PrivateCover.jpg\n#BPM:240\n#GAP:1000\n: 0 4 0 La\n: 6 4 4  la\n- 12\n: 14 4 2 Lo\nE\n";
const LRC: &str = "[00:01.00]La la\n[00:03.00]Lo\n";

struct Server {
    app: TestApp,
    db: mbl_db::Db,
    admin: String,
    music: i64,
    movies: i64,
    /// The name of its folders and files.
    name: &'static str,
}

impl Server {
    async fn new(name: &'static str) -> Self {
        let (app, db, services) = Box::pin(TestApp::new_with_services()).await;
        let admin = app.setup_admin().await;
        services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
        let mut libraries = Vec::new();
        for kind in ["music", "movie"] {
            let folder = app.media_dir(&format!("{name}-{kind}"));
            let body = json!({ "name": kind, "kind": kind, "paths": [folder] });
            let made = app.call(Method::POST, "/api/v1/libraries", Some(&admin), Some(body)).await;
            libraries.push(made.body["id"].as_i64().unwrap());
        }
        let (music, movies) = (libraries[0], libraries[1]);
        Self { app, db, admin, music, movies, name }
    }

    async fn item(&self, library: i64, kind: &str, parent: Option<i64>, title: &str) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO media_items
               (library_id, kind, parent_id, title, sort_title, year, added_at, updated_at)
             VALUES (?, ?, ?, ?, ?, 1999, 100, 100) RETURNING id",
        )
        .bind(library)
        .bind(kind)
        .bind(parent)
        .bind(title)
        .bind(title)
        .fetch_one(&self.db.write)
        .await
        .unwrap()
    }

    /// A file of the item, three seconds long as far as the library knows.
    async fn file(&self, item: i64, folder: &str, ending: &str) -> (i64, PathBuf) {
        let folder = self.app.media_dir(&format!("{}-{folder}", self.name));
        let path = Path::new(&folder).join(format!("{}-{item}.{ending}", self.name));
        std::fs::write(&path, format!("content on {} of {item}", self.name)).unwrap();
        let version: i64 =
            sqlx::query_scalar("INSERT INTO media_versions (item_id) VALUES (?) RETURNING id")
                .bind(item)
                .fetch_one(&self.db.write)
                .await
                .unwrap();
        let part = sqlx::query_scalar(
            "INSERT INTO media_parts (version_id, path, size, mtime, probe, duration_ms)
             VALUES (?, ?, ?, 1, '{}', 200000) RETURNING id",
        )
        .bind(version)
        .bind(path.to_str().unwrap())
        .bind(i64::try_from(self.name.len()).unwrap() + item)
        .fetch_one(&self.db.write)
        .await
        .unwrap();
        (part, path)
    }

    async fn track(&self, album: &str, title: &str) -> (i64, PathBuf) {
        let artist = self.item(self.music, "artist", None, "Nobody").await;
        let album = self.item(self.music, "album", Some(artist), album).await;
        let track = self.item(self.music, "track", Some(album), title).await;
        (track, self.file(track, "music", "flac").await.1)
    }

    fn data(&self) -> PathBuf {
        self.app.dir.path().join("data")
    }

    async fn get(&self, token: &str, path: &str) -> Value {
        let res = self.app.call(Method::GET, path, Some(token), None).await;
        assert_eq!(res.status, StatusCode::OK, "{path}: {}", res.body);
        res.body
    }

    /// Exports and downloads the file.
    async fn export(&self, token: &str, kinds: Value) -> Vec<u8> {
        let body = json!({ "kinds": kinds });
        let res =
            self.app.call(Method::POST, "/api/v1/files/export", Some(token), Some(body)).await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.body);
        let done = self.wait(token, "export").await;
        assert_eq!(done["state"], "ready", "{done}");
        assert_eq!(done["leftOut"], 0, "{done}");
        let url = format!("/api/v1/files/export/{}", done["id"].as_str().unwrap());
        let request = Request::get(url)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let res = self.app.router.clone().oneshot(request).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(
            res.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().contains("mbl-files-")
        );
        res.into_body().collect().await.unwrap().to_bytes().to_vec()
    }

    async fn wait(&self, token: &str, which: &str) -> Value {
        for _ in 0..600 {
            let state = self.get(token, "/api/v1/files/transfers").await[which].clone();
            if state["state"] != "running" {
                return state;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("the {which} did not end");
    }

    async fn send(&self, token: &str, file: &[u8]) -> common::Res {
        self.app
            .send(
                Request::post("/api/v1/files/import")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_LENGTH, file.len())
                    .body(Body::from(file.to_vec()))
                    .unwrap(),
            )
            .await
    }

    /// Looks at the file, then imports it as `request` says.
    async fn import(&self, token: &str, file: &[u8], request: Value) -> (Value, Value) {
        let seen = self.send(token, file).await;
        assert_eq!(seen.status, StatusCode::OK, "{}", seen.body);
        let url = format!("/api/v1/files/import/{}", seen.body["id"].as_str().unwrap());
        let res = self.app.call(Method::POST, &url, Some(token), Some(request)).await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{}", res.body);
        (seen.body, self.wait(token, "import").await)
    }
}

async fn tone(codec: &str, format: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tone");
    let done = tokio::process::Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=2"])
        .args(["-c:a", codec, "-f", format])
        .arg(&file)
        .status()
        .await
        .unwrap();
    assert!(done.success());
    std::fs::read(file).unwrap()
}

/// A finished separation, as the server leaves it.
async fn separated(dir: &Path, path: &str, file: Option<&Path>) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("backing.m4a"), tone("aac", "ipod").await).unwrap();
    let meta = file.map(|f| std::fs::metadata(f).unwrap());
    let modified = meta.as_ref().map_or(0, |m| {
        let at = m.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap();
        u64::try_from(at.as_millis()).unwrap()
    });
    let stored = json!({
        "version": 2, "path": path, "size": meta.map_or(0, |m| m.len()), "modifiedMs": modified,
        "engine": "stand-in",
        "notes": [{ "startMs": 1000, "durationMs": 400, "midi": 60 }]
    });
    std::fs::write(dir.join("melody.json"), stored.to_string()).unwrap();
}

async fn record(server: &Server, token: &str, track: i64) {
    let res = server
        .app
        .send(
            Request::post(format!(
                "/api/v1/karaoke/recordings?itemId={track}&startMs=5000&withMusic=true&key=-3&score=4200"
            ))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "audio/webm")
            .body(Body::from(tone("libopus", "webm").await))
            .unwrap(),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
}

fn kind<'a>(seen: &'a Value, kind: &str) -> &'a Value {
    seen["kinds"].as_array().unwrap().iter().find(|k| k["kind"] == kind).unwrap()
}

fn all() -> Value {
    json!(["karaoke", "lyrics", "stems", "subtitles", "recordings"])
}

struct Songs {
    first: i64,
    first_file: PathBuf,
    second: i64,
    film_part: i64,
    film_file: PathBuf,
}

async fn library(server: &Server) -> Songs {
    let (first, first_file) = server.track("Songs", "First Tune").await;
    let (second, _) = server.track("Songs", "Second Tune").await;
    let film = server.item(server.movies, "movie", None, "Heat").await;
    let (film_part, film_file) = server.file(film, "movie", "mkv").await;
    Songs { first, first_file, second, film_part, film_file }
}

/// The old server, with one of everything.
async fn old_server() -> (Server, Songs, String) {
    let old = Server::new("oldplace").await;
    let anna = old.app.create_user(&old.admin, "annasofia").await;
    let songs = library(&old).await;
    std::fs::write(songs.first_file.with_extension("txt"), KARAOKE).unwrap();
    let lines = json!([{ "startMs": 1000, "endMs": 1400, "notes": [
        { "startMs": 1000, "durationMs": 400, "pitch": 2, "text": "La ", "kind": "normal" }] }]);
    for (sql, item) in [
        (
            "INSERT INTO karaoke_tracks (item_id, ultrastar, lrc, source, usdb_id, checked_at)
          VALUES (?, 1, 0, 'usdb', 77, 1)",
            songs.first,
        ),
        ("INSERT INTO lyrics_timing (item_id, offset_ms) VALUES (?, 250)", songs.second),
    ] {
        sqlx::query(sql).bind(item).execute(&old.db.write).await.unwrap();
    }
    sqlx::query(
        "INSERT INTO karaoke_made (item_id, method, made_from, lines, made_at)
         VALUES (?, 1, 'x', ?, 1)",
    )
    .bind(songs.second)
    .bind(lines.to_string())
    .execute(&old.db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO lyrics_cache (item_id, provider, synced, lyrics, fetched_at)
         VALUES (?, 'lrclib', 1, ?, 1)",
    )
    .bind(songs.second)
    .bind(LRC)
    .execute(&old.db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO online_songs (key, title, artist, duration_ms, updated_at)
         VALUES (?, 'Third Tune', 'Somebody', 166000, 1)",
    )
    .bind(VIDEO)
    .execute(&old.db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO online_karaoke_files (song_key, source, saved_at) VALUES (?, 'upload', 1)",
    )
    .bind(VIDEO)
    .execute(&old.db.write)
    .await
    .unwrap();
    let videos = old.data().join("karaoke/youtube");
    std::fs::create_dir_all(&videos).unwrap();
    std::fs::write(videos.join("Sj_9CiNkkn4.txt"), KARAOKE).unwrap();
    separated(&old.data().join("stems/youtube/Sj_9CiNkkn4"), VIDEO, None).await;
    separated(
        &old.data().join(format!("stems/{}", songs.first)),
        songs.first_file.to_str().unwrap(),
        Some(&songs.first_file),
    )
    .await;
    let subtitle = songs.film_file.with_extension("sv.srt");
    std::fs::write(&subtitle, "1\n00:00:01,000 --> 00:00:02,000\nHej\n").unwrap();
    mbl_db::repo::media::add_external_subtitle(
        &old.db,
        mbl_core::PartId(songs.film_part),
        "sv",
        None,
        subtitle.to_str().unwrap(),
    )
    .await
    .unwrap();
    record(&old, &old.admin, songs.first).await;
    record(&old, &anna, songs.second).await;
    (old, songs, anna)
}

#[tokio::test]
async fn everything_made_on_one_server_is_there_on_the_other() {
    let (old, _, _) = old_server().await;
    let counted = old.get(&old.admin, "/api/v1/files").await;
    let count = |of: &str| kind(&counted, of)["count"].as_u64().unwrap();
    let counts = ["karaoke", "lyrics", "stems", "subtitles", "recordings"].map(count);
    assert_eq!(counts, [3, 1, 2, 1, 1], "her own recording is not counted: {counted}");
    let file = old.export(&old.admin, all()).await;

    // Other numbers: something else came first here.
    let new = Server::new("newplace").await;
    new.track("Other", "Something Else").await;
    let songs = library(&new).await;
    let seen = new.send(&new.admin, &file).await.body;
    assert_eq!(seen["needs"], json!(["onlineLyrics"]), "{seen}");
    services_on(&new).await;

    let seen = new.send(&new.admin, &file).await.body;
    for (of, n) in
        [("karaoke", 3), ("lyrics", 1), ("stems", 2), ("subtitles", 1), ("recordings", 1)]
    {
        assert_eq!(kind(&seen, of)["new"], n, "{seen}");
    }
    assert_eq!((&seen["titles"], &seen["needs"]), (&json!([]), &json!([])), "{seen}");
    // Looking changes nothing.
    assert!(!songs.first_file.with_extension("txt").exists());
    let known: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM online_songs")
        .fetch_one(&new.db.read)
        .await
        .unwrap();
    assert_eq!(known, 0);

    let (_, done) = new.import(&new.admin, &file, json!({ "kinds": all() })).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["failed"], json!([]), "{done}");
    assert_eq!((&done["saved"], &done["total"]), (&json!(8), &json!(8)), "{done}");

    let admin = &new.admin;
    let sung = new.get(admin, &format!("/api/v1/items/{}/karaoke", songs.first)).await;
    assert_eq!(sung["voices"][0]["lines"].as_array().unwrap().len(), 2, "{sung}");
    let text = std::fs::read_to_string(songs.first_file.with_extension("txt")).unwrap();
    let own = songs.first_file.file_name().unwrap().to_str().unwrap();
    assert!(text.contains(&format!("#MP3:{own}")), "it names the file here: {text}");
    let from: (String, i64) =
        sqlx::query_as("SELECT source, usdb_id FROM karaoke_tracks WHERE item_id = ?")
            .bind(songs.first)
            .fetch_one(&new.db.read)
            .await
            .unwrap();
    assert_eq!(from, ("usdb".into(), 77));
    // Sung from the file that was made there, without a voice here.
    let made = new.get(admin, &format!("/api/v1/items/{}/karaoke", songs.second)).await;
    assert_eq!(made["madeWithAi"], true, "{made}");
    assert_eq!(made["voices"][0]["lines"][0]["notes"][0]["pitch"], 2);
    let lyrics = new.get(admin, &format!("/api/v1/items/{}/lyrics", songs.second)).await;
    assert_eq!((&lyrics["source"], &lyrics["offsetMs"]), (&json!("lrclib"), &json!(250)));
    assert_eq!(lyrics["lines"][0]["startMs"], 1250, "{lyrics}");
    let stems = new.get(admin, &format!("/api/v1/items/{}/karaoke/stems", songs.first)).await;
    assert_eq!((&stems["state"], &stems["notes"]), (&json!("ready"), &json!(1)), "{stems}");
    let video = new.get(admin, &format!("/api/v1/online/songs/{VIDEO}/karaoke")).await;
    assert_eq!(video["voices"][0]["lines"].as_array().unwrap().len(), 2, "{video}");
    let stems = new.get(admin, &format!("/api/v1/online/songs/{VIDEO}/karaoke/stems")).await;
    assert_eq!(stems["state"], "ready", "{stems}");
    let subtitle: (String, String) = sqlx::query_as(
        "SELECT language, external_path FROM streams WHERE part_id = ? AND kind = 'subtitle'",
    )
    .bind(songs.film_part)
    .fetch_one(&new.db.read)
    .await
    .unwrap();
    assert_eq!(subtitle.0, "sv");
    // The temporary folder can have a short name on Windows (`RUNNER~1`).
    let folder = |file: &Path| dunce::canonicalize(file.parent().unwrap()).unwrap();
    assert_eq!(folder(Path::new(&subtitle.1)), folder(&songs.film_file));
    assert!(std::fs::read_to_string(&subtitle.1).unwrap().contains("Hej"));
    let was = old.get(&old.admin, "/api/v1/karaoke/recordings?scope=mine").await;
    let is = new.get(admin, "/api/v1/karaoke/recordings?scope=mine").await;
    let (was, is) = (&was["recordings"][0], &is["recordings"][0]);
    assert_eq!(is["itemId"], songs.first);
    for same in ["createdAt", "startMs", "key", "score", "withMusic", "title"] {
        assert_eq!(is[same], was[same], "{same}");
    }
    assert_eq!(is["shared"], false);

    // A second time everything is there; only what is to be replaced is saved.
    let (seen, done) = new.import(admin, &file, json!({ "kinds": all() })).await;
    assert_eq!(kind(&seen, "karaoke")["there"], 3, "{seen}");
    assert_eq!((&done["saved"], &done["done"]), (&json!(0), &json!(8)), "{done}");
    std::fs::write(songs.first_file.with_extension("txt"), KARAOKE.replace("Lo", "Changed"))
        .unwrap();
    let replace = json!({ "kinds": all(), "replace": ["karaoke", "recordings"] });
    let (_, done) = new.import(admin, &file, replace).await;
    assert_eq!((&done["saved"], &done["failed"]), (&json!(3), &json!([])), "{done}");
    let text = std::fs::read_to_string(songs.first_file.with_extension("txt")).unwrap();
    assert!(!text.contains("Changed"));
}

/// Files MBL fetched from USDB by itself are in the database, not beside the music.
#[tokio::test]
async fn karaoke_files_fetched_by_themselves_are_taken_along() {
    let old = Server::new("oldplace").await;
    let songs = library(&old).await;
    for (key, value) in
        [("usdb_automatic", "true"), ("usdb_user", "singer"), ("usdb_password", "not-a-real-one")]
    {
        mbl_db::repo::settings::SettingsRepo::new(old.db.clone()).set(key, value).await.unwrap();
    }
    let file = Some((77, KARAOKE));
    let item = mbl_core::ItemId(songs.first);
    mbl_db::repo::usdb_automatic::save_track(&old.db, item, file, 1).await.unwrap();
    let export = old.export(&old.admin, json!(["karaoke"])).await;

    let new = Server::new("newplace").await;
    let songs = library(&new).await;
    let (_, done) = new.import(&new.admin, &export, json!({ "kinds": ["karaoke"] })).await;
    assert_eq!((&done["saved"], &done["total"]), (&json!(1), &json!(1)), "{done}");
    assert!(songs.first_file.with_extension("txt").exists());
}

/// Online lyrics are used only where an admin has turned them on.
async fn services_on(server: &Server) {
    for (key, value) in [
        ("lyrics_online_enabled", "true"),
        // Nobody answers there: what is shown came with the file.
        ("lyrics_karalyr_url", ""),
        ("lyrics_lrclib_url", "http://127.0.0.1:9"),
    ] {
        mbl_db::repo::settings::SettingsRepo::new(server.db.clone()).set(key, value).await.unwrap();
    }
}

#[tokio::test]
async fn nothing_private_is_in_the_file() {
    let (old, _, anna) = old_server().await;
    for (key, value) in [("opensubtitles_api_key", "s3cr3t-key"), ("usdb_password", "s3cr3t-word")]
    {
        mbl_db::repo::settings::SettingsRepo::new(old.db.clone()).set(key, value).await.unwrap();
    }
    for token in [&old.admin, &anna] {
        let kinds = if token == &anna { json!(["recordings"]) } else { all() };
        let file = old.export(token, kinds).await;
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
        let mut said = String::new();
        for at in 0..zip.len() {
            let mut entry = zip.by_index(at).unwrap();
            said.push_str(&entry.name().unwrap());
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            said.push_str(&String::from_utf8_lossy(&bytes));
        }
        let folder = old.app.dir.path().file_name().unwrap().to_str().unwrap();
        // Accounts, folders, file names, keys.
        for private in [
            "annasofia",
            "admin",
            folder,
            "oldplace",
            "PrivateName",
            "PrivateCover",
            "s3cr3t",
            token.as_str(),
        ] {
            assert!(!said.contains(private), "{private} is in the file");
        }
    }
}

#[tokio::test]
async fn a_singer_takes_along_their_own_recordings_and_nothing_else() {
    let (old, _, anna) = old_server().await;
    let counted = old.get(&anna, "/api/v1/files").await;
    assert_eq!(counted["kinds"].as_array().unwrap().len(), 1, "{counted}");
    let refused = old
        .app
        .call(
            Method::POST,
            "/api/v1/files/export",
            Some(&anna),
            Some(json!({ "kinds": ["karaoke"] })),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    // Nor somebody else's file.
    old.export(&old.admin, json!(["lyrics"])).await;
    let id = old.wait(&old.admin, "export").await["id"].as_str().unwrap().to_owned();
    let url = format!("/api/v1/files/export/{id}");
    assert_eq!(
        old.app.call(Method::GET, &url, Some(&anna), None).await.status,
        StatusCode::NOT_FOUND
    );

    let new = Server::new("newplace").await;
    let songs = library(&new).await;
    let bo = new.app.create_user(&new.admin, "bo").await;
    // An admin's file, with everything in it: only the recordings count.
    let everything = old.export(&old.admin, all()).await;
    let seen = new.send(&bo, &everything).await.body;
    assert_eq!(seen["kinds"].as_array().unwrap().len(), 1, "{seen}");
    let url = format!("/api/v1/files/import/{}", seen["id"].as_str().unwrap());
    let refused =
        new.app.call(Method::POST, &url, Some(&bo), Some(json!({ "kinds": ["karaoke"] }))).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    let file = old.export(&anna, json!(["recordings"])).await;
    let (_, done) = new.import(&bo, &file, json!({ "kinds": ["recordings"] })).await;
    assert_eq!(done["saved"], 1, "{done}");
    let mine = new.get(&bo, "/api/v1/karaoke/recordings?scope=mine").await;
    assert_eq!(mine["recordings"][0]["itemId"], songs.second);

    // A library he may not open is as if it were not there, and says nothing about itself.
    sqlx::query("DELETE FROM karaoke_recordings").execute(&new.db.write).await.unwrap();
    sqlx::query(
        "INSERT INTO user_library_access (user_id, library_id, created_at)
         SELECT id, ?, 0 FROM users WHERE username = 'bo'",
    )
    .bind(new.movies)
    .execute(&new.db.write)
    .await
    .unwrap();
    let seen = new.send(&bo, &file).await.body;
    assert_eq!(kind(&seen, "recordings")["notFound"], 1, "{seen}");
    assert_eq!(seen["titles"][0]["candidates"], json!([]), "{seen}");
}

#[tokio::test]
async fn an_unsure_song_waits_for_a_choice_and_damage_is_refused() {
    let old = Server::new("oldplace").await;
    let (_, file) = old.track("Songs", "First Tune").await;
    std::fs::write(file.with_extension("txt"), KARAOKE).unwrap();
    let export = old.export(&old.admin, json!(["karaoke"])).await;

    let new = Server::new("newplace").await;
    let (one, one_file) = new.track("Hits", "First Tune").await;
    let (_, two_file) = new.track("More Hits", "First Tune").await;
    let (other, _) = new.track("Hits", "Something Else").await;
    let (seen, done) = new.import(&new.admin, &export, json!({ "kinds": ["karaoke"] })).await;
    assert_eq!(kind(&seen, "karaoke")["unsure"], 1, "{seen}");
    assert_eq!(seen["titles"][0]["candidates"].as_array().unwrap().len(), 2, "{seen}");
    assert_eq!(done["saved"], 0, "nothing is guessed: {done}");
    let media = seen["titles"][0]["media"].clone();
    // Only one of the candidates can be chosen.
    let wrong = json!({ "kinds": ["karaoke"], "chosen": [{ "media": media, "itemId": other }] });
    let (_, done) = new.import(&new.admin, &export, wrong).await;
    assert_eq!(done["saved"], 0, "{done}");
    let right = json!({ "kinds": ["karaoke"], "chosen": [{ "media": media, "itemId": one }] });
    let (_, done) = new.import(&new.admin, &export, right).await;
    assert_eq!(done["saved"], 1, "{done}");
    assert!(one_file.with_extension("txt").exists());
    assert!(!two_file.with_extension("txt").exists());

    let bad = new.send(&new.admin, b"not a ZIP file").await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);
    // What was sent does not stay on the disk.
    let gone = new.app.call(Method::DELETE, "/api/v1/files/import", Some(&new.admin), None).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    assert_eq!(std::fs::read_dir(new.data().join("transfers")).unwrap().count(), 0);
}
