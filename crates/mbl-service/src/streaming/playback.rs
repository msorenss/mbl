//! Playback session creation (`decide` -> DirectPlay / HLS), progress reporting, and stop handling.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

use camino::Utf8PathBuf;
use mbl_core::time::now_ms;
use mbl_core::video_layout::{Packing, Projection, StereoMode};
use mbl_core::{Actor, Error, ItemId, NodeId, PartId, Result, StreamKind, UserId};
use mbl_db::Db;
use mbl_db::repo::libraries::LibrariesRepo;
use mbl_db::repo::media;
use mbl_db::repo::watch::{self, NewWatchHistory};
use mbl_jobs::ActivityProbe;
use mbl_playback::{
    Decision, DecisionContext, DeviceProfile, DeviceProfileOverlay, Network, PlayMethod, Reason,
    StreamAction, SubtitleDelivery, SubtitleMethod, decide,
};
use mbl_probe::{Chapter, MediaInfo, StreamInfo};
use mbl_stream::hls::{HlsRendition, render_master_playlist, render_media_playlist_with_target};
use mbl_stream::subtitles::is_image_subtitle;
use mbl_transcode::{
    AudioCodec, AudioOp, Backend, CreateSessionReq, Eyes, HlsOutput, Pipeline, Rendition,
    SubtitleOp, VideoCodec, VideoOp,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::auth::AuthService;
use crate::stream::{StreamService, verify_under_library_roots};
use crate::watch::WatchService;

/// The order playback tries a title's files in: originals before the copies MBL optimised.
pub(crate) fn originals_first(parts: &mut [media::StreamPart]) {
    parts.sort_by_key(|p| p.path.contains(".optimized-"));
}

const DEFAULT_SEGMENT_SECS: u32 = 6;
/// Segment length when the video is encoded (not for Cast). A seek restarts FFmpeg at the
/// target, and the player waits until the first segment (hls.js) or ~5 s (ExoPlayer) is
/// encoded: measured on a Pi 5 with a 1080p source, 6 s segments took 3–8 s to play again
/// after a seek and 2 s segments 1.7–2.5 s.
const ENCODED_SEGMENT_SECS: u32 = 2;

/// Flexible device profile input accepted by `POST /api/v1/playback`:
/// - a built-in profile name (`"chrome"`, `"firefox"`, `"safari"`, `"edge"`, `"generic-hls"`),
/// - a full [`DeviceProfile`] object, or
/// - a [`DeviceProfileOverlay`] merged onto a named built-in profile.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum PlaybackProfileInput {
    Named(String),
    Full(Box<DeviceProfile>),
    Overlay(Box<DeviceProfileOverlay>),
}

impl PlaybackProfileInput {
    pub fn resolve(&self) -> Result<DeviceProfile> {
        match self {
            Self::Named(name) => DeviceProfile::builtin(name),
            Self::Full(profile) => {
                profile.validate()?;
                if !mbl_playback::cast_profiles::modes(&profile.name.to_ascii_lowercase())
                    .is_empty()
                    && **profile != DeviceProfile::builtin(&profile.name)?
                {
                    return Err(Error::Validation(
                        "Cast capability profiles are server-owned".into(),
                    ));
                }
                Ok((**profile).clone())
            }
            Self::Overlay(overlay) => (**overlay).clone().resolve(),
        }
    }
}

/// Request body for `POST /api/v1/playback`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackRequest {
    pub item_id: ItemId,
    pub part_id: Option<PartId>,
    pub profile: Option<PlaybackProfileInput>,
    pub max_bitrate: Option<u64>,
    pub audio_stream_index: Option<u32>,
    pub subtitle_stream_index: Option<u32>,
    pub start_ms: Option<u64>,
    /// Positive delays audio; negative advances audio (−10000..10000 ms).
    /// Encodes audio; ignored for media with no audio stream.
    #[serde(default)]
    pub audio_offset_ms: i64,
    /// Wait for readable source / first complete HLS media before acknowledging startup.
    /// Opt-in for existing API clients; enabled by the web player for atomic stream changes.
    #[serde(default)]
    pub wait_for_ready: bool,
    /// Set by the trusted HTTP adapter, never accepted from a request body.
    #[serde(skip)]
    pub network: Option<Network>,
    /// The device or app, for statistics (from the User-Agent or the app's own name); set by
    /// the HTTP adapter, never accepted from a request body.
    #[serde(skip)]
    pub device: Option<String>,
}

/// Subtitle track descriptor returned in [`PlaybackResponse`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSubtitleTrack {
    pub index: u32,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    pub format: String,
    pub url: String,
}

/// Audio streams available in the selected media version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackAudioTrack {
    pub index: u32,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub channels: Option<u8>,
    pub is_default: bool,
}

/// Selectable subtitles, including image tracks requiring a new encoded video stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSubtitleOption {
    pub index: u32,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    pub requires_transcode: bool,
}

/// Timeline marker (intro, credits, chapter, ad) returned in [`PlaybackResponse`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackMarker {
    pub kind: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub title: Option<String>,
}

/// Response body for `POST /api/v1/playback`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackResponse {
    /// Whether the negotiated source has a real video stream (cover art does not count).
    pub has_video: bool,
    /// Actual growing muxer timeline. Prepare a new playback request before seeking
    /// beyond its indexed prefix; absent for direct play and fixed-grid sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hls_generated_timeline: Option<bool>,
    pub audio_tracks: Vec<PlaybackAudioTrack>,
    pub audio_stream_index: Option<u32>,
    pub subtitle_options: Vec<PlaybackSubtitleOption>,
    pub burned_subtitle_stream_index: Option<u32>,
    pub audio_offset_ms: i64,
    pub item_id: ItemId,
    pub part_id: PartId,
    pub content_type: String,
    pub session_id: String,
    pub method: PlayMethod,
    pub reasons: Vec<String>,
    pub url: String,
    pub subtitles: Vec<PlaybackSubtitleTrack>,
    pub start_ms: u64,
    pub markers: Vec<PlaybackMarker>,
    pub duration_ms: u64,
    /// The stream's highest bit rate (the top level when converted, else the file's own), so a
    /// client in automatic quality can ask for less when it keeps stalling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_bitrate: Option<u64>,
    /// When the video is encoded: how long a seek usually takes on this server before the
    /// first segment at the new position is ready (FFmpeg restarts there), measured over recent
    /// seeks. A client seeking to catch up (watching together) can aim this far ahead. Absent
    /// for copied video and before the server has measured a seek.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seek_restart_ms: Option<u64>,
    /// How a 3D picture is packed in the stream, from the file's metadata or else tags in its
    /// name (`mono`, `sbs`, `half_sbs`, `ou`, `half_ou`). A conversion keeps the packing, except
    /// that a full picture shrunk on the way is encoded as half (`sbs` → `half_sbs`, `ou` →
    /// `half_ou`) so each eye keeps more of its picture. Absent without video.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stereo_mode: Option<StereoMode>,
    /// `flat`, or `equirect_180`/`equirect_360` for 180°/360° video. Absent without video.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection: Option<Projection>,
    /// Without video: the title's cover (its own, or its album's or book's) as a JPEG a Cast
    /// receiver or speaker can open, with the same stream token as `url`
    /// (`/api/v1/stream/cover/{partId}?token=…`, 404 when there is none). Absent with video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
}

/// A lower level for adaptive streaming under a top level `top_width` wide: 640 px at a third
/// under a 720p-class top, and 1280 px at 45 % under a 1080p-class top on a GPU (a second
/// 1080p-class software encode would not keep up).
fn lower_rendition(top_width: u32, max_bitrate: u64, gpu: bool) -> Option<(u32, u64)> {
    match top_width {
        960..=1280 => Some((640, max_bitrate / 3)),
        1281..=1920 if gpu => Some((1280, max_bitrate * 45 / 100)),
        _ => None,
    }
}

/// Decision preview returned by `preview_playback`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackPreview {
    pub audio_offset_ms: i64,
    pub item_id: ItemId,
    pub part_id: PartId,
    pub method: PlayMethod,
    pub reasons: Vec<String>,
    pub container: String,
    pub video: StreamAction,
    pub audio: StreamAction,
    pub subtitle: SubtitleDelivery,
    pub duration_ms: u64,
    /// The file is on a storage node.
    pub remote_library: bool,
    /// Another computer is ready to convert the video. Which one does is settled at the start.
    pub remote_transcoding: bool,
}

/// Client playback state reported to `POST /api/v1/playback/{session}/progress`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackState {
    #[default]
    Playing,
    Paused,
    Buffering,
}

/// Request body for `POST /api/v1/playback/{session}/progress`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackProgressRequest {
    pub position_ms: u64,
    #[serde(default)]
    pub state: PlaybackState,
    /// Subtitle stream the client is showing as a text track, if any. Watch companions read
    /// dialogue from this track; without it they fall back to the default subtitle track.
    #[serde(default)]
    pub subtitle_stream_index: Option<u32>,
}

/// Optional request body for `POST /api/v1/playback/{session}/stop`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackStopRequest {
    pub position_ms: Option<u64>,
}

