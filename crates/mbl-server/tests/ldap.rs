//! Sign-in through LDAP against a small directory made here. Its BER code is its own, so a
//! mistake in MBL's is not hidden by the same mistake in the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use common::{Res, TestApp};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const LDAP: &str = "/api/v1/system/ldap";
const TEST: &str = "/api/v1/system/ldap/test";
const SERVICE: &str = "cn=mbl,ou=services,dc=example,dc=com";
const PEOPLE: &str = "ou=people,dc=example,dc=com";

// ----- The directory --------------------------------------------------------------------

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    match content.len() {
        n if n < 128 => out.push(n as u8),
        n => out.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    out.extend_from_slice(content);
    out
}

/// Splits the first element off: tag, content, rest.
fn take(data: &[u8]) -> (u8, &[u8], &[u8]) {
    let (len, at) = match data[1] {
        n if n < 128 => (n as usize, 2),
        n => {
            let count = (n & 0x7f) as usize;
            (data[2..2 + count].iter().fold(0, |a, b| a * 256 + *b as usize), 2 + count)
        }
    };
    (data[0], &data[at..at + len], &data[at + len..])
}

fn all(mut data: &[u8]) -> Vec<(u8, &[u8])> {
    let mut out = vec![];
    while !data.is_empty() {
        let (tag, content, rest) = take(data);
        out.push((tag, content));
        data = rest;
    }
    out
}

fn text(data: &[u8]) -> String {
    String::from_utf8(data.to_vec()).unwrap()
}

