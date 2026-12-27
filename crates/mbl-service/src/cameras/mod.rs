//! The home's cameras, from the recorder Frigate.
//!
//! MBL stands between the apps and Frigate: the apps only ever get addresses on this server, and
//! Frigate's address and password stay here. An administrator chooses which accounts may look.
//! Nothing is changed in Frigate.
mod frigate;
mod parts;
mod viewing;

use crate::StreamService;
use axum::body::Bytes;
use frigate::{Connection, Frigate, KnownCamera, Login};
use mbl_core::{Actor, Error, Result, UserId, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::cameras as repo;
use mbl_db::repo::settings::SettingsRepo;
pub use parts::RecordedPart;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use utoipa::ToSchema;
pub use viewing::{CameraFile, CameraViewing};

const DAY_MS: i64 = 86_400_000;
/// The clock is not worth a longer wait for the recording itself.
const TIMES_WAIT: Duration = Duration::from_secs(2);
/// Several people looking at the overview share a still this long.
const STILL_KEPT: Duration = Duration::from_millis(900);

/// How MBL reaches Frigate, and who may see its cameras. The passwords are never sent out.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CameraSettings {
    pub enabled: bool,
    /// Frigate's address, e.g. `http://192.168.1.10:8971`.
    pub url: String,
    /// Empty for Frigate's port without sign-in.
    pub user: String,
    pub has_password: bool,
    /// Where the cameras' live streams are; empty for port 8554 at the same host.
    pub stream_url: String,
    /// Empty when the live streams need no sign-in.
    pub stream_user: String,
    pub has_stream_password: bool,
    /// Accept a certificate that Frigate made itself.
    pub allow_self_signed: bool,
    /// Accounts that may see the cameras. Administrators always may.
    pub viewers: Vec<UserId>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCameraSettings {
    pub enabled: bool,
    pub url: String,
    #[serde(default)]
    pub user: String,
    /// New password; leave out to keep the stored one.
    pub password: Option<String>,
    #[serde(default)]
    pub stream_url: String,
    #[serde(default)]
    pub stream_user: String,
    /// Password for the live streams; leave out to use the stored one.
    pub stream_password: Option<String>,
    #[serde(default)]
    pub allow_self_signed: bool,
    #[serde(default)]
    pub viewers: Vec<UserId>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TestCameraConnection {
    pub url: String,
    #[serde(default)]
    pub user: String,
    /// Leave out to use the stored password.
    pub password: Option<String>,
    #[serde(default)]
    pub stream_url: String,
    #[serde(default)]
    pub stream_user: String,
    /// Password for the live streams; leave out to use the stored one.
    pub stream_password: Option<String>,
    #[serde(default)]
    pub allow_self_signed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CameraConnectionReport {
    pub version: String,
    pub cameras: Vec<Camera>,
    /// False: stills, events and recordings work, but live pictures do not.
    pub live_reachable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Camera {
    pub id: String,
    pub name: String,
    /// Size of the still, to give it the right shape before it has come.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Has a live stream. Without one, show stills.
    pub live: bool,
    /// Has a smaller live stream too.
    pub small_live: bool,
}

/// What the signed-in account may see.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CameraList {
    /// False: hide the cameras in the menu. They are off, or not for this account.
    pub available: bool,
    pub cameras: Vec<Camera>,
    /// Why the list is empty although the cameras are available.
    pub problem: Option<String>,
}

/// Something Frigate saw, e.g. a person.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CameraEvent {
    pub id: String,
    pub camera: String,
    /// Frigate's name for it, e.g. `person`.
    pub label: String,
    /// Who or what more precisely, e.g. a known face or a parcel service.
    pub sub_label: Option<String>,
    pub start: i64,
    /// None while it is still going on.
    pub end: Option<i64>,
    /// How sure Frigate was, 0 to 1.
    pub score: Option<f64>,
    pub has_clip: bool,
}

#[derive(Debug, Clone, Default, Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct CameraEventsQuery {
    pub camera: Option<String>,
    /// Frigate's name, e.g. `person`.
    pub label: Option<String>,
    /// Only events that started before this time (ms), for the next page.
    pub before: Option<i64>,
    /// At most 100; 30 when left out.
    pub limit: Option<u32>,
}

/// The hours of a day that have something recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CameraDay {
    /// `2026-12-26`, in the time zone that was asked for.
    pub day: String,
    pub hours: Vec<CameraHour>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CameraHour {
    pub hour: u8,
    pub events: u32,
}

/// A part of what a camera recorded, at most a day long.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlayRecording {
    pub start: i64,
    pub end: i64,
}

