//! UltraStar files from USDB: an admin's own account, a search, and a file saved next to the
//! track. USDB is played by a fake PHP-like site (session cookie, login form, list, textarea).
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use common::TestApp;
use serde_json::json;

#[derive(Default)]
struct Fake {
    /// Session ids USDB considers signed in.
    signed_in: Vec<String>,
    next_session: u32,
    logins: u32,
    /// Every search form that arrived.
    searches: Vec<HashMap<String, String>>,
}

type Shared = Arc<Mutex<Fake>>;

// Made-up syllables; no real song.
const SONG: &str = "#ARTIST:Nobody\r\n#TITLE:Made Up\r\n#MP3:Nobody - Made Up.mp3\r\n\
#VIDEO:v=abcdefghijk,co=Nobody - Made Up [CO].jpg\r\n#COVER:Nobody - Made Up [CO].jpg\r\n\
#BPM:240\r\n#GAP:1000\r\n: 0 4 5 La\r\n: 4 4 7  l&auml;\r\n* 8 8 9  lu\r\n- 20\r\n: 24 4 5 Hey\r\nE\r\n";

fn session_of(headers: &HeaderMap) -> Option<String> {
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    cookie.split("; ").find_map(|c| c.strip_prefix("PHPSESSID=")).map(str::to_owned)
}

async fn site(
    State(fake): State<Shared>,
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
    let mut fake = fake.lock().unwrap();
    let session = session_of(&headers);
    let signed_in = session.as_ref().is_some_and(|s| fake.signed_in.contains(s));
    let page =
        |html: String| ([(header::CONTENT_TYPE, "text/html; charset=UTF-8")], html).into_response();
    let not_logged_in = || page("<p>You are not logged in. Login to use this function.</p>".into());
    match (method, query.get("link").map(String::as_str)) {
        (Method::GET, None) => {
            fake.next_session += 1;
            let id = format!("s{}", fake.next_session);
            (
                [(header::SET_COOKIE, format!("PHPSESSID={id}; path=/"))],
                page("<form><input name=\"user\"><input name=\"pass\"></form>".into()),
            )
                .into_response()
        }
        (Method::POST, None) => {
            fake.logins += 1;
            let right = form.get("user").map(String::as_str) == Some("singer")
                && form.get("pass").map(String::as_str) == Some("r1ght pass")
                && form.get("login").map(String::as_str) == Some("Login");
            match session {
                Some(s) if right => {
                    fake.signed_in.push(s);
                    // A redirect like the real site's, with another cookie on it.
                    (
                        StatusCode::FOUND,
                        [(header::LOCATION, "/"), (header::SET_COOKIE, "remember=1; path=/")],
                    )
                        .into_response()
                }
                _ => page("<p>Login or Password invalid, please try again.</p>".into()),
            }
        }
        (Method::GET, Some("profil")) if signed_in => page(
            "<td class='row3' colspan='2'>\n<span class='gen'>Welcome <b>singer</b></span>".into(),
        ),
        (Method::GET, Some("profil")) => {
            page("<span class='gen'>Welcome, Please login</span>".into())
        }
        (Method::POST, Some(_)) if !signed_in => not_logged_in(),
        (Method::POST, Some("list")) => {
            fake.searches.push(form.clone());
            page(
                "<table><tr class=\"list_tr1\"\ndata-songid=\"123\" data-lastchange=\"1\">\n\
<td></td><td><img src=\"data/cover/123.jpg\"></td><td>Nobody</td>\n<td><a href=\"?link=detail&id=123\">Made Up</td>\n\
<td>Pop</td>\n<td>1999</td>\n<td></td>\n<td>Yes</td>\n<td>English</td>\n<td>someone</td>\n<td></td>\n<td>42</td></tr></table>"
                    .into(),
            )
        }
        (Method::POST, Some("gettxt")) => match query.get("id").map(String::as_str) {
            Some("123") => page(format!(
                "<form action=\"download.php\"><textarea name=\"txt\" rows=\"25\">{}</textarea></form>",
                SONG.replace('&', "&amp;").replace("&amp;auml;", "&auml;")
            )),
            _ => page("<p>Datensatz nicht gefunden</p>".into()),
        },
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn spawn_usdb() -> (String, Shared) {
    let fake: Shared = Arc::default();
    let router = Router::new().route("/", axum::routing::any(site)).with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, fake)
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
         VALUES (?, ?, ?, ?, ?, 1, 1) RETURNING id",
    )
    .bind(lib)
    .bind(kind)
    .bind(parent)
    .bind(title)
    .bind(title.to_lowercase())
    .fetch_one(&db.write)
    .await
    .unwrap()
}

