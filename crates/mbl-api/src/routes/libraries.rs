use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_core::{JobId, LibraryId, LibraryKind};
use mbl_db::repo::libraries::Library;
use mbl_service::paths::DirListing;
use mbl_service::{CreateLibrary, UpdateLibrary};
use serde::{Deserialize, Serialize};

use crate::extract::{AdminUser, AuthUser};
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/libraries", get(list).post(create))
        .route("/api/v1/libraries/{id}", get(get_one).patch(update).delete(remove))
        .route("/api/v1/libraries/{id}/scan", get(scan_status).post(scan))
        .route("/api/v1/libraries/{id}/refresh", post(refresh))
        .route("/api/v1/system/browse", get(browse))
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LibraryDto {
    pub id: LibraryId,
    pub name: String,
    pub kind: LibraryKind,
    pub paths: Vec<String>,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_scanned_at: Option<i64>,
    /// How local NFO files are used: `prefer` (NFO first, TMDB fills gaps), `only` (no online
    /// lookups) or `ignore`.
    pub nfo_mode: mbl_db::repo::metadata::NfoMode,
    /// Anime titles: AniList fills what TMDB leaves empty and adds its score.
    pub anime_metadata: bool,
    /// Series: TVmaze fills what TMDB and the NFO files leave empty and adds its score.
    pub tvmaze_metadata: bool,
}

impl From<Library> for LibraryDto {
    fn from(l: Library) -> Self {
        Self {
            id: l.id,
            name: l.name,
            kind: l.kind,
            paths: l.paths,
            created_at: l.created_at,
            last_scanned_at: l.last_scanned_at,
            nfo_mode: l.nfo_mode,
            anime_metadata: l.anime_metadata,
            tvmaze_metadata: l.tvmaze_metadata,
        }
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateLibraryRequest {
    pub name: String,
    pub kind: LibraryKind,
    pub paths: Vec<String>,
}

#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLibraryRequest {
    pub name: Option<String>,
    pub paths: Option<Vec<String>>,
    /// Changing it queues a metadata refresh of the whole library.
    pub nfo_mode: Option<mbl_db::repo::metadata::NfoMode>,
    /// Changing it queues a metadata refresh of the whole library.
    pub anime_metadata: Option<bool>,
    /// Changing it queues a metadata refresh of the whole library.
    pub tvmaze_metadata: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct BrowseQuery {
    pub path: Option<String>,
    pub ext: Option<String>,
}

/// Libraries the user can access.
#[utoipa::path(get, path = "/api/v1/libraries", tag = "libraries", operation_id = "list_libraries",
    responses((status = 200, body = Vec<LibraryDto>)))]
async fn list(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<Json<Vec<LibraryDto>>, ApiError> {
    let libs = state.services.libraries.list(&auth.actor).await?;
    Ok(Json(libs.into_iter().map(Into::into).collect()))
}

/// One library.
#[utoipa::path(get, path = "/api/v1/libraries/{id}", tag = "libraries", operation_id = "get_library",
    params(("id" = i64, Path)), responses((status = 200, body = LibraryDto), (status = 404)))]
async fn get_one(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<LibraryId>,
) -> Result<Json<LibraryDto>, ApiError> {
    Ok(Json(state.services.libraries.get(&auth.actor, id).await?.into()))
}

/// Create a library (admin). Roots must exist and must not overlap other libraries.
#[utoipa::path(post, path = "/api/v1/libraries", tag = "libraries", operation_id = "create_library",
    request_body = CreateLibraryRequest,
    responses((status = 201, body = LibraryDto), (status = 409), (status = 422)))]
async fn create(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(req): Json<CreateLibraryRequest>,
) -> Result<(StatusCode, Json<LibraryDto>), ApiError> {
    let input = CreateLibrary { name: req.name, kind: req.kind, paths: req.paths };
    let lib = state.services.libraries.create(&auth.actor, input).await?;
    Ok((StatusCode::CREATED, Json(lib.into())))
}

