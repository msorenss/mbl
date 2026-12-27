//! User preferences: the edited menu is saved per user and validated.

#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

#[tokio::test]
async fn the_menu_layout_is_saved_per_user() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;

    let res = app.call(Method::GET, "/api/v1/users/me/preferences", Some(&admin), None).await;
    assert_eq!(res.body["navOrder"], json!([]));
    assert_eq!(res.body["hiddenNav"], json!([]));
    assert_eq!(res.body["startPage"], "/");

    let res = app
        .call(
            Method::PATCH,
            "/api/v1/users/me/preferences",
            Some(&admin),
            Some(json!({"navOrder": ["/livetv", " /search", "/livetv"], "hiddenNav": ["/webtv"], "startPage": "/karaoke"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    // Trimmed and without duplicates.
    assert_eq!(res.body["navOrder"], json!(["/livetv", "/search"]));
    assert_eq!(res.body["hiddenNav"], json!(["/webtv"]));
    assert_eq!(res.body["startPage"], "/karaoke");
    // Other preferences are untouched; another user has their own menu.
    assert_eq!(res.body["theme"], "dark");
    let res = app.call(Method::GET, "/api/v1/users/me/preferences", Some(&viewer), None).await;
    assert_eq!(res.body["hiddenNav"], json!([]));
    assert_eq!(res.body["startPage"], "/");

    for bad in [
        json!({"hiddenNav": ["livetv"]}),
        json!({"navOrder": ["/a b"]}),
        json!({"startPage": ""}),
        json!({"startPage": "https://example.org"}),
        json!({"startPage": " //example.org"}),
        json!({"startPage": "/\\example.org"}),
    ] {
        let res =
            app.call(Method::PATCH, "/api/v1/users/me/preferences", Some(&admin), Some(bad)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    }
}

#[tokio::test]
async fn saved_servers_are_cleaned_and_bad_addresses_refused() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let res = app.call(Method::GET, "/api/v1/users/me/preferences", Some(&admin), None).await;
    assert_eq!(res.body["savedServers"], json!([]));
    let res = app
        .call(
            Method::PATCH,
            "/api/v1/users/me/preferences",
            Some(&admin),
            Some(json!({"savedServers": [
                {"name": " Cabin ", "url": "http://10.0.0.2:8420/"},
                {"name": "Again", "url": "HTTP://10.0.0.2:8420"},
                {"name": "Work", "url": "https://mbl.example.com"}
            ]})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(
        res.body["savedServers"],
        json!([
            {"name": "Cabin", "url": "http://10.0.0.2:8420"},
            {"name": "Work", "url": "https://mbl.example.com"}
        ])
    );
    for url in
        ["ftp://x.se", "http://user:pw@x.se", "http://x.se/path", "javascript:alert(1)", "x.se"]
    {
        let res = app
            .call(
                Method::PATCH,
                "/api/v1/users/me/preferences",
                Some(&admin),
                Some(json!({"savedServers": [{"name": "Bad", "url": url}]})),
            )
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{url}: {}", res.body);
    }
}

#[tokio::test]
async fn library_sorting_is_merged_per_library_and_user() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let mut ids = Vec::new();
    for name in ["Films", "Series"] {
        let folder = app.media_dir(name);
        let res = app
            .call(
                Method::POST,
                "/api/v1/libraries",
                Some(&admin),
                Some(json!({"name": name, "kind": "movie", "paths": [folder]})),
            )
            .await;
        assert!(res.status.is_success(), "{}", res.body);
        ids.push(res.body["id"].to_string());
    }
    let (films, series) = (&ids[0], &ids[1]);
    let set = async |sorts: serde_json::Value| {
        app.call(
            Method::PATCH,
            "/api/v1/users/me/preferences",
            Some(&admin),
            Some(json!({"librarySort": sorts})),
        )
        .await
    };
    let newest = json!({"field": "added", "order": "desc"});
    let oldest = json!({"field": "year", "order": "asc"});

    assert_eq!(set(json!({films: newest})).await.body["librarySort"], json!({films: newest}));
    // The other library keeps its sorting, and one that does not exist is left out.
    let res = set(json!({series: oldest, "987654": newest})).await;
    assert_eq!(res.body["librarySort"], json!({films: newest, series: oldest}));
    // Back to titles from A: nothing to remember.
    let res = set(json!({films: {"field": "title", "order": "asc"}})).await;
    assert_eq!(res.body["librarySort"], json!({series: oldest}));

    for bad in [
        json!({films: {"field": "addedAt", "order": "desc"}}),
        json!({films: {"field": "added", "order": "down"}}),
        json!({"films": newest}),
    ] {
        let res = set(bad.clone()).await;
        assert!(res.status.is_client_error(), "{bad}: {}", res.status);
    }
    let res = app.call(Method::GET, "/api/v1/users/me/preferences", Some(&admin), None).await;
    assert_eq!(res.body["librarySort"], json!({series: oldest}));
    let res = app.call(Method::GET, "/api/v1/users/me/preferences", Some(&viewer), None).await;
    assert_eq!(res.body["librarySort"], json!({}));
}

#[tokio::test]
async fn places_left_out_of_the_search_are_saved_per_user() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let path = "/api/v1/users/me/preferences";
    let res = app.call(Method::GET, path, Some(&admin), None).await;
    assert_eq!(res.body["hiddenSearchSources"], json!([]));
    // One this version does not know is kept.
    let hidden = json!({"hiddenSearchSources": ["webtv", "later", "webtv"]});
    let res = app.call(Method::PATCH, path, Some(&admin), Some(hidden)).await;
    assert_eq!(res.body["hiddenSearchSources"], json!(["webtv", "later"]), "{}", res.body);
    let res = app.call(Method::GET, path, Some(&viewer), None).await;
    assert_eq!(res.body["hiddenSearchSources"], json!([]));
    for bad in [json!([""]), json!(["a b"]), json!(["x".repeat(41)]), json!(vec!["a"; 33])] {
        let body = json!({"hiddenSearchSources": bad});
        let res = app.call(Method::PATCH, path, Some(&admin), Some(body)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    }
}
