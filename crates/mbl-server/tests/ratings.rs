//! Ratings from a fake MDBList: settings, the batch fetch by IMDb/TMDB id, display order on the
//! title page, the daily budget and the pause after MDBList's limit.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, Query};
use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use common::{TestApp, seed_playback_fixtures};
use serde_json::{Value, json};
use std::collections::HashMap;

/// `(provider/kind, ids)` of each batch request.
type Seen = Arc<Mutex<Vec<(String, Vec<String>)>>>;

/// Records each batch; answers 429 once `limit` batches were served.
async fn fake_mdblist(limit: usize) -> (String, Seen) {
    let seen: Seen = Arc::default();
    let log = seen.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new()
        .route(
            "/user",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                if q.get("apikey").map(String::as_str) != Some("goodkey") {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                ([("x-ratelimit-limit", "1000")], axum::Json(json!({"user": "anna"})))
                    .into_response()
            }),
        )
        .route(
            "/{provider}/{kind}",
            post(
                move |Path((provider, kind)): Path<(String, String)>,
                      Query(q): Query<HashMap<String, String>>,
                      axum::Json(body): axum::Json<Value>| {
                    let log = log.clone();
                    async move {
                        assert_eq!(q.get("apikey").map(String::as_str), Some("goodkey"));
                        let ids: Vec<String> = body["ids"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|v| v.as_str().unwrap().to_string())
                            .collect();
                        let served = {
                            let mut log = log.lock().unwrap();
                            log.push((format!("{provider}/{kind}"), ids.clone()));
                            log.len()
                        };
                        if served > limit {
                            return (
                                StatusCode::TOO_MANY_REQUESTS,
                                [("retry-after", "3600")],
                                axum::Json(json!({"error": "Daily API limit exceeded!"})),
                            )
                                .into_response();
                        }
                        let items: Vec<Value> = ids
                            .iter()
                            .map(|id| {
                                let ids = if provider == "imdb" {
                                    json!({"imdb": id, "tmdb": null})
                                } else {
                                    json!({"imdb": null, "tmdb": id.parse::<i64>().unwrap()})
                                };
                                json!({
                                    "type": kind, "ids": ids,
                                    "ratings": [
                                        {"source": "imdb", "value": 8.3, "votes": 700000, "url": 1},
                                        {"source": "tomatoes", "value": 87, "votes": 90, "url": "/m/heat_1995"},
                                        {"source": "popcorn", "value": 94, "votes": 250000, "url": "/m/heat_1995"},
                                        {"source": "metacritic", "value": 76, "votes": 22, "url": "/heat"},
                                        {"source": "metacriticuser", "value": null}
                                    ]
                                })
                            })
                            .collect();
                        ([("x-ratelimit-remaining", "500")], axum::Json(Value::Array(items)))
                            .into_response()
                    }
                },
            ),
        );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, seen)
}

#[tokio::test]
async fn ratings_are_fetched_shown_in_order_and_kept_within_the_budget() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;
    sqlx::query("UPDATE media_items SET imdb_id = 'tt0113277' WHERE id = ?")
        .bind(seeded.movie_id)
        .execute(&db.write)
        .await
        .unwrap();
    sqlx::query("UPDATE media_items SET tmdb_id = 1396, imdb_id = NULL WHERE id = ?")
        .bind(seeded.show_id)
        .execute(&db.write)
        .await
        .unwrap();
    let (base, seen) = fake_mdblist(1).await;
    let settings = mbl_db::repo::settings::SettingsRepo::new(db.clone());
    settings.set("mdblist_base_url", &base).await.unwrap();

    // Settings: admin only, the key is never returned, a bad key is refused by MDBList.
    let res = app.call(Method::GET, "/api/v1/system/ratings", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/ratings",
            Some(&admin),
            Some(json!({"mdblistApiKey": "bad key"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/ratings",
            Some(&admin),
            Some(json!({"mdblistApiKey": "wrongkey"})),
        )
        .await;
    assert_eq!(res.body["hasMdblistKey"], true);
    assert!(!res.body.to_string().contains("wrongkey"));
    let res = app.call(Method::POST, "/api/v1/system/ratings/test", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.body);
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/ratings",
            Some(&admin),
            Some(json!({"mdblistApiKey": "goodkey", "dailyBudget": 50,
                        "displaySources": ["rt_critics", "imdb", "rt_audience"]})),
        )
        .await;
    assert_eq!(res.body["dailyBudget"], 50);
    let res = app.call(Method::POST, "/api/v1/system/ratings/test", Some(&admin), None).await;
    assert_eq!(res.body["dailyLimit"], 1000, "{}", res.body);
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/ratings",
            Some(&admin),
            Some(json!({"displaySources": ["rottentomatoes"]})),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    // One run: the film by IMDb id, the show by TMDB id; the second batch hits the limit.
    let done = services.ratings.run().await.unwrap();
    assert_eq!(done, 1);
    let calls = seen.lock().unwrap().clone();
    assert_eq!(calls[0], ("imdb/movie".to_string(), vec!["tt0113277".to_string()]));
    assert_eq!(calls[1], ("tmdb/show".to_string(), vec!["1396".to_string()]));
    let res = app.call(Method::GET, "/api/v1/system/ratings", Some(&admin), None).await;
    assert!(res.body["pausedUntil"].as_i64().unwrap() > mbl_core::time::now_ms());
    assert_eq!(res.body["usedToday"], 1);
    // Paused: nothing is asked until the limit resets.
    assert_eq!(services.ratings.run().await.unwrap(), 0);
    assert_eq!(seen.lock().unwrap().len(), 2);

    // The title page shows the chosen sources in the chosen order, with links.
    let res = app
        .call(Method::GET, &format!("/api/v1/items/{}", seeded.movie_id), Some(&viewer), None)
        .await;
    let ratings = res.body["ratings"].as_array().unwrap();
    let sources: Vec<&str> = ratings.iter().map(|r| r["source"].as_str().unwrap()).collect();
    assert_eq!(sources, ["rt_critics", "imdb", "rt_audience"]);
    assert_eq!(ratings[0]["url"], "https://www.rottentomatoes.com/m/heat_1995");
    assert_eq!(ratings[1]["url"], "https://www.imdb.com/title/tt0113277/");
    assert_eq!(ratings[1]["max"], 10.0);

    // Checked titles are not asked again the same day; the budget counts what was used.
    settings.delete("mdblist_paused_until").await.unwrap();
    assert_eq!(services.ratings.run().await.unwrap(), 0);
    let calls = seen.lock().unwrap().clone();
    assert_eq!(calls.len(), 3, "only the show, which was not checked, is asked again");
    assert_eq!(calls[2].0, "tmdb/show");
}
