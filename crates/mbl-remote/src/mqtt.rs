//! Home Assistant MQTT Integration (M7.15).
//! Generates MQTT Discovery payloads for media players and diagnostic sensors,
//! formats playback state and lifecycle trigger events, and parses control commands.

use rumqttc::{AsyncClient, EventLoop, LastWill, MqttOptions, QoS};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MqttConfig {
    pub enabled: bool,
    pub broker_url: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub topic_prefix: String,
}

impl Default for MqttConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            broker_url: "mqtt://localhost:1883".into(),
            username: None,
            password: None,
            topic_prefix: "mbl".into(),
        }
    }
}

/// Parses an MQTT broker URL into `(host, port, is_tls)`.
/// Supports `mqtt://host:port`, `mqtts://host:port`, `ssl://host:port`, `tcp://host:port`,
/// and bare `host:port` or `host`.
pub fn parse_broker_url(url: &str) -> Result<(String, u16, bool), String> {
    let s = url.trim();
    let (is_tls, rest) = if let Some(stripped) = s.strip_prefix("mqtts://") {
        (true, stripped)
    } else if let Some(stripped) = s.strip_prefix("ssl://") {
        (true, stripped)
    } else if let Some(stripped) = s.strip_prefix("mqtt://") {
        (false, stripped)
    } else if let Some(stripped) = s.strip_prefix("tcp://") {
        (false, stripped)
    } else {
        (false, s)
    };

    let rest = rest.trim_end_matches('/');
    let (host, port) = if let Some((h, p)) = rest.split_once(':') {
        let port: u16 = p.parse().map_err(|e| format!("invalid MQTT port: {e}"))?;
        (h.to_string(), port)
    } else {
        let default_port = if is_tls { 8883 } else { 1883 };
        (rest.to_string(), default_port)
    };

    if host.is_empty() {
        return Err("empty MQTT host".into());
    }

    Ok((host, port, is_tls))
}

/// Creates a new `(AsyncClient, EventLoop)` from the given `MqttConfig`.
pub fn create_mqtt_client(
    config: &MqttConfig,
    client_suffix: &str,
) -> Result<(AsyncClient, EventLoop), String> {
    let (host, port, is_tls) = parse_broker_url(&config.broker_url)?;
    let client_id = format!("{}_{}_{}", config.topic_prefix, client_suffix, std::process::id());
    let mut options = MqttOptions::new(client_id, host, port);
    options.set_keep_alive(std::time::Duration::from_secs(15));
    if let (Some(u), Some(p)) = (&config.username, &config.password)
        && !u.trim().is_empty()
    {
        options.set_credentials(u.trim(), p);
    }
    let status_topic = format!("{}/status", config.topic_prefix);
    let will = LastWill::new(&status_topic, "offline", QoS::AtLeastOnce, true);
    options.set_last_will(will);

    if is_tls {
        return Err("TLS for MQTT broker is not supported; connect via LAN TCP or Tailscale".into());
    }

    let (client, eventloop) = AsyncClient::new(options, 30);
    Ok((client, eventloop))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HassDeviceInfo {
    pub identifiers: Vec<String>,
    pub name: String,
    pub manufacturer: String,
    pub model: String,
    pub sw_version: String,
}

/// What a player can be told to do. Home Assistant gets a control only for what works:
/// a player with a live command connection takes everything, a playback session without one
/// (an app that only reports progress) can only be stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlayerControls {
    pub play_pause: bool,
    pub stop: bool,
    pub seek: bool,
    pub volume: bool,
    pub next_previous: bool,
}

impl PlayerControls {
    pub const ALL: Self =
        Self { play_pause: true, stop: true, seek: true, volume: true, next_previous: true };
    pub const STOP_ONLY: Self =
        Self { play_pause: false, stop: true, seek: false, volume: false, next_previous: false };
}

/// A player id as used in topics and entity ids: letters, digits, `_` and `-` only, so ids
/// from clients can never add MQTT levels or wildcards.
pub fn topic_safe_id(id: &str) -> String {
    let cleaned: String = id
        .chars()
        .take(96)
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if cleaned.is_empty() { "player".into() } else { cleaned }
}

