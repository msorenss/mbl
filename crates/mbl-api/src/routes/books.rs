//! Reading books: table of contents, comic pages, EPUB documents, the PDF and the place in the
//! book (see `mbl_service::books`).

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use mbl_core::ItemId;
use mbl_service::books::{BookManifest, ReadingItem, ReadingProgress, SaveReadingProgress};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/books/reading", get(continue_reading))
        .route("/api/v1/books/{id}", get(manifest))
        .route("/api/v1/books/{id}/pages/{page}", get(page))
        .route("/api/v1/books/{id}/file", get(file).head(file))
        .route("/api/v1/books/{id}/resource/{*path}", get(resource))
        .route("/api/v1/books/{id}/progress", get(get_progress).put(save_progress))
}

/// Book files are the user's own; scripts in them never run, and nothing else may frame them.
/// Inline styles are allowed: many books have them, and the reader sets its colours and text size
/// that way.
fn locked_down(bytes: Vec<u8>, content_type: &'static str) -> Response {
    let mut response = bytes.into_response();
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; \
             script-src 'none'; object-src 'none'; \
             form-action 'none'; frame-ancestors 'self'",
        ),
    );
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
    response
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReadingQuery {
    /// At most this many books (default 20, at most 100).
    pub limit: Option<u32>,
}

/// Books the signed-in person has started and not finished, latest first.
#[utoipa::path(get, path = "/api/v1/books/reading", tag = "books", params(ReadingQuery),
    responses((status = 200, body = Vec<ReadingItem>)))]
pub async fn continue_reading(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(query): Query<ReadingQuery>,
) -> Result<Json<Vec<ReadingItem>>, ApiError> {
    let limit = query.limit.unwrap_or(20).clamp(1, 100);
    Ok(Json(state.services.books.continue_reading(&auth.actor, limit).await?))
}

/// What the reader needs to open a book: format, pages or documents, chapters and the place.
#[utoipa::path(get, path = "/api/v1/books/{id}", tag = "books",
    params(("id" = i64, Path)),
    responses((status = 200, body = BookManifest), (status = 404)))]
pub async fn manifest(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<ItemId>,
) -> Result<Json<BookManifest>, ApiError> {
    Ok(Json(state.services.books.manifest(&auth.actor, id).await?))
}

/// One page of a comic (from 0).
#[utoipa::path(get, path = "/api/v1/books/{id}/pages/{page}", tag = "books",
    params(("id" = i64, Path), ("page" = u32, Path)),
    responses((status = 200, description = "The page image"), (status = 404)))]
pub async fn page(
    State(state): State<AppState>,
    auth: AuthUser,
    Path((id, page)): Path<(ItemId, u32)>,
) -> Result<Response, ApiError> {
    let (bytes, content_type) = state.services.books.page(&auth.actor, id, page as usize).await?;
    Ok(locked_down(bytes, content_type))
}

/// The book file itself (PDF readers fetch it in ranges).
#[utoipa::path(get, path = "/api/v1/books/{id}/file", tag = "books",
    params(("id" = i64, Path)),
    responses((status = 200, description = "The file"), (status = 206), (status = 404)))]
pub async fn file(
    State(state): State<AppState>,
    auth: AuthUser,
    method: Method,
    Path(id): Path<ItemId>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (part, _) = state.services.books.part(&auth.actor, id).await?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let mut response =
        state.services.stream.serve_part(&part, range, method == Method::HEAD).await?;
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'self'"),
    );
    response
        .headers_mut()
        .insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    Ok(response)
}

/// A file inside an EPUB: a document of the book, or its stylesheet, picture or font.
#[utoipa::path(get, path = "/api/v1/books/{id}/resource/{path}", tag = "books",
    params(("id" = i64, Path), ("path" = String, Path, description = "The entry's name in the archive")),
    responses((status = 200, description = "The file"), (status = 404)))]
pub async fn resource(
    State(state): State<AppState>,
    auth: AuthUser,
    Path((id, path)): Path<(ItemId, String)>,
) -> Result<Response, ApiError> {
    let (bytes, content_type) = state.services.books.resource(&auth.actor, id, &path).await?;
    Ok(locked_down(bytes, content_type))
}

/// The signed-in person's place in the book.
#[utoipa::path(get, path = "/api/v1/books/{id}/progress", tag = "books",
    params(("id" = i64, Path)),
    responses((status = 200, body = Option<ReadingProgress>)))]
pub async fn get_progress(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<ItemId>,
) -> Result<Json<Option<ReadingProgress>>, ApiError> {
    state.services.books.part(&auth.actor, id).await?;
    Ok(Json(state.services.books.progress(&auth.actor, id).await?))
}

/// Saves the place in the book.
#[utoipa::path(put, path = "/api/v1/books/{id}/progress", tag = "books",
    params(("id" = i64, Path)), request_body = SaveReadingProgress,
    responses((status = 200, body = ReadingProgress), (status = 404), (status = 422)))]
pub async fn save_progress(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<ItemId>,
    Json(body): Json<SaveReadingProgress>,
) -> Result<Json<ReadingProgress>, ApiError> {
    Ok(Json(state.services.books.save_progress(&auth.actor, id, body).await?))
}
