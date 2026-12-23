//! A person's Spotify playlists made into MBL's own playlist and karaoke list. Spotify is
//! played by a fake that checks PKCE, renews tokens, hides others' playlists and pages.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{Res, TestApp};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const CLIENT: &str = "0123456789abcdef0123456789abcdef";
const HOST: &str = "127.0.0.1:8420";

#[derive(Default)]
struct Fake {
    /// The challenge of the sign-in in progress, as `/authorize` would have got it.
    challenge: String,
    access: String,
    refresh: String,
    issued: u32,
    /// The person took the app's access away.
    ended: bool,
    /// The app's owner has not listed the person.
    not_listed: bool,
    /// Answer the next read with 429 and a second to wait.
    busy: bool,
    reads: Vec<String>,
    /// The commands for the player, as `METHOD path?query body`.
    commands: Vec<String>,
    /// Why commands are refused: a status and Spotify's reason.
    refuse: Option<(u16, &'static str)>,
    /// Spotify is open on a speaker.
    open: bool,
    /// The approval gives only the playlists.
    read_only: bool,
}
type Shared = Arc<Mutex<Fake>>;

async fn token(State(fake): State<Shared>, body: String) -> Response {
    let form: HashMap<String, String> = reqwest::Url::parse(&format!("http://form.test/?{body}"))
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect();
    let mut fake = fake.lock().unwrap();
    assert_eq!(form["client_id"], CLIENT);
    let fine = match form["grant_type"].as_str() {
        "authorization_code" => {
            assert_eq!(form["redirect_uri"], format!("http://{HOST}/api/v1/spotify/callback"));
            form["code"] == "good"
                && URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes()))
                    == fake.challenge
        }
        "refresh_token" => !fake.ended && form["refresh_token"] == fake.refresh,
        _ => false,
    };
    if !fine {
        return (StatusCode::BAD_REQUEST, axum::Json(json!({ "error": "invalid_grant" })))
            .into_response();
    }
    fake.issued += 1;
    fake.access = format!("access-{}", fake.issued);
    fake.refresh = format!("refresh-{}", fake.issued);
    let mut answer = json!({ "access_token": fake.access, "token_type": "Bearer",
        "expires_in": 3600, "refresh_token": fake.refresh });
    if fake.read_only {
        answer["scope"] = json!("playlist-read-private user-library-read");
    }
    axum::Json(answer).into_response()
}

fn track(title: &str, artists: &[&str], ms: i64) -> Value {
    json!({ "type": "track", "name": title, "duration_ms": ms,
        "artists": artists.iter().map(|a| json!({ "name": a })).collect::<Vec<_>>(),
        "album": { "name": "Some Album" },
        "external_urls": { "spotify": "https://open.spotify.com/track/x" } })
}

/// The playlist "Party": 61 entries, so two pages. Made-up songs.
fn party() -> Vec<Value> {
    let mut songs = vec![
        track("Blue Door - 2011 Remaster", &["Nobody"], 201_000),
        track("Red Window", &["Nobody", "Guest"], 100_000),
        track("Not In MBL", &["Nobody"], 90_000),
        json!({ "type": "episode", "name": "A talk" }),
        track("Blue Door - 2011 Remaster", &["Nobody"], 201_000),
    ];
    songs.extend((0..55).map(|n| track(&format!("Filler {n}"), &["Else"], 60_000)));
    songs.push(track("Sung Song", &["Nobody"], 5_000));
    songs.into_iter().map(|s| json!({ "added_at": "2026-01-01T00:00:00Z", "item": s })).collect()
}

fn speaker() -> Value {
    json!({ "id": "abc123", "name": "Kitchen", "type": "Speaker", "is_active": true,
        "is_restricted": false, "volume_percent": 40, "supports_volume": true })
}

fn page(all: &[Value], query: &HashMap<String, String>) -> Value {
    let number = |name: &str| query.get(name).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let items: Vec<_> = all.iter().skip(number("offset")).take(number("limit")).collect();
    json!({ "total": all.len(), "items": items })
}

