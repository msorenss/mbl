//! Server wiring: configuration, logging, startup and shutdown.

pub mod app;
pub mod config;
pub mod home_network;
pub mod jellyfin_discovery;
pub mod logging;
pub mod mdns;
pub mod mqtt;
pub mod push_notices;
pub mod recorder;
pub mod shutdown;
pub mod ssdp;
pub mod tls;
pub mod trakt_scrobble;
pub mod two_factor;
pub mod web;
pub mod webhooks;
pub mod winservice;

pub use app::{Server, build};
pub use config::{CliOverrides, Config};
