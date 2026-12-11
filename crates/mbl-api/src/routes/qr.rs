//! QR codes: one for a waiting Quick-Connect code (scan it with a signed-in phone to approve
//! the device) and one for any short text a signed-in person needs scanned (an authenticator
//! app's `otpauth://` address).
use axum::extract::{Query, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use crate::extract::AuthUser;
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/quick-connect/qr", get(quick_connect_qr))
        .route("/api/v1/qr", post(qr_code))
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct QuickConnectQrQuery {
    /// The six-digit code shown on the device waiting to sign in.
    pub code: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct QrRequest {
    /// The text to encode, at most 1024 characters.
    pub text: String,
}

fn svg_response(svg: String) -> Response {
    let mut response = svg.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/svg+xml"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    response
}

/// A QR code with this server's approval link for a waiting Quick-Connect code
/// (`/connect?code=…`). Scanning it with a signed-in phone opens the approval page.
#[utoipa::path(get, path = "/api/v1/auth/quick-connect/qr", tag = "auth", operation_id = "quick_connect_qr", security(),
    params(QuickConnectQrQuery),
    responses((status = 200, content_type = "image/svg+xml", body = String), (status = 404, description = "Unknown, approved or expired code")))]
pub(crate) async fn quick_connect_qr(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Query(query): Query<QuickConnectQrQuery>,
) -> Result<Response, ApiError> {
    let code = query.code.trim();
    if code.len() != 6
        || !code.bytes().all(|b| b.is_ascii_digit())
        || !state.services.intelligence.quick_connect_is_pending(code).await?
    {
        return Err(mbl_core::Error::NotFound.into());
    }
    let base = mbl_service::http_base::request_base_url(
        &headers,
        &extensions,
        &state.info.listen.public_url,
    )
    .unwrap_or_else(|| format!("http://localhost:{}", state.info.listen.port));
    let base = crate::routes::system::reachable_base(base, state.info.listen.port).await;
    let link = format!("{}/connect?code={code}", base.trim_end_matches('/'));
    Ok(svg_response(mbl_service::qr::svg(&link)?))
}

/// Any short text as a QR code, e.g. the `otpauth://` address when setting up an
/// authenticator app. Made on the server so the secret never leaves it for a QR service.
#[utoipa::path(post, path = "/api/v1/qr", tag = "auth", operation_id = "make_qr_code",
    request_body = QrRequest,
    responses((status = 200, content_type = "image/svg+xml", body = String), (status = 401), (status = 422)))]
pub(crate) async fn qr_code(
    AuthUser(_auth): AuthUser,
    Json(req): Json<QrRequest>,
) -> Result<Response, ApiError> {
    Ok(svg_response(mbl_service::qr::svg(&req.text)?))
}
