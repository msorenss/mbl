//! Watching together over REST and the members' WebSockets.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(address: std::net::SocketAddr, token: &str, group: &str, member: &str) -> Socket {
    let mut request =
        format!("ws://{address}/api/v1/syncplay/groups/{group}/socket?memberId={member}")
            .into_client_request()
            .unwrap();
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", format!("mbl.v1, bearer.{token}").parse().unwrap());
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

/// The next message of `kind`, skipping others.
async fn next(socket: &mut Socket, kind: &str) -> Value {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while let Some(frame) = socket.next().await {
            if let Message::Text(text) = frame.unwrap() {
                let value: Value = serde_json::from_str(&text).unwrap();
                if value["type"] == kind {
                    return value;
                }
            }
        }
        panic!("socket closed before {kind}");
    })
    .await
    .unwrap()
}

/// The next state whose group is in `wanted` for `reason`.
async fn state(socket: &mut Socket, wanted: &str, reason: &str) -> Value {
    loop {
        let message = next(socket, "state").await;
        if message["group"]["state"] == wanted && message["group"]["reason"] == reason {
            return message["group"].clone();
        }
    }
}

async fn send(socket: &mut Socket, message: Value) {
    socket.send(Message::Text(message.to_string().into())).await.unwrap();
}

#[tokio::test]
async fn people_watch_in_step_and_only_those_who_may_see_the_title_join() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    let movies = app.media_dir("Movies");
    let library = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({"name": "Movies", "kind": "movie", "paths": [movies]})),
        )
        .await;
    assert_eq!(library.status, StatusCode::CREATED);
    let library = library.body["id"].as_i64().unwrap();
    let mut items = Vec::new();
    for (title, rating) in [("Heat", "PG"), ("Ronin", "PG"), ("Saw", "R")] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO media_items (library_id, kind, title, sort_title, content_rating, added_at, updated_at)
             VALUES (?, 'movie', ?, ?, ?, 100, 100) RETURNING id",
        )
        .bind(library)
        .bind(title)
        .bind(title.to_lowercase())
        .bind(rating)
        .fetch_one(&db.write)
        .await
        .unwrap();
        items.push(id);
    }
    let child = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(&admin),
            Some(json!({"username": "kid", "password": "kid-password-1", "contentRatingCeiling": "PG"})),
        )
        .await;
    assert_eq!(child.status, StatusCode::CREATED);
    let kid = app.login("kid", "kid-password-1").await.body["token"].as_str().unwrap().to_owned();

    // Bad requests.
    for body in [json!({"queue": []}), json!({"queue": [items[0]], "index": 1})] {
        let created =
            app.call(Method::POST, "/api/v1/syncplay/groups", Some(&admin), Some(body)).await;
        assert_eq!(created.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let hidden = app
        .call(
            Method::POST,
            "/api/v1/syncplay/groups",
            Some(&kid),
            Some(json!({"queue": [items[2]]})),
        )
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);

    let created = app
        .call(
            Method::POST,
            "/api/v1/syncplay/groups",
            Some(&admin),
            Some(json!({"name": "Friday", "queue": [items[0], items[1]], "startMs": 5000})),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let group = created.body["group"]["id"].as_str().unwrap().to_owned();
    let host_member = created.body["memberId"].as_str().unwrap().to_owned();
    assert_eq!(created.body["group"]["itemTitle"], "Heat");

    // Both other accounts see the group and may join.
    for token in [&anna, &kid] {
        let list = app.call(Method::GET, "/api/v1/syncplay/groups", Some(token), None).await;
        assert_eq!(list.body.as_array().unwrap().len(), 1, "{}", list.body);
    }
    let joined = app
        .call(Method::POST, &format!("/api/v1/syncplay/groups/{group}/join"), Some(&anna), None)
        .await;
    assert_eq!(joined.status, StatusCode::OK);
    let anna_member = joined.body["memberId"].as_str().unwrap().to_owned();
    let joined = app
        .call(Method::POST, &format!("/api/v1/syncplay/groups/{group}/join"), Some(&kid), None)
        .await;
    let kid_member = joined.body["memberId"].as_str().unwrap().to_owned();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone().into_make_service_with_connect_info::<std::net::SocketAddr>();
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let mut host = open(address, &admin, &group, &host_member).await;
    let mut guest = open(address, &anna, &group, &anna_member).await;
    let mut kid_socket = open(address, &kid, &group, &kid_member).await;

    // Clock check.
    send(&mut host, json!({"type": "ping", "clientTime": 12.5})).await;
    let pong = next(&mut host, "pong").await;
    assert_eq!(pong["clientTime"], 12.5);
    assert!(pong["serverTime"].as_i64().unwrap() > 0);

    // Anna seeks: everyone waits at the position; all ready → playing together.
    send(&mut guest, json!({"type": "seek", "positionMs": 60000})).await;
    let waiting = state(&mut host, "waiting", "seek").await;
    assert_eq!(
        (waiting["positionMs"].as_i64(), waiting["reason"].as_str()),
        (Some(60000), Some("seek"))
    );
    for socket in [&mut host, &mut guest, &mut kid_socket] {
        send(socket, json!({"type": "ready", "itemId": items[0], "positionMs": 60000})).await;
    }
    let playing = state(&mut guest, "playing", "ready").await;
    assert_eq!(playing["positionMs"], 60000);
    assert!(playing["at"].as_i64().unwrap() >= pong["serverTime"].as_i64().unwrap());

    // Pause from the kid holds everyone.
    send(&mut kid_socket, json!({"type": "pause", "positionMs": 61000})).await;
    let paused = state(&mut host, "paused", "pause").await;
    assert_eq!((paused["positionMs"].as_i64(), paused["by"].as_str()), (Some(61000), Some("kid")));

    // Only the host may limit control to the host.
    let settings = format!("/api/v1/syncplay/groups/{group}/settings");
    let body = json!({"onlyHostControls": true});
    assert_eq!(
        app.call(Method::PUT, &settings, Some(&anna), Some(body.clone())).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.call(Method::PUT, &settings, Some(&admin), Some(body)).await.status,
        StatusCode::NO_CONTENT
    );
    send(&mut guest, json!({"type": "play"})).await;
    let refused = next(&mut guest, "error").await;
    assert!(refused["message"].as_str().unwrap().contains("host"));

    // Moving to a title the kid may not see removes the kid.
    let queue = format!("/api/v1/syncplay/groups/{group}/queue");
    let moved = app
        .call(
            Method::PUT,
            &queue,
            Some(&admin),
            Some(json!({"memberId": host_member, "queue": [items[2]]})),
        )
        .await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.body);
    let left = next(&mut kid_socket, "left").await;
    assert!(left["reason"].as_str().unwrap().contains("cannot watch"));
    assert_eq!(moved.body["members"].as_array().unwrap().len(), 2);
    let list = app.call(Method::GET, "/api/v1/syncplay/groups", Some(&kid), None).await;
    assert_eq!(list.body, json!([]));
    assert_eq!(
        app.call(Method::GET, &format!("/api/v1/syncplay/groups/{group}"), Some(&kid), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Another account cannot use Anna's membership; Anna leaves, the host ends the group.
    let leave = format!("/api/v1/syncplay/groups/{group}/leave");
    let body = json!({"memberId": anna_member});
    assert_eq!(
        app.call(Method::POST, &leave, Some(&admin), Some(body.clone())).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.call(Method::POST, &leave, Some(&anna), Some(body)).await.status,
        StatusCode::NO_CONTENT
    );
    next(&mut guest, "left").await;
    assert_eq!(
        app.call(Method::DELETE, &format!("/api/v1/syncplay/groups/{group}"), Some(&admin), None)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    next(&mut host, "left").await;
    server.abort();
}
