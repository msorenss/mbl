use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mbl_core::UserId;
use mbl_db::repo::access::UserSecurityInfo;
use mbl_db::repo::users::{HomeLayoutRequest, UpdateUserPreferences, UserPreferences};
use mbl_service::{
    CreateUser, DeleteOwnAccountRequest, ProgressSyncRequest, ProgressSyncResponse, SetPinRequest,
    UpdateUser, UpdateUserPermissionsRequest, VerifyPinRequest,
};

use crate::dto::{CreateUserRequest, UpdateUserRequest, UserDto, UserProfileDto};
use crate::extract::{AdminUser, AuthUser};
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/users", get(list).post(create))
        .route("/api/v1/users/profiles", get(list_profiles))
        .route("/api/v1/users/me", axum::routing::delete(delete_own_account))
        .route("/api/v1/users/me/preferences", get(get_preferences).patch(update_preferences))
        .route("/api/v1/users/me/home-layout", put(update_home_layout))
        .route("/api/v1/users/me/progress/sync", post(sync_progress))
        .route("/api/v1/users/{id}", get(get_one).patch(update).delete(remove))
        .route("/api/v1/users/{id}/permissions", get(get_permissions).put(update_permissions))
        .route("/api/v1/users/{id}/pin", post(set_pin))
        .route("/api/v1/users/{id}/password-reset", post(reset_password))
        .route("/api/v1/users/{id}/totp/disable", post(disable_totp))
        .route("/api/v1/users/{id}/sign-out", post(sign_out))
        .route("/api/v1/users/{id}/pin/verify", post(verify_pin))
}

/// Upload offline playback progress; each entry applies only if newer than the server state.
#[utoipa::path(post, path = "/api/v1/users/me/progress/sync", tag = "users",
    operation_id = "sync_progress", request_body = ProgressSyncRequest,
    responses((status = 200, body = ProgressSyncResponse), (status = 400), (status = 401)))]
pub(crate) async fn sync_progress(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<ProgressSyncRequest>,
) -> Result<Json<ProgressSyncResponse>, ApiError> {
    Ok(Json(state.services.watch.sync_progress(&auth.actor, req).await?))
}

/// All users (admin).
#[utoipa::path(get, path = "/api/v1/users", tag = "users", operation_id = "list_users",
    responses((status = 200, body = Vec<UserDto>), (status = 403)))]
async fn list(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<Vec<UserDto>>, ApiError> {
    let users = state.services.users.list(&auth.actor).await?;
    let mut out = Vec::with_capacity(users.len());
    for user in users {
        let id = user.id;
        let mut dto: UserDto = user.into();
        let details = state.services.users.sign_in_details(&auth.actor, id).await?;
        dto.two_factor = Some(details.two_factor);
        dto.must_change_password = state.services.passwords.must_change(id).await?;
        dto.email_verified = details.email.as_ref().map(|_| details.email_verified);
        dto.email = details.email;
        out.push(dto);
    }
    Ok(Json(out))
}

/// Reset someone's password (admin): a temporary password they must change, or a one-time
/// link valid for 24 hours. Either way they are signed out everywhere.
#[utoipa::path(post, path = "/api/v1/users/{id}/password-reset", tag = "users", operation_id = "reset_user_password",
    params(("id" = i64, Path)),
    request_body = mbl_service::password::AdminPasswordReset,
    responses((status = 200, body = mbl_service::password::AdminPasswordResetResult), (status = 403), (status = 404), (status = 422)))]
pub(crate) async fn reset_password(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<UserId>,
    Json(req): Json<mbl_service::password::AdminPasswordReset>,
) -> Result<Json<mbl_service::password::AdminPasswordResetResult>, ApiError> {
    Ok(Json(state.services.passwords.admin_reset(&auth.actor, id, req).await?))
}

