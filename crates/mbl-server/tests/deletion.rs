//! Deleting media from disk: a preview lists what goes, only admins may delete, and the files,
//! folders and catalogue entries go together.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

async fn insert(
    db: &mbl_db::Db,
    library: i64,
    kind: &str,
    parent: Option<i64>,
    title: &str,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, added_at, updated_at)
         VALUES (?, ?, ?, ?, ?, 100, 100) RETURNING id",
    )
    .bind(library)
    .bind(kind)
    .bind(parent)
    .bind(title)
    .bind(title.to_lowercase())
    .fetch_one(&db.write)
    .await
    .unwrap()
}

async fn add_file(db: &mbl_db::Db, item: i64, path: &Path, bytes: usize) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, vec![0u8; bytes]).unwrap();
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container) VALUES (?, 'mkv') RETURNING id",
    )
    .bind(item)
    .fetch_one(&db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, probe, part_index) VALUES (?, ?, ?, 1, '{}', 0)",
    )
    .bind(version)
    .bind(path.to_str().unwrap())
    .bind(bytes as i64)
    .execute(&db.write)
    .await
    .unwrap();
}

async fn count(db: &mbl_db::Db, id: i64) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM media_items WHERE id = ?")
        .bind(id)
        .fetch_one(&db.read)
        .await
        .unwrap()
}

#[tokio::test]
async fn episodes_seasons_and_shows_are_deleted_from_disk_after_a_preview() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let root = app.media_dir("Shows");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Shows", "kind": "show", "paths": [root] })),
        )
        .await;
    assert_eq!(lib.status, StatusCode::CREATED, "{}", lib.body);
    let library = lib.body["id"].as_i64().unwrap();
    let root = Path::new(&root);

    let show = insert(&db, library, "show", None, "Dark").await;
    let s1 = insert(&db, library, "season", Some(show), "Season 1").await;
    let s2 = insert(&db, library, "season", Some(show), "Season 2").await;
    let e1 = insert(&db, library, "episode", Some(s1), "Secrets").await;
    let e2 = insert(&db, library, "episode", Some(s1), "Lies").await;
    let e3 = insert(&db, library, "episode", Some(s2), "Beginnings").await;
    add_file(&db, e1, &root.join("Dark/Season 1/Dark S01E01.mkv"), 100).await;
    add_file(&db, e2, &root.join("Dark/Season 1/Dark S01E02.mkv"), 200).await;
    add_file(&db, e3, &root.join("Dark/Season 2/Dark S02E01.mkv"), 300).await;
    std::fs::write(root.join("Dark/Season 1/Dark S01E01.nfo"), b"x").unwrap();
    std::fs::write(root.join("Dark/tvshow.nfo"), b"x").unwrap();
    std::fs::write(root.join("Dark/poster.jpg"), b"xx").unwrap();

    // Only admins.
    let viewer = app.create_user(&admin, "viewer").await;
    let refused =
        app.call(Method::GET, &format!("/api/v1/items/{e1}/deletion"), Some(&viewer), None).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let refused =
        app.call(Method::DELETE, &format!("/api/v1/items/{e1}"), Some(&viewer), None).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    // One episode: its file and NFO, not the folder.
    let plan =
        app.call(Method::GET, &format!("/api/v1/items/{e1}/deletion"), Some(&admin), None).await;
    assert_eq!(plan.status, StatusCode::OK, "{}", plan.body);
    assert_eq!(plan.body["fileCount"], 2);
    assert_eq!(plan.body["bytes"], 101);
    assert_eq!(plan.body["items"], 1);
    assert_eq!(plan.body["folders"], json!([]));
    assert!(plan.body.get("blocked").is_none());
    assert!(root.join("Dark/Season 1/Dark S01E01.mkv").exists(), "a preview removes nothing");

    let done = app.call(Method::DELETE, &format!("/api/v1/items/{e1}"), Some(&admin), None).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(done.body, json!({ "items": 1, "files": 2, "bytes": 101, "unmonitored": false }));
    assert!(!root.join("Dark/Season 1/Dark S01E01.mkv").exists());
    assert!(root.join("Dark/Season 1/Dark S01E02.mkv").exists());
    assert_eq!(count(&db, e1).await, 0);
    assert_eq!(count(&db, s1).await, 1);

    // A season whose folder has only its own media goes whole; the show stays.
    let plan =
        app.call(Method::GET, &format!("/api/v1/items/{s2}/deletion"), Some(&admin), None).await;
    assert_eq!(plan.body["items"], 2);
    let folders = plan.body["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 1, "{}", plan.body);
    assert!(
        Path::new(folders[0].as_str().unwrap()).ends_with(Path::new("Dark").join("Season 2")),
        "{}",
        plan.body
    );
    let done = app.call(Method::DELETE, &format!("/api/v1/items/{s2}"), Some(&admin), None).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert!(!root.join("Dark/Season 2").exists());
    assert_eq!(count(&db, s2).await, 0);
    assert_eq!(count(&db, show).await, 1);

    // The last episode: its season and show go from the catalogue too, folders stay.
    let done = app.call(Method::DELETE, &format!("/api/v1/items/{e2}"), Some(&admin), None).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(done.body["items"], 3);
    assert_eq!(count(&db, show).await, 0);
    assert!(!root.join("Dark/Season 1").exists(), "the empty season folder is removed");
    assert!(root.join("Dark/tvshow.nfo").exists());
    assert!(root.exists());
}