async fn add_file(db: &mbl_db::Db, item: i64, path: &std::path::Path) {
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container, audio_codec) VALUES (?, 'flac', 'flac') RETURNING id",
    )
    .bind(item)
    .fetch_one(&db.write)
    .await
    .unwrap();
    sqlx::query("INSERT INTO media_parts (version_id, path, size, mtime, probe, part_index) VALUES (?, ?, 4, 1, '{}', 0)")
        .bind(version)
        .bind(path.to_str().unwrap())
        .execute(&db.write)
        .await
        .unwrap();
}

#[tokio::test]
async fn an_admin_finds_a_karaoke_file_on_usdb_and_it_lands_next_to_the_track() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let (base, fake) = spawn_usdb().await;
    mbl_db::repo::settings::SettingsRepo::new(db.clone())
        .set("usdb_base_url", &base)
        .await
        .unwrap();

    let music = app.media_dir("Music");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [music] })),
        )
        .await;
    assert_eq!(lib.status, StatusCode::CREATED, "{:?}", lib.body);
    let lib = lib.body["id"].as_i64().unwrap();
    let artist = insert_item(&db, lib, "artist", None, "Nobody").await;
    let album = insert_item(&db, lib, "album", Some(artist), "Songs").await;
    let track = insert_item(&db, lib, "track", Some(album), "Made Up").await;
    let audio = std::path::Path::new(&music).join("01 Made Up.flac");
    std::fs::write(&audio, b"fLaC").unwrap();
    add_file(&db, track, &audio).await;
    let use_url = format!("/api/v1/items/{track}/karaoke/usdb");

    // No account yet: nothing is sent to USDB.
    let res = app.call(Method::GET, "/api/v1/system/usdb", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body, json!({ "configured": false, "user": "", "password": "" }));
    let res = app
        .call(Method::GET, "/api/v1/karaoke/usdb/search?artist=Nobody", Some(&admin), None)
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fake.lock().unwrap().logins, 0);
    // Admins only.
    for (method, path) in [
        (Method::GET, "/api/v1/system/usdb"),
        (Method::POST, "/api/v1/system/usdb/test"),
        (Method::GET, "/api/v1/karaoke/usdb/search?artist=Nobody"),
    ] {
        let res = app.call(method, path, Some(&viewer), None).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{path}");
    }
    let res = app.call(Method::POST, &use_url, Some(&viewer), Some(json!({ "songId": 123 }))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    // A wrong password: stored, never shown, refused by USDB.
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/usdb",
            Some(&admin),
            Some(json!({ "user": "singer", "password": "wrong" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body, json!({ "configured": true, "user": "singer", "password": "<set>" }));
    let res = app.call(Method::POST, "/api/v1/system/usdb/test", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", res.body);

    // The right one; "<set>" afterwards keeps it.
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/usdb",
            Some(&admin),
            Some(json!({ "user": "singer", "password": "r1ght pass" })),
        )
        .await;
    assert!(!res.body.to_string().contains("r1ght"), "{:?}", res.body);
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/usdb",
            Some(&admin),
            Some(json!({ "user": "singer", "password": "<set>" })),
        )
        .await;
    assert_eq!(res.body["configured"], true);
    let res = app.call(Method::POST, "/api/v1/system/usdb/test", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body, json!({ "user": "singer" }));

    // Search by artist and title.
    let res = app
        .call(
            Method::GET,
            "/api/v1/karaoke/usdb/search?artist=Nobody&title=Made%20Up",
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(
        res.body,
        json!([{ "id": 123, "artist": "Nobody", "title": "Made Up", "language": "English", "year": "1999",
                 "golden": true, "views": 42 }])
    );
    {
        let fake = fake.lock().unwrap();
        let search = fake.searches.last().unwrap();
        assert_eq!(search.get("interpret").map(String::as_str), Some("Nobody"));
        assert_eq!(search.get("title").map(String::as_str), Some("Made Up"));
    }

    // USDB forgets the session: MBL signs in again and saves the file.
    let logins = {
        let mut fake = fake.lock().unwrap();
        fake.signed_in.clear();
        fake.logins
    };
    let res = app.call(Method::POST, &use_url, Some(&admin), Some(json!({ "songId": 123 }))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body, json!({ "file": "01 Made Up.txt", "notes": 4, "voices": 1 }));
    assert_eq!(fake.lock().unwrap().logins, logins + 1);

    // USDB's lists (Y6e): sorted on USDB, marked with what MBL has, read once in a while.
    let chart = "/api/v1/karaoke/usdb/chart?order=rating&language=English&edition=SingStar";
    let res = app.call(Method::GET, chart, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let row = &res.body["songs"][0];
    assert_eq!(row["id"], 123);
    assert_eq!(row["trackId"], track);
    assert_eq!(row["trackHasThis"], true, "{row}");
    assert_eq!(row["trackNotes"]["source"], "usdb");
    assert_eq!(row["trackNotes"]["usdbId"], 123);
    assert_eq!(res.body["more"], false);
    let searches = {
        let fake = fake.lock().unwrap();
        let form = fake.searches.last().unwrap();
        assert_eq!(form.get("order").map(String::as_str), Some("rating"));
        assert_eq!(form.get("language").map(String::as_str), Some("English"));
        assert_eq!(form.get("edition").map(String::as_str), Some("SingStar"));
        assert_eq!(form.get("interpret").map(String::as_str), Some(""));
        fake.searches.len()
    };
    let res = app.call(Method::GET, chart, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(fake.lock().unwrap().searches.len(), searches, "the list is kept");
    let res = app.call(Method::GET, chart, Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::GET, "/api/v1/karaoke/usdb/chart?start=7", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let saved = std::fs::read_to_string(audio.with_extension("txt")).unwrap();
    assert!(saved.contains("#AUDIO:01 Made Up.flac\n#MP3:01 Made Up.flac\n"), "{saved}");
    assert!(
        !saved.contains("#VIDEO") && !saved.contains("#COVER") && !saved.contains('\r'),
        "{saved}"
    );
    assert!(saved.contains(" lä\n"), "{saved}");

    // Lyrics and pitch bars come from it at once.
    let res =
        app.call(Method::GET, &format!("/api/v1/items/{track}/karaoke"), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let res =
        app.call(Method::GET, &format!("/api/v1/items/{track}/lyrics"), Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["source"], "ultraStar");

    // Not over an existing file unless asked; an unknown song is not found.
    let res = app.call(Method::POST, &use_url, Some(&admin), Some(json!({ "songId": 123 }))).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    let res = app
        .call(Method::POST, &use_url, Some(&admin), Some(json!({ "songId": 123, "replace": true })))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let res = app
        .call(Method::POST, &use_url, Some(&admin), Some(json!({ "songId": 999, "replace": true })))
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // Removing the account forgets the password too.
    let res = app
        .call(Method::PUT, "/api/v1/system/usdb", Some(&admin), Some(json!({ "user": "" })))
        .await;
    assert_eq!(res.body, json!({ "configured": false, "user": "", "password": "" }));
}