/// Live playback session metadata tracked in memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ActivePlaybackSession {
    #[serde(skip)]
    record_history: bool,
    pub audio_stream_index: Option<u32>,
    pub burned_subtitle_stream_index: Option<u32>,
    /// Text subtitle track the client last reported showing.
    pub shown_subtitle_stream_index: Option<u32>,
    pub audio_offset_ms: i64,
    pub title: String,
    pub session_id: String,
    pub user_id: UserId,
    pub item_id: ItemId,
    pub part_id: PartId,
    pub method: PlayMethod,
    pub reasons: Vec<String>,
    pub profile_name: String,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub state: PlaybackState,
    pub started_at: i64,
    pub last_updated_at: i64,
    pub is_hls: bool,
    pub marked_watched: bool,
    /// Whether the client last reported paused (`None` before the first report); a change is
    /// published as [`Event::PlaybackStateChanged`](mbl_core::events::Event).
    #[serde(skip)]
    pub reported_paused: Option<bool>,
    pub network: Network,
    /// The device or app the session plays on (statistics).
    #[serde(skip)]
    pub device: Option<String>,
    /// Time spent playing so far (pauses and buffering left out), from the progress reports.
    #[serde(skip)]
    pub played_ms: u64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TranscodeDiagnostics {
    pub rendition_count: usize,
    pub backend: String,
    /// What the encoder sends for video, e.g. `h264 · 1280 px · ≤ 4.0 Mbit/s`, or `copy`.
    pub video_output: String,
    /// What the encoder sends for audio, e.g. `aac · 2 ch · 192 kbit/s`, or `copy`.
    pub audio_output: String,
    pub process_running: bool,
    pub throttled: bool,
    pub restarts: u32,
    pub last_exit_failed: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackDiagnostics {
    #[serde(flatten)]
    pub session: ActivePlaybackSession,
    pub transcode: Option<TranscodeDiagnostics>,
}

/// Bits per second from each storage node, and when that was measured.
type NodeSpeeds = HashMap<NodeId, (Instant, Option<u64>)>;

#[derive(Debug, Clone)]
pub struct PlaybackService {
    db: Db,
    libraries: LibrariesRepo,
    auth: AuthService,
    stream: StreamService,
    watch: WatchService,
    hw: Option<crate::hw::HwService>,
    thermal_root: Option<std::path::PathBuf>,
    sessions: Arc<RwLock<HashMap<String, ActivePlaybackSession>>>,
    media_lifecycle: Arc<tokio::sync::RwLock<()>>,
    starting: Arc<AtomicUsize>,
    closing: Arc<AtomicBool>,
    bandwidth: Arc<mbl_remote::BandwidthManager>,
    public_url: Option<String>,
    node_speeds: Arc<tokio::sync::Mutex<NodeSpeeds>>,
}

impl ActivityProbe for PlaybackService {
    fn playback_active(&self) -> bool {
        if self.starting.load(Ordering::Acquire) > 0
            || self
                .stream
                .hls_manager()
                .is_some_and(|m| m.active_count() > 0 || m.active_video_transcode_count() > 0)
        {
            return true;
        }
        let now = now_ms();
        let Ok(map) = self.sessions.read() else {
            return false;
        };
        map.values().any(|s| now.saturating_sub(s.last_updated_at) <= 60_000)
    }

    fn thermal_throttled(&self) -> bool {
        match &self.thermal_root {
            Some(root) => mbl_platform::thermal::read_thermal_status_from_root(root),
            None => mbl_platform::thermal::read_thermal_status(),
        }
        .should_pause_idle_jobs()
    }
}

impl PlaybackService {
    pub fn new(db: Db, auth: AuthService, stream: StreamService, watch: WatchService) -> Self {
        Self {
            libraries: LibrariesRepo::new(db.clone()),
            db,
            auth,
            stream,
            watch,
            hw: None,
            thermal_root: None,
            sessions: Arc::new(RwLock::new(HashMap::new())),
            media_lifecycle: Arc::default(),
            starting: Arc::default(),
            closing: Arc::default(),
            bandwidth: Arc::new(mbl_remote::BandwidthManager::default()),
            public_url: None,
            node_speeds: Arc::default(),
        }
    }

    pub fn with_remote_policy(
        mut self,
        bandwidth: Arc<mbl_remote::BandwidthManager>,
        public_url: &str,
    ) -> Self {
        self.bandwidth = bandwidth;
        self.public_url =
            (!public_url.trim().is_empty()).then(|| public_url.trim_end_matches('/').to_owned());
        self
    }

    pub fn with_stream(mut self, stream: StreamService) -> Self {
        self.stream = stream.clone();
        if let Some(hw) = self.hw.take() {
            self.hw = Some(hw.with_stream(stream));
        }
        self
    }

    pub fn with_hw(mut self, hw: crate::hw::HwService) -> Self {
        self.hw = Some(hw);
        self
    }

    pub fn with_thermal_root(mut self, root: impl Into<std::path::PathBuf>) -> Self {
        self.thermal_root = Some(root.into());
        self
    }

    async fn build_decision_context(&self, req: &PlaybackRequest) -> DecisionContext {
        let mut can_transcode_video = true;
        let mut hw = None;

        if let Ok(rows) = mbl_db::repo::hw::list_all(&self.db).await
            && !rows.is_empty()
            && let Some(hw_svc) = &self.hw
            && let Ok((cap_ok, hw_sum, _)) = hw_svc.decision_summary().await
        {
            can_transcode_video = cap_ok;
            hw = hw_sum;
        }

        let network = req.network.unwrap_or_default();
        let max_bitrate = if network == Network::Wan {
            let recommended =
                self.bandwidth.calculate_wan_fair_share(None).saturating_mul(1000).min(8_000_000);
            Some(req.max_bitrate.map_or(recommended, |n| n.min(recommended)))
        } else {
            req.max_bitrate
        };
        DecisionContext {
            max_bitrate,
            network,
            can_transcode_video,
            hw,
            audio_index: req.audio_stream_index,
            subtitle_index: req.subtitle_stream_index,
        }
    }

    /// Resolve the best part for playback: when `part_id` is omitted and the item has multiple
    /// versions (e.g. an optimized H.264+AAC MP4 version from M5.4), prefer a version that can
    /// `DirectPlay` on `profile` + `ctx` over one that requires transcoding.
    async fn select_best_part(
        &self,
        req: &PlaybackRequest,
        profile: &DeviceProfile,
        ctx: &DecisionContext,
    ) -> Result<(media::StreamPart, MediaInfo, Decision)> {
        if let Some(pid) = req.part_id {
            let part = media::part_for_stream(&self.db, pid).await?.ok_or(Error::NotFound)?;
            if part.item_id != req.item_id {
                return Err(Error::NotFound);
            }
            let info = self.load_media_info(&part).await?;
            let dec = decide(&info, profile, ctx);
            return Ok((part, info, dec));
        }

        let parts = media::parts_for_item(&self.db, req.item_id).await?;
        let available: Vec<media::StreamPart> =
            parts.iter().filter(|p| p.missing_since.is_none()).cloned().collect();
        let mut candidates = if available.is_empty() { parts } else { available };
        originals_first(&mut candidates);
        let first = candidates.first().cloned().ok_or(Error::NotFound)?;
        let first_info = self.load_media_info(&first).await?;
        let first_dec = decide(&first_info, profile, ctx);

        if first_dec.method == PlayMethod::DirectPlay || candidates.len() == 1 {
            return Ok((first, first_info, first_dec));
        }

        for cand in candidates.into_iter().skip(1) {
            if let Ok(info) = self.load_media_info(&cand).await {
                let dec = decide(&info, profile, ctx);
                if dec.method == PlayMethod::DirectPlay {
                    return Ok((cand, info, dec));
                }
            }
        }

        Ok((first, first_info, first_dec))
    }

    /// Preview playback decision without creating an active session or updating watch state.
    pub async fn preview(&self, actor: &Actor, req: PlaybackRequest) -> Result<PlaybackPreview> {
        let profile = match &req.profile {
            Some(input) => input.resolve()?,
            None => DeviceProfile::builtin("chrome")?,
        };
        let mut ctx = self.build_decision_context(&req).await;
        let (part, media_info, mut decision) = self.select_best_part(&req, &profile, &ctx).await?;

        if !actor.can_access_library(part.library_id) {
            return Err(Error::NotFound);
        }
        let rating = mbl_db::repo::access::get_item_content_rating(&self.db, part.item_id).await?;
        if !actor.can_view_rating(rating.as_deref()) {
            return Err(Error::NotFound);
        }
        let lib = self.libraries.get(part.library_id).await?.ok_or(Error::NotFound)?;
        let _ = verify_under_library_roots(&part.path, &lib.paths)?;

        validate_stream_selection(&req, &media_info)?;
        if let Some(lighter) =
            self.fit_node_connection(&req, &profile, &ctx, &part, &media_info, &lib.paths).await
        {
            (ctx, decision) = lighter;
        }
        let audio_offset_ms =
            apply_audio_offset(&mut decision, &profile, &media_info, req.audio_offset_ms)?;
        let duration_ms = if media_info.duration_ms > 0 {
            media_info.duration_ms
        } else {
            part.duration_ms.and_then(|d| u64::try_from(d).ok()).unwrap_or(0)
        };
        let mut reasons: Vec<String> = decision.reasons.iter().map(Reason::message).collect();
        if audio_offset_ms != 0 {
            reasons.push(format!("Audio synchronization: {} ms (audio encoded)", audio_offset_ms));
        }

        let remote_transcoding =
            self.converts_elsewhere(&decision, &ctx, &media_info, &lib.paths, None);

        Ok(PlaybackPreview {
            remote_library: crate::stream::is_node_path(&part.path),
            remote_transcoding,
            audio_offset_ms,
            item_id: part.item_id,
            part_id: part.id,
            method: decision.method,
            reasons,
            container: decision.container,
            video: decision.video,
            audio: decision.audio,
            subtitle: decision.subtitle,
            duration_ms,
        })
    }

    /// A decision the connection to the file's storage node can carry. In automatic quality a
    /// film that is too heavy for it gets a lower bit rate from the start, when the node's own
    /// computer can convert it: only then does less cross the network.
    async fn fit_node_connection(
        &self,
        req: &PlaybackRequest,
        profile: &DeviceProfile,
        ctx: &DecisionContext,
        part: &media::StreamPart,
        media_info: &MediaInfo,
        library_roots: &[String],
    ) -> Option<(DecisionContext, Decision)> {
        if req.max_bitrate.is_some() || media_info.primary_video().is_none() {
            return None;
        }
        let (node, ..) = mbl_core::parse_node_path(&part.path)?;
        let limited = |limit: u64| {
            let limit = ctx.max_bitrate.map_or(limit, |known| known.min(limit));
            let ctx = DecisionContext { max_bitrate: Some(limit), ..ctx.clone() };
            let decision = decide(media_info, profile, &ctx);
            (ctx, decision)
        };
        let url = crate::nodes::signed_node_file_url(&self.db, &part.path, 60).await.ok()?;
        let possible = |ctx: &DecisionContext, decision: &Decision| {
            self.converts_elsewhere(decision, ctx, media_info, library_roots, Some(&url))
        };
        // Measured only when something can be done about it.
        let (lowest_ctx, lowest) = limited(NODE_STEPS[NODE_STEPS.len() - 1]);
        if !possible(&lowest_ctx, &lowest) {
            return None;
        }
        let speed = self.node_speed(node, &url).await?;
        let now = decide(media_info, profile, ctx);
        let limit = node_limit(speed, needed_bitrate(&now, media_info))?;
        let (ctx, decision) = limited(limit);
        if !possible(&ctx, &decision) {
            return None;
        }
        tracing::info!(
            node_id = node.0,
            kbps = speed / 1000,
            limit_kbps = limit / 1000,
            "the connection to the storage node is too slow for the original; converting there"
        );
        Some((ctx, decision))
    }

    /// The measured speed of a node, from memory for two minutes. While something plays it is kept
    /// for an hour: measuring would share the connection and take from the film.
    async fn node_speed(&self, node: NodeId, url: &str) -> Option<u64> {
        let mut speeds = self.node_speeds.lock().await;
        let keep = Duration::from_secs(if self.playback_active() { 3600 } else { 120 });
        if let Some((_, speed)) = speeds.get(&node).filter(|(at, _)| at.elapsed() < keep) {
            return *speed;
        }
        let speed = crate::nodes::measure_node_speed(url).await;
        speeds.insert(node, (Instant::now(), speed));
        speed
    }

    /// Whether another computer would convert the video if it started now. With `beside`, a
    /// file's address on a storage node, only that node's own computer counts.
    fn converts_elsewhere(
        &self,
        decision: &Decision,
        ctx: &DecisionContext,
        media_info: &MediaInfo,
        library_roots: &[String],
        beside: Option<&str>,
    ) -> bool {
        let StreamAction::Transcode { codec, .. } = &decision.video else { return false };
        let Some(remote) = self.stream.hls_manager().and_then(|hls| hls.remote()) else {
            return false;
        };
        let Ok(codec) = codec.parse() else { return false };
        // Text burned into the picture is done here.
        let burns_text = matches!(
            subtitle_op_for(decision, ctx.subtitle_index, media_info, library_roots),
            Ok(SubtitleOp::BurnText { .. } | SubtitleOp::BurnTextFile { .. })
        );
        let has_gpu = ctx
            .hw
            .as_ref()
            .and_then(|hw| hw.backend.parse::<Backend>().ok())
            .is_some_and(Backend::is_gpu);
        !burns_text && remote.can_convert(codec, has_gpu, beside)
    }

    /// Start a playback session: run the pure decision engine, create an HLS session when remuxing
    /// or transcoding, and return the stream URL, subtitle tracks, start offset, and markers.
    pub async fn start(&self, actor: &Actor, req: PlaybackRequest) -> Result<PlaybackResponse> {
        // A retention pass cannot unlink a source halfway through registering a start.
        let _media_guard = self.media_lifecycle.read().await;
        if self.closing.load(Ordering::Acquire) {
            return Err(Error::Unavailable("playback server is shutting down".into()));
        }
        let item = crate::ItemService::new(self.db.clone()).get(actor, req.item_id).await?;
        let profile = match &req.profile {
            Some(input) => input.resolve()?,
            None => DeviceProfile::builtin("chrome")?,
        };
        let mut ctx = self.build_decision_context(&req).await;
        if !mbl_playback::cast_profiles::modes(&profile.name).is_empty() {
            tracing::info!(profile = %profile.name, revision = mbl_playback::cast_profiles::REVISION,
                "Server-owned Cast capability profile selected");
        }
        let (part, media_info, mut decision) = self.select_best_part(&req, &profile, &ctx).await?;

        if !actor.can_access_library(part.library_id) {
            return Err(Error::NotFound);
        }
        let rating = mbl_db::repo::access::get_item_content_rating(&self.db, part.item_id).await?;
        if !actor.can_view_rating(rating.as_deref()) {
            return Err(Error::NotFound);
        }
        let lib = self.libraries.get(part.library_id).await?.ok_or(Error::NotFound)?;
        let verified_path = verify_under_library_roots(&part.path, &lib.paths)?;

        validate_stream_selection(&req, &media_info)?;
        if let Some(lighter) =
            self.fit_node_connection(&req, &profile, &ctx, &part, &media_info, &lib.paths).await
        {
            (ctx, decision) = lighter;
        }
        let audio_offset_ms =
            apply_audio_offset(&mut decision, &profile, &media_info, req.audio_offset_ms)?;
        let duration_ms = if media_info.duration_ms > 0 {
            media_info.duration_ms
        } else {
            part.duration_ms.and_then(|d| u64::try_from(d).ok()).unwrap_or(0)
        };

        let start_ms = match req.start_ms {
            Some(ms) => start_position(ms),
            None => {
                let ws = watch::get(&self.db, actor.user_id, part.item_id).await?;
                start_position(u64::try_from(ws.view_offset_ms.max(0)).unwrap_or(0))
            }
        };

        let stream_token = self.auth.sign_stream_token(actor, part.id);
        let subtitles = build_subtitle_tracks(&media_info, &profile, part.id, &stream_token);
        let markers = self.load_markers(part.item_id, part.id, &media_info).await;

        self.stream.check_node_part(&verified_path).await?;
        let _starting = PlaybackStarting::new(self.starting.clone());
        let generated_playlist =
            req.wait_for_ready && profile.is_cast() && matches!(decision.video, StreamAction::Copy);
        let (session_id, url, is_hls, encoded_stereo) = match decision.method {
            PlayMethod::DirectPlay => {
                if req.wait_for_ready && !crate::stream::is_node_path(&part.path) {
                    check_readable(&verified_path).await?;
                }
                let sid = generate_session_id()?;
                let url = format!("/api/v1/stream/direct/{}?token={stream_token}", part.id.0);
                (sid, url, false, None)
            }
            PlayMethod::DirectStream | PlayMethod::Transcode => {
                let (sid, stereo) = self
                    .start_hls_session(HlsRequest {
                        user_id: actor.user_id,
                        part_id: part.id,
                        verified_path: &verified_path,
                        media_info: &media_info,
                        decision: &decision,
                        ctx: &ctx,
                        profile: &profile,
                        generated_playlist,
                        allow_adaptive: allow_adaptive(&req, &profile),
                        start_ms,
                        duration_ms,
                        audio_offset_ms,
                        library_roots: &lib.paths,
                        wait_for_ready: req.wait_for_ready,
                    })
                    .await?;
                let url = format!("/api/v1/stream/hls/{sid}/master.m3u8");
                (sid, url, true, stereo)
            }
        };

        if self.closing.load(Ordering::Acquire) {
            return Err(self.abandon_start(&session_id, is_hls).await);
        }

        let mut reasons: Vec<String> = decision.reasons.iter().map(Reason::message).collect();
        if audio_offset_ms != 0 {
            reasons.push(format!("Audio synchronization: {} ms (audio encoded)", audio_offset_ms));
        }
        let audio_stream_index =
            req.audio_stream_index.or_else(|| default_audio_index(&media_info));
        let burned_subtitle_stream_index =
            if decision.subtitle == SubtitleDelivery::BurnIn { ctx.subtitle_index } else { None };
        let now = now_ms();
        let active = ActivePlaybackSession {
            record_history: !req.wait_for_ready,
            audio_stream_index,
            burned_subtitle_stream_index,
            shown_subtitle_stream_index: None,
            audio_offset_ms,
            title: item.title.clone(),
            session_id: session_id.clone(),
            user_id: actor.user_id,
            item_id: part.item_id,
            part_id: part.id,
            method: decision.method,
            reasons: reasons.clone(),
            profile_name: profile.name.clone(),
            position_ms: start_ms,
            duration_ms,
            state: if req.wait_for_ready {
                PlaybackState::Buffering
            } else {
                PlaybackState::Playing
            },
            started_at: now,
            last_updated_at: now,
            is_hls,
            marked_watched: false,
            reported_paused: None,
            network: ctx.network,
            device: req.device.clone().map(|d| d.chars().take(120).collect()),
            played_ms: 0,
        };

        if !self.register_session(active) {
            return Err(self.abandon_start(&session_id, is_hls).await);
        }
        let receiver_url = |path: String| -> String {
            if profile.is_cast()
                && let Some(base) = &self.public_url
            {
                format!("{base}{path}")
            } else {
                path
            }
        };
        let subtitles = subtitles
            .into_iter()
            .map(|mut subtitle| {
                subtitle.url = receiver_url(subtitle.url);
                subtitle
            })
            .collect();
        let layout = media_info.primary_video().map(|v| v.layout(&part.path));
        let cover_url = media_info.primary_video().is_none().then(|| {
            receiver_url(format!("/api/v1/stream/cover/{}?token={stream_token}", part.id.0))
        });
        Ok(PlaybackResponse {
            hls_generated_timeline: (is_hls && generated_playlist).then_some(true),
            has_video: media_info.primary_video().is_some(),
            audio_tracks: audio_tracks(&media_info),
            audio_stream_index,
            subtitle_options: subtitle_options(&media_info, &profile),
            burned_subtitle_stream_index,
            audio_offset_ms,
            item_id: part.item_id,
            part_id: part.id,
            content_type: content_type(is_hls, &media_info).into(),
            session_id,
            method: decision.method,
            reasons,
            url: receiver_url(url),
            subtitles,
            start_ms,
            markers,
            duration_ms,
            stream_bitrate: match &decision.video {
                StreamAction::Transcode { bitrate, .. } => Some(*bitrate),
                _ => media_info.bitrate,
            },
            seek_restart_ms: match &decision.video {
                StreamAction::Transcode { .. } if is_hls => {
                    self.stream.hls_manager().and_then(|manager| manager.seek_restart_ms())
                }
                _ => None,
            },
            stereo_mode: encoded_stereo.or(layout.map(|(stereo, _)| stereo)),
            projection: layout.map(|(_, projection)| projection),
            cover_url,
        })
    }

    /// Records a started session, unless the server began shutting down meanwhile. Internet
    /// sessions get their share of the upload bandwidth.
    fn register_session(&self, active: ActivePlaybackSession) -> bool {
        let Ok(mut map) = self.sessions.write() else { return false };
        if self.closing.load(Ordering::Acquire) {
            return false;
        }
        if active.network == Network::Wan {
            self.bandwidth.register_session(&active.session_id);
        }
        map.insert(active.session_id.clone(), active);
        true
    }

    /// Undoes a start that cannot be kept because the server is shutting down: stops its HLS
    /// session and returns the error for the caller.
    async fn abandon_start(&self, session_id: &str, is_hls: bool) -> Error {
        if is_hls && let Some(manager) = self.stream.hls_manager() {
            manager.stop_session(session_id).await;
        }
        Error::Unavailable("playback server is shutting down".into())
    }

    /// Report playback progress (`POST /api/v1/playback/{session}/progress`).
    pub async fn progress(
        &self,
        actor: &Actor,
        session_id: &str,
        req: PlaybackProgressRequest,
    ) -> Result<()> {
        let _media_guard = self.media_lifecycle.read().await;
        // Check ownership before renewing the HLS lease. Diagnostics and foreign heartbeats
        // must never keep another user's stream alive or revive an evicted session.
        let existing = self.get_session(actor, session_id).ok_or(Error::NotFound)?;
        if existing.user_id != actor.user_id {
            return Err(Error::NotFound);
        }
        if existing.is_hls {
            self.stream.hls_session(session_id)?.renew_activity().await?;
        }
        let (item_id, duration_ms, already_watched, record_progress) = {
            let mut map = self
                .sessions
                .write()
                .map_err(|_| Error::Unavailable("session lock poisoned".into()))?;
            let session = map.get_mut(session_id).ok_or(Error::NotFound)?;
            if session.user_id != actor.user_id {
                return Err(Error::NotFound);
            }
            let confirmed_now = !session.record_history && req.state != PlaybackState::Buffering;
            session.record_history |= confirmed_now;
            let now = now_ms();
            // Time since the last report counts as played when the player was playing then
            // (capped, so a lost tab does not count for hours).
            if session.state == PlaybackState::Playing {
                let gap = u64::try_from(now.saturating_sub(session.last_updated_at)).unwrap_or(0);
                session.played_ms = session.played_ms.saturating_add(gap.min(30_000));
            }
            session.position_ms = req.position_ms;
            session.state = req.state;
            session.shown_subtitle_stream_index = req.subtitle_stream_index;
            session.last_updated_at = now;
            if confirmed_now {
                self.watch.events().publish(mbl_core::events::Event::PlaybackStarted {
                    user_id: session.user_id,
                    item_id: session.item_id,
                    session_id: session_id.to_owned(),
                });
            }
            let paused = match req.state {
                PlaybackState::Playing => Some(false),
                PlaybackState::Paused => Some(true),
                PlaybackState::Buffering => None,
            };
            if session.record_history
                && let Some(paused) = paused
                && session.reported_paused != Some(paused)
            {
                session.reported_paused = Some(paused);
                self.watch.events().publish(mbl_core::events::Event::PlaybackStateChanged {
                    user_id: session.user_id,
                    item_id: session.item_id,
                    session_id: session_id.to_owned(),
                    position_ms: req.position_ms,
                    duration_ms: session.duration_ms,
                    paused,
                });
            }
            (session.item_id, session.duration_ms, session.marked_watched, session.record_history)
        };

        self.bandwidth.record_feedback(session_id, None, None);
        if !record_progress {
            return Ok(());
        }
        let newly_watched = self
            .watch
            .record_progress(actor, item_id, req.position_ms, duration_ms, !already_watched)
            .await?;

        if newly_watched
            && let Ok(mut map) = self.sessions.write()
            && let Some(session) = map.get_mut(session_id)
        {
            session.marked_watched = true;
        }

        Ok(())
    }

    /// Stop an active playback session (`POST /api/v1/playback/{session}/stop`), recording a
    /// `watch_history` entry and tearing down any associated HLS session.
    pub async fn stop(
        &self,
        actor: &Actor,
        session_id: &str,
        req: PlaybackStopRequest,
    ) -> Result<()> {
        let _media_guard = self.media_lifecycle.read().await;
        let session = {
            let mut map = self
                .sessions
                .write()
                .map_err(|_| Error::Unavailable("session lock poisoned".into()))?;
            let existing = map.get(session_id).ok_or(Error::NotFound)?;
            if existing.user_id != actor.user_id {
                return Err(Error::NotFound);
            }
            map.remove(session_id).ok_or(Error::NotFound)?
        };

        self.finish_session(actor, session, req.position_ms, true).await
    }

    async fn finish_session(
        &self,
        actor: &Actor,
        session: ActivePlaybackSession,
        position_ms: Option<u64>,
        record_final_progress: bool,
    ) -> Result<()> {
        let session_id = &session.session_id;
        self.bandwidth.unregister_session(session_id);
        if session.is_hls
            && let Some(hls_mgr) = self.stream.hls_manager()
        {
            hls_mgr.stop_session(session_id).await;
        }
        if !session.record_history {
            return Ok(());
        }
        let final_pos = position_ms.unwrap_or(session.position_ms);
        // Expiry/shutdown use the last persisted heartbeat. Replaying it could overwrite
        // newer progress from a replacement session for the same title.
        if record_final_progress {
            let _ = self
                .watch
                .record_progress(
                    actor,
                    session.item_id,
                    final_pos,
                    session.duration_ms,
                    !session.marked_watched,
                )
                .await;
        }

        let method_str = match session.method {
            PlayMethod::DirectPlay => "directPlay",
            PlayMethod::DirectStream => "directStream",
            PlayMethod::Transcode => "transcode",
        };
        let reasons = serde_json::to_string(&session.reasons).ok();
        let mut played_ms = session.played_ms;
        if session.state == PlaybackState::Playing {
            let gap = u64::try_from(now_ms().saturating_sub(session.last_updated_at)).unwrap_or(0);
            played_ms = played_ms.saturating_add(gap.min(30_000));
        }
        watch::insert_history(
            &self.db,
            &NewWatchHistory {
                user_id: actor.user_id,
                item_id: session.item_id,
                started_at: session.started_at,
                stopped_at: now_ms(),
                method: method_str,
                client: Some(&session.profile_name),
                network: if session.network == Network::Wan {
                    "wan"
                } else if session.network.is_remote() {
                    "tailnet"
                } else {
                    "lan"
                },
                device: session.device.as_deref(),
                position_ms: i64::try_from(final_pos).ok(),
                duration_ms: i64::try_from(session.duration_ms).ok().filter(|d| *d > 0),
                played_ms: i64::try_from(played_ms).ok(),
                reasons: reasons.as_deref().filter(|r| *r != "[]"),
            },
        )
        .await?;

        let completed = session.marked_watched
            || (session.duration_ms > 0
                && final_pos.saturating_mul(10) >= session.duration_ms.saturating_mul(9));
        self.watch.events().publish(mbl_core::events::Event::PlaybackStopped {
            user_id: session.user_id,
            item_id: session.item_id,
            session_id: session.session_id.clone(),
            position_ms: final_pos,
            duration_ms: session.duration_ms,
            completed,
        });

        Ok(())
    }

    /// Reap HLS leases and matching playback metadata, including abandoned direct sessions.
    pub async fn maintain_sessions(&self) {
        let manager = self.stream.hls_manager();
        if let Some(manager) = manager {
            manager.run_maintenance_once().await;
        }
        let _media_guard = self.media_lifecycle.read().await;
        let timeout = manager
            .map_or(mbl_transcode::DEFAULT_INACTIVITY_TIMEOUT, |m| m.config().inactivity_timeout);
        let timeout_ms = i64::try_from(timeout.as_millis()).unwrap_or(i64::MAX);
        let now = now_ms();
        // Decide and remove under one lock, so a renewed direct lease cannot be reaped
        // using an older snapshot. HLS expiry is decided atomically by its own manager.
        let expired = if let Ok(mut map) = self.sessions.write() {
            let ids: Vec<_> = map
                .values()
                .filter(|session| {
                    if session.is_hls {
                        manager.is_none_or(|m| m.get_session(&session.session_id).is_none())
                    } else {
                        now.saturating_sub(session.last_updated_at) >= timeout_ms
                    }
                })
                .map(|s| s.session_id.clone())
                .collect();
            ids.into_iter().filter_map(|id| map.remove(&id)).collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        for session in expired {
            let actor = Actor::admin(session.user_id);
            if let Err(error) = self.finish_session(&actor, session, None, false).await {
                tracing::warn!(%error, "failed to finalize expired playback session");
            }
        }
    }

    /// Retention must preserve files used by any active or paused playback session.
    pub fn active_item_ids(&self) -> Result<Vec<ItemId>> {
        let sessions = self
            .sessions
            .read()
            .map_err(|_| Error::Unavailable("playback state lock poisoned".into()))?;
        Ok(sessions.values().map(|session| session.item_id).collect())
    }

    pub async fn maintain_dvr(&self, livetv: &crate::LiveTvService) -> Result<()> {
        // Guide matching can be slow; only file retention blocks new playback admission.
        livetv.refresh_recording_rules().await?;
        livetv.queue_recording_extras().await?;
        let _media_guard = self.media_lifecycle.write().await;
        livetv.apply_recording_retention(&self.active_item_ids()?).await
    }

    /// Reject new starts and tear down children before the server closes its database.
    pub async fn shutdown(&self) {
        self.closing.store(true, Ordering::Release);
        if let Some(manager) = self.stream.hls_manager() {
            manager.close().await;
        }
        // Close HLS first: a queued retention writer may be waiting for a stalled
        // start's read guard, and closing its child is what releases that start.
        let _media_guard = self.media_lifecycle.read().await;
        let sessions = self
            .sessions
            .write()
            .map(|mut m| m.drain().map(|(_, s)| s).collect::<Vec<_>>())
            .unwrap_or_default();
        for session in sessions {
            let actor = Actor::admin(session.user_id);
            if let Err(error) = self.finish_session(&actor, session, None, false).await {
                tracing::warn!(%error, "failed to finalize playback during shutdown");
            }
        }
    }

    /// List active playback sessions visible to `actor` (admins see all, users see their own).
    pub fn list_active(&self, actor: &Actor) -> Vec<ActivePlaybackSession> {
        let Ok(map) = self.sessions.read() else {
            return Vec::new();
        };
        map.values().filter(|s| actor.is_admin || s.user_id == actor.user_id).cloned().collect()
    }

    /// Get an active playback session by ID visible to `actor`.
    pub async fn diagnostics(&self, actor: &Actor, id: &str) -> Result<PlaybackDiagnostics> {
        let session = self.get_session(actor, id).ok_or(Error::NotFound)?;
        let hls = self.stream.hls_manager().and_then(|manager| manager.get_session(id));
        let transcode = if let Some(hls) = hls {
            let runtime = hls.runtime_status().await;
            Some(TranscodeDiagnostics {
                rendition_count: runtime.rendition_count,
                backend: runtime.backend.as_str().into(),
                video_output: runtime.video_output,
                audio_output: runtime.audio_output,
                process_running: runtime.process_running,
                throttled: runtime.throttled,
                restarts: runtime.restarts,
                last_exit_failed: runtime.last_exit_failed,
            })
        } else {
            None
        };
        Ok(PlaybackDiagnostics { session, transcode })
    }

    /// The person's most recently active playback session, if any.
    pub fn latest_session_for(&self, user: UserId) -> Option<String> {
        let map = self.sessions.read().ok()?;
        map.values()
            .filter(|s| s.user_id == user)
            .max_by_key(|s| s.last_updated_at)
            .map(|s| s.session_id.clone())
    }

    /// The newest session of `user` playing `item`.
    pub fn latest_session_for_item(&self, user: UserId, item: ItemId) -> Option<String> {
        let map = self.sessions.read().ok()?;
        map.values()
            .filter(|s| s.user_id == user && s.item_id == item)
            .max_by_key(|s| s.last_updated_at)
            .map(|s| s.session_id.clone())
    }

    pub fn get_session(&self, actor: &Actor, session_id: &str) -> Option<ActivePlaybackSession> {
        let Ok(map) = self.sessions.read() else {
            return None;
        };
        map.get(session_id).filter(|s| actor.is_admin || s.user_id == actor.user_id).cloned()
    }

    async fn load_media_info(&self, part: &media::StreamPart) -> Result<MediaInfo> {
        let db_streams = media::streams_for_part(&self.db, part.id).await?;
        if let Ok(mut info) = serde_json::from_str::<MediaInfo>(&part.probe)
            && !info.container.is_empty()
        {
            for ds in db_streams {
                let idx = u32::try_from(ds.idx).unwrap_or(0);
                if !info.streams.iter().any(|s| s.index == idx) {
                    info.streams.push(StreamInfo {
                        index: idx,
                        kind: ds.kind,
                        codec: ds.codec,
                        profile: None,
                        level: None,
                        language: ds.language,
                        title: ds.title,
                        default: ds.is_default,
                        forced: ds.is_forced,
                        external_path: ds.external_path,
                        width: None,
                        height: None,
                        bit_depth: None,
                        square_pixels_unrotated: Some(true),
                        stereo: None,
                        projection: None,
                        display_aspect: None,
                        frame_rate: None,
                        interlaced: false,
                        hdr: None,
                        channels: None,
                        channel_layout: None,
                        sample_rate: None,
                    });
                }
            }
            return Ok(info);
        }

        // Fallback when `part.probe` is `{}` in synthetic tests: build `MediaInfo` from DB rows.
        let streams = if db_streams.is_empty() {
            vec![
                StreamInfo {
                    index: 0,
                    kind: StreamKind::Video,
                    codec: "h264".into(),
                    profile: Some("high".into()),
                    level: Some(41),
                    language: None,
                    title: None,
                    default: true,
                    forced: false,
                    external_path: None,
                    width: Some(1920),
                    height: Some(1080),
                    bit_depth: Some(8),
                    square_pixels_unrotated: Some(true),
                    stereo: None,
                    projection: None,
                    display_aspect: None,
                    frame_rate: Some(24.0),
                    interlaced: false,
                    hdr: None,
                    channels: None,
                    channel_layout: None,
                    sample_rate: None,
                },
                StreamInfo {
                    index: 1,
                    kind: StreamKind::Audio,
                    codec: "aac".into(),
                    profile: None,
                    level: None,
                    language: Some("en".into()),
                    title: None,
                    default: true,
                    forced: false,
                    external_path: None,
                    width: None,
                    height: None,
                    bit_depth: None,
                    square_pixels_unrotated: Some(true),
                    stereo: None,
                    projection: None,
                    display_aspect: None,
                    frame_rate: None,
                    interlaced: false,
                    hdr: None,
                    channels: Some(2),
                    channel_layout: Some("stereo".into()),
                    sample_rate: Some(48_000),
                },
            ]
        } else {
            db_streams
                .into_iter()
                .map(|ds| StreamInfo {
                    index: u32::try_from(ds.idx).unwrap_or(0),
                    kind: ds.kind,
                    codec: ds.codec,
                    profile: None,
                    level: None,
                    language: ds.language,
                    title: ds.title,
                    default: ds.is_default,
                    forced: ds.is_forced,
                    external_path: ds.external_path,
                    width: (ds.kind == StreamKind::Video).then_some(1920),
                    height: (ds.kind == StreamKind::Video).then_some(1080),
                    bit_depth: (ds.kind == StreamKind::Video).then_some(8),
                    square_pixels_unrotated: None,
                    stereo: None,
                    projection: None,
                    display_aspect: None,
                    frame_rate: (ds.kind == StreamKind::Video).then_some(24.0),
                    interlaced: false,
                    hdr: None,
                    channels: (ds.kind == StreamKind::Audio).then_some(2),
                    channel_layout: None,
                    sample_rate: None,
                })
                .collect()
        };

        Ok(MediaInfo {
            container: part.container.clone().unwrap_or_else(|| "mp4".into()),
            duration_ms: part.duration_ms.and_then(|d| u64::try_from(d).ok()).unwrap_or(60_000),
            bitrate: Some(4_000_000),
            size: u64::try_from(part.size.max(0)).unwrap_or(0),
            chapters: Vec::new(),
            streams,
            tags: BTreeMap::new(),
        })
    }

    async fn load_markers(
        &self,
        item_id: ItemId,
        part_id: PartId,
        media_info: &MediaInfo,
    ) -> Vec<PlaybackMarker> {
        let chapters: Vec<Chapter> = if !media_info.chapters.is_empty() {
            media_info.chapters.clone()
        } else if let Ok(Some(raw)) = media::part_chapters(&self.db, part_id).await {
            serde_json::from_str(&raw).unwrap_or_default()
        } else {
            Vec::new()
        };

        let mut out: Vec<PlaybackMarker> = chapters
            .into_iter()
            .map(|c| {
                let lower = c.title.as_deref().unwrap_or("").to_ascii_lowercase();
                let kind = if lower.contains("intro") || lower.contains("opening") {
                    "intro"
                } else if lower.contains("credit") || lower.contains("ending") {
                    "credits"
                } else {
                    "chapter"
                };
                PlaybackMarker {
                    kind: kind.to_owned(),
                    start_ms: c.start_ms,
                    end_ms: c.end_ms,
                    title: c.title,
                }
            })
            .collect();

        if let Ok(db_rows) =
            mbl_db::repo::markers::MarkersRepo::new(self.db.clone()).list_for_item(item_id).await
        {
            for r in db_rows {
                let start_ms = u64::try_from(r.start_ms.max(0)).unwrap_or(0);
                let end_ms = u64::try_from(r.end_ms.max(0)).unwrap_or(0);
                if !out.iter().any(|m| m.kind == r.kind && m.start_ms.abs_diff(start_ms) <= 1_000) {
                    out.push(PlaybackMarker { kind: r.kind, start_ms, end_ms, title: r.title });
                }
            }
        }
        out.sort_by_key(|m| m.start_ms);
        out
    }

    /// Start an HLS session; returns its id and, for a 3D picture, the packing the stream
    /// ends up with (a full picture may be encoded as half).
    async fn start_hls_session(&self, req: HlsRequest<'_>) -> Result<(String, Option<StereoMode>)> {
        let Some(hls_mgr) = self.stream.hls_manager() else {
            return Err(Error::Unavailable("HLS session manager is unavailable".into()));
        };
        let HlsRequest {
            user_id,
            part_id,
            verified_path,
            media_info,
            ctx,
            profile,
            allow_adaptive,
            start_ms,
            duration_ms,
            audio_offset_ms,
            library_roots,
            wait_for_ready,
            ..
        } = req;

        // Remux preserves source keyframes, so a guessed segment grid cannot be
        // used. Video encodes retain the existing independent seek path; indexing
        // their entire prefix would require encoding minutes before resume.
        let generated_playlist =
            req.generated_playlist && matches!(req.decision.video, StreamAction::Copy);
        let video_stream = media_info.primary_video();
        let audio_stream = selected_audio_stream(media_info, ctx.audio_index);
        let named_cast = !mbl_playback::cast_profiles::modes(&profile.name).is_empty();

        if named_cast
            && video_stream
                .is_some_and(|v| v.width.is_none_or(|w| w == 0) || v.height.is_none_or(|h| h == 0))
        {
            return Err(Error::Validation(
                "Cast profile requires known video dimensions; rescan the file".into(),
            ));
        }
        let selected_backend = ctx
            .hw
            .as_ref()
            .and_then(|h| h.backend.parse::<Backend>().ok())
            .unwrap_or(Backend::Software);
        let can_tonemap = ctx.hw.as_ref().is_some_and(|h| h.can_tonemap);
        let needs_tonemap = req.decision.reasons.contains(&Reason::HdrUnsupported) && can_tonemap;
        // Without a GPU encoder (a Raspberry Pi) a full-width encode cannot produce its first
        // segment in time, for example when a WAN viewer needs a lower bitrate: at most 1280 px.
        let decision =
            &slow_encoder_width(req.decision, selected_backend, video_stream.and_then(|v| v.width));

        let video_op =
            video_op_for(decision, video_stream, profile, selected_backend, needs_tonemap);
        let source_stereo = video_stream.map(|v| v.layout(&verified_path.to_string_lossy()).0);
        let (video_op, output_stereo) = fit_stereo(video_op, source_stereo, video_stream, profile);
        let audio_op = audio_op_for(decision, audio_stream, profile, audio_offset_ms);
        let subtitle_op = match (
            subtitle_op_for(decision, ctx.subtitle_index, media_info, library_roots)?,
            ctx.subtitle_index,
        ) {
            (SubtitleOp::BurnTextFile { path }, Some(index)) => {
                let path = self.stream.local_subtitle(path.into(), part_id, index).await?;
                SubtitleOp::BurnTextFile {
                    path: Utf8PathBuf::from_path_buf(path)
                        .map_err(|_| Error::Validation("subtitle path is not UTF-8".into()))?,
                }
            }
            (op, _) => op,
        };

        let max_bitrate = top_bitrate(decision, media_info);
        let width = match (&video_op, &decision.video) {
            // `fit_stereo` may have narrowed a squeezed 3D picture.
            (VideoOp::Encode { width: Some(w), .. }, _) => Some(*w),
            (_, StreamAction::Transcode { width: Some(w), .. }) => Some(*w),
            _ => video_stream.and_then(|v| v.width),
        };
        let height = video_stream.and_then(|v| v.height);
        let mut renditions = vec![Rendition { name: "0".to_owned(), width, max_bitrate }];
        // Start with two bounded H.264 encodes. Keep the original path for
        // remux, burn-in, costly filters and larger software encodes.
        let cast_capacity = if allow_adaptive && named_cast {
            if let (Some(hw), Some(source)) = (&self.hw, video_stream) {
                let fps = source.frame_rate.map(f64::from).unwrap_or(0.0);
                hw.supports_cast_ladder(selected_backend.as_str(), fps).await.unwrap_or(false)
            } else {
                false
            }
        } else {
            true
        };
        if allow_adaptive
            && cast_capacity
            && let Some(lower) = ladder_rendition(LadderInput {
                backend: selected_backend,
                software_ladder: software_ladder_allowed(),
                video_op: &video_op,
                subtitle_op: &subtitle_op,
                max_bitrate,
                source: video_stream,
                top_width: width,
            })
        {
            renditions.push(lower);
        }
        let adaptive = renditions.len() > 1;
        let cast_adaptive = adaptive && profile.is_cast();

        let is_video_copy = matches!(decision.video, StreamAction::Copy);
        let plan = segment_plan(SegmentInput {
            generated_playlist,
            is_video_copy,
            video_encoded: matches!(decision.video, StreamAction::Transcode { .. }),
            adaptive,
            cast: profile.is_cast(),
            start_ms,
            duration_ms,
        });
        let input_utf8 = Utf8PathBuf::from_path_buf(self.stream.media_input(verified_path).await?)
            .map_err(|_| Error::Validation("media path is not valid UTF-8".into()))?;

        let backend =
            pipeline_backend(selected_backend, &video_op, video_stream.map(|v| v.codec.as_str()));
        let pipeline = Pipeline {
            input: input_utf8,
            start_ms: plan.initial_start_ms,
            video: video_op,
            audio: audio_op,
            subtitle: subtitle_op,
            output: HlsOutput {
                dir: Utf8PathBuf::from("/tmp/mbl-hls"),
                segment_secs: plan.segment_secs,
                start_number: plan.initial_segment,
                renditions,
            },
            backend,
        };

        let eff_duration = if duration_ms == 0 { 6_000 } else { duration_ms };
        let audio_bitrate = announced_audio_bitrate(decision, audio_stream);
        let mut variants = master_variants(
            &pipeline.output.renditions,
            MasterInput {
                source: video_stream,
                is_video_copy,
                copied_height: height,
                encoded_height: match &pipeline.video {
                    VideoOp::Encode { height, .. } => *height,
                    _ => None,
                },
                adaptive,
                audio_bitrate,
                video_codec: announced_video_codec(decision, video_stream),
                audio_codec: announced_audio_codec(decision, audio_stream),
            },
        );
        let master = render_master_playlist(&variants);
        let media_m3u8 = render_media_playlist_with_target(
            eff_duration,
            plan.segment_secs,
            plan.target_duration,
            plan.fast_start_segments,
        );

        // A failed adaptive start is retried once with one rendition.
        let single = HlsRequest { decision, generated_playlist, allow_adaptive: false, ..req };

        // Admission failure must leave existing playback untouched. The client
        // releases its prior session only after a new session has been accepted.
        let session = hls_mgr
            .create_session(CreateSessionReq {
                user_id,
                part_id,
                duration_ms: eff_duration,
                pipeline,
                master_playlist: master,
                media_playlists: variants
                    .iter()
                    .cloned()
                    .map(|r| (r.name, media_m3u8.clone()))
                    .collect(),
                fast_start_segments: plan.fast_start_segments,
                generated_playlist_start_ms: generated_playlist.then_some(start_ms),
            })
            .await;
        let session = match session {
            Ok(session) => session,
            Err(error) if adaptive => {
                tracing::warn!(%error, "adaptive admission failed; retrying with one rendition");
                return Box::pin(self.start_hls_session(single)).await;
            }
            Err(error) => return Err(error),
        };
        let mut candidate = HlsStartup { session: Some((hls_mgr.clone(), session.clone())) };
        let prepared = if cast_adaptive {
            session.prepare_cast_resume(plan.resume_segment).await
        } else if wait_for_ready || generated_playlist || named_cast {
            session.prepare().await
        } else {
            Ok(())
        };
        if let Err(error) = prepared {
            candidate.abort().await;
            if adaptive {
                tracing::warn!(%error, "adaptive playback startup failed; retrying with one rendition");
                return Box::pin(self.start_hls_session(single)).await;
            }
            return Err(error);
        }
        if named_cast && video_stream.is_some() {
            let metadata_result: Result<()> = async {
                for variant in &mut variants {
                    let init = tokio::fs::read(session.dir.join(&variant.name).join("init.mp4"))
                        .await
                        .map_err(Error::internal)?;
                    let (w, h, codec) =
                        mbl_stream::hls::avc_init_metadata(&init).ok_or_else(|| {
                            Error::Validation("Cast init has no supported AVC metadata".into())
                        })?;
                    if profile.cast_frame_rate(w, h).is_none() {
                        return Err(Error::Validation(
                            "Encoded Cast dimensions exceed device limits".into(),
                        ));
                    }
                    variant.width = Some(w);
                    variant.height = Some(h);
                    variant.video_codec = Some(codec);
                    if !adaptive {
                        variant.bandwidth = variant.bandwidth.saturating_add(audio_bitrate);
                    }
                }
                tokio::fs::write(
                    session.dir.join("master.m3u8"),
                    render_master_playlist(&variants),
                )
                .await
                .map_err(Error::internal)?;
                Ok(())
            }
            .await;
            if let Err(error) = metadata_result {
                candidate.abort().await;
                return Err(error);
            }
        }
        candidate.session = None;
        Ok((session.id.clone(), output_stereo))
    }
}

/// For a 3D picture: a full side-by-side or over-under picture that is being shrunk anyway is
/// encoded as half instead, so each eye keeps its height (side by side) or width (over-under)
/// rather than losing both; and burned-in subtitles are told where the eyes are. Returns the
/// operation and the packing the stream ends up with (None without video).
fn fit_stereo(
    op: VideoOp,
    stereo: Option<StereoMode>,
    source: Option<&StreamInfo>,
    profile: &DeviceProfile,
) -> (VideoOp, Option<StereoMode>) {
    let packing = match stereo {
        Some(StereoMode::Sbs | StereoMode::HalfSbs) => Packing::SideBySide,
        Some(StereoMode::Ou | StereoMode::HalfOu) => Packing::TopBottom,
        _ => return (op, stereo),
    };
    let (Some(source), VideoOp::Encode { codec, width, bounds, height, .. }) = (source, &op) else {
        return (op, stereo);
    };
    let (Some(sw), Some(sh)) = (source.width.filter(|w| *w > 0), source.height.filter(|h| *h > 0))
    else {
        return (op, stereo);
    };
    let mut width = *width;
    let mut height = *height;
    let mut out = stereo;
    let square = source.square_pixels_unrotated == Some(true);
    if let (Some(StereoMode::Sbs | StereoMode::Ou), None, Some(w), true) =
        (stereo, bounds, width, square)
        && w < sw
    {
        let even = |n: u64| u32::try_from(n / 2 * 2).unwrap_or(u32::MAX).max(2);
        let (w64, sw64, sh64) = (u64::from(w), u64::from(sw), u64::from(sh));
        let mut h = match packing {
            Packing::SideBySide => even(w64 * sh64 * 2 / sw64),
            Packing::TopBottom => even(w64 * sh64 / (2 * sw64)),
        };
        let limit = profile
            .codec_limit(codec.as_str())
            .and_then(|l| l.max_height)
            .unwrap_or(u32::MAX)
            .min(sh);
        let mut w = w;
        if h > limit {
            w = even(u64::from(w) * u64::from(limit) / u64::from(h));
            h = even(u64::from(limit));
        }
        width = Some(w);
        height = Some(h);
        out = Some(match packing {
            Packing::SideBySide => StereoMode::HalfSbs,
            Packing::TopBottom => StereoMode::HalfOu,
        });
    }
    let half = matches!(out, Some(StereoMode::HalfSbs | StereoMode::HalfOu));
    let eyes = Some(Eyes { packing, half, source: Some((sw, sh)) });
    let op = match op {
        VideoOp::Encode {
            codec,
            max_bitrate,
            max_frame_rate,
            bounds,
            deinterlace,
            tonemap,
            ..
        } => VideoOp::Encode {
            codec,
            width,
            max_bitrate,
            max_frame_rate,
            bounds,
            height,
            eyes,
            deinterlace,
            tonemap,
        },
        other => other,
    };
    (op, out)
}

/// Everything [`PlaybackService::start_hls_session`] needs to start one HLS session.
#[derive(Clone, Copy)]
struct HlsRequest<'a> {
    user_id: UserId,
    part_id: PartId,
    verified_path: &'a std::path::Path,
    media_info: &'a MediaInfo,
    decision: &'a Decision,
    ctx: &'a DecisionContext,
    profile: &'a DeviceProfile,
    /// Serve FFmpeg's real EVENT timeline (Cast with copied video).
    generated_playlist: bool,
    /// Allow a second, lower rendition.
    allow_adaptive: bool,
    start_ms: u64,
    duration_ms: u64,
    audio_offset_ms: i64,
    library_roots: &'a [String],
    wait_for_ready: bool,
}

/// The audio stream chosen by the request, else the default, else the first.
fn selected_audio_stream(media_info: &MediaInfo, audio_index: Option<u32>) -> Option<&StreamInfo> {
    audio_index
        .and_then(|idx| {
            media_info.streams.iter().find(|s| s.kind == StreamKind::Audio && s.index == idx)
        })
        .or_else(|| {
            media_info
                .streams_of(StreamKind::Audio)
                .find(|s| s.default)
                .or_else(|| media_info.streams_of(StreamKind::Audio).next())
        })
}

fn video_op_for(
    decision: &Decision,
    video_stream: Option<&StreamInfo>,
    profile: &DeviceProfile,
    backend: Backend,
    tonemap: bool,
) -> VideoOp {
    match &decision.video {
        StreamAction::Copy
            if video_stream.is_some_and(|v| v.codec.eq_ignore_ascii_case("hevc")) =>
        {
            VideoOp::CopyHevc
        }
        StreamAction::Copy => VideoOp::Copy,
        StreamAction::Transcode { codec, bitrate, width } => VideoOp::Encode {
            bounds: if !mbl_playback::cast_profiles::modes(&profile.name).is_empty() {
                profile
                    .codec_limit(codec)
                    .and_then(|l| {
                        Some((width.unwrap_or(l.max_width?).min(l.max_width?), l.max_height?))
                    })
                    .map(|(w, h)| cast_encode_bounds(backend, w, h))
            } else {
                None
            },
            height: None,
            eyes: None,
            max_frame_rate: video_stream.and_then(|v| {
                let w = width.or(v.width)?;
                let source_w = v.width?.max(1);
                let h = (u64::from(v.height?) * u64::from(w)).div_ceil(u64::from(source_w)) as u32;
                profile.cast_frame_rate(w, h).filter(|max| {
                    v.square_pixels_unrotated.is_none()
                        || v.interlaced
                        || v.frame_rate
                            .is_none_or(|fps| !fps.is_finite() || fps <= 0.0 || fps > *max as f32)
                })
            }),
            codec: codec.parse::<VideoCodec>().unwrap_or(VideoCodec::H264),
            width: *width,
            max_bitrate: *bitrate,
            deinterlace: video_stream.is_some_and(|v| v.interlaced),
            tonemap,
        },
        StreamAction::Drop => VideoOp::None,
    }
}

fn audio_op_for(
    decision: &Decision,
    audio_stream: Option<&StreamInfo>,
    profile: &DeviceProfile,
    audio_offset_ms: i64,
) -> AudioOp {
    let index = audio_stream.map_or(1, |a| a.index);
    let op = match &decision.audio {
        StreamAction::Copy if audio_stream.is_some_and(|a| a.codec.eq_ignore_ascii_case("aac")) => {
            AudioOp::CopyAac { index }
        }
        StreamAction::Copy => AudioOp::Copy { index },
        StreamAction::Transcode { codec, bitrate, .. } => AudioOp::Encode {
            index,
            codec: codec.parse::<AudioCodec>().unwrap_or(AudioCodec::Aac),
            channels: audio_stream
                .and_then(|a| a.channels)
                .unwrap_or(2)
                .min(profile.max_audio_channels)
                .clamp(1, 6),
            bitrate: *bitrate,
        },
        StreamAction::Drop => AudioOp::None,
    };
    match op {
        AudioOp::Encode { index, codec, channels, bitrate } if audio_offset_ms != 0 => {
            AudioOp::EncodeShifted { index, codec, channels, bitrate, offset_ms: audio_offset_ms }
        }
        op => op,
    }
}

fn subtitle_op_for(
    decision: &Decision,
    subtitle_index: Option<u32>,
    media_info: &MediaInfo,
    library_roots: &[String],
) -> Result<SubtitleOp> {
    let (SubtitleDelivery::BurnIn, Some(sub_idx)) = (&decision.subtitle, subtitle_index) else {
        return Ok(SubtitleOp::None);
    };
    let is_img = media_info
        .streams
        .iter()
        .find(|s| s.index == sub_idx)
        .is_some_and(|s| is_image_subtitle(&s.codec));
    if is_img {
        return Ok(SubtitleOp::BurnImage { index: sub_idx });
    }
    let selected = media_info
        .streams_of(StreamKind::Subtitle)
        .find(|s| s.index == sub_idx)
        .ok_or(Error::NotFound)?;
    if let Some(path) = &selected.external_path {
        let path = verify_under_library_roots(path, library_roots)?;
        return Ok(SubtitleOp::BurnTextFile {
            path: Utf8PathBuf::from_path_buf(path)
                .map_err(|_| Error::Validation("subtitle path is not UTF-8".into()))?,
        });
    }
    // The subtitles filter counts subtitle streams, unlike FFmpeg's absolute -map indices.
    let ordinal = media_info
        .streams_of(StreamKind::Subtitle)
        .filter(|s| s.external_path.is_none())
        .position(|s| s.index == sub_idx)
        .ok_or(Error::NotFound)?;
    Ok(SubtitleOp::BurnText { index: u32::try_from(ordinal).map_err(Error::internal)? })
}

/// The bitrate of the top (or only) rendition.
fn top_bitrate(decision: &Decision, media_info: &MediaInfo) -> u64 {
    match &decision.video {
        StreamAction::Transcode { bitrate, .. } => *bitrate,
        StreamAction::Drop => match &decision.audio {
            StreamAction::Transcode { bitrate, .. } => *bitrate,
            _ => media_info.bitrate.unwrap_or(192_000),
        },
        _ => media_info.bitrate.unwrap_or(6_000_000),
    }
}

/// Software encoders may run two levels only on x86_64 with at least four cores.
fn software_ladder_allowed() -> bool {
    cfg!(target_arch = "x86_64")
        && std::thread::available_parallelism().is_ok_and(|cores| cores.get() >= 4)
}

struct LadderInput<'a> {
    backend: Backend,
    /// [`software_ladder_allowed`] on this machine.
    software_ladder: bool,
    video_op: &'a VideoOp,
    subtitle_op: &'a SubtitleOp,
    max_bitrate: u64,
    source: Option<&'a StreamInfo>,
    top_width: Option<u32>,
}

