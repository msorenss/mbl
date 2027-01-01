//! Tailscale Funnel: MBL turns its own Serve entry on and off, and Funnel traffic is internet.

mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::TestApp;
use mbl_core::{Actor, UserId};
use mbl_db::repo::remote_policy::set_remote_setting;
use mbl_remote::tailscale::MockTailscaleTransport;
use mbl_remote::{BandwidthManager, NetworkClass, TailscaleClient};
use mbl_service::RemoteService;
use mbl_service::remote::TailscaleStep;
use serde_json::{Value, json};

const STATUS: &str = r#"{
    "BackendState": "Running",
    "Self": {
        "DNSName": "pi.tail1.ts.net.",
        "TailscaleIPs": ["100.64.0.1"],
        "CapMap": { "https": null, "funnel": null }
    },
    "Peer": {}
}"#;

#[tokio::test]
async fn funnel_is_turned_on_and_off_keeping_other_serve_entries() {
    let (_app, db, _) = TestApp::new_with_services().await;
    let mock = Arc::new(MockTailscaleTransport::default());
    *mock.status_response.write().await = Some(STATUS.into());
    let other = json!({
        "TCP": { "22": { "TCPForward": "127.0.0.1:22" } },
    });
    *mock.serve_config.write().await = Some(other.to_string());
    let remote = RemoteService::new(
        db,
        Arc::new(TailscaleClient::new(mock.clone())),
        Arc::new(BandwidthManager::new(20_000)),
    );
    let admin = Actor::admin(UserId(1));

    let status = remote.funnel_status(&admin, 8420).await.unwrap();
    assert!(status.tailscale_running && status.https_allowed && status.funnel_allowed);
    assert!(!status.enabled);
    assert_eq!(status.problem, None);

    let on = remote.set_funnel(&admin, 8420, true).await.unwrap();
    assert!(on.enabled);
    assert_eq!(on.url.as_deref(), Some("https://pi.tail1.ts.net"));
    let posted = mock.posted_serve_configs.read().await.clone();
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].0.as_deref(), Some("\"etag-1\""));
    let config: Value = serde_json::from_str(&posted[0].1).unwrap();
    assert_eq!(config["TCP"]["22"], other["TCP"]["22"]);
    assert_eq!(
        config["Web"]["pi.tail1.ts.net:443"]["Handlers"]["/"]["Proxy"],
        "http://127.0.0.1:8420"
    );
    assert_eq!(config["AllowFunnel"]["pi.tail1.ts.net:443"], true);

    // Turning it on again writes nothing; off restores the other entries.
    remote.set_funnel(&admin, 8420, true).await.unwrap();
    assert_eq!(mock.posted_serve_configs.read().await.len(), 1);
    let off = remote.set_funnel(&admin, 8420, false).await.unwrap();
    assert!(!off.enabled);
    let last: Value =
        serde_json::from_str(&mock.posted_serve_configs.read().await.last().unwrap().1).unwrap();
    assert_eq!(last, other);

    // Only administrators.
    let viewer = Actor { is_admin: false, ..Actor::admin(UserId(2)) };
    assert!(remote.funnel_status(&viewer, 8420).await.is_err());
    assert!(remote.set_funnel(&viewer, 8420, true).await.is_err());

    // Without the funnel attribute the page says what to do.
    *mock.status_response.write().await = Some(STATUS.replace(", \"funnel\": null", ""));
    let status = remote.funnel_status(&admin, 8420).await.unwrap();
    assert!(!status.funnel_allowed);
    assert!(status.problem.unwrap().contains("funnel attribute"));
    let posted = mock.posted_serve_configs.read().await.len();
    let refused = remote.set_funnel(&admin, 8420, true).await.unwrap_err();
    assert!(refused.to_string().contains("funnel attribute"));
    assert_eq!(mock.posted_serve_configs.read().await.len(), posted);
}