/// Topics of one player under the prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerTopics {
    /// `playing`, `paused` or `idle`.
    pub state: String,
    /// JSON with title, position, volume … (see [`PlayerAttributes`]).
    pub attributes: String,
    /// `online` / `offline`, retained.
    pub availability: String,
    /// Commands in, see [`parse_incoming_command`].
    pub command: String,
    /// Home Assistant device discovery, retained.
    pub discovery: String,
    /// Where releases before 2.3.1 published a `media_player` config nobody read; cleared.
    pub legacy_discovery: String,
}

pub fn player_topics(topic_prefix: &str, safe_id: &str) -> PlayerTopics {
    let base = format!("{topic_prefix}/player/{safe_id}");
    PlayerTopics {
        state: format!("{base}/state"),
        attributes: format!("{base}/attributes"),
        availability: format!("{base}/availability"),
        command: format!("{base}/command"),
        discovery: format!("homeassistant/device/{topic_prefix}_{safe_id}/config"),
        legacy_discovery: format!("homeassistant/media_player/{topic_prefix}_{safe_id}/config"),
    }
}

/// What a player shows in Home Assistant, published on the attributes topic.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerAttributes {
    pub state: String,
    /// What plays, e.g. `Dark Matter – S2E9 – How to Build the Box`; empty when idle.
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode: Option<i64>,
    /// `movie`, `episode`, `track` …
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_id: Option<i64>,
    pub position_s: i64,
    pub duration_s: i64,
    /// 0–100, whole percent.
    pub progress: i64,
    /// 0–100; absent when MBL does not know it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<u32>,
    pub device_type: String,
    /// Whether Home Assistant can do more than stop it.
    pub controllable: bool,
}