/// The lower rendition of a two-level ladder, when this encode qualifies for one.
fn ladder_rendition(input: LadderInput<'_>) -> Option<Rendition> {
    let LadderInput {
        backend,
        software_ladder,
        video_op,
        subtitle_op,
        max_bitrate,
        source,
        top_width,
    } = input;
    if !(backend.is_gpu() || (backend == Backend::Software && software_ladder))
        || !matches!(
            video_op,
            VideoOp::Encode {
                codec: VideoCodec::H264,
                deinterlace: false,
                tonemap: false,
                height: None,
                ..
            }
        )
        || !matches!(subtitle_op, SubtitleOp::None)
        || max_bitrate < 1_000_000
    {
        return None;
    }
    let source = source?;
    if source.hdr.is_some() || !source.frame_rate.is_none_or(|fps| fps <= 60.0) {
        return None;
    }
    let (source_width, source_height, top_width) = (source.width?, source.height?, top_width?);
    let (low_width, low_bitrate) = lower_rendition(top_width, max_bitrate, backend.is_gpu())?;
    let fits = source_width >= top_width
        && u64::from(source_height) * u64::from(top_width)
            <= u64::from(if top_width > 1280 { 1080u32 } else { 720 }) * u64::from(source_width);
    fits.then(|| Rendition {
        name: "1".to_owned(),
        width: Some(low_width),
        max_bitrate: low_bitrate,
    })
}

