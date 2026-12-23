#![allow(clippy::unwrap_used)]

//! MBL notices an old yt-dlp plugin, and takes over its new manifest once its container has been
//! updated, but never one that asks for more than the admin approved.

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{Method, StatusCode};
use axum::routing::{get, post};
use common::TestApp;
use serde_json::json;

const NEWEST: &str = include_str!("../../../plugins/ytdlp-extractor/mbl-plugin.toml");

#[tokio::test]
async fn an_old_youtube_plugin_is_noticed_and_its_update_taken_over() {
    let version = NEWEST.lines().find(|l| l.starts_with("version")).unwrap();
    let old = NEWEST.replace(version, "version = \"0.0.1\"");
    let running = Arc::new(Mutex::new(old));
    let told = running.clone();
    let service = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/call", post(|| async { "{}" }))
        .route("/v1/manifest", get(move || async move { told.lock().unwrap().clone() }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });

    let (app, _db, _services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let body = json!({ "baseUrl": address, "token": "0123456789abcdef0123" });
    let added = app
        .call(
            Method::POST,
            "/api/v1/plugin-host/plugins/external/connect",
            Some(&admin),
            Some(body),
        )
        .await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.body);
    let ask = async || {
        let path = "/api/v1/plugin-host/plugins/se.mbl.ytdlp/check";
        let got = app.call(Method::POST, path, Some(&admin), None).await;
        assert_eq!(got.status, StatusCode::OK, "{}", got.body);
        got.body
    };
    let shown = async || {
        let list = app.call(Method::GET, "/api/v1/plugin-host/plugins", Some(&admin), None).await;
        list.body[0]["manifest"]["version"].clone()
    };

    let before = ask().await;
    assert_eq!(before["version"], "0.0.1", "{before}");
    assert_eq!(before["updateAvailable"], true);
    assert_eq!(before["manifestChanged"], false);

    // The admin updates the container.
    *running.lock().unwrap() = NEWEST.to_owned();
    let after = ask().await;
    assert_eq!(after["updateAvailable"], false, "{after}");
    assert_eq!(after["manifestChanged"], true);
    assert_eq!(after["version"], after["latestVersion"]);
    assert_eq!(shown().await, after["version"]);
    assert_eq!(ask().await["manifestChanged"], false);

    // One that wants more links is not taken over unasked.
    *running.lock().unwrap() = NEWEST
        .replace("\"youtu.be\"", "\"youtu.be\", \"example.com\"")
        .replace(version, "version = \"9.0.0\"");
    let more = ask().await;
    assert_eq!(more["manifestChanged"], false, "{more}");
    assert!(more["problem"].as_str().unwrap().contains("approved"), "{more}");
    assert_eq!(shown().await, after["version"]);
}
