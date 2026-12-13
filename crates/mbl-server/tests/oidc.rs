//! Single sign-on with a stand-in OpenID Connect provider that signs real ES256 ID tokens.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::{Arc, Mutex};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use axum::body::Body;
use axum::extract::{Form, State};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use common::{Res, TestApp};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

struct Idp {
    key: EcdsaKeyPair,
    issuer: String,
    /// What the next token answer says: claims for the ID token, then for userinfo.
    id_claims: Value,
    userinfo: Value,
    /// From the authorization request.
    nonce: String,
    challenge: String,
    token_calls: usize,
}

type Shared = Arc<Mutex<Idp>>;

fn sign(key: &EcdsaKeyPair, claims: &Value) -> String {
    let header = json!({ "alg": "ES256", "typ": "JWT", "kid": "k1" });
    let message = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header.to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    let sig = key.sign(&SystemRandom::new(), message.as_bytes()).unwrap();
    format!("{message}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref()))
}

async fn discovery(State(idp): State<Shared>) -> Json<Value> {
    let issuer = idp.lock().unwrap().issuer.clone();
    Json(json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/authorize"),
        "token_endpoint": format!("{issuer}/token"),
        "userinfo_endpoint": format!("{issuer}/userinfo"),
        "jwks_uri": format!("{issuer}/jwks"),
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["client_secret_basic"],
        "id_token_signing_alg_values_supported": ["ES256"],
    }))
}

async fn jwks(State(idp): State<Shared>) -> Json<Value> {
    let point = idp.lock().unwrap().key.public_key().as_ref().to_vec();
    Json(json!({ "keys": [{
        "kty": "EC", "crv": "P-256", "use": "sig", "alg": "ES256", "kid": "k1",
        "x": URL_SAFE_NO_PAD.encode(&point[1..33]), "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
    }]}))
}

async fn token(
    State(idp): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<std::collections::HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let mut idp = idp.lock().unwrap();
    idp.token_calls += 1;
    let basic = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("");
    if basic != format!("Basic {}", STANDARD.encode("mbl:s3cret%21")) {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "invalid_client" })));
    }
    let verifier = form.get("code_verifier").cloned().unwrap_or_default();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    if form.get("code").map(String::as_str) != Some("good-code")
        || challenge != idp.challenge
        || form.get("redirect_uri").map(String::as_str)
            != Some("http://mbl.test/api/v1/auth/oidc/callback")
    {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_grant" })));
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let mut claims = idp.id_claims.clone();
    claims["iss"] = json!(idp.issuer);
    claims["aud"] = json!("mbl");
    claims["iat"] = json!(now);
    claims["exp"] = json!(now + 300);
    if claims.get("nonce").is_none() {
        claims["nonce"] = json!(idp.nonce);
    }
    let id_token = sign(&idp.key, &claims);
    (
        StatusCode::OK,
        Json(json!({ "id_token": id_token, "access_token": "at-1", "token_type": "Bearer" })),
    )
}

async fn userinfo(State(idp): State<Shared>, headers: HeaderMap) -> (StatusCode, Json<Value>) {
    if headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) != Some("Bearer at-1") {
        return (StatusCode::UNAUTHORIZED, Json(json!({})));
    }
    (StatusCode::OK, Json(idp.lock().unwrap().userinfo.clone()))
}

async fn fake_provider() -> Shared {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://{}", listener.local_addr().unwrap());
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref()).unwrap();
    let idp = Arc::new(Mutex::new(Idp {
        key,
        issuer,
        id_claims: json!({}),
        userinfo: json!({}),
        nonce: String::new(),
        challenge: String::new(),
        token_calls: 0,
    }));
    let router = Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/jwks", get(jwks))
        .route("/token", post(token))
        .route("/userinfo", get(userinfo))
        .with_state(idp.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    idp
}

async fn send(
    app: &TestApp,
    method: Method,
    uri: &str,
    token: Option<&str>,
    cookie: Option<&str>,
    body: Option<Value>,
) -> Res {
    let mut req = Request::builder().method(method).uri(uri).header(header::HOST, "mbl.test");
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    let req = match body {
        Some(b) => {
            req.header(header::CONTENT_TYPE, "application/json").body(Body::from(b.to_string()))
        }
        None => req.body(Body::empty()),
    };
    app.send(req.unwrap()).await
}

