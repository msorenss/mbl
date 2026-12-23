//! Single sign-on through OpenID Connect (see `mbl_service::oidc`).

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use mbl_service::oidc::{
    CallbackOutcome, LinkedIdentity, OidcLoginOption, OidcSettings, OidcTestResult,
    RedeemOidcRequest, STATE_COOKIE, StartOidcRequest, StartedOidc,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::error::ApiError;
use crate::extract::{AdminUser, AuthUser, SecureCookies, device_info};
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/oidc/providers", get(login_options))
        .route("/api/v1/auth/oidc/{id}/start", post(start))
        .route("/api/v1/auth/oidc/callback", get(callback))
        .route("/api/v1/auth/oidc/redeem", post(redeem))
        .route("/api/v1/users/me/oidc", get(linked))
        .route("/api/v1/users/me/oidc/{id}", delete(unlink))
        .route("/api/v1/system/oidc", get(settings).put(save))
        .route("/api/v1/system/oidc/test", post(test))
}

fn base(state: &AppState, headers: &HeaderMap, extensions: &axum::http::Extensions) -> String {
    mbl_service::http_base::request_base_url(headers, extensions, &state.info.listen.public_url)
        .unwrap_or_default()
}

fn state_cookie(value: &str, max_age: u64, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{STATE_COOKIE}={value}; Path=/api/v1/auth/oidc; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static(""))
}

pub(super) fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).find_map(|line| {
        line.split(';').find_map(|pair| {
            let (k, v) = pair.trim().split_once('=')?;
            (k == name).then(|| v.to_owned())
        })
    })
}

/// The sign-in buttons for the login page (public).
#[utoipa::path(get, path = "/api/v1/auth/oidc/providers", operation_id = "oidc_login_options", tag = "auth", security(),
    responses((status = 200, body = Vec<OidcLoginOption>)))]
pub async fn login_options(
    State(state): State<AppState>,
) -> Result<Json<Vec<OidcLoginOption>>, ApiError> {
    Ok(Json(state.services.oidc.login_options().await?))
}

/// Starts signing in with a provider, or linking it to the signed-in account (`link`).
/// Returns the address to send the browser to and sets a short state cookie (public).
#[utoipa::path(post, path = "/api/v1/auth/oidc/{id}/start", operation_id = "oidc_start", tag = "auth", security(),
    params(("id" = String, Path)), request_body = StartOidcRequest,
    responses((status = 200, body = StartedOidc), (status = 401), (status = 404), (status = 503)))]
pub async fn start(
    State(state): State<AppState>,
    Path(id): Path<String>,
    auth: Option<AuthUser>,
    headers: HeaderMap,
    extensions: axum::http::Extensions,
    SecureCookies(secure): SecureCookies,
    Json(req): Json<StartOidcRequest>,
) -> Result<Response, ApiError> {
    let base = base(&state, &headers, &extensions);
    let started =
        state.services.oidc.start(&id, req, auth.as_ref().map(|a| &a.actor), &base).await?;
    let cookie = state_cookie(&started.state, 600, secure);
    let mut response = Json(started).into_response();
    response.headers_mut().insert(header::SET_COOKIE, cookie);
    Ok(response)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct CallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

/// Where the provider sends the browser back (public). Redirects into the web app.
#[utoipa::path(get, path = "/api/v1/auth/oidc/callback", operation_id = "oidc_callback", tag = "auth", security(),
    params(CallbackQuery), responses((status = 303)))]
