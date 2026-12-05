//! Putting a collection's or a playlist's items in a new order: only what the caller sees
//! moves, repeats in a playlist count, and only admins (collections) or owners (playlists) may.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::{Value, json};

fn ids(body: &Value) -> Vec<i64> {
    body.as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect()
}

#[tokio::test]
async fn items_are_reordered_and_hidden_ones_keep_their_place() {
    let (app, db, _services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let dir = app.media_dir("Films");
    let res = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Films", "kind": "movie", "paths": [dir] })),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
    let library = res.body["id"].as_i64().unwrap();
    let mut films = Vec::new();
    for (title, rating) in [("Alpha", "G"), ("Beta", "G"), ("Mature", "R"), ("Gamma", "G")] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO media_items (library_id, kind, title, sort_title, content_rating, added_at, updated_at)
             VALUES (?, 'movie', ?, ?, ?, 100, 100) RETURNING id",
        )
        .bind(library)
        .bind(title)
        .bind(title)
        .bind(rating)
        .fetch_one(&db.write)
        .await
        .unwrap();
        films.push(id);
    }
    let [alpha, beta, mature, gamma] = films[..] else { unreachable!() };
    let res = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(&admin),
            Some(json!({ "username": "kid", "password": "kid-password", "contentRatingCeiling": "G" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
    let kid = app.login("kid", "kid-password").await.body["token"].as_str().unwrap().to_owned();

    // A collection: admins reorder; the order must name exactly the items.
    let res = app
        .call(Method::POST, "/api/v1/collections", Some(&admin), Some(json!({ "name": "Picks" })))
        .await;
    let collection = res.body["id"].as_i64().unwrap();
    for film in [alpha, beta, mature, gamma] {
        let res = app
            .call(
                Method::POST,
                &format!("/api/v1/collections/{collection}/items/{film}"),
                Some(&admin),
                None,
            )
            .await;
        assert_eq!(res.status, StatusCode::NO_CONTENT);
    }
    let order = format!("/api/v1/collections/{collection}/order");
    let items = format!("/api/v1/collections/{collection}/items");
    let res = app
        .call(Method::PUT, &order, Some(&admin), Some(json!({ "itemIds": [gamma, alpha] })))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    let res = app
        .call(
            Method::PUT,
            &order,
            Some(&admin),
            Some(json!({ "itemIds": [gamma, mature, alpha, beta] })),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let res = app.call(Method::GET, &items, Some(&admin), None).await;
    assert_eq!(ids(&res.body), vec![gamma, mature, alpha, beta]);
    let res = app
        .call(Method::PUT, &order, Some(&kid), Some(json!({ "itemIds": [alpha, beta, gamma] })))
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.body);

    // The kid's own playlist with a film twice and one the kid cannot see (added by an admin).
    let res = app
        .call(Method::POST, "/api/v1/playlists", Some(&kid), Some(json!({ "name": "Mine" })))
        .await;
    let playlist = res.body["id"].as_i64().unwrap();
    for (who, film) in [(&kid, alpha), (&admin, mature), (&kid, beta), (&kid, alpha)] {
        let res = app
            .call(
                Method::POST,
                &format!("/api/v1/playlists/{playlist}/items/{film}"),
                Some(who),
                None,
            )
            .await;
        assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    }
    let order = format!("/api/v1/playlists/{playlist}/order");
    let items = format!("/api/v1/playlists/{playlist}/items");
    let res = app.call(Method::GET, &items, Some(&kid), None).await;
    assert_eq!(ids(&res.body), vec![alpha, beta, alpha]);
    // Naming the hidden film is refused, as is leaving out a repeat.
    for wrong in [json!([mature, beta, alpha]), json!([beta, alpha])] {
        let res =
            app.call(Method::PUT, &order, Some(&kid), Some(json!({ "itemIds": wrong }))).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    }
    let res = app
        .call(Method::PUT, &order, Some(&kid), Some(json!({ "itemIds": [beta, alpha, alpha] })))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let res = app.call(Method::GET, &items, Some(&kid), None).await;
    assert_eq!(ids(&res.body), vec![beta, alpha, alpha]);
    // The hidden film stayed second for the admin, who sees everything.
    let res = app.call(Method::GET, &items, Some(&admin), None).await;
    assert_eq!(ids(&res.body), vec![beta, mature, alpha, alpha]);

    // Someone else's playlist cannot be reordered.
    let other = app.create_user(&admin, "other").await;
    let res = app
        .call(Method::PUT, &order, Some(&other), Some(json!({ "itemIds": [beta, alpha, alpha] })))
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.body);
}
