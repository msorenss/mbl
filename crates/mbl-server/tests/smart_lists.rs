//! Smart collections, playlists and virtual channels: lists that fill themselves from rules.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

async fn movie(
    db: &mbl_db::Db,
    library: i64,
    title: &str,
    year: i64,
    genre: &str,
    added: i64,
) -> i64 {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, title, sort_title, year, rating, added_at, updated_at)
         VALUES (?, 'movie', ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(library)
    .bind(title)
    .bind(title.to_lowercase())
    .bind(year)
    .bind(year as f64 / 300.0)
    .bind(added)
    .bind(added)
    .fetch_one(&db.write)
    .await
    .unwrap();
    sqlx::query("INSERT OR IGNORE INTO tags (kind, name) VALUES ('genre', ?)")
        .bind(genre)
        .execute(&db.write)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO item_tags (item_id, tag_id) SELECT ?, id FROM tags WHERE kind = 'genre' AND name = ?",
    )
    .bind(id)
    .bind(genre)
    .execute(&db.write)
    .await
    .unwrap();
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container) VALUES (?, 'mp4') RETURNING id",
    )
    .bind(id)
    .fetch_one(&db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, part_index, probe)
         VALUES (?, ?, 1, 1, 600000, 0, '{}')",
    )
    .bind(version)
    .bind(format!("/media/{title}.mp4"))
    .execute(&db.write)
    .await
    .unwrap();
    id
}

fn ids(body: &serde_json::Value) -> Vec<i64> {
    body.as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().or_else(|| v["id"].as_i64()).unwrap())
        .collect()
}

