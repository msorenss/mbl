//! Trakt sync against a fake Trakt: device sign-in, ratings both ways, newest wins, removals,
//! watch history both ways, places to resume and scrobbling.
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
    watched_movies: Vec<Value>,
    watched_shows: Vec<Value>,
    playback: Vec<Value>,
}

async fn fake_trakt() -> (String, Arc<Mutex<Fake>>) {
    let state: Arc<Mutex<Fake>> = Arc::default();
    let (s1, s2, s3, s4) = (state.clone(), state.clone(), state.clone(), state.clone());
    let (s5, s6, s7, s8) = (state.clone(), state.clone(), state.clone(), state.clone());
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
        .route(
            "/sync/watched/{kind}",
            get(move |Path(kind): Path<String>| {
                let state = s5.clone();
                async move {
                    let s = state.lock().unwrap();
                    let rows = if kind == "movies" { &s.watched_movies } else { &s.watched_shows };
                    axum::Json(Value::Array(rows.clone()))
                }
            }),
        )
        .route(
            "/sync/playback/{kind}",
            get(move |Path(kind): Path<String>| {
                let state = s6.clone();
                async move {
                    let rows: Vec<Value> = state
                        .lock()
                        .unwrap()
                        .playback
                        .iter()
                        .filter(|r| r["type"].as_str().map(|t| format!("{t}s")) == Some(kind.clone()))
                        .cloned()
                        .collect();
                    axum::Json(Value::Array(rows))
                }
            }),
        )
        .route(
            "/{area}/{action}",
            post(move |Path((area, action)): Path<(String, String)>, axum::Json(b): axum::Json<Value>| {
                let state = s7.clone();
                async move {
                    state.lock().unwrap().writes.push((format!("{area}/{action}"), b));
                    (StatusCode::CREATED, axum::Json(json!({})))
                }
            }),
        )
        .route(
            "/sync/history/remove",
            post(move |axum::Json(b): axum::Json<Value>| {
                let state = s8.clone();
                async move {
                    state.lock().unwrap().writes.push(("sync/history/remove".into(), b));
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
    assert_eq!(
        (&res.body["received"], &res.body["sent"], &res.body["removed"]),
        (&json!(1), &json!(1), &json!(0)),
        "{}",
        res.body
    );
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
    assert_eq!(
        (&res.body["received"], &res.body["sent"], &res.body["removed"]),
        (&json!(0), &json!(0), &json!(1)),
        "{}",
        res.body
    );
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

/// Sets up Trakt, connects `viewer` and points MBL at the fake.
async fn connect(app: &TestApp, db: &mbl_db::Db, admin: &str, viewer: &str) -> Arc<Mutex<Fake>> {
    let (base, fake) = fake_trakt().await;
    mbl_db::repo::settings::SettingsRepo::new(db.clone())
        .set("trakt_base_url", &base)
        .await
        .unwrap();
    app.call(
        Method::PUT,
        "/api/v1/system/trakt",
        Some(admin),
        Some(json!({ "clientId": "cid", "clientSecret": "csecret" })),
    )
    .await;
    app.call(Method::POST, "/api/v1/users/me/trakt/connect", Some(viewer), None).await;
    app.call(Method::POST, "/api/v1/users/me/trakt/poll", Some(viewer), None).await;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let res = app.call(Method::POST, "/api/v1/users/me/trakt/poll", Some(viewer), None).await;
    assert_eq!(res.body["connected"], true, "{}", res.body);
    fake
}

fn writes(fake: &Arc<Mutex<Fake>>, kind: &str) -> Vec<Value> {
    fake.lock().unwrap().writes.iter().filter(|w| w.0 == kind).map(|w| w.1.clone()).collect()
}

#[tokio::test]
async fn watch_history_progress_and_scrobbles_sync_with_trakt() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;
    for (id, tmdb) in [(seeded.movie_id, 949), (seeded.show_id, 1396)] {
        sqlx::query("UPDATE media_items SET tmdb_id = ? WHERE id = ?")
            .bind(tmdb)
            .bind(id)
            .execute(&db.write)
            .await
            .unwrap();
    }
    let fake = connect(&app, &db, &admin, &viewer).await;
    let res = app.call(Method::GET, "/api/v1/users/me/trakt", Some(&viewer), None).await;
    assert_eq!((&res.body["syncHistory"], &res.body["scrobble"]), (&json!(true), &json!(true)));
    let watched = |id: i64| {
        let app = &app;
        let viewer = viewer.clone();
        async move {
            app.call(Method::GET, &format!("/api/v1/items/{id}"), Some(&viewer), None).await.body
                ["watch"]
                .clone()
        }
    };

    // MBL: episode 1 watched. Trakt: the film watched.
    app.call(
        Method::POST,
        &format!("/api/v1/items/{}/watched", seeded.ep1_id),
        Some(&viewer),
        None,
    )
    .await;
    fake.lock().unwrap().watched_movies = vec![json!({
        "plays": 1, "last_watched_at": "2021-05-01T20:00:00.000Z", "movie": { "ids": { "tmdb": 949 } }
    })];
    let res = app.call(Method::POST, "/api/v1/users/me/trakt/sync", Some(&viewer), None).await;
    assert_eq!(
        (&res.body["watchedReceived"], &res.body["watchedSent"]),
        (&json!(1), &json!(1)),
        "{}",
        res.body
    );
    assert_eq!(watched(seeded.movie_id).await["viewCount"], 1, "taken from Trakt");
    let sent = writes(&fake, "sync/history");
    let show = &sent[0]["shows"][0];
    assert_eq!(
        (
            show["ids"]["tmdb"].as_i64(),
            show["seasons"][0]["number"].as_i64(),
            show["seasons"][0]["episodes"][0]["number"].as_i64()
        ),
        (Some(1396), Some(1), Some(1)),
        "{}",
        sent[0]
    );
    assert!(show["seasons"][0]["episodes"][0]["watched_at"].is_string());

    // Both sides now have both. The film is unwatched in MBL, the episode on Trakt.
    fake.lock().unwrap().watched_shows = vec![];
    app.call(
        Method::DELETE,
        &format!("/api/v1/items/{}/watched", seeded.movie_id),
        Some(&viewer),
        None,
    )
    .await;
    let res = app.call(Method::POST, "/api/v1/users/me/trakt/sync", Some(&viewer), None).await;
    assert_eq!(
        (&res.body["unwatchedHere"], &res.body["unwatchedThere"], &res.body["watchedSent"]),
        (&json!(1), &json!(1), &json!(0)),
        "{}",
        res.body
    );
    assert_eq!(watched(seeded.ep1_id).await["viewCount"], 0, "unwatched like on Trakt");
    let removed = writes(&fake, "sync/history/remove");
    assert_eq!(removed[0]["movies"][0]["ids"]["tmdb"], 949);

    // Half of the film watched on another device: MBL resumes there.
    {
        let mut f = fake.lock().unwrap();
        f.watched_movies = vec![];
        f.playback = vec![json!({
            "type": "movie", "progress": 50.0, "paused_at": "2030-01-01T00:00:00.000Z",
            "movie": { "ids": { "tmdb": 949 } }
        })];
    }
    let res = app.call(Method::POST, "/api/v1/users/me/trakt/sync", Some(&viewer), None).await;
    assert_eq!(res.body["progressReceived"], 1, "{}", res.body);
    assert_eq!(watched(seeded.movie_id).await["viewOffsetMs"], 3_000_000);

    // Scrobbling: the film at 10 %, then nothing once scrobbling is off.
    let user = mbl_core::UserId(
        sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE username = 'viewer'")
            .fetch_one(&db.read)
            .await
            .unwrap(),
    );
    let item = mbl_core::ItemId(seeded.movie_id);
    use mbl_service::trakt::ScrobbleAction;
    services.trakt.scrobble(user, item, ScrobbleAction::Start, 600_000, 6_000_000).await.unwrap();
    services
        .trakt
        .scrobble(user, mbl_core::ItemId(seeded.ep1_id), ScrobbleAction::Stop, 1_500_000, 0)
        .await
        .unwrap();
    let started = writes(&fake, "scrobble/start");
    assert_eq!(
        (started[0]["movie"]["ids"]["tmdb"].as_i64(), started[0]["progress"].as_f64()),
        (Some(949), Some(10.0))
    );
    let stopped = writes(&fake, "scrobble/stop");
    assert_eq!(
        (
            stopped[0]["show"]["ids"]["tmdb"].as_i64(),
            stopped[0]["episode"]["number"].as_i64(),
            stopped[0]["progress"].as_f64()
        ),
        (Some(1396), Some(1), Some(100.0)),
        "the episode's own length is used"
    );
    let res = app
        .call(
            Method::PUT,
            "/api/v1/users/me/trakt",
            Some(&viewer),
            Some(json!({ "scrobble": false })),
        )
        .await;
    assert_eq!((&res.body["scrobble"], &res.body["syncHistory"]), (&json!(false), &json!(true)));
    services.trakt.scrobble(user, item, ScrobbleAction::Pause, 900_000, 6_000_000).await.unwrap();
    assert!(writes(&fake, "scrobble/pause").is_empty());
}
