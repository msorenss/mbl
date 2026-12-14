//! MQTT Background Worker for Home Assistant discovery, live player telemetry and command dispatch.
//!
//! Synchronizes with the database settings every few seconds so that enabling/disabling MQTT or
//! modifying broker credentials takes effect without server restarts.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use mbl_core::{Actor, ItemId, MediaKind, UserId};
use mbl_db::Db;
use mbl_db::repo::settings::SettingsRepo;
use mbl_remote::mqtt::{
    IncomingPlayerCommand, MqttConfig, PlayerAttributes, PlayerControls,
    build_measurement_sensor_discovery, build_player_device_discovery, build_sensor_discovery,
    create_mqtt_client, parse_incoming_command, player_topics, topic_safe_id,
};
use mbl_service::PlaybackState;
use mbl_service::playback::PlaybackStopRequest;
use mbl_service::players::PlayerCommand;
use rumqttc::{AsyncClient, Event, Packet, QoS};
use tokio_util::sync::CancellationToken;

const POLL_SETTINGS_INTERVAL: Duration = Duration::from_secs(5);
const TELEMETRY_INTERVAL: Duration = Duration::from_secs(2);
/// Unchanged state is sent again this often, so Home Assistant catches up after a restart.
const REPUBLISH_INTERVAL: Duration = Duration::from_secs(30);
/// A player gone this long is removed from Home Assistant (browser tabs come and go).
const REMOVE_AFTER: Duration = Duration::from_secs(600);
/// Titles looked up for players; cleared when it grows past this.
const TITLE_CACHE_MAX: usize = 512;

async fn desired_config(repo: &SettingsRepo) -> Option<MqttConfig> {
    let enabled = repo.get("mqtt_enabled").await.ok().flatten().as_deref() == Some("true");
    if !enabled {
        return None;
    }
    let broker_url = repo
        .get("mqtt_broker_url")
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "mqtt://localhost:1883".into());
    let username = repo.get("mqtt_username").await.ok().flatten();
    let password = repo.get("mqtt_password").await.ok().flatten();
    let topic_prefix =
        repo.get("mqtt_topic_prefix").await.ok().flatten().unwrap_or_else(|| "mbl".into());

    Some(MqttConfig { enabled: true, broker_url, username, password, topic_prefix })
}

/// Run until `stop` is cancelled, keeping the MQTT connection in sync with the database settings.
pub async fn run(db: Db, services: mbl_service::Services, stop: CancellationToken) {
    let repo_db = db.clone();
    let repo = SettingsRepo::new(db);
    let mut current_config: Option<MqttConfig> = None;
    let mut worker_stop: Option<CancellationToken> = None;

    loop {
        let want = desired_config(&repo).await;
        let config_changed = match (&current_config, &want) {
            (None, None) => false,
            (Some(a), Some(b)) => {
                a.broker_url != b.broker_url
                    || a.username != b.username
                    || a.password != b.password
                    || a.topic_prefix != b.topic_prefix
            }
            _ => true,
        };

        if config_changed {
            if let Some(child_stop) = worker_stop.take() {
                child_stop.cancel();
            }
            current_config = want.clone();
            if let Some(config) = want {
                let child_stop = CancellationToken::new();
                worker_stop = Some(child_stop.clone());
                let services_clone = services.clone();
                let db_clone = repo_db.clone();
                tokio::spawn(async move {
                    run_client(config, db_clone, services_clone, child_stop).await;
                });
            }
        }

        tokio::select! {
            () = stop.cancelled() => break,
            () = tokio::time::sleep(POLL_SETTINGS_INTERVAL) => {}
        }
    }

    if let Some(child_stop) = worker_stop {
        child_stop.cancel();
    }
}

/// Who a Home Assistant player is in MBL, for carrying out its commands.
#[derive(Debug, Clone)]
enum Target {
    /// A registered player (web, TV …); `connected` when it has a live command channel.
    Registered { id: String, owner: Option<UserId>, connected: bool },
    /// A playback session no registered player stands for (an app that only reports progress).
    Session { id: String, user: UserId },
}

/// One player as Home Assistant sees it.
#[derive(Debug, Clone)]
struct HaPlayer {
    safe_id: String,
    name: String,
    model: String,
    controls: PlayerControls,
    attributes: PlayerAttributes,
    target: Target,
}

/// What was last sent for a player.
#[derive(Debug)]
struct Published {
    name: String,
    controls: PlayerControls,
    state: String,
    attributes: String,
    sent_at: Instant,
    gone_since: Option<Instant>,
}