async fn api(
    State(fake): State<Shared>,
    Path(path): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let mut fake = fake.lock().unwrap();
    let sent = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("");
    if sent != format!("Bearer {}", fake.access) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if std::mem::take(&mut fake.busy) {
        return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "1")]).into_response();
    }
    fake.reads.push(path.clone());
    let answer = match path.as_str() {
        "me" if fake.not_listed => return StatusCode::FORBIDDEN.into_response(),
        "me" => json!({ "id": "anna-sp", "display_name": "Anna S" }),
        "me/tracks" => page(
            &[json!({ "added_at": "x", "track": track("Red Window", &["Nobody"], 100_000) })],
            &query,
        ),
        "me/playlists" => page(
            &[
                json!({ "id": "party1", "name": "Party", "collaborative": false,
                    "owner": { "id": "anna-sp", "display_name": "Anna S" }, "items": { "total": 61 },
                    "external_urls": { "spotify": "https://open.spotify.com/playlist/party1" },
                    "images": [{ "url": "https://i.scdn.co/image/1" }] }),
                json!({ "id": "hits", "name": "Hits", "owner": { "id": "spotify" },
                    "tracks": { "total": 50 }, "images": null }),
            ],
            &query,
        ),
        "playlists/party1" => json!({ "name": "Party",
            "external_urls": { "spotify": "https://open.spotify.com/playlist/party1" } }),
        "playlists/party1/items" => page(&party(), &query),
        "me/player" if !fake.open => return StatusCode::NO_CONTENT.into_response(),
        "me/player" => json!({ "is_playing": true, "progress_ms": 5_000,
            "currently_playing_type": "track", "device": speaker(),
            "item": track("Blue Door", &["Nobody"], 200_000),
            "actions": { "disallows": { "resuming": true, "skipping_prev": true } } }),
        "me/player/devices" => {
            json!({ "devices": if fake.open { vec![speaker()] } else { vec![] } })
        }
        "playlists/hits" => json!({ "name": "Hits" }),
        "playlists/hits/items" => return StatusCode::FORBIDDEN.into_response(),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    axum::Json(answer).into_response()
}

/// The player's commands; one without a body must still say how long it is.
async fn command(
    State(fake): State<Shared>,
    method: Method,
    uri: axum::http::Uri,
    headers: HeaderMap,
    body: String,
) -> Response {
    let mut fake = fake.lock().unwrap();
    if headers[header::AUTHORIZATION] != format!("Bearer {}", fake.access) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !headers.contains_key(header::CONTENT_LENGTH) {
        return StatusCode::LENGTH_REQUIRED.into_response();
    }
    if let Some((status, reason)) = fake.refuse {
        let error = json!({ "error": { "status": status, "message": "no", "reason": reason } });
        return (StatusCode::from_u16(status).unwrap(), axum::Json(error)).into_response();
    }
    let path = uri.path_and_query().unwrap().as_str().trim_start_matches("/v1").to_owned();
    fake.commands.push(format!("{method} {path} {body}").trim_end().to_owned());
    StatusCode::NO_CONTENT.into_response()
}

async fn spawn_spotify() -> (String, Shared) {
    let fake: Shared = Arc::default();
    let router = Router::new()
        .route("/api/token", post(token))
        .route("/v1/{*path}", get(api).put(command).post(command))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, fake)
}

/// A request to MBL at an address Spotify accepts.
async fn ask(app: &TestApp, method: Method, uri: &str, token: &str, body: Option<Value>) -> Res {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, HOST)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    app.send(req).await
}

/// The browser coming back from Spotify; where MBL sends it.
async fn come_back(app: &TestApp, query: &str, cookie: Option<&str>) -> String {
    let mut req = Request::builder()
        .uri(format!("/api/v1/spotify/callback?{query}"))
        .header(header::HOST, HOST);
    if let Some(cookie) = cookie {
        req = req.header(header::COOKIE, cookie);
    }
    let res = app.send(req.body(Body::empty()).unwrap()).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    res.headers[header::LOCATION].to_str().unwrap().to_owned()
}

