//! Tailscale Funnel: MBL turns its own Serve entry on and off, and Funnel traffic is internet.

mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::TestApp;
use mbl_core::{Actor, UserId};
use mbl_remote::tailscale::MockTailscaleTransport;
use mbl_remote::{BandwidthManager, TailscaleClient};
use mbl_service::RemoteService;
use serde_json::{Value, json};

const STATUS: &str = r#"{
    "BackendState": "Running",
    "Self": {
        "DNSName": "pi.tail1.ts.net.",
        "TailscaleIPs": ["100.64.0.1"],
        "CapMap": { "https": null, "https://tailscale.com/cap/funnel": null }
    },
    "Peer": {}
}"#;

#[tokio::test]
async fn funnel_is_turned_on_and_off_keeping_other_serve_entries() {
    let (_, db, _) = TestApp::new_with_services().await;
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
    *mock.status_response.write().await =
        Some(STATUS.replace(", \"https://tailscale.com/cap/funnel\": null", ""));
    let status = remote.funnel_status(&admin, 8420).await.unwrap();
    assert!(!status.funnel_allowed);
    assert!(status.problem.unwrap().contains("funnel attribute"));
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
