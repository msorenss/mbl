//! The scene question for the NPU and Ollama: an administrator's own wording, and whether the
//! title's metadata and cast go with it.

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

#[tokio::test]
async fn the_scene_question_can_be_changed_and_restored() {
    let (app, _db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let res = app.call(Method::GET, "/api/v1/hw/ai", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let settings = &res.body["settings"];
    assert_eq!(settings["scenePrompt"], "");
    assert_eq!(settings["defaultScenePrompt"], mbl_ai::DEFAULT_SCENE_PROMPT);
    assert_eq!(settings["sceneMetadata"], true);
    assert_eq!(settings["sceneCharacters"], false);

    let body = json!({"scenePrompt": "  Beskriv bilden kort.  ", "sceneCharacters": true});
    let res = app.call(Method::PUT, "/api/v1/hw/ai", Some(&admin), Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["settings"]["scenePrompt"], "Beskriv bilden kort.");
    assert_eq!(res.body["settings"]["sceneCharacters"], true);
    let used = mbl_ai::scene_settings();
    assert_eq!(used.prompt.as_deref(), Some("Beskriv bilden kort."));
    assert!(used.metadata && used.characters);

    let long = "x".repeat(1001);
    let res = app
        .call(Method::PUT, "/api/v1/hw/ai", Some(&admin), Some(json!({"scenePrompt": long})))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);

    let res = app
        .call(Method::PUT, "/api/v1/hw/ai", Some(&admin), Some(json!({"scenePrompt": ""})))
        .await;
    assert_eq!(res.body["settings"]["scenePrompt"], "");
    assert_eq!(mbl_ai::scene_settings().prompt, None);

    let viewer = app.create_user(&admin, "viewer").await;
    let res = app
        .call(Method::PUT, "/api/v1/hw/ai", Some(&viewer), Some(json!({"scenePrompt": "x"})))
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}
