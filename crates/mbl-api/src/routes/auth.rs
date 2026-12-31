use axum::extract::{Path, Query, State};
use axum::http::header::{HeaderMap, SET_COOKIE};
use axum::http::{Extensions, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use mbl_auth::totp::TotpSetup;
use mbl_core::SessionId;
use mbl_db::repo::mcp::ApiTokenInfo;
use mbl_service::{
    CreateApiTokenRequest, CreatedApiToken, LoginResult, RegisterInviteRequest, VerifyPinRequest,
};

use crate::dto::{LoginRequest, LoginResponse, SessionDto, UserDto};
use crate::extract::{
    AuthUser, ClientNetwork, RemoteClientIp, SESSION_COOKIE, SecureCookies, client_ip, device_info,
};
use crate::{ApiError, AppState};

const COOKIE_MAX_AGE_SECS: u64 = 30 * 24 * 60 * 60;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/logout", post(logout))
        .route("/api/v1/auth/me", get(me))
        .route("/api/v1/auth/sessions", get(list_sessions))
        .route("/api/v1/auth/sessions/{id}", delete(revoke_session))
        .route("/api/v1/auth/tokens", post(create_token).get(list_tokens))
        .route("/api/v1/auth/tokens/{id}", delete(revoke_token))
        .route("/api/v1/auth/totp/setup", post(totp_setup))
        .route("/api/v1/auth/totp/verify", post(totp_verify))
        .route("/api/v1/auth/totp/disable", post(totp_disable))
        .route("/api/v1/auth/password", post(change_password))
        .route(
            "/api/v1/auth/password-reset/{code}",
            get(password_reset_info).post(redeem_password_reset),
        )
        .route("/api/v1/auth/register-invite", post(register_invite))
        .route("/api/v1/auth/tailscale", get(tailscale_sign_in).post(login_tailscale))
        .route("/api/v1/auth/switch-profile", post(switch_profile))
}

/// Switch to a managed profile.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SwitchProfileRequest {
    pub user_id: mbl_core::UserId,
    /// Required when the profile has a PIN.
    #[serde(default)]
    pub pin: Option<String>,
}

/// Switch this device to a managed profile, using its PIN when one is set. Ends the current
/// session; full accounts sign in with their password instead (422).
#[utoipa::path(post, path = "/api/v1/auth/switch-profile", tag = "auth",
    request_body = SwitchProfileRequest,
    responses((status = 200, body = LoginResponse), (status = 422), (status = 429)))]
async fn switch_profile(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    SecureCookies(secure): SecureCookies,
    headers: HeaderMap,
    Json(req): Json<SwitchProfileRequest>,
) -> Result<Response, ApiError> {
    state.pin_limiter.check(req.user_id.0)?;
    let device = device_info(&headers, None, None);
    let result =
        state.services.auth.switch_profile(&auth, req.user_id, req.pin.as_deref(), &device).await?;
    Ok(login_response(StatusCode::OK, result, secure))
}

/// Log in; returns a bearer token and sets the session cookie.
#[utoipa::path(post, path = "/api/v1/auth/login", tag = "auth", security(),
    request_body = LoginRequest,
    responses((status = 200, body = LoginResponse), (status = 401), (status = 403), (status = 429)))]
async fn login(
    State(state): State<AppState>,
    extensions: Extensions,
    ClientNetwork(net): ClientNetwork,
    SecureCookies(secure): SecureCookies,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    state.login_limiter.check(&client_ip(&extensions), &req.username)?;
    let device = device_info(&headers, req.device_name, req.client_name);
    let result = state
        .services
        .auth
        .login_explained(
            &req.username,
            &req.password,
            req.totp_code.as_deref(),
            &device,
            net.is_wan(),
        )
        .await;
    match result {
        Ok(result) => Ok(login_response(StatusCode::OK, result, secure)),
        Err((error, reason)) => {
            tracing::warn!(username = %req.username, ip = %client_ip(&extensions), reason, "failed login");
            let mut response = ApiError(error).into_response();
            // The reason is only set once the password was correct, or when the directory (LDAP)
            // is down for every name, so it reveals nothing about whether a name exists.
            if let Some(reason) = reason {
                response
                    .headers_mut()
                    .insert("x-mbl-login-reason", HeaderValue::from_static(reason));
            }
            Ok(response)
        }
    }
}

/// Build the token response and set the session cookie.
pub(crate) fn login_response(status: StatusCode, result: LoginResult, secure: bool) -> Response {
    let cookie = session_cookie(&result.token, COOKIE_MAX_AGE_SECS, secure);
    let mut user: crate::dto::UserDto = result.user.into();
    user.must_change_password = result.must_change_password;
    let body = LoginResponse { token: result.token, user };
    (status, [(SET_COOKIE, cookie)], Json(body)).into_response()
}

