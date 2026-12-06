//! Web push: a browser subscribes, a test notice and a movie-night invitation reach it
//! encrypted for that browser and signed with the server's key. A fake push service decrypts.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_lc_rs::agreement::{self, ECDH_P256, UnparsedPublicKey};
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, VerificationAlgorithm as _};
use aws_lc_rs::{aead, error::Unspecified, hkdf};
use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::routing::post;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{TestApp, seed_playback_fixtures};
use mbl_db::repo::settings::SettingsRepo;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Default)]
struct Received(Arc<Mutex<Vec<(String, HeaderMap, Bytes)>>>);

/// A push service on 127.0.0.1: `/ok/*` accepts, `/gone/*` answers 410 like a dropped browser.
async fn fake_push_service() -> (String, Received) {
    let received = Received::default();
    let store = received.clone();
    let app = axum::Router::new().route(
        "/{kind}/{id}",
        post(
            move |axum::extract::Path((kind, id)): axum::extract::Path<(String, String)>,
                  headers: HeaderMap,
                  body: Bytes| {
                let store = store.clone();
                async move {
                    store.0.lock().unwrap().push((id, headers, body));
                    if kind == "gone" { StatusCode::GONE } else { StatusCode::CREATED }
                }
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, received)
}

struct Browser {
    key: agreement::PrivateKey,
    auth: [u8; 16],
    endpoint: String,
}

impl Browser {
    fn new(endpoint: String) -> Self {
        Self { key: agreement::PrivateKey::generate(&ECDH_P256).unwrap(), auth: [9; 16], endpoint }
    }

    fn subscription(&self) -> Value {
        json!({
            "endpoint": self.endpoint,
            "keys": {
                "p256dh": URL_SAFE_NO_PAD.encode(self.key.compute_public_key().unwrap().as_ref()),
                "auth": URL_SAFE_NO_PAD.encode(self.auth),
            },
            "device": "Firefox on Linux",
        })
    }

    /// Decrypt an `aes128gcm` body as the browser would (RFC 8291).
    fn open(&self, body: &[u8]) -> Value {
        struct Len(usize);
        impl hkdf::KeyType for Len {
            fn len(&self) -> usize {
                self.0
            }
        }
        let expand = |salt: &[u8], ikm: &[u8], info: &[&[u8]], len: usize| {
            let mut out = vec![0; len];
            hkdf::Salt::new(hkdf::HKDF_SHA256, salt)
                .extract(ikm)
                .expand(info, Len(len))
                .unwrap()
                .fill(&mut out)
                .unwrap();
            out
        };
        let salt = &body[..16];
        assert_eq!(u32::from_be_bytes(body[16..20].try_into().unwrap()), 4096);
        let id_len = body[20] as usize;
        let server_public = &body[21..21 + id_len];
        let secret = agreement::agree(
            &self.key,
            UnparsedPublicKey::new(&ECDH_P256, server_public),
            Unspecified,
            |s| Ok(s.to_vec()),
        )
        .unwrap();
        let mine = self.key.compute_public_key().unwrap();
        let ikm =
            expand(&self.auth, &secret, &[b"WebPush: info\0", mine.as_ref(), server_public], 32);
        let cek = expand(salt, &ikm, &[b"Content-Encoding: aes128gcm\0"], 16);
        let nonce = expand(salt, &ikm, &[b"Content-Encoding: nonce\0"], 12);
        let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).unwrap());
        let mut record = body[21 + id_len..].to_vec();
        let plain = key
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(&nonce).unwrap(),
                aead::Aad::empty(),
                &mut record,
            )
            .unwrap();
        assert_eq!(plain.last(), Some(&2), "single last record");
        serde_json::from_slice(&plain[..plain.len() - 1]).unwrap()
    }
}

/// Checks the VAPID header against the server's public key and the push service's origin.
fn check_vapid(headers: &HeaderMap, public_key: &str, origin: &str) {
    assert_eq!(headers["content-encoding"], "aes128gcm");
    assert_eq!(headers["ttl"], "43200");
    let auth = headers["authorization"].to_str().unwrap();
    let rest = auth.strip_prefix("vapid t=").unwrap();
    let (token, key) = rest.split_once(", k=").unwrap();
    assert_eq!(key, public_key);
    let (input, signature) = token.rsplit_once('.').unwrap();
    ECDSA_P256_SHA256_FIXED
        .verify_sig(
            &URL_SAFE_NO_PAD.decode(public_key).unwrap(),
            input.as_bytes(),
            &URL_SAFE_NO_PAD.decode(signature).unwrap(),
        )
        .unwrap();
    let claims: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(input.split('.').nth(1).unwrap()).unwrap())
            .unwrap();
    assert_eq!(claims["aud"], origin);
    assert!(claims["exp"].as_i64().unwrap() > mbl_core::time::now_ms() / 1000);
}

