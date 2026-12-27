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
    /// Karaoke files fetched.
    texts: u32,
    /// The video the song's page embeds.
    video: &'static str,
    /// USDB has another file for the song too (124), viewed less.
    second: bool,
    /// Every request fails.
    down: bool,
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
    if signed_in && query.get("link").is_some_and(|l| l == "gettxt") {
        fake.texts += 1;
    }
    let not_logged_in = || page("<p>You are not logged in. Login to use this function.</p>".into());
    if fake.down {
        return StatusCode::BAD_GATEWAY.into_response();
    }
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
            let row = "<tr class=\"list_tr1\"\ndata-songid=\"123\" data-lastchange=\"1\">\n\
<td></td><td><img src=\"data/cover/123.jpg\"></td><td>Nobody</td>\n<td><a href=\"?link=detail&id=123\">Made Up</td>\n\
<td>Pop</td>\n<td>1999</td>\n<td></td>\n<td>Yes</td>\n<td>English</td>\n<td>someone</td>\n<td></td>\n<td>42</td></tr>";
            let other = if fake.second {
                row.replace("123", "124").replace("<td>42</td>", "<td>7</td>")
            } else {
                String::new()
            };
            page(format!("<table>{row}{other}</table>"))
        }
        (Method::POST, Some("detail")) => {
            page(format!("<iframe src=\"https://www.youtube.com/embed/{}\"></iframe>", fake.video))
        }
        (Method::POST, Some("gettxt")) => match query.get("id").map(String::as_str) {
            Some(id @ ("123" | "124")) => page(format!(
                "<form action=\"download.php\"><textarea name=\"txt\" rows=\"25\">{}</textarea></form>",
                SONG.replace('&', "&amp;")
                    .replace("&amp;auml;", "&auml;")
                    .replace("Hey", if id == "123" { "Hey" } else { "Hoy" })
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
    assert_eq!(
        res.body,
        json!({ "configured": false, "user": "", "password": "", "automatic": false })
    );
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
    assert_eq!(
        res.body,
        json!({ "configured": true, "user": "singer", "password": "<set>", "automatic": false })
    );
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
    assert_eq!(
        res.body,
        json!({ "configured": false, "user": "", "password": "", "automatic": false })
    );
}

/// A server with a USDB account, a music library and the artist Nobody's album.
async fn with_account() -> (TestApp, mbl_db::Db, mbl_service::Services, String, Shared, i64, i64) {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let (base, fake) = spawn_usdb().await;
    mbl_db::repo::settings::SettingsRepo::new(db.clone())
        .set("usdb_base_url", &base)
        .await
        .unwrap();
    let account = json!({ "user": "singer", "password": "r1ght pass" });
    let res = app.call(Method::PUT, "/api/v1/system/usdb", Some(&admin), Some(account)).await;
    assert_eq!(res.body["automatic"], false, "off until someone turns it on");
    let music = app.media_dir("Music");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [music] })),
        )
        .await;
    let lib = lib.body["id"].as_i64().unwrap();
    let artist = insert_item(&db, lib, "artist", None, "Nobody").await;
    let album = insert_item(&db, lib, "album", Some(artist), "Songs").await;
    (app, db, services, admin, fake, lib, album)
}

async fn switch(app: &TestApp, admin: &str, on: bool) {
    let body = json!({ "user": "singer", "automatic": on });
    let res = app.call(Method::PUT, "/api/v1/system/usdb", Some(admin), Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["automatic"], on);
    assert_eq!(res.body["configured"], true, "the password is kept");
}

