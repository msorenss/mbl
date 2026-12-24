//! SearXNG without a container: when an administrator asks for it, MBL fetches Python, SearXNG
//! and its packages at the versions in a signed list, checks them, and runs SearXNG itself for
//! WebTV's web search. It works the way YouTube does ([`super::youtube`]).
//! Plan and reasons: `docs/plans/searxng-one-click.md`.

mod programs;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use mbl_core::{Actor, Error, Result};
use mbl_db::Db;
use mbl_db::repo::settings::SettingsRepo;
use serde::Serialize;
use tokio::sync::{OwnedMutexGuard, watch};
use utoipa::ToSchema;

use crate::addons::local_process::{Launch, Process, START_TIMEOUT, temporary};
use crate::addons::local_programs;
use crate::plugin_admin::PluginAdminService;
use crate::plugins::PluginService;
use programs::{Paths, Programs};

/// Setting: MBL runs SearXNG.
const ENABLED: &str = "searxng_managed";
/// The published list, next to MBL's plugin repository.
const PUBLISHED: &str = "searxng-programs.json";
/// The list the installed programs came from, in `<data folder>/searxng`.
const CURRENT: &str = "current.json";
const SERVE: &str = include_str!("../../../../../plugins/searxng/serve.py");
const SETTINGS: &str = include_str!("../../../../../plugins/searxng/settings.yml");
const FIRST_WAIT: Duration = Duration::from_secs(2);
const LONGEST_WAIT: Duration = Duration::from_secs(300);
/// After this long without a stop, the next one is not counted with the earlier ones.
const STEADY: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SearxngState {
    #[default]
    Off,
    /// Fetching the programs.
    Downloading,
    Starting,
    Running,
    /// It stopped or did not start. MBL tries again by itself while SearXNG is on.
    Failed,
}

/// The versions of the programs.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearxngVersions {
    pub searxng: String,
    pub python: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearxngStatus {
    /// MBL can run the programs on this kind of computer.
    pub supported: bool,
    pub state: SearxngState,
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
    pub installed: Option<SearxngVersions>,
    /// Newer versions, when there are any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update: Option<SearxngVersions>,
    /// WebTV's search settings have the address of another SearXNG; it is used while this is off.
    pub has_other: bool,
    /// WebTV's search settings let SearXNG be asked: not when another engine is chosen.
    pub chosen: bool,
    pub directory: String,
}

/// Where MBL's own SearXNG answers, while it runs. The address holds its token.
#[derive(Clone, Default)]
pub struct OwnSearxng(Arc<Mutex<Option<String>>>);

impl std::fmt::Debug for OwnSearxng {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("OwnSearxng").field(&self.address().is_some()).finish()
    }
}

impl OwnSearxng {
    pub(crate) fn address(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn set(&self, address: Option<String>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = address;
    }

    /// WebTV's search settings with this SearXNG in the place of another, while it runs.
    pub(crate) fn over(&self, mut settings: serde_json::Value) -> serde_json::Value {
        if let (true, Some(address), Some(map)) =
            (chosen(&settings), self.address(), settings.as_object_mut())
        {
            map.insert("searxngUrl".into(), address.into());
        }
        settings
    }
}

/// Whether WebTV's search settings let SearXNG be asked.
fn chosen(settings: &serde_json::Value) -> bool {
    let provider = settings.get("searchProvider").and_then(serde_json::Value::as_str);
    matches!(provider.unwrap_or("auto"), "auto" | "searxng")
}

#[derive(Debug, Default)]
struct Shared {
    state: SearxngState,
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
pub struct SearxngService {
    db: Db,
    plugins: PluginAdminService,
    http: reqwest::Client,
    own: OwnSearxng,
    shared: Arc<Mutex<Shared>>,
    running: Arc<tokio::sync::Mutex<Option<Running>>>,
    /// Held while something is turned on, off or updated.
    work: Arc<tokio::sync::Mutex<()>>,
    /// The list compiled into MBL.
    built_in: Option<Programs>,
}

impl std::fmt::Debug for SearxngService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearxngService").finish_non_exhaustive()
    }
}

impl From<&Programs> for SearxngVersions {
    fn from(programs: &Programs) -> Self {
        Self { searxng: programs.searxng.version.clone(), python: programs.python.version.clone() }
    }
}

