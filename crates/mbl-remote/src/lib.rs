//! `mbl-remote`: Remote access, Tailscale LocalAPI client, network classification,
//! bandwidth fair-share allocation, CGNAT reachability, and ACME/UPnP configurations (Milestone M6).

pub mod bandwidth;
pub mod dlna;
pub mod funnel;
pub mod identity;
pub mod mqtt;
pub mod network;
pub mod reachability;
pub mod tailscale;
pub mod tls;

pub use bandwidth::{BandwidthManager, NetworkQualityPreset};
pub use dlna::{BrowseFlag, DidlItem, DidlRes, DlnaRendererProfile};
pub use identity::{
    TailscaleAuthIdentity, evaluate_tailscale_serve_headers, resolve_tailnet_peer_identity,
};
pub use mqtt::{
    IncomingPlayerCommand, MqttConfig, PlayerAttributes, PlayerControls, PlayerTopics,
    SensorDiscovery, build_measurement_sensor_discovery, build_player_device_discovery,
    build_sensor_discovery, create_mqtt_client, parse_broker_url, parse_incoming_command,
    player_topics, topic_safe_id,
};
pub use network::{
    NetworkClass, classify_client, classify_ip, classify_request, home_addresses,
    resolve_client_ip, set_home_addresses, set_trusted_proxies, url_host,
};
pub use reachability::{
    CheckStatus, ReachabilityCheck, ReachabilityReport, RemoteRecommendation, analyze_reachability,
};
pub use tailscale::{
    TailscaleClient, TailscalePeer, TailscaleStatus, TailscaleTransport, TailscaleWhois,
};