type Stills = HashMap<(String, u32), (Instant, Bytes)>;

#[derive(Debug, Clone)]
pub struct CameraService {
    db: Db,
    stream: StreamService,
    frigate: Frigate,
    stills: Arc<Mutex<Stills>>,
    viewings: viewing::Viewings,
}

fn parse_url(url: &str) -> Result<reqwest::Url> {
    let wrong =
        || Error::Validation("Enter the full address, e.g. http://192.168.1.10:8971".into());
    let mut parsed = reqwest::Url::parse(url.trim()).map_err(|_| wrong())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(wrong());
    }
    no_login_in(&parsed)?;
    parsed.set_query(None);
    parsed.set_fragment(None);
    Ok(parsed)
}

fn no_login_in(url: &reqwest::Url) -> Result<()> {
    if url.username().is_empty() && url.password().is_none() {
        return Ok(());
    }
    Err(Error::Validation("Leave the user name and the password out of the address".into()))
}

/// Where the live streams are: as given, or Frigate's usual port at the same host.
fn parse_streams(url: &str, frigate: &reqwest::Url) -> Result<reqwest::Url> {
    let wrong =
        || Error::Validation("Enter the streams' address, e.g. rtsp://192.168.1.10:8554".into());
    let url = match url.trim() {
        "" => format!("rtsp://{}:8554", frigate.host_str().unwrap_or_default()),
        url => url.trim_end_matches('/').to_owned(),
    };
    let parsed = reqwest::Url::parse(&url).map_err(|_| wrong())?;
    if parsed.scheme() != "rtsp" || parsed.host_str().is_none_or(str::is_empty) {
        return Err(wrong());
    }
    no_login_in(&parsed)?;
    Ok(parsed)
}

fn login(user: &str, password: String) -> Option<Login> {
    (!user.is_empty()).then(|| Login { user: user.to_owned(), password })
}

fn shown(camera: &KnownCamera) -> Camera {
    Camera {
        id: camera.id.clone(),
        name: camera.name.clone(),
        width: camera.width,
        height: camera.height,
        live: camera.main.is_some(),
        small_live: camera.small.is_some(),
    }
}

/// Frigate's event ids, e.g. `1766700000.123456-abc123`.
fn check_event_id(id: &str) -> Result<()> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && !id.starts_with('.')
        && id.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c));
    if valid { Ok(()) } else { Err(Error::NotFound) }
}

fn seconds(ms: i64) -> String {
    format!("{}.{:03}", ms / 1000, ms.rem_euclid(1000))
}

fn event_of(event: &Value) -> Option<CameraEvent> {
    let ms = |field: &str| event[field].as_f64().map(|seconds| (seconds * 1000.0) as i64);
    // A name alone, or the name with how sure Frigate is.
    let sub_label = event["sub_label"].as_str().or_else(|| event["sub_label"][0].as_str());
    Some(CameraEvent {
        id: event["id"].as_str()?.to_owned(),
        camera: event["camera"].as_str()?.to_owned(),
        label: event["label"].as_str()?.to_owned(),
        sub_label: sub_label.filter(|label| !label.is_empty()).map(str::to_owned),
        start: ms("start_time")?,
        end: ms("end_time"),
        score: event["data"]["top_score"].as_f64().or_else(|| event["top_score"].as_f64()),
        has_clip: event["has_clip"].as_bool() == Some(true),
    })
}

fn days_of(summary: &Value) -> Vec<CameraDay> {
    let number = |value: &Value| {
        value.as_u64().or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
    };
    let mut days: Vec<CameraDay> = summary
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|day| {
            let mut hours: Vec<CameraHour> = day["hours"]
                .as_array()?
                .iter()
                .filter_map(|hour| {
                    let events = number(&hour["events"]).unwrap_or(0);
                    Some(CameraHour {
                        hour: u8::try_from(number(&hour["hour"])?).ok().filter(|h| *h < 24)?,
                        events: u32::try_from(events).unwrap_or(u32::MAX),
                    })
                })
                .collect();
            hours.sort_by_key(|hour| hour.hour);
            Some(CameraDay { day: day["day"].as_str()?.to_owned(), hours })
        })
        .collect();
    days.sort_by(|a, b| b.day.cmp(&a.day));
    days
}

