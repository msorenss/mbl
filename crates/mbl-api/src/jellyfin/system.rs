//! Server information, ping, branding and display preferences.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, header};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};

use super::auth::JfUser;
use crate::AppState;

/// The Jellyfin version this layer was checked against; clients use it to pick features.
pub const JELLYFIN_VERSION: &str = "10.11.0";

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/system/info/public", get(public_info))
        .route("/system/info", get(info))
        .route("/system/ping", get(ping).post(ping))
        .route("/system/endpoint", get(endpoint))
        .route("/branding/configuration", get(branding))
        .route("/branding/css", get(css))
        .route("/branding/css.css", get(css))
        .route("/displaypreferences/{id}", get(display_preferences).post(saved))
}

fn local_address(state: &AppState, headers: &HeaderMap) -> String {
    let public = state.info.listen.public_url.trim_end_matches('/');
    if !public.is_empty() {
        return public.to_owned();
    }
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("localhost");
    format!("http://{host}")
}

fn public(state: &AppState, headers: &HeaderMap) -> Value {
    json!({
        "LocalAddress": local_address(state, headers),
        "ServerName": format!("{} (MBL)", hostname()),
        "Version": JELLYFIN_VERSION,
        "ProductName": "Jellyfin Server",
        "OperatingSystem": state.info.os,
        "Id": state.info.server_id,
        "StartupWizardCompleted": true
    })
}

fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_else(|| "MBL".into())
}

async fn public_info(State(state): State<AppState>, headers: HeaderMap) -> Json<Value> {
    Json(public(&state, &headers))
}

async fn info(State(state): State<AppState>, headers: HeaderMap, _auth: JfUser) -> Json<Value> {
    let mut v = public(&state, &headers);
    let extra = json!({
        "OperatingSystemDisplayName": state.info.os,
        "HasPendingRestart": false,
        "IsShuttingDown": false,
        "SupportsLibraryMonitor": true,
        "WebSocketPortNumber": state.info.listen.port,
        "CompletedInstallations": [],
        "CanSelfRestart": false,
        "CanLaunchWebBrowser": false,
        "HasUpdateAvailable": false,
        "SystemArchitecture": state.info.arch,
        "PackageName": "mbl",
        "CastReceiverApplications": []
    });
    if let (Some(base), Some(add)) = (v.as_object_mut(), extra.as_object()) {
        base.extend(add.clone());
    }
    Json(v)
}

async fn ping() -> Json<&'static str> {
    Json("Jellyfin Server")
}

async fn endpoint(_auth: JfUser) -> Json<Value> {
    Json(json!({ "IsLocal": true, "IsInNetwork": true }))
}

async fn branding() -> Json<Value> {
    Json(json!({ "LoginDisclaimer": "", "CustomCss": "", "SplashscreenEnabled": false }))
}

async fn css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css")], "")
}

async fn display_preferences(_auth: JfUser, Path(id): Path<String>) -> Json<Value> {
    Json(json!({
        "Id": id,
        "SortBy": "SortName",
        "RememberIndexing": false,
        "PrimaryImageHeight": 250,
        "PrimaryImageWidth": 250,
        "CustomPrefs": {},
        "ScrollDirection": "Horizontal",
        "ShowBackdrop": true,
        "RememberSorting": false,
        "SortOrder": "Ascending",
        "ShowSidebar": false,
        "Client": "emby"
    }))
}

async fn saved(_auth: JfUser) -> axum::http::StatusCode {
    axum::http::StatusCode::NO_CONTENT
}