#[tokio::test]
async fn smart_lists_fill_themselves_from_rules_for_each_viewer() {
    let (app, db, _services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Films", "kind": "movie", "paths": [app.media_dir("Films")] })),
        )
        .await;
    let lib_id = lib.body["id"].as_i64().unwrap();
    let alien = movie(&db, lib_id, "Alien", 1979, "Science Fiction", 100).await;
    let blade = movie(&db, lib_id, "Blade Runner", 1982, "Science Fiction", 300).await;
    let heat = movie(&db, lib_id, "Heat", 1995, "Crime", 200).await;
    let arrival = movie(&db, lib_id, "Arrival", 2016, "Science Fiction", 400).await;

    // A smart collection: science fiction before 2000, newest year first.
    let created = app
        .call(
            Method::POST,
            "/api/v1/collections",
            Some(&admin),
            Some(json!({
                "name": "Classic sci-fi",
                "isSmart": true,
                "smartFilter": r#"{"genres":["science fiction"],"yearTo":1999,"sort":"year_desc"}"#,
            })),
        )
        .await;
    assert!(created.status.is_success(), "{}", created.body);
    assert_eq!(created.body["itemCount"], 2);
    assert!(created.body["isSmart"].as_bool().unwrap());
    let coll = created.body["id"].as_i64().unwrap();
    let items = app
        .call(Method::GET, &format!("/api/v1/collections/{coll}/items"), Some(&admin), None)
        .await;
    assert_eq!(ids(&items.body), vec![blade, alien]);
    let listed = app.call(Method::GET, "/api/v1/collections", Some(&admin), None).await;
    let row = listed.body.as_array().unwrap().iter().find(|c| c["id"] == coll).unwrap().clone();
    assert_eq!(row["itemCount"], 2);

    // It fills itself: adding or ordering by hand is refused.
    let add = app
        .call(Method::POST, &format!("/api/v1/collections/{coll}/items/{heat}"), Some(&admin), None)
        .await;
    assert_eq!(add.status, StatusCode::UNPROCESSABLE_ENTITY);

    // New rules replace the old ones; bad rules are refused.
    let changed = app
        .call(
            Method::PATCH,
            &format!("/api/v1/collections/{coll}"),
            Some(&admin),
            Some(json!({"name": "Sci-fi", "smartFilter": r#"{"genres":["Science Fiction"],"sort":"title"}"#})),
        )
        .await;
    assert!(changed.status.is_success(), "{}", changed.body);
    let items = app
        .call(Method::GET, &format!("/api/v1/collections/{coll}/items"), Some(&admin), None)
        .await;
    assert_eq!(ids(&items.body), vec![alien, arrival, blade]);
    let bad = app
        .call(
            Method::PATCH,
            &format!("/api/v1/collections/{coll}"),
            Some(&admin),
            Some(json!({"name": "Sci-fi", "smartFilter": r#"{"yearFrom":2000,"yearTo":1990}"#})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // A smart playlist of unwatched films: each viewer sees their own.
    let viewer = app.create_user(&admin, "viewer").await;
    let viewer_id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = 'viewer'")
        .fetch_one(&db.read)
        .await
        .unwrap();
    sqlx::query("INSERT INTO watch_state (user_id, item_id, view_count) VALUES (?, ?, 1)")
        .bind(viewer_id)
        .bind(alien)
        .execute(&db.write)
        .await
        .unwrap();
    let playlist = app
        .call(
            Method::POST,
            "/api/v1/playlists",
            Some(&viewer),
            Some(json!({
                "name": "Not seen yet",
                "isPublic": true,
                "isSmart": true,
                "smartFilter": r#"{"kinds":["movie"],"watched":"unwatched","sort":"added_desc","limit":3}"#,
            })),
        )
        .await;
    assert!(playlist.status.is_success(), "{}", playlist.body);
    let pl = playlist.body["id"].as_i64().unwrap();
    let mine =
        app.call(Method::GET, &format!("/api/v1/playlists/{pl}/items"), Some(&viewer), None).await;
    assert_eq!(ids(&mine.body), vec![arrival, blade, heat]);
    let admins =
        app.call(Method::GET, &format!("/api/v1/playlists/{pl}/items"), Some(&admin), None).await;
    assert_eq!(ids(&admins.body), vec![arrival, blade, heat], "limit 3 for the admin too");

    // An age limit hides what the viewer may not see.
    sqlx::query("UPDATE media_items SET content_rating = 'R' WHERE id = ?")
        .bind(blade)
        .execute(&db.write)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET content_rating_ceiling = 'PG-13' WHERE id = ?")
        .bind(viewer_id)
        .execute(&db.write)
        .await
        .unwrap();
    let viewer =
        app.login("viewer", "viewer-password").await.body["token"].as_str().unwrap().to_owned();
    let limited =
        app.call(Method::GET, &format!("/api/v1/playlists/{pl}/items"), Some(&viewer), None).await;
    assert!(!ids(&limited.body).contains(&blade), "{}", limited.body);

    // A virtual channel made from the library and rules: real lengths, refreshable.
    let channel = app
        .call(
            Method::POST,
            "/api/v1/livetv/virtual-channels",
            Some(&admin),
            Some(json!({
                "name": "Sci-fi 24/7",
                "channelNumber": "300",
                "mode": "linear_loop",
                "itemIds": [],
                "rules": {"libraryIds": [lib_id], "genres": ["Science Fiction"], "sort": "year_asc"},
            })),
        )
        .await;
    assert_eq!(channel.status, StatusCode::OK, "{}", channel.body);
    let vc = channel.body["id"].as_i64().unwrap();
    let aired: Vec<i64> = channel.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["itemId"].as_i64().unwrap())
        .collect();
    assert_eq!(aired, vec![alien, blade, arrival]);
    assert_eq!(channel.body["totalDurationMs"], 1_800_000);
    assert_eq!(channel.body["rules"]["libraryIds"][0], lib_id);

    let playhead = app
        .call(
            Method::GET,
            &format!("/api/v1/livetv/virtual-channels/{vc}/playhead"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(playhead.status, StatusCode::OK);
    let up_next = playhead.body["upNext"].as_array().unwrap();
    assert_eq!(up_next.len(), 3, "the other two titles, then the current one again");
    let offset = playhead.body["offsetSecs"].as_f64().unwrap();
    let started = playhead.body["currentStartedAt"].as_i64().unwrap();
    let at = playhead.body["calculatedAt"].as_i64().unwrap();
    assert!((at - started - (offset * 1000.0) as i64).abs() <= 1);

    let interstellar = movie(&db, lib_id, "Interstellar", 2014, "Science Fiction", 500).await;
    let refreshed = app
        .call(
            Method::POST,
            &format!("/api/v1/livetv/virtual-channels/{vc}/refresh"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(refreshed.status, StatusCode::OK, "{}", refreshed.body);
    assert!(
        refreshed.body["items"].as_array().unwrap().iter().any(|i| i["itemId"] == interstellar)
    );
    let member_refresh = app
        .call(
            Method::POST,
            &format!("/api/v1/livetv/virtual-channels/{vc}/refresh"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(member_refresh.status, StatusCode::FORBIDDEN);

    // Rules that find nothing make no channel; a fixed list cannot be refreshed.
    let empty = app
        .call(
            Method::POST,
            "/api/v1/livetv/virtual-channels",
            Some(&admin),
            Some(
                json!({"name": "Nothing", "channelNumber": "301", "mode": "shuffle", "itemIds": [],
                        "rules": {"genres": ["Western"]}}),
            ),
        )
        .await;
    assert_eq!(empty.status, StatusCode::UNPROCESSABLE_ENTITY);
    let fixed = app
        .call(
            Method::POST,
            "/api/v1/livetv/virtual-channels",
            Some(&admin),
            Some(json!({"name": "Heat only", "channelNumber": "302", "mode": "linear_loop", "itemIds": [heat]})),
        )
        .await;
    let fixed_id = fixed.body["id"].as_i64().unwrap();
    let cannot = app
        .call(
            Method::POST,
            &format!("/api/v1/livetv/virtual-channels/{fixed_id}/refresh"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(cannot.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Deleting a channel takes its guide entry too.
    let deleted = app
        .call(
            Method::DELETE,
            &format!("/api/v1/livetv/virtual-channels/{fixed_id}"),
            Some(&admin),
            None,
        )
        .await;
    assert!(deleted.body["success"].as_bool().unwrap());
    let left: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM channels WHERE channel_number = '302'")
            .fetch_one(&db.read)
            .await
            .unwrap();
    assert_eq!(left, 0);
}