#[tokio::test]
async fn signing_in_with_tailscale_needs_the_setting_and_the_tailnet() {
    let (_app, db, services) = TestApp::new_with_services().await;
    let mock = Arc::new(MockTailscaleTransport::default());
    *mock.whois_response.write().await = Some(
        json!({
            "UserProfile": { "LoginName": "kim@example.com", "DisplayName": "Kim" },
            "Node": { "ComputedName": "phone", "Addresses": ["100.64.0.7/32"] },
        })
        .to_string(),
    );
    let remote = RemoteService::new(
        db.clone(),
        Arc::new(TailscaleClient::new(mock)),
        Arc::new(BandwidthManager::new(20_000)),
    );
    let phone = "100.64.0.7".parse().unwrap();
    assert_eq!(remote.tailnet_identity(NetworkClass::Tailnet, phone).await.unwrap(), None);
    set_remote_setting(&db, "tailscale_auth_enabled", "true").await.unwrap();
    // Funnel and proxies MBL does not know are the internet, whatever address they give.
    assert_eq!(remote.tailnet_identity(NetworkClass::Wan, phone).await.unwrap(), None);
    let kim = remote.tailnet_identity(NetworkClass::Tailnet, phone).await.unwrap().unwrap();
    let device = mbl_service::auth::DeviceInfo::default();
    let first = services.auth.login_tailscale(kim.clone(), &device).await.unwrap();
    assert_eq!((first.user.display_name.as_str(), first.user.is_admin), ("Kim", false));
    let again = services.auth.login_tailscale(kim, &device).await.unwrap();
    assert_eq!(again.user.id, first.user.id);
}

#[tokio::test]
async fn tailscale_is_set_up_from_mbl() {
    let (_app, db, _) = TestApp::new_with_services().await;
    let mock = Arc::new(MockTailscaleTransport::default());
    let remote = RemoteService::new(
        db,
        Arc::new(TailscaleClient::new(mock.clone())),
        Arc::new(BandwidthManager::new(20_000)),
    );
    let admin = Actor::admin(UserId(1));
    let viewer = Actor { is_admin: false, ..Actor::admin(UserId(2)) };
    assert!(remote.start_tailscale(&viewer, 8420).await.is_err());

    *mock.status_response.write().await =
        Some(json!({ "BackendState": "NeedsLogin", "AuthURL": "" }).to_string());
    *mock.status_after_login.write().await = Some(
        json!({ "BackendState": "NeedsLogin", "AuthURL": "https://login.example.com/a/1" })
            .to_string(),
    );
    let setup = remote.tailscale_setup(&admin, 8420).await.unwrap();
    assert_eq!((setup.step, setup.auth_url), (TailscaleStep::SignIn, None));
    let setup = remote.start_tailscale(&admin, 8420).await.unwrap();
    assert_eq!(setup.auth_url.as_deref(), Some("https://login.example.com/a/1"));
    let changes = mock.changes.read().await.clone();
    let asked: Vec<&str> = changes.iter().map(|c| c.1.as_str()).collect();
    assert_eq!(asked, ["/localapi/v0/prefs", "/localapi/v0/login-interactive"]);
    let prefs: Value = serde_json::from_str(&changes[0].2).unwrap();
    // Only this is changed; the person's other settings are not mentioned.
    assert_eq!((&prefs["WantRunning"], &prefs["WantRunningSet"]), (&json!(true), &json!(true)));
    assert_eq!(prefs["ForceDaemonSet"].as_bool(), cfg!(windows).then_some(true));

    // An address that is not HTTPS never reaches the browser.
    *mock.status_response.write().await =
        Some(json!({ "BackendState": "NeedsLogin", "AuthURL": "javascript:x" }).to_string());
    assert_eq!(remote.tailscale_setup(&admin, 8420).await.unwrap().auth_url, None);

    *mock.status_response.write().await = Some(STATUS.into());
    let setup = remote.tailscale_setup(&admin, 8420).await.unwrap();
    assert_eq!(setup.step, TailscaleStep::Running);
    assert_eq!(setup.address.as_deref(), Some("http://pi.tail1.ts.net:8420"));
    assert!(!setup.https_allowed && !setup.magic_dns);
    assert_eq!(setup.stops_at_sign_out, cfg!(windows));
    // Already signed in: starting it again asks for no new sign-in.
    remote.start_tailscale(&admin, 8420).await.unwrap();
    assert_eq!(mock.changes.read().await.len(), 3);
}

#[tokio::test]
async fn requests_through_funnel_count_as_internet() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let request = |funnel: bool| {
        let mut builder = Request::builder()
            .method(Method::GET)
            .uri("/api/v1/system/remote-status")
            .header("authorization", format!("Bearer {admin}"));
        if funnel {
            builder = builder.header("tailscale-funnel-request", "?1");
        }
        builder.body(Body::empty()).unwrap()
    };
    assert_eq!(app.send(request(false)).await.status, StatusCode::OK);
    // Administration stays closed to the internet (admin pages are home network/tailnet only).
    assert_eq!(app.send(request(true)).await.status, StatusCode::FORBIDDEN);
}
