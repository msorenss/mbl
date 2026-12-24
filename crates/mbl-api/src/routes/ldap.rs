//! Sign-in through an LDAP directory: the administrator's settings (see `mbl_service::ldap`).
//! People sign in with the ordinary `POST /api/v1/auth/login`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mbl_core::UserId;
use mbl_service::ldap::{
    LdapAccount, LdapSettings, LdapTestResult, LinkLdapAccountRequest, TestLdapRequest,
};

use crate::error::ApiError;
use crate::extract::AdminUser;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/system/ldap", get(settings).put(save).delete(remove))
        .route("/api/v1/system/ldap/test", post(test))
        .route("/api/v1/system/ldap/accounts", get(accounts))
        .route("/api/v1/system/ldap/accounts/{id}", put(link).delete(unlink))
}

/// The LDAP directory (administrators). The service account's password is never returned.
#[utoipa::path(get, path = "/api/v1/system/ldap", operation_id = "get_ldap_settings", tag = "system",
    responses((status = 200, body = LdapSettings), (status = 403)))]
pub async fn settings(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<LdapSettings>, ApiError> {
    Ok(Json(state.services.ldap.settings(&auth.actor).await?))
}

/// Saves the LDAP directory (administrators).
#[utoipa::path(put, path = "/api/v1/system/ldap", operation_id = "save_ldap_settings", tag = "system", request_body = LdapSettings,
    responses((status = 200, body = LdapSettings), (status = 403), (status = 422)))]
pub async fn save(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(req): Json<LdapSettings>,
) -> Result<Json<LdapSettings>, ApiError> {
    Ok(Json(state.services.ldap.save(&auth.actor, req).await?))
}

/// Removes the LDAP directory and unties its accounts, which then need an MBL password.
#[utoipa::path(delete, path = "/api/v1/system/ldap", operation_id = "remove_ldap", tag = "system",
    responses((status = 204), (status = 403)))]
pub async fn remove(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<StatusCode, ApiError> {
    state.services.ldap.remove(&auth.actor).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Tries LDAP settings, saved or not, and shows how a person would sign in. Changes nothing.
#[utoipa::path(post, path = "/api/v1/system/ldap/test", operation_id = "test_ldap", tag = "system", request_body = TestLdapRequest,
    responses((status = 200, body = LdapTestResult), (status = 403), (status = 422)))]
pub async fn test(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(req): Json<TestLdapRequest>,
) -> Result<Json<LdapTestResult>, ApiError> {
    Ok(Json(state.services.ldap.test(&auth.actor, req).await?))
}

/// The MBL accounts tied to the directory (administrators).
#[utoipa::path(get, path = "/api/v1/system/ldap/accounts", operation_id = "list_ldap_accounts", tag = "system",
    responses((status = 200, body = Vec<LdapAccount>), (status = 403)))]
pub async fn accounts(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<Vec<LdapAccount>>, ApiError> {
    Ok(Json(state.services.ldap.accounts(&auth.actor).await?))
}

/// Ties an existing MBL account to a person in the directory, whose password it then uses.
/// Returns every tied account.
#[utoipa::path(put, path = "/api/v1/system/ldap/accounts/{id}", operation_id = "link_ldap_account", tag = "system",
    params(("id" = i64, Path, description = "The MBL user")), request_body = LinkLdapAccountRequest,
    responses((status = 200, body = Vec<LdapAccount>), (status = 403), (status = 404), (status = 409), (status = 422)))]
pub async fn link(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<UserId>,
    Json(req): Json<LinkLdapAccountRequest>,
) -> Result<Json<Vec<LdapAccount>>, ApiError> {
    Ok(Json(state.services.ldap.link(&auth.actor, id, &req.directory_name).await?))
}

/// Unties an MBL account from the directory; it then signs in with an MBL password.
#[utoipa::path(delete, path = "/api/v1/system/ldap/accounts/{id}", operation_id = "unlink_ldap_account", tag = "system",
    params(("id" = i64, Path, description = "The MBL user")),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn unlink(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<UserId>,
) -> Result<StatusCode, ApiError> {
    state.services.ldap.unlink(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
