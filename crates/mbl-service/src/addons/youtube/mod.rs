//! YouTube without a container: when an administrator asks for it, MBL fetches Python, yt-dlp
//! and Deno at the versions in a signed list, checks them, and runs the yt-dlp plugin's program
//! itself. The rest of MBL sees the same plugin as with the container.
//! Plan and reasons: `docs/plans/youtube-one-click.md`.

mod process;
mod programs;
#[cfg(all(test, target_os = "linux"))]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mbl_core::{Actor, Error, Result};
use mbl_db::Db;
use mbl_db::repo::settings::SettingsRepo;
use serde::Serialize;
use tokio::sync::{OwnedMutexGuard, watch};
use utoipa::ToSchema;

use crate::addons::local_process::{self, Process};
use crate::addons::local_programs;
use crate::plugin_admin::PluginAdminService;
use programs::{Paths, Programs};

/// Setting: MBL runs the YouTube program.
const ENABLED: &str = "youtube_managed";
/// The published list, next to MBL's plugin repository.
const PUBLISHED: &str = "youtube-programs.json";
/// The list the installed programs came from, in `<data folder>/youtube`.
const CURRENT: &str = "current.json";
const COOKIES: &str = "cookies.txt";
const MAX_COOKIES: usize = 512 * 1024;
const FIRST_WAIT: Duration = Duration::from_secs(2);
const LONGEST_WAIT: Duration = Duration::from_secs(300);
/// After this long without a stop, the next one is not counted with the earlier ones.
const STEADY: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum YoutubeState {
    #[default]
    Off,
    /// Fetching the programs.
    Downloading,
    Starting,
    Running,
    /// It stopped or did not start. MBL tries again by itself while YouTube is on.
    Failed,
}

/// The versions of the programs.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeVersions {
    pub yt_dlp: String,
    pub python: String,
    pub deno: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeStatus {
    /// MBL can run the programs on this kind of computer.
    pub supported: bool,
    pub state: YoutubeState,
    /// Turned on by an administrator.
    pub enabled: bool,
    /// What went wrong last, in plain words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub received_bytes: u64,
    /// What turning it on (or the update) downloads, in bytes.
    pub download_bytes: u64,
    /// The versions on this computer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed: Option<YoutubeVersions>,
    /// Newer versions, when there are any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update: Option<YoutubeVersions>,
    /// The administrator has the plugin in a container; it is used while this is off.
    pub has_container: bool,
    /// An account's cookies are saved for videos YouTube asks a sign-in for.
    pub has_cookies: bool,
    /// What YouTube or yt-dlp said, when the latest videos failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_failure: Option<String>,
    pub directory: String,
}

#[derive(Debug, Default)]
struct Shared {
    state: YoutubeState,
    error: Option<String>,
    received: u64,
    /// What the running download is in all, in bytes; zero until that is known.
    total: u64,
    /// A newer list than the one compiled in, once it has been fetched.
    published: Option<Programs>,
}

struct Running {
    stop: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Clone)]
pub struct YoutubeService {
    db: Db,
    plugins: PluginAdminService,
    http: reqwest::Client,
    shared: Arc<Mutex<Shared>>,
    running: Arc<tokio::sync::Mutex<Option<Running>>>,
    /// Held while something is turned on, off or updated.
    work: Arc<tokio::sync::Mutex<()>>,
    /// The list compiled into MBL.
    built_in: Option<Programs>,
}

impl std::fmt::Debug for YoutubeService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("YoutubeService").finish_non_exhaustive()
    }
}

impl From<&Programs> for YoutubeVersions {
    fn from(programs: &Programs) -> Self {
        Self {
            yt_dlp: programs.yt_dlp.version.clone(),
            python: programs.python.version.clone(),
            deno: programs.deno.version.clone(),
        }
    }
}

/// An error's text without the kind in front of it.
fn plain(error: &Error) -> String {
    match error {
        Error::External(text) | Error::Unavailable(text) | Error::Validation(text) => text.clone(),
        other => other.to_string(),
    }
}