/// A title as shown in Home Assistant.
#[derive(Debug, Clone, Default)]
struct NowPlaying {
    title: String,
    series: Option<String>,
    season: Option<i64>,
    episode: Option<i64>,
    media_type: Option<String>,
}

fn ha_state(state: &str) -> &'static str {
    match state.to_ascii_lowercase().as_str() {
        "playing" | "buffering" => "playing",
        "paused" => "paused",
        _ => "idle",
    }
}

fn progress(position_ms: i64, duration_ms: i64) -> i64 {
    if duration_ms <= 0 { 0 } else { (position_ms.max(0) * 100 / duration_ms).clamp(0, 100) }
}

async fn now_playing(
    services: &mbl_service::Services,
    cache: &mut HashMap<ItemId, NowPlaying>,
    item: ItemId,
    fallback: &str,
) -> NowPlaying {
    if let Some(found) = cache.get(&item) {
        return found.clone();
    }
    let server = Actor::admin(UserId(1));
    let found = match services.items.get(&server, item).await {
        Ok(detail) => {
            let mut np = NowPlaying {
                title: detail.title.clone(),
                media_type: Some(format!("{:?}", detail.kind).to_ascii_lowercase()),
                ..Default::default()
            };
            match detail.kind {
                MediaKind::Episode => {
                    np.season = detail.parent_idx;
                    np.episode = detail.idx;
                    if let Some(season) = detail.parent_id
                        && let Ok(season) = services.items.get(&server, season).await
                    {
                        np.season = np.season.or(season.idx);
                        let show = match season.parent_id {
                            Some(show) => services.items.get(&server, show).await.ok(),
                            None => None,
                        };
                        np.series = Some(show.map_or(season.title, |s| s.title));
                    }
                    let numbers = match (np.season, np.episode) {
                        (Some(s), Some(e)) => format!("S{s}E{e} – "),
                        (None, Some(e)) => format!("E{e} – "),
                        _ => String::new(),
                    };
                    np.title = match &np.series {
                        Some(series) => format!("{series} – {numbers}{}", detail.title),
                        None => format!("{numbers}{}", detail.title),
                    };
                }
                MediaKind::Movie => {
                    if let Some(year) = detail.year {
                        np.title = format!("{} ({year})", detail.title);
                    }
                }
                _ => {}
            }
            np
        }
        Err(_) => NowPlaying { title: fallback.to_owned(), ..Default::default() },
    };
    if cache.len() >= TITLE_CACHE_MAX {
        cache.clear();
    }
    cache.insert(item, found.clone());
    found
}

/// Registered players, then playback sessions that no registered player stands for.
async fn collect_players(
    services: &mbl_service::Services,
    titles: &mut HashMap<ItemId, NowPlaying>,
) -> Vec<HaPlayer> {
    let server = Actor::admin(UserId(1));
    let registered = services.players.snapshot();
    let mut out = Vec::new();
    for (info, owner, connected) in &registered {
        let np = match info.now_playing_item_id {
            Some(item) => Some(now_playing(services, titles, item, "").await),
            None => None,
        };
        let state = ha_state(&info.state).to_owned();
        let np = if state == "idle" { None } else { np };
        out.push(HaPlayer {
            safe_id: topic_safe_id(&info.id),
            name: info.name.clone(),
            model: info.device_type.clone(),
            controls: if *connected { PlayerControls::ALL } else { PlayerControls::default() },
            attributes: PlayerAttributes {
                title: np.as_ref().map(|n| n.title.clone()).unwrap_or_default(),
                series: np.as_ref().and_then(|n| n.series.clone()),
                season: np.as_ref().and_then(|n| n.season),
                episode: np.as_ref().and_then(|n| n.episode),
                media_type: np.as_ref().and_then(|n| n.media_type.clone()),
                item_id: if state == "idle" { None } else { info.now_playing_item_id.map(|i| i.0) },
                position_s: info.position_ms.max(0) / 1000,
                duration_s: info.duration_ms.max(0) / 1000,
                progress: progress(info.position_ms, info.duration_ms),
                volume: Some(info.volume.min(100)),
                device_type: info.device_type.clone(),
                controllable: *connected,
                state,
            },
            target: Target::Registered {
                id: info.id.clone(),
                owner: *owner,
                connected: *connected,
            },
        });
    }
    for session in services.playback.list_active(&server) {
        let covered = registered.iter().any(|(info, owner, _)| {
            *owner == Some(session.user_id) && info.now_playing_item_id == Some(session.item_id)
        });
        if covered {
            continue;
        }
        let np = now_playing(services, titles, session.item_id, &session.title).await;
        let state = match session.state {
            PlaybackState::Paused => "paused",
            PlaybackState::Playing | PlaybackState::Buffering => "playing",
        };
        let position = i64::try_from(session.position_ms).unwrap_or(i64::MAX);
        let duration = i64::try_from(session.duration_ms).unwrap_or(i64::MAX);
        let device = session.device.clone().unwrap_or_else(|| session.profile_name.clone());
        out.push(HaPlayer {
            safe_id: topic_safe_id(&format!("session_{}", session.session_id)),
            name: format!("Playback on {device}"),
            model: session.profile_name.clone(),
            controls: PlayerControls::STOP_ONLY,
            attributes: PlayerAttributes {
                state: state.into(),
                title: np.title,
                series: np.series,
                season: np.season,
                episode: np.episode,
                media_type: np.media_type,
                item_id: Some(session.item_id.0),
                position_s: position / 1000,
                duration_s: duration / 1000,
                progress: progress(position, duration),
                volume: None,
                device_type: session.profile_name.clone(),
                controllable: false,
            },
            target: Target::Session { id: session.session_id.clone(), user: session.user_id },
        });
    }
    out
}

