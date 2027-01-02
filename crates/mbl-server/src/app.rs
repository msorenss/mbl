use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use mbl_api::{AppState, ServerInfo};
use mbl_core::events::EventBus;
use mbl_db::{Db, DbOptions};
use mbl_jobs::{JobRunner, RunnerConfig};
use mbl_platform::PlatformProfile;
use mbl_scanner::{ScanHandler, Scanner};
use tokio_util::sync::CancellationToken;

use crate::config::{Config, Paths};

/// A fully wired server, ready to serve.
pub struct Server {
    pub config: Config,
    pub paths: Paths,
    pub db: Db,
    pub services: mbl_service::Services,
    pub events: EventBus,
    pub router: Router,
    runner: JobRunner,
    stop: CancellationToken,
}

/// Create directories, open the database, register background jobs and build the router.
pub async fn build(config: Config) -> anyhow::Result<Server> {
    build_runtime(config, mbl_api::logs::RecentLogs::default(), None).await
}

pub(crate) async fn build_runtime(
    config: Config,
    recent_logs: mbl_api::logs::RecentLogs,
    restart: Option<Arc<tokio::sync::Notify>>,
) -> anyhow::Result<Server> {
    let unreadable = mbl_remote::set_trusted_proxies(&config.server.trusted_proxies);
    if !unreadable.is_empty() {
        tracing::warn!(entries = ?unreadable, "ignoring trusted_proxies entries that are not addresses or networks");
    }
    let mut paths = config.paths();
    let mut transcode_quota = config.transcode.temp_quota_mb.saturating_mul(1024 * 1024);
    if let Some((dir, quota)) = transcode_in_memory(&config) {
        tracing::info!(dir = %dir, quota_mb = quota / (1024 * 1024), "transcoding in memory");
        // Segments from earlier runs on the disk are scratch; they would never be cleaned.
        let old = paths.data.join("transcode");
        if config.paths.transcode_dir.trim().is_empty() && old.as_std_path().is_dir() {
            let _ = std::fs::remove_dir_all(old.as_std_path());
        }
        paths.transcode = dir;
        transcode_quota = quota;
    }
    for dir in [&paths.data, &paths.cache, &paths.transcode] {
        std::fs::create_dir_all(dir)?;
    }

    let cpus = std::thread::available_parallelism().map(usize::from).unwrap_or(2);
    let db_opts = DbOptions::for_memory(mbl_platform::system::total_memory_bytes(), cpus);
    let db = Db::connect(&paths.db_file, &db_opts).await?;
    let profile = mbl_platform::system::detect_profile();

    let tools = match mbl_probe::FfTools::locate(
        &config.transcode.ffmpeg_path,
        &config.transcode.ffprobe_path,
    )
    .await
    {
        Ok(tools) => {
            tracing::info!(version = %tools.version().await.unwrap_or_default(), ffprobe = ?tools.ffprobe, "FFmpeg found");
            Some(tools)
        }
        Err(e) => {
            tracing::warn!(error = %e, "FFmpeg not available: scanning and playback will not work");
            None
        }
    };

    let ffmpeg_bin = tools
        .as_ref()
        .map(|t| t.ffmpeg.clone())
        .unwrap_or_else(|| std::path::PathBuf::from("ffmpeg"));
    let mut hls_cfg =
        mbl_transcode::SessionManagerConfig::new(ffmpeg_bin, paths.transcode.clone(), profile);
    if config.transcode.max_sessions > 0 {
        hls_cfg.max_video_sessions = usize::try_from(config.transcode.max_sessions).unwrap_or(1);
    }
    hls_cfg.ahead_segments = config.transcode.ahead_segments.max(1);
    // Gyan's FFmpeg (Windows) has no `tonemap_cuda`: NVENC then tone maps HDR with libplacebo, or
    // with zscale on the processor, instead of leaving the colours pale.
    if tools.is_some() && !profile.is_pi_or_arm() {
        let filters = mbl_hwaccel::probe_ffmpeg(&hls_cfg.ffmpeg_bin);
        hls_cfg.caps.cuda_tonemap = filters.supports_tonemap_cuda;
        hls_cfg.caps.card_tonemap = !filters.supports_tonemap_cuda
            && filters.supports_libplacebo
            && filters.has_encoder("h264_nvenc")
            && mbl_transcode::card_tonemap_works(&hls_cfg.ffmpeg_bin);
    }
    hls_cfg.temp_quota_bytes = transcode_quota;
    let hls_manager = mbl_transcode::SessionManager::new(hls_cfg)?;
    // Paired transcode workers take eligible encodes; the shared broker lives in both the
    // session manager and the worker API.
    let workers = mbl_service::WorkerService::new(Arc::new(db.clone()));
    let dispatcher = Arc::new(mbl_transcode::RemoteDispatcher::new(workers.source_signer()));
    let hls_manager = hls_manager.with_remote(dispatcher.clone());
    // AI engines on the graphics card (Ollama, DirectML) give way while every encoder slot is
    // taken, as the NPU gives way to Frigate.
    {
        let hls = hls_manager.clone();
        mbl_ai::set_gpu_busy_probe(move || !hls.has_video_transcode_capacity());
    }

    let events = EventBus::default();
    let mut runner =
        JobRunner::new(db.clone(), events.clone(), RunnerConfig { profile, ..Default::default() });
    let probe_concurrency = match config.scanner.probe_concurrency {
        0 => default_probe_concurrency(profile, cpus),
        n => usize::try_from(n).unwrap_or(1),
    };
    let scanner = Scanner::new(
        db.clone(),
        tools.clone(),
        events.clone(),
        Some(runner.queue()),
        probe_concurrency,
    );
    let node_scanner = scanner.clone();
    runner.register(Arc::new(ScanHandler { scanner }));

    let settings_repo = mbl_db::repo::settings::SettingsRepo::new(db.clone());
    let saved_key = settings_repo.get("tmdb_api_key").await.ok().flatten();
    let effective_key = match (saved_key.as_deref(), config.metadata.tmdb_api_key.trim()) {
        (Some(saved), _) if !saved.trim().is_empty() => saved.trim().to_string(),
        (_, cfg) if !cfg.is_empty() => {
            if let Err(e) = settings_repo.set("tmdb_api_key", cfg).await {
                tracing::warn!(error = %e, "could not store the TMDB key from mbl.toml; it is used for this run only");
            }
            cfg.to_string()
        }
        _ => String::new(),
    };

    let tmdb = match effective_key.as_str() {
        "" => None,
        key => {
            let mut tmdb = mbl_metadata::TmdbConfig::new(key, config.metadata.language.clone());
            tmdb.cache_dir = Some(paths.cache.join("http/tmdb").into_std_path_buf());
            Some(mbl_metadata::TmdbClient::new(tmdb)?)
        }
    };
    let matcher = mbl_metadata::Matcher::new(db.clone(), tmdb, events.clone());
    runner.register(Arc::new(mbl_metadata::MatchHandler { matcher, jobs: Some(runner.queue()) }));
    runner
        .register(Arc::new(mbl_metadata::RefreshHandler { db: db.clone(), jobs: runner.queue() }));

    let images = mbl_images::ImageStore::new(paths.cache.as_std_path())?;
    runner.register(Arc::new(mbl_service::ArtworkFetchHandler {
        images: mbl_service::ImageService::new(db.clone(), images.clone()),
    }));
    runner.register(Arc::new(mbl_mcp::McpAuditPruneHandler { db: db.clone() }));

    let info = ServerInfo::current(
        env!("CARGO_PKG_VERSION"),
        env!("MBL_GIT_COMMIT"),
        env!("MBL_BUILD_TIMESTAMP"),
        profile,
    )
    .with_network(
        mbl_service::server_id::ensure_server_id(&db).await?,
        config.server.port,
        config.server.public_url.clone(),
    );
    let secure_cookies = config.server.public_url.starts_with("https://");
    let stream = mbl_service::StreamService::new(db.clone())
        .with_hls(hls_manager)
        .with_cache_dir(paths.cache.as_std_path());
    let mut state = AppState::new(
        db.clone(),
        runner.queue(),
        images,
        events.clone(),
        stream,
        info,
        secure_cookies,
    );
    state.recent_logs = recent_logs;
    state.services.restart = restart;
    let stop = state.stop.clone();
    state.services.workers = workers.with_dispatcher(dispatcher);
    state.services.nodes = state.services.nodes.clone().with_scanner(node_scanner);
    state.services.online = state.services.online.with_tools(tools.clone());
    state.services.livetv = state
        .services
        .livetv
        .with_stream(state.services.stream.clone())
        .with_recordings(paths.data.join("recordings").into_std_path_buf(), tools)
        .with_recording_storage(config.dvr.policy()?)
        .with_jobs(runner.queue());
    state.services.cameras =
        state.services.cameras.clone().with_stream(state.services.stream.clone());
    state.services.hw = mbl_service::HwService::new(db.clone(), state.services.stream.clone());
    state.services.intelligence =
        state.services.intelligence.with_stream(state.services.stream.clone());
    state.services.downloads =
        state.services.downloads.clone().with_stream(state.services.stream.clone());
    runner.register(Arc::new(mbl_service::DownloadJobHandler {
        downloads: state.services.downloads.clone(),
    }));
    runner.register(Arc::new(mbl_service::OptimizeJobHandler {
        intelligence: state.services.intelligence.clone(),
    }));
    state.services.playback = state
        .services
        .playback
        .with_stream(state.services.stream.clone())
        .with_hw(state.services.hw.clone())
        .with_remote_policy(state.services.remote.bandwidth().clone(), &config.server.public_url);
    state.services.companion = state
        .services
        .companion
        .clone()
        .with_playback(state.services.playback.clone())
        .with_stream(state.services.stream.clone());
    runner.register(Arc::new(mbl_service::RecordingExtrasJobHandler {
        livetv: state.services.livetv.clone(),
        playback: state.services.playback.clone(),
    }));
    runner.register(Arc::new(mbl_service::MarkerAnalysisJobHandler {
        intelligence: state.services.intelligence.clone(),
        playback: state.services.playback.clone(),
    }));
    runner.register(Arc::new(mbl_service::SceneIndexJobHandler {
        intelligence: state.services.intelligence.clone(),
        playback: state.services.playback.clone(),
    }));
    runner.register(Arc::new(mbl_service::music::MusicAnalysisJobHandler {
        music: state.services.music.clone(),
        playback: state.services.playback.clone(),
    }));
    runner.register(Arc::new(mbl_service::stems::StemJobHandler {
        stems: state.services.stems.clone(),
    }));
    runner.register(Arc::new(mbl_service::karaoke_made::KaraokeMadeJobHandler {
        made: state.services.karaoke_made.clone(),
        playback: state.services.playback.clone(),
    }));
    runner.register(Arc::new(mbl_service::RatingsJobHandler {
        ratings: state.services.ratings.clone(),
    }));
    runner.register(Arc::new(mbl_service::SubtitleJobHandler {
        stream: state.services.stream.clone(),
        playback: state.services.playback.clone(),
    }));
    runner.register(Arc::new(mbl_service::TrickplayJobHandler {
        intelligence: state.services.intelligence.clone(),
        playback: state.services.playback.clone(),
    }));
    state.services.remote =
        state.services.remote.clone().with_public_url(config.server.public_url.clone());
    state.services.remote.restore_policy().await?;
    runner.set_activity_probe(Arc::new(state.services.playback.clone()));
    let services = state.services.clone();
    services.assistant.set_backend(Arc::new(
        mbl_mcp::assistant::AssistantRunner::new(db.clone(), services.clone())
            .with_jobs(runner.queue())
            .with_mcp_url(local_mcp_url(&config.server.bind, config.server.port)),
    ));
    services.linked_servers.set_client(Arc::new(mbl_mcp::linked::McpLinkedClient));
    let mcp_state = mbl_mcp::McpState::new(
        db.clone(),
        services.clone(),
        mbl_mcp::McpConfig {
            enabled: config.mcp.enabled,
            allow_wan: config.mcp.allow_wan,
            allowed_origins: config.mcp.allowed_origins.clone(),
        },
    )
    .with_public_url(config.server.public_url.clone())
    .with_logs_dir(Some(paths.logs.clone()))
    .with_jobs(Some(runner.queue()));
    let jellyfin = mbl_api::jellyfin::Jellyfin::new(state.clone());
    let router = mbl_api::router(state)
        .merge(mbl_mcp::router(mcp_state))
        .fallback(move |req: axum::extract::Request| crate::web::fallback(jellyfin.clone(), req))
        .layer(axum::middleware::map_request(|req: axum::extract::Request| async move {
            mbl_service::http_base::host_from_authority(req)
        }));

    Ok(Server { config, paths, db, services, events, router, runner, stop })
}