/// The session cookie for a token handed out some other way (Quick Connect), so a browser
/// signed in like that can load images, which send the cookie rather than the bearer token.
pub(crate) fn session_cookie_for(token: &str, secure: bool) -> HeaderValue {
    session_cookie(token, COOKIE_MAX_AGE_SECS, secure)
}

fn session_cookie(value: &str, max_age_secs: u64, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    let cookie = format!(
        "{SESSION_COOKIE}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}{secure}"
    );
    // Tokens are base64url, so the cookie is always a valid header value.
    HeaderValue::from_str(&cookie).unwrap_or_else(|_| HeaderValue::from_static(""))
}

/// End the current session.
#[utoipa::path(post, path = "/api/v1/auth/logout", tag = "auth",
    responses((status = 204)))]
async fn logout(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    SecureCookies(secure): SecureCookies,
) -> Result<Response, ApiError> {
    state.services.auth.logout(auth.session_id).await?;
    let cookie = session_cookie("", 0, secure);
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, cookie)]).into_response())
}

/// The current user.
#[utoipa::path(get, path = "/api/v1/auth/me", tag = "auth",
    responses((status = 200, body = UserDto)))]
async fn me(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<Json<UserDto>, ApiError> {
    let mut user: UserDto = state.services.auth.me(&auth.actor).await?.into();
    user.must_change_password = state.services.passwords.must_change(auth.actor.user_id).await?;
    Ok(Json(user))
}

/// The current user's sessions.
#[utoipa::path(get, path = "/api/v1/auth/sessions", tag = "auth",
    responses((status = 200, body = Vec<SessionDto>)))]
async fn list_sessions(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<Json<Vec<SessionDto>>, ApiError> {
    let sessions = state.services.auth.list_sessions(&auth.actor).await?;
    Ok(Json(sessions.into_iter().map(|s| SessionDto::new(s, auth.session_id)).collect()))
}

/// Revoke one of the current user's sessions.
#[utoipa::path(delete, path = "/api/v1/auth/sessions/{id}", tag = "auth",
    params(("id" = i64, Path)), responses((status = 204), (status = 404)))]
async fn revoke_session(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<SessionId>,
) -> Result<StatusCode, ApiError> {
    state.services.auth.revoke_session(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Mint a new scoped API / MCP token. The plaintext token is returned only once.
#[utoipa::path(post, path = "/api/v1/auth/tokens", tag = "auth",
    request_body = CreateApiTokenRequest,
    responses(
        (status = 201, body = CreatedApiToken),
        (status = 403, description = "Requested scopes exceed user permissions"),
        (status = 422, description = "Invalid token request"),
    ))]
async fn create_token(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<CreateApiTokenRequest>,
) -> Result<(StatusCode, Json<CreatedApiToken>), ApiError> {
    let created = state.services.auth.create_api_token(&auth.actor, req).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
pub struct ListTokensParams {
    pub all: Option<bool>,
}

/// List active API tokens owned by the current user (or all tokens across users if admin and ?all=true).
#[utoipa::path(get, path = "/api/v1/auth/tokens", tag = "auth",
    params(("all" = Option<bool>, Query, description = "List tokens across all users (admin only)")),
    responses((status = 200, body = Vec<ApiTokenInfo>)))]
async fn list_tokens(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Query(params): Query<ListTokensParams>,
) -> Result<Json<Vec<ApiTokenInfo>>, ApiError> {
    let tokens = if params.all == Some(true) && auth.actor.is_admin {
        state.services.auth.list_all_api_tokens(&auth.actor).await?
    } else {
        state.services.auth.list_api_tokens(&auth.actor).await?
    };
    Ok(Json(tokens))
}

/// Revoke an API token.
#[utoipa::path(delete, path = "/api/v1/auth/tokens/{id}", tag = "auth",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 404)))]
async fn revoke_token(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.services.auth.revoke_api_token(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Set up TOTP 2FA: generates new secret and otpauth URI.
#[utoipa::path(post, path = "/api/v1/auth/totp/setup", tag = "auth",
    responses((status = 200, body = TotpSetup), (status = 401), (status = 409)))]
pub(crate) async fn totp_setup(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<Json<TotpSetup>, ApiError> {
    Ok(Json(state.services.auth.totp_setup(&auth.actor).await?))
}

/// Verify and enable TOTP 2FA.
#[utoipa::path(post, path = "/api/v1/auth/totp/verify", tag = "auth",
    request_body = VerifyPinRequest,
    responses((status = 200, body = bool), (status = 400), (status = 401)))]
