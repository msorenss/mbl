//! Online discovery permissions and public-address rejection through REST and MCP.
#![allow(clippy::unwrap_used)]
mod common;
use axum::http::{Method, StatusCode};
use common::TestApp;
use mbl_auth::tokens::{Scope, ScopeSet};
use mbl_core::{Actor, UserId};
use mbl_mcp::{caller::Caller, server::JsonRpcError};
use serde_json::json;

#[tokio::test]
async fn online_routes_require_auth_and_reject_non_public_sources() {
    let (app, db, services) = TestApp::new_with_services().await;
    assert_eq!(
        app.call(Method::GET, "/api/v1/online/search?q=test", None, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let admin = app.setup_admin().await;
    let disabled = app.call(Method::GET, "/api/v1/online/search?q=test", Some(&admin), None).await;
    assert_eq!(disabled.status, StatusCode::SERVICE_UNAVAILABLE);
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    let profile = app.create_user(&admin, "OnlineProfile").await;
    let id = services.auth.authenticate(&profile).await.unwrap().actor.user_id;
    sqlx::query("UPDATE users SET is_managed=1,content_rating_ceiling='PG' WHERE id=?")
        .bind(id.0)
        .execute(&db.write)
        .await
        .unwrap();
    assert_eq!(
        app.call(Method::GET, "/api/v1/online/search?q=test", Some(&profile), None).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.call(
            Method::POST,
            "/api/v1/online/inspect",
            Some(&profile),
            Some(json!({"url":"https://example.org/show"}))
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.call(Method::GET, "/api/v1/online/search?q=x", Some(&admin), None).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    for url in [
        "http://127.0.0.1/",
        "http://169.254.169.254/latest/meta-data",
        "file:///etc/passwd",
        "https://user:pass@example.org/",
    ] {
        let res = app
            .call(Method::POST, "/api/v1/online/inspect", Some(&admin), Some(json!({"url":url})))
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{url}: {}", res.body);
    }
    let old = app.call(Method::GET, "/api/v1/plugins/webdrama/channels", Some(&admin), None).await;
    assert_eq!(old.status, StatusCode::NOT_FOUND, "the demo feeds of M9 are gone");
}

#[tokio::test]
async fn online_mcp_preserves_profile_and_address_errors() {
    let (app, db, services) = TestApp::new_with_services().await;
    app.setup_admin().await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    let mut actor = Actor::user(UserId(1));
    actor.is_managed = true;
    let mut caller = Caller {
        actor,
        scopes: ScopeSet::new([Scope::Read]),
        client: "online test".into(),
        token_id: None,
    };
    let denied = mbl_mcp::tools::execute_tool(
        "search_online_sources",
        &json!({"query":"A show"}),
        &caller,
        &db,
        &services,
        None,
        None,
    )
    .await
    .unwrap_err();
    assert_eq!(denied.code, JsonRpcError::FORBIDDEN);
    caller.actor.is_managed = false;
    let invalid = mbl_mcp::tools::execute_tool(
        "inspect_online_source",
        &json!({"url":"http://127.0.0.1/private"}),
        &caller,
        &db,
        &services,
        None,
        None,
    )
    .await
    .unwrap_err();
    assert_eq!(invalid.code, JsonRpcError::INVALID_PARAMS);
}

#[tokio::test]
async fn online_player_routes_preserve_auth_profile_and_private_address_checks() {
    let (app, db, services) = TestApp::new_with_services().await;
    for path in [
        "/api/v1/online/history",
        "/api/v1/online/playback/missing/index.m3u8",
        "/api/v1/online/playback/missing/resource/0",
    ] {
        assert_eq!(app.call(Method::GET, path, None, None).await.status, StatusCode::UNAUTHORIZED);
    }
    let admin = app.setup_admin().await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    let response = app
        .call(
            Method::POST,
            "/api/v1/online/playback",
            Some(&admin),
            Some(json!({"url":"http://127.0.0.1/private"})),
        )
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        app.call(Method::GET, "/api/v1/online/history", Some(&admin), None).await.body,
        json!([])
    );
    assert_eq!(
        app.call(Method::DELETE, "/api/v1/online/playback/missing", Some(&admin), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let profile = app.create_user(&admin, "OnlinePlayerProfile").await;
    let id = services.auth.authenticate(&profile).await.unwrap().actor.user_id;
    sqlx::query("UPDATE users SET is_managed=1 WHERE id=?")
        .bind(id.0)
        .execute(&db.write)
        .await
        .unwrap();
    for path in [
        "/api/v1/online/history",
        "/api/v1/online/playback/missing/index.m3u8",
        "/api/v1/online/playback/missing/resource/0",
    ] {
        assert_eq!(
            app.call(Method::GET, path, Some(&profile), None).await.status,
            StatusCode::FORBIDDEN
        );
    }
}

#[tokio::test]
async fn saved_videos_and_searches_belong_to_the_account() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    let other = app.create_user(&admin, "Other").await;
    let (saved, searches) = ("/api/v1/online/saved", "/api/v1/online/searches");
    for url in [saved, searches, "/api/v1/livetv/recent"] {
        let res = app.call(Method::GET, url, None, None).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{url}");
    }
    let save = |url: &str| json!({"url": url, "title": "  A   film "});
    let first = app
        .call(Method::POST, saved, Some(&admin), Some(save("https://example.org/one#part")))
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(first.body["source"]["title"], "A film");
    assert_eq!(first.body["source"]["url"], "https://example.org/one");
    let local =
        app.call(Method::POST, saved, Some(&admin), Some(save("http://127.0.0.1/film.mp4"))).await;
    assert_eq!(local.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Saving again keeps its place and does not make two of it.
    let again =
        app.call(Method::POST, saved, Some(&admin), Some(save("https://example.org/one"))).await;
    assert_eq!(again.body["savedAt"], first.body["savedAt"]);
    let list = app.call(Method::GET, saved, Some(&admin), None).await;
    assert_eq!(list.body.as_array().unwrap().len(), 1);
    assert_eq!(app.call(Method::GET, saved, Some(&other), None).await.body, json!([]));
    let one = format!("{saved}/{}", first.body["source"]["id"].as_str().unwrap());
    let res = app.call(Method::DELETE, &one, Some(&other), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = app.call(Method::DELETE, &one, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(app.call(Method::GET, saved, Some(&admin), None).await.body, json!([]));

    let actor = services.auth.authenticate(&admin).await.unwrap().actor;
    for n in 0..25 {
        services.online.note_search(&actor, &format!("Search {n}")).await;
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    services.online.note_search(&actor, "SEARCH 10").await;
    let list = app.call(Method::GET, searches, Some(&admin), None).await.body;
    assert_eq!(list.as_array().unwrap().len(), 20);
    assert_eq!(list[0]["query"], "SEARCH 10");
    assert_eq!(list[1]["query"], "Search 24");
    assert_eq!(app.call(Method::GET, searches, Some(&other), None).await.body, json!([]));
    let one = format!("{searches}?q=search%2024");
    let res = app.call(Method::DELETE, &one, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let list = app.call(Method::GET, searches, Some(&admin), None).await.body;
    assert_eq!((list.as_array().unwrap().len(), &list[1]["query"]), (19, &json!("Search 23")));
    app.call(Method::DELETE, searches, Some(&admin), None).await;
    assert_eq!(app.call(Method::GET, searches, Some(&admin), None).await.body, json!([]));

    // A restricted profile has no WebTV, but can always clear what it left behind.
    let id = services.auth.authenticate(&other).await.unwrap().actor.user_id;
    sqlx::query("UPDATE users SET is_managed=1,content_rating_ceiling='PG' WHERE id=?")
        .bind(id.0)
        .execute(&db.write)
        .await
        .unwrap();
    for url in [saved, searches] {
        let res = app.call(Method::GET, url, Some(&other), None).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{url}");
    }
    let res = app.call(Method::DELETE, searches, Some(&other), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
}
