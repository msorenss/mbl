//! Personal ratings with a TMDB account (both ways), ratings and watch history sent to
//! MDBList, and IMDb's episode ratings from IMDb's datasets, each against a fake service.
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, Query};
use axum::http::{Method, StatusCode};
use axum::routing::{get, post};
use common::{TestApp, seed_playback_fixtures};
use serde_json::{Value, json};

type Calls = Arc<Mutex<Vec<(String, String, Value)>>>;
type Rated = Arc<Mutex<Vec<(String, Value)>>>;

/// A fake TMDB: request token, session, account, rated lists; records every rating write.
async fn fake_tmdb() -> (String, Calls, Rated) {
    let calls: Calls = Arc::default();
    let rated: Rated = Arc::default();
    let (c1, c2, r1) = (calls.clone(), calls.clone(), rated.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let write = move |method: &'static str| {
        let calls = c1.clone();
        move |Path(path): Path<String>, body: Option<axum::Json<Value>>| {
            let calls = calls.clone();
            async move {
                calls.lock().unwrap().push((
                    method.to_owned(),
                    format!("/{path}"),
                    body.map(|b| b.0).unwrap_or(Value::Null),
                ));
                axum::Json(json!({ "success": true }))
            }
        }
    };
    let router = Router::new()
        .route(
            "/authentication/token/new",
            get(|Query(q): Query<Vec<(String, String)>>| async move {
                assert!(q.iter().any(|(k, v)| k == "api_key" && v == "key1"));
                axum::Json(json!({ "success": true, "request_token": "tok123" }))
            }),
        )
        .route(
            "/authentication/session/new",
            post(|axum::Json(b): axum::Json<Value>| async move {
                assert_eq!(b["request_token"], "tok123");
                axum::Json(json!({ "success": true, "session_id": "sess9" }))
            }),
        )
        .route(
            "/authentication/session",
            axum::routing::delete(move || {
                let calls = c2.clone();
                async move {
                    calls.lock().unwrap().push(("DELETE".into(), "/session".into(), Value::Null));
                    axum::Json(json!({ "success": true }))
                }
            }),
        )
        .route(
            "/account",
            get(|Query(q): Query<Vec<(String, String)>>| async move {
                assert!(q.iter().any(|(k, v)| k == "session_id" && v == "sess9"));
                axum::Json(json!({ "id": 77, "username": "anna" }))
            }),
        )
        .route(
            "/account/77/rated/{*list}",
            get(move |Path(list): Path<String>| {
                let rated = r1.clone();
                async move {
                    let results: Vec<Value> = rated
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|(l, _)| *l == list)
                        .map(|(_, row)| row.clone())
                        .collect();
                    axum::Json(json!({ "page": 1, "total_pages": 1, "results": results }))
                }
            }),
        )
        .route("/{*path}", post(write("POST")).delete(write("DELETE")));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, calls, rated)
}

async fn set(db: &mbl_db::Db, key: &str, value: &str) {
    mbl_db::repo::settings::SettingsRepo::new(db.clone()).set(key, value).await.unwrap();
}

async fn set_ids(db: &mbl_db::Db, id: i64, tmdb: Option<i64>, imdb: Option<&str>) {
    sqlx::query("UPDATE media_items SET tmdb_id = ?, imdb_id = ? WHERE id = ?")
        .bind(tmdb)
        .bind(imdb)
        .bind(id)
        .execute(&db.write)
        .await
        .unwrap();
}