struct SegmentInput {
    generated_playlist: bool,
    is_video_copy: bool,
    /// The video is encoded (not copied, not dropped).
    video_encoded: bool,
    adaptive: bool,
    cast: bool,
    start_ms: u64,
    duration_ms: u64,
}

#[derive(Debug, PartialEq, Eq)]
struct SegmentPlan {
    segment_secs: u32,
    target_duration: u32,
    fast_start_segments: bool,
    /// The segment holding the resume position.
    resume_segment: u32,
    /// The segment FFmpeg starts at (0 when the client probes the head first).
    initial_segment: u32,
    initial_start_ms: u64,
}

fn segment_plan(input: SegmentInput) -> SegmentPlan {
    let SegmentInput {
        generated_playlist,
        is_video_copy,
        video_encoded,
        adaptive,
        cast,
        start_ms,
        duration_ms,
    } = input;
    let cast_adaptive = adaptive && cast;
    // Short segments make seeks fast while encoding. Copied video can only be cut at the
    // source's keyframes, and Cast keeps the timeline its receivers were tested with.
    let segment_secs = if video_encoded && !cast && !generated_playlist {
        ENCODED_SEGMENT_SECS
    } else {
        DEFAULT_SEGMENT_SECS
    };
    let target_duration = if is_video_copy { 10.max(segment_secs) } else { segment_secs };
    let fast_start_segments =
        !generated_playlist && !is_video_copy && !adaptive && !cast && segment_secs >= 6;
    // Cast can probe the head of the VOD playlist before seeking to its resume point.
    // Other remux clients can prepare the requested fragment directly.
    let starts_at_head = generated_playlist || (is_video_copy && cast) || cast_adaptive;
    let seek_ms = if is_video_copy || cast_adaptive {
        start_ms.min(duration_ms.saturating_sub(1))
    } else {
        start_ms
    };
    let resume_segment = segment_index_for_ms(seek_ms, segment_secs, fast_start_segments);
    let initial_segment = if starts_at_head { 0 } else { resume_segment };
    let initial_start_ms =
        mbl_stream::hls::segment_start_ms_full(initial_segment, segment_secs, fast_start_segments);
    SegmentPlan {
        segment_secs,
        target_duration,
        fast_start_segments,
        resume_segment,
        initial_segment,
        initial_start_ms,
    }
}