/// Starts a sign-in: its state and the cookie the browser got.
async fn start(app: &TestApp, fake: &Shared, token: &str) -> (String, String) {
    let res = ask(app, Method::POST, "/api/v1/users/me/spotify/connect", token, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert!(res.body.get("state").is_none());
    let url = reqwest::Url::parse(res.body["url"].as_str().unwrap()).unwrap();
    let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(url.path(), "/authorize");
    assert_eq!(query["code_challenge_method"], "S256");
    assert!(
        !query["scope"].contains("playlist-modify") && !query["scope"].contains("library-modify")
    );
    fake.lock().unwrap().challenge = query["code_challenge"].clone();
    let cookie = res.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"), "{cookie}");
    (query["state"].clone(), cookie.split(';').next().unwrap().to_owned())
}

async fn insert_item(
    db: &mbl_db::Db,
    lib: i64,
    kind: &str,
    parent: Option<i64>,
    title: &str,
    ms: i64,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, duration_ms, added_at, updated_at)
         VALUES (?, ?, ?, ?, lower(?), ?, 100, 100) RETURNING id",
    )
    .bind(lib)
    .bind(kind)
    .bind(parent)
    .bind(title)
    .bind(title)
    .bind(ms)
    .fetch_one(&db.write)
    .await
    .unwrap()
}

async fn add_file(db: &mbl_db::Db, item: i64, path: &std::path::Path) {
    std::fs::write(path, b"not really audio").unwrap();
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container, audio_codec) VALUES (?, 'mp3', 'mp3') RETURNING id",
    )
    .bind(item)
    .fetch_one(&db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, probe, part_index)
         VALUES (?, ?, 16, 1, 5000, '{}', 0)",
    )
    .bind(version)
    .bind(path.to_str().unwrap())
    .execute(&db.write)
    .await
    .unwrap();
}

async fn setting(db: &mbl_db::Db, key: &str, value: &str) {
    mbl_db::repo::settings::SettingsRepo::new(db.clone()).set(key, value).await.unwrap();
}

