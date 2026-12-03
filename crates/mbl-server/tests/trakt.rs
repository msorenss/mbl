//! Trakt sync against a fake Trakt: device sign-in, ratings both ways, newest wins, removals.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::Path;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use common::{TestApp, seed_playback_fixtures};
use serde_json::{Value, json};

#[derive(Default)]
struct Fake {
    polls: usize,
    writes: Vec<(String, Value)>,
    remote: Vec<Value>,
}

async fn fake_trakt() -> (String, Arc<Mutex<Fake>>) {
    let state: Arc<Mutex<Fake>> = Arc::default();
    let (s1, s2, s3, s4) = (state.clone(), state.clone(), state.clone(), state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new()
        .route(
            "/oauth/device/code",
            post(|axum::Json(b): axum::Json<Value>| async move {
                assert_eq!(b["client_id"], "cid");
                axum::Json(json!({ "device_code": "dev1", "user_code": "ABCD1234",
                    "verification_url": "https://trakt.tv/activate", "expires_in": 600, "interval": 1 }))
            }),
        )
        .route(
            "/oauth/device/token",
            post(move |axum::Json(b): axum::Json<Value>| {
                let state = s1.clone();
                async move {
                    assert_eq!((b["code"].as_str(), b["client_secret"].as_str()), (Some("dev1"), Some("csecret")));
                    let first = {
                        let mut s = state.lock().unwrap();
                        s.polls += 1;
                        s.polls == 1
                    };
                    if first {
                        return StatusCode::BAD_REQUEST.into_response();
                    }
                    axum::Json(json!({ "access_token": "acc", "refresh_token": "ref", "expires_in": 7776000 }))
                        .into_response()
                }
            }),
        )
        .route(
            "/users/settings",
            get(|h: HeaderMap| async move {
                assert_eq!(h.get("authorization").unwrap(), "Bearer acc");
                assert_eq!(h.get("trakt-api-key").unwrap(), "cid");
                axum::Json(json!({ "user": { "username": "anna" } }))
            }),
        )
        .route(
            "/sync/ratings/{kind}",
            get(move |Path(kind): Path<String>| {
                let state = s2.clone();
                async move {
                    let rows: Vec<Value> = state
                        .lock()
                        .unwrap()
                        .remote
                        .iter()
                        .filter(|r| r["type"].as_str().map(|t| format!("{t}s")) == Some(kind.clone()))
                        .cloned()
                        .collect();
                    axum::Json(Value::Array(rows))
                }
            }),
        )
        .route(
            "/sync/ratings",
            post(move |axum::Json(b): axum::Json<Value>| {
                let state = s3.clone();
                async move {
                    state.lock().unwrap().writes.push(("add".into(), b));
                    (StatusCode::CREATED, axum::Json(json!({ "added": {} })))
                }
            }),
        )
        .route(
            "/sync/ratings/remove",
            post(move |axum::Json(b): axum::Json<Value>| {
                let state = s4.clone();
                async move {
                    state.lock().unwrap().writes.push(("remove".into(), b));
                    axum::Json(json!({ "deleted": {} }))
                }
            }),
        )
        .route("/oauth/revoke", post(|| async { axum::Json(json!({})) }));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, state)
}