pub(crate) async fn totp_verify(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<VerifyPinRequest>,
) -> Result<Json<bool>, ApiError> {
    Ok(Json(state.services.auth.totp_verify(&auth.actor, &req.pin).await?))
}

/// Turn off TOTP 2FA for the current user, with the password or a current code as proof.
#[utoipa::path(post, path = "/api/v1/auth/totp/disable", tag = "auth",
    request_body = mbl_service::password::DisableTotpRequest,
    responses((status = 204), (status = 401), (status = 422, description = "Missing or wrong proof")))]
pub(crate) async fn totp_disable(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<mbl_service::password::DisableTotpRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.passwords.disable_own_totp(&auth.actor, req).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Change your own password; your other devices are signed out.
#[utoipa::path(post, path = "/api/v1/auth/password", tag = "auth", operation_id = "change_password",
    request_body = mbl_service::password::ChangePasswordRequest,
    responses((status = 204), (status = 401), (status = 422, description = "Wrong current password or a weak new one")))]
pub(crate) async fn change_password(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<mbl_service::password::ChangePasswordRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.passwords.change_own(&auth.actor, auth.session_id, req).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Who a password reset link is for.
#[utoipa::path(get, path = "/api/v1/auth/password-reset/{code}", tag = "auth", operation_id = "password_reset_info", security(),
    params(("code" = String, Path)),
    responses((status = 200, body = mbl_service::password::PasswordResetInfo), (status = 404, description = "Unknown, used or expired")))]
pub(crate) async fn password_reset_info(
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<Json<mbl_service::password::PasswordResetInfo>, ApiError> {
    Ok(Json(state.services.passwords.reset_info(&code).await?))
}

/// Set a new password with a one-time reset link; every session of the account ends.
#[utoipa::path(post, path = "/api/v1/auth/password-reset/{code}", tag = "auth", operation_id = "redeem_password_reset", security(),
    params(("code" = String, Path)),
    request_body = mbl_service::password::NewPasswordRequest,
    responses((status = 204), (status = 404, description = "Unknown, used or expired"), (status = 422)))]
pub(crate) async fn redeem_password_reset(
    State(state): State<AppState>,
    Path(code): Path<String>,
    Json(req): Json<mbl_service::password::NewPasswordRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.passwords.redeem(&code, &req.password).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Register a new account using an invite code.
#[utoipa::path(post, path = "/api/v1/auth/register-invite", tag = "auth", security(),
    request_body = RegisterInviteRequest,
    responses((status = 201, body = LoginResponse), (status = 400)))]
pub(crate) async fn register_invite(
    State(state): State<AppState>,
    SecureCookies(secure): SecureCookies,
    headers: HeaderMap,
    Json(req): Json<RegisterInviteRequest>,
) -> Result<Response, ApiError> {
    let device = device_info(&headers, None, None);
    let result = state.services.auth.register_invite(req, &device).await?;
    Ok(login_response(StatusCode::CREATED, result, secure))
}

/// Who the caller is on the tailnet, when they can sign in that way.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleSignIn {
    /// Their name in Tailscale; `null` when this caller cannot sign in with Tailscale.
    pub name: Option<String>,
}

/// Whether the caller can sign in with their Tailscale identity.
#[utoipa::path(get, path = "/api/v1/auth/tailscale", tag = "auth",
    operation_id = "tailscale_sign_in", security(),
    responses((status = 200, body = TailscaleSignIn)))]
pub(crate) async fn tailscale_sign_in(
    State(state): State<AppState>,
    ClientNetwork(network): ClientNetwork,
    client: RemoteClientIp,
) -> Json<TailscaleSignIn> {
    let identity = match client.0.parse() {
        Ok(ip) => state.services.remote.tailnet_identity(network, ip).await.unwrap_or_default(),
        Err(_) => None,
    };
    Json(TailscaleSignIn { name: identity.map(|i| i.display_name) })
}

/// Log in via Tailscale identity (opt-in; only from the tailnet).
#[utoipa::path(post, path = "/api/v1/auth/tailscale", tag = "auth", security(),
    responses((status = 200, body = LoginResponse), (status = 403), (status = 503)))]
pub(crate) async fn login_tailscale(
    State(state): State<AppState>,
    ClientNetwork(network): ClientNetwork,
    client: RemoteClientIp,
    SecureCookies(secure): SecureCookies,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let ip = client.0.parse().map_err(|_| mbl_core::Error::Forbidden)?;
    let identity = state
        .services
        .remote
        .tailnet_identity(network, ip)
        .await?
        .ok_or(mbl_core::Error::Forbidden)?;

    let device = device_info(&headers, None, None);
    let result = state.services.auth.login_tailscale(identity, &device).await?;
    Ok(login_response(StatusCode::OK, result, secure))
}
