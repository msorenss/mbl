//! HLS transcode/remux session manager: upfront playlist persistence, segment wait vs. seek
//! restart (`-ss`, `-start_number`), ahead-throttling, 60 s inactivity cleanup,
//! disk quota enforcement, and concurrency caps (M2.5).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use camino::{Utf8Path, Utf8PathBuf};
use mbl_core::{Error, PartId, Result, UserId};
use mbl_platform::PlatformProfile;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

use crate::args::build_args;
use crate::pipeline::{Backend, FfmpegCaps, Pipeline, VideoOp};
use crate::remote::{RemoteDispatcher, RemoteJobState};
use mbl_core::WorkerId;

/// Default number of segments after which an ahead FFmpeg process is paused.
pub const DEFAULT_AHEAD_SEGMENTS: u32 = 10;
/// Default inactivity timeout before a session is killed and its temp directory removed.
pub const DEFAULT_INACTIVITY_TIMEOUT: Duration = Duration::from_secs(60);
/// Default maximum wait for a single segment or `init.mp4` to be produced.
pub const DEFAULT_SEGMENT_WAIT_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum concurrent remux (`-c:v copy`) sessions.
pub const DEFAULT_MAX_REMUX_SESSIONS: usize = 8;

/// A live encoder shares the same bounded video budget as VOD; dropping this releases its slot.
#[derive(Debug)]
pub struct VideoCapacity(Arc<AtomicUsize>);
impl Drop for VideoCapacity {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Configuration for [`SessionManager`].
#[derive(Debug, Clone)]
pub struct SessionManagerConfig {
    pub ffmpeg_bin: PathBuf,
    pub transcode_dir: Utf8PathBuf,
    pub max_video_sessions: usize,
    pub max_remux_sessions: usize,
    pub ahead_segments: u32,
    pub inactivity_timeout: Duration,
    pub segment_wait_timeout: Duration,
    pub temp_quota_bytes: u64,
    /// A session requested within this time is in use and is not evicted for disk space.
    pub quota_active_grace: Duration,
    pub caps: FfmpegCaps,
}

impl SessionManagerConfig {
    /// Default concurrent video transcode limit when `transcode.max_sessions == 0`.
    pub const fn default_max_video_sessions(profile: PlatformProfile) -> usize {
        match profile {
            PlatformProfile::Pi4 | PlatformProfile::Pi5 | PlatformProfile::GenericArm => 1,
            PlatformProfile::Generic => 2,
            PlatformProfile::X86Intel | PlatformProfile::X86Nvidia | PlatformProfile::X86Amd => 4,
        }
    }

    pub fn new(ffmpeg_bin: PathBuf, transcode_dir: Utf8PathBuf, profile: PlatformProfile) -> Self {
        Self {
            ffmpeg_bin,
            transcode_dir,
            max_video_sessions: Self::default_max_video_sessions(profile),
            max_remux_sessions: DEFAULT_MAX_REMUX_SESSIONS,
            ahead_segments: DEFAULT_AHEAD_SEGMENTS,
            inactivity_timeout: DEFAULT_INACTIVITY_TIMEOUT,
            segment_wait_timeout: DEFAULT_SEGMENT_WAIT_TIMEOUT,
            temp_quota_bytes: 4096 * 1024 * 1024,
            quota_active_grace: Duration::from_secs(60),
            caps: FfmpegCaps::for_profile(profile),
        }
    }
}

/// Parameters to create a new HLS session.
#[derive(Debug, Clone)]
pub struct CreateSessionReq {
    pub user_id: UserId,
    pub part_id: PartId,
    pub duration_ms: u64,
    pub pipeline: Pipeline,
    pub master_playlist: String,
    /// `(rendition_name, index_m3u8_content)` written up front before FFmpeg starts.
    pub media_playlists: Vec<(String, String)>,
    /// When `true`, segments 0 and 1 are 3 s each when `segment_secs >= 6`; when `false`, all
    /// segments use uniform `segment_secs` duration.
    pub fast_start_segments: bool,
    /// Serve the muxer's real EVENT playlist, generated continuously from source
    /// time zero. Preparation waits until this absolute resume position is indexed.
    /// Segment requests never seek/restart and invalidate already served init data.
    pub generated_playlist_start_ms: Option<u64>,
}

struct SessionState {
    closed: bool,
    child: Option<Child>,
    last_exit_failed: bool,
    last_spawn_at: Instant,
    active_backend: Backend,
    fallback_backends: Vec<Backend>,
    paused: bool,
    #[cfg(windows)]
    suspended_threads: Option<crate::windows_throttle::SuspendedThreads>,
    current_start_segment: u32,
    renditions: HashMap<String, RenditionProgress>,
    last_requested_segment: u32,
    last_access: Instant,
    restart_count: u32,
    /// Remote job currently encoding this session on a transcode worker.
    remote_job: Option<String>,
    remote_worker: Option<(WorkerId, Backend)>,
    /// Set after a remote failure: the session encodes locally from then on.
    remote_disabled: bool,
    /// A remote job just failed; the next segment wait restarts encoding locally.
    remote_failover: bool,
    /// A seek restart in progress: the segment asked for and when FFmpeg was restarted.
    seek_started: Option<(u32, Instant)>,
}

#[derive(Default)]
struct RenditionProgress {
    completed: HashSet<u32>,
    head: Option<u32>,
    init_written: bool,
    playlist_len: Option<u64>,
    cast_goal_ms: Option<u64>,
    cast_ready_segment: Option<u32>,
}

impl RenditionProgress {
    async fn refresh(&mut self, dir: &Path) {
        let path = dir.join("ffmpeg.m3u8");
        let Ok(metadata) = tokio::fs::metadata(&path).await else {
            return;
        };
        // FFmpeg publishes the EVENT playlist after closing the listed fragments.
        // It grows with each publication and is reset when a new writer starts.
        if self.playlist_len == Some(metadata.len()) {
            return;
        }
        let Ok(playlist) = tokio::fs::read_to_string(path).await else {
            return;
        };
        self.playlist_len = Some(playlist.len() as u64);
        if !self.init_written {
            self.init_written = playlist.lines().any(|line| line == "#EXT-X-MAP:URI=\"init.mp4\"");
        }
        let previous_head = self.head;
        // A writer appends numbered segments in order. The tail contains all new entries.
        for segment in playlist
            .lines()
            .rev()
            .filter_map(|line| line.trim().strip_suffix(".m4s")?.parse::<u32>().ok())
            .take_while(|&segment| previous_head.is_none_or(|head| segment > head))
        {
            self.completed.insert(segment);
            self.head = Some(self.head.map_or(segment, |head| head.max(segment)));
        }
        if self.cast_ready_segment.is_none()
            && let Some(goal_ms) = self.cast_goal_ms
        {
            self.cast_ready_segment = generated_segment_at(&playlist, goal_ms);
        }
    }
}

impl SessionState {
    fn ensure_open(&self) -> Result<()> {
        if self.closed { Err(Error::NotFound) } else { Ok(()) }
    }

