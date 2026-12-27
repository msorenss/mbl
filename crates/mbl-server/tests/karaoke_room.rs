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

    // The TV plays the song in another key, and the phone is told. The TV hears the room back
    // each time, also when nothing changed: its app says it until the room has the right key.
    assert_eq!(room.body["maxKey"], 6);
    assert!(room.body.get("key").is_none());
    send(&mut phone, json!({"type": "key", "semitones": 5})).await;
    for _ in 0..2 {
        send(&mut tv, json!({"type": "key", "semitones": -3})).await;
        wait_for(&mut tv, |m| m["type"] == "room" && m["room"]["key"] == -3).await;
    }
    wait_for(&mut phone, |m| {
        assert_ne!(m["room"]["key"], 5, "a phone cannot change the key");
        m["type"] == "room" && m["room"]["key"] == -3
    })
    .await;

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

async fn open_guest(address: std::net::SocketAddr, token: &str) -> Socket {
    let mut request =
        format!("ws://{address}/api/v1/karaoke/guest/socket").into_client_request().unwrap();
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", format!("mbl.v1, guest.{token}").parse().unwrap());
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

async fn as_guest(app: &TestApp, method: Method, uri: &str, token: &str) -> (StatusCode, Value) {
    let request = axum::http::Request::builder()
        .method(method)
        .uri(uri)
        .header("x-mbl-karaoke-guest", token)
        .body(axum::body::Body::empty())
        .unwrap();
    let res = app.send(request).await;
    (res.status, res.body)
}

#[tokio::test]
async fn guests_sing_and_a_finished_song_keeps_its_high_scores() {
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
    let library = library.body["id"].as_i64().unwrap();
    let song: i64 = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, title, sort_title, added_at, updated_at)
         VALUES (?, 'track', 'Made-up song', 'made-up song', 100, 100) RETURNING id",
    )
    .bind(library)
    .fetch_one(&db.write)
    .await
    .unwrap();
    // The song sits on an album by an artist, for a following device's info line.
    let artist: i64 = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, title, sort_title, added_at, updated_at)
         VALUES (?, 'artist', 'Made-up band', 'made-up band', 100, 100) RETURNING id",
    )
    .bind(library)
    .fetch_one(&db.write)
    .await
    .unwrap();
    let album: i64 = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, added_at, updated_at)
         VALUES (?, 'album', ?, 'Made-up album', 'made-up album', 100, 100) RETURNING id",
    )
    .bind(library)
    .bind(artist)
    .fetch_one(&db.write)
    .await
    .unwrap();
    sqlx::query("UPDATE media_items SET parent_id = ?, duration_ms = 180000 WHERE id = ?")
        .bind(album)
        .bind(song)
        .execute(&db.write)
        .await
        .unwrap();
    let created = app
        .call(Method::POST, "/api/v1/karaoke/rooms", Some(&admin), Some(json!({"itemId": song})))
        .await;
    let code = created.body["room"]["code"].as_str().unwrap().to_owned();
    let host_member = created.body["memberId"].as_str().unwrap().to_owned();
    let joined = app
        .call(Method::POST, &format!("/api/v1/karaoke/rooms/{code}/join"), Some(&anna), None)
        .await;
    let anna_member = joined.body["memberId"].as_str().unwrap().to_owned();

    // Guests are off until the host lets them in.
    let guest_join = format!("/api/v1/karaoke/rooms/{code}/guest");
    let refused = app.call(Method::POST, &guest_join, None, Some(json!({"name": "Dee"}))).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone().into_make_service_with_connect_info::<std::net::SocketAddr>();
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut tv = open(address, &admin, &code, &host_member).await;
    let mut phone = open(address, &anna, &code, &anna_member).await;
    send(&mut tv, json!({"type": "guests", "allowed": true})).await;
    wait_for(&mut tv, |m| m["type"] == "room" && m["room"]["guests"] == true).await;

    let guest = app.call(Method::POST, &guest_join, None, Some(json!({"name": "Dee"}))).await;
    assert_eq!(guest.status, StatusCode::CREATED, "{}", guest.body);
    let token = guest.body["token"].as_str().unwrap().to_owned();
    let (status, room) = as_guest(&app, Method::GET, "/api/v1/karaoke/guest", &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(room["title"], "Made-up song");
    let (status, _) = as_guest(&app, Method::GET, "/api/v1/karaoke/guest", "made-up").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // The token reads the room's song as the host (this one has no lyrics): not refused.
    let (status, _) = as_guest(&app, Method::GET, "/api/v1/karaoke/guest/lyrics", &token).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A following guest sees the song's artist, album and length, and its cover (none here).
    let (status, info) = as_guest(&app, Method::GET, "/api/v1/karaoke/guest/info", &token).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["title"], "Made-up song");
    assert_eq!(info["artist"], "Made-up band");
    assert_eq!(info["album"], "Made-up album");
    assert_eq!(info["durationMs"], 180_000);
    let (status, _) = as_guest(&app, Method::GET, "/api/v1/karaoke/guest/cover", &token).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = as_guest(&app, Method::GET, "/api/v1/karaoke/guest/info", "made-up").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // A guest token is no account.
    let (status, _) = as_guest(&app, Method::GET, "/api/v1/libraries", &token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let mut dee = open_guest(address, &token).await;
    send(&mut dee, json!({"type": "queue", "join": true})).await;
    send(&mut dee, json!({"type": "score", "score": 3_000})).await;
    send(&mut phone, json!({"type": "score", "score": 5_000})).await;
    wait_for(&mut tv, |m| {
        m["type"] == "room"
            && m["room"]["queue"].as_array().unwrap().len() == 1
            && m["room"]["members"].as_array().unwrap().iter().filter(|p| p["score"] != 0).count()
                == 2
    })
    .await;

    // The song ends: everyone sees the ranking, the queue moves on, the scores are kept.
    send(&mut tv, json!({"type": "finished"})).await;
    let done = wait_for(&mut dee, |m| m["type"] == "room" && !m["room"]["result"].is_null()).await;
    let result = &done["room"]["result"];
    assert_eq!(result["newRecord"], true);
    let ranking: Vec<(&str, i64)> = result["ranking"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["name"].as_str().unwrap(), r["score"].as_i64().unwrap()))
        .collect();
    assert_eq!(ranking, [("anna", 5_000), ("Dee", 3_000)]);
    assert!(done["room"]["queue"].as_array().unwrap().is_empty());
    let scores = app
        .call(Method::GET, &format!("/api/v1/items/{song}/karaoke/scores"), Some(&anna), None)
        .await;
    assert_eq!(scores.status, StatusCode::OK);
    assert_eq!(scores.body[0]["name"], "anna");
    assert_eq!(scores.body[0]["mine"], true);
    assert_eq!(scores.body[1]["mine"], false);

    // A lower score next time is no record.
    send(&mut phone, json!({"type": "score", "score": 1_000})).await;
    wait_for(&mut tv, |m| {
        m["type"] == "room"
            && m["room"]["members"].as_array().unwrap().iter().any(|p| p["score"] == 1_000)
    })
    .await;
    send(&mut tv, json!({"type": "finished"})).await;
    let again = wait_for(&mut tv, |m| m["type"] == "room" && m["room"]["result"]["id"] == 2).await;
    assert_eq!(again["room"]["result"]["newRecord"], false);

    let (status, _) = as_guest(&app, Method::POST, "/api/v1/karaoke/guest/leave", &token).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = as_guest(&app, Method::GET, "/api/v1/karaoke/guest", &token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    server.abort();
}