fn announced_video_codec(decision: &Decision, video_stream: Option<&StreamInfo>) -> Option<String> {
    match &decision.video {
        StreamAction::Transcode { codec, .. } => Some(codec.clone()),
        StreamAction::Copy => video_stream.map(|s| s.codec.clone()),
        StreamAction::Drop => None,
    }
}

fn announced_audio_bitrate(decision: &Decision, audio_stream: Option<&StreamInfo>) -> u64 {
    match &decision.audio {
        StreamAction::Transcode { bitrate, .. } => *bitrate,
        StreamAction::Copy => audio_stream.map_or(0, |_| 384_000),
        StreamAction::Drop => 0,
    }
}

fn announced_audio_codec(decision: &Decision, audio_stream: Option<&StreamInfo>) -> Option<String> {
    audio_stream.map(|stream| match &decision.audio {
        StreamAction::Transcode { codec, .. } => codec.clone(),
        _ => stream.codec.clone(),
    })
}

struct MasterInput<'a> {
    source: Option<&'a StreamInfo>,
    is_video_copy: bool,
    /// The source height, announced as is for copied video.
    copied_height: Option<u32>,
    /// The encoded height when the pipeline sets one (a squeezed 3D picture).
    encoded_height: Option<u32>,
    adaptive: bool,
    audio_bitrate: u64,
    video_codec: Option<String>,
    audio_codec: Option<String>,
}