impl CameraService {
    pub fn new(db: Db, stream: StreamService) -> Self {
        Self {
            db,
            stream,
            frigate: Frigate::new(),
            stills: Arc::default(),
            viewings: viewing::Viewings::default(),
        }
    }

    pub fn with_stream(mut self, stream: StreamService) -> Self {
        self.stream = stream;
        self
    }

    async fn setting(&self, field: &str) -> Result<String> {
        let key = format!("frigate_{field}");
        Ok(SettingsRepo::new(self.db.clone()).get(&key).await?.unwrap_or_default())
    }

    pub async fn settings(&self, actor: &Actor) -> Result<CameraSettings> {
        actor.require_admin()?;
        Ok(CameraSettings {
            enabled: self.setting("enabled").await? == "true",
            url: self.setting("url").await?,
            user: self.setting("user").await?,
            has_password: !self.setting("password").await?.is_empty(),
            stream_url: self.setting("stream_url").await?,
            stream_user: self.setting("stream_user").await?,
            has_stream_password: !self.setting("stream_password").await?.is_empty(),
            allow_self_signed: self.setting("self_signed").await? == "true",
            viewers: repo::viewers(&self.db).await?,
        })
    }

    pub async fn update_settings(
        &self,
        actor: &Actor,
        update: UpdateCameraSettings,
    ) -> Result<CameraSettings> {
        actor.require_admin()?;
        let user = update.user.trim();
        let stream_user = update.stream_user.trim();
        let (mut password, mut stream_password) = (String::new(), String::new());
        if update.url.trim().is_empty() {
            if update.enabled {
                return Err(Error::Validation(
                    "Enter Frigate's address before the cameras are turned on".into(),
                ));
            }
        } else {
            let url = parse_url(&update.url)?;
            let streams = parse_streams(&update.stream_url, &url)?;
            password = self.password_for(&url, user, update.password).await?;
            stream_password =
                self.stream_password_for(&streams, stream_user, update.stream_password).await?;
        }
        let flag = |on: bool| if on { "true" } else { "false" };
        SettingsRepo::new(self.db.clone())
            .set_many(&[
                ("frigate_enabled", flag(update.enabled)),
                ("frigate_url", update.url.trim()),
                ("frigate_user", user),
                ("frigate_password", &password),
                ("frigate_stream_url", update.stream_url.trim()),
                ("frigate_stream_user", stream_user),
                ("frigate_stream_password", &stream_password),
                ("frigate_self_signed", flag(update.allow_self_signed)),
            ])
            .await?;
        repo::set_viewers(&self.db, &update.viewers).await?;
        self.frigate.forget().await;
        self.stills.lock().await.clear();
        // Whoever is watching now starts again, with the new settings and accounts.
        self.viewings.stop_all().await;
        tracing::info!(enabled = update.enabled, "camera settings saved");
        self.settings(actor).await
    }

    /// The new password, or the stored one, which only goes to the machine it was saved for.
    async fn password_for(
        &self,
        url: &reqwest::Url,
        user: &str,
        new: Option<String>,
    ) -> Result<String> {
        if user.is_empty() {
            return Ok(String::new());
        }
        if let Some(password) = new.filter(|password| !password.is_empty()) {
            return Ok(password);
        }
        let stored = self.setting("password").await?;
        let same_machine = parse_url(&self.setting("url").await?)
            .is_ok_and(|before| before.host_str() == url.host_str());
        if stored.is_empty() || !same_machine {
            return Err(Error::Validation("Enter the password for Frigate".into()));
        }
        Ok(stored)
    }

