//! Live TV and channel management service.
//!
//! Handles tuner discovery (HDHomeRun), M3U playlist importing, streaming XMLTV EPG
//! parsing, live stream resolution with deinterlacing, recording scheduling with series
//! rules and tuner conflict detection, and virtual 24/7 linear channels.

use crate::StreamService;
use mbl_db::repo::{livetv, recordings, virtual_channels};
#[path = "live_profile.rs"]
mod profile;
#[path = "dvr_scheduler.rs"]
mod scheduler;
use crate::live_relay::LiveRelay;
use profile::LiveAccess;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::RwLock;

use mbl_core::ids::{
    ChannelId, ItemId, ProgramId, RecordingId, RecordingRuleId, TunerId, UserId, VirtualChannelId,
};
use mbl_core::livetv::{
    Channel, CreateTunerRequest, EpgGridChannel, EpgGridResponse, EpgProgram, LiveStreamInfo,
    Recording, RecordingRule, RecordingStatus, Tuner, TunerKind, TunerStatus, UpdateChannelRequest,
};
use mbl_core::plugins::{
    CreateVirtualChannelRequest, VirtualChannel, VirtualChannelItem, VirtualChannelMode,
    VirtualPlayhead,
};
use mbl_core::smart::SmartRules;
use mbl_core::{Error, Result, SessionId};
use mbl_db::Db;
use mbl_db::repo::livetv::EpgProgramInsert;
use quick_xml::events::Event;
use quick_xml::reader::Reader;

#[derive(Debug, Clone, PartialEq, Eq)]
enum LiveOwner {
    Client(SessionId),
    Recording(RecordingId),
}

#[derive(Debug, Clone)]
struct LiveLease {
    access: Option<LiveAccess>,
    owner: LiveOwner,
    relay: Option<Arc<LiveRelay>>,
    channel_id: ChannelId,
    tuner_id: Option<TunerId>,
    expires_at: i64,
}

/// Live TV management and playback coordinator.
#[derive(Debug, Clone)]
pub struct LiveTvService {
    db: Arc<Db>,
    pub(super) dvr: Option<crate::dvr::Dvr>,
    pub(super) jobs: Option<mbl_jobs::JobQueue>,
    stream: StreamService,
    closed: Arc<AtomicBool>,
    client: reqwest::Client,
    /// In-memory counter for active streams per tuner to enforce tuner concurrency limits.
    active_tuner_streams: Arc<RwLock<HashMap<String, LiveLease>>>,
}

impl LiveTvService {
    pub fn new(db: Arc<Db>) -> Self {
        Self {
            dvr: None,
            jobs: None,
            stream: StreamService::new((*db).clone()),
            closed: Arc::default(),
            db,
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap_or_default(),
            active_tuner_streams: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn with_stream(mut self, stream: StreamService) -> Self {
        self.stream = stream;
        self
    }

    pub fn with_recordings(
        mut self,
        root: std::path::PathBuf,
        tools: Option<mbl_probe::FfTools>,
    ) -> Self {
        self.dvr = Some(crate::dvr::Dvr::new((*self.db).clone(), root, tools));
        self
    }

    /// Queue for looking through finished recordings (captions, ad breaks).
    pub fn with_jobs(mut self, jobs: mbl_jobs::JobQueue) -> Self {
        self.jobs = Some(jobs);
        self
    }

    pub fn with_recording_storage(mut self, policy: mbl_core::livetv::DvrStoragePolicy) -> Self {
        if let Some(dvr) = self.dvr.as_mut() {
            dvr.policy = policy;
        }
        self
    }

    pub async fn recording_storage_status(&self) -> Result<mbl_core::livetv::DvrStorageStatus> {
        Ok(self
            .dvr
            .as_ref()
            .ok_or_else(|| Error::Unavailable("DVR storage is not configured".into()))?
            .storage_status()
            .await)
    }

    pub async fn recording_storage_limit(&self) -> Result<u64> {
        let status = self.recording_storage_status().await?;
        if !status.can_start {
            return Err(Error::Unavailable(
                status.error.unwrap_or_else(|| "DVR storage unavailable".into()),
            ));
        }
        let available = status.available_bytes.unwrap_or(0).saturating_sub(status.min_free_bytes);
        let limit = status.max_recording_bytes.map_or(available, |max| max.min(available));
        // A recording alone may never outgrow the archive.
        let limit = status.archive_limit_bytes.map_or(limit, |max| max.min(limit));
        if limit == 0 {
            return Err(Error::Unavailable("DVR recording size limit is zero".into()));
        }
        Ok(limit)
    }

    pub async fn publish_recording(&self, id: RecordingId) -> Result<mbl_core::ItemId> {
        self.dvr
            .as_ref()
            .ok_or_else(|| Error::Unavailable("DVR storage is not configured".into()))?
            .publish(id)
            .await
    }

    /// Finalize an owned capture, preserving valid partial media after a source failure.
    pub async fn publish_recording_capture(
        &self,
        id: RecordingId,
        failure: Option<&str>,
    ) -> Result<mbl_core::ItemId> {
        let row = recordings::get_recording(&self.db, id).await?.ok_or(Error::NotFound)?;
        self.authorize_recording_job(&row).await?;
        self.dvr
            .as_ref()
            .ok_or_else(|| Error::Unavailable("DVR storage is not configured".into()))?
            .publish_capture(id, failure, Some(self))
            .await
    }

    pub async fn reconcile_recordings(&self) {
        if let Some(dvr) = &self.dvr {
            dvr.reconcile().await;
        }
    }

    pub async fn preview_recording_recovery(
        &self,
        actor: &mbl_core::Actor,
        id: RecordingId,
    ) -> Result<mbl_core::livetv::RecordingRecoveryPlan> {
        let row = self.authorize_recording_recovery(actor, id).await?;
        self.dvr
            .as_ref()
            .ok_or_else(|| Error::Unavailable("DVR storage is not configured".into()))?
            .preview_recovery(&row)
            .await
    }

    pub async fn recover_recording(
        &self,
        actor: &mbl_core::Actor,
        id: RecordingId,
    ) -> Result<Recording> {
        self.authorize_recording_recovery(actor, id).await?;
        self.dvr
            .as_ref()
            .ok_or_else(|| Error::Unavailable("DVR storage is not configured".into()))?
            .recover(actor, id, self)
            .await?;
        self.get_recording_for(actor, id).await
    }

    pub(crate) async fn authorize_recording_recovery(
        &self,
        caller: &mbl_core::Actor,
        id: RecordingId,
    ) -> Result<recordings::RecordingRow> {
        let caller = mbl_db::repo::access::actor_for_user(&self.db, caller.user_id)
            .await?
            .ok_or(Error::Forbidden)?;
        let row = recordings::get_recording(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !caller.is_admin && row.owner_id != Some(caller.user_id.0) {
            return Err(Error::NotFound);
        }
        self.authorize_recording_archive(&row).await?;
        Ok(row)
    }

    pub(crate) async fn authorize_recording_archive(
        &self,
        row: &recordings::RecordingRow,
    ) -> Result<()> {
        let owner = row.owner_id.map(UserId).ok_or(Error::Forbidden)?;
        let owner =
            mbl_db::repo::access::actor_for_user(&self.db, owner).await?.ok_or(Error::Forbidden)?;
        let library = row.library_id.map(mbl_core::LibraryId).ok_or(Error::Forbidden)?;
        if !owner.can_access_library(library)
            || !owner.can_view_rating(row.content_rating.as_deref())
        {
            return Err(Error::Forbidden);
        }
        if owner.content_rating_ceiling.is_some()
            && (row.start_time != row.program_start_time || row.end_time != row.program_end_time)
        {
            return Err(Error::Forbidden);
        }
        if let Some(id) = row.program_id
            && let Some(program) = livetv::get_epg_program(&self.db, ProgramId(id)).await?
            && (program.channel_id != row.channel_id
                || program.start_time != row.program_start_time
                || program.end_time != row.program_end_time
                || !program.title.eq_ignore_ascii_case(&row.title)
                || scheduler::rating_access_level(program.rating.as_deref())
                    > scheduler::rating_access_level(row.content_rating.as_deref())
                || !owner.can_view_rating(program.rating.as_deref()))
        {
            return Err(Error::Forbidden);
        }
        Ok(())
    }
    pub fn db(&self) -> &Db {
        &self.db
    }

    // -----------------------------------------------------------------------
    // Tuners
    // -----------------------------------------------------------------------

    pub async fn list_tuners(&self) -> Result<Vec<Tuner>> {
        let rows = livetv::list_tuners(&self.db).await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let status = match r.status.as_str() {
                    "online" => TunerStatus::Online,
                    "scanning" => TunerStatus::Scanning,
                    _ => TunerStatus::Offline,
                };
                Tuner {
                    id: TunerId(r.id),
                    name: r.name,
                    kind: match r.kind.as_str() {
                        "m3u" => TunerKind::M3u,
                        _ => TunerKind::Hdhomerun,
                    },
                    url: r.url,
                    status,
                    tuner_count: u32::try_from(r.tuner_count).unwrap_or(0),
                    created_at: r.created_at,
                    updated_at: r.updated_at,
                }
            })
            .collect())
    }

