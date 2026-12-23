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

/// What was played in WebTV counts together with the library, and is listed on its own.
#[tokio::test]
async fn webtv_counts_with_the_library() {
    use mbl_db::repo::online::{OnlinePlay, OnlineRepo};
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let fixture = common::seed_playback_fixtures(&app, &db, &admin).await;
    let guest = app.create_user(&admin, "guest").await;
    play(&app, &admin, fixture.movie_id, "Mozilla/5.0 (Windows NT 10.0) Firefox/140.0").await;

    let repo = OnlineRepo::new(db.clone());
    let now = mbl_core::time::now_ms();
    let song = OnlinePlay {
        source_id: "abc".into(),
        kind: "song",
        title: "Waterloo".into(),
        parent_title: Some("ABBA".into()),
        site: "youtube.com".into(),
        started_at: now - 60_000,
        played_ms: 10_000,
        duration_ms: 160_000,
        method: "directStream",
        device: Some("Firefox on Windows".into()),
        network: Some("lan"),
    };
    let (one, two) = (mbl_core::UserId(1), mbl_core::UserId(2));
    repo.record_play(one, &song).await.unwrap();
    // The same playback a little later is still one play.
    repo.record_play(one, &OnlinePlay { played_ms: 30_000, ..song.clone() }).await.unwrap();
    repo.record_play(two, &song).await.unwrap();
    for (n, id) in ["e1", "e2", "e3"].into_iter().enumerate() {
        let episode = OnlinePlay {
            source_id: id.into(),
            kind: "episode",
            title: format!("S01E0{}", n + 1),
            parent_title: Some("A Drama".into()),
            started_at: now - 50_000 + n as i64,
            ..song.clone()
        };
        repo.record_play(two, &episode).await.unwrap();
    }

    let all = app.call(Method::GET, "/api/v1/stats?days=7", Some(&admin), None).await.body;
    assert_eq!((&all["totals"]["plays"], &all["totals"]["titles"]), (&json!(6), &json!(5)));
    assert_eq!(all["totals"]["users"], 2);
    assert_eq!(all["topUsers"][0]["name"], "guest");
    let day_plays: i64 =
        all["perDay"].as_array().unwrap().iter().map(|d| d["plays"].as_i64().unwrap()).sum();
    assert_eq!(day_plays, 6);
    assert_eq!(keys(&all["devices"]), ["Firefox on Windows"]);
    // A series is one title; a song keeps its artist.
    let top = &all["topOnline"];
    assert_eq!((&top[0]["title"], &top[0]["plays"]), (&json!("A Drama"), &json!(3)));
    assert_eq!((&top[1]["title"], &top[1]["parentTitle"]), (&json!("Waterloo"), &json!("ABBA")));
    assert_eq!((&top[1]["plays"], &top[1]["users"]), (&json!(2), &json!(2)));
    assert_eq!(top[1]["playedMs"], 40_000);
    // The library's own lists have only what is in the library.
    assert_eq!(all["topTitles"].as_array().unwrap().len(), 1);
    assert_eq!(all["recent"].as_array().unwrap().len(), 1);
    assert_eq!(all["recentOnline"][0]["title"], "S01E03");

    // A member sees only their own.
    let mine = app.call(Method::GET, "/api/v1/stats", Some(&guest), None).await.body;
    assert_eq!(mine["totals"]["plays"], 4);
    assert!(mine["recentOnline"].as_array().unwrap().iter().all(|p| p["userName"] == "guest"));
}