    /// The same for the live streams, which may be on another machine than Frigate.
    async fn stream_password_for(
        &self,
        streams: &reqwest::Url,
        user: &str,
        new: Option<String>,
    ) -> Result<String> {
        if user.is_empty() {
            return Ok(String::new());
        }
        if let Some(password) = new.filter(|password| !password.is_empty()) {
            return Ok(password);
        }
        let stored = self.setting("stream_password").await?;
        let before = parse_url(&self.setting("url").await?);
        let address = self.setting("stream_url").await?;
        let same_machine = before
            .and_then(|url| parse_streams(&address, &url))
            .is_ok_and(|before| before.host_str() == streams.host_str());
        if stored.is_empty() || !same_machine {
            return Err(Error::Validation("Enter the password for the live streams".into()));
        }
        Ok(stored)
    }

    pub async fn test(
        &self,
        actor: &Actor,
        input: TestCameraConnection,
    ) -> Result<CameraConnectionReport> {
        actor.require_admin()?;
        let url = parse_url(&input.url)?;
        let user = input.user.trim();
        let password = self.password_for(&url, user, input.password).await?;
        let streams = parse_streams(&input.stream_url, &url)?;
        let stream_user = input.stream_user.trim();
        let stream_password =
            self.stream_password_for(&streams, stream_user, input.stream_password).await?;
        let to = Connection {
            streams,
            streams_login: login(stream_user, stream_password),
            login: login(user, password),
            allow_self_signed: input.allow_self_signed,
            url,
        };
        // Its own client: a trial must not disturb those who are watching.
        let frigate = Frigate::new();
        let version = frigate.version(&to).await?;
        let cameras = frigate.cameras(&to).await?.iter().map(shown).collect();
        let streams = (
            to.streams.host_str().unwrap_or_default().trim_matches(['[', ']']).to_owned(),
            to.streams.port().unwrap_or(554),
        );
        let live_reachable =
            tokio::time::timeout(Duration::from_secs(3), tokio::net::TcpStream::connect(streams))
                .await
                .is_ok_and(|connected| connected.is_ok());
        Ok(CameraConnectionReport { version, cameras, live_reachable })
    }

    async fn allowed(&self, actor: &Actor) -> Result<bool> {
        Ok(self.setting("enabled").await? == "true"
            && (actor.is_admin || repo::is_viewer(&self.db, actor.user_id).await?))
    }

    /// How to reach Frigate, for someone who may see the cameras.
    async fn connection(&self, actor: &Actor) -> Result<Connection> {
        if !self.allowed(actor).await? {
            return Err(Error::Forbidden);
        }
        let url = parse_url(&self.setting("url").await?)?;
        Ok(Connection {
            streams: parse_streams(&self.setting("stream_url").await?, &url)?,
            streams_login: login(
                &self.setting("stream_user").await?,
                self.setting("stream_password").await?,
            ),
            login: login(&self.setting("user").await?, self.setting("password").await?),
            allow_self_signed: self.setting("self_signed").await? == "true",
            url,
        })
    }

    pub async fn list(&self, actor: &Actor) -> Result<CameraList> {
        if !self.allowed(actor).await? {
            return Ok(CameraList::default());
        }
        let to = self.connection(actor).await?;
        let (cameras, problem) = match self.frigate.cameras(&to).await {
            Ok(cameras) => (cameras.iter().map(shown).collect(), None),
            Err(Error::External(message)) => (Vec::new(), Some(message)),
            Err(error) => return Err(error),
        };
        Ok(CameraList { available: true, cameras, problem })
    }

    async fn camera(&self, to: &Connection, id: &str) -> Result<KnownCamera> {
        self.frigate
            .cameras(to)
            .await?
            .iter()
            .find(|camera| camera.id == id)
            .cloned()
            .ok_or(Error::NotFound)
    }

    /// The camera's latest picture, a JPEG.
    pub async fn still(&self, actor: &Actor, id: &str, height: Option<u32>) -> Result<Bytes> {
        let to = self.connection(actor).await?;
        let camera = self.camera(&to, id).await?;
        // A few sizes only, so that pictures are shared between those who look.
        let wanted = height.unwrap_or(360);
        let height = [180, 360, 720, 1080].into_iter().find(|h| *h >= wanted).unwrap_or(1080);
        let height = camera.height.map_or(height, |own| own.min(height));
        let key = (camera.id.clone(), height);
        if let Some((at, still)) = self.stills.lock().await.get(&key)
            && at.elapsed() < STILL_KEPT
        {
            return Ok(still.clone());
        }
        // Frigate has called this both `h` and `height`.
        let size = [("h", height.to_string()), ("height", height.to_string())];
        let still = self.frigate.bytes(&to, &["api", &camera.id, "latest.jpg"], &size).await?;
        self.stills.lock().await.insert(key, (Instant::now(), still.clone()));
        Ok(still)
    }

