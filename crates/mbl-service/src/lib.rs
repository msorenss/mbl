//! Application use cases and authorization shared by the REST API and the MCP server.
//!
//! Every method takes the acting [`Actor`](mbl_core::Actor) (or is explicitly pre-auth) and
//! performs its own permission checks; adapters never authorize on their own.

pub mod accounts;
pub mod addons;
pub mod ai;
pub mod cameras;
pub mod catalog;
mod installer;
pub mod integrations;
pub mod server;
pub mod streaming;
pub mod tv;

// The modules keep their flat paths (`mbl_service::trakt`, `crate::playback`) for callers.
pub use accounts::{auth, email, friends, ldap, oidc, password, qr, users};
pub use addons::{online, plugin_admin, plugin_http, plugins, searxng, youtube};
pub use ai::{ai_engines, assistant, companion, hailo_models, intelligence, speech, voices};
pub use catalog::{
    books, collections, deletion, file_transfer, images, imdb_episodes, import, items, jellyfin,
    karaoke_history, karaoke_key, karaoke_lists, karaoke_made, karaoke_recordings, karaoke_search,
    libraries, lyrics, matchmaker, media_match, metadata_edit, missing, music, ratings, requests,
    song_book, stems, subtitle_search, ultrastar, usdb,
};
pub use integrations::{
    arr, dlna, linked_servers, mdblist_sync, push, spotify, tmdb_account, trakt, webhooks,
};
use server::validate;
pub use server::{
    cache_sweep, certificates, events, http_base, hw, maintenance, mcp, nodes, paths, remote,
    remote_probe, server_id, stats, workers,
};
pub use streaming::{downloads, karaoke, playback, players, stream, syncplay, watch};
pub use tv::livetv;
use tv::{dvr, live_relay};

use std::sync::{Arc, RwLock};

use mbl_db::Db;

pub use arr::{
    ArrConnectionReport, ArrKind, ArrLink, ArrOption, ArrService, ArrSettings, MusicSearchHit,
    TestArrConnection, UpdateArrSettings,
};
pub use auth::{
    AuthService, Authenticated, AuthenticatedApiToken, CreateApiTokenRequest, CreateInviteRequest,
    CreatedApiToken, DeviceInfo, LoginRequest, LoginResult, RegisterInviteRequest,
};
pub use cameras::CameraService;
pub use collections::{
    CollectionRow, CollectionService, CreateCollectionRequest, CreatePlaylistRequest, PlaylistRow,
    PlaylistService, ReorderItemsRequest, UpdateCollectionRequest, UpdatePlaylistRequest,
};
pub use companion::{
    COMPANION_WAIT_MAX_MS, CommentReason, CompanionActivity, CompanionFeed, CompanionFrame,
    CompanionFrames, CompanionFrequency, CompanionMode, CompanionOptions, CompanionReaction,
    CompanionService, CompanionWake, DialogueLine, DialogueStatus, LiveSessionContext,
    MIN_COMMENT_INTERVAL_SECS, MIN_FRAME_INTERVAL_SECS, PlayerComment, PlayerComments,
    SceneAnalysis, TitleFacts,
};
pub use downloads::{
    CreateDownloadRequest, DownloadDto, DownloadFile, DownloadJobHandler, DownloadQuality,
    DownloadService, DownloadStatus,
};
pub use dvr::RecordingExtrasJobHandler;
pub use events::EventService;
pub use hw::{HwReport, HwSelftestResponse, HwService};
pub use images::{ArtworkFetchHandler, ImageFile, ImageService};
pub use import::{
    ImportService, ImportSummary, JellyfinImportItem, JellyfinImportRequest, PlexImportItem,
    PlexImportRequest,
};
pub use intelligence::{
    CreateOptimizedRequest, CreateOptimizedResponse, IndexScenesRequest, LibrarySceneIndexStatus,
    MarkerAnalysisJobHandler, MediaIntelligenceService, OptimizeJobHandler,
    QuickConnectAuthorizeRequest, QuickConnectInitRequest, QuickConnectInitResponse,
    QuickConnectPending, QuickConnectPollRequest, QuickConnectPollResponse, SceneHintInput,
    SceneIndexJobHandler, SceneSearchHit, SubtitleJobHandler, SystemHealthReport,
    TrickplayJobHandler,
};
pub use items::{Hub, ItemService, SearchGroup};
pub use libraries::{CreateLibrary, LibraryService, UpdateLibrary};
pub use livetv::LiveTvService;
pub use lyrics::{
    LyricLine, LyricWord, LyricsResponse, LyricsSettings, LyricsSource, UpdateLyricsSettings,
};
pub use matchmaker::{
    CreateMatchmakerSessionRequest, JoinMatchmakerAsGuest, MatchmakerGuestJoined,
    MatchmakerGuestLink, MatchmakerGuestTitle, MatchmakerGuestView, MatchmakerGuestVote,
    MatchmakerMatchResult, MatchmakerService, MatchmakerSessionRow, MatchmakerVoteRequest,
};
pub use mbl_playback::{Network as PlaybackNetwork, PlayMethod, StreamAction, SubtitleDelivery};
pub use mcp::{
    McpConfig, McpConfigSnippets, McpPreset, McpService, McpSnippetsRequest, McpStatus,
    UpdateMcpStatusRequest, generate_snippets, mcp_presets,
};
pub use nodes::RemoteNodeService;
pub use online::OnlineService;
pub use playback::{
    ActivePlaybackSession, PlaybackAudioTrack, PlaybackMarker, PlaybackPreview,
    PlaybackProfileInput, PlaybackProgressRequest, PlaybackRequest, PlaybackResponse,
    PlaybackService, PlaybackState, PlaybackStopRequest, PlaybackSubtitleOption,
    PlaybackSubtitleTrack,
};
pub use players::{PlayerCommand, PlayerInfo, PlayerRegistry};
pub use plugins::PluginService;
pub use ratings::{RatingsJobHandler, RatingsService};
pub use remote::{
    BandwidthUsageResponse, RemoteService, RemoteStatusResponse, UpdateRemotePolicyRequest,
};
pub use requests::{
    CreateMediaRequest, MediaRequestRow, MediaRequestService, MissingEpisodeInfo,
    StorageHardlinkReport,
};
pub use stream::{ResolvedPart, StreamService};
pub use ultrastar::{KaraokeLine, KaraokeNote, KaraokeSong, KaraokeVoice, NoteKind};
pub use users::{
    CreateUser, DeleteOwnAccountRequest, SetPinRequest, UpdateUser, UpdateUserPermissionsRequest,
    UserService, VerifyPinRequest,
};
pub use watch::{
    ProgressSyncEntry, ProgressSyncOutcome, ProgressSyncRequest, ProgressSyncResponse,
    ProgressSyncResult, WatchService, is_resume_threshold, is_watched_threshold,
};
pub use webhooks::{CreateWebhookRequest, WebhookRow, WebhookService, WebhookTestResult};
pub use workers::{WorkerBatchEstimate, WorkerService};