async fn wait_for(received: &Received, n: usize) -> Vec<(String, HeaderMap, Bytes)> {
    for _ in 0..100 {
        let got = received.0.lock().unwrap().clone();
        if got.len() >= n {
            return got;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("only {} of {n} notices arrived", received.0.lock().unwrap().len());
}

#[tokio::test]
async fn notices_reach_subscribed_browsers_encrypted_and_signed() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;

    // Only the browsers' own push services are accepted.
    let foreign = Browser::new("https://push.example.com/abc".into());
    let res = app
        .call(Method::POST, "/api/v1/push/subscriptions", Some(&anna), Some(foreign.subscription()))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    let res = app.call(Method::GET, "/api/v1/push", None, None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);

    let (base, received) = fake_push_service().await;
    let origin = base.trim_end_matches('/').to_owned();
    SettingsRepo::new(db.clone()).set("webpush_test_endpoint", &base).await.unwrap();

    // Bad keys are refused.
    let phone = Browser::new(format!("{base}ok/anna-phone"));
    let mut bad = phone.subscription();
    bad["keys"]["auth"] = json!("AAAA");
    let res = app.call(Method::POST, "/api/v1/push/subscriptions", Some(&anna), Some(bad)).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    // No device yet: the test notice says so.
    let res = app.call(Method::POST, "/api/v1/push/test", Some(&anna), None).await;
    assert_eq!(res.status, StatusCode::CONFLICT);

    let res = app
        .call(Method::POST, "/api/v1/push/subscriptions", Some(&anna), Some(phone.subscription()))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);
    let dropped = Browser::new(format!("{base}gone/anna-old"));
    let res = app
        .call(Method::POST, "/api/v1/push/subscriptions", Some(&anna), Some(dropped.subscription()))
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);

    let status = app.call(Method::GET, "/api/v1/push", Some(&anna), None).await;
    let public_key = status.body["publicKey"].as_str().unwrap().to_owned();
    assert_eq!(URL_SAFE_NO_PAD.decode(&public_key).unwrap().len(), 65);
    assert_eq!(status.body["devices"].as_array().unwrap().len(), 2);
    assert_eq!(status.body["devices"][0]["device"], "Firefox on Linux");
    // The server's key stays the same.
    let again = app.call(Method::GET, "/api/v1/push", Some(&admin), None).await;
    assert_eq!(again.body["publicKey"], public_key.as_str());
    assert!(again.body["devices"].as_array().unwrap().is_empty());

    let res = app.call(Method::POST, "/api/v1/push/test", Some(&anna), None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["sent"], 1);
    assert_eq!(res.body["failed"], 1);
    let got = wait_for(&received, 2).await;
    let (_, headers, body) = got.iter().find(|(id, ..)| id == "anna-phone").unwrap();
    check_vapid(headers, &public_key, &origin);
    let notice = phone.open(body);
    assert_eq!(notice["title"], "MBL");
    assert_eq!(notice["url"], "/account");

    // The push service said the old browser is gone: it was dropped.
    let status = app.call(Method::GET, "/api/v1/push", Some(&anna), None).await;
    let devices = status.body["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0]["endpoint"], phone.endpoint.as_str());

    // A planned movie night tells the invited (not the host) on their devices.
    let stop = CancellationToken::new();
    tokio::spawn(mbl_server::push_notices::run(services.clone(), stop.clone()));
    let admin_phone = Browser::new(format!("{base}ok/admin-phone"));
    let res = app
        .call(
            Method::POST,
            "/api/v1/push/subscriptions",
            Some(&admin),
            Some(admin_phone.subscription()),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;
    let library: i64 = sqlx::query_scalar("SELECT library_id FROM media_items WHERE id = ?")
        .bind(seeded.movie_id)
        .fetch_one(&db.read)
        .await
        .unwrap();
    let users = app.call(Method::GET, "/api/v1/users", Some(&admin), None).await;
    let anna_id = users.body.as_array().unwrap().iter().find(|u| u["username"] == "anna").unwrap()
        ["id"]
        .as_i64()
        .unwrap();
    let soon = mbl_core::time::now_ms() + 3_600_000;
    let filter = json!({ "libraryId": library }).to_string();
    let res = app
        .call(
            Method::POST,
            "/api/v1/matchmaker/sessions",
            Some(&admin),
            Some(json!({ "filterConfig": filter, "startsAt": soon, "inviteUserIds": [anna_id] })),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
    let session = res.body["id"].as_str().unwrap().to_owned();
    let got = wait_for(&received, 3).await;
    let (id, _, body) = &got[2];
    assert_eq!(id, "anna-phone");
    let notice = phone.open(body);
    assert_eq!(notice["title"], "Movie night");
    assert_eq!(notice["url"], format!("/matchmaker/{session}"));
    assert_eq!(notice["tag"], session.as_str());
    assert_eq!(notice["at"], soon);
    assert!(notice["body"].as_str().unwrap().contains("{time}"), "{notice}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        received.0.lock().unwrap().iter().all(|(id, ..)| id != "admin-phone"),
        "the host is not told about their own movie night"
    );

    // Turning notices off on a browser stops them there.
    let res = app
        .call(
            Method::DELETE,
            "/api/v1/push/subscriptions",
            Some(&anna),
            Some(json!({ "endpoint": phone.endpoint })),
        )
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = app.call(Method::POST, "/api/v1/push/test", Some(&anna), None).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    stop.cancel();
}