    pub async fn events(
        &self,
        actor: &Actor,
        query: CameraEventsQuery,
    ) -> Result<Vec<CameraEvent>> {
        let to = self.connection(actor).await?;
        let mut ask = vec![
            ("limit", query.limit.unwrap_or(30).clamp(1, 100).to_string()),
            ("include_thumbnails", "0".to_owned()),
        ];
        if let Some(camera) = query.camera.filter(|camera| !camera.is_empty()) {
            ask.push(("cameras", self.camera(&to, &camera).await?.id));
        }
        if let Some(label) = query.label.filter(|label| !label.is_empty()) {
            ask.push(("labels", label));
        }
        if let Some(before) = query.before {
            ask.push(("before", seconds(before)));
        }
        let events = self.frigate.json(&to, &["api", "events"], &ask).await?;
        Ok(events.as_array().into_iter().flatten().filter_map(event_of).collect())
    }

    /// The event's picture: the small cut-out, or the whole picture when there is one.
    pub async fn event_picture(&self, actor: &Actor, id: &str, large: bool) -> Result<Bytes> {
        check_event_id(id)?;
        let to = self.connection(actor).await?;
        if large {
            match self.frigate.bytes(&to, &["api", "events", id, "snapshot.jpg"], &[]).await {
                Err(Error::NotFound) => {}
                picture => return picture,
            }
        }
        self.frigate.bytes(&to, &["api", "events", id, "thumbnail.jpg"], &[]).await
    }

