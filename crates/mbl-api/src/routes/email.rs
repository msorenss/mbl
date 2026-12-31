//! Email: SMTP settings (admin), one's own address and sign-in codes, an admin setting
//! someone's address, and the public "forgot password" request.
use axum::extract::{Path, State};
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mbl_core::UserId;
use mbl_service::email::{
    EmailSettings, EmailTwoFactorRequest, ForgotPasswordRequest, MyEmail, SetEmailRequest,
    TestEmailRequest, UpdateEmailSettings, VerifyEmailRequest,
};

use crate::extract::{AdminUser, AuthUser};
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/system/email", get(get_email_settings).put(update_email_settings))
        .route("/api/v1/system/email/test", post(test_email))
        .route("/api/v1/users/me/email", get(my_email).put(set_my_email))
        .route("/api/v1/users/me/email/verify", post(verify_my_email))
        .route("/api/v1/users/me/email/resend", post(resend_verification))
        .route("/api/v1/users/me/email/two-factor", put(set_email_two_factor))
        .route("/api/v1/users/{id}/email", put(admin_set_email))
        .route("/api/v1/auth/forgot-password", post(forgot_password))
}

/// The mail server MBL sends from (admin); the password is never returned.
#[utoipa::path(get, path = "/api/v1/system/email", tag = "system", operation_id = "get_email_settings",
    responses((status = 200, body = EmailSettings), (status = 403)))]
pub(crate) async fn get_email_settings(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<EmailSettings>, ApiError> {
    Ok(Json(state.services.email.get_settings(&auth.actor).await?))
}

/// Save the mail server settings (admin). Leave out the password to keep the stored one.
#[utoipa::path(put, path = "/api/v1/system/email", tag = "system", operation_id = "update_email_settings",
    request_body = UpdateEmailSettings,
    responses((status = 200, body = EmailSettings), (status = 403), (status = 422)))]
pub(crate) async fn update_email_settings(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(req): Json<UpdateEmailSettings>,
) -> Result<Json<EmailSettings>, ApiError> {
    Ok(Json(state.services.email.update_settings(&auth.actor, req).await?))
}

/// Send a test message (admin).
#[utoipa::path(post, path = "/api/v1/system/email/test", tag = "system", operation_id = "test_email",
    request_body = TestEmailRequest,
    responses((status = 204), (status = 403), (status = 422), (status = 503, description = "Email is not set up, or the mail server refused")))]
pub(crate) async fn test_email(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(req): Json<TestEmailRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.email.test(&auth.actor, &req.to).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Your email address and whether sign-in asks for a code sent to it.
#[utoipa::path(get, path = "/api/v1/users/me/email", tag = "users", operation_id = "get_my_email",
    responses((status = 200, body = MyEmail), (status = 401)))]
pub(crate) async fn my_email(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<Json<MyEmail>, ApiError> {
    Ok(Json(state.services.email.my_email(&auth.actor).await?))
}

/// Set or remove your email address; a new one gets a confirmation code by email.
#[utoipa::path(put, path = "/api/v1/users/me/email", tag = "users", operation_id = "set_my_email",
    request_body = SetEmailRequest,
    responses((status = 200, body = MyEmail), (status = 409, description = "Another account uses it, or a code was just sent"), (status = 422), (status = 502), (status = 503)))]
pub(crate) async fn set_my_email(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<SetEmailRequest>,
) -> Result<Json<MyEmail>, ApiError> {
    Ok(Json(state.services.email.set_my_email(&auth.actor, req).await?))
}

/// Confirm your address with the emailed code.
#[utoipa::path(post, path = "/api/v1/users/me/email/verify", tag = "users", operation_id = "verify_my_email",
    request_body = VerifyEmailRequest,
    responses((status = 200, body = MyEmail), (status = 422, description = "Wrong or expired code")))]
pub(crate) async fn verify_my_email(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<VerifyEmailRequest>,
) -> Result<Json<MyEmail>, ApiError> {
    Ok(Json(state.services.email.verify_my_email(&auth.actor, &req.code).await?))
}

/// Send a new confirmation code.
#[utoipa::path(post, path = "/api/v1/users/me/email/resend", tag = "users", operation_id = "resend_email_verification",
    responses((status = 204), (status = 409, description = "A code was just sent"), (status = 422), (status = 502), (status = 503)))]
pub(crate) async fn resend_verification(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<StatusCode, ApiError> {
    state.services.email.resend_verification(&auth.actor).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Turn sign-in codes by email on or off (needs your password and a confirmed address).
#[utoipa::path(put, path = "/api/v1/users/me/email/two-factor", tag = "users", operation_id = "set_email_two_factor",
    request_body = EmailTwoFactorRequest,
    responses((status = 200, body = MyEmail), (status = 403), (status = 422), (status = 503)))]
pub(crate) async fn set_email_two_factor(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<EmailTwoFactorRequest>,
) -> Result<Json<MyEmail>, ApiError> {
    Ok(Json(state.services.email.set_my_two_factor(&auth.actor, req).await?))
}

/// Set or remove someone's email address (admin); it counts as confirmed.
#[utoipa::path(put, path = "/api/v1/users/{id}/email", tag = "users", operation_id = "set_user_email",
    params(("id" = i64, Path)),
    request_body = SetEmailRequest,
    responses((status = 204), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub(crate) async fn admin_set_email(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<UserId>,
    Json(req): Json<SetEmailRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.email.admin_set_email(&auth.actor, id, req).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Where a link in an email leads: the configured public address, this server's own address as
/// the request gives it, the address an admin chose, or the home network's.
async fn email_link_base(
    state: &AppState,
    headers: &HeaderMap,
    extensions: &Extensions,
) -> Result<String, ApiError> {
    let public = state.info.listen.public_url.trim().trim_end_matches('/');
    if public.starts_with("http://") || public.starts_with("https://") {
        return Ok(public.to_owned());
    }
    let requested = mbl_service::http_base::request_base_url(headers, extensions, "");
    let tailnet_name = if requested.as_deref().is_some_and(|r| r.contains(".ts.net")) {
        let status = state.services.remote.tailscale().get_status().await.ok();
        status.and_then(|s| s.magic_dns_name)
    } else {
        None
    };
    let known =
        state.services.email.link_base(requested.as_deref(), tailnet_name.as_deref()).await?;
    let port = state.info.listen.port;
    Ok(match known {
        Some(base) => base,
        None => {
            tracing::info!("no address chosen for links in emails; using the home network's");
            super::system::reachable_base(format!("http://localhost:{port}"), port).await
        }
    })
}

/// Ask for a password reset link by email. Answers 202 whether or not the account exists.
#[utoipa::path(post, path = "/api/v1/auth/forgot-password", tag = "auth", operation_id = "forgot_password", security(),
    request_body = ForgotPasswordRequest,
    responses((status = 202), (status = 422), (status = 503, description = "The server cannot send email")))]
pub(crate) async fn forgot_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Json(req): Json<ForgotPasswordRequest>,
) -> Result<StatusCode, ApiError> {
    let base = email_link_base(&state, &headers, &extensions).await?;
    state.services.email.forgot_password(&req.login, &base).await?;
    Ok(StatusCode::ACCEPTED)
}
