//! Embedded web UI assets and SPA fallback handler.

use axum::http::header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../web/dist"]
pub struct WebAssets;

/// Requests no route took: Jellyfin's API (when on), then the web app.
pub async fn fallback(
    jellyfin: mbl_api::jellyfin::Jellyfin,
    req: axum::extract::Request,
) -> Response {
    match jellyfin.handle(req).await {
        Ok(response) => response,
        Err(req) => {
            let (parts, _) = (*req).into_parts();
            static_handler(parts.uri, parts.headers).await
        }
    }
}

/// Serve static assets embedded from `web/dist`, with SPA fallback to `index.html`
/// for browser navigations (requests accepting `text/html`).
pub async fn static_handler(uri: Uri, headers: HeaderMap) -> Response {
    let raw_path = uri.path().trim_start_matches('/');
    let path = if raw_path.is_empty() { "index.html" } else { raw_path };

    // 1. Try exact asset match
    if let Some(file) = WebAssets::get(path) {
        let content_type = if path.ends_with(".webmanifest") {
            "application/manifest+json; charset=utf-8".to_owned()
        } else {
            mime_guess::from_path(path).first_or_octet_stream().to_string()
        };
        let cache_control = if path == "sw.js" || path.ends_with(".html") {
            "no-cache"
        } else if path.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "public, max-age=3600"
        };
        return (
            [(CONTENT_TYPE, content_type.as_str()), (CACHE_CONTROL, cache_control)],
            file.data,
        )
            .into_response();
    }

    // 2. Reject API, health and MCP paths from falling back to index.html
    if raw_path.starts_with("api/") || raw_path == "health" || raw_path.starts_with("mcp") {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    }

    // 3. SPA fallback to index.html if navigating (Accept: text/html) or root
    let accepts_html = headers
        .get(ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.contains("text/html"))
        .unwrap_or(false);

    if accepts_html || path == "index.html" {
        return match WebAssets::get("index.html") {
            Some(index) => {
                ([(CONTENT_TYPE, "text/html; charset=utf-8")], index.data).into_response()
            }
            None => (StatusCode::NOT_FOUND, "Not found").into_response(),
        };
    }

    (StatusCode::NOT_FOUND, "Not found").into_response()
}
