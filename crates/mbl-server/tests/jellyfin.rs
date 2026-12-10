//! The Jellyfin-compatible API (3.0, J1): sign-in, browsing, favourites and played state
//! the way Jellyfin's apps call them.
#![allow(clippy::unwrap_used)]

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::{TestApp, seed_playback_fixtures};
use serde_json::{Value, json};
use tower::ServiceExt;

const CLIENT: &str =
    r#"MediaBrowser Client="Test", Device="Phone", DeviceId="dev1", Version="1.0""#;

async fn jf(
    app: &TestApp,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> common::Res {
    let auth = match token {
        Some(t) => format!(r#"{CLIENT}, Token="{t}""#),
        None => CLIENT.to_owned(),
    };
    let req = Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, auth);
    let req = match body {
        Some(b) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string()))
            .unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    app.send(req).await
}

fn names(res: &common::Res) -> Vec<String> {
    res.body["Items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["Name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn jellyfin_apps_sign_in_browse_and_keep_state() {
    let (app, db, _services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;

    // Off by default: Jellyfin's paths are not answered.
    let res = jf(&app, Method::GET, "/System/Info/Public", None, None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = app
        .call(
            Method::PATCH,
            "/api/v1/system/settings",
            Some(&admin),
            Some(json!({ "jellyfinApiEnabled": true })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let res = app.call(Method::GET, "/api/v1/system/settings", Some(&admin), None).await;
    assert_eq!(res.body["jellyfinApiEnabled"], true);

    let info = jf(&app, Method::GET, "/System/Info/Public", None, None).await;
    assert_eq!(info.status, StatusCode::OK);
    assert_eq!(info.body["ProductName"], "Jellyfin Server");
    let server_id = info.body["Id"].as_str().unwrap().to_owned();
    assert_eq!(server_id.len(), 32);
    // A base path works too, in any case.
    let res = jf(&app, Method::GET, "/jellyfin/system/info/public", None, None).await;
    assert_eq!(res.body["Id"], server_id);
    // MBL's own lower-case paths are not taken.
    let res = jf(&app, Method::GET, "/items", None, None).await;
    assert_ne!(res.body["ProductName"], "Jellyfin Server");

    // Sign in.
    let res = jf(
        &app,
        Method::POST,
        "/Users/AuthenticateByName",
        None,
        Some(json!({ "Username": "admin", "Pw": "wrong" })),
    )
    .await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    let res = jf(
        &app,
        Method::POST,
        "/Users/AuthenticateByName",
        None,
        Some(json!({ "Username": "admin", "Pw": "admin-password" })),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let token = res.body["AccessToken"].as_str().unwrap().to_owned();
    assert_eq!(res.body["ServerId"], server_id);
    assert_eq!(res.body["User"]["Policy"]["IsAdministrator"], true);
    assert_eq!(res.body["SessionInfo"]["DeviceName"], "Phone");
    let user_id = res.body["User"]["Id"].as_str().unwrap().to_owned();
    let t = Some(token.as_str());

    let res = jf(&app, Method::GET, "/Users/Me", t, None).await;
    assert_eq!(res.body["Id"], user_id);
    let res = jf(&app, Method::GET, "/Users/Me", None, None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    // The token is an ordinary MBL session and works in the header Jellyfin apps use.
    let req = Request::builder()
        .uri(format!("/Users/{user_id}/Views"))
        .header("X-Emby-Token", &token)
        .body(Body::empty())
        .unwrap();
    let views = app.send(req).await;
    assert_eq!(views.status, StatusCode::OK, "{}", views.body);
    assert_eq!(views.body["TotalRecordCount"], 1);
    let view = &views.body["Items"][0];
    assert_eq!(view["Type"], "CollectionFolder");
    assert_eq!(view["CollectionType"], "movies");
    let library = view["Id"].as_str().unwrap().to_owned();

    // Browse.
    let res = jf(
        &app,
        Method::GET,
        &format!(
            "/Items?ParentId={library}&Recursive=true&IncludeItemTypes=Movie,Series&SortBy=SortName"
        ),
        t,
        None,
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(names(&res), vec!["Heat", "Show"]);
    assert_eq!(res.body["TotalRecordCount"], 2);
    let heat = res.body["Items"][0]["Id"].as_str().unwrap().to_owned();
    let show = res.body["Items"][1]["Id"].as_str().unwrap().to_owned();
    assert_eq!(res.body["Items"][0]["Type"], "Movie");
    assert_eq!(res.body["Items"][0]["RunTimeTicks"], 60_000_000_000_i64);
    assert_eq!(res.body["Items"][1]["Type"], "Series");
    assert_eq!(res.body["Items"][1]["IsFolder"], true);
    // Paging.
    let res = jf(
        &app,
        Method::GET,
        &format!("/Items?ParentId={library}&Recursive=true&IncludeItemTypes=Movie,Series&SortBy=SortName&StartIndex=1&Limit=1"),
        t,
        None,
    )
    .await;
    assert_eq!(names(&res), vec!["Show"]);
    assert_eq!(res.body["TotalRecordCount"], 2);

    let seasons = jf(&app, Method::GET, &format!("/Shows/{show}/Seasons"), t, None).await;
    assert_eq!(names(&seasons), vec!["Season 1"]);
    assert_eq!(seasons.body["Items"][0]["SeriesId"], show);
    // Episode 2 has no file and is hidden, as in the web app.
    let episodes = jf(&app, Method::GET, &format!("/Shows/{show}/Episodes"), t, None).await;
    assert_eq!(names(&episodes), vec!["Ep 1"]);
    let ep = &episodes.body["Items"][0];
    assert_eq!(ep["SeriesName"], "Show");
    assert_eq!(ep["IndexNumber"], 1);
    assert_eq!(ep["ParentIndexNumber"], 1);
    let ep1 = ep["Id"].as_str().unwrap().to_owned();

    let res =
        jf(&app, Method::GET, &format!("/jellyfin/items/{heat}?api_key={token}"), None, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["Name"], "Heat");
    assert_eq!(res.body["UserData"]["Played"], false);

    let res = jf(&app, Method::GET, "/Search/Hints?SearchTerm=hea", t, None).await;
    assert_eq!(res.body["SearchHints"][0]["Name"], "Heat");

    // Favourites.
    let res = jf(&app, Method::POST, &format!("/UserFavoriteItems/{heat}"), t, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["IsFavorite"], true);
    let res = jf(&app, Method::GET, "/Items?Recursive=true&Filters=IsFavorite", t, None).await;
    assert_eq!(names(&res), vec!["Heat"]);
    let res =
        jf(&app, Method::DELETE, &format!("/Users/{user_id}/FavoriteItems/{heat}"), t, None).await;
    assert_eq!(res.body["IsFavorite"], false);

    // Played state and resume.
    let res = jf(&app, Method::POST, &format!("/UserPlayedItems/{ep1}"), t, None).await;
    assert_eq!(res.body["Played"], true);
    let res = jf(&app, Method::GET, &format!("/Items/{show}"), t, None).await;
    assert_eq!(res.body["UserData"]["UnplayedItemCount"], 0);
    sqlx::query(
        "INSERT INTO watch_state (user_id, item_id, view_offset_ms, view_count, last_viewed_at) \
         VALUES (1, ?, 600000, 0, 5)",
    )
    .bind(seeded.movie_id)
    .execute(&db.write)
    .await
    .unwrap();
    let res = jf(&app, Method::GET, "/UserItems/Resume", t, None).await;
    assert_eq!(names(&res), vec!["Heat"]);
    assert_eq!(res.body["Items"][0]["UserData"]["PlaybackPositionTicks"], 6_000_000_000_i64);
    let res = jf(&app, Method::GET, &format!("/Items/Latest?ParentId={library}"), t, None).await;
    let latest: Vec<&str> =
        res.body.as_array().unwrap().iter().map(|i| i["Name"].as_str().unwrap()).collect();
    assert!(latest.contains(&"Heat") && latest.contains(&"Show"), "{latest:?}");

    // Playback: MBL decides; a file the app can play is streamed as it is.
    let info = jf(
        &app,
        Method::POST,
        &format!("/Items/{heat}/PlaybackInfo"),
        t,
        Some(json!({ "DeviceProfile": { "DirectPlayProfiles": [
            { "Container": "mp4,mkv", "VideoCodec": "h264", "AudioCodec": "aac", "Type": "Video" }
        ] } })),
    )
    .await;
    assert_eq!(info.status, StatusCode::OK, "{}", info.body);
    let source = &info.body["MediaSources"][0];
    assert_eq!(source["SupportsDirectPlay"], true);
    assert_eq!(source["Container"], "mp4");
    let url = source["DirectStreamUrl"].as_str().unwrap().to_owned();
    let req = Request::builder()
        .uri(format!("{url}&api_key={token}"))
        .header(header::RANGE, "bytes=0-8")
        .body(Body::empty())
        .unwrap();
    let res = app.send(req).await;
    assert_eq!(res.status, StatusCode::PARTIAL_CONTENT);
    // Progress from an app playing the file itself becomes the resume point.
    let res = jf(
        &app,
        Method::POST,
        "/Sessions/Playing/Stopped",
        t,
        Some(json!({ "ItemId": heat, "PositionTicks": 12_000_000_000_i64, "PlaySessionId": info.body["PlaySessionId"] })),
    )
    .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = jf(&app, Method::GET, &format!("/Items/{heat}"), t, None).await;
    assert_eq!(res.body["UserData"]["PlaybackPositionTicks"], 12_000_000_000_i64);

    // Someone without the library sees nothing of it.
    let other = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Other", "kind": "show", "paths": [app.media_dir("Other")] })),
        )
        .await;
    let other = other.body["id"].as_i64().unwrap();
    let res = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(&admin),
            Some(json!({ "username": "kid", "password": "kid-password", "libraryIds": [other] })),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
    let kid = jf(
        &app,
        Method::POST,
        "/Users/AuthenticateByName",
        None,
        Some(json!({ "Username": "kid", "Pw": "kid-password" })),
    )
    .await;
    let kid = kid.body["AccessToken"].as_str().unwrap().to_owned();
    let k = Some(kid.as_str());
    let res = jf(&app, Method::GET, "/UserViews", k, None).await;
    assert_eq!(res.body["Items"][0]["CollectionType"], "tvshows");
    assert_eq!(res.body["TotalRecordCount"], 1);
    let res = jf(&app, Method::GET, &format!("/Items/{heat}"), k, None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res =
        jf(&app, Method::GET, &format!("/Items?ParentId={library}&Recursive=true"), k, None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = jf(&app, Method::GET, "/Items?Recursive=true&SearchTerm=heat", k, None).await;
    assert_eq!(res.body["TotalRecordCount"], 0);
    let res = jf(&app, Method::POST, &format!("/UserFavoriteItems/{heat}"), k, None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // Quick Connect: the code is approved in MBL, then the app signs in with its secret.
    let started = jf(&app, Method::POST, "/QuickConnect/Initiate", None, None).await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.body);
    let secret = started.body["Secret"].as_str().unwrap().to_owned();
    let code = started.body["Code"].as_str().unwrap().to_owned();
    let res =
        jf(&app, Method::GET, &format!("/QuickConnect/Connect?Secret={secret}"), None, None).await;
    assert_eq!(res.body["Authenticated"], false);
    let res = jf(
        &app,
        Method::POST,
        "/Users/AuthenticateWithQuickConnect",
        None,
        Some(json!({ "Secret": secret })),
    )
    .await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    let res = app
        .call(
            Method::POST,
            "/api/v1/auth/quick-connect/authorize",
            Some(&admin),
            Some(json!({ "code": code })),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let res =
        jf(&app, Method::GET, &format!("/QuickConnect/Connect?Secret={secret}"), None, None).await;
    assert_eq!(res.body["Authenticated"], true);
    let res = jf(
        &app,
        Method::POST,
        "/Users/AuthenticateWithQuickConnect",
        None,
        Some(json!({ "Secret": secret })),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let qc = res.body["AccessToken"].as_str().unwrap().to_owned();
    let res = jf(&app, Method::GET, "/Users/Me", Some(&qc), None).await;
    assert_eq!(res.body["Id"], user_id);
    // The secret is used once.
    let res = jf(
        &app,
        Method::POST,
        "/Users/AuthenticateWithQuickConnect",
        None,
        Some(json!({ "Secret": secret })),
    )
    .await;
    assert_ne!(res.status, StatusCode::OK);

    // Signing out ends that session only.
    let res = jf(&app, Method::POST, "/Sessions/Logout", Some(&qc), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = jf(&app, Method::GET, "/Users/Me", Some(&qc), None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    let res = jf(&app, Method::GET, "/Users/Me", t, None).await;
    assert_eq!(res.status, StatusCode::OK);
}

async fn insert_item(
    db: &mbl_db::Db,
    lib: i64,
    kind: &str,
    parent: Option<i64>,
    title: &str,
    idx: i64,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, idx, duration_ms, added_at, updated_at)
         VALUES (?, ?, ?, ?, lower(?), ?, 180000, 100, 100) RETURNING id",
    )
    .bind(lib)
    .bind(kind)
    .bind(parent)
    .bind(title)
    .bind(title)
    .bind(idx)
    .fetch_one(&db.write)
    .await
    .unwrap()
}

async fn add_file(
    db: &mbl_db::Db,
    item: i64,
    path: &std::path::Path,
    container: &str,
    audio: Option<&str>,
) {
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container, audio_codec) VALUES (?, ?, ?) RETURNING id",
    )
    .bind(item)
    .bind(container)
    .bind(audio)
    .fetch_one(&db.write)
    .await
    .unwrap();
    let probe = json!({
        "container": container,
        "durationMs": 180_000,
        "size": 64,
        "streams": audio.map_or_else(Vec::new, |codec| vec![json!({
            "index": 0, "kind": "audio", "codec": codec, "default": true, "forced": false,
            "channels": 2, "interlaced": false
        })]),
        "chapters": []
    });
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, probe, part_index)
         VALUES (?, ?, 64, 1, 180000, ?, 0)",
    )
    .bind(version)
    .bind(path.to_str().unwrap())
    .bind(probe.to_string())
    .execute(&db.write)
    .await
    .unwrap();
}

#[tokio::test]
async fn jellyfin_apps_get_music_photos_lists_and_a_socket() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let (app, db, _services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;
    app.call(
        Method::PATCH,
        "/api/v1/system/settings",
        Some(&admin),
        Some(json!({ "jellyfinApiEnabled": true })),
    )
    .await;

    // Music: artist -> album -> track, with synced lyrics next to the file.
    let music = app.media_dir("Music");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [music] })),
        )
        .await;
    let music_lib = lib.body["id"].as_i64().unwrap();
    let song_path = std::path::Path::new(&music).join("Song.flac");
    std::fs::write(&song_path, b"fLaC synthetic").unwrap();
    std::fs::write(
        std::path::Path::new(&music).join("Song.lrc"),
        "[00:01.50]Hello there\n[00:03.00]Goodbye\n",
    )
    .unwrap();
    let artist = insert_item(&db, music_lib, "artist", None, "Band", 0).await;
    let album = insert_item(&db, music_lib, "album", Some(artist), "Album", 1).await;
    let song = insert_item(&db, music_lib, "track", Some(album), "Song", 1).await;
    add_file(&db, song, &song_path, "flac", Some("flac")).await;

    // A photo.
    let photos = app.media_dir("Photos");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Photos", "kind": "photo", "paths": [photos] })),
        )
        .await;
    let photo_lib = lib.body["id"].as_i64().unwrap();
    let photo_path = std::path::Path::new(&photos).join("beach.jpg");
    image::RgbImage::from_pixel(640, 480, image::Rgb([200, 120, 40])).save(&photo_path).unwrap();
    let photo = insert_item(&db, photo_lib, "photo", None, "beach", 0).await;
    add_file(&db, photo, &photo_path, "jpeg", None).await;

    let res = jf(
        &app,
        Method::POST,
        "/Users/AuthenticateByName",
        None,
        Some(json!({ "Username": "admin", "Pw": "admin-password" })),
    )
    .await;
    let token = res.body["AccessToken"].as_str().unwrap().to_owned();
    let t = Some(token.as_str());
    let id = |kind: u8, n: i64| format!("6d626c{kind:02x}00000000{n:016x}");

    let res = jf(&app, Method::GET, "/Artists/AlbumArtists?Recursive=true", t, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(names(&res), vec!["Band"]);
    let res = jf(&app, Method::GET, "/Artists/Band", t, None).await;
    assert_eq!(res.body["Type"], "MusicArtist");
    let res = jf(
        &app,
        Method::GET,
        &format!("/Items?ArtistIds={}&IncludeItemTypes=MusicAlbum", id(1, artist)),
        t,
        None,
    )
    .await;
    assert_eq!(names(&res), vec!["Album"]);
    assert_eq!(res.body["Items"][0]["AlbumArtist"], "Band");
    let res = jf(&app, Method::GET, &format!("/Items?ParentId={}", id(1, album)), t, None).await;
    assert_eq!(names(&res), vec!["Song"]);
    assert_eq!(res.body["Items"][0]["Type"], "Audio");
    assert_eq!(res.body["Items"][0]["Album"], "Album");
    let res = jf(&app, Method::GET, &format!("/Audio/{}/Lyrics", id(1, song)), t, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["Metadata"]["IsSynced"], true);
    assert_eq!(res.body["Lyrics"][0]["Text"], "Hello there");
    assert_eq!(res.body["Lyrics"][0]["Start"], 15_000_000);
    let res = jf(&app, Method::GET, &format!("/Items/{}/InstantMix", id(1, album)), t, None).await;
    assert_eq!(names(&res), vec!["Song"]);
    let res = jf(
        &app,
        Method::GET,
        &format!("/Audio/{}/universal?api_key={token}", id(1, song)),
        None,
        None,
    )
    .await;
    assert_eq!(res.status, StatusCode::OK);
    let info = jf(
        &app,
        Method::POST,
        &format!("/Items/{}/PlaybackInfo", id(1, song)),
        t,
        Some(json!({ "DeviceProfile": { "DirectPlayProfiles": [{ "Container": "flac", "Type": "Audio" }] } })),
    )
    .await;
    assert!(
        info.body["MediaSources"][0]["DirectStreamUrl"].as_str().unwrap().starts_with("/Audio/"),
        "{}",
        info.body
    );

    // Photos are served as smaller JPEGs.
    let res =
        jf(&app, Method::GET, &format!("/Items?ParentId={}", id(2, photo_lib)), t, None).await;
    assert_eq!(res.body["Items"][0]["Type"], "Photo");
    let req = Request::builder()
        .uri(format!("/Items/{}/Images/Primary?maxWidth=320&api_key={token}", id(1, photo)))
        .body(Body::empty())
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let small = image::load_from_memory(&bytes).unwrap();
    assert!(small.width() < 640, "{}", small.width());

    // A collection (made in MBL) and a playlist (made from the app).
    let res = app
        .call(Method::POST, "/api/v1/collections", Some(&admin), Some(json!({ "name": "Heists" })))
        .await;
    let collection = res.body["id"].as_i64().unwrap();
    app.call(
        Method::POST,
        &format!("/api/v1/collections/{collection}/items/{}", seeded.movie_id),
        Some(&admin),
        None,
    )
    .await;
    let res = jf(
        &app,
        Method::POST,
        "/Playlists",
        t,
        Some(json!({ "Name": "Mix", "Ids": [id(1, song)], "MediaType": "Audio" })),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let playlist = res.body["Id"].as_str().unwrap().to_owned();

    let views = jf(&app, Method::GET, "/UserViews", t, None).await;
    let kinds: Vec<&str> = views.body["Items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["CollectionType"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"boxsets") && kinds.contains(&"playlists") && kinds.contains(&"music"),
        "{kinds:?}"
    );
    let res = jf(&app, Method::GET, "/Items?IncludeItemTypes=BoxSet&Recursive=true", t, None).await;
    assert_eq!(names(&res), vec!["Heists"]);
    let boxset = res.body["Items"][0]["Id"].as_str().unwrap().to_owned();
    assert_eq!(res.body["Items"][0]["ChildCount"], 1);
    let res = jf(&app, Method::GET, &format!("/Items?ParentId={boxset}"), t, None).await;
    assert_eq!(names(&res), vec!["Heat"]);
    let res = jf(&app, Method::GET, &format!("/Items/{playlist}"), t, None).await;
    assert_eq!(res.body["Type"], "Playlist");
    assert_eq!(res.body["MediaType"], "Audio");
    let res = jf(
        &app,
        Method::POST,
        &format!("/Playlists/{playlist}/Items?Ids={}", id(1, seeded.movie_id)),
        t,
        None,
    )
    .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = jf(&app, Method::GET, &format!("/Playlists/{playlist}/Items"), t, None).await;
    assert_eq!(names(&res), vec!["Song", "Heat"]);
    let entry = res.body["Items"][0]["PlaylistItemId"].as_str().unwrap().to_owned();
    let res =
        jf(&app, Method::DELETE, &format!("/Playlists/{playlist}/Items?EntryIds={entry}"), t, None)
            .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = jf(&app, Method::GET, &format!("/Playlists/{playlist}/Items"), t, None).await;
    assert_eq!(names(&res), vec!["Heat"]);
    // Someone else cannot see the admin's private playlist, nor add to the collection.
    let other = app.create_user(&admin, "guest").await;
    let res =
        jf(&app, Method::GET, &format!("/Playlists/{playlist}/Items"), Some(&other), None).await;
    assert!(matches!(res.status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND), "{}", res.status);
    let res = jf(
        &app,
        Method::POST,
        &format!("/Collections/{boxset}/Items?Ids={}", id(1, seeded.movie_id)),
        Some(&other),
        None,
    )
    .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    // Calls found in Findroid's and Streamyfin's code.
    let heat = id(1, seeded.movie_id);
    let res = jf(&app, Method::GET, &format!("/MediaSegments/{heat}"), t, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let segments: Vec<(&str, i64)> = res.body["Items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["Type"].as_str().unwrap(), s["StartTicks"].as_i64().unwrap()))
        .collect();
    assert_eq!(segments, vec![("Intro", 0), ("Outro", 57_000_000_000)]);
    let res = jf(&app, Method::GET, "/Items/Suggestions?Type=Movie", t, None).await;
    assert_eq!(names(&res), vec!["Heat"]);
    let res = jf(
        &app,
        Method::POST,
        &format!("/UserItems/{heat}/UserData"),
        t,
        Some(json!({ "IsFavorite": true, "PlaybackPositionTicks": 3_000_000_000_i64 })),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["IsFavorite"], true);
    assert_eq!(res.body["PlaybackPositionTicks"], 3_000_000_000_i64);
    let res =
        jf(&app, Method::GET, &format!("/Items/{heat}/Download?api_key={token}"), None, None).await;
    assert_eq!(res.status, StatusCode::OK);
    let res = jf(&app, Method::GET, "/LiveTv/Programs/Recommended?Limit=5", t, None).await;
    assert_eq!(res.body["TotalRecordCount"], 0);
    let res = jf(&app, Method::GET, "/LiveTv/Timers/Defaults", t, None).await;
    assert_eq!(res.status, StatusCode::OK);
    let res = jf(&app, Method::GET, "/GetUtcTime", None, None).await;
    assert!(res.body["RequestReceptionTime"].is_string());
    let res = jf(&app, Method::GET, "/Sessions", t, None).await;
    assert_eq!(res.body, json!([]));

    // The WebSocket asks for keep-alives and answers them.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let service = app.router.clone().into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, service).await });
    let (mut ws, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/socket?api_key={token}&deviceId=t"))
            .await
            .unwrap();
    let Some(Ok(Message::Text(first))) = ws.next().await else { panic!("no greeting") };
    let first: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(first["MessageType"], "ForceKeepAlive");
    ws.send(Message::Text(r#"{"MessageType":"KeepAlive"}"#.into())).await.unwrap();
    let Some(Ok(Message::Text(reply))) = ws.next().await else { panic!("no reply") };
    assert_eq!(serde_json::from_str::<Value>(&reply).unwrap()["MessageType"], "KeepAlive");
    // Without a token there is no socket.
    assert!(tokio_tungstenite::connect_async(format!("ws://{addr}/socket")).await.is_err());
}
