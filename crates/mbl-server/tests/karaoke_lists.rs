//! Karaoke lists and a room's song queue (K7 Y6c): an account's own lists, songs it may sing,
//! and members adding songs and lists to the room the TV plays from. Then (Y6d) the song's
//! history and the top lists.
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

async fn insert_item(
    db: &mbl_db::Db,
    lib: i64,
    kind: &str,
    parent: Option<i64>,
    title: &str,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, added_at, updated_at)
         VALUES (?, ?, ?, ?, lower(?), 100, 100) RETURNING id",
    )
    .bind(lib)
    .bind(kind)
    .bind(parent)
    .bind(title)
    .bind(title)
    .fetch_one(&db.write)
    .await
    .unwrap()
}

fn titles(songs: &Value) -> Vec<String> {
    songs.as_array().unwrap().iter().map(|s| s["title"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn lists_are_kept_per_account_and_fill_a_rooms_song_queue() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    let music = app.media_dir("Music");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [music] })),
        )
        .await;
    assert_eq!(lib.status, StatusCode::CREATED, "{}", lib.body);
    let lib = lib.body["id"].as_i64().unwrap();
    // Made-up songs.
    let artist = insert_item(&db, lib, "artist", None, "Nobody").await;
    let album = insert_item(&db, lib, "album", Some(artist), "Songs").await;
    let first = insert_item(&db, lib, "track", Some(album), "First Tune").await;
    let second = insert_item(&db, lib, "track", Some(album), "Second Tune").await;
    let third = insert_item(&db, lib, "track", Some(album), "Third Tune").await;

    // Anna's list: tracks with their artist, in the order she chose.
    let made = app
        .call(
            Method::POST,
            "/api/v1/karaoke/lists",
            Some(&anna),
            Some(json!({ "name": " Friday " })),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["name"], "Friday");
    let list = made.body["id"].as_i64().unwrap();
    let songs_url = format!("/api/v1/karaoke/lists/{list}/songs");
    for item in [first, second] {
        let res =
            app.call(Method::POST, &songs_url, Some(&anna), Some(json!({ "itemId": item }))).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    }
    let res =
        app.call(Method::POST, &songs_url, Some(&anna), Some(json!({ "itemId": 999_999 }))).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = app.call(Method::POST, &songs_url, Some(&anna), Some(json!({}))).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = app
        .call(Method::POST, "/api/v1/karaoke/lists", Some(&anna), Some(json!({ "name": "  " })))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    let detail =
        app.call(Method::GET, &format!("/api/v1/karaoke/lists/{list}"), Some(&anna), None).await;
    assert_eq!(titles(&detail.body["entries"]), ["First Tune", "Second Tune"]);
    assert_eq!(detail.body["entries"][0]["artist"], "Nobody");
    assert_eq!(detail.body["entries"][0]["itemId"], first);
    let ids: Vec<i64> = detail.body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_i64().unwrap())
        .collect();
    let res = app
        .call(
            Method::PUT,
            &format!("/api/v1/karaoke/lists/{list}/order"),
            Some(&anna),
            Some(json!({ "songs": [ids[1], ids[0]] })),
        )
        .await;
    assert_eq!(titles(&res.body["entries"]), ["Second Tune", "First Tune"]);
    let all = app.call(Method::GET, "/api/v1/karaoke/lists", Some(&anna), None).await;
    assert_eq!(all.body[0]["songs"], 2);

    // Another account sees none of it.
    let theirs = app.call(Method::GET, "/api/v1/karaoke/lists", Some(&admin), None).await;
    assert_eq!(theirs.body, json!([]));
    for (method, path) in [
        (Method::GET, format!("/api/v1/karaoke/lists/{list}")),
        (Method::DELETE, format!("/api/v1/karaoke/lists/{list}")),
        (Method::DELETE, format!("/api/v1/karaoke/lists/{list}/songs/{}", ids[0])),
    ] {
        let res = app.call(method, &path, Some(&admin), None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
    }
    let res =
        app.call(Method::POST, &songs_url, Some(&admin), Some(json!({ "itemId": third }))).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // The TV opens a room; Anna's phone puts her list and a song in its queue.
    let created = app
        .call(
            Method::POST,
            "/api/v1/karaoke/rooms",
            Some(&admin),
            Some(json!({ "itemId": first, "positionMs": 0 })),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let code = created.body["room"]["code"].as_str().unwrap().to_owned();
    let host = created.body["memberId"].as_str().unwrap().to_owned();
    assert_eq!(created.body["room"]["songs"], json!([]));
    let joined = app
        .call(Method::POST, &format!("/api/v1/karaoke/rooms/{code}/join"), Some(&anna), None)
        .await;
    let member = joined.body["memberId"].as_str().unwrap().to_owned();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.router.clone().into_make_service_with_connect_info::<std::net::SocketAddr>();
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut tv = open(address, &admin, &code, &host).await;
    let mut phone = open(address, &anna, &code, &member).await;

    send(&mut phone, json!({ "type": "addList", "listId": list })).await;
    send(&mut phone, json!({ "type": "addSong", "itemId": third })).await;
    let room = wait_for(&mut tv, |m| {
        m["type"] == "room" && m["room"]["songs"].as_array().is_some_and(|s| s.len() == 3)
    })
    .await;
    let queue = &room["room"]["songs"];
    assert_eq!(titles(queue), ["Second Tune", "First Tune", "Third Tune"]);
    assert_eq!(queue[0]["addedBy"], member.as_str());
    assert_eq!(queue[0]["artist"], "Nobody");
    let third_id = queue[2]["id"].as_u64().unwrap();
    let second_id = queue[0]["id"].as_u64().unwrap();

    // Only the host moves songs; the phone may take off its own.
    send(&mut phone, json!({ "type": "moveSong", "id": third_id, "to": 0 })).await;
    send(&mut tv, json!({ "type": "moveSong", "id": third_id, "to": 0 })).await;
    let room = wait_for(&mut tv, |m| {
        m["type"] == "room" && m["room"]["songs"][0]["title"] == "Third Tune"
    })
    .await;
    assert_eq!(titles(&room["room"]["songs"]), ["Third Tune", "Second Tune", "First Tune"]);
    send(&mut phone, json!({ "type": "removeSong", "id": second_id })).await;
    let room = wait_for(&mut tv, |m| {
        m["type"] == "room" && m["room"]["songs"].as_array().is_some_and(|s| s.len() == 2)
    })
    .await;
    assert_eq!(titles(&room["room"]["songs"]), ["Third Tune", "First Tune"]);

    // The TV plays the next song: it leaves the queue.
    send(&mut tv, json!({ "type": "clock", "itemId": third, "positionMs": 0, "playing": true }))
        .await;
    let room = wait_for(&mut phone, |m| {
        m["type"] == "room" && m["room"]["songs"].as_array().is_some_and(|s| s.len() == 1)
    })
    .await;
    assert_eq!(titles(&room["room"]["songs"]), ["First Tune"]);
    assert_eq!(room["room"]["clock"]["itemId"], third);

    // Deleting the list leaves the room's queue as it is.
    let res =
        app.call(Method::DELETE, &format!("/api/v1/karaoke/lists/{list}"), Some(&anna), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res =
        app.call(Method::GET, &format!("/api/v1/karaoke/lists/{list}"), Some(&anna), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // Y6d: Anna sings, the song ends; it is in the history of both who were in the room.
    send(&mut phone, json!({"type": "singer", "name": "Anna", "singing": true, "voice": 0})).await;
    send(&mut phone, json!({"type": "score", "score": 4_000})).await;
    wait_for(&mut tv, |m| {
        m["type"] == "room"
            && m["room"]["members"].as_array().unwrap().iter().any(|p| p["score"] == 4_000)
    })
    .await;
    send(&mut tv, json!({"type": "teams", "count": 2})).await;
    send(&mut phone, json!({"type": "team", "team": 1})).await;
    wait_for(&mut tv, |m| m["type"] == "room" && m["room"]["teams"][1]["singers"] == 1).await;
    send(&mut tv, json!({"type": "finished"})).await;
    wait_for(&mut phone, |m| m["type"] == "room" && !m["room"]["result"].is_null()).await;

    let history = app.call(Method::GET, "/api/v1/karaoke/history", Some(&anna), None).await;
    assert_eq!(history.status, StatusCode::OK, "{}", history.body);
    let sung = &history.body["songs"];
    assert_eq!(sung.as_array().unwrap().len(), 1, "{}", history.body);
    assert_eq!(sung[0]["room"], code.as_str());
    assert_eq!(sung[0]["itemId"], third);
    assert_eq!(sung[0]["title"], "Third Tune");
    assert_eq!(sung[0]["singers"][0]["score"], 4_000);
    assert_eq!(sung[0]["singers"][0]["mine"], true);
    assert_eq!(sung[0]["singers"][1]["score"], 0, "the TV was in the room too");
    assert_eq!(sung[0]["singers"][0]["team"], 1);
    assert!(sung[0]["singers"][1].get("team").is_none());
    assert_eq!(sung[0]["teams"], json!([{ "id": 1, "score": 4_000, "singers": 1 }]));
    assert!(history.body["next"].is_null());
    let hosts = app.call(Method::GET, "/api/v1/karaoke/history", Some(&admin), None).await;
    assert_eq!(hosts.body["songs"][0]["singers"][0]["mine"], false);
    // Someone who was not in the room sees nothing.
    let bo = app.create_user(&admin, "bo").await;
    let theirs = app.call(Method::GET, "/api/v1/karaoke/history", Some(&bo), None).await;
    assert_eq!(theirs.body["songs"], json!([]));

    let top = app.call(Method::GET, "/api/v1/karaoke/top?period=week", Some(&anna), None).await;
    assert_eq!(top.status, StatusCode::OK, "{}", top.body);
    assert_eq!(top.body["period"], "week");
    assert_eq!(top.body["singers"][0]["name"], "Anna");
    assert_eq!(top.body["singers"][0]["mine"], true);
    assert_eq!(top.body["singers"][0]["average"], 4_000);
    assert_eq!(top.body["singers"].as_array().unwrap().len(), 1, "the TV did not sing");
    assert_eq!(top.body["songs"][0]["itemId"], third);
    assert_eq!(top.body["songs"][0]["title"], "Nobody – Third Tune");
    assert_eq!(top.body["songs"][0]["times"], 1);
    assert_eq!(top.body["mine"][0]["best"], 4_000);
    let others = app.call(Method::GET, "/api/v1/karaoke/top", Some(&admin), None).await;
    assert_eq!(others.body["period"], "month");
    assert_eq!(others.body["singers"][0]["mine"], false);
    assert_eq!(others.body["mine"], json!([]));
    let res = app.call(Method::GET, "/api/v1/karaoke/top?period=year", Some(&anna), None).await;
    assert!(res.status.is_client_error());
    server.abort();
}