#[tokio::test]
async fn a_playlist_becomes_an_mbl_playlist_and_a_karaoke_list() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let music = std::path::PathBuf::from(app.media_dir("Music"));
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [music] })),
        )
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let artist = insert_item(&db, lib, "artist", None, "Nobody", 0).await;
    let album = insert_item(&db, lib, "album", Some(artist), "Doors", 0).await;
    let blue = insert_item(&db, lib, "track", Some(album), "Blue Door", 200_000).await;
    let red = insert_item(&db, lib, "track", Some(album), "Red Window (Live)", 130_000).await;
    let sung = insert_item(&db, lib, "track", Some(album), "Sung Song", 5_000).await;
    // Its file is gone, so MBL does not have it.
    insert_item(&db, lib, "track", Some(album), "Not In MBL", 90_000).await;
    for (item, name) in [(blue, "blue"), (red, "red"), (sung, "sung")] {
        add_file(&db, item, &music.join(format!("{name}.mp3"))).await;
    }
    std::fs::write(
        music.join("sung.txt"),
        "#TITLE:Sung Song\n#ARTIST:Nobody\n#MP3:sung.mp3\n#BPM:300\n#GAP:0\n: 0 4 0 la\nE\n",
    )
    .unwrap();
    services.song_book.sweep_and_wait().await.unwrap();
    let anna = app.create_user(&admin, "anna").await;
    let bert = app.create_user(&admin, "bert").await;

    // Off until an administrator enters the app; only a real client ID is taken.
    let me = "/api/v1/users/me/spotify";
    let status = ask(&app, Method::GET, me, &anna, None).await.body;
    assert_eq!((&status["available"], &status["connected"]), (&json!(false), &json!(false)));
    let res = ask(&app, Method::POST, &format!("{me}/connect"), &anna, None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let system = "/api/v1/system/spotify";
    let set = |id: &str| Some(json!({ "clientId": id }));
    let res = ask(&app, Method::PUT, system, &anna, set(CLIENT)).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = ask(&app, Method::PUT, system, &admin, set("nope")).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = ask(&app, Method::PUT, system, &admin, set(CLIENT)).await;
    assert_eq!(res.body["redirectUri"], format!("http://{HOST}/api/v1/spotify/callback"));
    assert_eq!(res.body["addressOk"], true);
    let (base, fake) = spawn_spotify().await;
    setting(&db, "spotify_accounts_url", &base).await;
    setting(&db, "spotify_api_url", &format!("{base}/v1")).await;

    // Spotify would refuse an address that is not https.
    let res = app.call(Method::POST, &format!("{me}/connect"), Some(&anna), None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Another browser, a refusal, a used state and an unlisted person do not connect.
    let (state, cookie) = start(&app, &fake, &anna).await;
    let back = |state: &str| format!("code=good&state={state}");
    assert_eq!(come_back(&app, &back(&state), None).await, "/spotify?problem=browser");
    assert_eq!(come_back(&app, &back(&state), Some(&cookie)).await, "/spotify?problem=expired");
    let (state, cookie) = start(&app, &fake, &anna).await;
    let denied = format!("error=access_denied&state={state}");
    assert_eq!(come_back(&app, &denied, Some(&cookie)).await, "/spotify?problem=denied");
    fake.lock().unwrap().not_listed = true;
    let (state, cookie) = start(&app, &fake, &anna).await;
    let landed = come_back(&app, &back(&state), Some(&cookie)).await;
    assert_eq!(landed, "/spotify?problem=notListed");
    fake.lock().unwrap().not_listed = false;
    let (state, cookie) = start(&app, &fake, &anna).await;
    assert_eq!(come_back(&app, &back(&state), Some(&cookie)).await, "/spotify");
    let status = ask(&app, Method::GET, me, &anna, None).await.body;
    assert_eq!((&status["connected"], &status["name"]), (&json!(true), &json!("Anna S")));

    // The lists; a busy Spotify is asked again after the wait it names.
    fake.lock().unwrap().busy = true;
    let lists = ask(&app, Method::GET, &format!("{me}/playlists"), &anna, None).await;
    assert_eq!(lists.status, StatusCode::OK, "{}", lists.body);
    assert_eq!(lists.body[0]["id"], "saved");
    assert_eq!(lists.body[0]["songs"], 1);
    assert_eq!((&lists.body[1]["name"], &lists.body[1]["songs"]), (&json!("Party"), &json!(61)));
    assert_eq!(lists.body[2]["songs"], 50);
    let res = ask(&app, Method::GET, &format!("{me}/playlists/hits"), &anna, None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    // A refused token is renewed (Spotify replaces both); both pages are read and compared.
    fake.lock().unwrap().access = "taken away".into();
    let party = format!("{me}/playlists/party1");
    let detail = ask(&app, Method::GET, &party, &anna, None).await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.body);
    assert_eq!(fake.lock().unwrap().refresh, "refresh-3");
    let songs = detail.body["songs"].as_array().unwrap();
    assert_eq!((songs.len(), &detail.body["total"]), (60, &json!(61)));
    assert_eq!(songs[0]["track"]["itemId"], blue);
    assert_eq!(songs[0]["track"]["same"], true);
    assert!(songs[0].get("karaoke").is_none());
    assert_eq!(
        (&songs[1]["track"]["itemId"], &songs[1]["track"]["same"]),
        (&json!(red), &json!(false))
    );
    assert!(songs[2].get("track").is_none());
    assert_eq!(songs[59]["karaoke"]["itemId"], sung);
    assert_eq!(songs[59]["karaoke"]["notes"], true);

    // Both lists, without asking Spotify again; a song that is there twice is added once.
    let reads = fake.lock().unwrap().reads.len();
    let import = |target: &str, other: bool| {
        Some(json!({ "target": target, "name": "Party", "otherVersions": other }))
    };
    let made =
        ask(&app, Method::POST, &format!("{party}/import"), &anna, import("playlist", false)).await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    assert_eq!((&made.body["added"], &made.body["leftOut"]), (&json!(2), &json!(57)));
    let items = format!("/api/v1/playlists/{}/items", made.body["id"]);
    assert_eq!(app.call(Method::GET, &items, Some(&anna), None).await.body, json!([blue, sung]));
    let made =
        ask(&app, Method::POST, &format!("{party}/import"), &anna, import("playlist", true)).await;
    let items = format!("/api/v1/playlists/{}/items", made.body["id"]);
    assert_eq!(
        app.call(Method::GET, &items, Some(&anna), None).await.body,
        json!([blue, red, sung])
    );
    let made =
        ask(&app, Method::POST, &format!("{party}/import"), &anna, import("karaokeList", false))
            .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    assert_eq!(made.body["added"], 1);
    let list = format!("/api/v1/karaoke/lists/{}", made.body["id"]);
    let list = app.call(Method::GET, &list, Some(&anna), None).await.body;
    assert_eq!((&list["name"], &list["entries"][0]["itemId"]), (&json!("Party"), &json!(sung)));
    assert_eq!(fake.lock().unwrap().reads.len(), reads);
    // Saved songs hold only another version here.
    let saved = format!("{me}/playlists/saved/import");
    let res = ask(&app, Method::POST, &saved, &anna, import("playlist", false)).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Someone else's connection is their own, and nothing of the playlist is stored.
    let res = ask(&app, Method::GET, &party, &bert, None).await;
    assert_eq!(res.status, StatusCode::CONFLICT);

    // Disconnecting deletes the sign-in and what was in memory; MBL's lists stay.
    let res = ask(&app, Method::DELETE, me, &anna, None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM spotify_accounts")
        .fetch_one(&db.read)
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert_eq!(ask(&app, Method::GET, &party, &anna, None).await.status, StatusCode::CONFLICT);
    assert_eq!(app.call(Method::GET, &items, Some(&anna), None).await.status, StatusCode::OK);

    // An ended sign-in is forgotten, and so is every sign-in when the app is removed.
    let (state, cookie) = start(&app, &fake, &anna).await;
    come_back(&app, &back(&state), Some(&cookie)).await;
    {
        let mut fake = fake.lock().unwrap();
        fake.ended = true;
        fake.access = "gone".into();
    }
    let res = ask(&app, Method::GET, &format!("{me}/playlists"), &anna, None).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(ask(&app, Method::GET, me, &anna, None).await.body["connected"], false);
    let (state, cookie) = start(&app, &fake, &bert).await;
    fake.lock().unwrap().ended = false;
    come_back(&app, &back(&state), Some(&cookie)).await;
    assert_eq!(ask(&app, Method::GET, me, &bert, None).await.body["connected"], true);
    ask(&app, Method::PUT, system, &admin, set("")).await;
    let status = ask(&app, Method::GET, me, &bert, None).await.body;
    assert_eq!((&status["available"], &status["connected"]), (&json!(false), &json!(false)));
}

#[tokio::test]
async fn the_remote_shows_and_controls_what_spotify_plays() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    let (base, fake) = spawn_spotify().await;
    setting(&db, "spotify_client_id", CLIENT).await;
    setting(&db, "spotify_accounts_url", &base).await;
    setting(&db, "spotify_api_url", &format!("{base}/v1")).await;
    let me = "/api/v1/users/me/spotify";
    let player = "/api/v1/users/me/spotify/player";
    let press = |body: Value| ask(&app, Method::POST, player, &anna, Some(body));

    assert_eq!(ask(&app, Method::GET, player, &anna, None).await.status, StatusCode::CONFLICT);
    // An approval without the player asks for a new one; nothing is sent.
    fake.lock().unwrap().read_only = true;
    let (state, cookie) = start(&app, &fake, &anna).await;
    come_back(&app, &format!("code=good&state={state}"), Some(&cookie)).await;
    assert_eq!(ask(&app, Method::GET, me, &anna, None).await.body["canControl"], false);
    assert_eq!(press(json!({ "action": "pause" })).await.status, StatusCode::CONFLICT);
    fake.lock().unwrap().read_only = false;
    let (state, cookie) = start(&app, &fake, &anna).await;
    come_back(&app, &format!("code=good&state={state}"), Some(&cookie)).await;
    assert_eq!(ask(&app, Method::GET, me, &anna, None).await.body["canControl"], true);

    // Spotify is not open anywhere, then it plays on a speaker.
    let idle = ask(&app, Method::GET, player, &anna, None).await;
    assert_eq!(idle.status, StatusCode::OK, "{}", idle.body);
    assert_eq!(idle.body["playing"], false);
    assert!(idle.body.get("device").is_none() && idle.body.get("item").is_none());
    fake.lock().unwrap().open = true;
    let now = ask(&app, Method::GET, player, &anna, None).await.body;
    assert_eq!(
        (&now["item"]["title"], &now["item"]["by"]),
        (&json!("Blue Door"), &json!(["Nobody"]))
    );
    assert_eq!((&now["device"]["name"], &now["device"]["volume"]), (&json!("Kitchen"), &json!(40)));
    assert_eq!(
        (&now["controls"]["pause"], &now["controls"]["previous"]),
        (&json!(true), &json!(false))
    );
    let devices = ask(&app, Method::GET, &format!("{player}/devices"), &anna, None).await.body;
    assert_eq!(devices[0]["id"], "abc123");

    // Each press is one command; a refused token is renewed on the way.
    fake.lock().unwrap().access = "taken away".into();
    for body in [
        json!({ "action": "pause" }),
        json!({ "action": "play" }),
        json!({ "action": "next" }),
        json!({ "action": "previous" }),
        json!({ "action": "volume", "percent": 55 }),
        json!({ "action": "transfer", "deviceId": "abc123", "play": true }),
        json!({ "action": "playlist", "playlistId": "party1", "deviceId": "abc123" }),
    ] {
        let res = press(body.clone()).await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{body}: {}", res.body);
    }
    assert_eq!(
        std::mem::take(&mut fake.lock().unwrap().commands),
        [
            "PUT /me/player/pause",
            "PUT /me/player/play",
            "POST /me/player/next",
            "POST /me/player/previous",
            "PUT /me/player/volume?volume_percent=55",
            r#"PUT /me/player {"device_ids":["abc123"],"play":true}"#,
            r#"PUT /me/player/play?device_id=abc123 {"context_uri":"spotify:playlist:party1"}"#,
        ]
    );

    // Odd values never reach Spotify, and its refusals are explained.
    for body in [
        json!({ "action": "volume", "percent": 101 }),
        json!({ "action": "transfer", "deviceId": "a/../b" }),
        json!({ "action": "playlist", "playlistId": "saved" }),
    ] {
        assert_eq!(press(body).await.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    assert!(fake.lock().unwrap().commands.is_empty());
    for (status, reason, answer) in [
        (403, "PREMIUM_REQUIRED", StatusCode::UNPROCESSABLE_ENTITY),
        (403, "UNKNOWN", StatusCode::CONFLICT),
        (404, "NO_ACTIVE_DEVICE", StatusCode::CONFLICT),
        (502, "", StatusCode::SERVICE_UNAVAILABLE),
    ] {
        fake.lock().unwrap().refuse = Some((status, reason));
        assert_eq!(press(json!({ "action": "next" })).await.status, answer, "{reason}");
    }
}

#[tokio::test]
async fn spotifys_player_in_the_browser_is_the_administrators_choice() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    let (base, fake) = spawn_spotify().await;
    setting(&db, "spotify_accounts_url", &base).await;
    setting(&db, "spotify_api_url", &format!("{base}/v1")).await;
    let system = "/api/v1/system/spotify";
    let me = "/api/v1/users/me/spotify";
    let token = "/api/v1/users/me/spotify/player/token";
    let connect = async || {
        let (state, cookie) = start(&app, &fake, &anna).await;
        come_back(&app, &format!("code=good&state={state}"), Some(&cookie)).await;
    };

    // Off from the start: Spotify is not asked for it, and no token leaves the server.
    let set = |body: Value| ask(&app, Method::PUT, system, &admin, Some(body));
    let saved = set(json!({ "clientId": CLIENT })).await;
    assert_eq!(saved.body["browserPlayer"], false);
    connect().await;
    let status = ask(&app, Method::GET, me, &anna, None).await.body;
    assert_eq!((&status["browserPlayer"], &status["canPlayHere"]), (&json!(false), &json!(false)));
    assert_eq!(ask(&app, Method::POST, token, &anna, None).await.status, StatusCode::CONFLICT);

    // Turned on, a person approves it on Spotify first.
    let saved = set(json!({ "clientId": CLIENT, "browserPlayer": true })).await;
    assert_eq!(saved.body["browserPlayer"], true);
    let status = ask(&app, Method::GET, me, &anna, None).await.body;
    assert_eq!((&status["connected"], &status["canPlayHere"]), (&json!(true), &json!(false)));
    assert_eq!(ask(&app, Method::POST, token, &anna, None).await.status, StatusCode::CONFLICT);
    connect().await;
    assert_eq!(ask(&app, Method::GET, me, &anna, None).await.body["canPlayHere"], true);
    let given = ask(&app, Method::POST, token, &anna, None).await;
    assert_eq!(given.status, StatusCode::OK, "{}", given.body);
    assert_eq!(given.body["token"], fake.lock().unwrap().access);
    assert!(given.body["expiresAt"].as_i64().unwrap() > 0);

    // Saving without the choice keeps it; removing the app turns it off again.
    assert_eq!(set(json!({ "clientId": CLIENT })).await.body["browserPlayer"], true);
    assert_eq!(set(json!({ "clientId": "" })).await.body["browserPlayer"], false);
}