#[tokio::test]
async fn a_whole_show_and_refusals() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let root_s = app.media_dir("Shows");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Shows", "kind": "show", "paths": [root_s] })),
        )
        .await;
    let library = lib.body["id"].as_i64().unwrap();
    let root = Path::new(&root_s);

    let show = insert(&db, library, "show", None, "Dark").await;
    let season = insert(&db, library, "season", Some(show), "Season 1").await;
    let episode = insert(&db, library, "episode", Some(season), "Secrets").await;
    add_file(&db, episode, &root.join("Dark/Season 1/Dark S01E01.mkv"), 100).await;
    std::fs::write(root.join("Dark/tvshow.nfo"), b"x").unwrap();

    // A file outside the library folders: refused, nothing touched.
    let outside = tempfile::tempdir().unwrap();
    let stray = insert(&db, library, "movie", None, "Stray").await;
    add_file(&db, stray, &outside.path().join("Stray.mkv"), 10).await;
    let plan =
        app.call(Method::GET, &format!("/api/v1/items/{stray}/deletion"), Some(&admin), None).await;
    assert!(plan.body["blocked"].is_string(), "{}", plan.body);
    let refused =
        app.call(Method::DELETE, &format!("/api/v1/items/{stray}"), Some(&admin), None).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert!(outside.path().join("Stray.mkv").exists());
    assert_eq!(count(&db, stray).await, 1);

    // The whole show: its folder with the NFO goes, the library folder stays.
    let plan =
        app.call(Method::GET, &format!("/api/v1/items/{show}/deletion"), Some(&admin), None).await;
    assert_eq!(plan.body["items"], 3);
    assert_eq!(plan.body["fileCount"], 2);
    let done = app.call(Method::DELETE, &format!("/api/v1/items/{show}"), Some(&admin), None).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert!(!root.join("Dark").exists());
    assert!(root.exists());
    assert_eq!(count(&db, episode).await, 0);
}

type Puts = std::sync::Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>>;

