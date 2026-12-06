//! The viewer's own comment and screenshot intervals, and the companion's personality: the
//! user's own, or the administrator's default.

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

#[tokio::test]
async fn own_intervals_within_limits() {
    let (app, db, _services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let fixture = common::seed_playback_fixtures(&app, &db, &admin).await;
    let start = app
        .call(
            Method::POST,
            "/api/v1/playback",
            Some(&admin),
            Some(json!({"itemId": fixture.movie_id, "profile": "chrome"})),
        )
        .await;
    assert_eq!(start.status, StatusCode::OK, "{}", start.body);
    let session = start.body["sessionId"].as_str().unwrap().to_owned();
    let base = format!("/api/v1/companion/sessions/{session}");

    let context = app.call(Method::GET, &format!("{base}/context"), Some(&admin), None).await;
    assert_eq!(context.body["commentIntervalMs"], 240_000, "medium by default");
    assert_eq!(context.body["frameIntervalMs"], serde_json::Value::Null);

    for body in [
        json!({"mode": "on", "commentIntervalSecs": 29}),
        json!({"mode": "on", "frames": "1m", "frameIntervalSecs": 9}),
    ] {
        let res = app.call(Method::PUT, &format!("{base}/mode"), Some(&admin), Some(body)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    }

    let res = app
        .call(
            Method::PUT,
            &format!("{base}/mode"),
            Some(&admin),
            Some(json!({"mode": "on", "commentIntervalSecs": 45, "frames": "1m", "frameIntervalSecs": 15})),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let context = app.call(Method::GET, &format!("{base}/context"), Some(&admin), None).await;
    assert_eq!(context.body["commentIntervalMs"], 45_000);
    assert_eq!(context.body["frameIntervalMs"], 15_000);

    // Leaving them out keeps them; 0 goes back to the presets; screenshots off stay off.
    let res = app
        .call(Method::PUT, &format!("{base}/mode"), Some(&admin), Some(json!({"mode": "on"})))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let context = app.call(Method::GET, &format!("{base}/context"), Some(&admin), None).await;
    assert_eq!(context.body["commentIntervalMs"], 45_000);
    let res = app
        .call(
            Method::PUT,
            &format!("{base}/mode"),
            Some(&admin),
            Some(json!({"mode": "on", "frequency": "high", "commentIntervalSecs": 0, "frames": "off"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let context = app.call(Method::GET, &format!("{base}/context"), Some(&admin), None).await;
    assert_eq!(context.body["commentIntervalMs"], 90_000);
    assert_eq!(context.body["frameIntervalMs"], serde_json::Value::Null);
}

#[tokio::test]
async fn personality_is_the_users_own_or_the_default() {
    let (app, _db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    // The first account, made by setup.
    let user = mbl_core::UserId(1);

    assert_eq!(services.assistant.companion_personality(user).await.unwrap(), None);

    let settings = app.call(Method::GET, "/api/v1/system/assistant", Some(&admin), None).await;
    let mut update = json!({
        "enabled": false,
        "provider": settings.body["provider"],
        "baseUrl": settings.body["baseUrl"],
        "model": settings.body["model"],
        "companionPersonality": "  Dry British humour. ",
    });
    let res =
        app.call(Method::PUT, "/api/v1/system/assistant", Some(&admin), Some(update.clone())).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["companionPersonality"], "Dry British humour.");
    assert_eq!(
        services.assistant.companion_personality(user).await.unwrap().as_deref(),
        Some("Dry British humour.")
    );

    update["companionPersonality"] = json!("x".repeat(501));
    let res = app.call(Method::PUT, "/api/v1/system/assistant", Some(&admin), Some(update)).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);

    let res = app
        .call(
            Method::PATCH,
            "/api/v1/users/me/preferences",
            Some(&admin),
            Some(json!({"companionPersonality": "Talk like a cowboy, in Italian."})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["companionPersonality"], "Talk like a cowboy, in Italian.");
    assert_eq!(
        services.assistant.companion_personality(user).await.unwrap().as_deref(),
        Some("Talk like a cowboy, in Italian.")
    );
}