/// Turn off someone's two-factor authentication (admin), e.g. after a lost phone.
#[utoipa::path(post, path = "/api/v1/users/{id}/totp/disable", tag = "users", operation_id = "disable_user_totp",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 422)))]
pub(crate) async fn disable_totp(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<UserId>,
) -> Result<StatusCode, ApiError> {
    state.services.passwords.admin_disable_totp(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SignedOutEverywhere {
    /// How many sign-ins ended.
    pub sessions_ended: u64,
}

/// Sign someone else out on every device (admin), e.g. after a lost phone. Their password and
/// API tokens stay as they are.
#[utoipa::path(post, path = "/api/v1/users/{id}/sign-out", tag = "users", operation_id = "sign_out_user",
    params(("id" = i64, Path)),
    responses((status = 200, body = SignedOutEverywhere), (status = 403), (status = 404), (status = 422)))]
pub(crate) async fn sign_out(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<UserId>,
) -> Result<Json<SignedOutEverywhere>, ApiError> {
    let sessions_ended = state.services.users.sign_out_everywhere(&auth.actor, id).await?;
    Ok(Json(SignedOutEverywhere { sessions_ended }))
}

/// Create a user (admin).
#[utoipa::path(post, path = "/api/v1/users", tag = "users", operation_id = "create_user",
    request_body = CreateUserRequest,
    responses((status = 201, body = UserDto), (status = 403), (status = 409)))]
async fn create(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(req): Json<CreateUserRequest>,
) -> Result<(StatusCode, Json<UserDto>), ApiError> {
    let input = CreateUser {
        username: req.username,
        password: req.password,
        display_name: req.display_name,
        is_admin: req.is_admin,
        is_managed: req.is_managed,
        content_rating_ceiling: req.content_rating_ceiling,
        library_ids: req.library_ids,
    };
    let user = state.services.users.create(&auth.actor, input).await?;
    Ok((StatusCode::CREATED, Json(user.into())))
}

/// A user (admins, or the user themselves).
#[utoipa::path(get, path = "/api/v1/users/{id}", tag = "users", operation_id = "get_user",
    params(("id" = i64, Path)),
    responses((status = 200, body = UserDto), (status = 404)))]
async fn get_one(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<UserId>,
) -> Result<Json<UserDto>, ApiError> {
    Ok(Json(state.services.users.get(&auth.actor, id).await?.into()))
}

/// Update a user; only admins may change `isAdmin`.
#[utoipa::path(patch, path = "/api/v1/users/{id}", tag = "users", operation_id = "update_user",
    params(("id" = i64, Path)),
    request_body = UpdateUserRequest,
    responses((status = 200, body = UserDto), (status = 403), (status = 404)))]
async fn update(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<UserId>,
    Json(req): Json<UpdateUserRequest>,
) -> Result<Json<UserDto>, ApiError> {
    let patch = UpdateUser {
        display_name: req.display_name,
        password: req.password,
        current_password: req.current_password,
        is_admin: req.is_admin,
    };
    Ok(Json(state.services.users.update(&auth.actor, id, patch).await?.into()))
}

/// Delete a user (admin).
#[utoipa::path(delete, path = "/api/v1/users/{id}", tag = "users", operation_id = "delete_user",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
async fn remove(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<UserId>,
) -> Result<StatusCode, ApiError> {
    state.services.users.delete(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Permanently delete the caller's own account (password confirmation required).
///
/// Removes the account, all sessions and per-user data (watch state, preferences,
/// downloads, tokens). Managed profiles get 403; the last admin gets 409.
#[utoipa::path(delete, path = "/api/v1/users/me", tag = "users", operation_id = "delete_own_account",
    request_body = DeleteOwnAccountRequest,
    responses((status = 204), (status = 401), (status = 403), (status = 409)))]
async fn delete_own_account(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<DeleteOwnAccountRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.users.delete_self(&auth.actor, &req.password).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Household user profiles for the profile switcher (authenticated).
#[utoipa::path(get, path = "/api/v1/users/profiles", tag = "users", operation_id = "list_user_profiles",
    responses((status = 200, body = Vec<UserProfileDto>), (status = 401)))]