/// All application services, cheap to clone.
#[derive(Debug, Clone)]
pub struct Services {
    pub auth: AuthService,
    pub users: UserService,
    pub libraries: LibraryService,
    pub images: ImageService,
    pub items: ItemService,
    pub ratings: RatingsService,
    pub passwords: password::PasswordService,
    pub email: email::EmailService,
    pub push: push::PushService,
    pub trakt: trakt::TraktService,
    pub spotify: spotify::SpotifyService,
    pub tmdb_account: tmdb_account::TmdbAccountService,
    pub mdblist_sync: mdblist_sync::MdbListSyncService,
    pub imdb_episodes: imdb_episodes::ImdbEpisodeRatings,
    pub events: EventService,
    pub stream: StreamService,
    pub watch: WatchService,
    pub playback: PlaybackService,
    pub mcp: McpService,
    pub hw: HwService,
    pub intelligence: MediaIntelligenceService,
    pub remote: RemoteService,
    pub collections: CollectionService,
    pub playlists: PlaylistService,
    pub players: PlayerRegistry,
    /// Watching together (groups in memory).
    pub syncplay: syncplay::SyncPlayService,
    pub karaoke: karaoke::KaraokeService,
    /// UltraStar files from USDB (an admin's own account).
    pub usdb: usdb::UsdbService,
    pub books: books::BookService,
    pub music: music::MusicService,
    /// Karaoke: the singer apart from the backing (HTDemucs).
    pub stems: stems::StemService,
    /// Karaoke: a song or its backing track in another key.
    pub karaoke_key: karaoke_key::KaraokeKeyService,
    /// Karaoke: every song that can be sung, and where its notes come from (K7 Y6b).
    pub song_book: song_book::SongBookService,
    /// The karaoke search: the song book, USDB, songs with lyrics and YouTube.
    pub karaoke_search: karaoke_search::KaraokeSearchService,
    /// Karaoke lists: tracks and videos for an evening, in order (K7 Y6c).
    pub karaoke_lists: karaoke_lists::KaraokeListService,
    /// Karaoke files MBL makes itself.
    pub karaoke_made: karaoke_made::KaraokeMadeService,
    /// Karaoke history and top lists (K7 Y6d).
    pub karaoke_history: karaoke_history::KaraokeHistoryService,
    /// What singers recorded and kept.
    pub karaoke_recordings: karaoke_recordings::KaraokeRecordingService,
    /// Taking along what MBL has made to another server.
    pub files: file_transfer::FileTransferService,
    pub friends: friends::FriendService,
    pub oidc: oidc::OidcService,
    pub ldap: ldap::LdapService,
    pub companion: CompanionService,
    pub webhooks: WebhookService,
    pub requests: MediaRequestService,
    pub matchmaker: MatchmakerService,
    pub workers: WorkerService,
    pub nodes: RemoteNodeService,
    pub cameras: CameraService,
    pub livetv: LiveTvService,
    pub plugins: PluginService,
    pub online: OnlineService,
    pub import: ImportService,
    pub downloads: DownloadService,
    pub dlna: dlna::DlnaService,
    pub metadata: metadata_edit::MetadataEditService,
    pub assistant: assistant::AssistantService,
    pub subtitles: subtitle_search::SubtitleSearchService,
    pub missing: missing::MissingService,
    pub maintenance: maintenance::MaintenanceService,
    pub stats: stats::StatsService,
    pub jellyfin: jellyfin::JellyfinService,
    pub deletion: deletion::DeletionService,
    pub speech: speech::SpeechService,
    pub voices: voices::VoiceService,
    pub hailo_models: hailo_models::HailoModelService,
    pub ai_engines: ai_engines::AiEngineService,
    pub linked_servers: linked_servers::LinkedServerService,
    /// Installed plugins (ABI 1). Loaded by [`Services::load_plugins`] at start.
    pub plugin_admin: plugin_admin::PluginAdminService,
    pub youtube: youtube::YoutubeService,
    pub searxng: searxng::SearxngService,
    pub restart: Option<Arc<tokio::sync::Notify>>,
}

