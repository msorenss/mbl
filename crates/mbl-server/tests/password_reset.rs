//! Password resets by an admin, changing one's own password and turning off 2FA.
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

async fn login(app: &TestApp, user: &str, password: &str) -> (StatusCode, serde_json::Value) {
    let res = app.login(user, password).await;
    (res.status, res.body)
}

#[tokio::test]
async fn admins_reset_passwords_with_a_temporary_password_or_a_link() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let me = app.call(Method::GET, "/api/v1/auth/me", Some(&viewer), None).await;
    let id = me.body["id"].as_i64().unwrap();
    let reset = format!("/api/v1/users/{id}/password-reset");

    // Only admins; a viewer cannot reset anyone.
    let res = app.call(Method::POST, &reset, Some(&viewer), Some(json!({}))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    // A temporary password: the user is signed out and must choose a new one.
    let res = app
        .call(
            Method::POST,
            &reset,
            Some(&admin),
            Some(json!({"temporaryPassword": "temporary-pass-1"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let res = app.call(Method::GET, "/api/v1/auth/me", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED, "old sessions end");
    let (status, body) = login(&app, "viewer", "temporary-pass-1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"]["mustChangePassword"], true);
    let token = body["token"].as_str().unwrap().to_string();
    let list = app.call(Method::GET, "/api/v1/users", Some(&admin), None).await;
    let row = list.body.as_array().unwrap().iter().find(|u| u["id"] == id).unwrap().clone();
    assert_eq!(
        (row["mustChangePassword"].clone(), row["twoFactor"].clone()),
        (json!(true), json!(false))
    );

    // Changing it needs the current one and clears the flag; this device stays signed in.
    let res = app
        .call(
            Method::POST,
            "/api/v1/auth/password",
            Some(&token),
            Some(json!({"currentPassword": "wrong", "newPassword": "my-own-pass-2"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = app
        .call(
            Method::POST,
            "/api/v1/auth/password",
            Some(&token),
            Some(json!({"currentPassword": "temporary-pass-1", "newPassword": "my-own-pass-2"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let res = app.call(Method::GET, "/api/v1/auth/me", Some(&token), None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.body.get("mustChangePassword").is_none());

    // A one-time link: shown once, works once, signs the user out.
    let res = app.call(Method::POST, &reset, Some(&admin), Some(json!({}))).await;
    let code = res.body["code"].as_str().unwrap().to_string();
    assert!(res.body["expiresAt"].as_i64().unwrap() > mbl_core::time::now_ms());
    let link = format!("/api/v1/auth/password-reset/{code}");
    let res = app.call(Method::GET, &link, None, None).await;
    assert_eq!(res.body["username"], "viewer");
    let res = app.call(Method::POST, &link, None, Some(json!({"password": "short"}))).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "weak passwords are refused");
    let res =
        app.call(Method::POST, &link, None, Some(json!({"password": "from-the-link-3"}))).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    assert_eq!(
        app.call(Method::GET, "/api/v1/auth/me", Some(&token), None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(login(&app, "viewer", "from-the-link-3").await.0, StatusCode::OK);
    let res = app.call(Method::POST, &link, None, Some(json!({"password": "again-again-4"}))).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "a link works once");
    assert_eq!(
        app.call(Method::GET, "/api/v1/auth/password-reset/nonsense", None, None).await.status,
        StatusCode::NOT_FOUND
    );

    // Admins change their own password on the Account page, not through a reset.
    let admin_id = app.call(Method::GET, "/api/v1/auth/me", Some(&admin), None).await.body["id"]
        .as_i64()
        .unwrap();
    let res = app
        .call(
            Method::POST,
            &format!("/api/v1/users/{admin_id}/password-reset"),
            Some(&admin),
            Some(json!({})),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    // PATCH of one's own password needs the current one too.
    let (_, body) = login(&app, "viewer", "from-the-link-3").await;
    let token = body["token"].as_str().unwrap().to_string();
    let res = app
        .call(
            Method::PATCH,
            &format!("/api/v1/users/{id}"),
            Some(&token),
            Some(json!({"password": "patched-pass-5"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn turning_off_two_factor_needs_proof_or_an_admin() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let id = app.call(Method::GET, "/api/v1/auth/me", Some(&viewer), None).await.body["id"]
        .as_i64()
        .unwrap();
    let setup = app.call(Method::POST, "/api/v1/auth/totp/setup", Some(&viewer), None).await;
    assert_eq!(setup.status, StatusCode::OK, "{}", setup.body);
    let secret = setup.body["secret"].as_str().unwrap().to_string();
    let now = u64::try_from(mbl_core::time::now_ms() / 1000).unwrap();
    let code = mbl_auth::totp::compute_code(&secret, now).unwrap();
    let res = app
        .call(Method::POST, "/api/v1/auth/totp/verify", Some(&viewer), Some(json!({"pin": code})))
        .await;
    assert_eq!(res.body, json!(true));

    // No proof, or the wrong one, is refused.
    let disable = "/api/v1/auth/totp/disable";
    assert_eq!(
        app.call(Method::POST, disable, Some(&viewer), Some(json!({}))).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        app.call(Method::POST, disable, Some(&viewer), Some(json!({"password": "nope"})))
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        app.call(Method::POST, disable, Some(&viewer), Some(json!({"code": "000000"})))
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // An admin can turn it off for someone who lost their phone.
    let res = app
        .call(Method::POST, &format!("/api/v1/users/{id}/totp/disable"), Some(&viewer), None)
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app
        .call(Method::POST, &format!("/api/v1/users/{id}/totp/disable"), Some(&admin), None)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let list = app.call(Method::GET, "/api/v1/users", Some(&admin), None).await;
    let row = list.body.as_array().unwrap().iter().find(|u| u["id"] == id).unwrap().clone();
    assert_eq!(row["twoFactor"], false);

    // With the password as proof, users turn it off themselves.
    app.call(Method::POST, "/api/v1/auth/totp/setup", Some(&viewer), None).await;
    let res = app
        .call(Method::POST, disable, Some(&viewer), Some(json!({"password": "viewer-password"})))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
}

#[tokio::test]
async fn an_admin_signs_someone_else_out_everywhere() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let second = app.create_user(&admin, "second").await;
    let me = |token: String| {
        let app = &app;
        async move { app.call(Method::GET, "/api/v1/auth/me", Some(&token), None).await }
    };
    let id = me(viewer.clone()).await.body["id"].as_i64().unwrap();
    let admin_id = me(admin.clone()).await.body["id"].as_i64().unwrap();
    let path = format!("/api/v1/users/{id}/sign-out");

    let res = app.call(Method::POST, &path, Some(&second), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    assert_eq!(me(viewer.clone()).await.status, StatusCode::OK);

    let res = app.call(Method::POST, &path, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert!(res.body["sessionsEnded"].as_u64().unwrap() >= 1, "{}", res.body);
    assert_eq!(me(viewer).await.status, StatusCode::UNAUTHORIZED);
    // Nobody else is touched, and there is nothing left to end.
    assert_eq!(me(second).await.status, StatusCode::OK);
    let res = app.call(Method::POST, &path, Some(&admin), None).await;
    assert_eq!(res.body["sessionsEnded"], 0);

    // Not oneself, and not someone who does not exist.
    let own = format!("/api/v1/users/{admin_id}/sign-out");
    let res = app.call(Method::POST, &own, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(me(admin.clone()).await.status, StatusCode::OK);
    let res = app.call(Method::POST, "/api/v1/users/99999/sign-out", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_lost_key_is_explained_and_the_command_lets_the_only_admin_in() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let setup = app.call(Method::POST, "/api/v1/auth/totp/setup", Some(&admin), None).await;
    let secret = setup.body["secret"].as_str().unwrap().to_string();
    let code = || {
        let now = u64::try_from(mbl_core::time::now_ms() / 1000).unwrap();
        mbl_auth::totp::compute_code(&secret, now).unwrap()
    };
    let verify = json!({"pin": code()});
    let res = app.call(Method::POST, "/api/v1/auth/totp/verify", Some(&admin), Some(verify)).await;
    assert_eq!(res.body, json!(true));

    // The server starts again without its key.
    let data = app.dir.path().join("data");
    std::fs::remove_file(data.join(mbl_db::KEY_FILE)).unwrap();
    let mut config = mbl_server::Config::default();
    config.paths.data_dir = data.to_str().unwrap().to_owned();
    let server = mbl_server::build(config).await.unwrap();
    let again = TestApp { router: server.router, dir: app.dir };
    let sign_in =
        |password: &str| json!({"username": "admin", "password": password, "totpCode": code()});
    let login = "/api/v1/auth/login";
    let res = again.call(Method::POST, login, None, Some(sign_in("admin-password"))).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.body);
    assert_eq!(res.headers.get("x-mbl-login-reason").unwrap(), "totp_unreadable");
    // Only said once the password is right.
    let res = again.call(Method::POST, login, None, Some(sign_in("wrong-password"))).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    assert!(res.headers.get("x-mbl-login-reason").is_none());

    // The command works while the server runs.
    let folder = camino::Utf8PathBuf::from_path_buf(data).unwrap();
    let disable = |name: &'static str, data_dir: camino::Utf8PathBuf| {
        let overrides =
            mbl_server::CliOverrides { config_file: None, data_dir: Some(data_dir), port: None };
        std::thread::spawn(move || mbl_server::two_factor::disable(&overrides, name))
            .join()
            .unwrap()
    };
    assert!(disable("nobody", folder.clone()).is_err());
    assert!(disable("admin", folder.join("elsewhere")).is_err());
    assert!(!folder.join("elsewhere").exists());
    assert_eq!(disable("admin", folder).unwrap(), "Two-factor sign-in is off for admin.");
    assert_eq!(again.login("admin", "admin-password").await.status, StatusCode::OK);
}
