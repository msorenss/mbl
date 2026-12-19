#![allow(clippy::unwrap_used)]

mod common;

use std::io::Cursor;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use serde_json::json;

fn write_png(path: &std::path::Path) {
    let img =
        image::RgbaImage::from_fn(400, 600, |x, _| image::Rgba([(x % 255) as u8, 40, 90, 255]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    std::fs::write(path, out).unwrap();
}

/// Library + movie item + one local poster artwork; returns (admin token, artwork id, library id).
async fn seed(app: &TestApp) -> (String, i64, i64) {
    let admin = app.setup_admin().await;
    let root = app.media_dir("Movies");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "M", "kind": "movie", "paths": [root] })),
        )
        .await;
    let lib_id = lib.body["id"].as_i64().unwrap();
    let poster = app.dir.path().join("media/Movies/poster.png");
    write_png(&poster);

    let db_path = app.dir.path().join("data/mbl.db");
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", db_path.display())).await.unwrap();
    let item: i64 = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, title, sort_title, added_at, updated_at)
         VALUES (?, 'movie', 'Heat', 'heat', 0, 0) RETURNING id",
    )
    .bind(lib_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let art: i64 = sqlx::query_scalar(
        "INSERT INTO artwork (item_id, kind, source_url, selected) VALUES (?, 'poster', ?, 1) RETURNING id",
    )
    .bind(item)
    .bind(format!("file:{}", poster.display()))
    .fetch_one(&pool)
    .await
    .unwrap();
    pool.close().await;
    (admin, art, lib_id)
}