pub async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    SecureCookies(secure): SecureCookies,
    Query(q): Query<CallbackQuery>,
) -> Response {
    let outcome = state
        .services
        .oidc
        .callback(
            q.state.as_deref(),
            q.code.as_deref(),
            q.error.as_deref(),
            q.error_description.as_deref(),
            cookie(&headers, STATE_COOKIE).as_deref(),
        )
        .await;
    let location = match outcome {
        CallbackOutcome::SignedIn { code, next } => {
            let next: String = url_encode(&next);
            format!("/sso#code={code}&next={next}")
        }
        CallbackOutcome::Linked => "/account?section=security&sso=linked".into(),
        CallbackOutcome::Failed { reason, link: true, .. } => {
            format!("/account?section=security&sso_error={reason}")
        }
        CallbackOutcome::Failed { reason, invite: Some(code), .. } => {
            format!("/invite/{}?sso_error={reason}", url_encode(&code))
        }
        CallbackOutcome::Failed { reason, .. } => format!("/login?sso_error={reason}"),
    };
    let mut response = StatusCode::SEE_OTHER.into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::LOCATION,
        HeaderValue::from_str(&location).unwrap_or(HeaderValue::from_static("/login")),
    );
    headers.insert(header::SET_COOKIE, state_cookie("", 0, secure));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    response
}

fn url_encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OidcSession {
    pub token: String,
}

/// The web app trades the callback's one-time code for a session (public).
#[utoipa::path(post, path = "/api/v1/auth/oidc/redeem", operation_id = "oidc_redeem", tag = "auth", security(),
    request_body = RedeemOidcRequest, responses((status = 200, body = OidcSession), (status = 401)))]
pub async fn redeem(
    State(state): State<AppState>,
    headers: HeaderMap,
    SecureCookies(secure): SecureCookies,
    Json(req): Json<RedeemOidcRequest>,
) -> Result<Response, ApiError> {
    let device = device_info(&headers, None, None);
    let token = state.services.oidc.redeem(req.code.trim(), &device).await?;
    let cookie = super::auth::session_cookie_for(&token, secure);
    let mut response = Json(OidcSession { token }).into_response();
    response.headers_mut().insert(header::SET_COOKIE, cookie);
    Ok(response)
}

/// Provider accounts linked to my account.
#[utoipa::path(get, path = "/api/v1/users/me/oidc", operation_id = "oidc_linked", tag = "auth",
    responses((status = 200, body = Vec<LinkedIdentity>), (status = 401)))]
pub async fn linked(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<LinkedIdentity>>, ApiError> {
    Ok(Json(state.services.oidc.linked(&auth.actor).await?))
}

/// Unlinks a provider account from my account.
#[utoipa::path(delete, path = "/api/v1/users/me/oidc/{id}", operation_id = "oidc_unlink", tag = "auth",
    params(("id" = i64, Path)), responses((status = 204), (status = 404)))]
pub async fn unlink(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.services.oidc.unlink(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Single sign-on providers (administrators).
#[utoipa::path(get, path = "/api/v1/system/oidc", operation_id = "get_oidc_settings", tag = "system",
    responses((status = 200, body = OidcSettings), (status = 403)))]
pub async fn settings(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    headers: HeaderMap,
    extensions: axum::http::Extensions,
) -> Result<Json<OidcSettings>, ApiError> {
    let base = base(&state, &headers, &extensions);
    Ok(Json(state.services.oidc.settings(&auth.actor, &base).await?))
}

/// Saves the single sign-on providers. A removed provider's links are removed too.
#[utoipa::path(put, path = "/api/v1/system/oidc", operation_id = "save_oidc_settings", tag = "system", request_body = OidcSettings,
    responses((status = 200, body = OidcSettings), (status = 403), (status = 422)))]
pub async fn save(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    headers: HeaderMap,
    extensions: axum::http::Extensions,
    Json(req): Json<OidcSettings>,
) -> Result<Json<OidcSettings>, ApiError> {
    let base = base(&state, &headers, &extensions);
    Ok(Json(state.services.oidc.save(&auth.actor, req, &base).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TestOidcRequest {
    pub issuer: String,
}

/// Reads a provider's discovery document and keys (administrators).
#[utoipa::path(post, path = "/api/v1/system/oidc/test", operation_id = "test_oidc_issuer", tag = "system", request_body = TestOidcRequest,
    responses((status = 200, body = OidcTestResult), (status = 403), (status = 422), (status = 503)))]
pub async fn test(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(req): Json<TestOidcRequest>,
) -> Result<Json<OidcTestResult>, ApiError> {
    Ok(Json(state.services.oidc.test(&auth.actor, &req.issuer).await?))
}