/// Easy is ranked and in the history, but is no high score, no record and in no top list.
#[tokio::test]
async fn easy_is_ranked_but_not_a_high_score() {
    let (app, db, services) = TestApp::new_with_services().await;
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
    let song: i64 = sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, title, sort_title, added_at, updated_at)
         VALUES (?, 'track', 'Made-up song', 'made-up song', 100, 100) RETURNING id",
    )
    .bind(library.body["id"].as_i64().unwrap())
    .fetch_one(&db.write)
    .await
    .unwrap();
    let created = app
        .call(Method::POST, "/api/v1/karaoke/rooms", Some(&admin), Some(json!({"itemId": song})))
        .await;
    let code = created.body["room"]["code"].as_str().unwrap().to_owned();
    let host = created.body["memberId"].as_str().unwrap().to_owned();
    let joined = app
        .call(Method::POST, &format!("/api/v1/karaoke/rooms/{code}/join"), Some(&anna), None)
        .await;
    let phone = joined.body["memberId"].as_str().unwrap().to_owned();
    let actor_of = |admin: bool| {
        let db = db.clone();
        async move {
            let id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE is_admin = ?")
                .bind(admin)
                .fetch_one(&db.read)
                .await
                .unwrap();
            let user = mbl_core::UserId(id);
            mbl_db::repo::access::actor_for_user(&db, user).await.unwrap().unwrap()
        }
    };
    let send = |who: mbl_core::Actor, member: String, message: Value| {
        let (karaoke, code) = (services.karaoke.clone(), code.clone());
        async move {
            let caller = mbl_service::karaoke::Caller::User(who);
            let message = serde_json::from_value(message).unwrap();
            karaoke.handle(&caller, &code, &member, message).await.unwrap();
        }
    };
    let (ann, bo) = (actor_of(false).await, actor_of(true).await);
    let sing = |name: &str, level: &str| json!({"type": "singer", "name": name, "singing": true, "voice": 0, "level": level});
    send(ann.clone(), phone.clone(), sing("Ann", "easy")).await;
    send(ann.clone(), phone.clone(), json!({"type": "score", "score": 9_000})).await;
    send(bo.clone(), host.clone(), sing("Bo", "hard")).await;
    send(bo.clone(), host.clone(), json!({"type": "score", "score": 5_000})).await;
    send(bo, host, json!({"type": "finished"})).await;

    let room =
        app.call(Method::GET, &format!("/api/v1/karaoke/rooms/{code}"), Some(&admin), None).await;
    let result = &room.body["result"];
    assert_eq!(result["ranking"][0]["name"], "Ann");
    assert_eq!(result["ranking"][0]["level"], "easy");
    assert_eq!(result["ranking"][1]["level"], "hard");
    assert_eq!(result["newRecord"], false);

    let scores = app
        .call(Method::GET, &format!("/api/v1/items/{song}/karaoke/scores"), Some(&admin), None)
        .await;
    let scores = scores.body.as_array().unwrap().clone();
    assert_eq!(scores.len(), 1, "{scores:?}");
    assert_eq!((&scores[0]["name"], &scores[0]["level"]), (&json!("Bo"), &json!("hard")));

    let history = app.call(Method::GET, "/api/v1/karaoke/history", Some(&anna), None).await;
    let singers = &history.body["songs"][0]["singers"];
    assert_eq!((&singers[0]["name"], &singers[0]["level"]), (&json!("Ann"), &json!("easy")));
    let top = app.call(Method::GET, "/api/v1/karaoke/top?period=all", Some(&anna), None).await;
    assert_eq!(top.status, StatusCode::OK, "{}", top.body);
    let names: Vec<_> =
        top.body["singers"].as_array().unwrap().iter().map(|s| s["name"].clone()).collect();
    assert_eq!(names, [json!("Bo")]);
    assert_eq!(top.body["songs"][0]["best"], 5_000);
    assert_eq!(top.body["mine"], json!([]));
}