    fn pause_child(&mut self) -> bool {
        let Some(pid) = self.child.as_ref().and_then(Child::id) else {
            return false;
        };
        #[cfg(unix)]
        {
            self.paused = send_unix_signal(pid, "-STOP");
        }
        #[cfg(windows)]
        match crate::windows_throttle::SuspendedThreads::suspend(pid) {
            Ok(threads) => {
                self.suspended_threads = Some(threads);
                self.paused = true;
            }
            Err(error) => tracing::debug!(pid, %error, "could not throttle FFmpeg"),
        }
        #[cfg(not(any(unix, windows)))]
        let _ = pid;
        self.paused
    }

    fn resume_child(&mut self) {
        #[cfg(unix)]
        if self.paused
            && let Some(pid) = self.child.as_ref().and_then(Child::id)
        {
            send_unix_signal(pid, "-CONT");
        }
        #[cfg(windows)]
        drop(self.suspended_threads.take());
        self.paused = false;
    }

    fn rendition(&mut self, name: &str) -> Result<&mut RenditionProgress> {
        self.renditions.get_mut(name).ok_or(Error::NotFound)
    }
}

/// An active HLS transcode or remux session.
pub struct HlsSession {
    pub id: String,
    pub user_id: UserId,
    pub part_id: PartId,
    pub dir: Utf8PathBuf,
    pub duration_ms: u64,
    pub is_video_transcode: bool,
    ffmpeg_bin: PathBuf,
    base_pipeline: Pipeline,
    caps: FfmpegCaps,
    ahead_segments: u32,
    segment_wait_timeout: Duration,
    fast_start_segments: bool,
    generated_playlist_start_ms: Option<u64>,
    bad_backends: Arc<RwLock<HashMap<(Backend, String), Instant>>>,
    bad_backend_ttl: Duration,
    remote: Option<Arc<RemoteDispatcher>>,
    /// Mirrors `state.remote_job.is_some()` for lock-free capacity accounting.
    remote_active: AtomicBool,
    seek_times: Arc<SeekTimes>,
    state: Mutex<SessionState>,
}

impl std::fmt::Debug for HlsSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HlsSession")
            .field("id", &self.id)
            .field("user_id", &self.user_id)
            .field("part_id", &self.part_id)
            .field("dir", &self.dir)
            .field("is_video_transcode", &self.is_video_transcode)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub struct SessionRuntime {
    pub rendition_count: usize,
    /// What the encoder makes of the video and audio (see [`VideoOp::describe`]).
    pub video_output: String,
    pub audio_output: String,
    pub backend: Backend,
    pub process_running: bool,
    pub throttled: bool,
    pub restarts: u32,
    pub last_exit_failed: bool,
    /// Transcode worker and its backend when encoding runs remotely.
    pub remote_worker: Option<(WorkerId, Backend)>,
}

impl HlsSession {
    /// Capture backend and process state under one lock so diagnostics cannot mix snapshots.
    pub async fn runtime_status(&self) -> SessionRuntime {
        let mut state = self.state.lock().await;
        let running = self.poll_running(&mut state);
        SessionRuntime {
            rendition_count: self.base_pipeline.output.renditions.len(),
            video_output: self.base_pipeline.video.describe(),
            audio_output: self.base_pipeline.audio.describe(),
            backend: state.active_backend,
            process_running: running,
            throttled: running && state.paused,
            restarts: state.restart_count,
            last_exit_failed: state.last_exit_failed,
            remote_worker: if state.remote_job.is_some() { state.remote_worker } else { None },
        }
    }

    /// Whether the encoder (local FFmpeg or remote worker job) is still running.
    fn poll_running(&self, st: &mut SessionState) -> bool {
        if let Some(job_id) = st.remote_job.clone() {
            let outcome = self.remote.as_ref().map(|remote| (remote.state(&job_id), remote));
            match outcome {
                Some((RemoteJobState::Running, _)) => return true,
                Some((RemoteJobState::Finished, remote)) => {
                    remote.forget(&job_id);
                    st.last_exit_failed = false;
                }
                Some((RemoteJobState::Failed(reason), remote)) => {
                    remote.forget(&job_id);
                    tracing::warn!(
                        session_id = %self.id,
                        job_id,
                        %reason,
                        "transcode worker failed; continuing with local encoding"
                    );
                    st.remote_disabled = true;
                    st.remote_failover = true;
                    // A remote failure says nothing about local hardware backends.
                    st.last_exit_failed = false;
                }
                None => {}
            }
            st.remote_job = None;
            st.paused = false;
            self.remote_active.store(false, Ordering::Release);
            return false;
        }
        poll_child_state(st)
    }

    /// Stop whichever encoder is running.
    async fn stop_executor(&self, st: &mut SessionState) {
        if let Some(job_id) = st.remote_job.take() {
            if let Some(remote) = &self.remote {
                remote.stop(&job_id);
            }
            st.paused = false;
            self.remote_active.store(false, Ordering::Release);
        }
        kill_existing_child(st).await;
    }

    fn pause_exec(&self, st: &mut SessionState) -> bool {
        if let Some(job_id) = &st.remote_job {
            if let Some(remote) = &self.remote {
                remote.pause(job_id);
            }
            st.paused = true;
            return true;
        }
        st.pause_child()
    }

    fn resume_exec(&self, st: &mut SessionState) {
        if let Some(job_id) = &st.remote_job {
            if st.paused
                && let Some(remote) = &self.remote
            {
                remote.resume(job_id);
            }
            st.paused = false;
            return;
        }
        st.resume_child();
    }

    /// Whether this session's encoder currently runs on a transcode worker.
    pub fn is_remote(&self) -> bool {
        self.remote_active.load(Ordering::Acquire)
    }

    /// Validate the initial init/closed fragment for every advertised rendition under one deadline.
    pub async fn prepare(&self) -> Result<()> {
        if self.generated_playlist_start_ms.is_some() {
            return self.prepare_generated().await;
        }
        self.prepare_segment(self.base_pipeline.output.start_number).await
    }

    /// Prepare the playlist head and the resume fragment before a Cast handoff.
    /// Cast can probe the head even when LOAD requests a distant position.
    pub async fn prepare_cast_resume(&self, resume_segment: u32) -> Result<()> {
        self.prepare().await?;
        if resume_segment == 0 {
            return Ok(());
        }
        self.prepare_segment(resume_segment).await?;
        let mut state = self.state.lock().await;
        state.ensure_open()?;
        for rendition in &self.base_pipeline.output.renditions {
            let head = self.dir.join(&rendition.name).join("0.m4s");
            if !state.rendition(&rendition.name)?.completed.contains(&0)
                || !file_has_data(head.as_std_path()).await
            {
                return Err(Error::Unavailable("Cast startup lost its initial fragment".into()));
            }
        }
        // Keep the head available until the receiver starts making requests.
        state.last_requested_segment = 0;
        Ok(())
    }

