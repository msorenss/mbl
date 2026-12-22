//! The online sources built into MBL (WebDrama): on/off and settings.

use axum::extract::{Path as AxumPath, State};
use axum::routing::get;
use axum::{Json, Router};
use mbl_core::plugins::{PluginConfig, PluginManifest};
use serde::Deserialize;
use utoipa::ToSchema;

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::state::AppState;

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePluginConfigRequest {
    pub enabled: bool,
    #[serde(default)]
    pub settings: serde_json::Value,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/plugins", get(list_plugins))
        .route("/api/v1/plugins/{id}", get(get_plugin).patch(update_plugin_config))
}

#[utoipa::path(
    get,
    path = "/api/v1/plugins",
    responses(
        (status = 200, description = "The online sources built into MBL", body = Vec<PluginManifest>),
        (status = 401, description = "Unauthorized"),
    ),
    security(("bearer_auth" = []))
)]
async fn list_plugins(
    _auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<PluginManifest>>, ApiError> {
    let manifests = state.services.plugins.list_plugins().await?;
    Ok(Json(manifests))
}

#[utoipa::path(
    get,
    path = "/api/v1/plugins/{id}",
    params(("id" = String, Path, description = "Plugin identifier (webdrama)")),
    responses(
        (status = 200, description = "Plugin configuration and status", body = PluginConfig),
        (status = 404, description = "Plugin not found"),
    ),
    security(("bearer_auth" = []))
)]
async fn get_plugin(
    _auth: AuthUser,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<PluginConfig>, ApiError> {
    let config = state.services.plugins.public_config(&id).await?;
    Ok(Json(config))
}

#[utoipa::path(
    patch,
    path = "/api/v1/plugins/{id}",
    params(("id" = String, Path, description = "Plugin identifier")),
    request_body = UpdatePluginConfigRequest,
    responses(
        (status = 200, description = "Plugin configuration updated", body = PluginConfig),
        (status = 403, description = "Admin required"),
    ),
    security(("bearer_auth" = []))
)]
async fn update_plugin_config(
    auth: AuthUser,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdatePluginConfigRequest>,
) -> Result<Json<PluginConfig>, ApiError> {
    if !auth.actor.is_admin {
        return Err(ApiError::from(mbl_core::Error::Forbidden));
    }
    state.services.plugins.update_config(&id, req.enabled, req.settings).await?;
    Ok(Json(state.services.plugins.public_config(&id).await?))
}