impl Services {
    /// `stream` is already set up (encoder, cache folder): every service keeps its own copy, so
    /// one set up later would not reach them.
    pub fn new(
        db: Db,
        jobs: mbl_jobs::JobQueue,
        images: mbl_images::ImageStore,
        events: mbl_core::events::EventBus,
        stream: StreamService,
    ) -> Self {
        let cache_dir = stream.cache_dir().map(std::path::Path::to_path_buf);
        let auth = AuthService::new(db.clone());
        let watch = WatchService::new(db.clone(), events.clone());
        let hw = HwService::new(db.clone(), stream.clone());
        let playback =
            PlaybackService::new(db.clone(), auth.clone(), stream.clone(), watch.clone())
                .with_hw(hw.clone());
        let intelligence =
            MediaIntelligenceService::new(db.clone(), auth.clone(), stream.clone(), jobs.clone());
        let mcp = McpService::new(db.clone(), Arc::new(RwLock::new(McpConfig::default())));
        let tailscale = Arc::new(mbl_remote::TailscaleClient::from_platform_default());
        let bandwidth = Arc::new(mbl_remote::BandwidthManager::default());
        let remote = RemoteService::new(db.clone(), tailscale, bandwidth);
        let db_arc = Arc::new(db.clone());
        let collections = CollectionService::new(db_arc.clone());
        let playlists = PlaylistService::new(db_arc.clone());
        let players = PlayerRegistry::new();
        let companion = CompanionService::new().with_playback(playback.clone()).with_db(db.clone());
        let webhooks = WebhookService::new(db_arc.clone());
        let requests = MediaRequestService::new(db_arc.clone());
        let arr_for_deletion = requests.arr.clone();
        let matchmaker = MatchmakerService::new(db_arc.clone()).with_events(events.clone());
        let workers = WorkerService::new(db_arc.clone());
        let nodes = RemoteNodeService::new(db_arc.clone());
        let cameras = CameraService::new(db.clone(), stream.clone());
        let livetv = LiveTvService::new(db_arc.clone());
        let plugins = PluginService::new(db_arc.clone());
        let import = ImportService::new(db_arc.clone());
        let downloads = DownloadService::new(db.clone(), jobs.clone(), stream.clone());
        let db_dlna = db.clone();
        let db_assistant = db.clone();
        let db_missing = db.clone();
        let db_hailo = db.clone();
        let ai_engines =
            ai_engines::AiEngineService::new(db.clone(), ai_engines::gpu_memory(hw.fingerprint()));
        let db_plugins = db.clone();
        let plugin_admin = {
            let http: Arc<dyn mbl_plugins::PluginHttp> = Arc::new(plugin_http::PublicPluginHttp);
            let host = mbl_plugins::PluginHost::new(http.clone(), mbl_plugins::Limits::default())
                .with_storage(Arc::new(plugin_admin::DbPluginStorage(db_plugins.clone())));
            plugin_admin::PluginAdminService::new(db_plugins, host, http)
        };
        let youtube = youtube::YoutubeService::new(db.clone(), plugin_admin.clone());
        let searxng = searxng::SearxngService::new(db.clone(), plugin_admin.clone());
        let stems = stems::StemService::new(
            db.clone(),
            stream.clone(),
            ai_engines.clone(),
            Some(jobs.clone()),
        )
        .with_plugin_admin(plugin_admin.clone());
        let karaoke_made = karaoke_made::KaraokeMadeService::new(
            db.clone(),
            stems.clone(),
            Some(jobs.clone()),
            Some(plugin_admin.clone()),
        );
        let usdb = usdb::UsdbService::new(db.clone());
        let online = OnlineService::new(db.clone())
            .with_usdb(usdb.clone())
            .with_plugin_admin(plugin_admin.clone())
            .with_searxng(searxng.own())
            .with_stems(stems.clone())
            .with_made(karaoke_made.clone());
        let karaoke_key = karaoke_key::KaraokeKeyService::new(
            stems.clone(),
            online.clone(),
            stream.ffmpeg_bin().to_path_buf(),
            &cache_dir.clone().unwrap_or_else(|| std::env::temp_dir().join("mbl-cache")),
        );
        let subtitles = subtitle_search::SubtitleSearchService::new(db.clone(), stream.clone())
            .with_plugin_admin(plugin_admin.clone());
        let metadata =
            metadata_edit::MetadataEditService::new(db.clone(), jobs.clone(), events.clone());
        let ratings = RatingsService::new(db.clone(), Some(jobs.clone()))
            .with_plugin_admin(plugin_admin.clone());

        let items = ItemService::new(db.clone())
            .with_made(karaoke_made.clone())
            .with_usdb(usdb.clone())
            .with_ratings(ratings.clone())
            .with_plugin_admin(plugin_admin.clone());
        let song_book = song_book::SongBookService::new(db.clone(), online.clone(), stems.clone());
        let karaoke_lists = karaoke_lists::KaraokeListService::new(db.clone(), online.clone());
        let karaoke_search = karaoke_search::KaraokeSearchService::new(
            db.clone(),
            online.clone(),
            usdb.clone(),
            song_book.clone(),
        );
        let recordings = karaoke_recordings::KaraokeRecordingService::new(
            db.clone(),
            karaoke_lists.clone(),
            stream.clone(),
        );
        let files = file_transfer::FileTransferService::new(
            db.clone(),
            stems.clone(),
            karaoke_made.clone(),
            online.clone(),
            recordings.clone(),
            subtitles.clone(),
            usdb.clone(),
            song_book.clone(),
        );
        Self {
            spotify: spotify::SpotifyService::new(
                db.clone(),
                playlists.clone(),
                song_book.clone(),
                karaoke_lists.clone(),
            ),
            friends: friends::FriendService::new(db.clone(), auth.clone()),
            oidc: oidc::OidcService::new(db.clone(), auth.clone()),
            ldap: ldap::LdapService::new(db.clone()),
            auth,
            users: UserService::new(db.clone()),
            libraries: LibraryService::new(db.clone(), jobs.clone()),
            images: ImageService::new(db.clone(), images),
            items: items.clone(),
            books: books::BookService::new(db.clone(), stream.clone()),
            usdb,
            music: music::MusicService::new(db.clone(), stream.clone(), Some(jobs.clone())),
            song_book,
            karaoke_search,
            karaoke_lists,
            karaoke_made,
            files,
            karaoke_recordings: recordings,
            karaoke_history: karaoke_history::KaraokeHistoryService::new(
                db.clone(),
                karaoke_lists::KaraokeListService::new(db.clone(), online.clone()),
            ),
            stems,
            karaoke_key,
            karaoke: karaoke::KaraokeService::new(Some(db.clone()), {
                let items = items.clone();
                Arc::new(move |actor, item| {
                    let items = items.clone();
                    Box::pin(async move { items.get(&actor, item).await.map(|d| d.title) })
                })
            })
            .with_songs({
                // Videos from sites (karaoke K7): WebTV viewers, songs someone played.
                let online = online.clone();
                Arc::new(move |actor, key| {
                    let online = online.clone();
                    Box::pin(async move {
                        let song = online.song(&actor, &key).await?;
                        Ok(match song.artist {
                            Some(artist) => format!("{artist} – {}", song.title),
                            None => song.title,
                        })
                    })
                })
            })
            .with_lists(karaoke_lists::KaraokeListService::new(db.clone(), online.clone())),
            syncplay: syncplay::SyncPlayService::new({
                let items = items.clone();
                Arc::new(move |actor, item| {
                    let items = items.clone();
                    Box::pin(async move { items.get(&actor, item).await.map(|d| d.title) })
                })
            }),
            ratings,
            passwords: password::PasswordService::new(db.clone()),
            email: email::EmailService::new(db.clone()),
            push: push::PushService::new(db.clone()),
            trakt: trakt::TraktService::new(db.clone()),
            tmdb_account: tmdb_account::TmdbAccountService::new(db.clone()),
            mdblist_sync: mdblist_sync::MdbListSyncService::new(db.clone()),
            imdb_episodes: imdb_episodes::ImdbEpisodeRatings::new(db.clone()),
            events: EventService::new(db, events),
            stream,
            watch,
            playback,
            mcp,
            hw,
            intelligence,
            remote,
            collections,
            playlists,
            players,
            companion,
            webhooks,
            requests,
            matchmaker,
            workers,
            nodes,
            cameras,
            livetv,
            plugins,
            online,
            import,
            downloads,
            dlna: dlna::DlnaService::new(db_dlna),
            assistant: assistant::AssistantService::new(db_assistant),
            subtitles,
            missing: missing::MissingService::new(db_missing.clone()),
            deletion: deletion::DeletionService::new(db_missing.clone()).with_arr(arr_for_deletion),
            stats: stats::StatsService::new(db_missing.clone()),
            jellyfin: jellyfin::JellyfinService::new(db_missing.clone()),
            maintenance: maintenance::MaintenanceService::new(db_missing).with_cache_dir(cache_dir),
            speech: speech::SpeechService::new(),
            voices: voices::VoiceService::new(db_hailo.clone()),
            linked_servers: linked_servers::LinkedServerService::new(db_hailo.clone()),
            ai_engines,
            hailo_models: hailo_models::HailoModelService::new(db_hailo),
            metadata,
            plugin_admin: plugin_admin.clone(),
            youtube,
            searxng,
            restart: None,
        }
    }