async fn list_profiles(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<Json<Vec<UserProfileDto>>, ApiError> {
    let profiles = state.services.users.list_profiles(&auth.actor).await?;
    Ok(Json(profiles.into_iter().map(Into::into).collect()))
}

/// Current user preferences (theme, accent, locale, subtitles, layout).
#[utoipa::path(get, path = "/api/v1/users/me/preferences", tag = "users", operation_id = "get_user_preferences",
    responses((status = 200, body = UserPreferences), (status = 401)))]
async fn get_preferences(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<Json<UserPreferences>, ApiError> {
    Ok(Json(state.services.users.get_preferences(&auth.actor).await?))
}

/// Update current user preferences.
#[utoipa::path(patch, path = "/api/v1/users/me/preferences", tag = "users", operation_id = "update_user_preferences",
    request_body = UpdateUserPreferences,
    responses((status = 200, body = UserPreferences), (status = 400), (status = 401)))]
async fn update_preferences(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(patch): Json<UpdateUserPreferences>,
) -> Result<Json<UserPreferences>, ApiError> {
    Ok(Json(state.services.users.update_preferences(&auth.actor, patch).await?))
}

/// Reorder home hubs layout.
#[utoipa::path(put, path = "/api/v1/users/me/home-layout", tag = "users", operation_id = "update_home_layout",
    request_body = HomeLayoutRequest,
    responses((status = 200, body = UserPreferences), (status = 400), (status = 401)))]
async fn update_home_layout(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<HomeLayoutRequest>,
) -> Result<Json<UserPreferences>, ApiError> {
    Ok(Json(state.services.users.update_home_layout(&auth.actor, req).await?))
}

/// User permissions (managed status, content rating ceiling, library access).
#[utoipa::path(get, path = "/api/v1/users/{id}/permissions", tag = "users", operation_id = "get_user_permissions",
    params(("id" = i64, Path)),
    responses((status = 200, body = UserSecurityInfo), (status = 403), (status = 404)))]
pub(crate) async fn get_permissions(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<UserId>,
) -> Result<Json<UserSecurityInfo>, ApiError> {
    Ok(Json(state.services.users.get_security_info(&auth.actor, id).await?))
}

/// Update user permissions (admin only).
#[utoipa::path(put, path = "/api/v1/users/{id}/permissions", tag = "users", operation_id = "update_user_permissions",
    params(("id" = i64, Path)),
    request_body = UpdateUserPermissionsRequest,
    responses((status = 200, body = UserSecurityInfo), (status = 403), (status = 404)))]
pub(crate) async fn update_permissions(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<UserId>,
    Json(req): Json<UpdateUserPermissionsRequest>,
) -> Result<Json<UserSecurityInfo>, ApiError> {
    Ok(Json(state.services.users.update_permissions(&auth.actor, id, req).await?))
}

/// Set or remove a numeric PIN for a profile (admin or self).
#[utoipa::path(post, path = "/api/v1/users/{id}/pin", tag = "users", operation_id = "set_user_pin",
    params(("id" = i64, Path)),
    request_body = SetPinRequest,
    responses((status = 204), (status = 403), (status = 404)))]
pub(crate) async fn set_pin(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<UserId>,
    Json(req): Json<SetPinRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.users.set_pin(&auth.actor, id, req.pin).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Verify numeric PIN for a profile.
#[utoipa::path(post, path = "/api/v1/users/{id}/pin/verify", tag = "users", operation_id = "verify_user_pin",
    params(("id" = i64, Path)),
    request_body = VerifyPinRequest,
    responses((status = 200, body = bool), (status = 401), (status = 404)))]
pub(crate) async fn verify_pin(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<UserId>,
    Json(req): Json<VerifyPinRequest>,
) -> Result<Json<bool>, ApiError> {
    state.pin_limiter.check(id.0)?;
    Ok(Json(state.services.users.verify_pin(&auth.actor, id, &req.pin).await?))
}
