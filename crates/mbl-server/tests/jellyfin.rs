//! The Jellyfin-compatible API (3.0, J1): sign-in, browsing, favourites and played state
//! the way Jellyfin's apps call them.
#![allow(clippy::unwrap_used)]

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::{TestApp, seed_playback_fixtures};
use serde_json::{Value, json};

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