    /// Load the installed plugins from `root` (`<data folder>/plugins`). Broken packages are
    /// logged and skipped.
    pub async fn load_plugins(&self, root: &std::path::Path) {
        let report = self.plugin_admin.load(root.to_path_buf()).await;
        for (dir, why) in &report.skipped {
            tracing::warn!(target: "mbl::plugins", dir = %dir.display(), %why, "plugin skipped");
        }
        if !report.loaded.is_empty() || !report.skipped.is_empty() {
            tracing::info!(
                target: "mbl::plugins",
                loaded = report.loaded.len(),
                skipped = report.skipped.len(),
                "plugins loaded"
            );
        }
    }

    pub fn request_restart(&self, actor: &mbl_core::Actor) -> mbl_core::Result<()> {
        actor.require_admin()?;
        let restart = self.restart.as_ref().ok_or_else(|| {
            mbl_core::Error::Unavailable("Server restart is unavailable in this runtime".into())
        })?;
        tracing::info!("server restart requested");
        restart.notify_one();
        Ok(())
    }

    pub fn with_mcp_config(mut self, config: Arc<RwLock<McpConfig>>) -> Self {
        self.mcp = McpService::new(self.mcp.db(), config);
        self
    }

    pub fn with_tailscale_client(mut self, client: Arc<mbl_remote::TailscaleClient>) -> Self {
        self.remote = self.remote.with_tailscale(client);
        self
    }
}

/// Run CPU-heavy work (password hashing) off the async executor.
pub(crate) async fn blocking<T, F>(f: F) -> mbl_core::Result<T>
where
    F: FnOnce() -> mbl_core::Result<T> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f).await.map_err(mbl_core::Error::internal)?
}