#[derive(Clone)]
struct Entry {
    dn: String,
    password: &'static str,
    attributes: Vec<(&'static str, Vec<String>)>,
}

impl Entry {
    fn matches(&self, filter: (u8, &[u8])) -> bool {
        let has = |name: &str, value: Option<&str>| {
            self.attributes.iter().any(|(k, values)| {
                k.eq_ignore_ascii_case(name)
                    && value.is_none_or(|v| values.iter().any(|x| x.eq_ignore_ascii_case(v)))
            })
        };
        match filter.0 {
            0xa0 => all(filter.1).into_iter().all(|f| self.matches(f)),
            0xa1 => all(filter.1).into_iter().any(|f| self.matches(f)),
            0xa2 => !self.matches(all(filter.1)[0]),
            0xa3 => {
                let pair = all(filter.1);
                has(&text(pair[0].1), Some(&text(pair[1].1)))
            }
            0x87 => has(&text(filter.1), None),
            other => panic!("filter tag {other:x}"),
        }
    }
}

#[derive(Default)]
struct Directory {
    entries: Vec<Entry>,
    /// Every DN someone tried to sign in as, and whether the password was empty.
    binds: Vec<(String, bool)>,
    tls: Option<Arc<rustls::ServerConfig>>,
    /// How long every answer takes.
    delay: Duration,
}

type Shared = Arc<Mutex<Directory>>;

struct Running {
    port: u16,
    directory: Shared,
    task: tokio::task::JoinHandle<()>,
}

fn result(tag: u8, code: u8, message: &str) -> Vec<u8> {
    let body = [vec![10, 1, code], vec![4, 0], tlv(4, message.as_bytes())].concat();
    tlv(tag, &body)
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

async fn read_message(stream: &mut Box<dyn Stream>) -> Option<Vec<u8>> {
    let mut head = [0; 2];
    stream.read_exact(&mut head).await.ok()?;
    let mut raw = head.to_vec();
    let len = if head[1] < 128 {
        head[1] as usize
    } else {
        let mut long = vec![0; (head[1] & 0x7f) as usize];
        stream.read_exact(&mut long).await.ok()?;
        raw.extend(&long);
        long.iter().fold(0, |a, b| a * 256 + *b as usize)
    };
    let mut body = vec![0; len];
    stream.read_exact(&mut body).await.ok()?;
    raw.extend(body);
    Some(raw)
}

async fn serve(stream: tokio::net::TcpStream, directory: Shared, implicit_tls: bool) {
    let acceptor = directory.lock().unwrap().tls.clone().map(tokio_rustls::TlsAcceptor::from);
    // StartTLS needs the TCP stream back, so the first request is handled on its own.
    let mut stream: Box<dyn Stream> = if implicit_tls {
        match acceptor.unwrap().accept(stream).await {
            Ok(tls) => Box::new(tls),
            Err(_) => return,
        }
    } else if let Some(acceptor) = acceptor {
        let mut plain = stream;
        let mut head = [0; 256];
        let n = plain.read(&mut head).await.unwrap();
        let (_, message, _) = take(&head[..n]);
        let parts = all(message);
        assert_eq!(parts[1].0, 0x77, "a server with StartTLS is asked for it first");
        assert_eq!(text(all(parts[1].1)[0].1), "1.3.6.1.4.1.1466.20037");
        let answer = tlv(0x30, &[tlv(2, parts[0].1), result(0x78, 0, "")].concat());
        plain.write_all(&answer).await.unwrap();
        match acceptor.accept(plain).await {
            Ok(tls) => Box::new(tls),
            Err(_) => return,
        }
    } else {
        Box::new(stream)
    };

    let mut signed_in: Option<String> = None;
    while let Some(raw) = read_message(&mut stream).await {
        let (_, message, _) = take(&raw);
        let parts = all(message);
        let (tag, operation) = parts[1];
        let mut answers: Vec<Vec<u8>> = vec![];
        match tag {
            0x60 => {
                let fields = all(operation);
                assert_eq!(fields[0].1, [3], "LDAP version 3");
                let (dn, password) = (text(fields[1].1), text(fields[2].1));
                let mut d = directory.lock().unwrap();
                d.binds.push((dn.clone(), password.is_empty()));
                // Like many real servers: an empty password is "unauthenticated", and a success.
                let ok = password.is_empty()
                    || d.entries.iter().any(|e| {
                        e.dn.eq_ignore_ascii_case(&dn)
                            && !e.password.is_empty()
                            && e.password == password
                    });
                signed_in = (ok && !password.is_empty()).then_some(dn);
                answers.push(result(0x61, if ok { 0 } else { 49 }, ""));
            }
            0x63 => {
                let fields = all(operation);
                let base = text(fields[0].1).to_lowercase();
                let limit = fields[3].1.iter().fold(0, |a, b| a * 256 + *b as usize);
                let wanted: Vec<String> =
                    all(fields[7].1).iter().map(|(_, a)| text(a).to_lowercase()).collect();
                let d = directory.lock().unwrap();
                let below = |dn: &str| {
                    let dn = dn.to_lowercase();
                    dn == base || (fields[1].1 == [2] && dn.ends_with(&format!(",{base}")))
                };
                let found: Vec<&Entry> =
                    d.entries.iter().filter(|e| below(&e.dn) && e.matches(fields[6])).collect();
                if signed_in.is_none() {
                    answers.push(result(0x65, 1, "a successful bind must be completed"));
                } else if !d.entries.iter().any(|e| below(&e.dn)) {
                    answers.push(result(0x65, 32, ""));
                } else {
                    for e in found.iter().take(limit) {
                        let attributes: Vec<u8> = e
                            .attributes
                            .iter()
                            .filter(|(k, _)| wanted.contains(&k.to_lowercase()))
                            .flat_map(|(k, values)| {
                                let set: Vec<u8> =
                                    values.iter().flat_map(|v| tlv(4, v.as_bytes())).collect();
                                tlv(0x30, &[tlv(4, k.as_bytes()), tlv(0x31, &set)].concat())
                            })
                            .collect();
                        answers.push(tlv(
                            0x64,
                            &[tlv(4, e.dn.as_bytes()), tlv(0x30, &attributes)].concat(),
                        ));
                    }
                    // A pointer to another server, as Active Directory adds; never followed.
                    answers.push(tlv(0x73, &tlv(4, b"ldap://127.0.0.1:1/dc=elsewhere")));
                    answers.push(result(0x65, if found.len() > limit { 4 } else { 0 }, ""));
                }
            }
            0x42 => return,
            other => panic!("operation {other:x}"),
        }
        let delay = directory.lock().unwrap().delay;
        tokio::time::sleep(delay).await;
        for answer in answers {
            let message = tlv(0x30, &[tlv(2, parts[0].1), answer].concat());
            if stream.write_all(&message).await.is_err() {
                return;
            }
        }
        let _ = stream.flush().await;
    }
}

fn person(uid: &str, password: &'static str, groups: &[&str]) -> Entry {
    Entry {
        dn: format!("uid={uid},{PEOPLE}"),
        password,
        attributes: vec![
            ("objectClass", vec!["person".into()]),
            ("uid", vec![uid.into()]),
            ("cn", vec![format!("{uid} of the Directory")]),
            ("mail", vec![format!("{uid}@example.com")]),
            (
                "memberOf",
                groups.iter().map(|g| format!("cn={g},ou=groups,dc=example,dc=com")).collect(),
            ),
            ("entryUUID", vec![format!("0000-{uid}")]),
        ],
    }
}

async fn start(entries: Vec<Entry>, tls: Option<(Arc<rustls::ServerConfig>, bool)>) -> Running {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let service = Entry { dn: SERVICE.into(), password: "service-secret", attributes: vec![] };
    let implicit = tls.as_ref().is_some_and(|(_, implicit)| *implicit);
    let directory = Arc::new(Mutex::new(Directory {
        entries: [vec![service], entries].concat(),
        binds: vec![],
        tls: tls.map(|(config, _)| config),
        delay: Duration::ZERO,
    }));
    let shared = directory.clone();
    let task = tokio::spawn(async move {
        let mut open = tokio::task::JoinSet::new();
        while let Ok((stream, _)) = listener.accept().await {
            open.spawn(serve(stream, shared.clone(), implicit));
        }
    });
    Running { port, directory, task }
}

impl Running {
    fn settings(&self) -> Value {
        json!({
            "enabled": true, "url": format!("ldap://127.0.0.1:{}", self.port),
            "bindDn": SERVICE, "bindPassword": "service-secret",
            "baseDn": "dc=example,dc=com", "userFilter": "(&(objectClass=person)(uid={username}))",
        })
    }

    fn binds(&self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.directory.lock().unwrap().binds)
    }

    fn edit(&self, uid: &str, change: impl FnOnce(&mut Entry)) {
        let mut d = self.directory.lock().unwrap();
        let dn = format!("uid={uid},{PEOPLE}");
        change(d.entries.iter_mut().find(|e| e.dn == dn).unwrap());
    }

    async fn stop(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}

// ----- MBL ------------------------------------------------------------------------------

fn with(mut settings: Value, changes: Value) -> Value {
    for (k, v) in changes.as_object().unwrap() {
        settings[k] = v.clone();
    }
    settings
}

async fn save(app: &TestApp, admin: &str, settings: Value) -> Value {
    let res = app.call(Method::PUT, LDAP, Some(admin), Some(settings)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    res.body
}

/// Each sign-in comes from another address on the home network, so the limit per address
/// does not get in the way.
async fn sign_in_as(app: &TestApp, name: &str, password: &str, more: Value, wan: bool) -> Res {
    static NEXT: AtomicU8 = AtomicU8::new(1);
    let last = NEXT.fetch_add(1, Ordering::Relaxed);
    let from: SocketAddr =
        if wan { ([8, 8, 8, last], 5).into() } else { ([192, 168, 7, last], 5).into() };
    let body = with(json!({ "username": name, "password": password }), more);
    let mut req = Request::post("/api/v1/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    req.extensions_mut().insert(ConnectInfo(from));
    app.send(req).await
}

async fn sign_in(app: &TestApp, name: &str, password: &str) -> Res {
    sign_in_as(app, name, password, json!({}), false).await
}

fn reason(res: &Res) -> Option<&str> {
    res.headers.get("x-mbl-login-reason").map(|v| v.to_str().unwrap())
}

#[track_caller]
fn refused(res: &Res, why: Option<&str>) {
    assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{}", res.body);
    assert_eq!(reason(res), why);
}

#[track_caller]
fn signed_in(res: &Res, username: &str, admin: bool) -> String {
    assert_eq!(res.status, StatusCode::OK, "{} {:?}", res.body, reason(res));
    assert_eq!(res.body["user"]["username"], username);
    assert_eq!(res.body["user"]["isAdmin"], admin);
    res.body["token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn people_sign_in_with_the_ordinary_form() {
    let dir = start(vec![person("anna", "anna-secret", &["mbl"])], None).await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let library = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Films", "kind": "movie", "paths": [app.media_dir("Films")] })),
        )
        .await;
    let library = library.body["id"].as_i64().unwrap();

    // Off: the directory is not asked.
    refused(&sign_in(&app, "anna", "anna-secret").await, None);
    assert!(dir.binds().is_empty());

    // New accounts are off to begin with.
    let saved = save(&app, &admin, dir.settings()).await;
    assert_eq!(saved["bindPassword"], "<set>");
    assert!(!saved.to_string().contains("service-secret"));
    refused(&sign_in(&app, "anna", "anna-secret").await, Some("directory_no_account"));

    // `<set>` keeps the service account's password.
    let settings = with(saved, json!({ "autoCreate": true, "libraryIds": [library] }));
    save(&app, &admin, settings.clone()).await;
    dir.binds();
    let token = signed_in(&sign_in(&app, "anna", "anna-secret").await, "anna", false);
    assert_eq!(dir.binds(), [(SERVICE.to_owned(), false), (format!("uid=anna,{PEOPLE}"), false)]);
    let me = app.call(Method::GET, "/api/v1/auth/me", Some(&token), None).await;
    assert_eq!(me.body["displayName"], "anna of the Directory");
    let id = me.body["id"].as_i64().unwrap();
    let rights = format!("/api/v1/users/{id}/permissions");
    let rights = app.call(Method::GET, &rights, Some(&admin), None).await;
    assert_eq!(rights.body["libraryIds"], json!([library]), "{}", rights.body);

    // Wrong and empty passwords. The directory says yes to an empty one, so it must not be
    // asked at all.
    refused(&sign_in(&app, "anna", "wrong").await, None);
    dir.binds();
    refused(&sign_in(&app, "anna", "").await, None);
    assert!(dir.binds().iter().all(|(dn, empty)| dn == SERVICE && !empty));

    let accounts = app.call(Method::GET, "/api/v1/system/ldap/accounts", Some(&admin), None).await;
    assert_eq!(accounts.body[0]["directoryName"], "anna");
    assert_eq!(accounts.body.as_array().unwrap().len(), 1, "signing in again makes no new account");

    // The settings belong to administrators.
    for (method, path) in [(Method::GET, LDAP), (Method::DELETE, LDAP), (Method::POST, TEST)] {
        let body = (method == Method::POST).then(|| json!({ "settings": settings }));
        let res = app.call(method, path, Some(&token), body).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn a_name_is_only_a_name() {
    let mut twin = person("bo", "other-secret", &[]);
    twin.dn = "uid=bo,ou=old,dc=example,dc=com".into();
    let people = vec![person("anna", "anna-secret", &[]), person("bo", "bo-secret", &[]), twin];
    let dir = start(people, None).await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    save(&app, &admin, with(dir.settings(), json!({ "autoCreate": true }))).await;

    // Characters that mean something in a filter find nobody.
    for name in ["*", "an*", "anna)(objectClass=*", "x)(|(uid=anna))"] {
        dir.binds();
        refused(&sign_in(&app, name, "anna-secret").await, None);
        assert_eq!(dir.binds().len(), 1, "only the service account signs in for {name}");
    }
    // Two entries with the name: neither is taken.
    dir.binds();
    refused(&sign_in(&app, "bo", "bo-secret").await, None);
    assert_eq!(dir.binds().len(), 1);

    // A DN template, where the name cannot add parts to the DN.
    let template = json!({ "dnTemplate": format!("uid={{username}},{PEOPLE}") });
    let saved =
        save(&app, &admin, with(dir.settings(), with(template, json!({ "autoCreate": true }))))
            .await;
    assert_eq!(saved["bindPassword"], Value::Null);
    dir.binds();
    refused(&sign_in(&app, "bo,ou=old,dc=example,dc=com", "other-secret").await, None);
    assert_eq!(
        dir.binds(),
        [(format!("uid=bo\\,ou\\=old\\,dc\\=example\\,dc\\=com,{PEOPLE}"), false)]
    );
    signed_in(&sign_in(&app, "anna", "anna-secret").await, "anna", false);
}

#[tokio::test]
async fn accounts_of_mbls_own_are_not_taken_over() {
    let dir = start(
        vec![
            person("anna", "anna-secret", &["admins"]),
            person("admin", "evil-secret", &["admins"]),
        ],
        None,
    )
    .await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.create_user(&admin, "anna").await;
    save(
        &app,
        &admin,
        with(
            dir.settings(),
            json!({ "autoCreate": true, "linkByEmail": true, "adminGroups": ["admins"] }),
        ),
    )
    .await;

    // The directory's anna and admin are other people than MBL's.
    refused(&sign_in(&app, "anna", "anna-secret").await, Some("directory_no_account"));
    refused(&sign_in(&app, "admin", "evil-secret").await, Some("directory_no_account"));
    signed_in(&sign_in(&app, "anna", "anna-password").await, "anna", false);
    signed_in(&sign_in(&app, "admin", "admin-password").await, "admin", true);

    // The test says why in words the web translates.
    let tested = app
        .call(
            Method::POST,
            TEST,
            Some(&admin),
            Some(json!({ "username": "anna", "password": "anna-secret",
                "settings": with(dir.settings(), json!({ "autoCreate": true })) })),
        )
        .await;
    assert_eq!(tested.body["problem"], "nameTaken", "{}", tested.body);

    // The directory goes down: MBL's own accounts still work, for the others it says so.
    dir.stop().await;
    signed_in(&sign_in(&app, "admin", "admin-password").await, "admin", true);
    refused(&sign_in(&app, "admin", "wrong").await, Some("directory_unavailable"));
    refused(&sign_in(&app, "nobody", "wrong").await, Some("directory_unavailable"));
}

#[tokio::test]
async fn groups_decide_who_gets_in_and_who_is_administrator() {
    let dir = start(
        vec![
            person("anna", "anna-secret", &["mbl", "admins"]),
            person("bo", "bo-secret", &["mbl"]),
            person("cy", "cy-secret", &["others"]),
        ],
        None,
    )
    .await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let settings = with(
        dir.settings(),
        json!({ "autoCreate": true, "allowedGroups": ["mbl"],
            "adminGroups": ["cn=Admins, ou=groups, dc=example, dc=com"] }),
    );
    save(&app, &admin, settings.clone()).await;
    refused(&sign_in(&app, "cy", "cy-secret").await, Some("directory_not_allowed"));
    // Without the right password nothing is said about groups.
    refused(&sign_in(&app, "cy", "wrong").await, None);
    signed_in(&sign_in(&app, "bo", "bo-secret").await, "bo", false);
    signed_in(&sign_in(&app, "anna", "anna-secret").await, "anna", true);

    // Away from home an administrator needs two-step sign-in, also when the directory made
    // them one a moment ago.
    dir.edit("bo", |e| e.attributes[4].1.push("cn=admins,ou=groups,dc=example,dc=com".into()));
    let away = sign_in_as(&app, "bo", "bo-secret", json!({}), true).await;
    assert_eq!(away.status, StatusCode::FORBIDDEN);
    assert_eq!(reason(&away), Some("admin_totp_setup_required"));

    // Out of the group: no longer an administrator.
    dir.edit("anna", |e| e.attributes[4].1.truncate(1));
    signed_in(&sign_in(&app, "anna", "anna-secret").await, "anna", false);

    // The last administrator stays one, whatever the groups say.
    let anna = signed_in(&sign_in(&app, "bo", "bo-secret").await, "bo", true);
    let users = app.call(Method::GET, "/api/v1/users", Some(&anna), None).await;
    let own = users.body.as_array().unwrap().iter().find(|u| u["username"] == "admin").unwrap();
    let gone =
        app.call(Method::DELETE, &format!("/api/v1/users/{}", own["id"]), Some(&anna), None).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    dir.edit("bo", |e| e.attributes[4].1.truncate(1));
    let bo = signed_in(&sign_in(&app, "bo", "bo-secret").await, "bo", true);

    // Groups found by a search instead of on the person.
    dir.directory.lock().unwrap().entries.push(Entry {
        dn: "cn=films,ou=groups,dc=example,dc=com".into(),
        password: "",
        attributes: vec![
            ("cn", vec!["films".into()]),
            ("member", vec![format!("uid=cy,{PEOPLE}")]),
        ],
    });
    let by_search = with(
        settings,
        json!({ "groupAttribute": "", "groupFilter": "(member={dn})", "allowedGroups": ["films"] }),
    );
    save(&app, &bo, by_search.clone()).await;
    signed_in(&sign_in(&app, "cy", "cy-secret").await, "cy", false);
    refused(&sign_in(&app, "anna", "anna-secret").await, Some("directory_not_allowed"));

    // When only the search for groups fails, a wrong password gets the same answer whether
    // or not the name exists.
    let broken = with(by_search, json!({ "groupBaseDn": "ou=missing,dc=example,dc=com" }));
    save(&app, &bo, broken.clone()).await;
    refused(&sign_in(&app, "cy", "wrong").await, None);
    refused(&sign_in(&app, "nobody", "wrong").await, None);
    refused(&sign_in(&app, "cy", "cy-secret").await, Some("directory_unavailable"));
    let body = json!({ "settings": broken, "username": "cy", "password": "cy-secret" });
    let tested = app.call(Method::POST, TEST, Some(&bo), Some(body)).await;
    assert_eq!(tested.body["problem"], "search", "{}", tested.body);
}

#[tokio::test]
async fn existing_accounts_move_to_the_directory() {
    let dir = start(
        vec![
            person("anna", "anna-secret", &[]),
            person("bosse", "bo-secret", &[]),
            person("root", "root-secret", &[]),
        ],
        None,
    )
    .await;
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "ann").await;
    app.create_user(&admin, "bo").await;
    let id = async |name: &str| -> i64 {
        let users = app.call(Method::GET, "/api/v1/users", Some(&admin), None).await;
        let user = users.body.as_array().unwrap().iter().find(|u| u["username"] == name).cloned();
        user.unwrap()["id"].as_i64().unwrap()
    };
    let (ann, bo, root) = (id("ann").await, id("bo").await, id("admin").await);

    // By confirmed email, when allowed; never an administrator's account.
    for (user, address) in [(ann, "anna@example.com"), (root, "root@example.com")] {
        let user = mbl_core::UserId(user);
        mbl_db::repo::email::set(&db, user, Some(address), true).await.unwrap();
    }
    save(&app, &admin, dir.settings()).await;
    refused(&sign_in(&app, "anna", "anna-secret").await, Some("directory_no_account"));
    save(&app, &admin, with(dir.settings(), json!({ "linkByEmail": true }))).await;
    signed_in(&sign_in(&app, "anna", "anna-secret").await, "ann", false);
    refused(&sign_in(&app, "root", "root-secret").await, Some("directory_no_account"));

    // The account's own name works too, with the directory's password and no longer MBL's.
    signed_in(&sign_in(&app, "ann", "anna-secret").await, "ann", false);
    refused(&sign_in(&app, "ann", "ann-password").await, None);
    // Passwords are changed in the directory.
    let change = json!({ "currentPassword": "anna-secret", "newPassword": "something-else" });
    let res = app.call(Method::POST, "/api/v1/auth/password", Some(&anna), Some(change)).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(res.body.to_string().contains("LDAP"), "{}", res.body);

    // An administrator ties an account by hand.
    let account = |id: i64| format!("/api/v1/system/ldap/accounts/{id}");
    let link = async |id: i64, name: &str| {
        let body = json!({ "directoryName": name });
        app.call(Method::PUT, &account(id), Some(&admin), Some(body)).await
    };
    let res = link(bo, "nobody").await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(res.body.to_string().contains("Nobody in the directory"), "{}", res.body);
    assert_eq!(link(bo, "anna").await.status, StatusCode::CONFLICT, "one person, one account");
    let last = link(root, "root").await;
    assert_eq!(last.status, StatusCode::UNPROCESSABLE_ENTITY, "the way in when it is down");
    let res = link(bo, "bosse").await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body.as_array().unwrap().len(), 2);
    signed_in(&sign_in(&app, "bo", "bo-secret").await, "bo", false);
    signed_in(&sign_in(&app, "bosse", "bo-secret").await, "bo", false);

    // Someone new with an old name in the directory does not get the old account.
    dir.edit("bosse", |e| e.attributes[5].1 = vec!["1111-new-person".into()]);
    refused(&sign_in(&app, "bosse", "bo-secret").await, Some("directory_no_account"));

    // Deleting one's own account asks for the directory's password.
    let gone = async |password: &str| {
        let body = json!({ "password": password });
        app.call(Method::DELETE, "/api/v1/users/me", Some(&anna), Some(body)).await.status
    };
    assert_eq!(gone("ann-password").await, StatusCode::UNAUTHORIZED);
    assert_eq!(gone("anna-secret").await, StatusCode::NO_CONTENT);

    // Without the directory the MBL password counts again.
    let res = app.call(Method::DELETE, LDAP, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    signed_in(&sign_in(&app, "bo", "bo-password").await, "bo", false);
}

#[tokio::test]
async fn two_step_sign_in_and_other_apps() {
    let dir = start(
        vec![
            person("anna", "anna-secret", &[]),
            person("bo", "bo-secret", &[]),
            person("cy", "cy-secret", &[]),
        ],
        None,
    )
    .await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    save(&app, &admin, with(dir.settings(), json!({ "autoCreate": true }))).await;

    // Subsonic apps send the password with every request; the directory is asked once.
    let ping = async |user: &str, password: &str| {
        let uri = format!("/rest/getMusicFolders?f=json&u={user}&p={password}");
        app.call(Method::GET, &uri, None, None).await.body["subsonic-response"]["status"].clone()
    };
    dir.binds();
    assert_eq!(ping("bo", "bo-secret").await, "ok");
    assert_eq!(ping("bo", "bo-secret").await, "ok");
    assert_eq!(dir.binds().len(), 2, "the service account and bo, once");
    assert_eq!(ping("bo", "wrong").await, "failed");
    // Changed settings count at once.
    let closed = json!({ "autoCreate": true, "allowedGroups": ["mbl"] });
    save(&app, &admin, with(dir.settings(), closed)).await;
    assert_eq!(ping("bo", "bo-secret").await, "failed");
    save(&app, &admin, with(dir.settings(), json!({ "autoCreate": true }))).await;

    // Jellyfin apps get their usual answers too.
    let on = json!({ "jellyfinApiEnabled": true });
    let res = app.call(Method::PATCH, "/api/v1/system/settings", Some(&admin), Some(on)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let jellyfin = async |password: &str| {
        let body = json!({ "Username": "cy", "Pw": password });
        app.call(Method::POST, "/Users/AuthenticateByName", None, Some(body)).await
    };
    let res = jellyfin("cy-secret").await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["User"]["Name"], "cy of the Directory");
    assert!(res.body["AccessToken"].is_string());
    assert_eq!(jellyfin("wrong").await.status, StatusCode::UNAUTHORIZED);

    let token = signed_in(&sign_in(&app, "anna", "anna-secret").await, "anna", false);
    let setup = app.call(Method::POST, "/api/v1/auth/totp/setup", Some(&token), None).await;
    let secret = setup.body["secret"].as_str().unwrap().to_owned();
    let code = || {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        mbl_auth::totp::compute_code(&secret, now.as_secs()).unwrap()
    };
    let body = json!({ "pin": code() });
    let on = app.call(Method::POST, "/api/v1/auth/totp/verify", Some(&token), Some(body)).await;
    assert_eq!(on.body, true, "{}", on.body);
    refused(&sign_in(&app, "anna", "anna-secret").await, Some("totp_required"));
    refused(&sign_in(&app, "anna", "wrong").await, None);
    let with_code = json!({ "totpCode": code() });
    signed_in(&sign_in_as(&app, "anna", "anna-secret", with_code, false).await, "anna", false);
}

#[tokio::test]
async fn failures_take_equally_long() {
    let dir = start(vec![person("anna", "anna-secret", &[])], None).await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.create_user(&admin, "bo").await;
    save(&app, &admin, dir.settings()).await;
    for name in ["anna", "bo", "nobody"] {
        let started = std::time::Instant::now();
        refused(&sign_in(&app, name, "wrong").await, None);
        assert!(started.elapsed().as_millis() >= 950, "{name}: {:?}", started.elapsed());
    }
}

/// The Android apps stop waiting after 8 seconds, so every answer has to come before that.
#[tokio::test]
async fn a_silent_or_slow_directory_does_not_keep_people_waiting() {
    let limit = Duration::from_secs(7);
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let dir = start(vec![person("anna", "anna-secret", &[])], None).await;

    // Takes connections and never says anything.
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = silent.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        let mut open = vec![];
        while let Ok((stream, _)) = silent.accept().await {
            open.push(stream);
        }
    });
    let url = json!({ "url": format!("ldap://127.0.0.1:{port}") });
    save(&app, &admin, with(dir.settings(), url)).await;
    let started = Instant::now();
    refused(&sign_in(&app, "anna", "anna-secret").await, Some("directory_unavailable"));
    assert!(started.elapsed() < limit, "{:?}", started.elapsed());
    let started = Instant::now();
    signed_in(&sign_in(&app, "admin", "admin-password").await, "admin", true);
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    task.abort();

    // Every answer comes in time, but the five of them (with the second connection, for the
    // groups) take too long together.
    let groups = json!({ "autoCreate": true, "groupFilter": "(member={dn})" });
    save(&app, &admin, with(dir.settings(), groups)).await;
    dir.directory.lock().unwrap().delay = Duration::from_millis(1200);
    let started = Instant::now();
    refused(&sign_in(&app, "anna", "anna-secret").await, Some("directory_unavailable"));
    assert!(started.elapsed() < limit, "{:?}", started.elapsed());
    assert_eq!(dir.binds().len(), 3, "the limit was reached on the second connection");
    // A directory that is only a little slow works.
    dir.directory.lock().unwrap().delay = Duration::from_millis(400);
    signed_in(&sign_in(&app, "anna", "anna-secret").await, "anna", false);
}

/// A CA and a certificate for `name` signed by it.
fn certificate(name: &str) -> (String, Arc<rustls::ServerConfig>) {
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
    let ca_key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::new(vec![]).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca_cert = ca.self_signed(&ca_key).unwrap();
    let key = KeyPair::generate().unwrap();
    let cert = CertificateParams::new(vec![name.to_owned()])
        .unwrap()
        .signed_by(&key, &Issuer::new(ca, ca_key))
        .unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
    (ca_cert.pem(), Arc::new(config))
}

#[tokio::test]
async fn encryption_and_what_the_test_button_says() {
    let (ca, tls) = certificate("localhost");
    let (other_ca, _) = certificate("localhost");
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let test = async |settings: Value, name: &str, password: &str| {
        let body = json!({ "settings": settings, "username": name, "password": password });
        let res = app.call(Method::POST, TEST, Some(&admin), Some(body)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.body);
        assert!(!res.body.to_string().contains("secret"), "{}", res.body);
        res.body
    };

    for implicit in [true, false] {
        let people = vec![person("anna", "anna-secret", &["mbl"])];
        let dir = start(people, Some((tls.clone(), implicit))).await;
        let scheme = if implicit { "ldaps" } else { "ldap" };
        let at = |host: &str| format!("{scheme}://{host}:{}", dir.port);
        let settings = with(
            dir.settings(),
            json!({ "url": at("localhost"), "startTls": !implicit, "caCertificate": ca,
                "autoCreate": true, "adminGroups": ["mbl"] }),
        );
        let ok = test(settings.clone(), "anna", "anna-secret").await;
        assert_eq!(ok["problem"], Value::Null, "{ok}");
        assert_eq!(ok["person"]["account"], "anna");
        assert_eq!(ok["person"]["newAccount"], true);
        assert_eq!(ok["person"]["admin"], true);
        assert_eq!(ok["person"]["email"], "anna@example.com");
        // Testing changes nothing.
        let users = app.call(Method::GET, "/api/v1/users", Some(&admin), None).await;
        assert_eq!(users.body.as_array().unwrap().len(), 1);

        dir.binds();
        for wrong in [
            json!({ "caCertificate": other_ca }),
            json!({ "caCertificate": "" }),
            json!({ "url": at("127.0.0.1") }),
        ] {
            let res = test(with(settings.clone(), wrong), "anna", "anna-secret").await;
            assert_eq!(res["problem"], "certificate", "{res}");
        }
        assert!(dir.binds().is_empty(), "no password before the certificate is accepted");

        for (change, name, password, problem) in [
            (json!({ "bindPassword": "wrong" }), "anna", "anna-secret", json!("serviceAccount")),
            (json!({ "bindDn": "", "bindPassword": "" }), "anna", "", json!("search")),
            (json!({ "baseDn": "dc=missing" }), "anna", "", json!("search")),
            (json!({}), "nobody", "x", json!("userNotFound")),
            (json!({}), "anna", "wrong", json!("password")),
            (json!({ "allowedGroups": ["films"] }), "anna", "anna-secret", json!("notAllowed")),
            (json!({ "autoCreate": false }), "anna", "anna-secret", json!("noAccount")),
            (json!({}), "", "", Value::Null),
            (json!({ "bindPassword": "wrong" }), "", "", json!("serviceAccount")),
        ] {
            let res = test(with(settings.clone(), change.clone()), name, password).await;
            assert_eq!(res["problem"], problem, "{change} {res}");
        }
        dir.stop().await;
        let res = test(settings, "anna", "anna-secret").await;
        assert_eq!(res["problem"], "connect", "{res}");
    }

    // Something else than a directory answers: an error, and MBL goes on.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
            // Hanging up with something unread would make Windows throw the answer away.
            let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
        }
    });
    let settings = json!({ "url": format!("ldap://127.0.0.1:{port}"), "baseDn": "dc=x",
        "bindDn": "cn=x", "bindPassword": "y" });
    assert_eq!(test(settings, "", "").await["problem"], "protocol");
}