/// The master playlist's variants, lower level first for players without a startup estimate.
fn master_variants(renditions: &[Rendition], input: MasterInput<'_>) -> Vec<HlsRendition> {
    renditions
        .iter()
        .rev()
        .map(|r| {
            let height = if let Some(h) = input.encoded_height.filter(|_| !input.is_video_copy) {
                Some(h)
            } else if !input.is_video_copy {
                input.source.and_then(|v| {
                    let source_width = u64::from(v.width?);
                    let scaled = u64::from(v.height?) * u64::from(r.width?);
                    if source_width == 0 {
                        return None;
                    }
                    u32::try_from(2 * ((scaled + source_width) / (2 * source_width))).ok()
                })
            } else {
                input.copied_height
            };
            HlsRendition {
                name: r.name.clone(),
                width: r.width,
                height,
                bandwidth: r.max_bitrate.saturating_add(if input.adaptive {
                    input.audio_bitrate
                } else {
                    0
                }),
                video_codec: input.video_codec.clone(),
                audio_codec: input.audio_codec.clone(),
            }
        })
        .collect()
}

/// Counts in-flight starts so idle analysis yields while FFmpeg prepares its first fragment.
struct PlaybackStarting(Arc<AtomicUsize>);
impl PlaybackStarting {
    fn new(count: Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self(count)
    }
}
impl Drop for PlaybackStarting {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A cancelled HTTP future must not leave a candidate child or capacity reservation behind.
struct HlsStartup {
    session: Option<(mbl_transcode::SessionManager, Arc<mbl_transcode::HlsSession>)>,
}
impl HlsStartup {
    async fn abort(&mut self) {
        if let Some((manager, session)) = &self.session
            && !manager.stop_session(&session.id).await
        {
            session.shutdown().await;
        }
        self.session = None;
    }
}
impl Drop for HlsStartup {
    fn drop(&mut self) {
        if let Some((manager, session)) = self.session.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                if !manager.stop_session(&session.id).await {
                    session.shutdown().await;
                }
            });
        }
    }
}

/// Limits for a film that is too heavy for the connection to its storage node, in bit/s.
const NODE_STEPS: [u64; 6] = [20_000_000, 12_000_000, 8_000_000, 4_000_000, 2_000_000, 1_000_000];

/// What the decision sends per second on average.
fn needed_bitrate(decision: &Decision, media_info: &MediaInfo) -> u64 {
    match &decision.video {
        StreamAction::Transcode { bitrate, .. } => *bitrate,
        _ => media_info.bitrate.unwrap_or_else(|| {
            media_info.size.saturating_mul(8_000) / media_info.duration_ms.max(1)
        }),
    }
}

/// The limit for a stream of `needed` bit/s over a connection of `speed`, or None when it fits.
/// A film needs much more than its average at times, and a weak connection varies.
fn node_limit(speed: u64, needed: u64) -> Option<u64> {
    if needed.saturating_mul(3) / 2 <= speed {
        return None;
    }
    let lowest = NODE_STEPS[NODE_STEPS.len() - 1];
    let limit = NODE_STEPS.into_iter().find(|step| step * 3 / 2 <= speed).unwrap_or(lowest);
    (limit < needed).then_some(limit)
}

/// Where playback starts: the first two seconds count as the beginning.
fn start_position(ms: u64) -> u64 {
    if ms < 2_000 { 0 } else { ms }
}

/// Two quality levels are offered to clients that wait for the stream to be ready: Cast
/// receivers, and browsers that said which codecs they play.
fn allow_adaptive(req: &PlaybackRequest, profile: &DeviceProfile) -> bool {
    let browser = matches!(&req.profile, Some(PlaybackProfileInput::Overlay(p)) if p.browser_codecs.is_some())
        && matches!(
            profile.name.as_str(),
            "chrome" | "edge" | "firefox" | "safari" | "generic-hls"
        );
    req.wait_for_ready && (profile.is_cast() || browser)
}

/// A direct-play source that a client waits for must open and have at least one byte.
async fn check_readable(path: &std::path::Path) -> Result<()> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| Error::Unavailable("media source could not be opened".into()))?;
    if file.read(&mut [0u8; 1]).await.map_err(Error::internal)? == 0 {
        return Err(Error::Unavailable("media source is empty".into()));
    }
    Ok(())
}

/// The file's default audio track, else its first.
fn default_audio_index(media_info: &MediaInfo) -> Option<u32> {
    media_info
        .streams_of(StreamKind::Audio)
        .find(|s| s.default)
        .or_else(|| media_info.streams_of(StreamKind::Audio).next())
        .map(|s| s.index)
}

fn audio_tracks(media_info: &MediaInfo) -> Vec<PlaybackAudioTrack> {
    media_info
        .streams_of(StreamKind::Audio)
        .map(|s| PlaybackAudioTrack {
            index: s.index,
            codec: s.codec.clone(),
            language: s.language.clone(),
            title: s.title.clone(),
            channels: s.channels,
            is_default: s.default,
        })
        .collect()
}

fn subtitle_options(
    media_info: &MediaInfo,
    profile: &DeviceProfile,
) -> Vec<PlaybackSubtitleOption> {
    media_info
        .streams_of(StreamKind::Subtitle)
        // A teletext stream carries every page of the service. Recordings get its subtitle
        // pages as a track of their own; the stream itself can be neither shown nor burned in.
        .filter(|s| s.codec != "dvb_teletext")
        .map(|s| PlaybackSubtitleOption {
            index: s.index,
            codec: s.codec.clone(),
            language: s.language.clone(),
            title: s.title.clone(),
            is_default: s.default,
            is_forced: s.forced,
            requires_transcode: subtitle_requires_transcode(&s.codec, profile),
        })
        .collect()
}

/// The MIME type of what the client gets: an HLS playlist, an MP4 with video, or the audio
/// file's own type.
fn content_type(is_hls: bool, media_info: &MediaInfo) -> &'static str {
    if is_hls {
        "application/vnd.apple.mpegurl"
    } else if media_info.primary_video().is_some() {
        "video/mp4"
    } else if media_info.container.split(',').any(|n| n == "mp3") {
        "audio/mpeg"
    } else if media_info.container == "aac" {
        "audio/aac"
    } else {
        "audio/mp4"
    }
}

fn validate_stream_selection(req: &PlaybackRequest, info: &MediaInfo) -> Result<()> {
    for (index, kind, label) in [
        (req.audio_stream_index, StreamKind::Audio, "audioStreamIndex"),
        (req.subtitle_stream_index, StreamKind::Subtitle, "subtitleStreamIndex"),
    ] {
        if let Some(index) = index
            && !info.streams_of(kind).any(|s| s.index == index)
        {
            return Err(Error::Validation(format!(
                "{label} does not identify an available stream"
            )));
        }
    }
    Ok(())
}

fn subtitle_requires_transcode(codec: &str, profile: &DeviceProfile) -> bool {
    match profile.subtitle_rule(codec) {
        Some(rule) => rule.method == SubtitleMethod::Burn,
        None => !matches!(
            codec.to_ascii_lowercase().as_str(),
            "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "vtt" | "mov_text" | "text"
        ),
    }
}

fn apply_audio_offset(
    decision: &mut Decision,
    profile: &DeviceProfile,
    info: &MediaInfo,
    offset: i64,
) -> Result<i64> {
    if !(-10_000..=10_000).contains(&offset) {
        return Err(Error::Validation("audioOffsetMs must be within -10000..10000".into()));
    }
    if offset == 0 || info.streams_of(StreamKind::Audio).next().is_none() {
        return Ok(0);
    }
    let codec = profile
        .transcode_target
        .audio_codecs
        .iter()
        .find_map(|name| name.parse::<AudioCodec>().ok())
        .ok_or_else(|| Error::Validation("profile has no supported audio encoder".into()))?;
    decision.audio =
        StreamAction::Transcode { codec: codec.as_str().into(), bitrate: 192_000, width: None };
    decision.method = PlayMethod::Transcode;
    decision.container = profile.transcode_target.container.clone();
    Ok(offset)
}

fn segment_index_for_ms(start_ms: u64, segment_secs: u32, fast_start: bool) -> u32 {
    if start_ms == 0 {
        return 0;
    }
    let seg_ms = u64::from(segment_secs.max(1)) * 1_000;
    if fast_start && segment_secs >= 6 {
        if start_ms < 3_000 {
            0
        } else if start_ms < 6_000 {
            1
        } else {
            2 + u32::try_from((start_ms - 6_000) / seg_ms).unwrap_or(0)
        }
    } else {
        u32::try_from(start_ms / seg_ms).unwrap_or(0)
    }
}