#[tokio::test]
async fn ratings_sync_with_a_tmdb_account_both_ways() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;
    set_ids(&db, seeded.movie_id, Some(949), None).await;
    set_ids(&db, seeded.show_id, Some(1396), None).await;
    let (base, calls, rated) = fake_tmdb().await;
    set(&db, "tmdb_base_url", &base).await;

    let res = app.call(Method::GET, "/api/v1/users/me/tmdb", Some(&viewer), None).await;
    assert_eq!(res.body["available"], false, "no TMDB key on the server yet");
    set(&db, "tmdb_api_key", "key1").await;

    // Connecting: a request token to approve, then the session.
    let res = app.call(Method::POST, "/api/v1/users/me/tmdb/connect", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["approveUrl"], "https://www.themoviedb.org/authenticate/tok123");
    let res = app.call(Method::POST, "/api/v1/users/me/tmdb/finish", Some(&viewer), None).await;
    assert_eq!((&res.body["connected"], &res.body["username"]), (&json!(true), &json!("anna")));
    assert!(!res.body.to_string().contains("sess9"), "the session is never returned");

    // MBL: the film 8. TMDB: the film 6 (no times on TMDB: the first sync lets MBL win
    // only where TMDB has nothing), the show 9 and the second episode 7.
    app.call(
        Method::PUT,
        &format!("/api/v1/items/{}/my-rating", seeded.movie_id),
        Some(&viewer),
        Some(json!({ "rating": 8 })),
    )
    .await;
    *rated.lock().unwrap() = vec![
        ("tv".into(), json!({ "id": 1396, "rating": 9.0 })),
        (
            "tv/episodes".into(),
            json!({ "show_id": 1396, "season_number": 1, "episode_number": 2, "rating": 7.0 }),
        ),
        ("movies".into(), json!({ "id": 1, "rating": 5.0 })),
    ];
    let res = app.call(Method::POST, "/api/v1/users/me/tmdb/sync", Some(&viewer), None).await;
    assert_eq!(
        (&res.body["received"], &res.body["sent"], &res.body["removed"]),
        (&json!(2), &json!(1), &json!(0)),
        "{}",
        res.body
    );
    let sent = calls.lock().unwrap().clone();
    assert_eq!(sent, vec![("POST".into(), "/movie/949/rating".into(), json!({ "value": 8 }))]);
    let ep = app
        .call(Method::GET, &format!("/api/v1/items/{}", seeded.ep2_id), Some(&viewer), None)
        .await;
    assert_eq!(ep.body["myRating"], 7, "taken from TMDB");

    // TMDB now has the film; a rating removed on TMDB is removed here, one removed here goes
    // there.
    rated.lock().unwrap().push(("movies".into(), json!({ "id": 949, "rating": 8.0 })));
    rated.lock().unwrap().retain(|(l, _)| l != "tv");
    app.call(
        Method::PUT,
        &format!("/api/v1/items/{}/my-rating", seeded.ep2_id),
        Some(&viewer),
        Some(json!({ "rating": null })),
    )
    .await;
    let res = app.call(Method::POST, "/api/v1/users/me/tmdb/sync", Some(&viewer), None).await;
    assert_eq!(
        (&res.body["received"], &res.body["sent"], &res.body["removed"]),
        (&json!(1), &json!(0), &json!(1)),
        "{}",
        res.body
    );
    assert_eq!(
        calls.lock().unwrap().last().unwrap(),
        &("DELETE".to_owned(), "/tv/1396/season/1/episode/2/rating".to_owned(), Value::Null)
    );
    let show = app
        .call(Method::GET, &format!("/api/v1/items/{}", seeded.show_id), Some(&viewer), None)
        .await;
    assert!(show.body["myRating"].is_null(), "removed on TMDB: {}", show.body);

    let res = app.call(Method::DELETE, "/api/v1/users/me/tmdb", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(calls.lock().unwrap().last().unwrap().1, "/session");
    let res = app.call(Method::GET, "/api/v1/users/me/tmdb", Some(&viewer), None).await;
    assert_eq!(res.body["connected"], false);
}