#[tokio::test]
async fn a_track_gets_its_usdb_file_by_itself_when_the_switch_is_on() {
    let (app, db, services, admin, fake, lib, album) = with_account().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let music = std::path::PathBuf::from(app.media_dir("Music"));
    let mut tracks = Vec::new();
    for (name, millis) in
        [("Made Up", 30_000), ("Made Up (Live)", 30_000), ("Made Up", 400_000), ("Own", 30_000)]
    {
        let track = insert_item(&db, lib, "track", Some(album), name).await;
        sqlx::query("UPDATE media_items SET duration_ms = ? WHERE id = ?")
            .bind(millis)
            .bind(track)
            .execute(&db.write)
            .await
            .unwrap();
        let audio = music.join(format!("{track}.flac"));
        std::fs::write(&audio, b"fLaC").unwrap();
        add_file(&db, track, &audio).await;
        tracks.push(track);
    }
    let [fits, live, long, own] = tracks[..] else { panic!() };
    std::fs::write(music.join(format!("{own}.txt")), SONG).unwrap();
    let get = async |track: i64, what: &str| {
        app.call(Method::GET, &format!("/api/v1/items/{track}/{what}"), Some(&viewer), None).await
    };

    // Off: USDB is not asked.
    assert_eq!(get(fits, "lyrics").await.status, StatusCode::NOT_FOUND);
    assert!(fake.lock().unwrap().searches.is_empty());
    switch(&app, &admin, true).await;

    // A file beside the track is used and nothing is looked up. Nor is it for a title the
    // viewer cannot open.
    assert_eq!(get(own, "lyrics").await.body["source"], "ultraStar");
    assert_eq!(get(album, "lyrics").await.status, StatusCode::NOT_FOUND);
    assert!(fake.lock().unwrap().searches.is_empty());

    // The first request may leave before USDB is done; the lookup goes on, once.
    let (lyrics, notes) = tokio::join!(get(fits, "lyrics"), get(fits, "karaoke"));
    if lyrics.status != StatusCode::OK || notes.status != StatusCode::OK {
        tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    }
    let lyrics = get(fits, "lyrics").await;
    assert_eq!(lyrics.status, StatusCode::OK, "{:?}", lyrics.body);
    assert_eq!(lyrics.body["source"], "ultraStar");
    let notes = get(fits, "karaoke").await;
    assert_eq!(notes.status, StatusCode::OK, "{:?}", notes.body);
    assert_eq!(notes.body["voices"][0]["lines"][0]["notes"][0]["pitch"], 5);
    {
        let fake = fake.lock().unwrap();
        assert_eq!((fake.searches.len(), fake.texts), (1, 1));
    }
    // Nothing is written into the music folder.
    assert!(!music.join(format!("{fits}.txt")).exists());

    // Another recording, and one of another length: no file, remembered.
    for _ in 0..2 {
        assert_eq!(get(live, "lyrics").await.status, StatusCode::NOT_FOUND);
        assert_eq!(get(long, "karaoke").await.status, StatusCode::NOT_FOUND);
    }
    {
        let fake = fake.lock().unwrap();
        assert_eq!(fake.searches.len(), 3);
        assert_eq!(fake.searches[1].get("title").map(String::as_str), Some("Made Up"));
        assert_eq!(fake.texts, 2, "only the one with the wrong length was read");
    }

    // The song book knows it, also after its next look through the folders.
    services.song_book.sweep_and_wait().await.unwrap();
    let origin: (i64, Option<String>, Option<i64>) =
        sqlx::query_as("SELECT ultrastar, source, usdb_id FROM karaoke_tracks WHERE item_id = ?")
            .bind(fits)
            .fetch_one(&db.read)
            .await
            .unwrap();
    assert_eq!(origin, (1, Some("usdb".into()), Some(123)));

    // Off again: the files MBL fetched are not used.
    switch(&app, &admin, false).await;
    assert_eq!(get(fits, "lyrics").await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(own, "lyrics").await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_video_gets_its_usdb_file_by_itself_and_a_failing_usdb_is_left_alone() {
    let (app, db, services, admin, fake, _, _) = with_account().await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    let keys = ["youtube:AAAAAAAAAAA", "youtube:BBBBBBBBBBB", "youtube:CCCCCCCCCCC"];
    for (key, title) in keys.into_iter().zip(["Made Up", "Made Up", "Something Else"]) {
        // Far longer than the file: only the video it was made for may have it.
        sqlx::query(
            "INSERT INTO online_songs (key, title, artist, duration_ms, updated_at)
             VALUES (?, ?, 'Nobody', 400000, 1)",
        )
        .bind(key)
        .bind(title)
        .execute(&db.write)
        .await
        .unwrap();
    }
    fake.lock().unwrap().video = "AAAAAAAAAAA";
    switch(&app, &admin, true).await;
    let get = async |key: &str| {
        app.call(Method::GET, &format!("/api/v1/online/songs/{key}/lyrics"), Some(&admin), None)
            .await
    };

    fake.lock().unwrap().down = true;
    assert_eq!(get(keys[0]).await.status, StatusCode::NOT_FOUND);
    fake.lock().unwrap().down = false;
    assert_eq!(get(keys[0]).await.status, StatusCode::NOT_FOUND);
    assert!(fake.lock().unwrap().searches.is_empty(), "left alone after it failed");
    switch(&app, &admin, true).await; // Saving the settings asks it again.

    let lyrics = get(keys[0]).await;
    assert_eq!(lyrics.status, StatusCode::OK, "{:?}", lyrics.body);
    assert_eq!(lyrics.body["source"], "ultraStar");
    for _ in 0..2 {
        assert_eq!(get(keys[1]).await.status, StatusCode::NOT_FOUND, "made for another video");
        assert_eq!(get(keys[2]).await.status, StatusCode::NOT_FOUND, "another song");
    }
    assert_eq!(fake.lock().unwrap().searches.len(), 3);
}

/// Asks until USDB's answer is in: the first answer may leave before a slow lookup is done.
async fn settled(app: &TestApp, token: &str, path: &str) -> common::Res {
    let mut res = app.call(Method::GET, path, Some(token), None).await;
    for _ in 0..10 {
        if res.status == StatusCode::OK {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        res = app.call(Method::GET, path, Some(token), None).await;
    }
    res
}

fn last_word(lyrics: &serde_json::Value) -> String {
    lyrics["lines"].as_array().unwrap().last().unwrap()["text"].as_str().unwrap().trim().to_owned()
}

#[tokio::test]
async fn an_admin_rejects_a_tracks_fetched_file_and_it_is_not_fetched_again() {
    let (app, db, services, admin, fake, lib, album) = with_account().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let music = std::path::PathBuf::from(app.media_dir("Music"));
    let track = insert_item(&db, lib, "track", Some(album), "Made Up").await;
    let audio = music.join("track.flac");
    std::fs::write(&audio, b"fLaC").unwrap();
    add_file(&db, track, &audio).await;
    fake.lock().unwrap().second = true;
    switch(&app, &admin, true).await;
    let lyrics_url = format!("/api/v1/items/{track}/lyrics");
    let reject = async |token: &str, song: i64| {
        let url = format!("/api/v1/items/{track}/karaoke/usdb?songId={song}");
        app.call(Method::DELETE, &url, Some(token), None).await.status
    };

    let lyrics = settled(&app, &viewer, &lyrics_url).await;
    assert_eq!(lyrics.body["usdbFile"], 123, "{:?}", lyrics.body);
    assert_eq!(last_word(&lyrics.body), "Hey");
    let url = format!("/api/v1/items/{track}/lyrics/offset");
    app.call(Method::PUT, &url, Some(&admin), Some(json!({ "offsetMs": 500 }))).await;

    // Admins only, and only the file that is used.
    assert_eq!(reject(&viewer, 123).await, StatusCode::FORBIDDEN);
    assert_eq!(reject(&admin, 124).await, StatusCode::NOT_FOUND);
    assert_eq!(reject(&admin, 123).await, StatusCode::NO_CONTENT);
    assert_eq!(reject(&admin, 123).await, StatusCode::NOT_FOUND, "pressed twice");

    // The next one that fits, without the shift that was set for the first.
    let lyrics = settled(&app, &viewer, &lyrics_url).await;
    assert_eq!(lyrics.body["usdbFile"], 124, "{:?}", lyrics.body);
    assert_eq!(last_word(&lyrics.body), "Hoy");
    assert_eq!(lyrics.body["offsetMs"], 0);

    // No more: the song has none, and USDB is not asked again at every play.
    assert_eq!(reject(&admin, 124).await, StatusCode::NO_CONTENT);
    let in_book = async || -> (i64, Option<String>) {
        sqlx::query_as("SELECT ultrastar, source FROM karaoke_tracks WHERE item_id = ?")
            .bind(track)
            .fetch_one(&db.read)
            .await
            .unwrap()
    };
    assert_eq!(in_book().await, (0, None), "gone from the song book at once");
    for _ in 0..8 {
        let res = app.call(Method::GET, &lyrics_url, Some(&viewer), None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND);
        if mbl_db::repo::usdb_automatic::track(&db, mbl_core::ItemId(track))
            .await
            .unwrap()
            .is_some()
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    let searches = fake.lock().unwrap().searches.len();
    app.call(Method::GET, &lyrics_url, Some(&viewer), None).await;
    assert_eq!(fake.lock().unwrap().searches.len(), searches);
    services.song_book.sweep_and_wait().await.unwrap();
    assert_eq!(in_book().await, (0, None));

    // An admin may still choose it, and that file lies beside the music: nothing to reject.
    let url = format!("/api/v1/items/{track}/karaoke/usdb");
    let res = app.call(Method::POST, &url, Some(&admin), Some(json!({ "songId": 123 }))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let lyrics = app.call(Method::GET, &lyrics_url, Some(&viewer), None).await;
    assert_eq!(last_word(&lyrics.body), "Hey");
    assert!(lyrics.body.get("usdbFile").is_none());
    assert_eq!(reject(&admin, 123).await, StatusCode::NOT_FOUND);
    assert!(music.join("track.txt").exists());
}

#[tokio::test]
async fn an_admin_rejects_a_videos_usdb_file() {
    let (app, db, services, admin, fake, _, _) = with_account().await;
    let viewer = app.create_user(&admin, "viewer").await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    let key = "youtube:AAAAAAAAAAA";
    sqlx::query(
        "INSERT INTO online_songs (key, title, artist, duration_ms, updated_at)
         VALUES (?, 'Made Up', 'Nobody', 30000, 1)",
    )
    .bind(key)
    .execute(&db.write)
    .await
    .unwrap();
    fake.lock().unwrap().second = true;
    switch(&app, &admin, true).await;
    let lyrics_url = format!("/api/v1/online/songs/{key}/lyrics");
    let reject = async |token: &str, song: i64| {
        let url = format!("/api/v1/online/songs/{key}/karaoke/usdb?songId={song}");
        app.call(Method::DELETE, &url, Some(token), None).await.status
    };

    let lyrics = settled(&app, &admin, &lyrics_url).await;
    assert_eq!(lyrics.body["usdbFile"], 123, "{:?}", lyrics.body);
    assert_eq!(reject(&viewer, 123).await, StatusCode::FORBIDDEN);
    assert_eq!(reject(&admin, 124).await, StatusCode::NOT_FOUND);
    assert_eq!(reject(&admin, 123).await, StatusCode::NO_CONTENT);

    let lyrics = settled(&app, &admin, &lyrics_url).await;
    assert_eq!(lyrics.body["usdbFile"], 124, "{:?}", lyrics.body);
    assert_eq!(last_word(&lyrics.body), "Hoy");

    // An uploaded file is nobody's to reject.
    let url = format!("/api/v1/online/songs/{key}/karaoke/file?replace=true");
    let request = axum::http::Request::post(&url)
        .header(header::AUTHORIZATION, format!("Bearer {admin}"))
        .body(axum::body::Body::from(SONG))
        .unwrap();
    assert_eq!(app.send(request).await.status, StatusCode::OK);
    let lyrics = app.call(Method::GET, &lyrics_url, Some(&admin), None).await;
    assert!(lyrics.body.get("usdbFile").is_none(), "{:?}", lyrics.body);
    assert_eq!(reject(&admin, 124).await, StatusCode::NOT_FOUND);
}
