//! Local extras: a movie's details list its trailer, which plays like any title and stays
//! out of browsing and Continue Watching.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::{TestApp, seed_playback_fixtures};
use serde_json::json;

#[tokio::test]
async fn a_trailer_is_listed_on_its_movie_and_plays() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;

    // The trailer: an `extra` item under the movie with a copy of the movie's file.
    let library: i64 = sqlx::query_scalar("SELECT library_id FROM media_items WHERE id = ?")
        .bind(seeded.movie_id)
        .fetch_one(&db.read)
        .await
        .unwrap();
    let extra: i64 = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, extra_kind,
                                  duration_ms, added_at, updated_at)
         VALUES (?, 'extra', ?, 'Heat (1995)-trailer', 'heat (1995)-trailer', 'trailer', 6000000,
                 100, 100) RETURNING id",
    )
    .bind(library)
    .bind(seeded.movie_id)
    .fetch_one(&db.write)
    .await
    .unwrap();
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container, video_codec, audio_codec, width, height)
         VALUES (?, 'mp4', 'h264', 'aac', 1920, 1080) RETURNING id",
    )
    .bind(extra)
    .fetch_one(&db.write)
    .await
    .unwrap();
    let (path, probe, chapters): (String, String, String) =
        sqlx::query_as("SELECT path, probe, chapters FROM media_parts WHERE id = ?")
            .bind(seeded.movie_part_id)
            .fetch_one(&db.read)
            .await
            .unwrap();
    let trailer_path = path.replace("Heat (1995).mp4", "Heat (1995)-trailer.mp4");
    std::fs::copy(&path, &trailer_path).unwrap();
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, probe, chapters,
                                  part_index)
         VALUES (?, ?, 1024, 1, 6000000, ?, ?, 0)",
    )
    .bind(version)
    .bind(&trailer_path)
    .bind(&probe)
    .bind(&chapters)
    .execute(&db.write)
    .await
    .unwrap();

    let movie = app
        .call(Method::GET, &format!("/api/v1/items/{}", seeded.movie_id), Some(&admin), None)
        .await;
    assert_eq!(movie.status, StatusCode::OK, "{}", movie.body);
    let mut extras = movie.body["extras"].clone();
    assert!(extras[0]["partId"].as_i64().is_some(), "{extras}");
    extras[0].as_object_mut().unwrap().remove("partId");
    assert_eq!(
        extras,
        json!([{ "id": extra, "title": "Heat (1995)-trailer", "kind": "trailer", "durationMs": 6000000 }])
    );

    let start = app
        .call(
            Method::POST,
            "/api/v1/playback",
            Some(&admin),
            Some(json!({ "itemId": extra, "profile": "chrome", "startMs": 0 })),
        )
        .await;
    assert_eq!(start.status, StatusCode::OK, "{}", start.body);
    let session = start.body["sessionId"].as_str().unwrap().to_owned();
    let progress = app
        .call(
            Method::POST,
            &format!("/api/v1/playback/{session}/progress"),
            Some(&admin),
            Some(json!({ "positionMs": 60000, "state": "playing" })),
        )
        .await;
    assert!(progress.status.is_success(), "{}", progress.body);

    // Not a title of its own: not in the library list, the movie's children or Continue Watching.
    let browse = app
        .call(Method::GET, &format!("/api/v1/libraries/{library}/items"), Some(&admin), None)
        .await;
    assert!(!browse.body.to_string().contains("trailer"), "{}", browse.body);
    let children = app
        .call(
            Method::GET,
            &format!("/api/v1/items/{}/children", seeded.movie_id),
            Some(&admin),
            None,
        )
        .await;
    assert!(!children.body.to_string().contains("trailer"), "{}", children.body);
    let hubs = app.call(Method::GET, "/api/v1/hubs/home", Some(&admin), None).await;
    assert!(!hubs.body.to_string().contains("Heat (1995)-trailer"), "{}", hubs.body);

    // Gone file: no longer listed.
    sqlx::query("UPDATE media_parts SET missing_since = 1 WHERE path = ?")
        .bind(&trailer_path)
        .execute(&db.write)
        .await
        .unwrap();
    let movie = app
        .call(Method::GET, &format!("/api/v1/items/{}", seeded.movie_id), Some(&admin), None)
        .await;
    assert_eq!(movie.body["extras"], json!([]));
}
