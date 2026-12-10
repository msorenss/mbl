//! Playback statistics: what was played, by whom, on which device and how.
#![allow(clippy::unwrap_used)]

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use serde_json::{Value, json};

async fn play(app: &TestApp, token: &str, item: i64, agent: &str) {
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/playback")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::USER_AGENT, agent)
        .body(Body::from(json!({"itemId": item, "profile": "chrome", "startMs": 0}).to_string()))
        .unwrap();
    let start = app.send(req).await;
    assert_eq!(start.status, StatusCode::OK, "{}", start.body);
    let session = start.body["sessionId"].as_str().unwrap().to_owned();
    for pos in [5_000, 20_000] {
        let res = app
            .call(
                Method::POST,
                &format!("/api/v1/playback/{session}/progress"),
                Some(token),
                Some(json!({"positionMs": pos, "state": "playing"})),
            )
            .await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    }
    let res = app
        .call(
            Method::POST,
            &format!("/api/v1/playback/{session}/stop"),
            Some(token),
            Some(json!({"positionMs": 20_000})),
        )
        .await;
    assert!(res.status.is_success(), "{}", res.body);
}

fn keys(rows: &Value) -> Vec<String> {
    rows.as_array().unwrap().iter().map(|r| r["key"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn plays_are_counted_per_user_device_and_method() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let fixture = common::seed_playback_fixtures(&app, &db, &admin).await;
    let guest = app.create_user(&admin, "guest").await;

    const FIREFOX: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0";
    play(&app, &admin, fixture.movie_id, FIREFOX).await;
    play(&app, &admin, fixture.movie_id, FIREFOX).await;
    play(&app, &guest, fixture.ep1_id, FIREFOX).await;

    let all = app.call(Method::GET, "/api/v1/stats?days=7", Some(&admin), None).await;
    assert_eq!(all.status, StatusCode::OK, "{}", all.body);
    assert_eq!(all.body["totals"]["plays"], 3, "{}", all.body);
    assert_eq!(all.body["totals"]["users"], 2, "{}", all.body);
    let top = &all.body["topTitles"][0];
    assert_eq!((top["itemId"].as_i64(), top["plays"].as_i64()), (Some(fixture.movie_id), Some(2)));
    let users: Vec<&str> = all.body["topUsers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|u| u["name"].as_str())
        .collect();
    assert_eq!(users, ["admin", "guest"]);
    assert_eq!(keys(&all.body["devices"]), ["Firefox on Linux"]);
    assert_eq!(all.body["recent"].as_array().unwrap().len(), 3);
    assert_eq!(all.body["perHour"].as_array().unwrap().len(), 24);

    // One user, chosen by an admin.
    let one = app.call(Method::GET, "/api/v1/stats?days=7&userId=2", Some(&admin), None).await;
    assert_eq!(one.body["totals"]["plays"], 1, "{}", one.body);

    // A member sees only their own plays and cannot ask for someone else's.
    let mine = app.call(Method::GET, "/api/v1/stats", Some(&guest), None).await;
    assert_eq!(mine.status, StatusCode::OK, "{}", mine.body);
    assert_eq!(mine.body["totals"]["plays"], 1, "{}", mine.body);
    let other = app.call(Method::GET, "/api/v1/stats?userId=1", Some(&guest), None).await;
    assert_eq!(other.status, StatusCode::FORBIDDEN, "{}", other.body);
}
