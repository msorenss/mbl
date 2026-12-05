//! Email: SMTP settings, confirming one's address, sign-in codes by email, a forgotten
//! password by email, and the Quick-Connect QR code. A tiny fake SMTP server catches mail.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

type Inbox = Arc<Mutex<Vec<String>>>;

/// Accepts SMTP connections and keeps each message's text (recipient line first).
async fn fake_smtp() -> (u16, Inbox) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let inbox: Inbox = Arc::default();
    let store = inbox.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { return };
            let store = store.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                write.write_all(b"220 fake ESMTP\r\n").await.unwrap();
                let mut rcpt = String::new();
                while let Ok(Some(line)) = lines.next_line().await {
                    let upper = line.to_ascii_uppercase();
                    if upper.starts_with("DATA") {
                        write.write_all(b"354 go ahead\r\n").await.unwrap();
                        let mut message = format!("{rcpt}\n");
                        while let Ok(Some(data)) = lines.next_line().await {
                            if data == "." {
                                break;
                            }
                            message.push_str(&data);
                            message.push('\n');
                        }
                        store.lock().unwrap().push(message);
                        write.write_all(b"250 queued\r\n").await.unwrap();
                    } else if upper.starts_with("QUIT") {
                        write.write_all(b"221 bye\r\n").await.unwrap();
                        return;
                    } else {
                        if upper.starts_with("RCPT") {
                            rcpt = line.clone();
                        }
                        write.write_all(b"250 ok\r\n").await.unwrap();
                    }
                }
            });
        }
    });
    (port, inbox)
}