#[tokio::test]
async fn ratings_sync_with_trakt_both_ways() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;
    sqlx::query("UPDATE media_items SET tmdb_id = 949 WHERE id = ?")
        .bind(seeded.movie_id)
        .execute(&db.write)
        .await
        .unwrap();
    sqlx::query("UPDATE media_items SET tmdb_id = 1396 WHERE id = ?")
        .bind(seeded.show_id)
        .execute(&db.write)
        .await
        .unwrap();
    let (base, fake) = fake_trakt().await;
    mbl_db::repo::settings::SettingsRepo::new(db.clone())
        .set("trakt_base_url", &base)
        .await
        .unwrap();

    // Not set up yet: not available, connecting is refused.
    let res = app.call(Method::GET, "/api/v1/users/me/trakt", Some(&viewer), None).await;
    assert_eq!(res.body["available"], false);
    assert_eq!(
        app.call(Method::POST, "/api/v1/users/me/trakt/connect", Some(&viewer), None).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/trakt",
            Some(&admin),
            Some(json!({ "clientId": "cid", "clientSecret": "csecret" })),
        )
        .await;
    assert_eq!(res.body, json!({ "clientId": "cid", "hasClientSecret": true }));
    assert_eq!(
        app.call(Method::GET, "/api/v1/system/trakt", Some(&viewer), None).await.status,
        StatusCode::FORBIDDEN
    );

    // Device sign-in: the code, a pending answer, then the account.
    let res = app.call(Method::POST, "/api/v1/users/me/trakt/connect", Some(&viewer), None).await;
    assert_eq!(
        (res.body["userCode"].as_str(), res.body["interval"].as_i64()),
        (Some("ABCD1234"), Some(1))
    );
    let res = app.call(Method::POST, "/api/v1/users/me/trakt/poll", Some(&viewer), None).await;
    assert_eq!(res.body["connected"], false, "{}", res.body);
    let res = app.call(Method::POST, "/api/v1/users/me/trakt/poll", Some(&viewer), None).await;
    assert_eq!(fake.lock().unwrap().polls, 1, "not before the interval");
    assert_eq!(res.body["connected"], false);
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let res = app.call(Method::POST, "/api/v1/users/me/trakt/poll", Some(&viewer), None).await;
    assert_eq!(
        (res.body["connected"].clone(), res.body["username"].clone()),
        (json!(true), json!("anna")),
        "{}",
        res.body
    );
    assert!(!res.body.to_string().contains("acc"), "tokens are never returned");

    // Local: the film rated 8 now. Trakt: the film 6 long ago, the show 9.
    let res = app
        .call(
            Method::PUT,
            &format!("/api/v1/items/{}/my-rating", seeded.movie_id),
            Some(&viewer),
            Some(json!({ "rating": 8 })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    fake.lock().unwrap().remote = vec![
        json!({ "type": "movie", "rating": 6, "rated_at": "2020-01-01T00:00:00.000Z", "movie": { "ids": { "tmdb": 949 } } }),
        json!({ "type": "show", "rating": 9, "rated_at": "2020-01-01T00:00:00.000Z", "show": { "ids": { "tmdb": 1396 } } }),
        json!({ "type": "movie", "rating": 7, "rated_at": "2020-01-01T00:00:00.000Z", "movie": { "ids": { "tmdb": 1 } } }),
    ];
    let res = app.call(Method::POST, "/api/v1/users/me/trakt/sync", Some(&viewer), None).await;
    assert_eq!(res.body, json!({ "received": 1, "sent": 1, "removed": 0 }), "{}", res.body);
    let sent = fake.lock().unwrap().writes[0].clone();
    assert_eq!(sent.0, "add");
    assert_eq!(sent.1["movies"][0]["ids"]["tmdb"], 949);
    assert_eq!(sent.1["movies"][0]["rating"], 8);
    let show = app
        .call(Method::GET, &format!("/api/v1/items/{}", seeded.show_id), Some(&viewer), None)
        .await;
    assert_eq!(show.body["myRating"], 9, "taken from Trakt");

    // Removing the show's rating in MBL removes it on Trakt.
    app.call(
        Method::PUT,
        &format!("/api/v1/items/{}/my-rating", seeded.show_id),
        Some(&viewer),
        Some(json!({ "rating": null })),
    )
    .await;
    fake.lock().unwrap().remote[0]["rating"] = json!(8);
    let res = app.call(Method::POST, "/api/v1/users/me/trakt/sync", Some(&viewer), None).await;
    assert_eq!(res.body, json!({ "received": 0, "sent": 0, "removed": 1 }), "{}", res.body);
    let removed = fake.lock().unwrap().writes.last().unwrap().clone();
    assert_eq!(
        (removed.0.as_str(), removed.1["shows"][0]["ids"]["tmdb"].as_i64()),
        ("remove", Some(1396))
    );

    let res = app.call(Method::GET, "/api/v1/users/me/trakt", Some(&viewer), None).await;
    assert!(res.body["lastSyncAt"].as_i64().is_some());
    let res = app.call(Method::DELETE, "/api/v1/users/me/trakt", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.call(Method::GET, "/api/v1/users/me/trakt", Some(&viewer), None).await.body["connected"],
        false
    );
}