fn default_probe_concurrency(profile: PlatformProfile, cpus: usize) -> usize {
    match profile {
        PlatformProfile::Pi4 | PlatformProfile::Pi5 => 2,
        _ => (cpus / 2).max(1),
    }
}

impl Server {
    /// Start background jobs, bind and serve until `shutdown` resolves, then close the database.
    pub async fn serve(
        self,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> anyhow::Result<()> {
        // Bind before starting any background tasks; a port conflict must not leak workers.
        let addr = format!("{}:{}", self.config.server.bind, self.config.server.port);
        let listener = tokio::net::TcpListener::bind(&addr).await?.into_std()?;
        let server = axum_server::from_tcp(listener)?;
        let stop = self.stop.clone();
        self.start_watcher(&stop);
        let job_queue = self.runner.queue();
        let jobs = match self.runner.start(stop.clone()).await {
            Ok(jobs) => jobs,
            Err(error) => {
                stop.cancel();
                return Err(error.into());
            }
        };
        self.services.load_plugins(self.paths.data.join("plugins").as_std_path()).await;
        let plugin_admin = self.services.plugin_admin.clone();
        let youtube = self.services.youtube.clone();
        let searxng = self.services.searxng.clone();
        let plugin_stop = stop.clone();
        let plugin_updates = tokio::spawn(async move {
            // Scheduled tasks every five minutes; updates daily, the first time after ten.
            let mut update_at = std::time::Instant::now() + std::time::Duration::from_secs(600);
            loop {
                tokio::select! {
                    () = plugin_stop.cancelled() => break,
                    () = tokio::time::sleep(std::time::Duration::from_secs(300)) => {}
                }
                if let Err(error) = plugin_admin.run_due_tasks().await {
                    tracing::warn!(target: "mbl::plugins", %error, "plugin tasks could not run");
                }
                if std::time::Instant::now() < update_at {
                    continue;
                }
                update_at = std::time::Instant::now() + std::time::Duration::from_secs(24 * 3600);
                let system = mbl_core::Actor {
                    user_id: mbl_core::UserId(0),
                    is_admin: true,
                    library_access: mbl_core::LibraryAccess::All,
                    is_managed: false,
                    content_rating_ceiling: None,
                };
                youtube.daily().await;
                searxng.daily().await;
                match plugin_admin.auto_update(&system).await {
                    Ok(done) if !done.is_empty() => {
                        tracing::info!(target: "mbl::plugins", updated = done.len(), "plugin updates installed");
                    }
                    Ok(_) => {}
                    Err(error) => {
                        tracing::warn!(target: "mbl::plugins", %error, "plugin update check failed")
                    }
                }
            }
        });
        let playback = spawn_playback_maintenance(
            self.services.playback.clone(),
            self.services.livetv.clone(),
            self.services.cameras.clone(),
            stop.clone(),
        );
        let recordings = tokio::spawn(crate::recorder::run(
            self.db.clone(),
            self.services.livetv.clone(),
            self.services.playback.clone(),
            self.services.stream.ffmpeg_bin().to_path_buf(),
            self.paths.data.join("recordings").into_std_path_buf(),
            stop.clone(),
        ));

        let cert_db = self.db.clone();
        let cert_stop = stop.clone();
        let certificates = tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = cert_stop.cancelled() => break,
                    result = mbl_service::certificates::tick(&cert_db) => {
                        if let Err(error) = result {
                            tracing::warn!(%error, "Certificate maintenance failed");
                        }
                    }
                }
                tokio::select! {
                    () = cert_stop.cancelled() => break,
                    () = tokio::time::sleep(std::time::Duration::from_secs(10)) => {}
                }
            }
        });
        let https = tokio::spawn(crate::tls::run(
            self.db.clone(),
            self.router.clone(),
            self.config.server.bind.clone(),
            stop.clone(),
        ));

        let home_network = tokio::spawn(crate::home_network::run(
            self.db.clone(),
            self.config.server.public_url.clone(),
            stop.clone(),
        ));

        let mqtt =
            tokio::spawn(crate::mqtt::run(self.db.clone(), self.services.clone(), stop.clone()));
        let webhooks = tokio::spawn(crate::webhooks::run(
            self.db.clone(),
            self.services.clone(),
            stop.clone(),
        ));

        let push_notices =
            tokio::spawn(crate::push_notices::run(self.services.clone(), stop.clone()));
        let trakt_scrobble =
            tokio::spawn(crate::trakt_scrobble::run(self.services.clone(), stop.clone()));
        let movie_nights = tokio::spawn(close_movie_nights(self.services.clone(), stop.clone()));
        let watch_groups = {
            let (syncplay, stop) = (self.services.syncplay.clone(), stop.clone());
            let karaoke = self.services.karaoke.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_millis(500));
                loop {
                    tokio::select! {
                        () = stop.cancelled() => break,
                        _ = tick.tick() => {
                            syncplay.tick();
                            karaoke.tick();
                        }
                    }
                }
            })
        };
        let maintenance = tokio::spawn(scheduled_maintenance(self.services.clone(), stop.clone()));
        tokio::spawn(first_hardware_test(self.services.hw.clone(), stop.clone()));
        if let Err(e) = self.services.hailo_models.apply_saved_setting().await {
            tracing::warn!(failure = e.code(), "could not read the NPU setting");
        }
        // Ollama, ONNX Runtime and whisper.cpp where the NPU cannot do a job.
        {
            let ai = self.services.ai_engines.clone();
            tokio::spawn(async move { ai.apply().await });
        }
        {
            // Until 3.1 MBL could start Hailo-Ollama for the assistant.
            let models = self.services.hailo_models.clone();
            tokio::spawn(async move {
                if let Err(e) = models.move_from_hailo_ollama().await {
                    tracing::warn!(failure = e.code(), "could not move the assistant's settings");
                }
            });
        }
        {
            let youtube = self.services.youtube.clone();
            tokio::spawn(async move { youtube.resume().await });
            let searxng = self.services.searxng.clone();
            tokio::spawn(async move { searxng.resume().await });
        }

        let companion = tokio::spawn(mbl_mcp::companion_bot::run(
            mbl_mcp::assistant::AssistantRunner::new(self.db.clone(), self.services.clone())
                .with_jobs(job_queue)
                .with_mcp_url(local_mcp_url(&self.config.server.bind, self.config.server.port)),
            self.services.clone(),
            self.db.clone(),
            stop.clone(),
        ));

        let jellyfin_discovery = tokio::spawn(crate::jellyfin_discovery::run(
            self.db.clone(),
            self.config.server.bind.clone(),
            self.config.server.port,
            stop.clone(),
        ));

        let ssdp = tokio::spawn(crate::ssdp::run(
            self.services.dlna.clone(),
            self.config.server.bind.clone(),
            self.config.server.port,
            stop.clone(),
        ));

        let mdns = if self.config.server.mdns {
            Some(tokio::spawn(crate::mdns::run(
                self.db.clone(),
                self.config.server.bind.clone(),
                self.config.server.port,
                stop.clone(),
            )))
        } else {
            None
        };

        tracing::info!(%addr, version = env!("CARGO_PKG_VERSION"), commit = env!("MBL_GIT_COMMIT"), "listening");
        let stop_on_signal = stop.clone();
        let handle = axum_server::Handle::new();
        let stop_http = handle.clone();
        let signal_task = tokio::spawn(async move {
            shutdown.await;
            stop_on_signal.cancel();
            stop_http.graceful_shutdown(Some(Duration::from_secs(5)));
        });
        let served = server
            .handle(handle)
            .serve(self.router.into_make_service_with_connect_info::<SocketAddr>())
            .await;
        signal_task.abort();

        stop.cancel();
        let _ = playback.await;
        let _ = recordings.await;
        let _ = https.await;
        let _ = certificates.await;
        let _ = plugin_updates.await;
        let _ = home_network.await;
        let _ = jellyfin_discovery.await;
        let _ = mqtt.await;
        let _ = webhooks.await;
        let _ = push_notices.await;
        let _ = trakt_scrobble.await;
        let _ = ssdp.await;
        let _ = companion.await;
        let _ = movie_nights.await;
        let _ = watch_groups.await;
        let _ = maintenance.await;
        if let Some(mdns) = mdns {
            let _ = mdns.await;
        }
        let _ = jobs.await;
        self.db.close().await;
        tracing::info!("stopped");
        served?;
        Ok(())
    }

    /// Start the job runner and watcher without serving HTTP (used by integration tests).
    pub async fn start_jobs(self, stop: CancellationToken) -> anyhow::Result<(Router, Db)> {
        self.start_watcher(&stop);
        if let Err(error) = self.runner.start(stop.clone()).await {
            stop.cancel();
            return Err(error.into());
        }
        spawn_playback_maintenance(
            self.services.playback.clone(),
            self.services.livetv.clone(),
            self.services.cameras.clone(),
            stop,
        );
        Ok((self.router, self.db))
    }

    fn start_watcher(&self, stop: &CancellationToken) {
        if !self.config.scanner.watch {
            return;
        }
        let cfg = mbl_scanner::WatchConfig {
            poll_interval: std::time::Duration::from_secs(
                self.config.scanner.poll_interval_secs.max(60),
            ),
            ..Default::default()
        };
        mbl_scanner::LibraryWatcher::new(self.db.clone(), self.runner.queue(), cfg)
            .spawn(stop.clone());
    }
}