/// A fake MDBList: `/user`, and every sync/scrobble POST recorded with its key.
async fn fake_mdblist() -> (String, Calls) {
    let calls: Calls = Arc::default();
    let c1 = calls.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new()
        .route(
            "/user",
            get(|Query(q): Query<Vec<(String, String)>>| async move {
                if q.iter().any(|(k, v)| k == "apikey" && v == "abc123") {
                    (StatusCode::OK, axum::Json(json!({ "username": "anna" })))
                } else {
                    (StatusCode::UNAUTHORIZED, axum::Json(json!({ "error": "bad key" })))
                }
            }),
        )
        .route(
            "/{*path}",
            post(
                move |Path(path): Path<String>,
                      Query(q): Query<Vec<(String, String)>>,
                      axum::Json(b): axum::Json<Value>| {
                    let calls = c1.clone();
                    async move {
                        assert!(q.iter().any(|(k, v)| k == "apikey" && v == "abc123"));
                        calls.lock().unwrap().push(("POST".into(), format!("/{path}"), b));
                        axum::Json(json!({ "added": {} }))
                    }
                },
            ),
        );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, calls)
}

#[tokio::test]
async fn ratings_and_watch_history_are_sent_to_mdblist() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;
    set_ids(&db, seeded.movie_id, Some(949), None).await;
    set_ids(&db, seeded.show_id, Some(1396), None).await;
    let (base, calls) = fake_mdblist().await;
    set(&db, "mdblist_base_url", &base).await;

    let res = app
        .call(
            Method::PUT,
            "/api/v1/users/me/mdblist",
            Some(&viewer),
            Some(json!({ "apiKey": "wrong1" })),
        )
        .await;
    assert!(res.status.is_client_error() || res.status.is_server_error(), "{}", res.body);
    let res = app
        .call(
            Method::PUT,
            "/api/v1/users/me/mdblist",
            Some(&viewer),
            Some(json!({ "apiKey": "abc123" })),
        )
        .await;
    assert_eq!(
        (&res.body["connected"], &res.body["username"]),
        (&json!(true), &json!("anna")),
        "{}",
        res.body
    );
    assert!(!res.body.to_string().contains("abc123"), "the key is never returned");

    app.call(
        Method::PUT,
        &format!("/api/v1/items/{}/my-rating", seeded.movie_id),
        Some(&viewer),
        Some(json!({ "rating": 8 })),
    )
    .await;
    app.call(
        Method::POST,
        &format!("/api/v1/items/{}/watched", seeded.ep1_id),
        Some(&viewer),
        None,
    )
    .await;
    let res = app.call(Method::POST, "/api/v1/users/me/mdblist/sync", Some(&viewer), None).await;
    assert_eq!(
        (&res.body["ratingsSent"], &res.body["watchedSent"]),
        (&json!(1), &json!(1)),
        "{}",
        res.body
    );
    {
        let sent = calls.lock().unwrap();
        let rating = sent.iter().find(|c| c.1 == "/sync/ratings").unwrap();
        assert_eq!(rating.2["movies"][0]["ids"]["tmdb"], 949);
        assert_eq!(rating.2["movies"][0]["rating"], 8);
        let watched = sent.iter().find(|c| c.1 == "/sync/watched").unwrap();
        assert_eq!(watched.2["shows"][0]["ids"]["tmdb"], 1396, "{}", watched.2);
    }

    // Nothing new: nothing sent. A removed rating and an unwatched episode are removed there.
    let before = calls.lock().unwrap().len();
    let res = app.call(Method::POST, "/api/v1/users/me/mdblist/sync", Some(&viewer), None).await;
    assert_eq!(res.body["ratingsSent"], 0);
    assert_eq!(calls.lock().unwrap().len(), before);
    app.call(
        Method::PUT,
        &format!("/api/v1/items/{}/my-rating", seeded.movie_id),
        Some(&viewer),
        Some(json!({ "rating": null })),
    )
    .await;
    app.call(
        Method::DELETE,
        &format!("/api/v1/items/{}/watched", seeded.ep1_id),
        Some(&viewer),
        None,
    )
    .await;
    let res = app.call(Method::POST, "/api/v1/users/me/mdblist/sync", Some(&viewer), None).await;
    assert_eq!(
        (&res.body["ratingsRemoved"], &res.body["unwatchedSent"]),
        (&json!(1), &json!(1)),
        "{}",
        res.body
    );
    let paths: Vec<String> = calls.lock().unwrap().iter().map(|c| c.1.clone()).collect();
    assert!(paths.contains(&"/sync/ratings/remove".to_owned()));
    assert!(paths.contains(&"/sync/watched/remove".to_owned()));

    // Scrobbling: a stop at the end is sent with the episode's progress.
    let user = mbl_core::UserId(
        sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE username = 'viewer'")
            .fetch_one(&db.read)
            .await
            .unwrap(),
    );
    services
        .mdblist_sync
        .scrobble(
            user,
            mbl_core::ItemId(seeded.ep1_id),
            mbl_service::trakt::ScrobbleAction::Stop,
            1_500_000,
            1_500_000,
        )
        .await
        .unwrap();
    let last = calls.lock().unwrap().last().unwrap().clone();
    assert_eq!(last.1, "/scrobble/stop");
    assert_eq!(last.2["progress"], 100.0);

    let res = app.call(Method::DELETE, "/api/v1/users/me/mdblist", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
}

