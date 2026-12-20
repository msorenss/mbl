use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use mbl_core::ArtworkId;
use serde::Deserialize;

use crate::extract::AuthUser;
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/images/{id}", get(image))
        .route("/api/v1/people/{id}/photo", get(person_photo))
}

/// A cast or crew member's photo as a resized JPEG (`w` snaps to fixed widths), fetched from
/// TMDB once and cached by MBL. 404 when the person has no TMDB photo or appears only in
/// libraries the caller cannot see. Use it when the credit's `photo` is true.
#[utoipa::path(get, path = "/api/v1/people/{id}/photo", tag = "images",
    params(("id" = i64, Path, description = "The credit's `id`"), ImageQuery),
    responses((status = 200, content_type = "image/jpeg"), (status = 304), (status = 404)),
    security(("bearer_auth" = [])))]
async fn person_photo(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<i64>,
    Query(q): Query<ImageQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let file = state
        .services
        .images
        .person_photo(&auth.actor, id, q.w.unwrap_or(185), q.q.unwrap_or(80))
        .await?;
    jpeg_response(file, &q, &headers).await
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ImageQuery {
    pub w: Option<u32>,
    pub q: Option<u8>,
    /// Content hash from the item DTO; when it matches, the response is cached as immutable.
    pub v: Option<String>,
    /// Server-side Gaussian blur for TV/ambient mode (?blur=1).
    pub blur: Option<String>,
}

/// A resized JPEG of an artwork; `w` snaps to a fixed set of widths. Supports `?blur=1`.
#[utoipa::path(get, path = "/api/v1/images/{id}", tag = "images",
    params(("id" = i64, Path), ImageQuery),
    responses((status = 200, content_type = "image/jpeg"), (status = 304), (status = 404)))]
async fn image(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ArtworkId>,
    Query(q): Query<ImageQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    image_response(&state, &auth.actor, id, &q, &headers).await
}

/// An artwork as `actor` may see it, resized, with caching headers.
pub(crate) async fn image_response(
    state: &AppState,
    actor: &mbl_core::Actor,
    id: ArtworkId,
    q: &ImageQuery,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let is_blur = q.blur.as_deref().is_some_and(|b| b == "1" || b.eq_ignore_ascii_case("true"));
    let file = state
        .services
        .images
        .get_with_blur(actor, id, q.w.unwrap_or(480), q.q.unwrap_or(80), is_blur)
        .await?;
    jpeg_response(file, q, headers).await
}

/// A stored JPEG with an ETag and cache headers (immutable when `v` names its hash).
async fn jpeg_response(
    file: mbl_service::images::ImageFile,
    q: &ImageQuery,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let etag = if file.blurred {
        format!("\"{}-{}-{}-blur\"", file.hash, file.width, file.quality)
    } else {
        format!("\"{}-{}-{}\"", file.hash, file.width, file.quality)
    };
    let cache = if q.v.as_deref() == Some(file.hash.as_str()) {
        "private, max-age=31536000, immutable"
    } else {
        "private, max-age=3600"
    };
    let mut response =
        if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(&etag) {
            StatusCode::NOT_MODIFIED.into_response()
        } else {
            let bytes = tokio::fs::read(&file.path).await.map_err(mbl_core::Error::from)?;
            let mut r = Body::from(bytes).into_response();
            r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
            r
        };
    let h = response.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if let Ok(v) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, v);
    }
    Ok(response)
}

/// A title's cover as a JPEG `width` wide: its own poster, else its album's, book's or show's.
/// For receivers and guests that cannot sign in (the caller checked who asks); CORS `*` since
/// a Cast receiver's page is on Google's origin. 404 when there is none.
pub(crate) async fn title_cover(
    state: &AppState,
    actor: &mbl_core::Actor,
    item: mbl_core::ItemId,
    width: u32,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let detail = state.services.items.get(actor, item).await?;
    let poster = |list: &[mbl_db::repo::items::ArtworkInfo]| {
        list.iter()
            .filter(|a| a.kind == "poster")
            .max_by_key(|a| (a.selected, a.hash.is_some()))
            .map(|a| a.id)
    };
    let id = poster(&detail.artwork)
        .or_else(|| poster(&detail.inherited_artwork))
        .ok_or(mbl_core::Error::NotFound)?;
    let query = ImageQuery { w: Some(width), q: None, v: None, blur: None };
    let mut response = image_response(state, actor, id, &query, headers).await?;
    response
        .headers_mut()
        .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    Ok(response)
}