/// The HTTP and integration-test server lifecycles share the same owned maintenance task.
fn spawn_playback_maintenance(
    playback: mbl_service::PlaybackService,
    livetv: mbl_service::LiveTvService,
    cameras: mbl_service::CameraService,
    stop: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                () = stop.cancelled() => break,
                _ = interval.tick() => { livetv.maintain().await; cameras.maintain().await; playback.maintain_sessions().await; },
            }
        }
        livetv.shutdown().await;
        cameras.shutdown().await;
        playback.shutdown().await;
    })
}

/// Transcoding writes several megabytes a second. On a Raspberry Pi the disk is usually an SD
/// card that other programs (Frigate's recordings) write to as well, so a busy card held up even
/// one-row database reads for seconds, and the writes wear the card. On Linux with at least 4 GB
/// of RAM the segments go to `/run/mbl/transcode` instead, when systemd made `/run/mbl` for MBL
/// (`RuntimeDirectory=mbl`; tmpfs, cleared when MBL stops). The quota is a quarter of the RAM,
/// at most half of what is free there and at most the configured quota. `None` keeps the disk:
/// another platform, too little memory, a directory set in the config, or no `/run/mbl`.
fn transcode_in_memory(config: &Config) -> Option<(camino::Utf8PathBuf, u64)> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let selection = config.transcode_selection(true, mbl_platform::system::total_memory_bytes());
    if !selection.is_tmpfs || !selection.path.parent()?.as_std_path().is_dir() {
        return None;
    }
    std::fs::create_dir_all(selection.path.as_std_path()).ok()?;
    let probe = selection.path.join(".mbl-write-test");
    std::fs::write(probe.as_std_path(), b"").ok()?;
    let _ = std::fs::remove_file(probe.as_std_path());
    let free = mbl_platform::disk::available_bytes(selection.path.as_std_path()).ok()?;
    let configured = config.transcode.temp_quota_mb.saturating_mul(1024 * 1024);
    let quota = selection.quota_bytes.min(free / 2).min(configured);
    // Too small to keep a useful stretch of a film ahead of the player.
    (quota >= 512 * 1024 * 1024).then_some((selection.path, quota))
}