    /// Days and hours with recordings, latest first.
    pub async fn recorded(
        &self,
        actor: &Actor,
        id: &str,
        timezone: Option<&str>,
    ) -> Result<Vec<CameraDay>> {
        let timezone = timezone.unwrap_or("UTC");
        if timezone.len() > 64
            || !timezone.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c))
        {
            return Err(Error::Validation("Unknown time zone".into()));
        }
        let to = self.connection(actor).await?;
        let camera = self.camera(&to, id).await?;
        let summary = self
            .frigate
            .json(
                &to,
                &["api", &camera.id, "recordings", "summary"],
                &[("timezone", timezone.to_owned())],
            )
            .await?;
        Ok(days_of(&summary))
    }

    async fn play_recorded(
        &self,
        actor: &Actor,
        owner: mbl_core::SessionId,
        to: &Connection,
        path: Vec<String>,
    ) -> Result<CameraViewing> {
        // Ask for the playlist first, so that "nothing recorded" is said here.
        let mut parts: Vec<&str> = path.iter().map(String::as_str).collect();
        parts.push("master.m3u8");
        let (_, times) = tokio::try_join!(self.frigate.bytes(to, &parts, &[]), async {
            Ok(self.times(to, &path).await)
        })?;
        self.viewings.add_recorded(self.watcher(actor, owner).await?, path, times).await
    }

    /// What time it was in the video at `path`. A recording plays without it too.
    async fn times(&self, to: &Connection, path: &[String]) -> Vec<RecordedPart> {
        // The same address under `api` answers with the list the video is made from.
        let described: Vec<&str> =
            std::iter::once("api").chain(path.iter().map(String::as_str)).collect();
        let answer = self.frigate.json(to, &described, &[]);
        match tokio::time::timeout(TIMES_WAIT, answer).await {
            Ok(Ok(described)) => parts::parts_of(&described),
            Ok(Err(error)) => {
                tracing::debug!(%error, "Frigate did not say when the recording was made");
                Vec::new()
            }
            Err(_) => {
                tracing::debug!("Frigate took too long to say when the recording was made");
                Vec::new()
            }
        }
    }

    pub async fn play_event(
        &self,
        actor: &Actor,
        owner: mbl_core::SessionId,
        id: &str,
    ) -> Result<CameraViewing> {
        check_event_id(id)?;
        let to = self.connection(actor).await?;
        let path = ["vod", "event", id].map(str::to_owned).to_vec();
        self.play_recorded(actor, owner, &to, path).await
    }

    pub async fn play_recording(
        &self,
        actor: &Actor,
        owner: mbl_core::SessionId,
        id: &str,
        part: PlayRecording,
    ) -> Result<CameraViewing> {
        let to = self.connection(actor).await?;
        let camera = self.camera(&to, id).await?;
        let end = part.end.min(now_ms());
        if part.start < 0 || part.start >= end || end - part.start > DAY_MS {
            return Err(Error::Validation("Choose a time of at most a day that has been".into()));
        }
        let (start, end) = ((part.start / 1000).to_string(), (end / 1000).to_string());
        let path = ["vod", &camera.id, "start", &start, "end", &end].map(str::to_owned).to_vec();
        self.play_recorded(actor, owner, &to, path).await
    }

    /// Starts a live picture, or joins the one others are watching.
    pub async fn play_live(
        &self,
        actor: &Actor,
        owner: mbl_core::SessionId,
        id: &str,
        small: bool,
    ) -> Result<CameraViewing> {
        let to = self.connection(actor).await?;
        let camera = self.camera(&to, id).await?;
        let stream = if small { camera.small.or(camera.main) } else { camera.main }
            .ok_or_else(|| Error::Unavailable("This camera has no live stream".into()))?;
        let mut source = to.streams.clone();
        source
            .path_segments_mut()
            .map_err(|()| Error::Validation("The streams' address is not usable".into()))?
            .pop_if_empty()
            .push(&stream);
        let root = self
            .stream
            .hls_manager()
            .ok_or_else(|| Error::Unavailable("live pictures need FFmpeg".into()))?
            .config()
            .transcode_dir
            .join("cameras");
        let watcher = self.watcher(actor, owner).await?;
        self.viewings
            .add_live(
                watcher,
                source.as_str(),
                to.streams_login.as_ref(),
                self.stream.ffmpeg_bin(),
                root.as_std_path(),
            )
            .await
    }

    /// Stops watching. One that is gone already is fine.
    pub async fn stop(&self, owner: mbl_core::SessionId, viewing: &str) {
        self.viewings.stop(owner, viewing).await;
    }

    pub async fn maintain(&self) {
        self.viewings.maintain().await;
    }

    pub async fn shutdown(&self) {
        self.viewings.close().await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_streams_are_at_the_same_host_unless_said_otherwise() {
        let frigate = parse_url(" https://frigate.home:8971/ ").unwrap();
        assert_eq!(parse_streams("", &frigate).unwrap().as_str(), "rtsp://frigate.home:8554");
        assert_eq!(parse_streams("rtsp://nvr:554/", &frigate).unwrap().as_str(), "rtsp://nvr:554");
        for wrong in ["http://nvr", "nvr:8554", "rtsp://a:b@nvr", "file:///etc/passwd"] {
            assert!(parse_streams(wrong, &frigate).is_err(), "{wrong}");
        }
        for wrong in ["frigate.home", "ftp://home", "http://user:secret@home"] {
            assert!(parse_url(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn event_ids_cannot_lead_elsewhere() {
        assert!(check_event_id("1766700000.123456-abc123").is_ok());
        for wrong in ["", "..", "a/b", "a?b", "%2e"] {
            assert!(check_event_id(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn events_and_days_are_read_in_the_forms_frigate_uses() {
        let event = event_of(&json!({
            "id": "1.5-a", "camera": "Yard", "label": "person", "sub_label": ["Kim", 0.9],
            "start_time": 1.5, "end_time": null, "has_clip": true, "data": { "top_score": 0.8 }
        }))
        .unwrap();
        assert_eq!((event.start, event.end, event.score), (1500, None, Some(0.8)));
        assert_eq!(event.sub_label.as_deref(), Some("Kim"));
        let days = days_of(&json!([
            { "day": "2026-12-25", "hours": [{ "hour": "09", "events": 2 }, { "hour": 3 }] },
            { "day": "2026-12-26", "hours": [{ "hour": "0", "events": 0 }, { "hour": "99" }] }
        ]));
        assert_eq!(days[0].day, "2026-12-26");
        assert_eq!(days[0].hours, [CameraHour { hour: 0, events: 0 }]);
        assert_eq!(days[1].hours[1], CameraHour { hour: 9, events: 2 });
    }
}
