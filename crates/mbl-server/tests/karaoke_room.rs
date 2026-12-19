//! Karaoke rooms over REST and the members' WebSockets.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(address: std::net::SocketAddr, token: &str, code: &str, member: &str) -> Socket {
    let mut request =
        format!("ws://{address}/api/v1/karaoke/rooms/{code}/socket?memberId={member}")
            .into_client_request()
            .unwrap();
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", format!("mbl.v1, bearer.{token}").parse().unwrap());
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

/// The next message for which `wanted` holds.
async fn wait_for(socket: &mut Socket, wanted: impl Fn(&Value) -> bool) -> Value {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while let Some(frame) = socket.next().await {
            if let Message::Text(text) = frame.unwrap() {
                let value: Value = serde_json::from_str(&text).unwrap();
                if wanted(&value) {
                    return value;
                }
            }
        }
        panic!("socket closed");
    })
    .await
    .unwrap()
}

async fn send(socket: &mut Socket, message: Value) {
    socket.send(Message::Text(message.to_string().into())).await.unwrap();
}

#[tokio::test]
async fn phones_follow_the_song_and_their_scores_reach_the_tv() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    let music = app.media_dir("Music");
    let library = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({"name": "Music", "kind": "music", "paths": [music]})),
        )
        .await;
    assert_eq!(library.status, StatusCode::CREATED, "{}", library.body);
    let library = library.body["id"].as_i64().unwrap();
    let song: i64 = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, title, sort_title, added_at, updated_at)
         VALUES (?, 'track', 'Made-up song', 'made-up song', 100, 100) RETURNING id",
    )
    .bind(library)
    .fetch_one(&db.write)
    .await
    .unwrap();

    let missing = app
        .call(Method::POST, "/api/v1/karaoke/rooms", Some(&admin), Some(json!({"itemId": 999_999})))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    let created = app
        .call(
            Method::POST,
            "/api/v1/karaoke/rooms",
            Some(&admin),
            Some(json!({"itemId": song, "positionMs": 0})),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let code = created.body["room"]["code"].as_str().unwrap().to_owned();
    let host_member = created.body["memberId"].as_str().unwrap().to_owned();
    assert_eq!(created.body["room"]["title"], "Made-up song");

    // A wrong code is not found; the right one in lower case with a dash joins.
    let wrong = app.call(Method::POST, "/api/v1/karaoke/rooms/ZZZZZ/join", Some(&anna), None).await;
    assert_eq!(wrong.status, StatusCode::NOT_FOUND);
    let typed = format!("{}-{}", &code[..2], &code[2..]).to_lowercase();
    let joined = app
        .call(Method::POST, &format!("/api/v1/karaoke/rooms/{typed}/join"), Some(&anna), None)
        .await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
    let anna_member = joined.body["memberId"].as_str().unwrap().to_owned();
    // Nobody signed in gets nothing.
    let anonymous =
        app.call(Method::GET, &format!("/api/v1/karaoke/rooms/{code}"), None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone().into_make_service_with_connect_info::<std::net::SocketAddr>();
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let mut tv = open(address, &admin, &code, &host_member).await;
    let mut phone = open(address, &anna, &code, &anna_member).await;

    // The clock check answers with the server's time.
    send(&mut phone, json!({"type": "ping", "t": 42.0})).await;
    let pong = wait_for(&mut phone, |m| m["type"] == "pong").await;
    assert_eq!(pong["t"], 42.0);
    assert!(pong["serverMs"].as_i64().unwrap() > 0);

    // The TV's position reaches the phone.
    send(&mut tv, json!({"type": "clock", "itemId": song, "positionMs": 31_000, "playing": true}))
        .await;
    let clock = wait_for(&mut phone, |m| m["type"] == "clock").await;
    assert_eq!(clock["clock"]["positionMs"], 31_000);
    assert_eq!(clock["clock"]["playing"], true);

    // The phone sings; its score reaches the TV's leaderboard.
    send(&mut phone, json!({"type": "singer", "name": "Anna", "singing": true, "voice": 0})).await;
    send(&mut phone, json!({"type": "score", "score": 4_250})).await;
    let room = wait_for(&mut tv, |m| {
        m["type"] == "room"
            && m["room"]["members"].as_array().unwrap().iter().any(|p| p["score"] == 4_250)
    })
    .await;
    let singer = room["room"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == anna_member.as_str())
        .unwrap()
        .clone();
    assert_eq!(singer["singing"], true);
    assert_eq!(singer["name"], "Anna");

    // A phone cannot move the song.
    send(&mut phone, json!({"type": "clock", "itemId": song, "positionMs": 0, "playing": false}))
        .await;
    send(&mut phone, json!({"type": "ping", "t": 1.0})).await;
    wait_for(&mut phone, |m| m["type"] == "pong").await;
    let room =
        app.call(Method::GET, &format!("/api/v1/karaoke/rooms/{code}"), Some(&anna), None).await;
    assert_eq!(room.body["clock"]["positionMs"], 31_000);

    // The TV closes the room and the phone is told.
    let closed = app
        .call(
            Method::POST,
            &format!("/api/v1/karaoke/rooms/{code}/leave"),
            Some(&admin),
            Some(json!({"memberId": host_member})),
        )
        .await;
    assert_eq!(closed.status, StatusCode::NO_CONTENT);
    let left = wait_for(&mut phone, |m| m["type"] == "left").await;
    assert!(left["reason"].as_str().unwrap().contains("closed"));
    let gone =
        app.call(Method::GET, &format!("/api/v1/karaoke/rooms/{code}"), Some(&anna), None).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    server.abort();
}
