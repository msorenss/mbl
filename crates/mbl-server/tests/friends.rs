//! Friend accounts: a person on one MBL joins another with a friend link and opens it signed in.

mod common;

use std::net::SocketAddr;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

#[tokio::test]
async fn a_friend_on_another_server_joins_opens_and_leaves() {
    // Server A shares one of its two libraries; it listens over HTTP for server B.
    let (a, _, _) = TestApp::new_with_services().await;
    let a_admin = a.setup_admin().await;
    let mut libraries = Vec::new();
    for name in ["Films", "Private"] {
        let root = a.media_dir(name);
        let res = a
            .call(
                Method::POST,
                "/api/v1/libraries",
                Some(&a_admin),
                Some(json!({ "name": name, "kind": "movie", "paths": [root] })),
            )
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
        libraries.push(res.body["id"].as_i64().unwrap());
    }
    let invite = a
        .call(
            Method::POST,
            "/api/v1/invites",
            Some(&a_admin),
            Some(json!({ "libraryIds": [libraries[0]], "ttlHours": 24 })),
        )
        .await;
    assert!(invite.status.is_success(), "{}", invite.body);
    let code = invite.body["code"].as_str().unwrap().to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = a.router.clone();
    let server = tokio::spawn(async move {
        let _ =
            axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await;
    });
    let a_url = format!("http://{addr}");
    let link = format!("{a_url}/friends/join?code={code}");

    // Anna on server B joins with the link.
    let (b, _, _) = TestApp::new_with_services().await;
    let b_admin = b.setup_admin().await;
    let anna = b.create_user(&b_admin, "anna").await;
    let bad = b
        .call(
            Method::POST,
            "/api/v1/friends/servers",
            Some(&anna),
            Some(json!({ "link": format!("{a_url}/friends/join?code=wrong") })),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);
    let joined = b
        .call(
            Method::POST,
            "/api/v1/friends/servers",
            Some(&anna),
            Some(json!({ "link": link, "name": "Marcus" })),
        )
        .await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
    let server_id = joined.body["id"].as_i64().unwrap();
    assert_eq!(joined.body["url"], a_url);
    // The link worked once.
    let again = b
        .call(
            Method::POST,
            "/api/v1/friends/servers",
            Some(&b_admin),
            Some(json!({ "link": link })),
        )
        .await;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", again.body);
    // Only Anna sees the server; nothing of its token is shown.
    let mine = b.call(Method::GET, "/api/v1/friends/servers", Some(&anna), None).await;
    assert_eq!(mine.body.as_array().unwrap().len(), 1);
    assert!(mine.body[0].get("token").is_none());
    let others = b.call(Method::GET, "/api/v1/friends/servers", Some(&b_admin), None).await;
    assert_eq!(others.body, json!([]));
    let path = format!("/api/v1/friends/servers/{server_id}/open");
    let refused = b.call(Method::POST, &path, Some(&b_admin), None).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);

    // Opening gives a one-time link into A; the browser trades it for a session there.
    let open = b.call(Method::POST, &path, Some(&anna), None).await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.body);
    let url = open.body["url"].as_str().unwrap();
    let sign_in = url.strip_prefix(&format!("{a_url}/friend-sign-in#")).expect(url).to_owned();
    let session = a
        .call(Method::POST, "/api/v1/friends/redeem", None, Some(json!({ "code": sign_in })))
        .await;
    assert_eq!(session.status, StatusCode::OK, "{}", session.body);
    let friend = session.body["token"].as_str().unwrap().to_owned();
    let reused = a
        .call(Method::POST, "/api/v1/friends/redeem", None, Some(json!({ "code": sign_in })))
        .await;
    assert_eq!(reused.status, StatusCode::UNAUTHORIZED);
    let me = a.call(Method::GET, "/api/v1/auth/me", Some(&friend), None).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.body);
    assert!(me.body["displayName"].as_str().unwrap().starts_with("anna ("), "{}", me.body);
    assert_eq!(me.body["isAdmin"], false);
    let seen = a.call(Method::GET, "/api/v1/libraries", Some(&friend), None).await;
    let ids: Vec<i64> =
        seen.body.as_array().unwrap().iter().map(|l| l["id"].as_i64().unwrap()).collect();
    assert_eq!(ids, [libraries[0]]);

    // A's administrator sees the friend; Anna leaves from B and the account on A goes.
    let friends = a.call(Method::GET, "/api/v1/friends", Some(&a_admin), None).await;
    assert_eq!(friends.body.as_array().unwrap().len(), 1, "{}", friends.body);
    assert!(friends.body[0]["lastUsedAt"].is_i64());
    let listed = a.call(Method::GET, "/api/v1/friends", Some(&friend), None).await;
    assert_eq!(listed.status, StatusCode::FORBIDDEN);
    let left = b
        .call(Method::DELETE, &format!("/api/v1/friends/servers/{server_id}"), Some(&anna), None)
        .await;
    assert_eq!(left.status, StatusCode::NO_CONTENT);
    let friends = a.call(Method::GET, "/api/v1/friends", Some(&a_admin), None).await;
    assert_eq!(friends.body, json!([]));
    let gone = a.call(Method::GET, "/api/v1/auth/me", Some(&friend), None).await;
    assert_eq!(gone.status, StatusCode::UNAUTHORIZED);

    // When A ends a friendship, B says so on open.
    let invite = a
        .call(
            Method::POST,
            "/api/v1/invites",
            Some(&a_admin),
            Some(json!({ "libraryIds": [libraries[0]] })),
        )
        .await;
    let code = invite.body["code"].as_str().unwrap();
    let joined = b
        .call(
            Method::POST,
            "/api/v1/friends/servers",
            Some(&anna),
            Some(json!({ "link": format!("{a_url}/friends/join?code={code}") })),
        )
        .await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
    let friends = a.call(Method::GET, "/api/v1/friends", Some(&a_admin), None).await;
    let id = friends.body[0]["id"].as_i64().unwrap();
    let removed =
        a.call(Method::DELETE, &format!("/api/v1/friends/{id}"), Some(&a_admin), None).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    let path = format!("/api/v1/friends/servers/{}/open", joined.body["id"]);
    let open = b.call(Method::POST, &path, Some(&anna), None).await;
    assert_eq!(open.status, StatusCode::SERVICE_UNAVAILABLE, "{}", open.body);
    assert!(open.body.to_string().contains("no longer knows"), "{}", open.body);
    server.abort();
}