async fn publish(client: &AsyncClient, topic: &str, retain: bool, payload: impl Into<Vec<u8>>) {
    if let Err(e) = client.publish(topic, QoS::AtLeastOnce, retain, payload).await {
        tracing::debug!(error = %e, topic, "MQTT publish failed");
    }
}

async fn sync_players(
    client: &AsyncClient,
    prefix: &str,
    server_version: &str,
    players: &[HaPlayer],
    published: &mut HashMap<String, Published>,
    targets: &mut HashMap<String, (Target, String)>,
) {
    let now = Instant::now();
    let mut seen = HashSet::new();
    for player in players {
        if !seen.insert(player.safe_id.clone()) {
            continue; // two ids that clean to the same topic: the first one wins
        }
        let topics = player_topics(prefix, &player.safe_id);
        let state = player.attributes.state.clone();
        let attributes = serde_json::to_string(&player.attributes).unwrap_or_default();
        targets.insert(player.safe_id.clone(), (player.target.clone(), state.clone()));
        let entry = published.get_mut(&player.safe_id);
        let fresh = entry.is_none();
        let rediscover =
            entry.as_ref().is_none_or(|p| p.controls != player.controls || p.name != player.name);
        let came_back = entry.as_ref().is_some_and(|p| p.gone_since.is_some());
        if rediscover {
            let (topic, payload) = build_player_device_discovery(
                prefix,
                &player.safe_id,
                &player.name,
                &player.model,
                player.controls,
                server_version,
            );
            publish(client, &topic, true, payload).await;
            if fresh {
                // Releases before 2.3.1 announced a `media_player` nobody read; drop it.
                publish(client, &topics.legacy_discovery, true, Vec::new()).await;
                tracing::info!(player = %player.safe_id, name = %player.name, "Published Home Assistant MQTT discovery for player");
            }
        }
        if fresh || came_back {
            publish(client, &topics.availability, true, "online").await;
        }
        let due = entry.as_ref().is_none_or(|p| {
            p.state != state
                || p.attributes != attributes
                || now.duration_since(p.sent_at) >= REPUBLISH_INTERVAL
                || came_back
                || rediscover
        });
        if due {
            publish(client, &topics.state, false, state.clone()).await;
            publish(client, &topics.attributes, false, attributes.clone()).await;
        }
        let record = published.entry(player.safe_id.clone()).or_insert_with(|| Published {
            name: String::new(),
            controls: PlayerControls::default(),
            state: String::new(),
            attributes: String::new(),
            sent_at: now,
            gone_since: None,
        });
        record.name = player.name.clone();
        record.controls = player.controls;
        record.gone_since = None;
        if due {
            record.state = state;
            record.attributes = attributes;
            record.sent_at = now;
        }
    }
    let mut removed = Vec::new();
    for (safe_id, record) in published.iter_mut() {
        if seen.contains(safe_id) {
            continue;
        }
        let topics = player_topics(prefix, safe_id);
        match record.gone_since {
            None => {
                record.gone_since = Some(now);
                publish(client, &topics.state, false, "idle").await;
                publish(client, &topics.availability, true, "offline").await;
            }
            Some(since) if now.duration_since(since) >= REMOVE_AFTER => {
                // An empty retained config removes the device and its entities from Home Assistant.
                publish(client, &topics.discovery, true, Vec::new()).await;
                publish(client, &topics.availability, true, Vec::new()).await;
                removed.push(safe_id.clone());
            }
            Some(_) => {}
        }
    }
    for safe_id in removed {
        published.remove(&safe_id);
        targets.remove(&safe_id);
        tracing::info!(player = %safe_id, "Removed Home Assistant MQTT player that is gone");
    }
}