#[tokio::test]
async fn unsafe_settings_are_refused() {
    let dir = start(vec![], None).await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let base = dir.settings();
    for (change, words) in [
        (json!({ "url": "ldap://ldap.example.com" }), "unencrypted"),
        (json!({ "url": "https://ldap.example.com" }), "ldaps://"),
        (json!({ "url": "ldaps://user:pw@ldap.example.com" }), "ldaps://"),
        (json!({ "baseDn": "" }), "base DN"),
        (json!({ "userFilter": "(uid=anna)" }), "{username}"),
        (json!({ "userFilter": "(uid={username}" }), "filter"),
        (json!({ "dnTemplate": "{username}@example.com" }), "DN template"),
        (json!({ "bindPassword": "" }), "password"),
        (json!({ "caCertificate": "hello" }), "CERTIFICATE"),
        (json!({ "groupFilter": "(cn=x)" }), "group filter"),
    ] {
        let res = app.call(Method::PUT, LDAP, Some(&admin), Some(with(base.clone(), change))).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{words}: {}", res.body);
        assert!(res.body.to_string().contains(words), "{words}: {}", res.body);
    }
    // The stored password is not sent to another server than the one it was typed for.
    let saved = save(&app, &admin, base).await;
    let moved = with(saved, json!({ "url": "ldap://192.168.1.99" }));
    let res = app.call(Method::PUT, LDAP, Some(&admin), Some(moved.clone())).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = json!({ "settings": moved });
    let res = app.call(Method::POST, TEST, Some(&admin), Some(body)).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}