/// Starts a sign-in, plays the provider's part, and returns the callback's redirect.
async fn sign_in(
    app: &TestApp,
    idp: &Shared,
    token: Option<&str>,
    link: bool,
    claims: Value,
    userinfo: Value,
) -> String {
    sign_in_with(app, idp, token, json!({ "next": "/item/3", "link": link }), claims, userinfo)
        .await
}

/// `sign_in` with any start request (for example an invitation).
async fn sign_in_with(
    app: &TestApp,
    idp: &Shared,
    token: Option<&str>,
    start: Value,
    claims: Value,
    userinfo: Value,
) -> String {
    let started =
        send(app, Method::POST, "/api/v1/auth/oidc/idp/start", token, None, Some(start)).await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.body);
    let cookie = started.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"), "{cookie}");
    let state_cookie = cookie.split(';').next().unwrap().to_owned();
    let url = reqwest::Url::parse(started.body["url"].as_str().unwrap()).unwrap();
    let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["client_id"], "mbl");
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["redirect_uri"], "http://mbl.test/api/v1/auth/oidc/callback");
    {
        let mut p = idp.lock().unwrap();
        p.nonce = q["nonce"].clone();
        p.challenge = q["code_challenge"].clone();
        p.id_claims = claims;
        p.userinfo = userinfo;
    }
    let back = send(
        app,
        Method::GET,
        &format!("/api/v1/auth/oidc/callback?code=good-code&state={}", q["state"]),
        None,
        Some(&state_cookie),
        None,
    )
    .await;
    assert_eq!(back.status, StatusCode::SEE_OTHER);
    back.headers[header::LOCATION].to_str().unwrap().to_owned()
}