async fn run_client(
    config: MqttConfig,
    db: Db,
    services: mbl_service::Services,
    stop: CancellationToken,
) {
    tracing::info!(broker = %config.broker_url, prefix = %config.topic_prefix, "Starting MQTT client bridge");

    let (client, mut eventloop) = match create_mqtt_client(&config, "bridge") {
        Ok(c) => c,
        Err(err) => {
            tracing::error!(error = %err, "Failed to create MQTT client");
            return;
        }
    };

    let server_version = env!("CARGO_PKG_VERSION");
    let status_topic = format!("{}/status", config.topic_prefix);
    let prefix = config.topic_prefix.clone();

    let mut published: HashMap<String, Published> = HashMap::new();
    let mut targets: HashMap<String, (Target, String)> = HashMap::new();
    let mut titles: HashMap<ItemId, NowPlaying> = HashMap::new();
    let mut telemetry_ticker = tokio::time::interval(TELEMETRY_INTERVAL);
    telemetry_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut title_cache_reset = Instant::now();

    let server_actor = Actor::admin(UserId(1));

    loop {
        tokio::select! {
            () = stop.cancelled() => {
                tracing::info!("Stopping MQTT client bridge");
                let _ = client.publish(&status_topic, QoS::AtLeastOnce, true, "offline").await;
                let sensor_status_topic = format!("{prefix}/sensor/server_status/state");
                let _ = client.publish(&sensor_status_topic, QoS::AtLeastOnce, true, "offline").await;
                let _ = client.disconnect().await;
                break;
            }
            _ = telemetry_ticker.tick() => {
                publish(&client, &status_topic, true, "online").await;
                let sensor_status_topic = format!("{prefix}/sensor/server_status/state");
                publish(&client, &sensor_status_topic, true, "online").await;

                let active_sessions = services.playback.list_active(&server_actor);
                let active_sessions_topic = format!("{prefix}/sensor/active_sessions/state");
                publish(&client, &active_sessions_topic, false, active_sessions.len().to_string()).await;

                // Titles are edited now and then; look them up again every 10 minutes.
                if title_cache_reset.elapsed() >= REMOVE_AFTER {
                    titles.clear();
                    title_cache_reset = Instant::now();
                }
                let players = collect_players(&services, &mut titles).await;
                sync_players(&client, &prefix, server_version, &players, &mut published, &mut targets).await;
            }
            event_result = eventloop.poll() => {
                match event_result {
                    Ok(Event::Incoming(Packet::ConnAck(_))) => {
                        tracing::info!(broker = %config.broker_url, "Connected to MQTT broker");
                        // A broker without persistence forgot the retained configs: send them again.
                        published.clear();

                        let (status_disc_topic, status_disc_payload) = build_sensor_discovery(
                            &prefix,
                            "server_status",
                            "Server Status",
                            "mdi:server",
                            server_version,
                        );
                        publish(&client, &status_disc_topic, true, status_disc_payload).await;

                        let (sessions_disc_topic, sessions_disc_payload) = build_measurement_sensor_discovery(
                            &prefix,
                            "active_sessions",
                            "Active Playback Sessions",
                            "mdi:play-circle-outline",
                            "sessions",
                            server_version,
                        );
                        publish(&client, &sessions_disc_topic, true, sessions_disc_payload).await;

                        let player_cmd_topic = format!("{prefix}/player/+/command");
                        if let Err(e) = client.subscribe(&player_cmd_topic, QoS::AtLeastOnce).await {
                            tracing::warn!(error = %e, topic = %player_cmd_topic, "Failed to subscribe to MQTT player command topic");
                        } else {
                            tracing::info!(topic = %player_cmd_topic, "Subscribed to MQTT player command topic");
                        }
                    }
                    Ok(Event::Incoming(Packet::Publish(message))) => {
                        let Ok(payload) = String::from_utf8(message.payload.to_vec()) else {
                            continue;
                        };
                        let expected_prefix = format!("{prefix}/player/");
                        if let Some(suffix) = message.topic.strip_prefix(&expected_prefix)
                            && let Some(safe_id) = suffix.strip_suffix("/command")
                        {
                            let cmd = parse_incoming_command(&payload);
                            match targets.get(safe_id) {
                                Some((target, state)) => {
                                    tracing::info!(player = safe_id, ?cmd, "Received MQTT player command");
                                    dispatch_command(&db, &services, target, state, cmd).await;
                                }
                                None => tracing::warn!(player = safe_id, "MQTT command for an unknown player ignored"),
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "MQTT connection error; reconnecting...");
                        tokio::time::sleep(Duration::from_secs(3)).await;
                    }
                    _ => {}
                }
            }
        }
    }
}

/// The user a command acts for: the player's owner with their own rights, or the server for
/// trusted in-process players.
async fn owner_actor(db: &Db, owner: Option<UserId>) -> Option<Actor> {
    match owner {
        None => Some(Actor::admin(UserId(1))),
        Some(user) => mbl_db::repo::access::actor_for_user(db, user).await.ok().flatten(),
    }
}

async fn dispatch_command(
    db: &Db,
    services: &mbl_service::Services,
    target: &Target,
    state: &str,
    cmd: IncomingPlayerCommand,
) {
    let server = Actor::admin(UserId(1));
    match target {
        Target::Session { id, user } => {
            if cmd != IncomingPlayerCommand::Stop {
                tracing::warn!(session = %id, ?cmd, "this playback has no command channel; Home Assistant can only stop it");
                return;
            }
            let Some(actor) = owner_actor(db, Some(*user)).await else {
                return;
            };
            match services
                .playback
                .stop(&actor, id, PlaybackStopRequest { position_ms: None })
                .await
            {
                Ok(_) => tracing::info!(session = %id, "Stopped playback session via MQTT"),
                Err(e) => tracing::warn!(session = %id, error = %e, "MQTT stop failed"),
            }
        }
        Target::Registered { id, owner, connected } => {
            if !connected {
                tracing::warn!(player = %id, ?cmd, "the player has no command connection now");
                return;
            }
            let command = match cmd {
                IncomingPlayerCommand::Play => PlayerCommand::Resume,
                IncomingPlayerCommand::Pause => PlayerCommand::Pause,
                IncomingPlayerCommand::PlayPause if state == "playing" => PlayerCommand::Pause,
                IncomingPlayerCommand::PlayPause => PlayerCommand::Resume,
                IncomingPlayerCommand::Stop => PlayerCommand::Stop { message: None },
                IncomingPlayerCommand::Seek(position_ms) => {
                    PlayerCommand::Seek { position_ms: position_ms.max(0) }
                }
                IncomingPlayerCommand::SetVolume(volume) => {
                    PlayerCommand::SetVolume { volume: volume.min(100) }
                }
                IncomingPlayerCommand::Next | IncomingPlayerCommand::Previous => {
                    let forward = cmd == IncomingPlayerCommand::Next;
                    let Some(actor) = owner_actor(db, *owner).await else {
                        return;
                    };
                    let Some(current) =
                        services.players.get_player(id).and_then(|p| p.now_playing_item_id)
                    else {
                        tracing::warn!(player = %id, "nothing plays, so there is no next or previous episode");
                        return;
                    };
                    match services.items.adjacent_episode(&actor, current, forward).await {
                        Ok(Some(item_id)) => PlayerCommand::Play { item_id, start_ms: None },
                        Ok(None) => {
                            tracing::info!(player = %id, forward, "no episode in that direction");
                            return;
                        }
                        Err(e) => {
                            tracing::warn!(player = %id, error = %e, "could not find the episode");
                            return;
                        }
                    }
                }
                IncomingPlayerCommand::PlayItem { item_id, start_ms } => {
                    // Only what the player's owner may watch (libraries, age limit).
                    let Some(actor) = owner_actor(db, *owner).await else {
                        return;
                    };
                    let item_id = ItemId(item_id);
                    if let Err(e) = services.items.get(&actor, item_id).await {
                        tracing::warn!(player = %id, item = item_id.0, error = %e, "MQTT play_item refused");
                        return;
                    }
                    PlayerCommand::Play { item_id, start_ms }
                }
                IncomingPlayerCommand::Unknown(raw) => {
                    tracing::warn!(player = %id, raw, "Unknown MQTT command ignored");
                    return;
                }
            };
            if let Err(e) = services.players.send_command(&server, id, command) {
                tracing::warn!(player = %id, error = %e, "MQTT player command failed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_and_progress_for_home_assistant() {
        assert_eq!(ha_state("Playing"), "playing");
        assert_eq!(ha_state("buffering"), "playing");
        assert_eq!(ha_state("paused"), "paused");
        assert_eq!(ha_state("stopped"), "idle");
        assert_eq!(progress(30_000, 60_000), 50);
        assert_eq!(progress(90_000, 60_000), 100);
        assert_eq!(progress(10, 0), 0);
        assert_eq!(progress(-5, 100), 0);
    }
}