/// This server's MCP endpoint as seen from the same machine, for agent programs it runs.
fn local_mcp_url(bind: &str, port: u16) -> String {
    let host = match bind.trim() {
        "" | "0.0.0.0" => "127.0.0.1".to_owned(),
        "::" | "[::]" => "[::1]".to_owned(),
        b if b.contains(':') && !b.starts_with('[') => format!("[{b}]"),
        b => b.to_owned(),
    };
    format!("http://{host}:{port}/mcp")
}

/// Database upkeep at the hour the admin chose (checked every ten minutes), and the hourly
/// ratings run.
async fn first_hardware_test(
    hw: mbl_service::HwService,
    stop: tokio_util::sync::CancellationToken,
) {
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            () = tokio::time::sleep(Duration::from_secs(60)) => {}
        }
        match hw.selftest_if_never_run().await {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => {
                tracing::warn!(failure = e.code(), "the hardware could not be tested");
                return;
            }
        }
    }
}

async fn scheduled_maintenance(
    services: mbl_service::Services,
    stop: tokio_util::sync::CancellationToken,
) {
    let mut tick = tokio::time::interval(Duration::from_secs(600));
    let mut ticks: u64 = 0;
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            _ = tick.tick() => {
                if let Err(e) = services.maintenance.run_if_due().await {
                    tracing::warn!(failure = e.code(), "scheduled database maintenance failed");
                }
                if let Err(e) = services.karaoke_recordings.sweep().await {
                    tracing::warn!(failure = e.code(), "could not tidy the karaoke recordings");
                }
                if let Err(e) = services.files.sweep().await {
                    tracing::warn!(failure = e.code(), "could not tidy exported files");
                }
                // Ratings once an hour (the first ten minutes after start, then hourly).
                if ticks % 6 == 1 {
                    if let Err(e) = services.ratings.queue(mbl_jobs::Priority::Idle).await {
                        tracing::warn!(failure = e.code(), "could not queue the ratings job");
                    }
                    // Users' own ratings and watch history with Trakt, TMDB and MDBList, in
                    // the background and in that order (a rating taken from one reaches the
                    // next in the same round).
                    let (trakt, tmdb, mdblist) = (
                        services.trakt.clone(),
                        services.tmdb_account.clone(),
                        services.mdblist_sync.clone(),
                    );
                    tokio::spawn(async move {
                        if let Err(e) = trakt.sync_all().await {
                            tracing::warn!(failure = e.code(), "Trakt sync failed");
                        }
                        if let Err(e) = tmdb.sync_all().await {
                            tracing::warn!(failure = e.code(), "TMDB rating sync failed");
                        }
                        if let Err(e) = mdblist.sync_all().await {
                            tracing::warn!(failure = e.code(), "MDBList sync failed");
                        }
                    });
                    // IMDb's episode ratings once a week, when an admin turned them on.
                    let imdb = services.imdb_episodes.clone();
                    tokio::spawn(async move {
                        if let Err(e) = imdb.run_if_due().await {
                            tracing::warn!(failure = e.code(), "IMDb episode ratings failed");
                        }
                    });
                }
                ticks += 1;
            }
        }
    }
}

/// Close voting on planned movie nights when their time comes, so members are told even when
/// no one has the page open.
async fn close_movie_nights(
    services: mbl_service::Services,
    stop: tokio_util::sync::CancellationToken,
) {
    let mut tick = tokio::time::interval(Duration::from_secs(20));
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            _ = tick.tick() => {
                if let Err(e) = services.matchmaker.decide_due().await {
                    tracing::warn!(failure = e.code(), "closing planned movie nights failed");
                }
            }
        }
    }
}

#[cfg(test)]
mod mcp_url_tests {
    use super::local_mcp_url;

    #[test]
    fn the_local_mcp_address_follows_the_bind_address() {
        assert_eq!(local_mcp_url("0.0.0.0", 8420), "http://127.0.0.1:8420/mcp");
        assert_eq!(local_mcp_url("::", 8420), "http://[::1]:8420/mcp");
        assert_eq!(local_mcp_url("192.168.1.5", 8420), "http://192.168.1.5:8420/mcp");
        assert_eq!(local_mcp_url("fe80::1", 1), "http://[fe80::1]:1/mcp");
    }
}