/// Waits for message number `n` (1-based) and returns it with quoted-printable breaks undone.
async fn nth_message(inbox: &Inbox, n: usize) -> String {
    for _ in 0..100 {
        if let Some(message) = inbox.lock().unwrap().get(n - 1) {
            return message.replace("=\n", "").replace("=3D", "=");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("message {n} never arrived");
}

fn code_in(message: &str) -> String {
    message
        .lines()
        .map(str::trim)
        .find(|line| line.len() == 6 && line.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or_else(|| panic!("no code in {message}"))
        .to_owned()
}

async fn login(
    app: &TestApp,
    user: &str,
    password: &str,
    code: Option<&str>,
) -> (StatusCode, String, Value) {
    let res = app
        .call(
            Method::POST,
            "/api/v1/auth/login",
            None,
            Some(json!({ "username": user, "password": password, "totpCode": code })),
        )
        .await;
    let reason = res
        .headers
        .get("x-mbl-login-reason")
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    (res.status, reason, res.body)
}

#[tokio::test]
async fn email_confirms_addresses_sends_sign_in_codes_and_reset_links() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let (port, inbox) = fake_smtp().await;

    // Nothing works before an admin sets up a mail server; viewers cannot see the settings.
    let res = app.call(Method::GET, "/api/v1/system/email", Some(&admin), None).await;
    assert_eq!(res.body["configured"], false, "{}", res.body);
    let res = app.call(Method::GET, "/api/v1/system/email", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app
        .call(
            Method::PUT,
            "/api/v1/users/me/email",
            Some(&viewer),
            Some(json!({"email": "anna@example.se"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE, "{}", res.body);
    let res = app
        .call(Method::POST, "/api/v1/auth/forgot-password", None, Some(json!({"login": "viewer"})))
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);

    // Settings: a bad sender is refused; the password is never returned.
    let settings = |from: &str| {
        json!({"host": "127.0.0.1", "port": port, "security": "none", "username": "",
               "password": "secret-smtp-pass", "from": from, "fromName": "Home MBL"})
    };
    let res =
        app.call(Method::PUT, "/api/v1/system/email", Some(&admin), Some(settings("nope"))).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = app
        .call(Method::PUT, "/api/v1/system/email", Some(&admin), Some(settings("mbl@example.se")))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["configured"], true);
    assert!(!res.body.to_string().contains("secret-smtp-pass"));
    let res = app
        .call(
            Method::POST,
            "/api/v1/system/email/test",
            Some(&admin),
            Some(json!({"to": "admin@example.se"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let test = nth_message(&inbox, 1).await;
    assert!(test.contains("admin@example.se") && test.contains("MBL test message"), "{test}");
    assert!(test.contains("Home MBL"), "{test}");

    // Confirming an address: a wrong code is refused, the emailed one works.
    let res = app
        .call(
            Method::PUT,
            "/api/v1/users/me/email",
            Some(&viewer),
            Some(json!({"email": "anna@example.se"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(
        (res.body["verified"].clone(), res.body["available"].clone()),
        (json!(false), json!(true))
    );
    let code = code_in(&nth_message(&inbox, 2).await);
    let res = app.call(Method::POST, "/api/v1/users/me/email/resend", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "a new code waits half a minute");
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let verify = |c: &str| json!({ "code": c });
    let res = app
        .call(Method::POST, "/api/v1/users/me/email/verify", Some(&viewer), Some(verify(wrong)))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = app
        .call(Method::POST, "/api/v1/users/me/email/verify", Some(&viewer), Some(verify(&code)))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["verified"], true);

    // Another account cannot take the same address.
    let res = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(&admin),
            Some(json!({"username": "other", "password": "other-password"})),
        )
        .await;
    let other_id = res.body["id"].as_i64().unwrap();
    let res = app
        .call(
            Method::PUT,
            &format!("/api/v1/users/{other_id}/email"),
            Some(&admin),
            Some(json!({"email": "ANNA@example.se"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.body);
    let res = app
        .call(
            Method::PUT,
            &format!("/api/v1/users/{other_id}/email"),
            Some(&admin),
            Some(json!({"email": "other@example.se"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let list = app.call(Method::GET, "/api/v1/users", Some(&admin), None).await;
    let row = list.body.as_array().unwrap().iter().find(|u| u["id"] == other_id).unwrap().clone();
    assert_eq!(
        (row["email"].clone(), row["emailVerified"].clone()),
        (json!("other@example.se"), json!(true))
    );

    // Sign-in codes by email need the password to turn on.
    let two_factor = |password: &str| json!({ "enabled": true, "password": password });
    let res = app
        .call(
            Method::PUT,
            "/api/v1/users/me/email/two-factor",
            Some(&viewer),
            Some(two_factor("wrong")),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = app
        .call(
            Method::PUT,
            "/api/v1/users/me/email/two-factor",
            Some(&viewer),
            Some(two_factor("viewer-password")),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["twoFactor"], true);

    // Signing in sends a code once; asking again at once sends nothing new. (Login allows five
    // attempts a minute per account, so this test signs in only five times.)
    let (status, reason, _) = login(&app, "viewer", "viewer-password", None).await;
    assert_eq!((status, reason.as_str()), (StatusCode::UNAUTHORIZED, "email_code_sent"));
    let message = nth_message(&inbox, 3).await;
    assert!(message.contains("anna@example.se") && message.contains("sign-in code"), "{message}");
    let code = code_in(&message);
    let (status, reason, _) = login(&app, "viewer", "viewer-password", None).await;
    assert_eq!((status, reason.as_str()), (StatusCode::UNAUTHORIZED, "email_code_sent"));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(inbox.lock().unwrap().len(), 3);
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let (status, reason, _) = login(&app, "viewer", "viewer-password", Some(wrong)).await;
    assert_eq!((status, reason.as_str()), (StatusCode::UNAUTHORIZED, "email_code_invalid"));
    let (status, _, body) = login(&app, "viewer", "viewer-password", Some(&code)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// Sets up the fake mail server as MBL's SMTP server.
async fn configure_email(app: &TestApp, admin: &str) -> Inbox {
    let (port, inbox) = fake_smtp().await;
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/email",
            Some(admin),
            Some(json!({"host": "127.0.0.1", "port": port, "security": "none", "from": "mbl@example.se"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    inbox
}

#[tokio::test]
async fn a_forgotten_password_is_reset_by_email() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let inbox = configure_email(&app, &admin).await;
    let viewer_id = row_id(&app, &admin, "viewer").await;
    let res = app
        .call(
            Method::PUT,
            &format!("/api/v1/users/{viewer_id}/email"),
            Some(&admin),
            Some(json!({"email": "anna@example.se"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let res = app
        .call(
            Method::PUT,
            "/api/v1/users/me/email/two-factor",
            Some(&viewer),
            Some(json!({"enabled": true, "password": "viewer-password"})),
        )
        .await;
    assert_eq!(res.body["twoFactor"], true, "{}", res.body);

    // Forgot password: unknown accounts get the same answer and no mail; the link works once.
    let res = app
        .call(Method::POST, "/api/v1/auth/forgot-password", None, Some(json!({"login": "nobody"})))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED);
    let res = app
        .call(
            Method::POST,
            "/api/v1/auth/forgot-password",
            None,
            Some(json!({"login": "Anna@Example.se"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED);
    let message = nth_message(&inbox, 1).await;
    assert!(message.contains("anna@example.se"), "{message}");
    let link_code: String = message
        .split("/reset/")
        .nth(1)
        .unwrap()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let res = app
        .call(Method::POST, "/api/v1/auth/forgot-password", None, Some(json!({"login": "viewer"})))
        .await;
    assert_eq!(res.status, StatusCode::ACCEPTED);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(inbox.lock().unwrap().len(), 1, "a second link waits two minutes");
    let reset = format!("/api/v1/auth/password-reset/{link_code}");
    let res = app.call(Method::GET, &reset, None, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let res =
        app.call(Method::POST, &reset, None, Some(json!({"password": "brand-new-pass-9"}))).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let res = app.call(Method::GET, &reset, None, None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // An admin turning off someone's 2FA also turns off codes by email.
    let viewer_id = row_id(&app, &admin, "viewer").await;
    let res = app
        .call(Method::POST, &format!("/api/v1/users/{viewer_id}/totp/disable"), Some(&admin), None)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let (status, _, body) = login(&app, "viewer", "brand-new-pass-9", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

async fn row_id(app: &TestApp, admin: &str, username: &str) -> i64 {
    let list = app.call(Method::GET, "/api/v1/users", Some(admin), None).await;
    list.body.as_array().unwrap().iter().find(|u| u["username"] == username).unwrap()["id"]
        .as_i64()
        .unwrap()
}

#[tokio::test]
async fn a_waiting_quick_connect_code_has_a_qr_code() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let res = app
        .call(
            Method::POST,
            "/api/v1/auth/quick-connect",
            None,
            Some(json!({"deviceName": "Living room"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let code = res.body["code"].as_str().unwrap().to_owned();
    let res = app
        .call(Method::GET, &format!("/api/v1/auth/quick-connect/qr?code={code}"), None, None)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.headers["content-type"], "image/svg+xml");
    for bad in ["000000", "abc", "1234567"] {
        let res = app
            .call(Method::GET, &format!("/api/v1/auth/quick-connect/qr?code={bad}"), None, None)
            .await;
        if bad != code {
            assert_eq!(res.status, StatusCode::NOT_FOUND, "{bad}");
        }
    }
    // Approved codes no longer have one.
    let res = app
        .call(
            Method::POST,
            "/api/v1/auth/quick-connect/authorize",
            Some(&admin),
            Some(json!({"code": code})),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let res = app
        .call(Method::GET, &format!("/api/v1/auth/quick-connect/qr?code={code}"), None, None)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    // Any short text, for a signed-in person only.
    let res =
        app.call(Method::POST, "/api/v1/qr", None, Some(json!({"text": "otpauth://totp/x"}))).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    let res = app
        .call(Method::POST, "/api/v1/qr", Some(&admin), Some(json!({"text": "otpauth://totp/x"})))
        .await;
    assert_eq!(res.status, StatusCode::OK);
}
