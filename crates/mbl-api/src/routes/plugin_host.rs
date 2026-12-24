//! Installed ABI 1 plugins (admin): install from repositories or uploads, approval, settings,
//! rollback and removal. The older `/api/v1/plugins` routes serve the built-in WebDrama and
//! demo feeds.

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use mbl_service::plugin_admin::{
    AddExternalPlugin, ApprovePlugin, Catalog, ConnectExternalPlugin, ExternalPluginCheck,
    InstallFromRepository, InstallResult, InstalledPlugin, PluginRepository, UpdatePluginOptions,
};
use mbl_service::searxng::SearxngStatus;
use mbl_service::youtube::YoutubeStatus;
use serde::Deserialize;
use utoipa::IntoParams;

use crate::error::ApiError;
use crate::extract::AdminUser;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/plugin-host/plugins", get(list_installed_plugins).post(install_plugin))
        .route(
            "/api/v1/plugin-host/plugins/upload",
            post(upload_plugin)
                .layer(DefaultBodyLimit::max(mbl_plugins::install::MAX_PACKAGE_BYTES)),
        )
        .route("/api/v1/plugin-host/plugins/external", post(add_external_plugin))
        .route("/api/v1/plugin-host/plugins/external/connect", post(connect_external_plugin))
        .route("/api/v1/plugin-host/plugins/{id}/check", post(check_external_plugin))
        .route(
            "/api/v1/plugin-host/plugins/{id}",
            patch(update_installed_plugin).delete(remove_plugin),
        )
        .route("/api/v1/plugin-host/plugins/{id}/approve", post(approve_plugin))
        .route("/api/v1/plugin-host/plugins/{id}/rollback", post(rollback_plugin))
        .route("/api/v1/plugin-host/plugins/{id}/test-message", post(send_plugin_test_message))
        .route(
            "/api/v1/plugin-host/repositories",
            get(list_plugin_repositories).put(set_plugin_repositories),
        )
        .route("/api/v1/plugin-host/catalog", get(plugin_catalog))
        .route("/api/v1/plugin-host/youtube", get(youtube_status).delete(remove_youtube))
        .route("/api/v1/plugin-host/youtube/enable", post(enable_youtube))
        .route("/api/v1/plugin-host/youtube/update", post(update_youtube))
        .route("/api/v1/plugin-host/youtube/disable", post(disable_youtube))
        .route("/api/v1/plugin-host/youtube/cookies", put(set_youtube_cookies))
        .route("/api/v1/plugin-host/searxng", get(searxng_status).delete(remove_searxng))
        .route("/api/v1/plugin-host/searxng/enable", post(enable_searxng))
        .route("/api/v1/plugin-host/searxng/update", post(update_searxng))
        .route("/api/v1/plugin-host/searxng/disable", post(disable_searxng))
}

#[utoipa::path(get, path = "/api/v1/plugin-host/plugins", operation_id = "list_installed_plugins", tag = "plugins",
    responses((status = 200, body = [InstalledPlugin]), (status = 403)),
    security(("bearer_auth" = [])))]
