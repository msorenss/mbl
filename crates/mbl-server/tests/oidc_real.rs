//! Single sign-on with real OpenID Connect providers, in Docker containers that are removed
//! afterwards. Not part of an ordinary run, because it downloads their images:
//! `cargo test -p mbl-server --test oidc_real -- --ignored --test-threads=1`
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::process::Command;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::{Res, TestApp};
use serde_json::{Value, json};

const CALLBACK: &str = "http://mbl.test/api/v1/auth/oidc/callback";

/// A provider in a container; the container goes away with it.
struct Container(String);

impl Container {
    /// `args`: options and the image, then what comes after the image.
    fn start(name: &str, args: &[&str]) -> Self {
        let name = format!("{name}-{}", std::process::id());
        let out = Command::new("docker")
            .args(["run", "-d", "--rm", "--name", &name])
            .args(args)
            .output()
            .expect("docker is needed");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        Self(name)
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let log = Command::new("docker").args(["logs", "--tail", "30", &self.0]).output();
            if let Ok(log) = log {
                eprintln!("{}", String::from_utf8_lossy(&log.stdout));
                eprintln!("{}", String::from_utf8_lossy(&log.stderr));
            }
        }
        let _ = Command::new("docker").args(["rm", "-f", &self.0]).output();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap()
}