/// An error's text without the kind in front of it.
fn plain(error: &Error) -> String {
    match error {
        Error::External(text) | Error::Unavailable(text) | Error::Validation(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Starts SearXNG and waits until it answers. Its address begins with the token, so that only
/// MBL can search through it.
async fn start(paths: &Paths, version: &str, base: &Path) -> Result<Process> {
    let launch = Launch {
        name: "SearXNG",
        python: &paths.python,
        files: &[("serve.py", SERVE), ("settings.yml", SETTINGS)],
        announces: "mbl-searxng listening on 127.0.0.1:",
    };
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(Error::internal)?;
    let secret: String = secret.iter().map(|b| format!("{b:02x}")).collect();
    let mut process = Process::start(launch, base, |token, _| {
        vec![
            // SearXNG does not start without one; there is nothing for it to run.
            ("PATH", paths.python.parent().unwrap_or(base).into()),
            ("SEARXNG_SRC", paths.searxng.clone().into()),
            ("SEARXNG_SITE", paths.packages.clone().into()),
            ("SEARXNG_VERSION", version.into()),
            ("SEARXNG_TOKEN", token.into()),
            ("SEARXNG_SETTINGS_PATH", base.join("app").join("settings.yml").into()),
            ("SEARXNG_SECRET", secret.into()),
        ]
    })
    .await?;
    process.url = format!("{}/{}", process.url, process.token);
    let answer = process
        .http
        .get(format!("{}/healthz", process.url))
        .timeout(START_TIMEOUT)
        .send()
        .await
        .map_err(|_| Error::Unavailable(process.why("SearXNG did not answer")))?;
    if !answer.status().is_success() {
        return Err(Error::Unavailable(format!("SearXNG answered {}", answer.status())));
    }
    Ok(process)
}

impl SearxngService {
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
            own: OwnSearxng::default(),
            shared: Arc::default(),
            running: Arc::default(),
            work: Arc::default(),
            built_in: Programs::built_in().ok(),
        }
    }

    /// For WebTV's search.
    pub fn own(&self) -> OwnSearxng {
        self.own.clone()
    }

    fn with<T>(&self, change: impl FnOnce(&mut Shared) -> T) -> T {
        change(&mut self.shared.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn set(&self, state: SearxngState, error: Option<String>) {
        self.with(|s| {
            s.state = state;
            s.error = error;
        });
    }

    /// `<data folder>/searxng`.
    async fn base(&self) -> Result<PathBuf> {
        let file = mbl_db::repo::maintenance::db_file(&self.db)
            .await?
            .ok_or_else(|| Error::Validation("The database is not a file".into()))?;
        Ok(Path::new(&file).parent().unwrap_or(Path::new(".")).join("searxng"))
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

    /// Asks MBL's plugin repository for a newer list. Run daily while SearXNG is on, and before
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

    /// The daily check: only while SearXNG is on.
    pub async fn daily(&self) {
        if self.enabled().await.unwrap_or(false)
            && let Err(error) = self.look_for_updates().await
        {
            tracing::warn!(target: "mbl::searxng", %error, "could not look for a newer SearXNG");
        }
    }

    pub async fn status(&self, actor: &Actor) -> Result<SearxngStatus> {
        actor.require_admin()?;
        let base = self.base().await?;
        let current = self.current(&base).await;
        let newest = self.newest();
        let update =
            newest.as_ref().filter(|n| current.as_ref().is_some_and(|c| c.revision < n.revision));
        let search = PluginService::new(Arc::new(self.db.clone())).get_config("webdrama").await?;
        let other = search.settings.get("searxngUrl").and_then(serde_json::Value::as_str);
        let (state, error, received_bytes, total) =
            self.with(|s| (s.state, s.error.clone(), s.received, s.total));
        Ok(SearxngStatus {
            supported: local_programs::platform().is_some(),
            state,
            enabled: self.enabled().await?,
            error,
            received_bytes,
            // While it runs, files that are done no longer count as missing.
            download_bytes: match state {
                SearxngState::Downloading if total > 0 => total,
                _ => newest.as_ref().map_or(0, |p| p.missing_bytes(&base)),
            },
            installed: current.as_ref().map(Into::into),
            update: update.map(Into::into),
            has_other: other.is_some_and(|url| !url.trim().is_empty()),
            chosen: chosen(&search.settings),
            directory: base.display().to_string(),
        })
    }

    fn begin(&self) -> Result<OwnedMutexGuard<()>> {
        self.work.clone().try_lock_owned().map_err(|_| {
            Error::Conflict("SearXNG is already being turned on, off or updated".into())
        })
    }

    /// Turns SearXNG on: fetches what is missing and starts it. Answers at once; progress is in
    /// [`Self::status`].
    pub async fn enable(&self, actor: &Actor) -> Result<()> {
        actor.require_admin()?;
        if local_programs::platform().is_none() {
            return Err(Error::Validation(
                "MBL cannot run SearXNG on this kind of computer. Use the container in the \
                 setup guide."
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
            return Err(Error::Validation("Turn SearXNG on first".into()));
        }
        self.install_in_background(false).await
    }

    async fn install_in_background(&self, look: bool) -> Result<()> {
        let work = self.begin()?;
        let base = self.base().await?;
        self.with(|s| {
            s.state = SearxngState::Downloading;
            s.error = None;
            s.received = 0;
            s.total = 0;
        });
        let service = self.clone();
        tokio::spawn(async move {
            let _work = work;
            if look && let Err(error) = service.look_for_updates().await {
                tracing::info!(target: "mbl::searxng", %error, "using the SearXNG this MBL knows");
            }
            if let Err(error) = service.install(&base).await {
                let running = service.own.address().is_some();
                tracing::warn!(target: "mbl::searxng", %error, "SearXNG could not be turned on or updated");
                service.set(
                    if running { SearxngState::Running } else { SearxngState::Failed },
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
            .ok_or_else(|| Error::Internal("no list of SearXNG's programs".into()))?;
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
            self.with(|s| s.state = SearxngState::Starting);
            if self.running.lock().await.is_none() {
                let _ = tokio::fs::remove_dir_all(temporary(base)).await;
            }
            let process = start(&paths, &wanted.searxng.version, base).await?;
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
        self.supervise(paths, &wanted.searxng.version, base, Some(process)).await;
        wanted.remove_others(base).await;
        tracing::info!(target: "mbl::searxng", version = %wanted.searxng.version, "SearXNG is on");
        Ok(())
    }

    /// Hands `first` (or a new process) to a task that keeps it running, in place of the one
    /// that ran before.
    async fn supervise(&self, paths: Paths, version: &str, base: &Path, first: Option<Process>) {
        let mut running = self.running.lock().await;
        if let Some(old) = running.take() {
            end(old).await;
        }
        let (stop, stopped) = watch::channel(false);
        let service = self.clone();
        let (version, base) = (version.to_owned(), base.to_owned());
        let task = tokio::spawn(async move {
            service.keep_running(paths, &version, &base, first, stopped).await;
            service.own.set(None);
        });
        *running = Some(Running { stop, task });
    }

    async fn keep_running(
        &self,
        paths: Paths,
        version: &str,
        base: &Path,
        mut first: Option<Process>,
        mut stopped: watch::Receiver<bool>,
    ) {
        let mut wait = FIRST_WAIT;
        loop {
            let started = match first.take() {
                Some(process) => Ok(process),
                None => {
                    self.with(|s| s.state = SearxngState::Starting);
                    tokio::select! {
                        started = start(&paths, version, base) => started,
                        _ = stopped.changed() => return,
                    }
                }
            };
            let why = match started {
                Ok(mut process) => {
                    let since = std::time::Instant::now();
                    self.own.set(Some(process.url.clone()));
                    self.set(SearxngState::Running, None);
                    let ended = tokio::select! {
                        why = process.ended() => Some(why),
                        _ = stopped.changed() => None,
                    };
                    self.own.set(None);
                    process.stop().await;
                    let Some(why) = ended else { return };
                    if since.elapsed() > STEADY {
                        wait = FIRST_WAIT;
                    }
                    why
                }
                Err(error) => plain(&error),
            };
            tracing::warn!(target: "mbl::searxng", %why, again_in = wait.as_secs(), "SearXNG is not running");
            self.set(SearxngState::Failed, Some(why));
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                _ = stopped.changed() => return,
            }
            wait = (wait * 2).min(LONGEST_WAIT);
        }
    }

    /// Turns SearXNG off. The programs stay, unless `remove`.
    pub async fn disable(&self, actor: &Actor, remove: bool) -> Result<SearxngStatus> {
        actor.require_admin()?;
        {
            let _work = self.begin()?;
            if let Some(old) = self.running.lock().await.take() {
                end(old).await;
            }
            self.save_enabled(false).await?;
            self.set(SearxngState::Off, None);
            if remove {
                let base = self.base().await?;
                match tokio::fs::remove_dir_all(&base).await {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        return Err(Error::Unavailable(format!(
                            "SearXNG could not be removed: {e}"
                        )));
                    }
                    _ => {}
                }
            }
        }
        self.status(actor).await
    }

    /// Starts SearXNG again after MBL started, when it was on.
    pub async fn resume(&self) {
        if !self.enabled().await.unwrap_or(false) {
            return;
        }
        let Ok(_work) = self.begin() else { return };
        let Ok(base) = self.base().await else { return };
        let current = self.current(&base).await;
        let Some((paths, version)) =
            current.and_then(|c| Some((c.installed(&base)?, c.searxng.version)))
        else {
            let why = "SearXNG's programs are missing. Turn SearXNG on again to fetch them.";
            tracing::warn!(target: "mbl::searxng", "{why}");
            self.set(SearxngState::Failed, Some(why.into()));
            return;
        };
        let _ = tokio::fs::remove_dir_all(temporary(&base)).await;
        self.supervise(paths, &version, &base, None).await;
    }
}

async fn end(running: Running) {
    let _ = running.stop.send(true);
    let _ = running.task.await;
}