    pub async fn add_tuner(&self, req: CreateTunerRequest) -> Result<Tuner> {
        let kind_str = match req.kind {
            TunerKind::Hdhomerun => "hdhomerun",
            TunerKind::M3u => "m3u",
        };

        let tuner_count = req.tuner_count.unwrap_or(2);
        let id = livetv::create_tuner(&self.db, &req.name, kind_str, &req.url, tuner_count).await?;

        // If HDHomeRun, optionally fetch lineup immediately
        if matches!(req.kind, TunerKind::Hdhomerun) {
            let _ = self.sync_hdhomerun_lineup(id, &req.url).await;
        }

        self.get_tuner(id).await
    }

    pub async fn get_tuner(&self, id: TunerId) -> Result<Tuner> {
        let row = livetv::get_tuner(&self.db, id).await?.ok_or(Error::NotFound)?;

        Ok(Tuner {
            id: TunerId(row.id),
            name: row.name,
            kind: match row.kind.as_str() {
                "m3u" => TunerKind::M3u,
                _ => TunerKind::Hdhomerun,
            },
            url: row.url,
            status: match row.status.as_str() {
                "online" => TunerStatus::Online,
                "scanning" => TunerStatus::Scanning,
                _ => TunerStatus::Offline,
            },
            tuner_count: u32::try_from(row.tuner_count).unwrap_or(0),
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }

    pub async fn delete_tuner(&self, id: TunerId) -> Result<bool> {
        let deleted = livetv::delete_tuner(&self.db, id).await?;
        if deleted {
            let ids: Vec<_> = self
                .active_tuner_streams
                .read()
                .await
                .iter()
                .filter(|(_, l)| l.tuner_id == Some(id))
                .map(|(id, _)| id.clone())
                .collect();
            for id in ids {
                self.release_internal(&id).await;
            }
        }
        Ok(deleted)
    }

    /// Discovers HDHomeRun tuners on the local network via UDP broadcast, or via direct inspect.
    pub async fn discover_hdhomerun(&self) -> Result<Vec<CreateTunerRequest>> {
        let mut discovered = Vec::new();

        // HDHomeRun UDP broadcast discovery packet
        let socket = tokio::net::UdpSocket::bind("0.0.0.0:0").await;
        if let Ok(s) = socket {
            let _ = s.set_broadcast(true);
            let packet = [0x00, 0x02, 0x00, 0x01, 0x01, 0x02];
            let _ = s.send_to(&packet, "255.255.255.255:65001").await;

            // Wait briefly for responses
            let mut buf = [0u8; 1024];
            let timeout = tokio::time::sleep(std::time::Duration::from_millis(500));
            tokio::pin!(timeout);

            loop {
                tokio::select! {
                    res = s.recv_from(&mut buf) => {
                        if let Ok((len, addr)) = res
                            && len >= 8
                        {
                            let ip = addr.ip().to_string();
                            let base_url = format!("http://{ip}");
                            if let Ok(info) = self.inspect_hdhomerun(&base_url).await {
                                discovered.push(info);
                            }
                        }
                    }
                    _ = &mut timeout => {
                        break;
                    }
                }
            }
        }

        Ok(discovered)
    }

    pub async fn inspect_hdhomerun(&self, base_url: &str) -> Result<CreateTunerRequest> {
        let trimmed = base_url.trim_end_matches('/');
        let url = format!("{trimmed}/discover.json");
        let res = self.client.get(&url).send().await.map_err(Error::internal)?;

        let val: serde_json::Value = res.json().await.map_err(Error::internal)?;

        let name = val["FriendlyName"].as_str().unwrap_or("HDHomeRun Tuner").to_string();
        let tuner_count = val["TunerCount"].as_u64().and_then(|c| u32::try_from(c).ok());

        Ok(CreateTunerRequest {
            name,
            kind: TunerKind::Hdhomerun,
            url: trimmed.to_string(),
            tuner_count,
        })
    }

    pub async fn sync_hdhomerun_lineup(&self, tuner_id: TunerId, base_url: &str) -> Result<u32> {
        let trimmed = base_url.trim_end_matches('/');
        let url = format!("{trimmed}/lineup.json");
        let res = self.client.get(&url).send().await.map_err(Error::internal)?;

        let channels: Vec<serde_json::Value> = res.json().await.map_err(Error::internal)?;

        let mut count = 0;
        for c in channels {
            let guide_number = c["GuideNumber"].as_str().unwrap_or("0");
            let guide_name = c["GuideName"].as_str().unwrap_or("Channel");
            let stream_url = match c["URL"].as_str() {
                Some(u) => u.to_string(),
                None => format!("{trimmed}/auto/v{guide_number}"),
            };

            livetv::upsert_channel(
                &self.db,
                Some(tuner_id),
                guide_number,
                guide_name,
                None,
                None,
                &stream_url,
                Some(guide_number),
                false,
            )
            .await?;
            count += 1;
        }

        livetv::auto_map_channels_to_epg(&self.db).await?;
        Ok(count)
    }

    // -----------------------------------------------------------------------
    // M3U Playlist Parsing & Import
    // -----------------------------------------------------------------------

    pub async fn import_m3u(&self, tuner_name: &str, content: &str) -> Result<TunerId> {
        if content.len() > 50 * 1024 * 1024 {
            return Err(Error::Validation(
                "M3U playlist exceeds maximum size limit (50 MB)".into(),
            ));
        }

        let tuner_id = livetv::create_tuner(
            &self.db,
            tuner_name,
            "m3u",
            "file://playlist.m3u",
            4, // Default to 4 concurrent streams for M3U playlists
        )
        .await?;

        let parsed = parse_m3u_entries(content);
        for item in parsed {
            livetv::upsert_channel(
                &self.db,
                Some(tuner_id),
                &item.channel_number,
                &item.name,
                item.callsign.as_deref(),
                item.logo_url.as_deref(),
                &item.stream_url,
                item.epg_channel_id.as_deref(),
                false,
            )
            .await?;
        }

        livetv::auto_map_channels_to_epg(&self.db).await?;
        Ok(tuner_id)
    }

    // -----------------------------------------------------------------------
    // Streaming XMLTV Parser & Import
    // -----------------------------------------------------------------------

    pub async fn import_xmltv(&self, xml_bytes: &[u8]) -> Result<u32> {
        if xml_bytes.len() > 50 * 1024 * 1024 {
            return Err(Error::Validation(
                "XMLTV guide data exceeds maximum size limit (50 MB)".into(),
            ));
        }

        let programs = parse_xmltv_streaming(xml_bytes)?;
        let count = livetv::batch_upsert_epg_programs(&self.db, &programs).await?;
        livetv::auto_map_channels_to_epg(&self.db).await?;
        Ok(count)
    }

    // -----------------------------------------------------------------------
    // Channels
    // -----------------------------------------------------------------------

    pub async fn list_channels(&self, include_hidden: bool) -> Result<Vec<Channel>> {
        let rows = livetv::list_channels(&self.db, include_hidden).await?;
        let now = mbl_core::time::now_ms();
        let mut channels = Vec::new();

        for r in rows {
            let (curr, next) =
                livetv::get_current_and_next_program(&self.db, ChannelId(r.id), now).await?;
            channels.push(row_to_channel(
                r,
                curr.map(row_to_epg_program),
                next.map(row_to_epg_program),
            ));
        }

        Ok(channels)
    }

    pub async fn get_channel(&self, id: ChannelId) -> Result<Channel> {
        let row = livetv::get_channel(&self.db, id).await?.ok_or(Error::NotFound)?;
        let now = mbl_core::time::now_ms();
        let (curr, next) = livetv::get_current_and_next_program(&self.db, id, now).await?;
        Ok(row_to_channel(row, curr.map(row_to_epg_program), next.map(row_to_epg_program)))
    }

    pub async fn update_channel(
        &self,
        id: ChannelId,
        req: UpdateChannelRequest,
    ) -> Result<Channel> {
        if req.name.as_deref().is_some_and(|n| n.trim().is_empty() || n.len() > 200)
            || req.channel_number.as_deref().is_some_and(|n| n.trim().is_empty() || n.len() > 32)
        {
            return Err(Error::Validation("channel name and number must not be empty".into()));
        }
        livetv::update_channel(
            &self.db,
            id,
            req.name.as_deref(),
            req.channel_number.as_deref(),
            // An empty guide ID unlinks the channel from the guide.
            req.epg_channel_id.as_ref().map(|s| Some(s.trim()).filter(|s| !s.is_empty())),
            req.is_favorite,
            req.is_hidden,
        )
        .await?;

        self.get_channel(id).await
    }

    pub async fn delete_channel(&self, id: ChannelId) -> Result<bool> {
        let deleted = livetv::delete_channel(&self.db, id).await?;
        if deleted {
            let ids: Vec<_> = self
                .active_tuner_streams
                .read()
                .await
                .iter()
                .filter(|(_, l)| l.channel_id == id)
                .map(|(id, _)| id.clone())
                .collect();
            for id in ids {
                self.release_internal(&id).await;
            }
        }
        Ok(deleted)
    }

    // -----------------------------------------------------------------------
    // EPG Grid
    // -----------------------------------------------------------------------

    pub async fn get_epg_grid(
        &self,
        start_time: i64,
        end_time: i64,
        include_hidden: bool,
    ) -> Result<EpgGridResponse> {
        let channels = self.list_channels(include_hidden).await?;
        let now = mbl_core::time::now_ms();

        let start_time_ms =
            if start_time < 10_000_000_000 { start_time * 1000 } else { start_time };
        let end_time_ms = if end_time < 10_000_000_000 { end_time * 1000 } else { end_time };

        let mut grid_channels = Vec::new();

        for mut channel in channels {
            let prog_rows =
                livetv::get_programs_for_channel(&self.db, channel.id, start_time_ms, end_time_ms)
                    .await?;
            let mut programs: Vec<EpgProgram> =
                prog_rows.into_iter().map(row_to_epg_program).collect();

            // If it's a virtual channel and has no EPG programs, generate synthetic programs on the fly
            if channel.is_virtual && programs.is_empty() {
                programs =
                    self.generate_synthetic_epg(channel.id, start_time_ms, end_time_ms).await;
            }

            if channel.current_program.is_none() {
                channel.current_program =
                    programs.iter().find(|p| p.start_time <= now && p.end_time > now).cloned();
            }

            if channel.next_program.is_none() {
                channel.next_program = programs.iter().find(|p| p.start_time >= now).cloned();
            }

            grid_channels.push(EpgGridChannel { channel, programs });
        }

        Ok(EpgGridResponse { start_time, end_time, channels: grid_channels })
    }

    pub async fn search_guide(
        &self,
        query: &str,
        start_time: Option<i64>,
        end_time: Option<i64>,
        limit: u32,
    ) -> Result<Vec<EpgProgram>> {
        let start = start_time.map(|t| if t < 10_000_000_000 { t * 1000 } else { t });
        let end = end_time.map(|t| if t < 10_000_000_000 { t * 1000 } else { t });

        let rows = livetv::search_epg(&self.db, query, start, end, limit).await?;
        Ok(rows.into_iter().map(row_to_epg_program).collect())
    }

    // -----------------------------------------------------------------------
    // Live Playback Engine
    // -----------------------------------------------------------------------

    pub async fn resolve_live_stream(
        &self,
        owner: SessionId,
        channel_id: ChannelId,
        renew: Option<&str>,
    ) -> Result<LiveStreamInfo> {
        if self.closed.load(Ordering::Acquire) {
            return Err(Error::Unavailable("live TV is shutting down".into()));
        }
        let channel = self.get_channel(channel_id).await?;
        if channel.is_virtual
            || !(channel.stream_url.starts_with("http://")
                || channel.stream_url.starts_with("https://"))
        {
            return Err(Error::Validation(
                "live relay requires an HTTP or HTTPS tuner source".into(),
            ));
        }
        let access_ends_at;
        let id = if let Some(id) = renew {
            let lease = {
                let leases = self.active_tuner_streams.read().await;
                let lease = leases.get(id).ok_or(Error::NotFound)?;
                if lease.owner != LiveOwner::Client(owner)
                    || lease.channel_id != channel_id
                    || lease.expires_at <= mbl_core::time::now_ms()
                {
                    return Err(Error::NotFound);
                }
                lease.clone()
            };
            if let Err(error) = self.check_live_lease(&lease).await {
                self.release_internal(id).await;
                return Err(error);
            }
            access_ends_at = lease.access.as_ref().and_then(|a| a.program.map(|p| p.1));
            let relay = lease.relay.ok_or(Error::NotFound)?;
            if relay.failed().await {
                self.release_internal(id).await;
                return Err(Error::Unavailable("live encoder failed".into()));
            }
            let mut leases = self.active_tuner_streams.write().await;
            let lease = leases.get_mut(id).ok_or(Error::NotFound)?;
            if lease.expires_at <= mbl_core::time::now_ms() {
                return Err(Error::NotFound);
            }
            lease.expires_at =
                (mbl_core::time::now_ms() + 45_000).min(access_ends_at.unwrap_or(i64::MAX));
            id.to_owned()
        } else {
            let access = self.live_access(owner, &channel).await?;
            access_ends_at = access.program.map(|p| p.1);
            let id = self
                .reserve(
                    LiveOwner::Client(owner),
                    &channel,
                    (mbl_core::time::now_ms() + 45_000).min(access_ends_at.unwrap_or(i64::MAX)),
                    Some(access),
                )
                .await?;
            let mut candidate =
                LiveCandidate { service: self.clone(), id: Some(id.clone()), relay: None };
            let started: Result<()> = async {
                let manager = self
                    .stream
                    .hls_manager()
                    .ok_or_else(|| Error::Unavailable("live encoder is not configured".into()))?;
                let capacity = manager.reserve_video_capacity().await?;
                let lease = self
                    .active_tuner_streams
                    .read()
                    .await
                    .get(&id)
                    .cloned()
                    .ok_or(Error::NotFound)?;
                self.check_live_lease(&lease).await?;
                let relay = {
                    // Publish the child while holding the same lock used by shutdown's snapshot.
                    // A cancelled/shutting-down request must never spawn an unowned late child.
                    let mut leases = self.active_tuner_streams.write().await;
                    if self.closed.load(Ordering::Acquire) {
                        return Err(Error::Unavailable("live TV is shutting down".into()));
                    }
                    let lease = leases.get_mut(&id).ok_or(Error::NotFound)?;
                    let relay = LiveRelay::spawn(
                        self.stream.ffmpeg_bin(),
                        manager.config().transcode_dir.join("live").as_std_path(),
                        &channel.stream_url,
                        capacity,
                        access_ends_at
                            .map(|end| end.saturating_sub(mbl_core::time::now_ms()).max(1)),
                    )?;
                    candidate.relay = Some(relay.clone());
                    lease.relay = Some(relay.clone());
                    relay
                };
                relay.prepare().await?;
                self.check_live_lease(&lease).await?;
                let mut leases = self.active_tuner_streams.write().await;
                if self.closed.load(Ordering::Acquire) {
                    return Err(Error::Unavailable("live TV is shutting down".into()));
                }
                let lease = leases.get_mut(&id).ok_or(Error::NotFound)?;
                if lease.expires_at <= mbl_core::time::now_ms() {
                    return Err(Error::NotFound);
                }
                lease.expires_at =
                    (mbl_core::time::now_ms() + 45_000).min(access_ends_at.unwrap_or(i64::MAX));
                Ok(())
            }
            .await;
            if let Err(error) = started {
                candidate.abort().await;
                return Err(error);
            }
            candidate.id = None;
            candidate.relay = None;
            id
        };
        Ok(LiveStreamInfo {
            access_ends_at,
            expires_at: self
                .active_tuner_streams
                .read()
                .await
                .get(&id)
                .ok_or(Error::NotFound)?
                .expires_at,
            stream_url: format!("/api/v1/stream/live/{id}/index.m3u8"),
            session_id: id,
            channel_id,
            channel_name: channel.name,
            is_deinterlacing_required: false,
            target_format: "hls".into(),
        })
    }

    async fn reserve(
        &self,
        owner: LiveOwner,
        channel: &Channel,
        expires_at: i64,
        access: Option<LiveAccess>,
    ) -> Result<String> {
        self.maintain().await;
        let capacity = if let Some(id) = channel.tuner_id {
            Some(self.get_tuner(id).await?.tuner_count as usize)
        } else {
            None
        };
        let mut leases = self.active_tuner_streams.write().await;
        // Serialize against deletion after an earlier channel/tuner lookup.
        self.get_channel(channel.id).await?;
        if self.closed.load(Ordering::Acquire) {
            return Err(Error::Unavailable("live TV is shutting down".into()));
        }
        if let Some(capacity) = capacity
            && leases.values().filter(|l| l.tuner_id == channel.tuner_id).count() >= capacity
        {
            return Err(Error::Conflict("all tuners are in use by live TV or DVR".into()));
        }
        if matches!(owner, LiveOwner::Client(_))
            && leases.values().filter(|l| l.owner == owner).count() >= 8
        {
            return Err(Error::Conflict("too many live streams".into()));
        }
        let id = mbl_auth::new_token()?.value;
        leases.insert(
            id.clone(),
            LiveLease {
                access,
                owner,
                relay: None,
                channel_id: channel.id,
                tuner_id: channel.tuner_id,
                expires_at,
            },
        );
        Ok(id)
    }

    pub async fn release_live_stream(
        &self,
        owner: SessionId,
        channel_id: ChannelId,
        id: &str,
    ) -> Result<()> {
        {
            let leases = self.active_tuner_streams.read().await;
            if let Some(lease) = leases.get(id)
                && (lease.owner != LiveOwner::Client(owner) || lease.channel_id != channel_id)
            {
                return Err(Error::NotFound);
            }
        }
        self.release_internal(id).await;
        Ok(())
    }

    async fn release_internal(&self, id: &str) {
        let relay = {
            let mut leases = self.active_tuner_streams.write().await;
            if let Some(lease) = leases.get_mut(id) {
                lease.expires_at = 0;
                lease.relay.clone()
            } else {
                return;
            }
        };
        if let Some(relay) = relay {
            relay.shutdown().await;
        }
        self.active_tuner_streams.write().await.remove(id);
    }

    pub async fn live_file(&self, id: &str, filename: &str) -> Result<std::path::PathBuf> {
        let lease = {
            let leases = self.active_tuner_streams.read().await;
            let lease = leases.get(id).ok_or(Error::NotFound)?;
            if lease.expires_at <= mbl_core::time::now_ms() {
                return Err(Error::NotFound);
            }
            lease.clone()
        };
        if let Err(error) = self.check_live_lease(&lease).await {
            self.release_internal(id).await;
            return Err(error);
        }
        let relay = lease.relay.ok_or(Error::NotFound)?;
        relay.file(filename).await
    }

    pub async fn reserve_recording(
        &self,
        id: RecordingId,
        channel_id: ChannelId,
        end_time: i64,
    ) -> Result<RecordingLease> {
        let channel = self.get_channel(channel_id).await?;
        let key = self
            .reserve(LiveOwner::Recording(id), &channel, end_time.saturating_add(30_000), None)
            .await?;
        Ok(RecordingLease { service: self.clone(), key })
    }

    pub async fn maintain(&self) {
        let leases: Vec<_> = self
            .active_tuner_streams
            .read()
            .await
            .iter()
            .map(|(id, l)| (id.clone(), l.clone()))
            .collect();
        for (id, lease) in leases {
            let failed = if let Some(relay) = &lease.relay { relay.failed().await } else { false };
            let denied = self.check_live_lease(&lease).await.is_err();
            let expired = {
                let mut leases = self.active_tuner_streams.write().await;
                if let Some(current) = leases.get_mut(&id) {
                    if failed || denied || current.expires_at <= mbl_core::time::now_ms() {
                        current.expires_at = 0;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            if expired {
                self.release_internal(&id).await;
            }
        }
        if let Some(manager) = self.stream.hls_manager() {
            let mut live: Vec<_> = self
                .active_tuner_streams
                .read()
                .await
                .iter()
                .filter(|(_, l)| l.relay.is_some())
                .map(|(id, l)| (l.expires_at, id.clone()))
                .collect();
            live.sort();
            for (_, id) in live {
                if manager.temp_usage_bytes().await <= manager.config().temp_quota_bytes {
                    break;
                }
                tracing::warn!(session_id = %id, "stopping live HLS to enforce transcode quota");
                self.release_internal(&id).await;
            }
        }
    }

    pub async fn shutdown(&self) {
        self.closed.store(true, Ordering::Release);
        let ids: Vec<_> = self.active_tuner_streams.read().await.keys().cloned().collect();
        for id in ids {
            self.release_internal(&id).await;
        }
    }

    // -----------------------------------------------------------------------
    // Virtual 24/7 Channels
    // -----------------------------------------------------------------------

    pub async fn create_virtual_channel(
        &self,
        req: CreateVirtualChannelRequest,
    ) -> Result<VirtualChannel> {
        let mode_str = req.mode.as_str();
        if req.name.trim().is_empty() || req.channel_number.trim().is_empty() {
            return Err(Error::Validation("A virtual channel needs a name and a number".into()));
        }
        let rules = req.rules.clone().map(channel_rules).transpose()?;
        let items = match &rules {
            Some(rules) => {
                let items = self.items_from_rules(rules, req.mode, &req.channel_number).await?;
                if items.is_empty() {
                    return Err(Error::Validation(
                        "No playable films or episodes match these choices".into(),
                    ));
                }
                items
            }
            None => {
                let mut items = Vec::new();
                for item_id in &req.item_ids {
                    if let Some(item) = self.channel_item(*item_id).await? {
                        items.push(item);
                    }
                }
                if req.mode == VirtualChannelMode::Shuffle {
                    shuffle(&mut items, &req.channel_number);
                }
                items
            }
        };

        // Create the backing Channel entity so it appears in guide and playback APIs
        let stream_url = format!("/api/v1/livetv/channels/virtual/{}/stream", req.channel_number);
        let channel_id = livetv::upsert_channel(
            &self.db,
            None,
            &req.channel_number,
            &req.name,
            None,
            None,
            &stream_url,
            Some(&req.channel_number),
            true,
        )
        .await?;

        let source = rules.as_ref().map(|r| r.to_json());
        let id = virtual_channels::create_virtual_channel(
            &self.db,
            channel_id,
            &req.name,
            mode_str,
            &items,
            req.insert_commercials,
            source.as_deref(),
        )
        .await?;

        self.get_virtual_channel(id).await
    }

    /// Fill a channel that has rules again from its libraries (new titles join, removed ones
    /// leave). The playhead follows from the new total length.
    pub async fn refresh_virtual_channel(&self, id: VirtualChannelId) -> Result<VirtualChannel> {
        let vc = self.get_virtual_channel(id).await?;
        let Some(rules) = vc.rules.clone() else {
            return Err(Error::Validation(
                "This channel has a fixed list of titles; only channels made from a library can \
                 be refreshed"
                    .into(),
            ));
        };
        let channel = self.get_channel(vc.channel_id).await?;
        let items = self.items_from_rules(&rules, vc.mode, &channel.channel_number).await?;
        virtual_channels::set_virtual_channel_items(&self.db, id, &items).await?;
        self.get_virtual_channel(id).await
    }

    /// One title as a channel item, with its real length; `None` for a title without a playable
    /// file or a known length.
    async fn channel_item(&self, item_id: ItemId) -> Result<Option<VirtualChannelItem>> {
        let Some((title, duration_ms, path)) =
            virtual_channels::get_item_media_info(&self.db, item_id).await?
        else {
            return Ok(None);
        };
        let (Some(duration_ms), Some(path)) = (duration_ms.filter(|d| *d > 0), path) else {
            return Ok(None);
        };
        Ok(Some(VirtualChannelItem {
            item_id,
            title,
            duration_ms: duration_ms as u64,
            media_path: path,
        }))
    }

    /// The films and episodes `rules` find, in the rules' order (shuffled for `shuffle`).
    async fn items_from_rules(
        &self,
        rules: &SmartRules,
        mode: VirtualChannelMode,
        seed: &str,
    ) -> Result<Vec<VirtualChannelItem>> {
        let filter = mbl_db::repo::items::ItemFilter::everything();
        let ids = mbl_db::repo::smart::smart_ids(&self.db, &filter, rules).await?;
        let mut items = Vec::new();
        for id in ids {
            // A show or season airs as its episodes, in order.
            let episodes = virtual_channels::airable_items(&self.db, id).await?;
            for episode in episodes {
                if items.len() >= MAX_CHANNEL_ITEMS {
                    break;
                }
                if let Some(item) = self.channel_item(episode).await? {
                    items.push(item);
                }
            }
        }
        if mode == VirtualChannelMode::Shuffle {
            shuffle(&mut items, seed);
        }
        Ok(items)
    }

    pub async fn list_virtual_channels(&self) -> Result<Vec<VirtualChannel>> {
        let rows = virtual_channels::list_virtual_channels(&self.db).await?;
        Ok(rows.into_iter().map(row_to_virtual_channel).collect())
    }

    pub async fn get_virtual_channel(&self, id: VirtualChannelId) -> Result<VirtualChannel> {
        let row =
            virtual_channels::get_virtual_channel(&self.db, id).await?.ok_or(Error::NotFound)?;
        Ok(row_to_virtual_channel(row))
    }

    pub async fn delete_virtual_channel(&self, id: VirtualChannelId) -> Result<bool> {
        // The guide channel goes too (it cascades to the virtual channel).
        if let Ok(vc) = self.get_virtual_channel(id).await {
            let removed = virtual_channels::delete_virtual_channel(&self.db, id).await?;
            let _ = livetv::delete_channel(&self.db, vc.channel_id).await;
            return Ok(removed);
        }
        virtual_channels::delete_virtual_channel(&self.db, id).await
    }

    /// Calculates the active playhead for a virtual channel at `now_ms`.
    /// Zero CPU is consumed when not being actively played!
    pub async fn get_virtual_playhead(
        &self,
        id: VirtualChannelId,
        now_ms: i64,
    ) -> Result<VirtualPlayhead> {
        let vc = self.get_virtual_channel(id).await?;
        if vc.items.is_empty() {
            return Err(Error::NotFound);
        }

        let total_duration_ms: u64 = vc.items.iter().map(|i| i.duration_ms).sum();
        if total_duration_ms == 0 {
            return Err(Error::Validation("Virtual channel duration is 0".into()));
        }

        let loop_offset_ms = (now_ms.max(0) as u64) % total_duration_ms;

        let mut acc = 0u64;
        for (idx, item) in vc.items.iter().enumerate() {
            if loop_offset_ms < acc + item.duration_ms {
                let offset_secs = ((loop_offset_ms - acc) as f64) / 1000.0;
                let duration_secs = (item.duration_ms as f64) / 1000.0;
                let next_title = vc.items.get(idx + 1).map(|n| n.title.clone());
                let up_next = up_next(&vc.items, idx);
                let offset_ms = (loop_offset_ms - acc) as i64;

                return Ok(VirtualPlayhead {
                    channel_id: vc.channel_id,
                    channel_name: vc.name.clone(),
                    current_item_id: item.item_id,
                    current_title: item.title.clone(),
                    media_path: item.media_path.clone(),
                    offset_secs,
                    duration_secs,
                    next_title,
                    calculated_at: now_ms,
                    current_started_at: now_ms - offset_ms,
                    up_next,
                });
            }
            acc += item.duration_ms;
        }

        // Fallback to first item
        let first = &vc.items[0];
        Ok(VirtualPlayhead {
            channel_id: vc.channel_id,
            channel_name: vc.name.clone(),
            current_item_id: first.item_id,
            current_title: first.title.clone(),
            media_path: first.media_path.clone(),
            offset_secs: 0.0,
            duration_secs: (first.duration_ms as f64) / 1000.0,
            next_title: vc.items.get(1).map(|n| n.title.clone()),
            calculated_at: now_ms,
            current_started_at: now_ms,
            up_next: up_next(&vc.items, 0),
        })
    }

    /// Generates synthetic EPG schedule entries for virtual linear channels.
    async fn generate_synthetic_epg(
        &self,
        channel_id: ChannelId,
        start_time: i64,
        end_time: i64,
    ) -> Vec<EpgProgram> {
        let vcs = match self.list_virtual_channels().await {
            Ok(v) => v,
            Err(_) => return Vec::new(),
        };

        let vc = match vcs.into_iter().find(|v| v.channel_id == channel_id) {
            Some(v) => v,
            None => return Vec::new(),
        };

        if vc.items.is_empty() {
            return Vec::new();
        }

        let total_duration_ms: u64 = vc.items.iter().map(|i| i.duration_ms).sum();
        if total_duration_ms == 0 {
            return Vec::new();
        }

        let total_ms = total_duration_ms as i64;
        let mut programs = Vec::new();

        let mut loop_base = (start_time / total_ms) * total_ms;

        while loop_base < end_time {
            let mut acc = loop_base;
            for (idx, item) in vc.items.iter().enumerate() {
                let dur_ms = item.duration_ms as i64;
                let item_start = acc;
                let item_end = acc + dur_ms;

                if item_end > start_time && item_start < end_time {
                    programs.push(EpgProgram {
                        id: ProgramId((idx as i64) + 1_000_000),
                        channel_id: Some(channel_id),
                        epg_channel_id: format!("vc-{}", vc.id.0),
                        title: item.title.clone(),
                        description: Some(format!("Virtual Channel stream: {}", item.title)),
                        season_number: None,
                        episode_number: None,
                        start_time: item_start,
                        end_time: item_end,
                        icon_url: None,
                        rating: None,
                        genres: vec!["Linear".into()],
                        is_new: false,
                    });
                }
                acc += dur_ms;
            }
            loop_base += total_ms;
        }

        programs
    }
}

// ---------------------------------------------------------------------------
// Helpers & Parsers
// ---------------------------------------------------------------------------

/// Held by the DVR child for its full lifetime; cancellation also releases the tuner.
#[derive(Debug)]
pub struct RecordingLease {
    service: LiveTvService,
    key: String,
}
impl RecordingLease {
    pub async fn release(mut self) {
        self.service.release_internal(&self.key).await;
        self.key.clear();
    }
}
impl Drop for RecordingLease {
    fn drop(&mut self) {
        if !self.key.is_empty()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let service = self.service.clone();
            let key = self.key.clone();
            runtime.spawn(async move {
                service.release_internal(&key).await;
            });
        }
    }
}
struct LiveCandidate {
    service: LiveTvService,
    id: Option<String>,
    relay: Option<Arc<LiveRelay>>,
}
impl LiveCandidate {
    async fn abort(&mut self) {
        if let Some(id) = &self.id {
            self.service.release_internal(id).await;
        }
        if let Some(relay) = &self.relay {
            relay.shutdown().await;
        }
        self.id = None;
        self.relay = None;
    }
}
impl Drop for LiveCandidate {
    fn drop(&mut self) {
        if let Some(id) = self.id.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let service = self.service.clone();
            let relay = self.relay.take();
            runtime.spawn(async move {
                service.release_internal(&id).await;
                if let Some(relay) = relay {
                    relay.shutdown().await;
                }
            });
        }
    }
}

#[derive(Debug, Clone)]
pub struct ParsedM3uItem {
    pub channel_number: String,
    pub name: String,
    pub callsign: Option<String>,
    pub logo_url: Option<String>,
    pub stream_url: String,
    pub epg_channel_id: Option<String>,
}

pub fn parse_m3u_entries(content: &str) -> Vec<ParsedM3uItem> {
    let mut items = Vec::new();
    let mut current_name = String::new();
    let mut current_logo: Option<String> = None;
    let mut current_epg: Option<String> = None;
    let mut current_num: Option<String> = None;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if let Some(after) = trimmed.strip_prefix("#EXTINF:") {
            current_logo = None;
            current_epg = None;
            current_num = None;

            if let Some((attrs, name_part)) = after.split_once(',') {
                current_name = name_part.trim().to_string();

                if let Some(id) = extract_attr(attrs, "tvg-id") {
                    current_epg = Some(id);
                }
                if let Some(logo) = extract_attr(attrs, "tvg-logo") {
                    current_logo = Some(logo);
                }
                if let Some(chno) = extract_attr(attrs, "tvg-chno") {
                    current_num = Some(chno);
                }
            } else {
                current_name = after.trim().to_string();
            }
        } else if !trimmed.starts_with('#') {
            let stream_url = trimmed.to_string();
            let channel_number = current_num.unwrap_or_else(|| (items.len() + 1).to_string());
            let name = if current_name.is_empty() {
                format!("Channel {channel_number}")
            } else {
                current_name.clone()
            };

            items.push(ParsedM3uItem {
                channel_number,
                name,
                callsign: None,
                logo_url: current_logo,
                stream_url,
                epg_channel_id: current_epg,
            });

            current_name.clear();
            current_logo = None;
            current_epg = None;
            current_num = None;
        }
    }

    items
}

fn extract_attr(haystack: &str, attr: &str) -> Option<String> {
    let key = format!("{attr}=\"");
    if let Some(pos) = haystack.find(&key) {
        let rest = &haystack[pos + key.len()..];
        if let Some(end) = rest.find('"') {
            return Some(rest[..end].to_string());
        }
    }
    None
}

/// Streaming XMLTV parser using `quick-xml`.
/// Reads `<channel>` and `<programme>` elements without full in-memory DOM allocations.
pub fn parse_xmltv_streaming(xml_bytes: &[u8]) -> Result<Vec<EpgProgramInsert>> {
    let mut reader = Reader::from_reader(xml_bytes);
    reader.config_mut().trim_text(true);

    let mut buf = Vec::new();
    let mut programs = Vec::new();

    let mut in_programme = false;
    let mut current_channel = String::new();
    let mut current_start = 0i64;
    let mut current_stop = 0i64;
    let mut current_title = String::new();
    let mut current_desc = String::new();
    let mut current_genres = Vec::new();
    let mut current_icon: Option<String> = None;
    let mut current_rating: Option<String> = None;
    let mut is_new = false;
    let mut current_season: Option<u32> = None;
    let mut current_episode: Option<u32> = None;

    let mut current_tag = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let qname = e.name();
                let name = qname.as_ref();
                current_tag = name.to_string();

                if name == "programme" {
                    in_programme = true;
                    current_channel.clear();
                    current_start = 0;
                    current_stop = 0;
                    current_title.clear();
                    current_desc.clear();
                    current_genres.clear();
                    current_icon = None;
                    current_rating = None;
                    is_new = false;
                    current_season = None;
                    current_episode = None;

                    for attr in e.attributes().flatten() {
                        let k = attr.key.as_ref();
                        let v = attr.value.as_ref();
                        if k == "channel" {
                            current_channel = v.to_string();
                        } else if k == "start" {
                            current_start = parse_xmltv_date(v).unwrap_or(0);
                        } else if k == "stop" {
                            current_stop = parse_xmltv_date(v).unwrap_or(0);
                        }
                    }
                } else if in_programme && name == "icon" {
                    for attr in e.attributes().flatten() {
                        let k = attr.key.as_ref();
                        if k == "src" {
                            current_icon = Some(attr.value.to_string());
                        }
                    }
                }
            }
            Ok(Event::Empty(ref e)) => {
                let qname = e.name();
                let name = qname.as_ref();
                if in_programme {
                    if name == "new" {
                        is_new = true;
                    } else if name == "icon" {
                        for attr in e.attributes().flatten() {
                            let k = attr.key.as_ref();
                            if k == "src" {
                                current_icon = Some(attr.value.to_string());
                            }
                        }
                    }
                }
            }
            Ok(Event::Text(ref e)) => {
                if in_programme {
                    let text = e.as_ref();
                    match current_tag.as_str() {
                        "title" => current_title = text.to_string(),
                        "desc" => current_desc = text.to_string(),
                        "category" => current_genres.push(text.to_string()),
                        "value" => current_rating = Some(text.to_string()),
                        "episode-num" => {
                            if let Some((s, ep)) = parse_xmltv_ns(text) {
                                current_season = Some(s);
                                current_episode = Some(ep);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let qname = e.name();
                let name = qname.as_ref();
                if name == "programme" && in_programme {
                    in_programme = false;
                    if !current_channel.is_empty()
                        && !current_title.is_empty()
                        && current_stop > current_start
                    {
                        programs.push(EpgProgramInsert {
                            channel_id: None,
                            epg_channel_id: current_channel.clone(),
                            title: current_title.clone(),
                            description: Some(current_desc.clone()),
                            season_number: current_season,
                            episode_number: current_episode,
                            start_time: current_start,
                            end_time: current_stop,
                            icon_url: current_icon.clone(),
                            rating: current_rating.clone(),
                            genres: current_genres.clone(),
                            is_new,
                        });
                    }
                }
                current_tag.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(Error::Validation(format!("XMLTV parse error: {e}"))),
            _ => {}
        }
        buf.clear();
    }

    Ok(programs)
}

/// Parses XMLTV timestamps, e.g. "20261026190000 +0200" or "20261026190000" into epoch milliseconds.
pub fn parse_xmltv_date(s: &str) -> Option<i64> {
    let clean = s.trim();
    if clean.len() < 14 || !clean.as_bytes()[0..14].iter().all(u8::is_ascii_digit) {
        return None;
    }

    let year: i32 = clean[0..4].parse().ok()?;
    let month: u32 = clean[4..6].parse().ok()?;
    let day: u32 = clean[6..8].parse().ok()?;
    let hour: u32 = clean[8..10].parse().ok()?;
    let minute: u32 = clean[10..12].parse().ok()?;
    let second: u32 = clean[12..14].parse().ok()?;

    let mut offset_mins = 0i32;
    if clean.len() > 14 {
        let rest = clean[14..].trim_start();
        if rest.len() >= 5 {
            let bytes = rest.as_bytes();
            let sign = bytes[0];
            if (sign == b'+' || sign == b'-') && bytes[1..5].iter().all(u8::is_ascii_digit) {
                let tz_hour: i32 = rest[1..3].parse().unwrap_or(0);
                let tz_min: i32 = rest[3..5].parse().unwrap_or(0);
                let total = tz_hour * 60 + tz_min;
                offset_mins = if sign == b'-' { -total } else { total };
            }
        }
    }

    let date =
        time::Date::from_calendar_date(year, time::Month::try_from(month as u8).ok()?, day as u8)
            .ok()?;
    let time = time::Time::from_hms(hour as u8, minute as u8, second as u8).ok()?;
    let dt = time::PrimitiveDateTime::new(date, time);

    let offset = time::UtcOffset::from_whole_seconds(offset_mins * 60).ok()?;
    let odt = dt.assume_offset(offset);

    Some(odt.unix_timestamp() * 1000)
}

/// Parses xmltv_ns episode format, e.g. "1 . 4 . " means Season 2, Episode 5 (0-indexed).
fn parse_xmltv_ns(s: &str) -> Option<(u32, u32)> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() >= 2 {
        let season = parts[0].trim().parse::<u32>().ok().map(|s| s + 1);
        let episode = parts[1].trim().parse::<u32>().ok().map(|e| e + 1);
        if let (Some(s), Some(e)) = (season, episode) {
            return Some((s, e));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Conversion helpers
// ---------------------------------------------------------------------------

fn row_to_channel(
    r: livetv::ChannelRow,
    current_program: Option<EpgProgram>,
    next_program: Option<EpgProgram>,
) -> Channel {
    Channel {
        can_play: false,
        id: ChannelId(r.id),
        tuner_id: r.tuner_id.map(TunerId),
        channel_number: r.channel_number,
        name: r.name,
        callsign: r.callsign,
        logo_url: r.logo_url,
        stream_url: r.stream_url,
        epg_channel_id: r.epg_channel_id,
        is_favorite: r.is_favorite != 0,
        is_hidden: r.is_hidden != 0,
        is_virtual: r.is_virtual != 0,
        current_program,
        next_program,
        created_at: r.created_at,
        updated_at: r.updated_at,
    }
}

fn row_to_epg_program(r: livetv::EpgProgramRow) -> EpgProgram {
    let genres: Vec<String> = serde_json::from_str(&r.genres).unwrap_or_default();
    EpgProgram {
        id: ProgramId(r.id),
        channel_id: r.channel_id.map(ChannelId),
        epg_channel_id: r.epg_channel_id,
        title: r.title,
        description: r.description,
        season_number: r.season_number.and_then(|s| u32::try_from(s).ok()),
        episode_number: r.episode_number.and_then(|e| u32::try_from(e).ok()),
        start_time: r.start_time,
        end_time: r.end_time,
        icon_url: r.icon_url,
        rating: r.rating,
        genres,
        is_new: r.is_new != 0,
    }
}

fn row_to_recording(r: recordings::RecordingRow) -> Recording {
    let status = match r.status.as_str() {
        "recording" => RecordingStatus::Recording,
        "completed" => RecordingStatus::Completed,
        "partial" => RecordingStatus::Partial,
        "failed" => RecordingStatus::Failed,
        "cancelled" => RecordingStatus::Cancelled,
        _ => RecordingStatus::Scheduled,
    };

    Recording {
        id: RecordingId(r.id),
        item_id: r.item_id.map(mbl_core::ItemId),
        rule_id: r.rule_id.map(RecordingRuleId),
        channel_id: r.channel_id.map(ChannelId),
        can_delete: false,
        keep: r.keep,
        channel_name: r.channel_name,
        program_id: r.program_id.map(ProgramId),
        title: r.title,
        start_time: r.start_time,
        end_time: r.end_time,
        status,
        output_path: None,
        size_bytes: r.size_bytes.and_then(|s| u64::try_from(s).ok()),
        duration_ms: r.duration_ms.and_then(|d| u64::try_from(d).ok()),
        error_message: r.error_message,
        created_at: r.created_at,
    }
}

fn row_to_recording_rule(r: recordings::RecordingRuleRow) -> RecordingRule {
    RecordingRule {
        id: RecordingRuleId(r.id),
        user_id: UserId(r.user_id),
        title: r.title,
        channel_id: r.channel_id.map(ChannelId),
        series_only: r.series_only != 0,
        season_number: r.season_number.and_then(|s| u32::try_from(s).ok()),
        new_only: r.new_only != 0,
        start_padding_secs: u32::try_from(r.start_padding_secs).unwrap_or(0),
        end_padding_secs: u32::try_from(r.end_padding_secs).unwrap_or(0),
        keep_max: r.keep_max.and_then(|k| u32::try_from(k).ok()),
        auto_delete_watched: r.auto_delete_watched != 0,
        created_at: r.created_at,
    }
}

/// Most titles one virtual channel airs.
const MAX_CHANNEL_ITEMS: usize = 2_000;

/// Rules for a channel: films and episodes (shows and seasons become their episodes), at most
/// the largest smart list.
fn channel_rules(mut rules: SmartRules) -> Result<SmartRules> {
    use mbl_core::MediaKind;
    if rules.kinds.is_empty() {
        rules.kinds = vec![MediaKind::Movie, MediaKind::Show];
    }
    if rules.kinds.iter().any(|k| {
        !matches!(k, MediaKind::Movie | MediaKind::Show | MediaKind::Season | MediaKind::Episode)
    }) {
        return Err(Error::Validation("Virtual channels air films and episodes".into()));
    }
    if rules.limit.is_none() {
        rules.limit = Some(mbl_core::smart::MAX_LIMIT);
    }
    // Watch state and own ratings belong to a viewer; a channel is the same for everyone.
    rules.watched = None;
    rules.min_my_rating = None;
    rules.validated()
}

/// The (at most 20) titles after `idx`, wrapping round to the start.
fn up_next(items: &[VirtualChannelItem], idx: usize) -> Vec<VirtualChannelItem> {
    if items.is_empty() {
        return Vec::new();
    }
    (1..=items.len().min(20)).map(|n| items[(idx + n) % items.len()].clone()).collect()
}

/// The same order every time for the same seed (the channel number), so a refreshed channel
/// keeps a stable schedule.
fn shuffle(items: &mut [VirtualChannelItem], seed: &str) {
    let mut state = seed.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    let mut next = || {
        // SplitMix64
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    for i in (1..items.len()).rev() {
        let j = (next() % (i as u64 + 1)) as usize;
        items.swap(i, j);
    }
}

fn row_to_virtual_channel(r: virtual_channels::VirtualChannelRow) -> VirtualChannel {
    let mode = VirtualChannelMode::parse(&r.mode).unwrap_or(VirtualChannelMode::LinearLoop);
    let items: Vec<VirtualChannelItem> = serde_json::from_str(&r.items).unwrap_or_default();
    let total_duration_ms = items.iter().map(|i| i.duration_ms).sum();

    VirtualChannel {
        id: VirtualChannelId(r.id),
        channel_id: ChannelId(r.channel_id),
        name: r.name,
        mode,
        items,
        insert_commercials: r.insert_commercials != 0,
        total_duration_ms,
        created_at: r.created_at,
        rules: r.source.as_deref().and_then(|s| SmartRules::parse(s).ok()),
    }
}
