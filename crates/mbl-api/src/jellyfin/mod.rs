//! A Jellyfin-compatible API, so Jellyfin's clients (Infuse, Swiftfin, Findroid, Streamyfin,
//! Kodi's add-on) can use MBL. A translation layer over MBL's services: same accounts,
//! library access, age limits and watch state. Plan: `docs/plans/jellyfin-api.md`.
//!
//! Jellyfin's paths start with a capital letter (`/Items`, `/Users/AuthenticateByName`)
//! and are matched without regard to case; MBL's own paths are lower case. Requests whose
//! first path segment is one of Jellyfin's, or that start with `/jellyfin/`, are lowercased
//! and handed to this module's router. Off unless `jellyfin_api_enabled` is set.

mod auth;
mod dto;
mod extra;
pub mod ids;
mod images;
mod items;
mod lists;
mod music;
mod playback;
mod socket;
mod system;

use std::collections::HashMap;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, Uri};
use axum::response::Response;
use mbl_db::repo::settings::SettingsRepo;
use tower::ServiceExt;

use crate::state::AppState;

/// Setting that turns the Jellyfin-compatible API on (`true`).
pub const ENABLED_KEY: &str = "jellyfin_api_enabled";

/// Jellyfin's first path segments (lower case) that this layer answers at the root.
const ROOTS: &[&str] = &[
    "system",
    "users",
    "useritems",
    "userviews",
    "userfavoriteitems",
    "userplayeditems",
    "items",
    "shows",
    "videos",
    "audio",
    "sessions",
    "branding",
    "quickconnect",
    "displaypreferences",
    "search",
    "genres",
    "persons",
    "studios",
    "artists",
    "library",
    "localization",
    "playback",
    "movies",
    "trailers",
    "musicgenres",
    "playlists",
    "collections",
    "songs",
    "albums",
    "socket",
    "mediasegments",
    "getutctime",
    "livetv",
    "livestreams",
    "devices",
];

/// The lower-cased path this layer routes, or `None` when the request is not Jellyfin's.
pub fn jellyfin_path(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    if lower == "/jellyfin" {
        return Some("/".into());
    }
    if let Some(rest) = lower.strip_prefix("/jellyfin/") {
        return Some(format!("/{rest}"));
    }
    let first = path.trim_start_matches('/').split('/').next().unwrap_or("");
    // Clients open the WebSocket as `/socket` in lower case; MBL has no such path.
    if first == "socket" {
        return Some(lower);
    }
    let capital = first.chars().next().is_some_and(|c| c.is_ascii_uppercase());
    (capital && ROOTS.contains(&first.to_ascii_lowercase().as_str())).then_some(lower)
}

/// The Jellyfin layer: its router and whether it is on.
#[derive(Clone)]
pub struct Jellyfin {
    router: Router,
    state: AppState,
}

impl Jellyfin {
    pub fn new(state: AppState) -> Self {
        Self { router: router(state.clone()), state }
    }

    async fn enabled(&self) -> bool {
        SettingsRepo::new(self.state.db.clone())
            .get(ENABLED_KEY)
            .await
            .ok()
            .flatten()
            .is_some_and(|v| v == "true")
    }

    /// Answer a Jellyfin request, or give it back when it is not one (or the layer is off).
    pub async fn handle(&self, req: Request<Body>) -> Result<Response, Box<Request<Body>>> {
        let Some(path) = jellyfin_path(req.uri().path()) else {
            return Err(Box::new(req));
        };
        if !self.enabled().await {
            return Err(Box::new(req));
        }
        let (mut parts, body) = req.into_parts();
        let target = match parts.uri.query() {
            Some(q) => format!("{path}?{q}"),
            None => path,
        };
        match target.parse::<Uri>() {
            Ok(uri) => parts.uri = uri,
            Err(_) => return Err(Box::new(Request::from_parts(parts, body))),
        }
        let req = Request::from_parts(parts, body);
        Ok(self.router.clone().oneshot(req).await.unwrap_or_else(|never| match never {}))
    }
}

fn router(state: AppState) -> Router {
    Router::new()
        .merge(system::router())
        .merge(auth::router())
        .merge(items::router())
        .merge(images::router())
        .merge(playback::router())
        .merge(lists::router())
        .merge(music::router())
        .merge(socket::router())
        .merge(extra::router())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::routes::stream::limit_wan,
        ))
        .layer(axum::middleware::from_fn_with_state(state.clone(), crate::logs::log_http))
        .with_state(state)
}

/// Query parameters with lower-case names (Jellyfin's are case-insensitive).
#[derive(Debug, Default)]
pub struct Params(HashMap<String, String>);

impl Params {
    pub fn from_query(query: Option<&str>) -> Self {
        let pairs: Vec<(String, String)> =
            query.and_then(serde_urlencoded_pairs).unwrap_or_default();
        let mut map = HashMap::new();
        for (k, v) in pairs {
            map.entry(k.to_ascii_lowercase())
                .and_modify(|old: &mut String| {
                    old.push(',');
                    old.push_str(&v);
                })
                .or_insert(v);
        }
        Self(map)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str).filter(|v| !v.is_empty())
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        self.get(key)
            .map(|v| {
                v.split([',', '|'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        self.get(key).map(|v| v.eq_ignore_ascii_case("true"))
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(|v| v.parse().ok())
    }
}

fn serde_urlencoded_pairs(q: &str) -> Option<Vec<(String, String)>> {
    use axum::extract::Query;
    let uri: Uri = format!("/?{q}").parse().ok()?;
    Query::<Vec<(String, String)>>::try_from_uri(&uri).ok().map(|Query(v)| v)
}

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Params {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self::from_query(parts.uri.query()))
    }
}

/// A JSON body looked up without regard to the case of its keys.
pub fn field<'a>(body: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    body.as_object()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jellyfin_paths_are_recognised_and_mbl_paths_are_not() {
        assert_eq!(jellyfin_path("/System/Info/Public").as_deref(), Some("/system/info/public"));
        assert_eq!(
            jellyfin_path("/Users/AuthenticateByName").as_deref(),
            Some("/users/authenticatebyname")
        );
        assert_eq!(jellyfin_path("/jellyfin/Items/ABC").as_deref(), Some("/items/abc"));
        assert_eq!(jellyfin_path("/JELLYFIN/system/ping").as_deref(), Some("/system/ping"));
        // MBL's web app and API keep their lower-case paths.
        assert_eq!(jellyfin_path("/items"), None);
        assert_eq!(jellyfin_path("/search"), None);
        assert_eq!(jellyfin_path("/api/v1/items"), None);
        assert_eq!(jellyfin_path("/Admin/users"), None);
        assert_eq!(jellyfin_path("/"), None);
        assert_eq!(jellyfin_path("/socket").as_deref(), Some("/socket"));
        assert_eq!(jellyfin_path("/Playlists/x/Items").as_deref(), Some("/playlists/x/items"));
        assert_eq!(jellyfin_path("/collections"), None);
    }

    #[test]
    fn query_names_ignore_case_and_lists_split() {
        let p = Params::from_query(Some(
            "ParentId=abc&includeItemTypes=Movie,Series&Fields=A&fields=B&api_key=t",
        ));
        assert_eq!(p.get("parentid"), Some("abc"));
        assert_eq!(p.list("includeitemtypes"), vec!["Movie", "Series"]);
        assert_eq!(p.list("fields"), vec!["A", "B"]);
        assert_eq!(p.get("missing"), None);
    }
}