pub(crate) async fn list_installed_plugins(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<InstalledPlugin>>, ApiError> {
    Ok(Json(state.services.plugin_admin.list(&auth.actor).await?))
}

/// Install or update a plugin from a configured repository. The package's checksum (and
/// signature, for signed repositories) is verified. New capabilities or hosts leave it in
/// `needs_approval`.
#[utoipa::path(post, path = "/api/v1/plugin-host/plugins", operation_id = "install_plugin", tag = "plugins",
    request_body = InstallFromRepository,
    responses((status = 200, body = InstallResult), (status = 403), (status = 422), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn install_plugin(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Json(body): Json<InstallFromRepository>,
) -> Result<Json<InstallResult>, ApiError> {
    Ok(Json(state.services.plugin_admin.install(&auth.actor, body).await?))
}

/// Install a plugin package (`.zip`) sent as the request body.
#[utoipa::path(post, path = "/api/v1/plugin-host/plugins/upload", operation_id = "upload_plugin", tag = "plugins",
    request_body(content = Vec<u8>, content_type = "application/zip"),
    responses((status = 200, body = InstallResult), (status = 403), (status = 413), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn upload_plugin(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    body: Bytes,
) -> Result<Json<InstallResult>, ApiError> {
    Ok(Json(state.services.plugin_admin.upload(&auth.actor, &body).await?))
}

/// Add an external plugin (a service the admin runs) by its manifest, address and token.
#[utoipa::path(post, path = "/api/v1/plugin-host/plugins/external", operation_id = "add_external_plugin", tag = "plugins",
    request_body = AddExternalPlugin,
    responses((status = 200, body = InstalledPlugin), (status = 403), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn add_external_plugin(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Json(body): Json<AddExternalPlugin>,
) -> Result<Json<InstalledPlugin>, ApiError> {
    Ok(Json(state.services.plugin_admin.add_external(&auth.actor, body).await?))
}

/// Add an external plugin by its service address and token alone: MBL reads the manifest
/// from the service (`/v1/manifest`) and checks that it takes the token.
#[utoipa::path(post, path = "/api/v1/plugin-host/plugins/external/connect", operation_id = "connect_external_plugin", tag = "plugins",
    request_body = ConnectExternalPlugin,
    responses((status = 200, body = InstalledPlugin), (status = 403), (status = 422), (status = 502)),
    security(("bearer_auth" = [])))]
pub(crate) async fn connect_external_plugin(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Json(body): Json<ConnectExternalPlugin>,
) -> Result<Json<InstalledPlugin>, ApiError> {
    Ok(Json(state.services.plugin_admin.connect_external(&auth.actor, body).await?))
}

/// Check that an external plugin's service answers and takes MBL's token.
#[utoipa::path(post, path = "/api/v1/plugin-host/plugins/{id}/check", operation_id = "check_external_plugin", tag = "plugins",
    params(("id" = String, Path, description = "Plugin id")),
    responses((status = 200, body = ExternalPluginCheck), (status = 403), (status = 404), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn check_external_plugin(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<ExternalPluginCheck>, ApiError> {
    Ok(Json(state.services.plugin_admin.check_external(&auth.actor, &id).await?))
}

/// Enable or disable a plugin, turn automatic updates on or off, or change its settings.
#[utoipa::path(patch, path = "/api/v1/plugin-host/plugins/{id}", operation_id = "update_installed_plugin", tag = "plugins",
    params(("id" = String, Path, description = "Plugin id")),
    request_body = UpdatePluginOptions,
    responses((status = 200, body = InstalledPlugin), (status = 403), (status = 404), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn update_installed_plugin(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<UpdatePluginOptions>,
) -> Result<Json<InstalledPlugin>, ApiError> {
    Ok(Json(state.services.plugin_admin.update(&auth.actor, &id, body).await?))
}

#[utoipa::path(delete, path = "/api/v1/plugin-host/plugins/{id}", operation_id = "remove_plugin", tag = "plugins",
    params(("id" = String, Path, description = "Plugin id")),
    responses((status = 204), (status = 403), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn remove_plugin(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.services.plugin_admin.remove(&auth.actor, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Approve the capabilities and hosts of an installed version and activate it.
#[utoipa::path(post, path = "/api/v1/plugin-host/plugins/{id}/approve", operation_id = "approve_plugin", tag = "plugins",
    params(("id" = String, Path, description = "Plugin id")),
    request_body = ApprovePlugin,
    responses((status = 200, body = InstallResult), (status = 403), (status = 404), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn approve_plugin(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ApprovePlugin>,
) -> Result<Json<InstallResult>, ApiError> {
    Ok(Json(state.services.plugin_admin.approve(&auth.actor, &id, body).await?))
}

/// Switch back to the previously installed version.
/// Send a test message through a plugin with the `notify` capability.
#[utoipa::path(post, path = "/api/v1/plugin-host/plugins/{id}/test-message", operation_id = "send_plugin_test_message", tag = "plugins",
    params(("id" = String, Path, description = "Plugin id")),
    responses((status = 204, description = "Sent"), (status = 403), (status = 404),
        (status = 422, description = "Not a notification plugin"),
        (status = 503, description = "The plugin or its service refused; the message says why")),
    security(("bearer_auth" = [])))]
pub(crate) async fn send_plugin_test_message(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.services.plugin_admin.test_notify(&auth.actor, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post, path = "/api/v1/plugin-host/plugins/{id}/rollback", operation_id = "rollback_plugin", tag = "plugins",
    params(("id" = String, Path, description = "Plugin id")),
    responses((status = 200, body = InstallResult), (status = 403), (status = 404), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn rollback_plugin(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<InstallResult>, ApiError> {
    Ok(Json(state.services.plugin_admin.rollback(&auth.actor, &id).await?))
}

#[utoipa::path(get, path = "/api/v1/plugin-host/repositories", operation_id = "list_plugin_repositories", tag = "plugins",
    responses((status = 200, body = [PluginRepository]), (status = 403)),
    security(("bearer_auth" = [])))]
pub(crate) async fn list_plugin_repositories(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<PluginRepository>>, ApiError> {
    Ok(Json(state.services.plugin_admin.repositories(&auth.actor).await?))
}

/// Replace the list of plugin repositories (https index URLs, at most 16).
#[utoipa::path(put, path = "/api/v1/plugin-host/repositories", operation_id = "set_plugin_repositories", tag = "plugins",
    request_body = [PluginRepository],
    responses((status = 200, body = [PluginRepository]), (status = 403), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn set_plugin_repositories(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Json(body): Json<Vec<PluginRepository>>,
) -> Result<Json<Vec<PluginRepository>>, ApiError> {
    Ok(Json(state.services.plugin_admin.set_repositories(&auth.actor, body).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct CatalogQuery {
    /// Fetch the repository indexes again instead of using the 10-minute cache.
    #[serde(default)]
    refresh: bool,
}

/// Plugins offered by the configured repositories, with installed versions and updates.
#[utoipa::path(get, path = "/api/v1/plugin-host/catalog", operation_id = "plugin_catalog", tag = "plugins",
    params(CatalogQuery),
    responses((status = 200, body = Catalog), (status = 403)),
    security(("bearer_auth" = [])))]
pub(crate) async fn plugin_catalog(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Query(query): Query<CatalogQuery>,
) -> Result<Json<Catalog>, ApiError> {
    Ok(Json(state.services.plugin_admin.catalog(&auth.actor, query.refresh).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct YoutubeQuery {
    /// Ask MBL's plugin repository for newer versions first.
    #[serde(default)]
    refresh: bool,
}

/// YouTube without a container: whether it is on, its versions and what is being fetched.
#[utoipa::path(get, path = "/api/v1/plugin-host/youtube", operation_id = "youtube_status", tag = "plugins",
    params(YoutubeQuery),
    responses((status = 200, body = YoutubeStatus), (status = 403), (status = 502), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn youtube_status(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Query(query): Query<YoutubeQuery>,
) -> Result<Json<YoutubeStatus>, ApiError> {
    if query.refresh {
        state.services.youtube.look_for_updates().await?;
    }
    Ok(Json(state.services.youtube.status(&auth.actor).await?))
}

/// Turn YouTube on: MBL fetches Python, yt-dlp and Deno, checks them and runs them itself.
/// Answers at once; the progress is in the status.
#[utoipa::path(post, path = "/api/v1/plugin-host/youtube/enable", operation_id = "enable_youtube", tag = "plugins",
    responses((status = 200, body = YoutubeStatus), (status = 403), (status = 409), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn enable_youtube(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<YoutubeStatus>, ApiError> {
    state.services.youtube.enable(&auth.actor).await?;
    Ok(Json(state.services.youtube.status(&auth.actor).await?))
}

/// Change to newer versions of YouTube's programs. The ones in use run until the new ones have
/// been tried.
#[utoipa::path(post, path = "/api/v1/plugin-host/youtube/update", operation_id = "update_youtube", tag = "plugins",
    responses((status = 200, body = YoutubeStatus), (status = 403), (status = 409), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn update_youtube(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<YoutubeStatus>, ApiError> {
    state.services.youtube.update(&auth.actor).await?;
    Ok(Json(state.services.youtube.status(&auth.actor).await?))
}

/// Turn YouTube off and keep its programs. A container the admin added before is used again.
#[utoipa::path(post, path = "/api/v1/plugin-host/youtube/disable", operation_id = "disable_youtube", tag = "plugins",
    responses((status = 200, body = YoutubeStatus), (status = 403), (status = 409)),
    security(("bearer_auth" = [])))]
pub(crate) async fn disable_youtube(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<YoutubeStatus>, ApiError> {
    Ok(Json(state.services.youtube.disable(&auth.actor, false).await?))
}

/// Turn YouTube off and remove its programs and cookies from the computer.
#[utoipa::path(delete, path = "/api/v1/plugin-host/youtube", operation_id = "remove_youtube", tag = "plugins",
    responses((status = 200, body = YoutubeStatus), (status = 403), (status = 409)),
    security(("bearer_auth" = [])))]
pub(crate) async fn remove_youtube(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<YoutubeStatus>, ApiError> {
    Ok(Json(state.services.youtube.disable(&auth.actor, true).await?))
}

/// Save an account's cookies (a browser's `cookies.txt` export) for videos YouTube asks a
/// sign-in for; an empty body removes them. They are never given out again.
#[utoipa::path(put, path = "/api/v1/plugin-host/youtube/cookies", operation_id = "set_youtube_cookies", tag = "plugins",
    request_body(content = String, content_type = "text/plain"),
    responses((status = 200, body = YoutubeStatus), (status = 403), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn set_youtube_cookies(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    body: String,
) -> Result<Json<YoutubeStatus>, ApiError> {
    Ok(Json(state.services.youtube.set_cookies(&auth.actor, &body).await?))
}

/// SearXNG without a container: whether it is on, its versions and what is being fetched.
#[utoipa::path(get, path = "/api/v1/plugin-host/searxng", operation_id = "searxng_status", tag = "plugins",
    params(YoutubeQuery),
    responses((status = 200, body = SearxngStatus), (status = 403), (status = 502), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn searxng_status(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Query(query): Query<YoutubeQuery>,
) -> Result<Json<SearxngStatus>, ApiError> {
    if query.refresh {
        state.services.searxng.look_for_updates().await?;
    }
    Ok(Json(state.services.searxng.status(&auth.actor).await?))
}

/// Turn SearXNG on: MBL fetches Python, SearXNG and its packages, checks them and runs SearXNG
/// itself for WebTV's web search.
/// Answers at once; the progress is in the status.
#[utoipa::path(post, path = "/api/v1/plugin-host/searxng/enable", operation_id = "enable_searxng", tag = "plugins",
    responses((status = 200, body = SearxngStatus), (status = 403), (status = 409), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn enable_searxng(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<SearxngStatus>, ApiError> {
    state.services.searxng.enable(&auth.actor).await?;
    Ok(Json(state.services.searxng.status(&auth.actor).await?))
}

/// Change to a newer SearXNG. The one in use runs until the new one has been tried.
#[utoipa::path(post, path = "/api/v1/plugin-host/searxng/update", operation_id = "update_searxng", tag = "plugins",
    responses((status = 200, body = SearxngStatus), (status = 403), (status = 409), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn update_searxng(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<SearxngStatus>, ApiError> {
    state.services.searxng.update(&auth.actor).await?;
    Ok(Json(state.services.searxng.status(&auth.actor).await?))
}

/// Turn SearXNG off and keep its programs. Another SearXNG in the search settings is used again.
#[utoipa::path(post, path = "/api/v1/plugin-host/searxng/disable", operation_id = "disable_searxng", tag = "plugins",
    responses((status = 200, body = SearxngStatus), (status = 403), (status = 409)),
    security(("bearer_auth" = [])))]
pub(crate) async fn disable_searxng(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<SearxngStatus>, ApiError> {
    Ok(Json(state.services.searxng.disable(&auth.actor, false).await?))
}

/// Turn SearXNG off and remove its programs from the computer.
#[utoipa::path(delete, path = "/api/v1/plugin-host/searxng", operation_id = "remove_searxng", tag = "plugins",
    responses((status = 200, body = SearxngStatus), (status = 403), (status = 409)),
    security(("bearer_auth" = [])))]
pub(crate) async fn remove_searxng(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<SearxngStatus>, ApiError> {
    Ok(Json(state.services.searxng.disable(&auth.actor, true).await?))
}