impl YoutubeService {
    pub fn new(db: Db, plugins: PluginAdminService) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self {
            db,
            plugins,
            http,
            shared: Arc::default(),
            running: Arc::default(),
            work: Arc::default(),
            built_in: Programs::built_in().ok(),
        }
    }

    fn with<T>(&self, change: impl FnOnce(&mut Shared) -> T) -> T {
        change(&mut self.shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    fn set(&self, state: YoutubeState, error: Option<String>) {
        self.with(|s| {
            s.state = state;
            s.error = error;
        });
    }

    /// `<data folder>/youtube`.
    async fn base(&self) -> Result<PathBuf> {
        let file = mbl_db::repo::maintenance::db_file(&self.db)
            .await?
            .ok_or_else(|| Error::Validation("The database is not a file".into()))?;
        Ok(Path::new(&file).parent().unwrap_or(Path::new(".")).join("youtube"))
    }

    async fn enabled(&self) -> Result<bool> {
        let value = SettingsRepo::new(self.db.clone()).get(ENABLED).await?;
        Ok(value.as_deref() == Some("true"))
    }

    async fn save_enabled(&self, on: bool) -> Result<()> {
        SettingsRepo::new(self.db.clone()).set(ENABLED, if on { "true" } else { "false" }).await
    }

    /// The list the installed programs came from, when they are all there.
    async fn current(&self, base: &Path) -> Option<Programs> {
        let bytes = tokio::fs::read(base.join(CURRENT)).await.ok()?;
        Programs::parse(&bytes).ok().filter(|p| p.installed(base).is_some())
    }

    /// The newest list known.
    fn newest(&self) -> Option<Programs> {
        let published = self.with(|s| s.published.clone());
        [self.built_in.clone(), published].into_iter().flatten().max_by_key(|p| p.revision)
    }

    /// Asks MBL's plugin repository for a newer list. Run daily while YouTube is on, and before
    /// it is turned on.
    pub async fn look_for_updates(&self) -> Result<()> {
        let bytes = self.plugins.signed_file(PUBLISHED, programs::MAX_LIST_BYTES).await?;
        let published = Programs::parse(&bytes)?;
        self.with(|s| {
            // An older list, signed long ago, does not replace a newer one.
            if s.published.as_ref().is_none_or(|p| p.revision < published.revision) {
                s.published = Some(published);
            }
        });
        Ok(())
    }

    /// The daily check: only while YouTube is on.
    pub async fn daily(&self) {
        if self.enabled().await.unwrap_or(false)
            && let Err(error) = self.look_for_updates().await
        {
            tracing::warn!(target: "mbl::youtube", %error, "could not look for newer YouTube programs");
        }
    }

    pub async fn status(&self, actor: &Actor) -> Result<YoutubeStatus> {
        actor.require_admin()?;
        let base = self.base().await?;
        let current = self.current(&base).await;
        let newest = self.newest();
        let update =
            newest.as_ref().filter(|n| current.as_ref().is_some_and(|c| c.revision < n.revision));
        let (state, error, received_bytes, total) =
            self.with(|s| (s.state, s.error.clone(), s.received, s.total));
        Ok(YoutubeStatus {
            supported: local_programs::platform().is_some(),
            state,
            enabled: self.enabled().await?,
            error,
            received_bytes,
            // While it runs, files that are done no longer count as missing.
            download_bytes: match state {
                YoutubeState::Downloading if total > 0 => total,
                _ => newest.as_ref().map_or(0, |p| p.missing_bytes(&base)),
            },
            installed: current.as_ref().map(Into::into),
            update: update.map(Into::into),
            has_container: self.plugins.has_container().await?,
            has_cookies: tokio::fs::try_exists(base.join(COOKIES)).await.unwrap_or(false),
            last_failure: match state {
                YoutubeState::Running => self.plugins.managed_failure().await,
                _ => None,
            },
            directory: base.display().to_string(),
        })
    }

    fn begin(&self) -> Result<OwnedMutexGuard<()>> {
        self.work.clone().try_lock_owned().map_err(|_| {
            Error::Conflict("YouTube is already being turned on, off or updated".into())
        })
    }

    /// Turns YouTube on: fetches what is missing and starts it. Answers at once; progress is in
    /// [`Self::status`].
    pub async fn enable(&self, actor: &Actor) -> Result<()> {
        actor.require_admin()?;
        if local_programs::platform().is_none() {
            return Err(Error::Validation(
                "MBL cannot run YouTube's programs on this kind of computer. Use the container \
                 in the setup guide."
                    .into(),
            ));
        }
        self.install_in_background(true).await
    }

    /// Fetches newer programs and changes to them. The ones in use keep running until the new
    /// ones have been tried.
    pub async fn update(&self, actor: &Actor) -> Result<()> {
        actor.require_admin()?;
        if !self.enabled().await? {
            return Err(Error::Validation("Turn YouTube on first".into()));
        }
        self.install_in_background(false).await
    }

    async fn install_in_background(&self, look: bool) -> Result<()> {
        let work = self.begin()?;
        let base = self.base().await?;
        self.with(|s| {
            s.state = YoutubeState::Downloading;
            s.error = None;
            s.received = 0;
            s.total = 0;
        });
        let service = self.clone();
        tokio::spawn(async move {
            let _work = work;
            if look && let Err(error) = service.look_for_updates().await {
                tracing::info!(target: "mbl::youtube", %error, "using the YouTube programs this MBL knows");
            }
            if let Err(error) = service.install(&base).await {
                let running = service.running.lock().await.is_some();
                tracing::warn!(target: "mbl::youtube", %error, "YouTube could not be turned on or updated");
                service.set(
                    if running { YoutubeState::Running } else { YoutubeState::Failed },
                    Some(plain(&error)),
                );
            }
        });
        Ok(())
    }

    async fn install(&self, base: &Path) -> Result<()> {
        let current = self.current(base).await;
        let wanted = self
            .newest()
            .into_iter()
            .chain(current.clone())
            .max_by_key(|p| p.revision)
            .ok_or_else(|| Error::Internal("no list of YouTube programs".into()))?;
        tokio::fs::create_dir_all(base).await.map_err(Error::internal)?;
        let missing = wanted.missing_bytes(base);
        self.with(|s| s.total = missing);
        let free = mbl_platform::disk::available_bytes(base).ok();
        // Unpacked they take about three times the download.
        if missing > 0 && free.is_some_and(|free| free < missing * 4 + 256 * 1024 * 1024) {
            return Err(Error::Validation(format!(
                "Not enough free space in {} (needs about {} MB)",
                base.display(),
                missing * 4 / (1024 * 1024) + 256
            )));
        }
        let outcome = async {
            let paths = wanted
                .install(base, &self.http, &|bytes| self.with(|s| s.received = bytes))
                .await?;
            self.with(|s| s.state = YoutubeState::Starting);
            if self.running.lock().await.is_none() {
                let _ = tokio::fs::remove_dir_all(local_process::temporary(base)).await;
            }
            let process = process::start(&paths, base, &base.join(COOKIES)).await?;
            Ok::<_, Error>((paths, process))
        }
        .await;
        let (paths, process) = match outcome {
            Ok(started) => started,
            Err(error) => {
                // What does not work is not kept next to what does.
                if let Some(current) = current.filter(|c| *c != wanted) {
                    current.remove_others(base).await;
                }
                return Err(error);
            }
        };
        let list = serde_json::to_vec_pretty(&wanted).map_err(Error::internal)?;
        tokio::fs::write(base.join(CURRENT), list).await.map_err(Error::internal)?;
        self.save_enabled(true).await?;
        self.supervise(paths, base, Some(process)).await;
        wanted.remove_others(base).await;
        tracing::info!(target: "mbl::youtube", yt_dlp = %wanted.yt_dlp.version, "YouTube is on");
        Ok(())
    }

    /// Hands `first` (or a new process) to a task that keeps it running, in place of the one
    /// that ran before.
    async fn supervise(&self, paths: Paths, base: &Path, first: Option<Process>) {
        let mut running = self.running.lock().await;
        if let Some(old) = running.take() {
            end(old).await;
        }
        let (stop, stopped) = watch::channel(false);
        let task = tokio::spawn(self.clone().keep_running(paths, base.to_owned(), first, stopped));
        *running = Some(Running { stop, task });
    }

    async fn keep_running(
        self,
        paths: Paths,
        base: PathBuf,
        mut first: Option<Process>,
        mut stopped: watch::Receiver<bool>,
    ) {
        let cookies = base.join(COOKIES);
        let mut wait = FIRST_WAIT;
        loop {
            let started = match first.take() {
                Some(process) => Ok(process),
                None => {
                    self.with(|s| s.state = YoutubeState::Starting);
                    tokio::select! {
                        started = process::start(&paths, &base, &cookies) => started,
                        _ = stopped.changed() => return,
                    }
                }
            };
            let why = match started {
                Ok(mut process) => {
                    let since = std::time::Instant::now();
                    match self.plugins.use_managed(&process.url, &process.token).await {
                        Ok(()) => self.set(YoutubeState::Running, None),
                        Err(error) => self.set(YoutubeState::Failed, Some(plain(&error))),
                    }
                    let ended = tokio::select! {
                        why = process.ended() => Some(why),
                        _ = stopped.changed() => None,
                    };
                    process.stop().await;
                    let Some(why) = ended else { return };
                    if since.elapsed() > STEADY {
                        wait = FIRST_WAIT;
                    }
                    let _ = self.plugins.managed_stopped().await;
                    why
                }
                Err(error) => plain(&error),
            };
            tracing::warn!(target: "mbl::youtube", %why, again_in = wait.as_secs(), "the YouTube program is not running");
            self.set(YoutubeState::Failed, Some(why));
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                _ = stopped.changed() => return,
            }
            wait = (wait * 2).min(LONGEST_WAIT);
        }
    }

    /// Turns YouTube off. The programs stay, unless `remove`.
    pub async fn disable(&self, actor: &Actor, remove: bool) -> Result<YoutubeStatus> {
        actor.require_admin()?;
        {
            let _work = self.begin()?;
            if let Some(old) = self.running.lock().await.take() {
                end(old).await;
            }
            self.save_enabled(false).await?;
            self.plugins.end_managed().await?;
            self.set(YoutubeState::Off, None);
            if remove {
                let base = self.base().await?;
                match tokio::fs::remove_dir_all(&base).await {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        return Err(Error::Unavailable(format!(
                            "The YouTube programs could not be removed: {e}"
                        )));
                    }
                    _ => {}
                }
            }
        }
        self.status(actor).await
    }

    /// Starts YouTube again after MBL started, when it was on.
    pub async fn resume(&self) {
        if !self.enabled().await.unwrap_or(false) {
            return;
        }
        let Ok(_work) = self.begin() else { return };
        let Ok(base) = self.base().await else { return };
        let paths = match self.current(&base).await {
            Some(current) => current.installed(&base),
            None => None,
        };
        let Some(paths) = paths else {
            let why = "The YouTube programs are missing. Turn YouTube on again to fetch them.";
            tracing::warn!(target: "mbl::youtube", "{why}");
            self.set(YoutubeState::Failed, Some(why.into()));
            return;
        };
        let _ = tokio::fs::remove_dir_all(local_process::temporary(&base)).await;
        self.supervise(paths, &base, None).await;
    }

    /// Saves an account's cookies (a browser's `cookies.txt` export), or removes them when
    /// `text` is empty. They are used only for videos YouTube asks a sign-in for.
    pub async fn set_cookies(&self, actor: &Actor, text: &str) -> Result<YoutubeStatus> {
        actor.require_admin()?;
        let base = self.base().await?;
        let file = base.join(COOKIES);
        if text.trim().is_empty() {
            match tokio::fs::remove_file(&file).await {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(Error::internal(e));
                }
                _ => {}
            }
            return self.status(actor).await;
        }
        if text.len() > MAX_COOKIES || !is_cookie_file(text) {
            return Err(Error::Validation(
                "This is not a cookies.txt file with cookies for youtube.com".into(),
            ));
        }
        tokio::fs::create_dir_all(&base).await.map_err(Error::internal)?;
        let new = base.join("cookies.new");
        let text = text.to_owned();
        tokio::task::spawn_blocking(move || {
            use std::io::Write;
            let _ = std::fs::remove_file(&new);
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(&new)?.write_all(text.as_bytes())?;
            std::fs::rename(&new, &file)
        })
        .await
        .map_err(Error::internal)?
        .map_err(Error::internal)?;
        self.status(actor).await
    }
}

async fn end(running: Running) {
    let _ = running.stop.send(true);
    let _ = running.task.await;
}

/// Netscape's format: seven fields with tabs between them, at least one for YouTube.
fn is_cookie_file(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
        let fields: Vec<&str> = line.split('\t').collect();
        let host = fields[0].trim_start_matches('.');
        fields.len() == 7 && (host == "youtube.com" || host.ends_with(".youtube.com"))
    })
}