/// Update a library (admin).
#[utoipa::path(patch, path = "/api/v1/libraries/{id}", tag = "libraries", operation_id = "update_library",
    params(("id" = i64, Path)), request_body = UpdateLibraryRequest,
    responses((status = 200, body = LibraryDto), (status = 404), (status = 409, description = "DVR library paths are managed automatically")))]
async fn update(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<LibraryId>,
    Json(req): Json<UpdateLibraryRequest>,
) -> Result<Json<LibraryDto>, ApiError> {
    let patch = UpdateLibrary {
        name: req.name,
        paths: req.paths,
        nfo_mode: req.nfo_mode,
        anime_metadata: req.anime_metadata,
        tvmaze_metadata: req.tvmaze_metadata,
    };
    Ok(Json(state.services.libraries.update(&auth.actor, id, patch).await?.into()))
}

/// Delete a library and its items (admin).
#[utoipa::path(delete, path = "/api/v1/libraries/{id}", tag = "libraries", operation_id = "delete_library",
    params(("id" = i64, Path)), responses((status = 204), (status = 404), (status = 409, description = "DVR library is managed automatically")))]
async fn remove(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<LibraryId>,
) -> Result<StatusCode, ApiError> {
    state.services.libraries.delete(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// List server directories (and optionally files matching `ext`, e.g. `hef`) for picking library roots or models (admin).
#[utoipa::path(get, path = "/api/v1/system/browse", tag = "libraries", operation_id = "browse_directories",
    params(("path" = Option<String>, Query), ("ext" = Option<String>, Query)),
    responses((status = 200, body = DirListing), (status = 403)))]
async fn browse(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Query(q): Query<BrowseQuery>,
) -> Result<Json<DirListing>, ApiError> {
    Ok(Json(state.services.libraries.browse(&auth.actor, q.path, q.ext).await?))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct JobAccepted {
    pub job_id: JobId,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LibraryScanStatus {
    job_id: JobId,
    status: String,
    progress: f64,
    error: Option<String>,
}

/// Read the most recent full scan for this library. Returns 204 before its first scan.
#[utoipa::path(get, path = "/api/v1/libraries/{id}/scan", tag = "libraries",
    params(("id" = i64, Path)), responses((status = 200, body = LibraryScanStatus), (status = 204), (status = 403), (status = 404)))]
pub(crate) async fn scan_status(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<LibraryId>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let job = state.services.libraries.scan_status(&auth.actor, id).await?;
    let response = match job {
        Some(job) => Json(LibraryScanStatus {
            job_id: job.id,
            status: job.status,
            progress: job.progress,
            error: job.error,
        })
        .into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    };
    Ok(([(axum::http::header::CACHE_CONTROL, "no-store")], response).into_response())
}

/// Queue a library scan (admin).
#[utoipa::path(post, path = "/api/v1/libraries/{id}/scan", tag = "libraries", operation_id = "scan_library",
    params(("id" = i64, Path)), responses((status = 202, body = JobAccepted), (status = 404)))]
async fn scan(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<LibraryId>,
) -> Result<(StatusCode, Json<JobAccepted>), ApiError> {
    let job_id = state.services.libraries.scan(&auth.actor, id).await?;
    Ok((StatusCode::ACCEPTED, Json(JobAccepted { job_id })))
}

/// Queue a metadata refresh for all items in a library (admin).
#[utoipa::path(post, path = "/api/v1/libraries/{id}/refresh", tag = "libraries", operation_id = "refresh_library_metadata",
    params(("id" = i64, Path)), responses((status = 202, body = JobAccepted), (status = 404)))]
pub async fn refresh(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<LibraryId>,
) -> Result<(StatusCode, Json<JobAccepted>), ApiError> {
    let job_id = state.services.libraries.refresh(&auth.actor, id).await?;
    Ok((StatusCode::ACCEPTED, Json(JobAccepted { job_id })))
}