    async fn prepare_segment(&self, segment: u32) -> Result<()> {
        // A first start also opens the file, which a sleeping disk, a storage node or a slow
        // encoder can make long. Nobody watches yet, so waiting beats giving up.
        let wait = self.segment_wait_timeout * 2;
        tokio::time::timeout(wait, async {
            loop {
                for rendition in &self.base_pipeline.output.renditions {
                    self.wait_for_segment(&rendition.name, segment, wait).await?;
                    self.wait_for_init(&rendition.name, wait).await?;
                }
                let mut state = self.state.lock().await;
                state.ensure_open()?;
                if !self.poll_running(&mut state) && state.last_exit_failed {
                    if state.fallback_backends.is_empty() {
                        return Err(Error::Unavailable(
                            "FFmpeg failed during playback startup".into(),
                        ));
                    }
                    self.advance_fallback_locked(&mut state);
                    self.spawn_at_segment_locked(&mut state, segment).await?;
                    continue;
                }
                return Ok(());
            }
        })
        .await
        .map_err(|_| Error::Unavailable("timed out preparing playback media".into()))?
    }

    async fn prepare_generated(&self) -> Result<()> {
        // A remux can index the prefix faster than playback without re-encoding
        // video. Bound preparation; never claim a distant resume position is ready
        // merely because segment zero exists.
        tokio::time::timeout(Duration::from_secs(60), async {
            {
                let mut state = self.state.lock().await;
                state.ensure_open()?;
                state.last_requested_segment = u32::MAX;
                if state.paused {
                    self.resume_exec(&mut state);
                }
            }
            loop {
                {
                    let mut state = self.state.lock().await;
                    state.ensure_open()?;
                    state.last_access = Instant::now();
                    if !self.poll_running(&mut state) && state.last_exit_failed {
                        return Err(Error::Unavailable(
                            "FFmpeg failed preparing Cast timeline".into(),
                        ));
                    }
                    let mut ready = None;
                    for rendition in &self.base_pipeline.output.renditions {
                        let dir = self.dir.join(&rendition.name);
                        let progress = state.rendition(&rendition.name)?;
                        progress.refresh(dir.as_std_path()).await;
                        let Some(segment) = progress.cast_ready_segment else {
                            ready = None;
                            break;
                        };
                        if !progress.init_written
                            || !file_has_data(dir.join("init.mp4").as_std_path()).await
                        {
                            ready = None;
                            break;
                        }
                        ready = Some(ready.map_or(segment, |previous: u32| previous.min(segment)));
                    }
                    if let Some(segment) = ready {
                        state.last_requested_segment = segment;
                        return Ok(());
                    }
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .map_err(|_| Error::Unavailable("timed out indexing Cast resume position".into()))?
    }

    /// Touch the session's activity timestamp and return the upfront `master.m3u8` content.
    pub async fn request_master_playlist(&self) -> Result<String> {
        {
            let mut st = self.state.lock().await;
            st.ensure_open()?;
            st.last_access = Instant::now();
        }
        let path = self.dir.join("master.m3u8");
        tokio::fs::read_to_string(path.as_std_path()).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::NotFound
            } else {
                Error::Internal(Box::new(e))
            }
        })
    }

    /// Touch the session's activity timestamp and return `<rendition>/index.m3u8`.
    pub async fn request_media_playlist(&self, rendition: &str) -> Result<String> {
        validate_rendition_name(rendition)?;
        {
            let mut st = self.state.lock().await;
            st.ensure_open()?;
            st.last_access = Instant::now();
        }
        let filename =
            if self.generated_playlist_start_ms.is_some() { "ffmpeg.m3u8" } else { "index.m3u8" };
        let path = self.dir.join(rendition).join(filename);
        tokio::fs::read_to_string(path.as_std_path()).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::NotFound
            } else {
                Error::Internal(Box::new(e))
            }
        })
    }

    /// Resolve `<rendition>/init.mp4`, waiting for FFmpeg to write it if needed.
    pub async fn request_init(&self, rendition: &str) -> Result<PathBuf> {
        self.wait_for_init(rendition, self.segment_wait_timeout).await
    }

    async fn wait_for_init(&self, rendition: &str, wait: Duration) -> Result<PathBuf> {
        validate_rendition_name(rendition)?;
        let rendition_dir = self.dir.join(rendition);
        let init_path = rendition_dir.join("init.mp4").into_std_path_buf();

        {
            let mut st = self.state.lock().await;
            st.ensure_open()?;
            st.last_access = Instant::now();
            let running = self.poll_running(&mut st);
            let progress = st.rendition(rendition)?;
            if !progress.init_written {
                progress.refresh(rendition_dir.as_std_path()).await;
            }
            if progress.init_written && file_has_data(&init_path).await {
                return Ok(init_path);
            }
            if running {
                if st.paused {
                    self.resume_exec(&mut st);
                }
            } else {
                if self.generated_playlist_start_ms.is_some() {
                    return Err(Error::Unavailable("Cast init segment is unavailable".into()));
                }
                let start_seg = st.last_requested_segment;
                if st.last_exit_failed
                    && st.last_spawn_at.elapsed() <= Duration::from_secs(5)
                    && !st.fallback_backends.is_empty()
                {
                    self.advance_fallback_locked(&mut st);
                }
                self.spawn_at_segment_locked(&mut st, start_seg).await?;
            }
        }

        let mut deadline = Instant::now() + wait;
        loop {
            {
                let mut st = self.state.lock().await;
                st.ensure_open()?;
                let running = self.poll_running(&mut st);
                let progress = st.rendition(rendition)?;
                if !progress.init_written {
                    progress.refresh(rendition_dir.as_std_path()).await;
                }
                if progress.init_written && file_has_data(&init_path).await {
                    return Ok(init_path);
                }
                if !running {
                    if std::mem::take(&mut st.remote_failover) {
                        let start_seg = st.last_requested_segment;
                        st.restart_count = st.restart_count.saturating_add(1);
                        self.spawn_at_segment_locked(&mut st, start_seg).await?;
                        deadline = Instant::now() + wait;
                    } else if self.generated_playlist_start_ms.is_none()
                        && st.last_exit_failed
                        && st.last_spawn_at.elapsed() <= Duration::from_secs(5)
                        && !st.fallback_backends.is_empty()
                    {
                        let start_seg = st.last_requested_segment;
                        self.advance_fallback_locked(&mut st);
                        self.spawn_at_segment_locked(&mut st, start_seg).await?;
                    } else {
                        return Err(Error::Unavailable(
                            "FFmpeg exited before producing init.mp4".into(),
                        ));
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(Error::Unavailable("timed out waiting for HLS init.mp4".into()));
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Resolve `<rendition>/<segment_num>.m4s` according to M2.5 and M4.9 rules:
    /// 1. If the segment exists and is complete, serve it immediately.
    /// 2. If it is within 3 segments of the FFmpeg head, wait (up to timeout).
    /// 3. Otherwise restart FFmpeg at `segment_num` (`-ss`, `-start_number n`).
    /// 4. If FFmpeg exits non-zero within 5 s, mark the backend bad and retry with the next fallback backend.
    pub async fn request_segment(&self, rendition: &str, segment_num: u32) -> Result<PathBuf> {
        self.wait_for_segment(rendition, segment_num, self.segment_wait_timeout).await
    }

    async fn wait_for_segment(
        &self,
        rendition: &str,
        segment_num: u32,
        wait: Duration,
    ) -> Result<PathBuf> {
        validate_rendition_name(rendition)?;
        let rendition_dir = self.dir.join(rendition);
        let seg_path = rendition_dir.join(format!("{segment_num}.m4s")).into_std_path_buf();

        {
            let mut st = self.state.lock().await;
            st.ensure_open()?;
            st.last_access = Instant::now();

            let running = self.poll_running(&mut st);
            let current_start_segment = st.current_start_segment;
            let paused = st.paused;
            let progress = st.rendition(rendition)?;
            if paused || !progress.completed.contains(&segment_num) {
                progress.refresh(rendition_dir.as_std_path()).await;
            }
            let head = progress.head.unwrap_or(current_start_segment);
            let complete = progress.completed.contains(&segment_num);
            st.last_requested_segment = segment_num;

            // Resume FFmpeg if it was paused and the client has caught up within `ahead_segments`.
            if st.paused && head.saturating_sub(segment_num) <= self.ahead_segments {
                self.resume_exec(&mut st);
            }

            if complete && file_has_data(&seg_path).await {
                return Ok(seg_path);
            }

            let within_head_window = !complete
                && running
                && segment_num >= st.current_start_segment
                && segment_num <= head.saturating_add(3);

            if within_head_window || self.generated_playlist_start_ms.is_some() {
                if !running {
                    return Err(Error::Unavailable(
                        "Cast timeline has no such completed segment".into(),
                    ));
                }
                if st.paused {
                    self.resume_exec(&mut st);
                }
            } else {
                if !running
                    && st.last_exit_failed
                    && st.last_spawn_at.elapsed() <= Duration::from_secs(5)
                    && !st.fallback_backends.is_empty()
                {
                    self.advance_fallback_locked(&mut st);
                } else {
                    st.restart_count = st.restart_count.saturating_add(1);
                    if self.is_video_transcode {
                        st.seek_started = Some((segment_num, Instant::now()));
                    }
                }
                self.spawn_at_segment_locked(&mut st, segment_num).await?;
            }
        }

        let mut deadline = Instant::now() + wait;
        loop {
            {
                let mut st = self.state.lock().await;
                st.ensure_open()?;
                let running = self.poll_running(&mut st);
                let progress = st.rendition(rendition)?;
                progress.refresh(rendition_dir.as_std_path()).await;
                if progress.completed.contains(&segment_num) && file_has_data(&seg_path).await {
                    if let Some((wanted, started)) = st.seek_started
                        && wanted == segment_num
                    {
                        st.seek_started = None;
                        self.seek_times.record(started.elapsed());
                    }
                    return Ok(seg_path);
                }
                if !running {
                    if std::mem::take(&mut st.remote_failover) {
                        st.restart_count = st.restart_count.saturating_add(1);
                        self.spawn_at_segment_locked(&mut st, segment_num).await?;
                        deadline = Instant::now() + wait;
                    } else if self.generated_playlist_start_ms.is_none()
                        && st.last_exit_failed
                        && st.last_spawn_at.elapsed() <= Duration::from_secs(5)
                        && !st.fallback_backends.is_empty()
                    {
                        self.advance_fallback_locked(&mut st);
                        self.spawn_at_segment_locked(&mut st, segment_num).await?;
                    } else {
                        return Err(Error::Unavailable(format!(
                            "FFmpeg exited before producing segment {segment_num}.m4s"
                        )));
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(Error::Unavailable(format!(
                    "timed out waiting for HLS segment {segment_num}.m4s"
                )));
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Evaluate ahead-segment distance and pause/resume FFmpeg accordingly.
    pub async fn tick_throttle(&self) {
        let mut st = self.state.lock().await;
        let running = self.poll_running(&mut st);
        if !running {
            self.resume_exec(&mut st);
            return;
        }
        let primary = self.base_pipeline.output.renditions.first().map_or("0", |r| r.name.as_str());
        let start = st.current_start_segment;
        let Some(progress) = st.renditions.get_mut(primary) else {
            return;
        };
        let rendition_dir = self.dir.join(primary);
        progress.refresh(rendition_dir.as_std_path()).await;
        let head = progress.head.unwrap_or(start);

        let ahead = head.saturating_sub(st.last_requested_segment);
        if ahead > self.ahead_segments && !st.paused && self.pause_exec(&mut st) {
            tracing::debug!(
                session_id = %self.id,
                head,
                last_req = st.last_requested_segment,
                ahead,
                "paused FFmpeg process (ahead of client)"
            );
        } else if ahead <= self.ahead_segments && st.paused {
            self.resume_exec(&mut st);
            tracing::debug!(
                session_id = %self.id,
                head,
                last_req = st.last_requested_segment,
                ahead,
                "resumed FFmpeg process (client caught up)"
            );
        }
    }

    /// Active hardware or software backend currently driving this session.
    pub async fn active_backend(&self) -> Backend {
        self.state.lock().await.active_backend
    }

    /// Whether the FFmpeg child process is currently paused via throttling.
    pub async fn is_paused(&self) -> bool {
        self.state.lock().await.paused
    }

    /// Number of seek/recovery restarts triggered on this session after initial start.
    pub async fn restart_count(&self) -> u32 {
        self.state.lock().await.restart_count
    }

    /// OS PID of the currently running FFmpeg child process, if any.
    pub async fn ffmpeg_pid(&self) -> Option<u32> {
        let mut st = self.state.lock().await;
        if self.poll_running(&mut st) { st.child.as_ref().and_then(Child::id) } else { None }
    }

    /// Last request timestamp on this session.
    pub async fn last_access(&self) -> Instant {
        self.state.lock().await.last_access
    }

    /// Renew the lease without advancing the segment cursor (e.g. a paused player's heartbeat).
    pub async fn renew_activity(&self) -> Result<()> {
        let mut state = self.state.lock().await;
        state.ensure_open()?;
        state.last_access = Instant::now();
        Ok(())
    }

    /// Claim expiry under the same lock as requests/heartbeats, preventing a stale reaper decision.
    async fn mark_expired(&self, now: Instant, timeout: Duration) -> bool {
        let mut state = self.state.lock().await;
        if state.closed {
            return true; // Finish a shutdown interrupted after it claimed the session.
        }
        if now.saturating_duration_since(state.last_access) < timeout {
            return false;
        }
        state.closed = true;
        true
    }

    /// Last requested segment index on this session.
    pub async fn last_requested_segment(&self) -> u32 {
        self.state.lock().await.last_requested_segment
    }

    /// Kill FFmpeg and remove the session's temporary directory.
    pub async fn shutdown(&self) {
        let mut st = self.state.lock().await;
        st.closed = true;
        self.stop_executor(&mut st).await;
        for attempt in 0..5 {
            match tokio::fs::remove_dir_all(self.dir.as_std_path()).await {
                Ok(()) => return,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
                Err(error)
                    if attempt < 4
                        && (matches!(
                            error.kind(),
                            std::io::ErrorKind::PermissionDenied
                                | std::io::ErrorKind::DirectoryNotEmpty
                        ) || cfg!(windows)
                            && matches!(error.raw_os_error(), Some(32 | 33))) =>
                {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(error) => {
                    tracing::warn!(
                        session_id = %self.id,
                        path = %self.dir,
                        %error,
                        "failed to remove HLS session directory"
                    );
                    return;
                }
            }
        }
    }

    fn advance_fallback_locked(&self, st: &mut SessionState) {
        let failed = st.active_backend;
        let codec_name = match &self.base_pipeline.video {
            VideoOp::Encode { codec, .. } => codec.as_str().to_owned(),
            _ => "h264".to_owned(),
        };
        if let Ok(mut map) = self.bad_backends.write() {
            map.insert((failed, codec_name.clone()), Instant::now() + self.bad_backend_ttl);
        }
        if !st.fallback_backends.is_empty() {
            let next = st.fallback_backends.remove(0);
            tracing::warn!(
                session_id = %self.id,
                failed_backend = ?failed,
                next_backend = ?next,
                codec = %codec_name,
                "FFmpeg failed within 5s on hardware backend; falling back transparently"
            );
            st.active_backend = next;
            // The fallback can change init data, so prior fragments cannot be reused.
            st.renditions.clear();
            st.last_exit_failed = false;
        }
    }

    async fn spawn_at_segment_locked(&self, st: &mut SessionState, segment_num: u32) -> Result<()> {
        st.ensure_open()?;
        self.stop_executor(st).await;

        let rendition_count = self.base_pipeline.output.renditions.len().max(1);
        let dirs: Vec<Utf8PathBuf> =
            (0..rendition_count).map(|idx| self.base_pipeline.output.rendition_dir(idx)).collect();
        blocking(move || clear_renditions_from(&dirs, segment_num)).await?;

        let mut p = self.base_pipeline.clone();
        p.backend = st.active_backend;
        p.start_ms = self.segment_start_ms(segment_num);
        p.output.start_number = segment_num;
        st.remote_failover = false;

        let remote = if st.remote_disabled || self.generated_playlist_start_ms.is_some() {
            None
        } else {
            self.remote.as_ref().and_then(|remote| remote.start(self.part_id, &p))
        };
        if let Some(assignment) = remote {
            st.remote_job = Some(assignment.job_id);
            st.remote_worker = Some((assignment.worker_id, assignment.backend));
            self.remote_active.store(true, Ordering::Release);
        } else {
            let args = build_args(&p, &self.caps)?;
            let child = Command::new(&self.ffmpeg_bin)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| Error::Unavailable(format!("failed to spawn ffmpeg: {e}")))?;
            st.child = Some(child);
        }

        let cast_goal_ms = self
            .generated_playlist_start_ms
            .map(|start| start.saturating_add(12_000).min(self.duration_ms));
        let mut previous_renditions = std::mem::take(&mut st.renditions);
        for idx in 0..p.output.renditions.len().max(1) {
            let name = p.output.renditions.get(idx).map_or("0", |r| r.name.as_str());
            let mut completed = previous_renditions
                .remove(name)
                .map_or_else(HashSet::new, |progress| progress.completed);
            completed.retain(|&segment| segment < segment_num);
            st.renditions.insert(
                name.to_owned(),
                RenditionProgress { completed, cast_goal_ms, ..Default::default() },
            );
        }
        st.current_start_segment = segment_num;
        st.paused = false;
        st.last_exit_failed = false;
        st.last_spawn_at = Instant::now();
        Ok(())
    }

    fn segment_start_ms(&self, segment_num: u32) -> u64 {
        let seg_ms = u64::from(self.base_pipeline.output.segment_secs.max(1)) * 1000;
        if self.fast_start_segments && self.base_pipeline.output.segment_secs >= 6 {
            match segment_num {
                0 => 0,
                1 => 3_000,
                n => 6_000 + u64::from(n - 2) * seg_ms,
            }
        } else {
            u64::from(segment_num) * seg_ms
        }
    }
}

/// How long a seek takes to deliver its first segment while encoding video, measured on
/// this server: from the FFmpeg restart to the requested segment being ready. Kept as a
/// moving average over recent seeks; clients use it to aim ahead when they seek to catch up.
#[derive(Debug, Default)]
struct SeekTimes {
    average_ms: AtomicU64,
}

impl SeekTimes {
    fn record(&self, took: Duration) {
        let ms = u64::try_from(took.as_millis()).unwrap_or(u64::MAX).max(1);
        let _ = self.average_ms.try_update(Ordering::AcqRel, Ordering::Acquire, |old| {
            Some(if old == 0 { ms } else { (old.saturating_mul(3).saturating_add(ms)) / 4 })
        });
    }

    fn estimate(&self) -> Option<u64> {
        Some(self.average_ms.load(Ordering::Acquire)).filter(|&ms| ms > 0)
    }
}

/// Manages active HLS sessions, concurrency caps, inactivity cleanup, disk quotas, and bad-backend TTLs.
#[derive(Clone, Debug)]
pub struct SessionManager {
    admission: Arc<Mutex<()>>,
    closed: Arc<AtomicBool>,
    live_video: Arc<AtomicUsize>,
    config: Arc<SessionManagerConfig>,
    sessions: Arc<RwLock<HashMap<String, Arc<HlsSession>>>>,
    bad_backends: Arc<RwLock<HashMap<(Backend, String), Instant>>>,
    bad_backend_ttl: Duration,
    remote: Option<Arc<RemoteDispatcher>>,
    seek_times: Arc<SeekTimes>,
}

impl SessionManager {
    /// How long a seek usually takes to deliver its first segment while encoding video on this
    /// server (a moving average of measured seeks), or `None` before the first one.
    pub fn seek_restart_ms(&self) -> Option<u64> {
        self.seek_times.estimate()
    }

    #[allow(clippy::disallowed_methods)] // once, at start-up
    pub fn new(config: SessionManagerConfig) -> Result<Self> {
        std::fs::create_dir_all(config.transcode_dir.as_std_path())
            .map_err(|e| Error::Internal(Box::new(e)))?;
        Ok(Self {
            admission: Arc::new(Mutex::new(())),
            closed: Arc::new(AtomicBool::new(false)),
            live_video: Arc::default(),
            config: Arc::new(config),
            sessions: Arc::new(RwLock::new(HashMap::new())),
            bad_backends: Arc::new(RwLock::new(HashMap::new())),
            bad_backend_ttl: Duration::from_secs(600),
            remote: None,
            seek_times: Arc::default(),
        })
    }

    /// Offload eligible video encodes to paired transcode workers.
    pub fn with_remote(mut self, remote: Arc<RemoteDispatcher>) -> Self {
        self.remote = Some(remote);
        self
    }

    pub fn remote(&self) -> Option<&Arc<RemoteDispatcher>> {
        self.remote.as_ref()
    }

    pub fn with_bad_backend_ttl(mut self, ttl: Duration) -> Self {
        self.bad_backend_ttl = ttl;
        self
    }

    pub fn config(&self) -> &SessionManagerConfig {
        &self.config
    }

    /// Current temporary usage, including live HLS children sharing this root. Walks the
    /// directory on a blocking thread.
    pub async fn temp_usage_bytes(&self) -> u64 {
        let dir = self.config.transcode_dir.clone();
        tokio::task::spawn_blocking(move || dir_size_bytes(dir.as_std_path())).await.unwrap_or(0)
    }

    /// Check whether `(backend, codec)` is currently marked bad in the TTL tracker (M4.9).
    pub fn is_backend_bad(&self, backend: Backend, codec: &str) -> bool {
        let now = Instant::now();
        let Ok(mut map) = self.bad_backends.write() else {
            return false;
        };
        map.retain(|_, exp| *exp > now);
        map.contains_key(&(backend, codec.to_ascii_lowercase()))
    }

    /// Number of active sessions (both video transcode and remux).
    pub fn active_count(&self) -> usize {
        self.sessions.read().map(|m| m.len()).unwrap_or(0)
    }

    /// Number of reserved video encoders (one per rendition).
    pub fn active_video_transcode_count(&self) -> usize {
        self.sessions
            .read()
            .map(|m| {
                m.values()
                    .filter(|s| s.is_video_transcode && !s.is_remote())
                    .map(|s| s.base_pipeline.output.renditions.len().max(1))
                    .sum::<usize>()
                    + self.live_video.load(Ordering::Acquire)
            })
            .unwrap_or(0)
    }

    /// Reserve an encoder slot for live HLS under the same admission lock as VOD.
    pub async fn reserve_video_capacity(&self) -> Result<VideoCapacity> {
        let _admission = self.admission.lock().await;
        if self.closed.load(Ordering::Acquire) || !self.has_video_transcode_capacity() {
            return Err(Error::Unavailable("video encoder capacity unavailable".into()));
        }
        self.live_video.fetch_add(1, Ordering::AcqRel);
        Ok(VideoCapacity(self.live_video.clone()))
    }

    /// Whether at least one video transcode slot is free.
    pub fn has_video_transcode_capacity(&self) -> bool {
        self.active_video_transcode_count() < self.config.max_video_sessions
    }

    /// Look up an active session by ID.
    pub fn get_session(&self, id: &str) -> Option<Arc<HlsSession>> {
        self.sessions.read().ok()?.get(id).cloned()
    }

    /// Create a new HLS session, write master and media playlists up front, and start FFmpeg.
    pub async fn create_session(&self, req: CreateSessionReq) -> Result<Arc<HlsSession>> {
        let default_fallbacks = if req.pipeline.backend != Backend::Software {
            vec![Backend::Software]
        } else {
            Vec::new()
        };
        self.create_session_with_fallbacks(req, default_fallbacks).await
    }

    /// Create a new HLS session with an explicit ordered list of fallback [`Backend`]s (M4.9).
    pub async fn create_session_with_fallbacks(
        &self,
        req: CreateSessionReq,
        mut fallback_backends: Vec<Backend>,
    ) -> Result<Arc<HlsSession>> {
        // Hold admission until insertion or failure; counting under the map lock
        // alone leaves a race while playlists are written and FFmpeg is started.
        let _admission = self.admission.lock().await;
        if self.closed.load(Ordering::Acquire) {
            return Err(Error::Unavailable("playback server is shutting down".into()));
        }
        // Reap any expired sessions first so their slots and disk space are reclaimed.
        self.run_maintenance_once().await;

        if req.generated_playlist_start_ms.is_some()
            && (req.pipeline.start_ms != 0 || req.pipeline.output.start_number != 0)
        {
            return Err(Error::Validation(
                "generated HLS timeline must start at source zero".into(),
            ));
        }
        let is_video_transcode = matches!(req.pipeline.video, VideoOp::Encode { .. });
        {
            let map = self.sessions.read().map_err(|_| {
                Error::Internal(std::io::Error::other("session map lock poisoned").into())
            })?;
            if is_video_transcode {
                let active_video = map
                    .values()
                    .filter(|s| s.is_video_transcode && !s.is_remote())
                    .map(|s| s.base_pipeline.output.renditions.len().max(1))
                    .sum::<usize>()
                    + self.live_video.load(Ordering::Acquire);
                // A session a worker will encode does not need a local encoder slot. If the
                // worker later fails, the session falls back locally even when that overshoots.
                if active_video.saturating_add(req.pipeline.output.renditions.len().max(1))
                    > self.config.max_video_sessions
                    && !self.remote.as_ref().is_some_and(|r| r.can_accept(&req.pipeline))
                {
                    return Err(Error::Unavailable(format!(
                        "maximum concurrent video transcode sessions ({}) reached",
                        self.config.max_video_sessions
                    )));
                }
            } else {
                let active_remux = map.values().filter(|s| !s.is_video_transcode).count();
                if active_remux >= self.config.max_remux_sessions {
                    return Err(Error::Unavailable(format!(
                        "maximum concurrent remux sessions ({}) reached",
                        self.config.max_remux_sessions
                    )));
                }
            }
        }

        let session_id = new_session_id()?;
        let session_dir = self.config.transcode_dir.join(&session_id);
        for (rendition, _) in &req.media_playlists {
            validate_rendition_name(rendition)?;
        }
        // Write master.m3u8 and <rendition>/index.m3u8 up front before FFmpeg spawns.
        {
            let dir = session_dir.clone();
            let master = req.master_playlist.clone();
            let media = req.media_playlists.clone();
            blocking(move || write_playlists(&dir, &master, &media)).await?;
        }

        let mut base_pipeline = req.pipeline;
        base_pipeline.output.dir = session_dir.clone();
        let initial_segment = base_pipeline.output.start_number;

        // Skip any primary or fallback backends already marked bad in the TTL tracker
        let codec_name = match &base_pipeline.video {
            VideoOp::Encode { codec, .. } => codec.as_str().to_owned(),
            _ => "h264".to_owned(),
        };
        fallback_backends.retain(|b| {
            (*b == Backend::Software
                && (base_pipeline.output.renditions.len() == 1
                    || base_pipeline.backend == Backend::Software))
                || ((base_pipeline.output.renditions.len() == 1 || b.is_gpu())
                    && !self.is_backend_bad(*b, &codec_name))
        });
        let mut active_backend = base_pipeline.backend;
        if active_backend != Backend::Software
            && self.is_backend_bad(active_backend, &codec_name)
            && !fallback_backends.is_empty()
        {
            active_backend = fallback_backends.remove(0);
        }

        let session = Arc::new(HlsSession {
            id: session_id.clone(),
            user_id: req.user_id,
            part_id: req.part_id,
            dir: session_dir,
            duration_ms: req.duration_ms,
            is_video_transcode,
            ffmpeg_bin: self.config.ffmpeg_bin.clone(),
            base_pipeline,
            caps: self.config.caps.clone(),
            ahead_segments: self.config.ahead_segments,
            segment_wait_timeout: self.config.segment_wait_timeout,
            fast_start_segments: req.fast_start_segments,
            generated_playlist_start_ms: req.generated_playlist_start_ms,
            bad_backends: self.bad_backends.clone(),
            bad_backend_ttl: self.bad_backend_ttl,
            remote: self.remote.clone(),
            seek_times: self.seek_times.clone(),
            remote_active: AtomicBool::new(false),
            state: Mutex::new(SessionState {
                closed: false,
                child: None,
                last_exit_failed: false,
                last_spawn_at: Instant::now(),
                active_backend,
                fallback_backends,
                paused: false,
                #[cfg(windows)]
                suspended_threads: None,
                current_start_segment: initial_segment,
                renditions: HashMap::new(),
                last_requested_segment: initial_segment,
                last_access: Instant::now(),
                restart_count: 0,
                remote_job: None,
                remote_worker: None,
                remote_disabled: false,
                remote_failover: false,
                seek_started: None,
            }),
        });

        // Spawn FFmpeg immediately for the initial segment.
        {
            let mut st = session.state.lock().await;
            if let Err(e) = session.spawn_at_segment_locked(&mut st, initial_segment).await {
                let _ = tokio::fs::remove_dir_all(session.dir.as_std_path()).await;
                return Err(e);
            }
        }

        if let Ok(mut map) = self.sessions.write() {
            map.insert(session_id, session.clone());
        }

        Ok(session)
    }

    /// Stop and clean up a specific session by ID.
    pub async fn stop_session(&self, id: &str) -> bool {
        if let Some(session) = self.get_session(id) {
            // Keep the session discoverable until cleanup finishes. If this caller is
            // cancelled, the periodic reaper must still own the child and directory.
            session.shutdown().await;
            if let Ok(mut map) = self.sessions.write() {
                map.remove(id);
            }
            true
        } else {
            false
        }
    }

    /// Permanently close admission before stopping all sessions on server shutdown.
    pub async fn close(&self) {
        let _admission = self.admission.lock().await;
        self.closed.store(true, Ordering::Release);
        self.shutdown_all().await;
    }

    /// Stop all active sessions and delete their temporary directories.
    pub async fn shutdown_all(&self) {
        let all: Vec<Arc<HlsSession>> = self
            .sessions
            .write()
            .map(|mut m| m.drain().map(|(_, s)| s).collect())
            .unwrap_or_default();
        for session in all {
            session.shutdown().await;
        }
    }

    /// Run one maintenance pass:
    /// 1. Reap sessions that have exceeded `inactivity_timeout` (default 60 s).
    /// 2. Tick ahead-segment throttling on active sessions.
    /// 3. Enforce global disk quota on `transcode_dir`.
    pub async fn run_maintenance_once(&self) {
        let snapshot: Vec<Arc<HlsSession>> =
            self.sessions.read().map(|m| m.values().cloned().collect()).unwrap_or_default();

        let now = Instant::now();
        let mut expired_ids = Vec::new();
        for session in &snapshot {
            if session.mark_expired(now, self.config.inactivity_timeout).await {
                expired_ids.push(session.id.clone());
            } else {
                session.tick_throttle().await;
            }
        }

        for id in expired_ids {
            tracing::info!(session_id = %id, "cleaning up inactive HLS session");
            self.stop_session(&id).await;
        }

        self.enforce_disk_quota().await;
    }

    /// Enforce `config.temp_quota_bytes` across the transcode directory by first pruning old
    /// already-played `.m4s` segments and then evicting the oldest inactive sessions if needed.
    pub async fn enforce_disk_quota(&self) {
        if self.temp_usage_bytes().await <= self.config.temp_quota_bytes {
            return;
        }

        let mut sessions: Vec<(Instant, u32, Arc<HlsSession>)> = Vec::new();
        let snapshot: Vec<Arc<HlsSession>> =
            self.sessions.read().map(|m| m.values().cloned().collect()).unwrap_or_default();

        for s in snapshot {
            sessions.push((s.last_access().await, s.last_requested_segment().await, s));
        }
        // Oldest-accessed session first.
        sessions.sort_by_key(|(last, _, _)| *last);

        // Pass 1: delete segments that were already played. Generated EVENT playlists (Cast)
        // keep advertising every published segment, so they keep a minute behind the viewer;
        // seeking further back starts a new stream at the target anyway.
        let mut played: Vec<(Utf8PathBuf, u32)> = Vec::new();
        for (_, last_req, session) in &sessions {
            let keep_behind = if session.generated_playlist_start_ms.is_some() { 10 } else { 1 };
            if *last_req > keep_behind && *last_req != u32::MAX {
                for idx in 0..session.base_pipeline.output.renditions.len() {
                    played.push((
                        session.base_pipeline.output.rendition_dir(idx),
                        last_req - keep_behind,
                    ));
                }
            }
        }
        let _ = tokio::task::spawn_blocking(move || remove_played(&played)).await;

        if self.temp_usage_bytes().await <= self.config.temp_quota_bytes {
            return;
        }

        // Pass 2: evict least-recently-used sessions until under quota. A session someone is
        // watching right now is never stopped to make room: that cut playback mid-film.
        for (last_access, _, session) in &sessions {
            if self.temp_usage_bytes().await <= self.config.temp_quota_bytes {
                break;
            }
            if last_access.elapsed() < self.config.quota_active_grace {
                tracing::warn!(
                    session_id = %session.id,
                    quota_bytes = self.config.temp_quota_bytes,
                    "transcode disk quota exceeded by a session in use; keeping it"
                );
                continue;
            }
            tracing::warn!(
                session_id = %session.id,
                quota_bytes = self.config.temp_quota_bytes,
                "evicting HLS session to enforce transcode disk quota"
            );
            self.stop_session(&session.id).await;
        }
    }
}

fn validate_rendition_name(rendition: &str) -> Result<()> {
    if rendition.is_empty()
        || rendition.contains('/')
        || rendition.contains('\\')
        || rendition.contains("..")
        || rendition.contains('\0')
    {
        return Err(Error::Validation("invalid HLS rendition name".into()));
    }
    Ok(())
}

fn poll_child_state(st: &mut SessionState) -> bool {
    let Some(child) = st.child.as_mut() else {
        return false;
    };
    match child.try_wait() {
        Ok(Some(status)) => {
            st.last_exit_failed = !status.success();
            st.child = None;
            false
        }
        Ok(None) => true,
        Err(_) => {
            st.last_exit_failed = true;
            st.child = None;
            false
        }
    }
}

async fn kill_existing_child(st: &mut SessionState) {
    st.resume_child();
    if let Some(child) = st.child.as_mut() {
        let _ = child.kill().await;
        let _ = child.wait().await;
        st.child = None;
    }
}

#[cfg(unix)]
fn send_unix_signal(pid: u32, sig_flag: &str) -> bool {
    std::process::Command::new("kill")
        .args([sig_flag, &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

async fn file_has_data(path: &Path) -> bool {
    tokio::fs::metadata(path).await.is_ok_and(|meta| meta.is_file() && meta.len() > 0)
}

/// Runs file work on a blocking thread so a slow disk does not stall a Tokio worker.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(Error::internal)?
}

/// Makes each rendition folder and removes its playlist and the segments from `segment_num`
/// on, so a restarted FFmpeg cannot leave stale files behind reused URLs.
#[allow(clippy::disallowed_methods)] // runs on a blocking thread
fn clear_renditions_from(dirs: &[Utf8PathBuf], segment_num: u32) -> Result<()> {
    for dir in dirs {
        std::fs::create_dir_all(dir.as_std_path()).map_err(|e| Error::Internal(Box::new(e)))?;
        // Invalidate the old playlist before the new writer can reuse segment URLs.
        remove_if_exists(dir.join("ffmpeg.m3u8").as_std_path())?;
        for entry in std::fs::read_dir(dir.as_std_path()).map_err(Error::internal)?.flatten() {
            let name = entry.file_name();
            if let Some(index) = name
                .to_str()
                .and_then(|name| {
                    name.strip_suffix(".m4s").or_else(|| name.strip_suffix(".m4s.tmp"))
                })
                .and_then(|index| index.parse::<u32>().ok())
                && index >= segment_num
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Ok(())
}

/// Deletes segments `0..below` of each rendition folder (already played).
#[allow(clippy::disallowed_methods)] // runs on a blocking thread
fn remove_played(played: &[(Utf8PathBuf, u32)]) {
    for (dir, below) in played {
        for seg in 0..*below {
            let _ = std::fs::remove_file(dir.join(format!("{seg}.m4s")).as_std_path());
        }
    }
}

/// The session folder with `master.m3u8` and one `<rendition>/index.m3u8` each.
#[allow(clippy::disallowed_methods)] // runs on a blocking thread
fn write_playlists(dir: &Utf8Path, master: &str, media: &[(String, String)]) -> Result<()> {
    let internal = |e: std::io::Error| Error::Internal(Box::new(e));
    std::fs::create_dir_all(dir.as_std_path()).map_err(internal)?;
    std::fs::write(dir.join("master.m3u8").as_std_path(), master).map_err(internal)?;
    for (rendition, playlist) in media {
        let r_dir = dir.join(rendition);
        std::fs::create_dir_all(r_dir.as_std_path()).map_err(internal)?;
        std::fs::write(r_dir.join("index.m3u8").as_std_path(), playlist).map_err(internal)?;
    }
    Ok(())
}

#[allow(clippy::disallowed_methods)] // runs on a blocking thread
fn remove_if_exists(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(Error::from(error)),
    }
}

#[allow(clippy::disallowed_methods)] // runs on a blocking thread
fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            total = total.saturating_add(dir_size_bytes(&entry.path()));
        } else if let Ok(meta) = entry.metadata() {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn new_session_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| {
        Error::Internal(std::io::Error::other(format!("getrandom failed: {e}")).into())
    })?;
    let mut hex = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

/// Select an actual completed fragment by its muxer-reported cumulative duration.
fn generated_segment_at(playlist: &str, goal_ms: u64) -> Option<u32> {
    let mut elapsed_ms = 0.0;
    let mut duration_ms = None;
    let mut last = None;
    for line in playlist.lines() {
        if let Some(value) = line.strip_prefix("#EXTINF:") {
            let seconds: f64 = value.split(',').next()?.parse().ok()?;
            if !seconds.is_finite() || seconds <= 0.0 {
                return None;
            }
            duration_ms = Some(seconds * 1000.0);
        } else if let Some(index) = line.strip_suffix(".m4s").and_then(|v| v.parse::<u32>().ok()) {
            elapsed_ms += duration_ms.take()?;
            last = Some(index);
            if elapsed_ms >= goal_ms as f64 {
                return last;
            }
        }
    }
    // The last frame/audio packet can end just short of container duration.
    if playlist.lines().any(|line| line == "#EXT-X-ENDLIST")
        && elapsed_ms > 0.0
        && elapsed_ms + 100.0 >= goal_ms as f64
    {
        last
    } else {
        None
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::pipeline::{AudioOp, HlsOutput, Rendition, SubtitleOp};
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn playlist_growth_updates_only_the_matching_rendition() {
        let primary = tempfile::tempdir().unwrap();
        let secondary = tempfile::tempdir().unwrap();
        let prefix = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2.0,\n5.m4s\n";
        let primary_playlist = primary.path().join("ffmpeg.m3u8");
        tokio::fs::write(&primary_playlist, prefix).await.unwrap();
        tokio::fs::write(secondary.path().join("ffmpeg.m3u8"), prefix).await.unwrap();
        let mut high = RenditionProgress::default();
        let mut low = RenditionProgress::default();
        high.refresh(primary.path()).await;
        low.refresh(secondary.path()).await;
        assert_eq!(high.head, Some(5));
        assert_eq!(low.head, Some(5));

        tokio::fs::write(&primary_playlist, format!("{prefix}#EXTINF:2.0,\n6.m4s\n"))
            .await
            .unwrap();
        high.refresh(primary.path()).await;
        low.refresh(secondary.path()).await;
        assert_eq!(high.completed, HashSet::from([5, 6]));
        assert_eq!(high.head, Some(6));
        assert_eq!(low.completed, HashSet::from([5]));
        assert_eq!(low.head, Some(5));
    }

    #[cfg(unix)]
    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn cancelled_stop_stays_registered_and_closed_sessions_finish_cleanup() {
        let temp = tempfile::tempdir().unwrap();
        let binary = temp.path().join("stall.sh");
        std::fs::write(&binary, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let directory = Utf8PathBuf::from_path_buf(temp.path().join("hls")).unwrap();
        let manager = SessionManager::new(SessionManagerConfig::new(
            binary,
            directory,
            PlatformProfile::Generic,
        ))
        .unwrap();
        let session = manager
            .create_session(CreateSessionReq {
                user_id: UserId(1),
                part_id: PartId(1),
                duration_ms: 600000,
                pipeline: Pipeline {
                    input: Utf8PathBuf::from_path_buf(temp.path().join("input.mp4")).unwrap(),
                    start_ms: 0,
                    video: VideoOp::Copy,
                    audio: AudioOp::None,
                    subtitle: SubtitleOp::None,
                    backend: Backend::Software,
                    output: HlsOutput {
                        dir: Utf8PathBuf::from("unused"),
                        segment_secs: 6,
                        start_number: 0,
                        renditions: vec![Rendition {
                            name: "0".into(),
                            width: None,
                            max_bitrate: 1000000,
                        }],
                    },
                },
                master_playlist: "#EXTM3U\n".into(),
                media_playlists: vec![("0".into(), "#EXTM3U\n".into())],
                fast_start_segments: false,
                generated_playlist_start_ms: None,
            })
            .await
            .unwrap();
        // Keep stop suspended at the session lock, then drop its caller like a disconnected HTTP request.
        let mut state = session.state.lock().await;
        let stopping_manager = manager.clone();
        let id = session.id.clone();
        let stopping = tokio::spawn(async move { stopping_manager.stop_session(&id).await });
        tokio::time::sleep(Duration::from_millis(10)).await;
        stopping.abort();
        assert!(stopping.await.unwrap_err().is_cancelled());
        assert_eq!(manager.active_count(), 1, "cleanup ownership must survive caller cancellation");
        // Also cover a cancellation after a shutdown has claimed the closed flag.
        state.closed = true;
        drop(state);
        manager.run_maintenance_once().await;
        assert_eq!(manager.active_count(), 0);
        assert!(session.ffmpeg_pid().await.is_none());
        assert!(!session.dir.exists());
        assert!(session.renew_activity().await.is_err());
    }
}
