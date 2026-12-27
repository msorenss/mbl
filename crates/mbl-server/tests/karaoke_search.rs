//! The karaoke search: the song book, USDB, songs with lyrics and YouTube, each asked by itself,
//! with stand-ins for the three sites.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use common::TestApp;
use serde_json::{Value, json};

#[derive(Default)]
struct Sites {
    /// (artist, title) of every search on USDB.
    usdb: Vec<(String, String)>,
    lrclib: Vec<HashMap<String, String>>,
    youtube: Vec<String>,
    /// All three refuse.
    down: bool,
    /// The YouTube plugin is from before it could search.
    old_plugin: bool,
}
type Shared = Arc<Mutex<Sites>>;

/// (id, artist, title, views)
const SONGS: [(i64, &str, &str, i64); 3] =
    [(7, "ABBA", "Waterloo", 900), (8, "Abba", "Waterloo (Live)", 20), (9, "Nobody", "Made Up", 5)];

async fn usdb(
    State(sites): State<Shared>,
    method: Method,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let form: HashMap<String, String> = reqwest::Url::parse(&format!("http://form.test/?{body}"))
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect();
    let mut sites = sites.lock().unwrap();
    if sites.down {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let page = |html: String| {
        let kind = (header::CONTENT_TYPE, "text/html; charset=UTF-8");
        ([kind, (header::SET_COOKIE, "PHPSESSID=s1; path=/")], html).into_response()
    };
    if method == Method::GET {
        let known = headers.contains_key(header::COOKIE);
        return page(if known && query.contains_key("link") {
            "<td class='row3' colspan='2'><span class='gen'>Welcome <b>singer</b></span></td>"
                .into()
        } else {
            "<form></form>".into()
        });
    }
    match query.get("link").map(String::as_str) {
        Some("list") => {
            let of = |key: &str| form.get(key).cloned().unwrap_or_default();
            let (artist, title) = (of("interpret"), of("title"));
            sites.usdb.push((artist.clone(), title.clone()));
            let has = |text: &str, part: &str| text.to_lowercase().contains(&part.to_lowercase());
            let rows: String = SONGS
                .iter()
                .filter(|(_, a, t, _)| has(a, &artist) && has(t, &title))
                .map(|(id, a, t, views)| {
                    format!(
                        "<tr class=\"list_tr1\" data-songid=\"{id}\" data-lastchange=\"1\"><td></td>\
                         <td></td><td>{a}</td><td><a href=\"?link=detail&id={id}\">{t}</td><td>Pop</td>\
                         <td>1974</td><td>SingStar ABBA</td><td>Yes</td><td>English</td><td>x</td>\
                         <td></td><td>{views}</td></tr>"
                    )
                })
                .collect();
            page(format!("<table>{rows}</table>"))
        }
        Some("detail") => {
            page("<iframe src=\"https://www.youtube.com/embed/USDBVIDEO00\"></iframe>".into())
        }
        _ => page("ok".into()),
    }
}

async fn lrclib(State(sites): State<Shared>, Query(q): Query<HashMap<String, String>>) -> Response {
    let mut sites = sites.lock().unwrap();
    sites.lrclib.push(q);
    if sites.down {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    let song = |artist: &str, album: &str, synced: Option<&str>, instrumental: bool| {
        json!({ "id": 1, "trackName": "Waterloo", "artistName": artist, "albumName": album,
            "duration": 169.0, "instrumental": instrumental, "plainLyrics": "My my",
            "syncedLyrics": synced })
    };
    Json(json!([
        song("ABBA", "Gold", None, false),
        song("Abba", "Waterloo", Some("[00:01.00]My my"), false),
        song("Band", "Backing", None, true),
        song("Cher", "Dancing Queen", None, false),
    ]))
    .into_response()
}

async fn plugin(State(sites): State<Shared>, Json(call): Json<Value>) -> Json<Value> {
    if call["capability"] == "setup.check" {
        return Json(json!({ "ok": {} }));
    }
    let mut sites = sites.lock().unwrap();
    if sites.old_plugin {
        return Json(json!({ "error": { "code": "unsupported", "message": "resolve only" } }));
    }
    assert_eq!(call["call"], "search");
    sites.youtube.push(call["input"]["query"].as_str().unwrap().to_owned());
    if sites.down {
        return Json(json!({ "error": { "code": "not_found", "message": "did not answer" } }));
    }
    let hit = |id: &str, title: &str| json!({ "url": format!("https://www.youtube.com/watch?v={id}"), "title": title, "durationMs": 169_000 });
    Json(json!({ "ok": { "hits": [
        hit("LIVEVIDEO00", "ABBA - Waterloo (Live 1979)"),
        hit("Sj_9CiNkkn4", "ABBA - Waterloo (Official Video)"),
        hit("Sj_9CiNkkn4", "The same again"),
        hit("KARAOKE0000", "Waterloo Karaoke Version ABBA"),
        hit("OTHERSONG00", "ABBA - Fernando"),
        { "url": "https://example.com/x", "title": "ABBA Waterloo elsewhere" },
    ] } }))
}

struct Test {
    app: TestApp,
    db: mbl_db::Db,
    services: mbl_service::Services,
    sites: Shared,
    base: String,
    admin: String,
    anna: String,
}

/// A server with nothing connected, and the sites it could use.
async fn start() -> Test {
    let sites: Shared = Arc::default();
    let manifest = include_str!("../../../plugins/ytdlp-extractor/mbl-plugin.toml");
    let router = Router::new()
        .route("/usdb/", any(usdb))
        .route("/lrclib/api/search", get(lrclib))
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/manifest", get(move || async move { manifest }))
        .route("/v1/call", post(plugin))
        .with_state(sites.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    Test { app, db, services, sites, base, admin, anna }
}

impl Test {
    async fn connect_all(&self) {
        let settings = mbl_db::repo::settings::SettingsRepo::new(self.db.clone());
        for (key, value) in [
            ("usdb_base_url", format!("{}/usdb", self.base)),
            ("usdb_user", "singer".into()),
            ("usdb_password", "made up".into()),
            ("lyrics_online_enabled", "true".into()),
            ("lyrics_lrclib_url", format!("{}/lrclib", self.base)),
        ] {
            settings.set(key, &value).await.unwrap();
        }
        self.services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
        let added = self
            .app
            .call(
                Method::POST,
                "/api/v1/plugin-host/plugins/external/connect",
                Some(&self.admin),
                Some(json!({ "baseUrl": self.base, "token": "0123456789abcdef0123" })),
            )
            .await;
        assert_eq!(added.status, StatusCode::OK, "{}", added.body);
    }

    async fn get(&self, token: &str, path: &str) -> common::Res {
        self.app
            .call(Method::GET, &format!("/api/v1/karaoke/search{path}"), Some(token), None)
            .await
    }

    /// Each source, and the code of why it is closed.
    async fn sources(&self, token: &str) -> Vec<(String, Option<String>)> {
        let got = self.get(token, "/sources").await;
        assert_eq!(got.status, StatusCode::OK, "{}", got.body);
        let text = |v: &Value| v.as_str().map(str::to_owned);
        got.body
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                let code = text(&s["reason"]["code"]);
                assert_eq!(s["available"], code.is_none(), "{s}");
                (text(&s["id"]).unwrap(), code)
            })
            .collect()
    }

    async fn search(&self, source: &str, q: &str) -> Value {
        let got = self.get(&self.anna, &format!("?source={source}&q={q}")).await;
        assert_eq!(got.status, StatusCode::OK, "{}", got.body);
        assert_eq!(got.body["source"], source);
        got.body
    }
}

fn titles(answer: &Value) -> Vec<&str> {
    let list = answer["results"].as_array().or(answer.as_array()).unwrap();
    list.iter().map(|r| r["title"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn the_sources_say_what_is_missing_and_who_may_use_them() {
    let t = start().await;
    let closed = |code: &str| {
        let code = Some(code.to_owned());
        vec![
            ("library".to_owned(), None),
            ("usdb".to_owned(), code.clone()),
            ("songs".to_owned(), code.clone()),
            ("youtube".to_owned(), code),
        ]
    };
    assert_eq!(t.sources(&t.anna).await, closed("notConfigured"));
    let answer = t.search("usdb", "abba").await;
    assert_eq!(answer["results"], json!([]));
    assert_eq!(answer["warning"]["code"], "notConfigured");

    t.connect_all().await;
    assert!(t.sources(&t.anna).await.iter().all(|(_, code)| code.is_none()));

    // A profile with an age limit searches the song book only.
    sqlx::query("UPDATE users SET content_rating_ceiling = 7 WHERE username = 'anna'")
        .execute(&t.db.write)
        .await
        .unwrap();
    assert_eq!(t.sources(&t.anna).await, closed("adminOnly"));
    assert_eq!(t.search("youtube", "abba").await["warning"]["code"], "adminOnly");
    assert_eq!(t.search("library", "abba").await["warning"], Value::Null);
    let videos = t.get(&t.anna, "/videos?artist=ABBA&title=Waterloo").await;
    assert_eq!(videos.status, StatusCode::FORBIDDEN);
    assert!(t.sites.lock().unwrap().youtube.is_empty(), "nothing was asked for them");

    let bad = t.get(&t.admin, "?source=library&q=%20-%20").await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(t.get(&t.admin, "?source=myspace&q=abba").await.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_general_search_lists_karaoke_and_webtv() {
    let t = start().await;
    let list = async || {
        let got = t.app.call(Method::GET, "/api/v1/search/sources", Some(&t.anna), None).await;
        assert_eq!(got.status, StatusCode::OK, "{}", got.body);
        got.body.as_array().unwrap().clone()
    };
    let codes = |list: &[Value]| -> Vec<Value> {
        list.iter().map(|s| s["reason"]["code"].clone()).collect()
    };
    let before = list().await;
    let ids: Vec<_> = before.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["karaokeLibrary", "karaokeUsdb", "karaokeSongs", "karaokeYoutube", "webtv"]);
    let closed = |code: &str| [&[Value::Null][..], &vec![json!(code); 4]].concat();
    assert_eq!(codes(&before), closed("notConfigured"));

    t.connect_all().await;
    assert!(list().await.iter().all(|s| s["available"] == true));

    sqlx::query("UPDATE users SET content_rating_ceiling = 7 WHERE username = 'anna'")
        .execute(&t.db.write)
        .await
        .unwrap();
    assert_eq!(codes(&list().await), closed("adminOnly"));
}

#[tokio::test]
async fn usdb_is_searched_by_whatever_was_typed() {
    let t = start().await;
    t.connect_all().await;
    let artist = t.search("usdb", "abba").await;
    assert_eq!(titles(&artist), ["Waterloo", "Waterloo (Live)"], "the most viewed first: {artist}");
    assert_eq!(artist["results"][0]["usdb"]["id"], 7);
    assert_eq!(artist["results"][0]["artist"], "ABBA");
    assert_eq!(artist["warning"], Value::Null);

    // Neither a title nor an artist: the words are split between them.
    let both = t.search("usdb", "waterloo%20abba").await;
    assert_eq!(titles(&both), ["Waterloo", "Waterloo (Live)"]);
    t.sites.lock().unwrap().usdb.clear();
    let dash = t.search("usdb", "Nobody%20-%20Made%20Up").await;
    assert_eq!(titles(&dash), ["Made Up"]);
    assert_eq!(t.sites.lock().unwrap().usdb[0], ("Nobody".into(), "Made Up".into()));

    // The same again is not asked again.
    let asked = t.sites.lock().unwrap().usdb.len();
    t.search("usdb", "nobody%20-%20made%20up").await;
    assert_eq!(t.sites.lock().unwrap().usdb.len(), asked);

    // Only admins see or change the account.
    let account = t.app.call(Method::GET, "/api/v1/system/usdb", Some(&t.anna), None).await;
    assert_eq!(account.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn songs_with_lyrics_come_once_and_the_timed_ones_first() {
    let t = start().await;
    t.connect_all().await;
    let found = t.search("songs", "ABBA%20-%20Waterloo").await;
    let list = found["results"].as_array().unwrap();
    let short: Vec<_> = list.iter().map(|r| (&r["artist"], &r["lyrics"]["synced"])).collect();
    assert_eq!(short, [(&json!("Abba"), &json!(true)), (&json!("Cher"), &json!(false))]);
    assert_eq!(list[0]["durationMs"], 169_000);
    assert_eq!(list[0]["url"], Value::Null, "its videos are asked for when it is chosen");
    t.search("songs", "waterloo").await;
    let asked = t.sites.lock().unwrap().lrclib.clone();
    assert_eq!(asked[0]["artist_name"], "ABBA");
    assert_eq!(asked[0]["track_name"], "Waterloo");
    assert_eq!(asked[1]["q"], "waterloo");
}

#[tokio::test]
async fn youtube_is_searched_as_typed_and_a_song_gets_its_videos() {
    let t = start().await;
    t.connect_all().await;
    sqlx::query(
        "INSERT INTO online_songs (key, title, artist, updated_at) VALUES ('youtube:Sj_9CiNkkn4', 'Waterloo', 'ABBA', 1)",
    )
    .execute(&t.db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO online_lyrics_cache (song_key, provider, synced, lyrics, fetched_at)
         VALUES ('youtube:Sj_9CiNkkn4', 'lrclib', 1, '[00:01.00]My my', 1)",
    )
    .execute(&t.db.write)
    .await
    .unwrap();
    let found = t.search("youtube", "abba%20waterloo").await;
    assert_eq!(titles(&found).len(), 4, "videos on YouTube, each once: {found}");
    assert_eq!(found["results"][1]["songKey"], "youtube:Sj_9CiNkkn4");
    assert_eq!(found["results"][1]["lyrics"]["synced"], true);
    assert_eq!(found["results"][0]["lyrics"], Value::Null);
    assert_eq!(t.sites.lock().unwrap().youtube, ["abba waterloo"]);

    // The videos of a song: USDB's own first, a live recording last, other songs not at all.
    let videos = t.get(&t.anna, "/videos?artist=ABBA&title=Waterloo&usdbId=7").await;
    assert_eq!(videos.status, StatusCode::OK, "{}", videos.body);
    let ids: Vec<_> =
        videos.body.as_array().unwrap().iter().map(|v| v["songKey"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "youtube:USDBVIDEO00",
            "youtube:Sj_9CiNkkn4",
            "youtube:KARAOKE0000",
            "youtube:LIVEVIDEO00"
        ]
    );
    assert_eq!(videos.body[0]["fromUsdb"], true);
    assert_eq!(videos.body[0]["title"], "ABBA – Waterloo");
    assert_eq!(videos.body[1]["fromUsdb"], false);
    // A hit on USDB now knows its video.
    let hit = t.search("usdb", "waterloo").await;
    assert_eq!(hit["results"][0]["songKey"], "youtube:USDBVIDEO00");

    let none = t.get(&t.anna, "/videos?artist=Nobody&title=Unheard%20Of").await;
    assert_eq!((none.status, none.body), (StatusCode::OK, json!([])));
}

#[tokio::test]
async fn the_song_book_is_searched_and_a_source_that_fails_says_so() {
    let t = start().await;
    t.connect_all().await;
    sqlx::query(
        "INSERT INTO online_songs (key, title, artist, updated_at) VALUES ('youtube:Sj_9CiNkkn4', 'Waterloo', 'ABBA', 1)",
    )
    .execute(&t.db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO online_lyrics_cache (song_key, provider, synced, lyrics, fetched_at)
         VALUES ('youtube:Sj_9CiNkkn4', 'lrclib', 1, '[00:01.00]My my', 1)",
    )
    .execute(&t.db.write)
    .await
    .unwrap();
    let found = t.search("library", "abba%20-%20WATER").await;
    assert_eq!(titles(&found), ["Waterloo"]);
    assert_eq!(found["results"][0]["url"], "https://www.youtube.com/watch?v=Sj_9CiNkkn4");
    assert!(titles(&t.search("library", "fernando").await).is_empty());

    // A YouTube plugin that cannot search, and no other search to turn to that answers: a
    // warning, and the plugin still plays videos.
    t.sites.lock().unwrap().old_plugin = true;
    assert!(t.sources(&t.anna).await.iter().all(|(_, code)| code.is_none()));

    t.sites.lock().unwrap().down = true;
    let (usdb, songs) = tokio::join!(t.search("usdb", "abba"), t.search("songs", "abba"));
    assert_eq!((&usdb["results"], &usdb["warning"]["code"]), (&json!([]), &json!("failed")));
    assert_eq!((&songs["results"], &songs["warning"]["code"]), (&json!([]), &json!("rateLimited")));
}

#[tokio::test]
async fn a_video_nobody_has_played_goes_in_a_list_and_in_a_rooms_queue() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

    let t = start().await;
    let post = async |token: &str, path: &str, body: Value| {
        t.app.call(Method::POST, &format!("/api/v1/karaoke/{path}"), Some(token), Some(body)).await
    };
    let list = post(&t.anna, "lists", json!({ "name": "Friday" })).await.body["id"].clone();
    let songs = format!("lists/{list}/songs");
    let found = json!({ "songKey": "youtube:USDBVIDEO00", "title": "Waterloo", "artist": "ABBA" });
    // Without anything that plays the video, there is nothing to put in a list.
    let early = post(&t.anna, &songs, found.clone()).await;
    assert!(!early.status.is_success(), "{}", early.body);
    t.connect_all().await;

    // A name is needed, and a key MBL makes.
    let nameless = post(&t.anna, &songs, json!({ "songKey": "youtube:USDBVIDEO00" })).await;
    assert_eq!(nameless.status, StatusCode::NOT_FOUND);
    let blank = json!({ "songKey": "youtube:USDBVIDEO00", "title": " " });
    assert_eq!(post(&t.anna, &songs, blank).await.status, StatusCode::UNPROCESSABLE_ENTITY);
    let elsewhere = json!({ "songKey": "vimeo:1", "title": "Waterloo" });
    assert_eq!(post(&t.anna, &songs, elsewhere).await.status, StatusCode::NOT_FOUND);

    let added = post(&t.anna, &songs, found).await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.body);
    // A video's own title is split into artist and song.
    let own =
        json!({ "songKey": "youtube:OTHERSONG00", "title": "ABBA - Fernando (Official Video)" });
    let added = post(&t.anna, &songs, own).await;
    let entries = added.body["entries"].as_array().unwrap();
    let names: Vec<_> = entries.iter().map(|e| (&e["artist"], &e["title"])).collect();
    assert_eq!(names, [(&json!("ABBA"), &json!("Waterloo")), (&json!("ABBA"), &json!("Fernando"))]);
    assert_eq!(entries[0]["url"], "https://www.youtube.com/watch?v=USDBVIDEO00");
    // A name is kept for everyone: another one does not change it.
    let renamed = json!({ "songKey": "youtube:OTHERSONG00", "title": "Mine", "artist": "Me" });
    assert_eq!(post(&t.anna, &songs, renamed).await.body["entries"][2]["title"], "Fernando");

    // The same in a room's queue.
    let room = post(
        &t.anna,
        "rooms",
        json!({ "itemId": 0, "songKey": "youtube:USDBVIDEO00", "positionMs": 0 }),
    )
    .await;
    assert_eq!(room.status, StatusCode::CREATED, "{}", room.body);
    let (code, member) = (&room.body["room"]["code"], &room.body["memberId"]);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = t.app.router.clone().into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut request = format!(
        "ws://{address}/api/v1/karaoke/rooms/{}/socket?memberId={}",
        code.as_str().unwrap(),
        member.as_str().unwrap()
    )
    .into_client_request()
    .unwrap();
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", format!("mbl.v1, bearer.{}", t.anna).parse().unwrap());
    let mut socket = tokio_tungstenite::connect_async(request).await.unwrap().0;
    let add = json!({ "type": "addSong", "songKey": "youtube:KARAOKE0000", "title": "Made Up", "artist": "Nobody" });
    socket.send(Message::Text(add.to_string().into())).await.unwrap();
    let queued = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let frame = socket.next().await.unwrap().unwrap();
            let Message::Text(text) = frame else { continue };
            let message: Value = serde_json::from_str(&text).unwrap();
            if message["type"] == "room" && message["room"]["songs"][0].is_object() {
                return message["room"]["songs"][0].clone();
            }
        }
    })
    .await
    .unwrap();
    assert_eq!((&queued["title"], &queued["artist"]), (&json!("Made Up"), &json!("Nobody")));

    // A profile that may not use WebTV adds nothing.
    sqlx::query("UPDATE users SET content_rating_ceiling = 7 WHERE username = 'anna'")
        .execute(&t.db.write)
        .await
        .unwrap();
    let new = json!({ "songKey": "youtube:LIVEVIDEO00", "title": "Live" });
    assert_eq!(post(&t.anna, &songs, new).await.status, StatusCode::FORBIDDEN);
}