async fn wait_for(url: &str) {
    let http = http();
    for _ in 0..180 {
        if http.get(url).send().await.is_ok_and(|r| r.status().is_success()) {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    panic!("{url} did not answer");
}

async fn call(req: reqwest::RequestBuilder, body: Value) -> Value {
    let res = req.json(&body).send().await.unwrap();
    let (status, text) = (res.status(), res.text().await.unwrap());
    assert!(status.is_success(), "{status}: {text}");
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

/// A person's browser: keeps cookies and follows redirects until it is sent back to MBL.
#[derive(Default)]
struct Browser(BTreeMap<String, String>);

impl Browser {
    fn keep(&mut self, res: &reqwest::Response) {
        for cookie in res.headers().get_all("set-cookie") {
            let pair = cookie.to_str().unwrap().split(';').next().unwrap();
            let (name, value) = pair.split_once('=').unwrap();
            self.0.insert(name.trim().into(), value.into());
        }
    }

    fn cookies(&self) -> String {
        self.0.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ")
    }

    /// `Err` with the page when the provider shows one, `Ok` with MBL's callback address.
    async fn open(&mut self, url: &str, form: Option<&[(&str, &str)]>) -> Result<String, String> {
        let http = http();
        let mut at = reqwest::Url::parse(url).unwrap();
        let mut form = form;
        for _ in 0..10 {
            let req = match form.take() {
                Some(f) => {
                    let body = reqwest::Url::parse_with_params("http://x", f).unwrap();
                    http.post(at.clone())
                        .header("content-type", "application/x-www-form-urlencoded")
                        .body(body.query().unwrap_or_default().to_owned())
                }
                None => http.get(at.clone()),
            };
            let res = req.header("cookie", self.cookies()).send().await.unwrap();
            self.keep(&res);
            let Some(next) = res.headers().get("location") else {
                return Err(res.text().await.unwrap());
            };
            at = at.join(next.to_str().unwrap()).unwrap();
            if at.as_str().starts_with(CALLBACK) {
                return Ok(at.into());
            }
        }
        panic!("too many redirects, last to {at}");
    }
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

/// The provider's part of a test: signing people in on its pages.
trait Provider {
    async fn sign_in(&self, url: &str, username: &str) -> String;
}

/// From MBL's button to where MBL sends the browser in the end.
async fn whole_way(
    app: &TestApp,
    idp: &impl Provider,
    token: Option<&str>,
    username: &str,
) -> String {
    let start = json!({ "next": "/item/3", "link": token.is_some() });
    let started =
        send(app, Method::POST, "/api/v1/auth/oidc/real/start", token, None, Some(start)).await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.body);
    let cookie = started.headers[header::SET_COOKIE].to_str().unwrap();
    let cookie = cookie.split(';').next().unwrap().to_owned();
    let back = idp.sign_in(started.body["url"].as_str().unwrap(), username).await;
    let back = back.strip_prefix("http://mbl.test").unwrap().to_owned();
    let res = send(app, Method::GET, &back, None, Some(&cookie), None).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    res.headers[header::LOCATION].to_str().unwrap().to_owned()
}

/// Who MBL says is signed in, from the address of a sign-in that worked.
async fn me(app: &TestApp, location: &str) -> Value {
    let code = location.strip_prefix("/sso#code=").unwrap_or_else(|| panic!("{location}"));
    let code = code.strip_suffix("&next=/item/3").unwrap();
    let body = json!({ "code": code });
    let res = send(app, Method::POST, "/api/v1/auth/oidc/redeem", None, None, Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let token = res.body["token"].as_str().unwrap().to_owned();
    send(app, Method::GET, "/api/v1/auth/me", Some(&token), None, None).await.body
}

async fn save(app: &TestApp, admin: &str, provider: &Value) {
    let body = json!({ "providers": [provider] });
    let res = send(app, Method::PUT, "/api/v1/system/oidc", Some(admin), None, Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["redirectUri"], CALLBACK);
}

/// Anna is in `mbl`, Bert in `mbl` and `mbl-admins`, Cilla in neither.
async fn everything(idp: &impl Provider, mut provider: Value) {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    provider["id"] = json!("real");
    provider["name"] = json!("Real provider");
    provider["allowedGroups"] = json!(["mbl"]);
    provider["adminGroups"] = json!(["mbl-admins"]);
    save(&app, &admin, &provider).await;

    let test = json!({ "issuer": provider["issuer"] });
    let tested =
        send(&app, Method::POST, "/api/v1/system/oidc/test", Some(&admin), None, Some(test)).await;
    assert_eq!(tested.status, StatusCode::OK, "{}", tested.body);
    assert_eq!(tested.body["warnings"], json!([]));

    // Nobody is linked, and new accounts are off.
    assert_eq!(whole_way(&app, idp, None, "anna").await, "/login?sso_error=no_account");
    // Anna links her account, and signs in with it.
    let linked = whole_way(&app, idp, Some(&anna), "anna").await;
    assert_eq!(linked, "/account?section=security&sso=linked");
    let who = me(&app, &whole_way(&app, idp, None, "anna").await).await;
    assert_eq!((&who["username"], &who["isAdmin"]), (&json!("anna"), &json!(false)));
    let accounts = send(&app, Method::GET, "/api/v1/users/me/oidc", Some(&anna), None, None).await;
    assert_eq!(accounts.body[0]["email"], "anna@example.com");
    // Outside the allowed groups.
    assert_eq!(whole_way(&app, idp, None, "cilla").await, "/login?sso_error=not_allowed");

    // New accounts, with administrators from a group.
    provider["autoCreate"] = json!(true);
    save(&app, &admin, &provider).await;
    let who = me(&app, &whole_way(&app, idp, None, "bert").await).await;
    assert_eq!(who["username"], "bert");
    assert_eq!(who["displayName"], "Bert Berg");
    assert_eq!(who["isAdmin"], true);

    // The wrong secret.
    provider["clientSecret"] = json!("not the secret");
    save(&app, &admin, &provider).await;
    assert_eq!(whole_way(&app, idp, None, "anna").await, "/login?sso_error=token");
}

struct Keycloak;

impl Provider for Keycloak {
    async fn sign_in(&self, url: &str, username: &str) -> String {
        let mut browser = Browser::default();
        let page = browser.open(url, None).await.expect_err("the sign-in page");
        let form = page.split("id=\"kc-form-login\"").nth(1).unwrap_or_else(|| panic!("{page}"));
        let action = form.split("action=\"").nth(1).unwrap().split('"').next().unwrap();
        let action = action.replace("&amp;", "&");
        let fields = [("username", username), ("password", "test-only"), ("credentialId", "")];
        browser.open(&action, Some(&fields)).await.unwrap_or_else(|page| panic!("{page}"))
    }
}

#[tokio::test]
#[ignore = "downloads Keycloak and runs it in Docker"]
async fn keycloak_signs_people_in() {
    let base = format!("http://127.0.0.1:{}", free_port());
    let publish = format!("{}:8080", base.strip_prefix("http://").unwrap());
    let image =
        std::env::var("MBL_KEYCLOAK").unwrap_or_else(|_| "quay.io/keycloak/keycloak:latest".into());
    let _container = Container::start(
        "mbl-test-keycloak",
        &[
            "-p",
            &publish,
            "-e",
            "KC_BOOTSTRAP_ADMIN_USERNAME=admin",
            "-e",
            "KC_BOOTSTRAP_ADMIN_PASSWORD=test-only",
            &image,
            "start-dev",
        ],
    );
    wait_for(&format!("{base}/realms/master/.well-known/openid-configuration")).await;

    let http = http();
    let token = http
        .post(format!("{base}/realms/master/protocol/openid-connect/token"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body("grant_type=password&client_id=admin-cli&username=admin&password=test-only")
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap()["access_token"]
        .as_str()
        .unwrap()
        .to_owned();
    // As the handbook describes it: groups through a mapper, and the same as realm roles.
    let user = |name: &str, last: &str, groups: Value, roles: Value| {
        json!({ "username": name, "enabled": true, "email": format!("{name}@example.com"),
            "emailVerified": true, "firstName": name[..1].to_uppercase() + &name[1..],
            "lastName": last, "groups": groups, "realmRoles": roles,
            "credentials": [{ "type": "password", "value": "test-only", "temporary": false }] })
    };
    let realm = json!({
        "realm": "home", "enabled": true, "sslRequired": "none",
        "groups": [{ "name": "mbl" }, { "name": "mbl-admins" }],
        "roles": { "realm": [{ "name": "mbl" }, { "name": "mbl-admins" }] },
        "users": [
            user("anna", "Alm", json!(["/mbl"]), json!(["mbl"])),
            user("bert", "Berg", json!(["/mbl", "/mbl-admins"]), json!(["mbl", "mbl-admins"])),
            user("cilla", "Ceder", json!([]), json!([])),
        ],
        "clients": [{
            "clientId": "mbl", "secret": "s3cret/with+signs", "publicClient": false,
            "standardFlowEnabled": true, "directAccessGrantsEnabled": false,
            "redirectUris": [CALLBACK], "webOrigins": ["+"],
            "attributes": { "pkce.code.challenge.method": "S256" },
            "protocolMappers": [{
                "name": "groups", "protocol": "openid-connect",
                "protocolMapper": "oidc-group-membership-mapper",
                "config": { "claim.name": "groups", "full.path": "false",
                    "id.token.claim": "true", "userinfo.token.claim": "true" }
            }]
        }]
    });
    call(http.post(format!("{base}/admin/realms")).bearer_auth(&token), realm).await;

    let provider = json!({ "issuer": format!("{base}/realms/home"), "clientId": "mbl",
        "clientSecret": "s3cret/with+signs", "scopes": "openid profile email",
        "groupsClaim": "groups" });
    everything(&Keycloak, provider.clone()).await;

    // Realm roles are only in the access token until their mapper is told to add them.
    let scopes = format!("{base}/admin/realms/home/client-scopes");
    let all = http.get(&scopes).bearer_auth(&token).send().await.unwrap();
    let all: Value = all.json().await.unwrap();
    let named = |list: &Value, name: &str| {
        list.as_array().unwrap().iter().find(|v| v["name"] == name).unwrap().clone()
    };
    let scope = named(&all, "roles");
    let mut mapper = named(&scope["protocolMappers"], "realm roles");
    mapper["config"]["userinfo.token.claim"] = json!("true");
    let url = format!(
        "{scopes}/{}/protocol-mappers/models/{}",
        scope["id"].as_str().unwrap(),
        mapper["id"].as_str().unwrap()
    );
    call(http.put(url).bearer_auth(&token), mapper).await;
    let mut roles = provider;
    roles["groupsClaim"] = json!("realm_access.roles");
    everything(&Keycloak, roles).await;
}

struct PocketId {
    base: String,
    key: &'static str,
    users: BTreeMap<String, String>,
}

impl PocketId {
    async fn admin(&self, method: Method, path: &str, body: Value) -> Value {
        let url = format!("{}/api/admin{path}", self.base);
        let method = reqwest::Method::from_bytes(method.as_str().as_bytes()).unwrap();
        call(http().request(method, url).header("X-API-Key", self.key), body).await
    }
}

impl Provider for PocketId {
    /// With a login code instead of a passkey.
    async fn sign_in(&self, url: &str, username: &str) -> String {
        let path = format!("/users/{}/one-time-access-token", self.users[username]);
        let code = self.admin(Method::POST, &path, json!({ "ttl": "5m" })).await;
        let mut browser = Browser::default();
        let res = http()
            .post(format!("{}/api/one-time-access-token", self.base))
            .json(&json!({ "token": code["token"] }))
            .send()
            .await
            .unwrap();
        assert!(res.status().is_success());
        browser.keep(&res);
        browser.open(url, None).await.unwrap_or_else(|page| panic!("{page}"))
    }
}

#[tokio::test]
#[ignore = "downloads Pocket ID and runs it in Docker"]
async fn pocket_id_signs_people_in() {
    let base = format!("http://localhost:{}", free_port());
    let publish = format!("127.0.0.1:{}:1411", base.rsplit(':').next().unwrap());
    let image = std::env::var("MBL_POCKET_ID")
        .unwrap_or_else(|_| "ghcr.io/pocket-id/pocket-id:latest".into());
    let key = "only-for-this-test-0123456789";
    let _container = Container::start(
        "mbl-test-pocket-id",
        &[
            "-p",
            &publish,
            "-e",
            &format!("APP_URL={base}"),
            "-e",
            "ENCRYPTION_KEY=only-for-this-test-0123456789abcdef",
            "-e",
            &format!("STATIC_API_KEY={key}"),
            "-e",
            "ALLOW_INSECURE_CALLBACK_URLS=true",
            "-e",
            "DISABLE_RATE_LIMITING=true",
            "-e",
            "ANALYTICS_DISABLED=true",
            "-e",
            "VERSION_CHECK_DISABLED=true",
            &image,
        ],
    );
    wait_for(&format!("{base}/.well-known/openid-configuration")).await;

    let mut idp = PocketId { base: base.clone(), key, users: BTreeMap::new() };
    let mut groups = BTreeMap::new();
    for name in ["mbl", "mbl-admins"] {
        let made = idp
            .admin(Method::POST, "/user-groups", json!({ "name": name, "friendlyName": name }))
            .await;
        groups.insert(name, made["id"].clone());
    }
    for (first, last, member) in [
        ("Anna", "Alm", vec!["mbl"]),
        ("Bert", "Berg", vec!["mbl", "mbl-admins"]),
        ("Cilla", "Ceder", vec![]),
    ] {
        let name = first.to_lowercase();
        let user = json!({ "username": name, "email": format!("{name}@example.com"),
            "emailVerified": true, "firstName": first, "lastName": last,
            "displayName": format!("{first} {last}"), "isAdmin": false });
        let made = idp.admin(Method::POST, "/users", user).await;
        let id = made["id"].as_str().unwrap().to_owned();
        let ids: Vec<&Value> = member.iter().map(|g| &groups[g]).collect();
        idp.admin(Method::PUT, &format!("/users/{id}/user-groups"), json!({ "userGroupIds": ids }))
            .await;
        idp.users.insert(name, id);
    }
    let client = idp
        .admin(
            Method::POST,
            "/clients",
            json!({ "name": "MBL", "callbackURLs": [CALLBACK], "isPublic": false,
                "pkceEnabled": true, "skipConsent": true, "isGroupRestricted": false }),
        )
        .await;
    let id = client["id"].as_str().unwrap();
    let secret = idp.admin(Method::POST, &format!("/clients/{id}/secrets"), json!({})).await;

    let provider = json!({ "issuer": base, "clientId": id, "clientSecret": secret["secret"],
        "scopes": "openid profile email groups", "groupsClaim": "groups" });
    everything(&idp, provider).await;
}