#[tokio::test]
async fn serves_resized_artwork_with_caching_headers() {
    let app = TestApp::new().await;
    let (admin, art, _) = seed(&app).await;

    let res = app
        .send(
            Request::get(format!("/api/v1/images/{art}?w=300"))
                .header(header::AUTHORIZATION, format!("Bearer {admin}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.headers[header::CONTENT_TYPE], "image/jpeg");
    let etag = res.headers[header::ETAG].to_str().unwrap().to_owned();
    assert!(etag.contains("-320-80"), "width snapped to 320: {etag}");

    let again = app
        .send(
            Request::get(format!("/api/v1/images/{art}?w=300"))
                .header(header::AUTHORIZATION, format!("Bearer {admin}"))
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);

    let hash = etag.trim_matches('"').split('-').next().unwrap().to_owned();
    let immutable = app
        .send(
            Request::get(format!("/api/v1/images/{art}?w=300&v={hash}"))
                .header(header::AUTHORIZATION, format!("Bearer {admin}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert!(immutable.headers[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
}

#[tokio::test]
async fn requires_auth_and_hides_unknown_ids() {
    let app = TestApp::new().await;
    let (admin, art, _) = seed(&app).await;
    let anon = app.call(Method::GET, &format!("/api/v1/images/{art}"), None, None).await;
    assert_eq!(anon.status, StatusCode::UNAUTHORIZED);
    let missing = app.call(Method::GET, "/api/v1/images/9999", Some(&admin), None).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn cast_photos_are_served_by_mbl_to_people_who_can_see_the_title() {
    let app = TestApp::new().await;
    let (admin, art, lib) = seed(&app).await;
    // Store a picture through the artwork route; the person's photo reuses its original, so
    // the test never reaches TMDB.
    let res =
        app.call(Method::GET, &format!("/api/v1/images/{art}?w=300"), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK);

    let db_path = app.dir.path().join("data/mbl.db");
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", db_path.display())).await.unwrap();
    let hash: String = sqlx::query_scalar("SELECT local_hash FROM artwork WHERE id = ?")
        .bind(art)
        .fetch_one(&pool)
        .await
        .unwrap();
    let item: i64 = sqlx::query_scalar("SELECT item_id FROM artwork WHERE id = ?")
        .bind(art)
        .fetch_one(&pool)
        .await
        .unwrap();
    let al: i64 = sqlx::query_scalar(
        "INSERT INTO people (name, thumb_url, photo_hash, photo_source)
         VALUES ('Al Pacino', 'https://image.tmdb.org/t/p/original/al.jpg', ?,
                 'https://image.tmdb.org/t/p/h632/al.jpg') RETURNING id",
    )
    .bind(&hash)
    .fetch_one(&pool)
    .await
    .unwrap();
    // A photo from an NFO file pointing elsewhere is never fetched by the server.
    let local: i64 = sqlx::query_scalar(
        "INSERT INTO people (name, thumb_url) VALUES ('Local', 'http://192.168.1.2/x.jpg') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    for (person, ord) in [(al, 0), (local, 1)] {
        sqlx::query(
            "INSERT INTO item_people (item_id, person_id, role, ord) VALUES (?, ?, 'actor', ?)",
        )
        .bind(item)
        .bind(person)
        .bind(ord)
        .execute(&pool)
        .await
        .unwrap();
    }
    pool.close().await;

    let detail = app.call(Method::GET, &format!("/api/v1/items/{item}"), Some(&admin), None).await;
    let people = detail.body["people"].as_array().unwrap();
    assert_eq!(people[0]["id"], al);
    assert_eq!(people[0]["photo"], true);
    assert_eq!(people[1]["photo"], false);

    let res = app
        .call(Method::GET, &format!("/api/v1/people/{al}/photo?w=150"), Some(&admin), None)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.headers[header::CONTENT_TYPE], "image/jpeg");
    assert!(res.headers[header::ETAG].to_str().unwrap().contains(&hash));
    let res =
        app.call(Method::GET, &format!("/api/v1/people/{local}/photo"), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = app.call(Method::GET, "/api/v1/people/999999/photo", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = app.call(Method::GET, &format!("/api/v1/people/{al}/photo"), None, None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);

    // Someone who may not see the library does not get the photo either.
    let other = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Other", "kind": "movie", "paths": [app.media_dir("Other")] })),
        )
        .await;
    let other = other.body["id"].as_i64().unwrap();
    assert_ne!(other, lib);
    let res = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(&admin),
            Some(json!({ "username": "kid", "password": "kid-password", "libraryIds": [other] })),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
    let kid = app.login("kid", "kid-password").await.body["token"].as_str().unwrap().to_owned();
    let res = app.call(Method::GET, &format!("/api/v1/people/{al}/photo"), Some(&kid), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

/// A song played for a Cast receiver or speaker gets a link to its album's cover that works
/// without a sign-in (the stream token), and only for that file.
#[tokio::test]
async fn a_song_for_cast_carries_its_albums_cover_with_the_stream_token() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let root = app.media_dir("Music");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [root] })),
        )
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let dir = app.dir.path().join("media/Music/ABBA/Arrival");
    std::fs::create_dir_all(&dir).unwrap();
    let cover = dir.join("cover.png");
    write_png(&cover);
    let song = dir.join("01 - Song.mp3");
    std::fs::write(&song, vec![0xff_u8; 4096]).unwrap();

    let db_path = app.dir.path().join("data/mbl.db");
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", db_path.display())).await.unwrap();
    let insert = |kind: &'static str, parent: Option<i64>, title: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, duration_ms, added_at, updated_at)
                 VALUES (?, ?, ?, ?, lower(?), 15000, 0, 0) RETURNING id",
            )
            .bind(lib)
            .bind(kind)
            .bind(parent)
            .bind(title)
            .bind(title)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let artist = insert("artist", None, "ABBA").await;
    let album = insert("album", Some(artist), "Arrival").await;
    let track = insert("track", Some(album), "Song").await;
    sqlx::query(
        "INSERT INTO artwork (item_id, kind, source_url, selected) VALUES (?, 'poster', ?, 1)",
    )
    .bind(album)
    .bind(format!("file:{}", cover.display()))
    .execute(&pool)
    .await
    .unwrap();
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container, audio_codec) VALUES (?, 'mp3', 'mp3') RETURNING id",
    )
    .bind(track)
    .fetch_one(&pool)
    .await
    .unwrap();
    let probe = json!({
        "container": "mp3", "durationMs": 15_000, "size": 4096,
        "streams": [{ "index": 0, "kind": "audio", "codec": "mp3", "default": true,
                      "forced": false, "channels": 2, "interlaced": false }],
        "chapters": []
    });
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, probe, part_index)
         VALUES (?, ?, 4096, 1, 15000, ?, 0)",
    )
    .bind(version)
    .bind(song.to_str().unwrap())
    .bind(probe.to_string())
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;

    let start = app
        .call(
            Method::POST,
            "/api/v1/playback",
            Some(&admin),
            Some(json!({ "itemId": track, "profile": "cast-safe-720" })),
        )
        .await;
    assert_eq!(start.status, StatusCode::OK, "{}", start.body);
    assert_eq!(start.body["hasVideo"], false);
    let cover_url = start.body["coverUrl"].as_str().unwrap().to_owned();
    assert!(cover_url.contains("/api/v1/stream/cover/"), "{cover_url}");
    assert!(cover_url.contains("token="), "{cover_url}");
    let path = cover_url.find("/api/").map(|i| &cover_url[i..]).unwrap().to_owned();

    // No sign-in: the stream token is enough, as for the receiver's segments.
    let res = app.send(Request::get(&path).body(Body::empty()).unwrap()).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.headers[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(res.headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");

    // A wrong token, or the token for another file, opens nothing.
    let (base, _) = path.split_once("?token=").unwrap();
    let res =
        app.send(Request::get(format!("{base}?token=nonsense")).body(Body::empty()).unwrap()).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    let token = path.split_once("?token=").unwrap().1;
    let res = app
        .send(
            Request::get(format!("/api/v1/stream/cover/999999?token={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_ne!(res.status, StatusCode::OK);
}
