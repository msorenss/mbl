//! Hailo model installer: admin only, a fixed list of files, and a clear reason when the
//! machine cannot use them.

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;

#[tokio::test]
async fn the_model_installer_lists_known_models_for_admins() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;

    let res = app.call(Method::GET, "/api/v1/hw/models", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    let res = app.call(Method::GET, "/api/v1/hw/models", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let files: Vec<&str> = res.body["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["file"].as_str().unwrap())
        .collect();
    assert!(files.contains(&"Qwen2-VL-2B-Instruct.hef") && files.contains(&"Whisper-Base.hef"));
    assert!(res.body["directory"].as_str().unwrap().ends_with("models"), "{}", res.body);
    // Without a Hailo-10H (test machines) the reason is given and nothing can be downloaded.
    if res.body["supported"] == false {
        assert!(res.body["reason"].is_string());
        let res = app
            .call(Method::POST, "/api/v1/hw/models/Whisper-Base.hef/download", Some(&admin), None)
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    }

    // The recommended set: admin only, and the same reason when the machine cannot use it.
    let recommended = "/api/v1/hw/models/recommended";
    let res = app.call(Method::POST, recommended, Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let status = app.call(Method::GET, "/api/v1/hw/models", Some(&admin), None).await;
    if status.body["supported"] == false {
        assert_eq!(status.body["recommendedMissing"], serde_json::json!([]));
        let res = app.call(Method::POST, recommended, Some(&admin), None).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    }

    // Only files from the list.
    let res =
        app.call(Method::POST, "/api/v1/hw/models/evil.hef/download", Some(&admin), None).await;
    assert!(matches!(res.status, StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY));
    let res =
        app.call(Method::DELETE, "/api/v1/hw/models/Whisper-Base.hef", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "not installed");
    let res =
        app.call(Method::DELETE, "/api/v1/hw/models/Whisper-Base.hef", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    // The NPU switch: admin only, saved, and off means nothing is held.
    let res = app.call(Method::GET, "/api/v1/hw/npu", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let off = serde_json::json!({ "enabled": false });
    let res = app.call(Method::PUT, "/api/v1/hw/npu", Some(&admin), Some(off)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["enabled"], false);
    assert_eq!(res.body["detectionLoaded"], false);
    assert_eq!(res.body["descriptionLoaded"], false);
    let on = serde_json::json!({ "enabled": true });
    let res = app.call(Method::PUT, "/api/v1/hw/npu", Some(&admin), Some(on)).await;
    assert_eq!(res.body["enabled"], true);
    let res = app.call(Method::GET, "/api/v1/hw/npu", Some(&admin), None).await;
    assert_eq!(res.body["enabled"], true);
}

/// Hailo-Ollama is gone: an assistant that used the one MBL started moves to the NPU, once, and
/// other servers on that address are left alone.
#[tokio::test]
async fn an_assistant_on_mbls_own_hailo_ollama_moves_to_the_npu() {
    let (_app, db, services) = TestApp::new_with_services().await;
    let settings = mbl_db::repo::settings::SettingsRepo::new(db.clone());
    let provider = || async { settings.get("assistant_provider").await.unwrap().unwrap() };
    let choose = |url: String, model: &'static str| {
        let settings = settings.clone();
        async move {
            settings
                .set_many(&[
                    ("assistant_provider", "openai_compatible"),
                    ("assistant_base_url", &url),
                    ("assistant_model", model),
                ])
                .await
                .unwrap();
        }
    };

    // An address where nothing answers.
    let closed = {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };

    // Never started from MBL: somebody's own server.
    choose(format!("{closed}/v1"), "qwen3:1.7b").await;
    settings.set("hailo_ollama_url", &closed).await.unwrap();
    assert!(!services.hailo_models.move_from_hailo_ollama().await.unwrap());
    assert_eq!(provider().await, "openai_compatible");

    // Started from MBL, but the assistant uses something else.
    settings.set("hailo_ollama_autostart", "true").await.unwrap();
    choose("http://localhost:11434/v1".into(), "llama3.2").await;
    assert!(!services.hailo_models.move_from_hailo_ollama().await.unwrap());
    assert_eq!(provider().await, "openai_compatible");

    // Started from MBL and used by the assistant: the same model, on the NPU.
    settings.set("hailo_ollama_autostart", "true").await.unwrap();
    settings.set("hailo_ollama_url", &closed).await.unwrap();
    choose(format!("{closed}/v1"), "qwen3:1.7b").await;
    assert!(services.hailo_models.move_from_hailo_ollama().await.unwrap());
    assert_eq!(provider().await, "npu");
    assert_eq!(settings.get("assistant_model").await.unwrap().as_deref(), Some("Qwen3 1.7B"));
    assert_eq!(settings.get("hailo_ollama_autostart").await.unwrap(), None);
    assert!(!services.hailo_models.move_from_hailo_ollama().await.unwrap(), "only once");

    // Something still answers there, so it is not the one MBL started.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let running = format!("http://{}", listener.local_addr().unwrap());
    let router = axum::Router::new()
        .route("/api/version", axum::routing::get(|| async { "{\"version\":\"0.5.1\"}" }));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    settings.set("hailo_ollama_autostart", "true").await.unwrap();
    settings.set("hailo_ollama_url", &running).await.unwrap();
    choose(format!("{running}/v1"), "qwen2.5:1.5b").await;
    assert!(!services.hailo_models.move_from_hailo_ollama().await.unwrap());
    assert_eq!(provider().await, "openai_compatible");
}