#[tokio::test]
async fn sign_in_link_create_accounts_and_admin_groups() {
    let idp = fake_provider().await;
    let issuer = idp.lock().unwrap().issuer.clone();
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;

    // No providers yet: no buttons.
    let none = send(&app, Method::GET, "/api/v1/auth/oidc/providers", None, None, None).await;
    assert_eq!(none.body, json!([]));

    // The admin sets up the provider; the secret is never returned.
    let provider = json!({ "id": "idp", "name": "Home IdP", "issuer": issuer, "clientId": "mbl",
        "clientSecret": "s3cret!", "allowedGroups": ["mbl"] });
    let saved = send(
        &app,
        Method::PUT,
        "/api/v1/system/oidc",
        Some(&admin),
        None,
        Some(json!({ "providers": [provider] })),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["providers"][0]["clientSecret"], "<set>");
    assert_eq!(saved.body["redirectUri"], "http://mbl.test/api/v1/auth/oidc/callback");
    let viewer = send(&app, Method::GET, "/api/v1/system/oidc", Some(&anna), None, None).await;
    assert_eq!(viewer.status, StatusCode::FORBIDDEN);
    let tested = send(
        &app,
        Method::POST,
        "/api/v1/system/oidc/test",
        Some(&admin),
        None,
        Some(json!({ "issuer": issuer })),
    )
    .await;
    assert_eq!(tested.status, StatusCode::OK, "{}", tested.body);
    assert_eq!(tested.body["keys"], 1);
    assert_eq!(tested.body["pkce"], true);
    let buttons = send(&app, Method::GET, "/api/v1/auth/oidc/providers", None, None, None).await;
    assert_eq!(buttons.body, json!([{ "id": "idp", "name": "Home IdP" }]));

    let member = json!({ "sub": "u1", "groups": ["mbl"] });
    let mail = json!({ "sub": "u1", "email": "anna@example.com", "email_verified": true });

    // Nobody is linked to u1 yet, and new accounts are off.
    let location = sign_in(&app, &idp, None, false, member.clone(), mail.clone()).await;
    assert_eq!(location, "/login?sso_error=no_account");

    // Anna links her account while signed in.
    let location = sign_in(&app, &idp, Some(&anna), true, member.clone(), mail.clone()).await;
    assert_eq!(location, "/account?section=security&sso=linked");
    let linked = send(&app, Method::GET, "/api/v1/users/me/oidc", Some(&anna), None, None).await;
    assert_eq!(linked.body[0]["providerName"], "Home IdP");
    assert_eq!(linked.body[0]["email"], "anna@example.com");

    // Now she signs in with it; the one-time code works once.
    let location = sign_in(&app, &idp, None, false, member.clone(), mail.clone()).await;
    let code = location.strip_prefix("/sso#code=").unwrap().split('&').next().unwrap().to_owned();
    assert!(location.ends_with("&next=/item/3"), "{location}");
    let redeemed = send(
        &app,
        Method::POST,
        "/api/v1/auth/oidc/redeem",
        None,
        None,
        Some(json!({ "code": code })),
    )
    .await;
    assert_eq!(redeemed.status, StatusCode::OK);
    assert!(redeemed.headers[header::SET_COOKIE].to_str().unwrap().starts_with("mbl_session="));
    let token = redeemed.body["token"].as_str().unwrap().to_owned();
    let me = send(&app, Method::GET, "/api/v1/auth/me", Some(&token), None, None).await;
    assert_eq!(me.body["username"], "anna");
    let again = send(
        &app,
        Method::POST,
        "/api/v1/auth/oidc/redeem",
        None,
        None,
        Some(json!({ "code": code })),
    )
    .await;
    assert_eq!(again.status, StatusCode::UNAUTHORIZED);

    // Not in an allowed group: refused.
    let location = sign_in(
        &app,
        &idp,
        None,
        false,
        json!({ "sub": "u1", "groups": ["other"] }),
        json!({ "sub": "u1" }),
    )
    .await;
    assert_eq!(location, "/login?sso_error=not_allowed");

    // A token whose nonce belongs to another sign-in is refused.
    let location = sign_in(
        &app,
        &idp,
        None,
        false,
        json!({ "sub": "u1", "groups": ["mbl"], "nonce": "stolen" }),
        json!({}),
    )
    .await;
    assert_eq!(location, "/login?sso_error=token");

    // The callback must come back to the browser that started it, and only once.
    let started =
        send(&app, Method::POST, "/api/v1/auth/oidc/idp/start", None, None, Some(json!({}))).await;
    let url = reqwest::Url::parse(started.body["url"].as_str().unwrap()).unwrap();
    let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1.into_owned();
    let other = send(
        &app,
        Method::GET,
        &format!("/api/v1/auth/oidc/callback?code=good-code&state={state}"),
        None,
        Some("mbl_oidc=someone-else"),
        None,
    )
    .await;
    assert_eq!(other.headers[header::LOCATION], "/login?sso_error=browser");
    let replay = send(
        &app,
        Method::GET,
        &format!("/api/v1/auth/oidc/callback?code=good-code&state={state}"),
        None,
        Some(&format!("mbl_oidc={state}")),
        None,
    )
    .await;
    assert_eq!(replay.headers[header::LOCATION], "/login?sso_error=expired");
    let denied =
        send(&app, Method::POST, "/api/v1/auth/oidc/idp/start", None, None, Some(json!({}))).await;
    let url = reqwest::Url::parse(denied.body["url"].as_str().unwrap()).unwrap();
    let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1.into_owned();
    let cancelled = send(
        &app,
        Method::GET,
        &format!("/api/v1/auth/oidc/callback?error=access_denied&state={state}"),
        None,
        Some(&format!("mbl_oidc={state}")),
        None,
    )
    .await;
    assert_eq!(cancelled.headers[header::LOCATION], "/login?sso_error=denied");

    // Accounts made at first sign-in, with administrators from a group.
    let mut auto = provider_with(
        &issuer,
        json!({ "autoCreate": true, "adminGroups": ["mbl-admins"], "allowedGroups": [] }),
    );
    auto["clientSecret"] = json!("<set>");
    let saved = send(
        &app,
        Method::PUT,
        "/api/v1/system/oidc",
        Some(&admin),
        None,
        Some(json!({ "providers": [auto] })),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["providers"][0]["linkedAccounts"], 1);
    let location = sign_in(
        &app,
        &idp,
        None,
        false,
        json!({ "sub": "u2", "preferred_username": "bert", "name": "Bert B" }),
        json!({ "sub": "u2", "groups": ["mbl-admins"] }),
    )
    .await;
    let code = location.strip_prefix("/sso#code=").unwrap().split('&').next().unwrap().to_owned();
    let redeemed = send(
        &app,
        Method::POST,
        "/api/v1/auth/oidc/redeem",
        None,
        None,
        Some(json!({ "code": code })),
    )
    .await;
    let bert = redeemed.body["token"].as_str().unwrap().to_owned();
    let me = send(&app, Method::GET, "/api/v1/auth/me", Some(&bert), None, None).await;
    assert_eq!(me.body["username"], "bert");
    assert_eq!(me.body["displayName"], "Bert B");
    assert_eq!(me.body["isAdmin"], true);
    // Out of the admin group: no longer an administrator at the next sign-in.
    let location = sign_in(
        &app,
        &idp,
        None,
        false,
        json!({ "sub": "u2" }),
        json!({ "sub": "u2", "groups": [] }),
    )
    .await;
    assert!(location.starts_with("/sso#code="));
    let me = send(&app, Method::GET, "/api/v1/auth/me", Some(&bert), None, None).await;
    assert_eq!(me.body["isAdmin"], false);

    // Removing the provider removes its links.
    let cleared = send(
        &app,
        Method::PUT,
        "/api/v1/system/oidc",
        Some(&admin),
        None,
        Some(json!({ "providers": [] })),
    )
    .await;
    assert_eq!(cleared.status, StatusCode::OK);
    let linked = send(&app, Method::GET, "/api/v1/users/me/oidc", Some(&anna), None, None).await;
    assert_eq!(linked.body, json!([]));
    assert!(idp.lock().unwrap().token_calls >= 6);
}