fn gz(text: &str) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    e.write_all(text.as_bytes()).unwrap();
    e.finish().unwrap()
}

#[tokio::test]
async fn episodes_get_imdb_ratings_from_the_datasets() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;
    set_ids(&db, seeded.show_id, Some(1396), Some("tt0903747")).await;

    let episodes = gz("tconst\tparentTconst\tseasonNumber\tepisodeNumber\n\
        tt0959621\ttt0903747\t1\t1\n\
        tt1054724\ttt0903747\t1\t2\n\
        tt5555555\ttt0000001\t1\t1\n");
    let ratings = gz("tconst\taverageRating\tnumVotes\n\
        tt0959621\t9.0\t41000\n\
        tt0000001\t5.0\t10\n");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new()
        .route("/title.episode.tsv.gz", get(move || async move { episodes }))
        .route("/title.ratings.tsv.gz", get(move || async move { ratings }));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    set(&db, "imdb_datasets_base_url", &base).await;

    // Off until an admin turns it on.
    assert_eq!(services.imdb_episodes.run_if_due().await.unwrap(), None);
    let res = app.call(Method::GET, "/api/v1/system/ratings", Some(&admin), None).await;
    assert_eq!(res.body["imdbEpisodeRatings"], false);
    set(&db, "imdb_episode_ratings", "1").await;
    assert_eq!(services.imdb_episodes.run_if_due().await.unwrap(), Some(1));
    assert_eq!(services.imdb_episodes.run_if_due().await.unwrap(), None, "once a week");

    let res = app
        .call(
            Method::GET,
            &format!("/api/v1/items/{}/children", seeded.season_id),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let items = res.body["items"].as_array().or(res.body.as_array()).unwrap().clone();
    let ep1 = items.iter().find(|i| i["id"] == seeded.ep1_id).expect("episode 1 listed").clone();
    assert_eq!(ep1["imdbRating"], 9.0, "{ep1}");
    if let Some(ep2) = items.iter().find(|i| i["id"] == seeded.ep2_id) {
        assert!(ep2["imdbRating"].is_null(), "no rating on IMDb: {ep2}");
    }
    let ep = app
        .call(Method::GET, &format!("/api/v1/items/{}", seeded.ep1_id), Some(&admin), None)
        .await;
    let imdb = ep.body["ratings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source"] == "imdb")
        .unwrap()
        .clone();
    assert_eq!(
        (&imdb["votes"], &imdb["url"]),
        (&json!(41000), &json!("https://www.imdb.com/title/tt0959621/"))
    );
    let imdb_id: Option<String> =
        sqlx::query_scalar("SELECT imdb_id FROM media_items WHERE id = ?")
            .bind(seeded.ep2_id)
            .fetch_one(&db.read)
            .await
            .unwrap();
    assert_eq!(imdb_id.as_deref(), Some("tt1054724"), "the episode got its IMDb id");
    let res = app.call(Method::GET, "/api/v1/system/ratings", Some(&admin), None).await;
    assert_eq!(
        (&res.body["imdbEpisodeRatings"], &res.body["imdbEpisodesRated"]),
        (&json!(true), &json!(1))
    );
}