/// A fake Radarr + Sonarr on one address: The Matrix (TMDB 603) refuses changes, Dark (TMDB
/// 70523) has two seasons and episode S01E01.
async fn fake_arr() -> (String, Puts) {
    use axum::routing::{get, put};
    use axum::{Json, Router};
    let puts: Puts = std::sync::Arc::default();
    let record = |path: &'static str, puts: Puts| {
        move |Json(body): Json<serde_json::Value>| async move {
            puts.lock().unwrap().push((path.to_owned(), body));
            StatusCode::ACCEPTED
        }
    };
    let router = Router::new()
        .route(
            "/api/v3/movie",
            get(|| async {
                Json(json!([{ "id": 9, "title": "The Matrix", "tmdbId": 603, "monitored": true }]))
            }),
        )
        .route("/api/v3/movie/9", put(|| async { StatusCode::INTERNAL_SERVER_ERROR }))
        .route(
            "/api/v3/series",
            get(|| async {
                Json(json!([{ "id": 3, "title": "Dark", "tmdbId": 70523, "monitored": true,
                    "seasons": [{ "seasonNumber": 1, "monitored": true },
                                { "seasonNumber": 2, "monitored": true }] }]))
            }),
        )
        .route("/api/v3/series/3", put(record("series", puts.clone())))
        .route(
            "/api/v3/episode",
            get(|| async {
                Json(json!([{ "id": 30, "seasonNumber": 1, "episodeNumber": 2 },
                            { "id": 31, "seasonNumber": 1, "episodeNumber": 1 }]))
            }),
        )
        .route("/api/v3/episode/monitor", put(record("episode", puts.clone())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (format!("http://{addr}"), puts)
}

#[tokio::test]
async fn sonarr_and_radarr_stop_monitoring_or_nothing_is_deleted() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let (url, puts) = fake_arr().await;
    for service in ["radarr", "sonarr"] {
        let res = app
            .call(
                Method::PUT,
                &format!("/api/v1/requests/arr/{service}"),
                Some(&admin),
                Some(json!({ "enabled": false, "url": url, "apiKey": "secret", "rootFolder": "" })),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    }
    let root_s = app.media_dir("Shows");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Shows", "kind": "show", "paths": [root_s] })),
        )
        .await;
    let library = lib.body["id"].as_i64().unwrap();
    let root = Path::new(&root_s);

    let show = insert(&db, library, "show", None, "Dark").await;
    let s1 = insert(&db, library, "season", Some(show), "Season 1").await;
    let s2 = insert(&db, library, "season", Some(show), "Season 2").await;
    let e1 = insert(&db, library, "episode", Some(s1), "Secrets").await;
    let e3 = insert(&db, library, "episode", Some(s2), "Beginnings").await;
    let matrix = insert(&db, library, "movie", None, "The Matrix").await;
    for (id, idx, parent_idx, tmdb) in [
        (show, None, None, Some(70523)),
        (s1, Some(1), None, None),
        (s2, Some(2), None, None),
        (e1, Some(1), Some(1), None),
        (e3, Some(1), Some(2), None),
        (matrix, None, None, Some(603)),
    ] {
        sqlx::query("UPDATE media_items SET idx = ?, parent_idx = ?, tmdb_id = ? WHERE id = ?")
            .bind(idx)
            .bind(parent_idx)
            .bind(tmdb)
            .bind(id)
            .execute(&db.write)
            .await
            .unwrap();
    }
    add_file(&db, e1, &root.join("Dark/Season 1/Dark S01E01.mkv"), 10).await;
    add_file(&db, e3, &root.join("Dark/Season 2/Dark S02E01.mkv"), 10).await;
    add_file(&db, matrix, &root.join("The Matrix/The Matrix.mkv"), 10).await;

    let plan =
        app.call(Method::GET, &format!("/api/v1/items/{e1}/deletion"), Some(&admin), None).await;
    assert_eq!(
        plan.body["downloadService"],
        json!({ "service": "sonarr", "title": "Dark", "scope": "episode" })
    );

    let done = app
        .call(Method::DELETE, &format!("/api/v1/items/{e1}?unmonitor=true"), Some(&admin), None)
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(done.body["unmonitored"], true);
    assert_eq!(
        puts.lock().unwrap().last().unwrap(),
        &("episode".to_owned(), json!({ "episodeIds": [31], "monitored": false }))
    );

    // A season: only that season stops being monitored, the show stays monitored.
    let done = app
        .call(Method::DELETE, &format!("/api/v1/items/{s2}?unmonitor=true"), Some(&admin), None)
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    let (path, series) = puts.lock().unwrap().last().unwrap().clone();
    assert_eq!(path, "series");
    assert_eq!(series["monitored"], true);
    assert_eq!(series["seasons"][0]["monitored"], true);
    assert_eq!(series["seasons"][1]["monitored"], false);

    // Radarr refuses: nothing is deleted. Without unmonitoring it goes.
    let plan = app
        .call(Method::GET, &format!("/api/v1/items/{matrix}/deletion"), Some(&admin), None)
        .await;
    assert_eq!(plan.body["downloadService"]["service"], "radarr");
    let refused = app
        .call(Method::DELETE, &format!("/api/v1/items/{matrix}?unmonitor=true"), Some(&admin), None)
        .await;
    assert_eq!(refused.status, StatusCode::SERVICE_UNAVAILABLE, "{}", refused.body);
    assert!(root.join("The Matrix/The Matrix.mkv").exists());
    assert_eq!(count(&db, matrix).await, 1);
    let done =
        app.call(Method::DELETE, &format!("/api/v1/items/{matrix}"), Some(&admin), None).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(done.body["unmonitored"], false);
    assert!(!root.join("The Matrix").exists());
}