/// Home Assistant device discovery for one player (`homeassistant/device/…/config`): a device
/// with sensors (state, now playing, position, duration, progress) and, for what the player
/// supports, buttons (play, pause, stop, next, previous) and numbers (volume, seek).
pub fn build_player_device_discovery(
    topic_prefix: &str,
    safe_id: &str,
    player_name: &str,
    model: &str,
    controls: PlayerControls,
    server_version: &str,
) -> (String, String) {
    use serde_json::{Map, Value, json};
    let t = player_topics(topic_prefix, safe_id);
    let uid = |key: &str| format!("{topic_prefix}_{safe_id}_{key}");
    let availability = json!([
        { "topic": format!("{topic_prefix}/status") },
        { "topic": t.availability },
    ]);
    let mut cmps = Map::new();
    let mut add = |key: &str, mut cmp: Value| {
        if let Some(obj) = cmp.as_object_mut() {
            obj.insert("unique_id".into(), json!(uid(key)));
            obj.insert("object_id".into(), json!(uid(key)));
            obj.insert("availability".into(), availability.clone());
            obj.insert("availability_mode".into(), json!("all"));
        }
        cmps.insert(key.into(), cmp);
    };
    add(
        "state",
        json!({
            "p": "sensor", "name": "State", "icon": "mdi:play-pause",
            "device_class": "enum", "options": ["playing", "paused", "idle"],
            "state_topic": t.state,
        }),
    );
    add(
        "now_playing",
        json!({
            "p": "sensor", "name": "Now playing", "icon": "mdi:filmstrip",
            "state_topic": t.attributes,
            "value_template": "{{ value_json.title | default('', true) | truncate(250, true) }}",
            "json_attributes_topic": t.attributes,
        }),
    );
    add(
        "position",
        json!({
            "p": "sensor", "name": "Position", "device_class": "duration",
            "unit_of_measurement": "s", "state_topic": t.attributes,
            "value_template": "{{ value_json.position_s }}",
        }),
    );
    add(
        "duration",
        json!({
            "p": "sensor", "name": "Duration", "device_class": "duration",
            "unit_of_measurement": "s", "state_topic": t.attributes,
            "value_template": "{{ value_json.duration_s }}",
            "entity_category": "diagnostic",
        }),
    );
    add(
        "progress",
        json!({
            "p": "sensor", "name": "Progress", "icon": "mdi:progress-clock",
            "unit_of_measurement": "%", "state_topic": t.attributes,
            "value_template": "{{ value_json.progress }}",
        }),
    );
    let mut button = |key: &str, name: &str, icon: &str, payload: &str| {
        add(
            key,
            json!({
                "p": "button", "name": name, "icon": icon,
                "command_topic": t.command, "payload_press": payload,
            }),
        );
    };
    if controls.play_pause {
        button("play", "Play", "mdi:play", "PLAY");
        button("pause", "Pause", "mdi:pause", "PAUSE");
    }
    if controls.stop {
        button("stop", "Stop", "mdi:stop", "STOP");
    }
    if controls.next_previous {
        button("next", "Next episode", "mdi:skip-next", "NEXT");
        button("previous", "Previous episode", "mdi:skip-previous", "PREVIOUS");
    }
    if controls.volume {
        add(
            "volume",
            json!({
                "p": "number", "name": "Volume", "icon": "mdi:volume-high",
                "min": 0, "max": 100, "step": 1, "mode": "slider", "unit_of_measurement": "%",
                "state_topic": t.attributes,
                "value_template": "{{ value_json.volume | default(0) }}",
                "command_topic": t.command,
                "command_template": "VOLUME {{ value | int }}",
            }),
        );
    }
    if controls.seek {
        add(
            "seek",
            json!({
                "p": "number", "name": "Go to position", "icon": "mdi:timer-play-outline",
                "min": 0, "max": 86400, "step": 1, "mode": "box", "unit_of_measurement": "s",
                "state_topic": t.attributes,
                "value_template": "{{ value_json.position_s }}",
                "command_topic": t.command,
                "command_template": "SEEK {{ value | int }}",
            }),
        );
    }
    let payload = json!({
        "dev": {
            "ids": [format!("{topic_prefix}_{safe_id}")],
            "name": format!("MBL {player_name}"),
            "mf": "MBL",
            "mdl": model,
            "sw": server_version,
            "via_device": format!("{topic_prefix}_server"),
        },
        "o": { "name": "MBL", "sw": server_version, "url": "https://github.com/msorenss/mbl" },
        "cmps": cmps,
    });
    (t.discovery, payload.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SensorDiscovery {
    pub name: String,
    pub unique_id: String,
    pub state_topic: String,
    pub icon: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_of_measurement: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state_class: Option<String>,
    pub device: HassDeviceInfo,
}

/// Builds Home Assistant sensor discovery for diagnostic sensors (CPU, thermal throttle, transcode count).
pub fn build_sensor_discovery(
    topic_prefix: &str,
    sensor_id: &str,
    sensor_name: &str,
    icon: &str,
    server_version: &str,
) -> (String, String) {
    let discovery_topic = format!("homeassistant/sensor/{topic_prefix}_{sensor_id}/config");
    let state_topic = format!("{topic_prefix}/sensor/{sensor_id}/state");

    let payload = SensorDiscovery {
        name: format!("MBL {}", sensor_name),
        unique_id: format!("{topic_prefix}_{sensor_id}"),
        state_topic,
        icon: icon.into(),
        unit_of_measurement: None,
        state_class: None,
        device: HassDeviceInfo {
            identifiers: vec![format!("{topic_prefix}_server")],
            name: "MBL Media Server".into(),
            manufacturer: "MBL".into(),
            model: "Server Node".into(),
            sw_version: server_version.into(),
        },
    };

    let json = serde_json::to_string(&payload).unwrap_or_default();
    (discovery_topic, json)
}

/// Builds Home Assistant measurement sensor discovery with units.
pub fn build_measurement_sensor_discovery(
    topic_prefix: &str,
    sensor_id: &str,
    sensor_name: &str,
    icon: &str,
    unit: &str,
    server_version: &str,
) -> (String, String) {
    let discovery_topic = format!("homeassistant/sensor/{topic_prefix}_{sensor_id}/config");
    let state_topic = format!("{topic_prefix}/sensor/{sensor_id}/state");

    let payload = SensorDiscovery {
        name: format!("MBL {}", sensor_name),
        unique_id: format!("{topic_prefix}_{sensor_id}"),
        state_topic,
        icon: icon.into(),
        unit_of_measurement: Some(unit.into()),
        state_class: Some("measurement".into()),
        device: HassDeviceInfo {
            identifiers: vec![format!("{topic_prefix}_server")],
            name: "MBL Media Server".into(),
            manufacturer: "MBL".into(),
            model: "Server Node".into(),
            sw_version: server_version.into(),
        },
    };

    let json = serde_json::to_string(&payload).unwrap_or_default();
    (discovery_topic, json)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IncomingPlayerCommand {
    Play,
    Pause,
    Stop,
    Seek(i64),
    SetVolume(u32),
    /// Pause when playing, otherwise play.
    PlayPause,
    /// The next or previous episode of the show that plays.
    Next,
    Previous,
    /// Start a title (an automation's `PLAY_ITEM 123` or `{"action":"play_item","item_id":123}`).
    PlayItem {
        item_id: i64,
        start_ms: Option<i64>,
    },
    Unknown(String),
}

fn play_item(item: Option<i64>, start_s: Option<f64>) -> Option<IncomingPlayerCommand> {
    let item_id = item.filter(|id| *id > 0)?;
    let start_ms = match start_s {
        Some(s) if s.is_finite() && s >= 0.0 => Some((s * 1000.0) as i64),
        Some(_) => return None,
        None => None,
    };
    Some(IncomingPlayerCommand::PlayItem { item_id, start_ms })
}

/// Parses raw text received on a player's command topic.
pub fn parse_incoming_command(msg: &str) -> IncomingPlayerCommand {
    let trimmed = msg.trim();
    if trimmed.eq_ignore_ascii_case("PLAY") || trimmed.eq_ignore_ascii_case("RESUME") {
        IncomingPlayerCommand::Play
    } else if trimmed.eq_ignore_ascii_case("PAUSE") {
        IncomingPlayerCommand::Pause
    } else if trimmed.eq_ignore_ascii_case("STOP") {
        IncomingPlayerCommand::Stop
    } else if trimmed.eq_ignore_ascii_case("PLAY_PAUSE") || trimmed.eq_ignore_ascii_case("TOGGLE") {
        IncomingPlayerCommand::PlayPause
    } else if trimmed.eq_ignore_ascii_case("NEXT") {
        IncomingPlayerCommand::Next
    } else if trimmed.eq_ignore_ascii_case("PREVIOUS") || trimmed.eq_ignore_ascii_case("PREV") {
        IncomingPlayerCommand::Previous
    } else if let Some(rest) = trimmed
        .get(..10)
        .filter(|head| head.eq_ignore_ascii_case("PLAY_ITEM "))
        .map(|_| &trimmed[10..])
    {
        let mut parts = rest.split_whitespace();
        let item = parts.next().and_then(|v| v.parse::<i64>().ok());
        let start = match parts.next() {
            Some(v) => match v.parse::<f64>() {
                Ok(s) => Some(s),
                Err(_) => return IncomingPlayerCommand::Unknown(trimmed.to_owned()),
            },
            None => None,
        };
        if parts.next().is_some() {
            return IncomingPlayerCommand::Unknown(trimmed.to_owned());
        }
        play_item(item, start).unwrap_or_else(|| IncomingPlayerCommand::Unknown(trimmed.to_owned()))
    } else if let Some(seek_s) = trimmed.strip_prefix("SEEK ") {
        if let Ok(sec) = seek_s.trim().parse::<f64>() {
            IncomingPlayerCommand::Seek((sec * 1000.0) as i64)
        } else {
            IncomingPlayerCommand::Unknown(trimmed.to_owned())
        }
    } else if let Some(vol_s) = trimmed.strip_prefix("VOLUME ") {
        let vol_str = vol_s.trim();
        if let Ok(vol) = vol_str.parse::<u32>() {
            IncomingPlayerCommand::SetVolume(vol.min(100))
        } else if let Ok(vol_f) = vol_str.parse::<f64>() {
            if (0.0..=1.0).contains(&vol_f) {
                IncomingPlayerCommand::SetVolume((vol_f * 100.0).round() as u32)
            } else {
                IncomingPlayerCommand::SetVolume(vol_f.clamp(0.0, 100.0).round() as u32)
            }
        } else {
            IncomingPlayerCommand::Unknown(trimmed.to_owned())
        }
    } else if trimmed.starts_with('{') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            let action = val
                .get("action")
                .or_else(|| val.get("command"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            match action.to_lowercase().as_str() {
                "play" | "resume" => IncomingPlayerCommand::Play,
                "pause" => IncomingPlayerCommand::Pause,
                "stop" => IncomingPlayerCommand::Stop,
                "play_pause" | "toggle" => IncomingPlayerCommand::PlayPause,
                "next" => IncomingPlayerCommand::Next,
                "previous" | "prev" => IncomingPlayerCommand::Previous,
                "play_item" => play_item(
                    val.get("item_id").and_then(serde_json::Value::as_i64),
                    val.get("start").and_then(serde_json::Value::as_f64),
                )
                .unwrap_or_else(|| IncomingPlayerCommand::Unknown(trimmed.to_owned())),
                "seek" => {
                    let pos_ms = val.get("position_ms").and_then(|v| v.as_i64()).or_else(|| {
                        val.get("position").and_then(|v| v.as_f64()).map(|s| (s * 1000.0) as i64)
                    });
                    if let Some(pos) = pos_ms {
                        IncomingPlayerCommand::Seek(pos)
                    } else {
                        IncomingPlayerCommand::Unknown(trimmed.to_owned())
                    }
                }
                "volume" | "set_volume" => {
                    let vol = val
                        .get("volume")
                        .and_then(|v| v.as_f64())
                        .or_else(|| val.get("level").and_then(|v| v.as_f64()));
                    if let Some(v) = vol {
                        let vol_int = if (0.0..=1.0).contains(&v)
                            && !val.get("volume").is_some_and(|x| x.is_i64() && v == 1.0)
                        {
                            (v * 100.0).round() as u32
                        } else {
                            v.clamp(0.0, 100.0).round() as u32
                        };
                        IncomingPlayerCommand::SetVolume(vol_int)
                    } else {
                        IncomingPlayerCommand::Unknown(trimmed.to_owned())
                    }
                }
                _ => IncomingPlayerCommand::Unknown(trimmed.to_owned()),
            }
        } else {
            IncomingPlayerCommand::Unknown(trimmed.to_owned())
        }
    } else {
        IncomingPlayerCommand::Unknown(trimmed.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_device_discovery_has_the_entities_the_player_supports() {
        let (topic, json) = build_player_device_discovery(
            "mbl",
            "living_room_tv",
            "Living Room TV",
            "web",
            PlayerControls::ALL,
            "2.3.1",
        );
        assert_eq!(topic, "homeassistant/device/mbl_living_room_tv/config");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["dev"]["name"], "MBL Living Room TV");
        assert_eq!(v["dev"]["ids"][0], "mbl_living_room_tv");
        assert_eq!(v["o"]["name"], "MBL");
        let cmps = v["cmps"].as_object().unwrap();
        for key in [
            "state",
            "now_playing",
            "position",
            "duration",
            "progress",
            "play",
            "pause",
            "stop",
            "next",
            "previous",
            "volume",
            "seek",
        ] {
            let c = &cmps[key];
            assert!(c.is_object(), "{key} missing");
            assert_eq!(c["unique_id"], format!("mbl_living_room_tv_{key}"));
            assert_eq!(c["availability_mode"], "all");
            assert_eq!(c["availability"][0]["topic"], "mbl/status");
            assert_eq!(c["availability"][1]["topic"], "mbl/player/living_room_tv/availability");
        }
        assert_eq!(cmps["play"]["p"], "button");
        assert_eq!(cmps["play"]["command_topic"], "mbl/player/living_room_tv/command");
        assert_eq!(cmps["play"]["payload_press"], "PLAY");
        assert_eq!(cmps["next"]["payload_press"], "NEXT");
        assert_eq!(cmps["volume"]["p"], "number");
        assert_eq!(cmps["volume"]["command_template"], "VOLUME {{ value | int }}");
        assert_eq!(cmps["seek"]["command_template"], "SEEK {{ value | int }}");
        assert_eq!(cmps["state"]["state_topic"], "mbl/player/living_room_tv/state");
        assert_eq!(
            cmps["now_playing"]["json_attributes_topic"],
            "mbl/player/living_room_tv/attributes"
        );

        // A session that can only be stopped gets no buttons it cannot carry out.
        let (_, json) = build_player_device_discovery(
            "mbl",
            "session_abc",
            "Android",
            "android",
            PlayerControls::STOP_ONLY,
            "2.3.1",
        );
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let cmps = v["cmps"].as_object().unwrap();
        assert!(cmps.contains_key("stop") && cmps.contains_key("now_playing"));
        for key in ["play", "pause", "next", "previous", "volume", "seek"] {
            assert!(!cmps.contains_key(key), "{key} should be absent");
        }
    }

    #[test]
    fn player_ids_cannot_add_topic_levels_or_wildcards() {
        assert_eq!(topic_safe_id("web-1a2b_3"), "web-1a2b_3");
        assert_eq!(topic_safe_id("a/b+#c d"), "a_b__c_d");
        assert_eq!(topic_safe_id(""), "player");
        assert_eq!(topic_safe_id(&"x".repeat(200)).len(), 96);
        let t = player_topics("mbl", "tv");
        assert_eq!(t.legacy_discovery, "homeassistant/media_player/mbl_tv/config");
        assert_eq!(t.availability, "mbl/player/tv/availability");
    }

    #[test]
    fn attributes_leave_out_what_is_unknown() {
        let a = PlayerAttributes {
            state: "idle".into(),
            device_type: "web".into(),
            ..Default::default()
        };
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["title"], "");
        assert!(v.get("volume").is_none() && v.get("series").is_none());
    }

    #[test]
    fn command_parsing() {
        assert_eq!(parse_incoming_command("PLAY"), IncomingPlayerCommand::Play);
        assert_eq!(parse_incoming_command("pause"), IncomingPlayerCommand::Pause);
        assert_eq!(parse_incoming_command("SEEK 45.5"), IncomingPlayerCommand::Seek(45500));
        assert_eq!(parse_incoming_command("VOLUME 75"), IncomingPlayerCommand::SetVolume(75));
        assert_eq!(parse_incoming_command("VOLUME 0.8"), IncomingPlayerCommand::SetVolume(80));
        assert_eq!(
            parse_incoming_command("{\"action\": \"seek\", \"position\": 12.5}"),
            IncomingPlayerCommand::Seek(12500)
        );
        assert_eq!(
            parse_incoming_command("{\"action\": \"volume\", \"volume\": 50}"),
            IncomingPlayerCommand::SetVolume(50)
        );
        assert_eq!(parse_incoming_command("NEXT"), IncomingPlayerCommand::Next);
        assert_eq!(parse_incoming_command("prev"), IncomingPlayerCommand::Previous);
        assert_eq!(parse_incoming_command("PLAY_PAUSE"), IncomingPlayerCommand::PlayPause);
        assert_eq!(
            parse_incoming_command("PLAY_ITEM 979"),
            IncomingPlayerCommand::PlayItem { item_id: 979, start_ms: None }
        );
        assert_eq!(
            parse_incoming_command("play_item 979 60.5"),
            IncomingPlayerCommand::PlayItem { item_id: 979, start_ms: Some(60_500) }
        );
        assert_eq!(
            parse_incoming_command("{\"action\": \"play_item\", \"item_id\": 5, \"start\": 10}"),
            IncomingPlayerCommand::PlayItem { item_id: 5, start_ms: Some(10_000) }
        );
        for bad in ["PLAY_ITEM", "PLAY_ITEM x", "PLAY_ITEM 0", "PLAY_ITEM 5 -1", "PLAY_ITEM 5 1 2"]
        {
            assert!(
                matches!(parse_incoming_command(bad), IncomingPlayerCommand::Unknown(_)),
                "{bad}"
            );
        }
    }

    #[test]
    fn broker_url_parsing() {
        assert_eq!(
            parse_broker_url("mqtt://192.168.68.147:1883").unwrap(),
            ("192.168.68.147".into(), 1883, false)
        );
        assert_eq!(
            parse_broker_url("mqtts://broker.example.com:8883/").unwrap(),
            ("broker.example.com".into(), 8883, true)
        );
        assert_eq!(parse_broker_url("localhost").unwrap(), ("localhost".into(), 1883, false));
    }
}
