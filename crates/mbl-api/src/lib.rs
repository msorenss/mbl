//! REST API: axum routers, DTOs and error mapping. Handlers stay thin and delegate to
//! `mbl-service` once it has use cases (IMPLEMENTATION.md §1.2).
#![recursion_limit = "256"]

pub mod dto;
pub mod error;
pub mod extract;
pub mod jellyfin;
pub mod logs;
pub mod openapi;
pub mod rate_limit;
pub mod routes;
mod state;

use axum::Router;
use tower_http::trace::TraceLayer;

pub use error::ApiError;
pub use state::{AppState, ListenInfo, ServerInfo};

/// Build the full HTTP router.
pub fn router(state: AppState) -> Router {
    Router::new()
        .merge(routes::system::router())
        .merge(routes::tls::router())
        .merge(routes::auth::router())
        .merge(routes::users::router())
        .merge(routes::downloads::router())
        .merge(routes::invites::router())
        .merge(routes::remote::router())
        .merge(routes::oauth::router())
        .merge(routes::libraries::router())
        .merge(routes::images::router())
        .merge(routes::events::router())
        .merge(routes::items::router())
        .merge(routes::metadata::router())
        .merge(routes::playback::router())
        .merge(routes::stream::router())
        .merge(routes::mcp::router())
        .merge(routes::hw::router())
        .merge(routes::intelligence::router())
        .merge(routes::collections::router())
        .merge(routes::playlists::router())
        .merge(routes::webhooks::router())
        .merge(routes::requests::router())
        .merge(routes::subtitles::router())
        .merge(routes::ratings::router())
        .merge(routes::spotify::router())
        .merge(routes::trakt::router())
        .merge(routes::rating_accounts::router())
        .merge(routes::email::router())
        .merge(routes::push::router())
        .merge(routes::qr::router())
        .merge(routes::missing::router())
        .merge(routes::maintenance::router())
        .merge(routes::stats::router())
        .merge(routes::plugin_host::router())
        .merge(routes::speech::router())
        .merge(routes::hailo_models::router())
        .merge(routes::ai_engines::router())
        .merge(routes::linked_servers::router())
        .merge(routes::matchmaker::router())
        .merge(routes::players::router())
        .merge(routes::syncplay::router())
        .merge(routes::karaoke::router())
        .merge(routes::karaoke_recordings::router())
        .merge(routes::file_transfer::router())
        .merge(routes::usdb::router())
        .merge(routes::stems::router())
        .merge(routes::karaoke_key::router())
        .merge(routes::karaoke_made::router())
        .merge(routes::books::router())
        .merge(routes::music::router())
        .merge(routes::friends::router())
        .merge(routes::oidc::router())
        .merge(routes::ldap::router())
        .merge(routes::companion::router())
        .merge(routes::assistant::router())
        .merge(routes::media_audio::router())
        .merge(routes::photos::router())
        .merge(routes::subsonic::router())
        .merge(routes::dlna::router())
        .merge(routes::workers::router())
        .merge(routes::nodes::router())
        .merge(routes::livetv::router())
        .merge(routes::cameras::router())
        .merge(routes::plugins::router())
        .merge(routes::online::router())
        .merge(routes::online_songs::router())
        .merge(routes::import::routes())
        .merge(openapi::router())
        // The path alone: a player's address may carry its key after the question mark.
        .layer(TraceLayer::new_for_http().make_span_with(|req: &axum::extract::Request| {
            tracing::debug_span!("request", method = %req.method(), path = req.uri().path())
        }))
        .layer(axum::middleware::from_fn_with_state(state.clone(), routes::stream::limit_wan))
        .layer(axum::middleware::from_fn_with_state(state.clone(), logs::log_http))
        .with_state(state)
}
