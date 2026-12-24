//! Embedded web UI assets and SPA fallback handler.

use axum::http::header::{
    ACCEPT, CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../web/dist"]
pub struct WebAssets;

/// What the web app's page may load. It keeps the sign-in token where scripts can read it, so
/// the point is `script-src`: only MBL's own files, Google's Cast sender and Spotify's player
/// (fetched only when someone presses for it), and nothing written into the page.
///
/// - `www.gstatic.com` without a scheme follows the page's: Google's script fetches its own parts
///   over http on an http page.
/// - Pictures, streams and connections may go anywhere: covers from metadata services, a linked
///   server's streams, live TV.
/// - No `frame-ancestors`: Home Assistant shows MBL in a frame. No `upgrade-insecure-requests`:
///   servers at home are often plain http.
const PAGE_POLICY: &str = "default-src 'self'; \
    script-src 'self' www.gstatic.com/cv/js/sender/ www.gstatic.com/cast/sdk/ \
    www.gstatic.com/eureka/clank/ https://sdk.scdn.co/; \
    style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: blob: http: https:; \
    media-src 'self' data: blob: http: https:; \
    connect-src 'self' data: blob: http: https: ws: wss:; \
    font-src 'self' data:; \
    frame-src 'self' blob: https://sdk.scdn.co/; \
    worker-src 'self' blob:; \
    object-src 'none'; base-uri 'none'; form-action 'self'";

/// Adds the page's policy. Not to the Cast receiver, a page of its own that runs on the TV with
/// Google's receiver scripts and no sign-in.
fn secured(path: &str, mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if path.ends_with(".html") && !path.starts_with("cast-receiver/") {
        headers.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(PAGE_POLICY));
    }
    response
}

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
        let response =
            ([(CONTENT_TYPE, content_type.as_str()), (CACHE_CONTROL, cache_control)], file.data);
        return secured(path, response.into_response());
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
                let response = ([(CONTENT_TYPE, "text/html; charset=utf-8")], index.data);
                secured("index.html", response.into_response())
            }
            None => (StatusCode::NOT_FOUND, "Not found").into_response(),
        };
    }

    (StatusCode::NOT_FOUND, "Not found").into_response()
}
