//! Integration tests for Milestone M12 & Bugfixes:
//! - M12.1: Plugin toggle lifecycle (disable and re-enable plugins, verify manifest enabled status)
//! - M12.2: Chromecast & Remote Playback integration with PlayerRegistry (registration, heartbeats, commands, teardown)
//! - M12.3: Edge case and error handling verification (invalid plugin IDs, unauthorized calls)

#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

#[tokio::test]
async fn m12_plugin_disable_and_reenable_lifecycle() {
    let (app, _db, _services) = TestApp::new_with_services().await;
    let admin_token = app.setup_admin().await;

    // Off, on, and on again after it was turned off ("när man disablat plugins kan man inte
    // starta dem igen").
    for enabled in [true, false, true] {
        let changed = app
            .call(
                Method::PATCH,
                "/api/v1/plugins/webdrama",
                Some(&admin_token),
                Some(json!({ "enabled": enabled, "settings": {} })),
            )
            .await;
        assert_eq!(changed.status, StatusCode::OK);
        assert_eq!(changed.body["enabled"], enabled);
        let list = app.call(Method::GET, "/api/v1/plugins", Some(&admin_token), None).await;
        assert_eq!(list.status, StatusCode::OK);
        assert_eq!(list.body[0]["id"], "webdrama");
        assert_eq!(list.body[0]["enabled"], enabled);
    }
}

#[tokio::test]
async fn m12_chromecast_player_registry_integration() {
    let (app, _db, services) = TestApp::new_with_services().await;
    let admin_token = app.setup_admin().await;

    // 1. Register a Chromecast player
    let chromecast_id = "chromecast-living-room-1";
    let reg_res = app
        .call(
            Method::POST,
            "/api/v1/players",
            Some(&admin_token),
            Some(json!({
                "id": chromecast_id,
                "name": "Living Room Chromecast Ultra",
                "deviceType": "chromecast",
                "state": "playing",
                "nowPlayingItemId": null,
                "positionMs": 45000,
                "durationMs": 180000,
                "volume": 75
            })),
        )
        .await;
    assert_eq!(reg_res.status, StatusCode::NO_CONTENT);

    // 2. List active players - should include the Chromecast
    let list_res = app.call(Method::GET, "/api/v1/players", Some(&admin_token), None).await;
    assert_eq!(list_res.status, StatusCode::OK);
    let players = list_res.body.as_array().expect("players array");
    assert_eq!(players.len(), 1);

    let p = &players[0];
    assert_eq!(p["id"].as_str().unwrap(), chromecast_id);
    assert_eq!(p["deviceType"].as_str().unwrap(), "chromecast");
    assert_eq!(p["name"].as_str().unwrap(), "Living Room Chromecast Ultra");
    assert_eq!(p["state"].as_str().unwrap(), "playing");
    assert_eq!(p["positionMs"].as_i64().unwrap(), 45000);
    assert_eq!(p["volume"].as_i64().unwrap(), 75);

    let auth = services.auth.authenticate(&admin_token).await.unwrap();
    let mut connection =
        services.players.connect(&auth.actor, auth.session_id, chromecast_id).unwrap();
    // 3. Dispatch command to Chromecast
    let cmd_res = app
        .call(
            Method::POST,
            &format!("/api/v1/players/{chromecast_id}/command"),
            Some(&admin_token),
            Some(json!({
                "action": "pause"
            })),
        )
        .await;
    assert_eq!(cmd_res.status, StatusCode::NO_CONTENT);

    assert!(matches!(connection.commands.recv().await.unwrap(), mbl_service::PlayerCommand::Pause));
    // 4. Update state to paused via heartbeat
    let update_res = app
        .call(
            Method::POST,
            "/api/v1/players",
            Some(&admin_token),
            Some(json!({
                "id": chromecast_id,
                "name": "Living Room Chromecast Ultra",
                "deviceType": "chromecast",
                "state": "paused",
                "nowPlayingItemId": null,
                "positionMs": 45000,
                "durationMs": 180000,
                "volume": 75
            })),
        )
        .await;
    assert_eq!(update_res.status, StatusCode::NO_CONTENT);

    // 5. Unregister player on disconnect
    let del_res = app
        .call(Method::DELETE, &format!("/api/v1/players/{chromecast_id}"), Some(&admin_token), None)
        .await;
    assert_eq!(del_res.status, StatusCode::NO_CONTENT);

    // 6. List players - should be empty now
    let list_after = app.call(Method::GET, "/api/v1/players", Some(&admin_token), None).await;
    assert_eq!(list_after.status, StatusCode::OK);
    assert_eq!(list_after.body.as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn m12_plugin_and_player_edge_cases() {
    let (app, _db, _services) = TestApp::new_with_services().await;
    let admin_token = app.setup_admin().await;

    // 1. Non-existent plugin should return 404, not 500
    let res_404 =
        app.call(Method::GET, "/api/v1/plugins/unknown_plugin", Some(&admin_token), None).await;
    assert_eq!(res_404.status, StatusCode::NOT_FOUND);

    // 2. Unauthorized access without bearer token should return 401
    let unauth = app.call(Method::GET, "/api/v1/plugins", None, None).await;
    assert_eq!(unauth.status, StatusCode::UNAUTHORIZED);

    let unauth_players = app.call(Method::GET, "/api/v1/players", None, None).await;
    assert_eq!(unauth_players.status, StatusCode::UNAUTHORIZED);

    // 3. Command to non-existent player should return 404
    let cmd_nonexistent = app
        .call(
            Method::POST,
            "/api/v1/players/nonexistent-id/command",
            Some(&admin_token),
            Some(json!({ "action": "pause" })),
        )
        .await;
    assert_eq!(cmd_nonexistent.status, StatusCode::NOT_FOUND);
}