fn build_subtitle_tracks(
    media_info: &MediaInfo,
    profile: &DeviceProfile,
    part_id: PartId,
    stream_token: &str,
) -> Vec<PlaybackSubtitleTrack> {
    media_info
        .streams
        .iter()
        .filter(|s| {
            s.kind == StreamKind::Subtitle
                && !is_image_subtitle(&s.codec)
                && !subtitle_requires_transcode(&s.codec, profile)
        })
        .map(|s| {
            let ass_target = profile
                .subtitle_rule(&s.codec)
                .and_then(|r| r.target_format.as_deref())
                .is_some_and(|f| f.eq_ignore_ascii_case("ass") || f.eq_ignore_ascii_case("ssa"));
            let format = if ass_target { "ass" } else { "vtt" };
            PlaybackSubtitleTrack {
                index: s.index,
                codec: s.codec.clone(),
                language: s.language.clone(),
                title: s.title.clone(),
                is_default: s.default,
                is_forced: s.forced,
                format: format.to_owned(),
                url: format!(
                    "/api/v1/stream/subtitles/{}/{}.{}?token={stream_token}",
                    part_id.0, s.index, format
                ),
            }
        })
        .collect()
}

fn generate_session_id() -> Result<String> {
    use std::fmt::Write as _;
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| Error::Internal(Box::new(e)))?;
    let mut hex = String::with_capacity(32);
    for b in bytes {
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

/// Cast bounds for the encoder at hand. Without a GPU encoder (a Raspberry Pi, or software on
/// ARM) 1080p cannot be encoded fast enough to start within the preparation time, so Cast gets
/// at most 720p there even when the receiver could show more.
fn cast_encode_bounds(backend: Backend, width: u32, height: u32) -> (u32, u32) {
    if slow_encoder(backend) { (width.min(1280), height.min(720)) } else { (width, height) }
}

/// The Pi decodes HEVC in hardware; for an encode of an HEVC source its frames are downloaded
/// as 8-bit NV12 (`PiDrmHevc`), which a 4K HDR10 title needs to start in time. Other sources
/// and other backends are unchanged.
fn pipeline_backend(backend: Backend, video: &VideoOp, source_codec: Option<&str>) -> Backend {
    if backend == Backend::PiDrmDecode
        && matches!(video, VideoOp::Encode { .. })
        && source_codec.is_some_and(|c| c.eq_ignore_ascii_case("hevc"))
    {
        Backend::PiDrmHevc
    } else {
        backend
    }
}

/// No GPU encoder: a Raspberry Pi's backends, or software encoding on ARM.
fn slow_encoder(backend: Backend) -> bool {
    !backend.is_gpu() && (backend.is_pi() || !cfg!(target_arch = "x86_64"))
}

/// The decision with its video encode at most 1280 px wide on a slow encoder.
fn slow_encoder_width(
    decision: &Decision,
    backend: Backend,
    source_width: Option<u32>,
) -> Decision {
    let mut decision = decision.clone();
    if slow_encoder(backend)
        && let StreamAction::Transcode { width, .. } = &mut decision.video
    {
        let current = width.or(source_width).unwrap_or(1280);
        if current > 1280 {
            *width = Some(1280);
        }
    }
    decision
}

#[cfg(test)]
mod cast_profile_tests {
    #[test]
    fn a_lower_level_under_720p_always_and_under_1080p_on_a_gpu() {
        use super::lower_rendition;
        assert_eq!(lower_rendition(1280, 4_500_000, false), Some((640, 1_500_000)));
        assert_eq!(lower_rendition(1920, 8_000_000, true), Some((1280, 3_600_000)));
        // A second 1080p-class software encode would not keep up.
        assert_eq!(lower_rendition(1920, 8_000_000, false), None);
        assert_eq!(lower_rendition(3840, 20_000_000, true), None);
    }

    use super::*;

    #[test]
    fn cast_encodes_at_most_720p_without_a_gpu_encoder_on_a_pi() {
        assert_eq!(cast_encode_bounds(Backend::PiDrmDecode, 1920, 1080), (1280, 720));
        assert_eq!(cast_encode_bounds(Backend::PiDrmHevc, 1920, 1080), (1280, 720));
        assert_eq!(cast_encode_bounds(Backend::V4l2m2m, 1920, 1080), (1280, 720));
        assert_eq!(cast_encode_bounds(Backend::Nvenc, 1920, 1080), (1920, 1080));
        assert_eq!(cast_encode_bounds(Backend::PiDrmDecode, 1280, 720), (1280, 720));
    }

    #[test]
    fn full_3d_pictures_shrunk_anyway_are_encoded_as_half() {
        let source = |w, h| StreamInfo {
            index: 0,
            kind: StreamKind::Video,
            codec: "h264".into(),
            profile: None,
            level: None,
            language: None,
            title: None,
            default: true,
            forced: false,
            external_path: None,
            width: Some(w),
            height: Some(h),
            bit_depth: Some(8),
            frame_rate: Some(24.0),
            square_pixels_unrotated: Some(true),
            stereo: None,
            projection: None,
            display_aspect: None,
            interlaced: false,
            hdr: None,
            channels: None,
            channel_layout: None,
            sample_rate: None,
        };
        let op = |width| VideoOp::Encode {
            codec: VideoCodec::H264,
            width,
            max_bitrate: 4_000_000,
            max_frame_rate: None,
            bounds: None,
            height: None,
            eyes: None,
            deinterlace: false,
            tonemap: false,
        };
        let size = |op: &VideoOp| match op {
            VideoOp::Encode { width, height, eyes, .. } => (*width, *height, eyes.map(|e| e.half)),
            _ => unreachable!(),
        };
        let chrome = DeviceProfile::builtin("chrome").unwrap();
        // Full SBS 3840×1080 to 1280 px: 1280×720 half SBS, not 1280×360.
        let src = source(3840, 1080);
        let (out, mode) = fit_stereo(op(Some(1280)), Some(StereoMode::Sbs), Some(&src), &chrome);
        assert_eq!(
            (size(&out), mode),
            ((Some(1280), Some(720), Some(true)), Some(StereoMode::HalfSbs))
        );
        // Full OU 1920×2160 to 1280 px: 1280×720 half OU, not 1280×1440.
        let src = source(1920, 2160);
        let (out, mode) = fit_stereo(op(Some(1280)), Some(StereoMode::Ou), Some(&src), &chrome);
        assert_eq!(
            (size(&out), mode),
            ((Some(1280), Some(720), Some(true)), Some(StereoMode::HalfOu))
        );
        // Never taller than the source: full SBS 7680×1080 to 3840 px stays 1080 high.
        let src = source(7680, 1080);
        let (out, _) = fit_stereo(op(Some(3840)), Some(StereoMode::Sbs), Some(&src), &chrome);
        assert_eq!(size(&out), (Some(3840), Some(1080), Some(true)));
        // Not shrunk, already half, or plain video: only the eyes are set.
        let src = source(3840, 1080);
        let (out, mode) = fit_stereo(op(None), Some(StereoMode::Sbs), Some(&src), &chrome);
        assert_eq!((size(&out), mode), ((None, None, Some(false)), Some(StereoMode::Sbs)));
        let (out, mode) =
            fit_stereo(op(Some(1280)), Some(StereoMode::HalfSbs), Some(&src), &chrome);
        assert_eq!((size(&out), mode), ((Some(1280), None, Some(true)), Some(StereoMode::HalfSbs)));
        let (out, mode) = fit_stereo(op(Some(1280)), Some(StereoMode::Mono), Some(&src), &chrome);
        assert_eq!((size(&out), mode), ((Some(1280), None, None), Some(StereoMode::Mono)));
    }

    #[test]
    fn video_encodes_are_at_most_1280_wide_without_a_gpu_encoder() {
        let decision = Decision {
            method: mbl_playback::PlayMethod::Transcode,
            container: "mp4".into(),
            video: StreamAction::Transcode {
                codec: "h264".into(),
                bitrate: 6_000_000,
                width: None,
            },
            audio: StreamAction::Copy,
            subtitle: mbl_playback::SubtitleDelivery::None,
            reasons: Vec::new(),
        };
        let slow = slow_encoder_width(&decision, Backend::PiDrmDecode, Some(1920));
        assert!(matches!(slow.video, StreamAction::Transcode { width: Some(1280), .. }));
        let gpu = slow_encoder_width(&decision, Backend::Nvenc, Some(1920));
        assert!(matches!(gpu.video, StreamAction::Transcode { width: None, .. }));
        let small = slow_encoder_width(&decision, Backend::PiDrmDecode, Some(960));
        assert!(matches!(small.video, StreamAction::Transcode { width: None, .. }));
    }

    #[test]
    fn pi_hevc_encodes_download_decoded_frames() {
        let encode = VideoOp::Encode {
            codec: VideoCodec::H264,
            width: Some(1280),
            max_bitrate: 4_000_000,
            max_frame_rate: None,
            bounds: None,
            height: None,
            eyes: None,
            deinterlace: false,
            tonemap: false,
        };
        let pi = Backend::PiDrmDecode;
        assert_eq!(pipeline_backend(pi, &encode, Some("hevc")), Backend::PiDrmHevc);
        assert_eq!(pipeline_backend(pi, &encode, Some("h264")), pi);
        assert_eq!(pipeline_backend(pi, &VideoOp::CopyHevc, Some("hevc")), pi);
        assert_eq!(pipeline_backend(Backend::Nvenc, &encode, Some("hevc")), Backend::Nvenc);
    }

    #[test]
    fn full_cast_profile_cannot_override_server_catalogue() {
        let mut profile = DeviceProfile::builtin("nest-hub").expect("built-in");
        assert!(PlaybackProfileInput::Full(Box::new(profile.clone())).resolve().is_ok());
        profile.codec_limits[0].max_width = Some(3840);
        assert!(PlaybackProfileInput::Full(Box::new(profile)).resolve().is_err());
    }
}

#[cfg(test)]
mod hls_plan_tests {
    use super::*;

    fn stream(index: u32, kind: StreamKind, codec: &str) -> StreamInfo {
        StreamInfo {
            index,
            kind,
            codec: codec.into(),
            profile: None,
            level: None,
            language: None,
            title: None,
            default: false,
            forced: false,
            external_path: None,
            width: None,
            height: None,
            bit_depth: None,
            frame_rate: None,
            square_pixels_unrotated: Some(true),
            stereo: None,
            projection: None,
            display_aspect: None,
            interlaced: false,
            hdr: None,
            channels: None,
            channel_layout: None,
            sample_rate: None,
        }
    }

    fn video(width: u32, height: u32) -> StreamInfo {
        StreamInfo {
            width: Some(width),
            height: Some(height),
            frame_rate: Some(24.0),
            ..stream(0, StreamKind::Video, "h264")
        }
    }

    fn decision(video: StreamAction, audio: StreamAction) -> Decision {
        Decision {
            method: PlayMethod::Transcode,
            container: "mp4".into(),
            video,
            audio,
            subtitle: SubtitleDelivery::None,
            reasons: Vec::new(),
        }
    }

    fn encode(bitrate: u64, width: Option<u32>) -> StreamAction {
        StreamAction::Transcode { codec: "h264".into(), bitrate, width }
    }

    fn info(streams: Vec<StreamInfo>) -> MediaInfo {
        MediaInfo {
            container: "matroska,webm".into(),
            duration_ms: 3_600_000,
            bitrate: Some(8_000_000),
            size: 1,
            streams,
            chapters: Vec::new(),
            tags: Default::default(),
        }
    }

    #[test]
    fn the_chosen_audio_stream_wins_then_the_default_then_the_first() {
        let mut second = stream(2, StreamKind::Audio, "ac3");
        second.default = true;
        let media = info(vec![video(1920, 1080), stream(1, StreamKind::Audio, "aac"), second]);
        assert_eq!(selected_audio_stream(&media, Some(1)).map(|s| s.index), Some(1));
        assert_eq!(selected_audio_stream(&media, None).map(|s| s.index), Some(2));
        assert_eq!(selected_audio_stream(&media, Some(9)).map(|s| s.index), Some(2));
        let plain =
            info(vec![stream(1, StreamKind::Audio, "aac"), stream(2, StreamKind::Audio, "ac3")]);
        assert_eq!(selected_audio_stream(&plain, None).map(|s| s.index), Some(1));
    }

    #[test]
    fn copied_hevc_and_aac_keep_their_bitstream_conversions() {
        let profile = DeviceProfile::builtin("chrome").unwrap();
        let hevc = stream(0, StreamKind::Video, "HEVC");
        let copy = decision(StreamAction::Copy, StreamAction::Copy);
        assert_eq!(
            video_op_for(&copy, Some(&hevc), &profile, Backend::Software, false),
            VideoOp::CopyHevc
        );
        assert_eq!(
            video_op_for(&copy, Some(&video(1, 1)), &profile, Backend::Software, false),
            VideoOp::Copy
        );
        let aac = stream(1, StreamKind::Audio, "aac");
        assert_eq!(audio_op_for(&copy, Some(&aac), &profile, 0), AudioOp::CopyAac { index: 1 });
        let ac3 = stream(3, StreamKind::Audio, "ac3");
        assert_eq!(audio_op_for(&copy, Some(&ac3), &profile, 0), AudioOp::Copy { index: 3 });
        let none = decision(StreamAction::Drop, StreamAction::Drop);
        assert_eq!(video_op_for(&none, None, &profile, Backend::Software, false), VideoOp::None);
        assert_eq!(audio_op_for(&none, None, &profile, 0), AudioOp::None);
    }

    #[test]
    fn encoded_audio_follows_the_channel_limit_and_the_sync_offset() {
        let profile = DeviceProfile::builtin("chromecast").unwrap();
        let mut surround = stream(1, StreamKind::Audio, "eac3");
        surround.channels = Some(6);
        let aac = StreamAction::Transcode { codec: "aac".into(), bitrate: 192_000, width: None };
        let d = decision(StreamAction::Copy, aac);
        let channels = profile.max_audio_channels.clamp(1, 6);
        assert_eq!(
            audio_op_for(&d, Some(&surround), &profile, 0),
            AudioOp::Encode { index: 1, codec: AudioCodec::Aac, channels, bitrate: 192_000 }
        );
        assert_eq!(
            audio_op_for(&d, Some(&surround), &profile, -250),
            AudioOp::EncodeShifted {
                index: 1,
                codec: AudioCodec::Aac,
                channels,
                bitrate: 192_000,
                offset_ms: -250
            }
        );
        // A sync offset never changes copied audio here; the caller decided to encode it.
        let copy = decision(StreamAction::Copy, StreamAction::Copy);
        assert_eq!(audio_op_for(&copy, Some(&surround), &profile, 500), AudioOp::Copy { index: 1 });
    }

    #[test]
    fn interlaced_and_tone_mapped_encodes_say_so() {
        let profile = DeviceProfile::builtin("chrome").unwrap();
        let mut source = video(1920, 1080);
        source.interlaced = true;
        let d = decision(encode(4_000_000, Some(1280)), StreamAction::Copy);
        let VideoOp::Encode { deinterlace, tonemap, width, max_bitrate, bounds, .. } =
            video_op_for(&d, Some(&source), &profile, Backend::Software, true)
        else {
            panic!("expected an encode")
        };
        assert!(deinterlace && tonemap);
        assert_eq!((width, max_bitrate, bounds), (Some(1280), 4_000_000, None));
    }

    #[test]
    fn burned_subtitles_count_embedded_text_streams_and_keep_image_indices() {
        let mut d = decision(encode(4_000_000, None), StreamAction::Copy);
        d.subtitle = SubtitleDelivery::BurnIn;
        let mut external = stream(5, StreamKind::Subtitle, "subrip");
        external.external_path = Some("/elsewhere/film.srt".into());
        let media = info(vec![
            video(1920, 1080),
            stream(2, StreamKind::Subtitle, "subrip"),
            stream(3, StreamKind::Subtitle, "hdmv_pgs_subtitle"),
            stream(4, StreamKind::Subtitle, "ass"),
            external,
        ]);
        assert_eq!(
            subtitle_op_for(&d, Some(3), &media, &[]).unwrap(),
            SubtitleOp::BurnImage { index: 3 }
        );
        assert_eq!(
            subtitle_op_for(&d, Some(4), &media, &[]).unwrap(),
            SubtitleOp::BurnText { index: 2 }
        );
        assert!(matches!(subtitle_op_for(&d, Some(9), &media, &[]), Err(Error::NotFound)));
        // A sidecar outside the library roots is refused.
        assert!(subtitle_op_for(&d, Some(5), &media, &["/library".into()]).is_err());
        assert_eq!(subtitle_op_for(&d, None, &media, &[]).unwrap(), SubtitleOp::None);
        d.subtitle = SubtitleDelivery::None;
        assert_eq!(subtitle_op_for(&d, Some(4), &media, &[]).unwrap(), SubtitleOp::None);
    }

    #[test]
    fn the_top_bitrate_falls_back_to_the_file_or_a_default() {
        let media = info(Vec::new());
        assert_eq!(
            top_bitrate(&decision(encode(3_000_000, None), StreamAction::Copy), &media),
            3_000_000
        );
        assert_eq!(
            top_bitrate(&decision(StreamAction::Copy, StreamAction::Copy), &media),
            8_000_000
        );
        let audio_only = decision(
            StreamAction::Drop,
            StreamAction::Transcode { codec: "aac".into(), bitrate: 160_000, width: None },
        );
        assert_eq!(top_bitrate(&audio_only, &media), 160_000);
        let unknown = MediaInfo { bitrate: None, ..info(Vec::new()) };
        assert_eq!(
            top_bitrate(&decision(StreamAction::Drop, StreamAction::Copy), &unknown),
            192_000
        );
        assert_eq!(
            top_bitrate(&decision(StreamAction::Copy, StreamAction::Copy), &unknown),
            6_000_000
        );
    }

    fn h264(width: u32) -> VideoOp {
        VideoOp::Encode {
            codec: VideoCodec::H264,
            width: Some(width),
            max_bitrate: 4_000_000,
            max_frame_rate: None,
            bounds: None,
            height: None,
            eyes: None,
            deinterlace: false,
            tonemap: false,
        }
    }

    #[test]
    fn a_second_level_only_for_plain_h264_encodes_that_fit_the_source() {
        let source = video(1920, 1080);
        let op = h264(1280);
        let base = || LadderInput {
            backend: Backend::Nvenc,
            software_ladder: false,
            video_op: &op,
            subtitle_op: &SubtitleOp::None,
            max_bitrate: 4_500_000,
            source: Some(&source),
            top_width: Some(1280),
        };
        assert_eq!(
            ladder_rendition(base()),
            Some(Rendition { name: "1".into(), width: Some(640), max_bitrate: 1_500_000 })
        );
        // Software encoders only where the machine allows two.
        assert_eq!(ladder_rendition(LadderInput { backend: Backend::Software, ..base() }), None);
        assert!(
            ladder_rendition(LadderInput {
                backend: Backend::Software,
                software_ladder: true,
                ..base()
            })
            .is_some()
        );
        assert_eq!(
            ladder_rendition(LadderInput {
                subtitle_op: &SubtitleOp::BurnText { index: 0 },
                ..base()
            }),
            None
        );
        assert_eq!(ladder_rendition(LadderInput { max_bitrate: 900_000, ..base() }), None);
        assert_eq!(ladder_rendition(LadderInput { video_op: &VideoOp::Copy, ..base() }), None);
        let mut hdr = video(1920, 1080);
        hdr.hdr = Some(mbl_probe::HdrKind::Hdr10);
        assert_eq!(ladder_rendition(LadderInput { source: Some(&hdr), ..base() }), None);
        let mut fast = video(1920, 1080);
        fast.frame_rate = Some(120.0);
        assert_eq!(ladder_rendition(LadderInput { source: Some(&fast), ..base() }), None);
        // Wider than the source, or too tall for its level.
        let narrow = video(1024, 576);
        assert_eq!(ladder_rendition(LadderInput { source: Some(&narrow), ..base() }), None);
        let tall = video(1280, 1024);
        assert_eq!(ladder_rendition(LadderInput { source: Some(&tall), ..base() }), None);
    }

    #[test]
    fn cast_and_copied_video_start_at_the_head_and_others_at_the_resume_segment() {
        let base = SegmentInput {
            generated_playlist: false,
            is_video_copy: false,
            video_encoded: true,
            adaptive: false,
            cast: false,
            start_ms: 600_000,
            duration_ms: 3_600_000,
        };
        // Encoded video for a browser or an app: short segments, so a seek plays again soon.
        let web = segment_plan(SegmentInput { ..base });
        assert_eq!((web.segment_secs, web.target_duration), (2, 2));
        assert!(!web.fast_start_segments);
        assert_eq!(web.initial_segment, web.resume_segment);
        assert_eq!(web.resume_segment, 300);
        assert_eq!(web.initial_start_ms, 600_000);

        // Encoded audio with no video (or copied video) keeps 6 s, with the short first two.
        let audio = segment_plan(SegmentInput { video_encoded: false, ..base });
        assert_eq!(audio.segment_secs, DEFAULT_SEGMENT_SECS);
        assert!(audio.fast_start_segments);
        assert_eq!(
            audio.initial_start_ms,
            mbl_stream::hls::segment_start_ms_full(
                audio.resume_segment,
                DEFAULT_SEGMENT_SECS,
                true
            )
        );
        let encoded_cast = segment_plan(SegmentInput { cast: true, ..base });
        assert_eq!(encoded_cast.segment_secs, DEFAULT_SEGMENT_SECS);

        let cast_copy = segment_plan(SegmentInput {
            is_video_copy: true,
            video_encoded: false,
            cast: true,
            ..base
        });
        assert!(!cast_copy.fast_start_segments);
        assert_eq!(cast_copy.target_duration, 10);
        assert_eq!((cast_copy.initial_segment, cast_copy.initial_start_ms), (0, 0));
        assert_eq!(cast_copy.resume_segment, 100);

        let generated = segment_plan(SegmentInput {
            generated_playlist: true,
            is_video_copy: true,
            cast: true,
            ..base
        });
        assert_eq!(generated.initial_segment, 0);

        let cast_ladder = segment_plan(SegmentInput { adaptive: true, cast: true, ..base });
        assert_eq!(cast_ladder.initial_segment, 0);
        assert_eq!(cast_ladder.resume_segment, 100);

        // A resume point past the end is held to the last millisecond for copied video.
        let past = segment_plan(SegmentInput {
            is_video_copy: true,
            video_encoded: false,
            start_ms: 9_000_000,
            ..base
        });
        assert_eq!(past.resume_segment, (3_599_999 / 6_000) as u32);
        assert_eq!(past.initial_segment, past.resume_segment);
    }

    #[test]
    fn the_master_lists_the_lower_level_first_with_scaled_heights() {
        let source = video(1920, 1080);
        let renditions = vec![
            Rendition { name: "0".into(), width: Some(1280), max_bitrate: 4_000_000 },
            Rendition { name: "1".into(), width: Some(640), max_bitrate: 1_500_000 },
        ];
        let input = || MasterInput {
            source: Some(&source),
            is_video_copy: false,
            copied_height: Some(1080),
            encoded_height: None,
            adaptive: true,
            audio_bitrate: 192_000,
            video_codec: Some("h264".into()),
            audio_codec: Some("aac".into()),
        };
        let variants = master_variants(&renditions, input());
        assert_eq!(variants.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["1", "0"]);
        assert_eq!(variants[0].height, Some(360));
        assert_eq!(variants[1].height, Some(720));
        assert_eq!(variants[1].bandwidth, 4_192_000);

        let single = master_variants(&renditions[..1], MasterInput { adaptive: false, ..input() });
        assert_eq!(single[0].bandwidth, 4_000_000);
        let copied =
            master_variants(&renditions[..1], MasterInput { is_video_copy: true, ..input() });
        assert_eq!(copied[0].height, Some(1080));
    }

    #[test]
    fn announced_codecs_follow_the_decision() {
        let src = video(1920, 1080);
        let ac3 = stream(1, StreamKind::Audio, "ac3");
        let copy = decision(StreamAction::Copy, StreamAction::Copy);
        assert_eq!(announced_video_codec(&copy, Some(&src)).as_deref(), Some("h264"));
        assert_eq!(announced_audio_codec(&copy, Some(&ac3)).as_deref(), Some("ac3"));
        assert_eq!(announced_audio_bitrate(&copy, Some(&ac3)), 384_000);
        assert_eq!(announced_audio_codec(&copy, None), None);
        let aac = StreamAction::Transcode { codec: "aac".into(), bitrate: 128_000, width: None };
        let enc = decision(encode(2_000_000, None), aac);
        assert_eq!(announced_video_codec(&enc, Some(&src)).as_deref(), Some("h264"));
        assert_eq!(announced_audio_codec(&enc, Some(&ac3)).as_deref(), Some("aac"));
        assert_eq!(announced_audio_bitrate(&enc, Some(&ac3)), 128_000);
        assert_eq!(
            announced_video_codec(&decision(StreamAction::Drop, StreamAction::Copy), None),
            None
        );
    }
}

#[cfg(test)]
mod start_helper_tests {
    use super::*;

    #[test]
    fn a_film_too_heavy_for_the_connection_to_its_node_is_limited() {
        const M: u64 = 1_000_000;
        assert_eq!(node_limit(900 * M, 80 * M), None);
        assert_eq!(node_limit(12 * M, 8 * M), None);
        assert_eq!(node_limit(11 * M, 8 * M), Some(4 * M));
        assert_eq!(node_limit(13 * M, 25 * M), Some(8 * M));
        assert_eq!(node_limit(M / 2, 25 * M), Some(M), "the lowest there is");
        assert_eq!(node_limit(M / 2, M / 2), None, "nothing to win");
    }

    fn info(container: &str) -> MediaInfo {
        serde_json::from_value(serde_json::json!({
            "container": container,
            "durationMs": 0,
            "bitrate": null,
            "size": 0,
            "streams": [],
            "chapters": [],
        }))
        .unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn the_first_two_seconds_start_from_the_beginning() {
        assert_eq!(start_position(0), 0);
        assert_eq!(start_position(1_999), 0);
        assert_eq!(start_position(2_000), 2_000);
    }

    #[test]
    fn content_types_follow_the_delivery_and_the_audio_container() {
        assert_eq!(content_type(true, &info("mp3")), "application/vnd.apple.mpegurl");
        assert_eq!(content_type(false, &info("mp3")), "audio/mpeg");
        assert_eq!(content_type(false, &info("aac")), "audio/aac");
        assert_eq!(content_type(false, &info("mov,mp4,m4a")), "audio/mp4");
    }
}
