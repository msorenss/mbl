#![allow(clippy::unwrap_used)]

//! The karaoke song book (K7 Y6b): what the sweep finds beside tracks, where the notes came
//! from, and that a file MBL saved keeps its source.

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use serde_json::{Value, json};

async fn insert_item(
    db: &mbl_db::Db,
    lib: i64,
    kind: &str,
    parent: Option<i64>,
    title: &str,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, duration_ms, added_at, updated_at)
         VALUES (?, ?, ?, ?, lower(?), 5000, 100, 100) RETURNING id",
    )
    .bind(lib)
    .bind(kind)
    .bind(parent)
    .bind(title)
    .bind(title)
    .fetch_one(&db.write)
    .await
    .unwrap()
}

async fn add_file(db: &mbl_db::Db, item: i64, path: &std::path::Path) {
    std::fs::write(path, b"not really audio").unwrap();
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container, audio_codec) VALUES (?, 'mp3', 'mp3') RETURNING id",
    )
    .bind(item)
    .fetch_one(&db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, probe, part_index)
         VALUES (?, ?, 16, 1, 5000, '{}', 0)",
    )
    .bind(version)
    .bind(path.to_str().unwrap())
    .execute(&db.write)
    .await
    .unwrap();
}

const PACK: &str = "#TITLE:Made Up\n#ARTIST:Nobody\n#EDITION:SingStar 80s\n#CREATOR:Someone\n#MP3:audio.mp3\n#BPM:300\n#GAP:0\n: 0 4 0 la\n: 4 4 2 lo\nE\n";
const UPLOAD: &str =
    "#TITLE:Tune\n#ARTIST:Band\n#EDITION:[SC]-Songs\n#MP3:x.mp3\n#BPM:300\n#GAP:0\n: 0 4 0 la\nE\n";

fn song<'a>(book: &'a Value, title: &str) -> &'a Value {
    book["songs"].as_array().unwrap().iter().find(|s| s["title"] == title).unwrap_or(&Value::Null)
}

#[tokio::test]
async fn the_song_book_lists_what_can_be_sung_and_where_the_notes_came_from() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let guest = app.create_user(&admin, "guest").await;
    let music = std::path::PathBuf::from(app.media_dir("Music"));
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [music] })),
        )
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let artist = insert_item(&db, lib, "artist", None, "Nobody").await;
    let album = insert_item(&db, lib, "album", Some(artist), "Album").await;

    // A song pack: `audio.mp3` with the karaoke file named after the song.
    let pack = music.join("Nobody - Made Up");
    std::fs::create_dir_all(&pack).unwrap();
    let made_up = insert_item(&db, lib, "track", Some(album), "Made Up").await;
    add_file(&db, made_up, &pack.join("audio.mp3")).await;
    std::fs::write(pack.join("Nobody - Made Up.txt"), PACK).unwrap();
    // Timed lyrics beside a track, a track with nothing, and one that gets an upload.
    let folder = music.join("Album");
    std::fs::create_dir_all(&folder).unwrap();
    let timed = insert_item(&db, lib, "track", Some(album), "Timed").await;
    add_file(&db, timed, &folder.join("01 Timed.mp3")).await;
    std::fs::write(folder.join("01 Timed.lrc"), "[00:01.00]Hello\n[00:02.00]World\n").unwrap();
    let silent = insert_item(&db, lib, "track", Some(album), "Silent").await;
    add_file(&db, silent, &folder.join("02 Silent.mp3")).await;
    let tune = insert_item(&db, lib, "track", Some(album), "Tune").await;
    add_file(&db, tune, &folder.join("03 Tune.mp3")).await;

    services.song_book.sweep_and_wait().await.unwrap();
    let book = app.call(Method::GET, "/api/v1/karaoke/book", Some(&guest), None).await;
    assert_eq!(book.status, StatusCode::OK, "{:?}", book.body);
    assert_eq!(book.body["songs"].as_array().unwrap().len(), 2, "{:?}", book.body);
    let pack_song = song(&book.body, "Made Up");
    assert_eq!(pack_song["kind"], "track");
    assert_eq!(pack_song["itemId"], made_up);
    assert_eq!(pack_song["artist"], "Nobody");
    assert_eq!(pack_song["notes"]["source"], "folder");
    assert_eq!(pack_song["notes"]["edition"], "SingStar 80s");
    assert_eq!(pack_song["notes"]["creator"], "Someone");
    assert_eq!(pack_song["lyrics"], json!({ "source": "karaoke", "synced": true }));
    let lrc_song = song(&book.body, "Timed");
    assert!(lrc_song.get("notes").is_none(), "{lrc_song:?}");
    assert_eq!(lrc_song["lyrics"], json!({ "source": "lrc", "synced": true }));
    assert!(song(&book.body, "Silent").is_null());

    // An uploaded file shows at once, and a later sweep keeps where it came from.
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/v1/items/{tune}/karaoke/file"))
        .header(header::AUTHORIZATION, format!("Bearer {admin}"))
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from(UPLOAD))
        .unwrap();
    assert_eq!(app.send(req).await.status, StatusCode::OK);
    let book = app.call(Method::GET, "/api/v1/karaoke/book", Some(&guest), None).await;
    let uploaded = song(&book.body, "Tune");
    assert_eq!(uploaded["notes"]["source"], "upload", "{:?}", book.body);
    assert_eq!(uploaded["notes"]["edition"], "[SC]-Songs");
    services.song_book.sweep_and_wait().await.unwrap();
    let book = app.call(Method::GET, "/api/v1/karaoke/book", Some(&guest), None).await;
    assert_eq!(song(&book.body, "Tune")["notes"]["source"], "upload");
    assert_eq!(book.body["sweeping"], false);
    assert!(book.body["sweptAtMs"].as_i64().unwrap() > 0);

    // A file taken away is gone from the book after the next sweep.
    std::fs::remove_file(pack.join("Nobody - Made Up.txt")).unwrap();
    services.song_book.sweep_and_wait().await.unwrap();
    let book = app.call(Method::GET, "/api/v1/karaoke/book", Some(&guest), None).await;
    assert!(song(&book.body, "Made Up").is_null(), "{:?}", book.body);

    // Only admins start a sweep.
    let res = app.call(Method::POST, "/api/v1/karaoke/book/sweep", Some(&guest), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::POST, "/api/v1/karaoke/book/sweep", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
}