fn provider_with(issuer: &str, extra: Value) -> Value {
    let mut p = json!({ "id": "idp", "name": "Home IdP", "issuer": issuer, "clientId": "mbl" });
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}

#[tokio::test]
async fn an_invitation_makes_the_account_when_new_accounts_are_off() {
    let idp = fake_provider().await;
    let issuer = idp.lock().unwrap().issuer.clone();
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let provider =
        provider_with(&issuer, json!({ "clientSecret": "s3cret!", "allowedGroups": ["mbl"] }));
    let saved = send(
        &app,
        Method::PUT,
        "/api/v1/system/oidc",
        Some(&admin),
        None,
        Some(json!({ "providers": [provider] })),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let invite = send(
        &app,
        Method::POST,
        "/api/v1/invites",
        Some(&admin),
        None,
        Some(json!({ "contentRatingCeiling": "PG-13", "libraryIds": [], "ttlHours": 24 })),
    )
    .await;
    assert_eq!(invite.status, StatusCode::CREATED, "{}", invite.body);
    let code = invite.body["code"].as_str().unwrap().to_owned();

    // Not in an allowed group: back to the invitation, which is still unused.
    let location = sign_in_with(
        &app,
        &idp,
        None,
        json!({ "invite": code }),
        json!({ "sub": "g1", "email": "gus@example.com", "groups": [] }),
        json!({ "sub": "g1" }),
    )
    .await;
    assert_eq!(location, format!("/invite/{code}?sso_error=not_allowed"));
    let open =
        send(&app, Method::GET, &format!("/api/v1/invites/inspect/{code}"), None, None, None).await;
    assert_eq!(open.status, StatusCode::OK);

    // In the group: the account is made from the invitation and the invitation is used up.
    let location = sign_in_with(
        &app,
        &idp,
        None,
        json!({ "invite": code, "next": "/" }),
        json!({ "sub": "g1", "preferred_username": "gus", "groups": ["mbl"] }),
        json!({ "sub": "g1" }),
    )
    .await;
    let one_time =
        location.strip_prefix("/sso#code=").unwrap().split('&').next().unwrap().to_owned();
    let redeemed = send(
        &app,
        Method::POST,
        "/api/v1/auth/oidc/redeem",
        None,
        None,
        Some(json!({ "code": one_time })),
    )
    .await;
    let gus = redeemed.body["token"].as_str().unwrap().to_owned();
    let me = send(&app, Method::GET, "/api/v1/auth/me", Some(&gus), None, None).await;
    assert_eq!(me.body["username"], "gus");
    assert_eq!(me.body["isAdmin"], false);
    let used =
        send(&app, Method::GET, &format!("/api/v1/invites/inspect/{code}"), None, None, None).await;
    assert_eq!(used.status, StatusCode::NOT_FOUND);

    // A used invitation cannot start a sign-in; the linked account still signs in normally.
    let again = send(
        &app,
        Method::POST,
        "/api/v1/auth/oidc/idp/start",
        None,
        None,
        Some(json!({ "invite": code })),
    )
    .await;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", again.body);
    let location = sign_in(
        &app,
        &idp,
        None,
        false,
        json!({ "sub": "g1", "groups": ["mbl"] }),
        json!({ "sub": "g1" }),
    )
    .await;
    assert!(location.starts_with("/sso#code="), "{location}");
}
