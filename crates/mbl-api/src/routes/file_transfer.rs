//! Taking along what MBL has made to another server (see `mbl_service::file_transfer`).

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_service::file_transfer::{
    FileExport, FileImport, FileTransfers, FilesOverview, StartFileExport, StartFileImport,
};

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::routes::downloads::content_disposition;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/files", get(overview))
        .route("/api/v1/files/transfers", get(transfers))
        .route("/api/v1/files/export", post(start_export).delete(forget_export))
        .route("/api/v1/files/export/{id}", get(download_export))
        .route("/api/v1/files/import", post(receive).delete(forget_import))
        .route("/api/v1/files/import/{id}", post(start_import))
}

/// How much the caller can take along to another server, by kind: admins everything MBL has made
/// or fetched and their own karaoke recordings, others their own recordings.
#[utoipa::path(get, path = "/api/v1/files", operation_id = "get_files_overview", tag = "files",
    responses((status = 200, body = FilesOverview), (status = 401)),
    security(("bearer_auth" = [])))]
pub(crate) async fn overview(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<FilesOverview>, ApiError> {
    Ok(Json(state.services.files.overview(&auth.actor).await?))
}

/// The caller's latest export and import, and how they go. Kept for six hours.
#[utoipa::path(get, path = "/api/v1/files/transfers", operation_id = "get_file_transfers",
    tag = "files", responses((status = 200, body = FileTransfers), (status = 401)),
    security(("bearer_auth" = [])))]
pub(crate) async fn transfers(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<FileTransfers>, ApiError> {
    Ok(Json(state.services.files.transfers(&auth.actor)?))
}

/// Starts an export. It is downloaded when `transfers` says it is ready, and takes the place of
/// the caller's one before.
#[utoipa::path(post, path = "/api/v1/files/export", operation_id = "start_file_export",
    tag = "files", request_body = StartFileExport,
    responses((status = 202, body = FileExport), (status = 401), (status = 403), (status = 409),
        (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn start_export(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(request): Json<StartFileExport>,
) -> Result<(StatusCode, Json<FileExport>), ApiError> {
    let export = state.services.files.start_export(&auth.actor, request).await?;
    Ok((StatusCode::ACCEPTED, Json(export)))
}

/// The finished export: a ZIP file for `POST /api/v1/files/import` on another server.
#[utoipa::path(get, path = "/api/v1/files/export/{id}", operation_id = "download_file_export",
    tag = "files", params(("id" = String, Path)),
    responses((status = 200, description = "The file"), (status = 401), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn download_export(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (file, name) = state.services.files.export_file(&auth.actor, &id)?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let mut res = mbl_stream::serve_direct_file(&file, None, range, false).await?;
    let answer = res.headers_mut();
    answer.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    answer.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    answer.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    if let Ok(name) = HeaderValue::from_str(&content_disposition(&name)) {
        answer.insert(header::CONTENT_DISPOSITION, name);
    }
    Ok(res)
}

/// Deletes the caller's export from the server.
#[utoipa::path(delete, path = "/api/v1/files/export", operation_id = "forget_file_export",
    tag = "files", responses((status = 204), (status = 401), (status = 409)),
    security(("bearer_auth" = [])))]
pub(crate) async fn forget_export(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state.services.files.forget_export(&auth.actor)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends an export from another server (the file is the body) and tells what an import of it
/// would do. Nothing is saved before `POST /api/v1/files/import/{id}`.
#[utoipa::path(post, path = "/api/v1/files/import", operation_id = "receive_file_import",
    tag = "files", request_body(content = Vec<u8>, content_type = "application/zip"),
    responses((status = 200, body = FileImport), (status = 401), (status = 409),
        (status = 413, description = "`file_too_large`: more than there is room for"),
        (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn receive(
    auth: AuthUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<FileImport>, ApiError> {
    let length = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    let files = &state.services.files;
    Ok(Json(files.receive(&auth.actor, length, body.into_data_stream()).await?))
}

/// Runs the import that was looked at; `transfers` tells how it goes.
#[utoipa::path(post, path = "/api/v1/files/import/{id}", operation_id = "start_file_import",
    tag = "files", params(("id" = String, Path)), request_body = StartFileImport,
    responses((status = 202, body = FileImport), (status = 401), (status = 403), (status = 404),
        (status = 409), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn start_import(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<StartFileImport>,
) -> Result<(StatusCode, Json<FileImport>), ApiError> {
    let import = state.services.files.start_import(&auth.actor, &id, request)?;
    Ok((StatusCode::ACCEPTED, Json(import)))
}

/// Forgets the caller's import and deletes the file that was sent.
#[utoipa::path(delete, path = "/api/v1/files/import", operation_id = "forget_file_import",
    tag = "files", responses((status = 204), (status = 401), (status = 409)),
    security(("bearer_auth" = [])))]
pub(crate) async fn forget_import(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state.services.files.forget_import(&auth.actor)?;
    Ok(StatusCode::NO_CONTENT)
}
