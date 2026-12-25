//! AI models for a Hailo NPU, installed from the Hardware page.
//!
//! MBL knows which Hailo-10H models it uses (a vision-language model for scene descriptions and
//! Whisper for speech), fetches the build that matches the installed HailoRT from Hailo's
//! download server into `<data dir>/models` (where the NPU code looks), checks it and shows what
//! is installed and in use. Installing the driver and HailoRT itself is left to the system.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mbl_core::{Actor, Error, Result};
use mbl_db::Db;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use utoipa::ToSchema;

/// Setting that lets MBL use the NPU (`true` unless turned off).
const NPU_SETTING: &str = "hailo_npu_enabled";

/// Where Hailo publishes compiled GenAI models, per HailoRT version.
const DOWNLOAD_BASE: &str = "https://dev-public.hailo.ai";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum HailoModelRole {
    /// Describes what is on screen.
    Vision,
    /// Turns speech into text.
    Speech,
    /// Answers as the assistant.
    Assistant,
}

struct CatalogEntry {
    file: &'static str,
    role: HailoModelRole,
    name: &'static str,
    description: &'static str,
    recommended: bool,
    /// The oldest HailoRT Hailo publishes this model for.
    min_hailort: &'static str,
}

const CATALOG: &[CatalogEntry] = &[
    CatalogEntry {
        file: "Qwen2-VL-2B-Instruct.hef",
        role: HailoModelRole::Vision,
        name: "Qwen2-VL 2B",
        description: "Describes the picture in a sentence for the AI companion and the assistant.",
        recommended: true,
        min_hailort: "5.1.1",
    },
    CatalogEntry {
        file: "Qwen3-VL-2B-Instruct.hef",
        role: HailoModelRole::Vision,
        name: "Qwen3-VL 2B",
        description: "Newer scene description model; use it instead of Qwen2-VL, not both.",
        recommended: false,
        min_hailort: "5.3.0",
    },
    CatalogEntry {
        file: "Qwen3-VL-4B-Instruct.hef",
        role: HailoModelRole::Vision,
        name: "Qwen3-VL 4B",
        description: "The largest scene description model: more accurate, about half as fast and \
            slower to load (6.5 GB). Needs a Hailo-10H with 8 GB of memory; use it instead of the \
            2B models.",
        recommended: false,
        min_hailort: "5.5.0",
    },
    CatalogEntry {
        file: "Whisper-Base.hef",
        role: HailoModelRole::Speech,
        name: "Whisper Base",
        description: "Speech to text for Talk in the chats, on the server.",
        recommended: true,
        min_hailort: "5.1.1",
    },
    CatalogEntry {
        file: "Whisper-Small.hef",
        role: HailoModelRole::Speech,
        name: "Whisper Small",
        description: "More accurate speech to text, slower; use it instead of Whisper Base.",
        recommended: false,
        min_hailort: "5.2.0",
    },
    CatalogEntry {
        file: "Whisper-Medium.hef",
        role: HailoModelRole::Speech,
        name: "Whisper Medium",
        description: "The most accurate speech to text and the slowest (1.4 GB); use it instead \
            of Whisper Base.",
        recommended: false,
        min_hailort: "5.5.0",
    },
    CatalogEntry {
        file: "Qwen2.5-1.5B-Instruct.hef",
        role: HailoModelRole::Assistant,
        name: "Qwen2.5 1.5B",
        description: "A small language model for the assistant, without a cloud service. For short \
            questions in English about your library; it is weak in other languages.",
        recommended: false,
        min_hailort: "5.1.1",
    },
    CatalogEntry {
        file: "Qwen3-1.7B-Instruct.hef",
        role: HailoModelRole::Assistant,
        name: "Qwen3 1.7B",
        description: "A small language model for the assistant. In our trial it was slower than \
            Qwen2.5 1.5B and found less in the library. For English only.",
        recommended: false,
        min_hailort: "5.3.0",
    },
    CatalogEntry {
        file: "Qwen3-4B-Instruct-2507.hef",
        role: HailoModelRole::Assistant,
        name: "Qwen3 4B",
        description: "The largest language model for the assistant, not tried by us. It takes most of the \
            board's 8 GB, so it may not fit next to Frigate or the other models.",
        recommended: false,
        min_hailort: "5.5.0",
    },
];

/// The assistant's language models, run on the NPU by MBL itself.
#[derive(Debug, Clone)]
pub struct NpuLanguageModels {
    dir: PathBuf,
}

impl NpuLanguageModels {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn entries() -> impl Iterator<Item = &'static CatalogEntry> {
        CATALOG.iter().filter(|e| e.role == HailoModelRole::Assistant)
    }

    fn path(&self, model: &str) -> Result<PathBuf> {
        Self::entries()
            .find(|e| e.name == model)
            .map(|e| self.dir.join(e.file))
            .filter(|path| path.is_file())
            .ok_or_else(|| {
                Error::Unavailable(format!("the model '{model}' is not downloaded to this server"))
            })
    }
}

impl mbl_agent::LocalModel for NpuLanguageModels {
    fn models(&self) -> Vec<String> {
        Self::entries()
            .filter(|e| self.dir.join(e.file).is_file())
            .map(|e| e.name.to_owned())
            .collect()
    }

    fn generate(
        &self,
        model: &str,
        messages: &[String],
        max_tokens: u32,
        on_text: &mut dyn FnMut(&str) -> bool,
    ) -> Result<()> {
        mbl_hailo::chat(&self.path(model)?, messages, max_tokens, on_text)
            .map_err(Error::Unavailable)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HailoModel {
    pub file: String,
    pub role: HailoModelRole,
    pub name: String,
    pub description: String,
    pub recommended: bool,
    /// Download size, when Hailo's server answered.
    pub size_bytes: Option<u64>,
    pub installed: bool,
    /// The NPU code would use this file for its role.
    pub active: bool,
    /// Hailo publishes this model only for a newer HailoRT than the installed one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_hailort: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HailoModelDownload {
    pub file: String,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    pub finished: bool,
    pub error: Option<String>,
}

/// The models a HailoRT version adds to those of the older versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HailoRtVersion {
    pub version: String,
    pub models: Vec<String>,
    /// The installed HailoRT is this version or newer.
    pub included: bool,
}

/// What each HailoRT version gives, oldest first.
fn versions(installed: Option<&str>) -> Vec<HailoRtVersion> {
    let mut found: Vec<&str> = CATALOG.iter().map(|e| e.min_hailort).collect();
    found.sort_by_key(|v| version_key(v));
    found.dedup();
    found
        .into_iter()
        .map(|version| HailoRtVersion {
            version: version.to_owned(),
            models: CATALOG
                .iter()
                .filter(|e| e.min_hailort == version)
                .map(|e| e.name.to_owned())
                .collect(),
            included: installed.is_some_and(|i| version_key(i) >= version_key(version)),
        })
        .collect()
}

/// The next thing to do before the NPU can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum HailoSetupStep {
    /// The Hailo-10H packages need a newer Raspberry Pi OS (Trixie).
    System,
    /// The board is fitted, but its driver or HailoRT is missing.
    Driver,
    /// `g++`, which builds MBL's bridge to HailoRT, is missing.
    Compiler,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HailoSetup {
    pub step: HailoSetupStep,
    /// One line to run on the server; none when MBL does not know this system's packages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HailoModelsStatus {
    /// `hailo10H`, `hailo8`, … or none.
    pub npu: Option<String>,
    /// Models can be installed here (a Hailo-10H with a known HailoRT version).
    pub supported: bool,
    /// Why not, when not.
    pub reason: Option<String>,
    pub hailort_version: Option<String>,
    pub directory: String,
    pub free_bytes: Option<u64>,
    pub models: Vec<HailoModel>,
    pub download: Option<HailoModelDownload>,
    /// What is missing on the server, when something is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<HailoSetup>,
    /// "Install recommended" would download these.
    #[serde(default)]
    pub recommended_missing: Vec<String>,
    /// Which models each HailoRT version gives (Hailo-10H only), oldest version first.
    #[serde(default)]
    pub versions: Vec<HailoRtVersion>,
}

/// Download sizes per file for one HailoRT version.
type KnownSizes = (String, Vec<(String, u64)>);

#[derive(Clone)]
pub struct HailoModelService {
    db: Db,
    http: reqwest::Client,
    download: Arc<Mutex<Option<HailoModelDownload>>>,
    sizes: Arc<Mutex<Option<KnownSizes>>>,
}

impl std::fmt::Debug for HailoModelService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HailoModelService").finish_non_exhaustive()
    }
}

/// `HailoRT-CLI version 5.4.0` → `5.4.0`; otherwise the version in `libhailort.so.X.Y.Z`.
fn hailort_version() -> Option<String> {
    let from_cli = std::process::Command::new("hailortcli")
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|text| parse_version(&text));
    from_cli.or_else(|| {
        ["/usr/lib", "/usr/lib/aarch64-linux-gnu", "/usr/lib/x86_64-linux-gnu", "/usr/local/lib"]
            .iter()
            .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .filter_map(|n| n.strip_prefix("libhailort.so.").and_then(parse_version))
            .max()
    })
}

/// The last `X.Y.Z` in a text.
fn parse_version(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace())
        .rev()
        .map(|w| w.trim_start_matches('v'))
        .find(|w| {
            let parts: Vec<&str> = w.split('.').collect();
            parts.len() == 3
                && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        })
        .map(str::to_owned)
}

/// `"5.4.0"` → `(5, 4, 0)`; missing parts count as 0.
fn version_key(version: &str) -> (u32, u32, u32) {
    let mut parts = version.split('.').map(|p| p.trim().parse::<u32>().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// The HailoRT this model needs, when the installed one is older.
fn needs_newer(entry: &CatalogEntry, installed: Option<&str>) -> Option<&'static str> {
    let installed = installed?;
    (version_key(installed) < version_key(entry.min_hailort)).then_some(entry.min_hailort)
}

/// Whether a program is on the service's `PATH`.
fn has_program(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
}

/// The one thing to do next, if anything. `root` is `/` outside tests.
fn next_setup_step(
    root: &Path,
    profile: mbl_hwaccel::NpuProfile,
    device_node: Option<&str>,
    has_hailort: bool,
    has_compiler: bool,
) -> Option<HailoSetup> {
    use mbl_hwaccel::NpuProfile;
    if profile == NpuProfile::None {
        return None;
    }
    let ten = profile == NpuProfile::Hailo10H;
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap_or_default();
    // Only Raspberry Pi's package archive is known to have these packages.
    let pi = read("proc/device-tree/model").contains("Raspberry Pi");
    let driver = device_node.is_some_and(|n| root.join(n.trim_start_matches('/')).exists());
    if !driver || !has_hailort {
        if pi && ten && read("etc/os-release").contains("VERSION_CODENAME=bookworm") {
            return Some(HailoSetup { step: HailoSetupStep::System, command: None });
        }
        let package = if ten { "hailo-h10-all" } else { "hailo-all" };
        return Some(HailoSetup {
            step: HailoSetupStep::Driver,
            command: pi.then(|| {
                format!("sudo apt update && sudo apt install {package} g++ && sudo reboot")
            }),
        });
    }
    (!has_compiler).then(|| HailoSetup {
        step: HailoSetupStep::Compiler,
        command: pi.then(|| "sudo apt install g++ && sudo systemctl restart mbl".to_owned()),
    })
}

/// The recommended model for each job that has no model yet and that this HailoRT can run.
fn recommended_missing(
    version: Option<&str>,
    installed: impl Fn(&str) -> bool,
) -> Vec<&'static CatalogEntry> {
    CATALOG
        .iter()
        .filter(|e| e.recommended && needs_newer(e, version).is_none())
        .filter(|e| !CATALOG.iter().any(|other| other.role == e.role && installed(other.file)))
        .collect()
}

fn url(version: &str, file: &str) -> String {
    format!("{DOWNLOAD_BASE}/v{version}/blob/{file}")
}

/// `<data dir>/models`, next to the database (the NPU code is told at start).
pub(super) async fn models_dir(db: &Db) -> Result<PathBuf> {
    let file = mbl_db::repo::maintenance::db_file(db)
        .await?
        .ok_or_else(|| Error::Validation("The database is not a file".into()))?;
    Ok(Path::new(&file).parent().unwrap_or(Path::new(".")).join("models"))
}

impl HailoModelService {
    pub fn new(db: Db) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self { db, http, download: Arc::default(), sizes: Arc::default() }
    }

    fn entry(file: &str) -> Result<&'static CatalogEntry> {
        CATALOG.iter().find(|e| e.file == file).ok_or(Error::NotFound)
    }

    /// Download sizes for this HailoRT version (asked once, then remembered).
    async fn sizes(&self, version: &str) -> Vec<(String, u64)> {
        if let Ok(lock) = self.sizes.lock()
            && let Some((v, sizes)) = lock.as_ref()
            && v == version
        {
            return sizes.clone();
        }
        let mut found = Vec::new();
        for entry in CATALOG.iter().filter(|e| needs_newer(e, Some(version)).is_none()) {
            let head = self
                .http
                .head(url(version, entry.file))
                .timeout(Duration::from_secs(8))
                .send()
                .await;
            if let Ok(resp) = head
                && resp.status().is_success()
                && let Some(len) = resp.content_length()
            {
                found.push((entry.file.to_owned(), len));
            }
        }
        if !found.is_empty()
            && let Ok(mut lock) = self.sizes.lock()
        {
            *lock = Some((version.to_owned(), found.clone()));
        }
        found
    }

    pub async fn status(&self, actor: &Actor) -> Result<HailoModelsStatus> {
        actor.require_admin()?;
        // Read the download first, so a finished download is never shown with its model missing.
        let download = self.download.lock().ok().and_then(|d| d.clone());
        let (profile, version, setup) = tokio::task::spawn_blocking(|| {
            let found = mbl_hwaccel::detect_fingerprint();
            let version = hailort_version();
            let setup = next_setup_step(
                Path::new("/"),
                found.npu_profile,
                found.hailo_devices.first().map(|d| d.device_node.as_str()),
                version.is_some(),
                has_program("g++"),
            );
            (found.npu_profile, version, setup)
        })
        .await
        .map_err(Error::internal)?;
        let npu = serde_json::to_value(profile).ok().and_then(|v| v.as_str().map(str::to_owned));
        let ten = profile == mbl_hwaccel::NpuProfile::Hailo10H;
        let reason = if !ten {
            Some(match profile {
                mbl_hwaccel::NpuProfile::None => "No Hailo NPU was found.".to_owned(),
                _ => "These models need a Hailo-10H; a Hailo-8 runs only detection models such as YOLO.".to_owned(),
            })
        } else if version.is_none() {
            Some("HailoRT is not installed (hailortcli was not found).".to_owned())
        } else {
            None
        };
        let dir = models_dir(&self.db).await?;
        let sizes = match (&version, ten) {
            (Some(v), true) => self.sizes(v).await,
            _ => Vec::new(),
        };
        let root = Path::new("/");
        let active = [
            mbl_hwaccel::hailo::discover_vlm_hef_model(root, profile),
            mbl_hwaccel::hailo::discover_whisper_hef_model(root, profile),
        ];
        let settings = mbl_db::repo::settings::SettingsRepo::new(self.db.clone());
        let assistant = match settings.get("assistant_provider").await?.as_deref() {
            Some("npu") => settings.get("assistant_model").await?,
            _ => None,
        };
        let models = CATALOG
            .iter()
            .map(|e| {
                let path = dir.join(e.file);
                HailoModel {
                    file: e.file.to_owned(),
                    role: e.role,
                    name: e.name.to_owned(),
                    description: e.description.to_owned(),
                    recommended: e.recommended,
                    size_bytes: sizes.iter().find(|(f, _)| f == e.file).map(|(_, s)| *s),
                    installed: path.is_file(),
                    active: active.iter().flatten().any(|a| a.file_name() == path.file_name())
                        || (e.role == HailoModelRole::Assistant
                            && assistant.as_deref() == Some(e.name)),
                    needs_hailort: needs_newer(e, version.as_deref()).map(str::to_owned),
                }
            })
            .collect();
        let recommended_missing = if reason.is_none() {
            recommended_missing(version.as_deref(), |file| dir.join(file).is_file())
                .iter()
                .map(|e| e.file.to_owned())
                .collect()
        } else {
            Vec::new()
        };
        let checked = dir.clone();
        let free_bytes = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&checked).ok()?;
            mbl_platform::disk::available_bytes(&checked).ok()
        })
        .await
        .ok()
        .flatten();
        let versions = if ten { versions(version.as_deref()) } else { Vec::new() };
        Ok(HailoModelsStatus {
            npu,
            supported: reason.is_none(),
            reason,
            hailort_version: version,
            directory: dir.display().to_string(),
            free_bytes,
            models,
            download,
            setup,
            recommended_missing,
            versions,
        })
    }

    /// Start downloading a model (one at a time). Progress is in `status`.
    pub async fn download(&self, actor: &Actor, file: &str) -> Result<()> {
        let status = self.status(actor).await?;
        let entry = Self::entry(file)?;
        self.start(status, vec![entry])
    }

    /// Download the recommended model for each job that has none, one after the other.
    pub async fn download_recommended(&self, actor: &Actor) -> Result<()> {
        let status = self.status(actor).await?;
        let entries = status
            .recommended_missing
            .iter()
            .map(|file| Self::entry(file))
            .collect::<Result<Vec<_>>>()?;
        self.start(status, entries)
    }

    fn start(&self, status: HailoModelsStatus, entries: Vec<&'static CatalogEntry>) -> Result<()> {
        if !status.supported {
            return Err(Error::Validation(status.reason.unwrap_or_default()));
        }
        for entry in &entries {
            if let Some(needed) = needs_newer(entry, status.hailort_version.as_deref()) {
                return Err(Error::Validation(format!(
                    "{} needs HailoRT {needed} or newer; this server has {}",
                    entry.name,
                    status.hailort_version.as_deref().unwrap_or("none")
                )));
            }
        }
        let size =
            |file: &str| status.models.iter().find(|m| m.file == file).and_then(|m| m.size_bytes);
        let queue: Vec<(&'static str, Option<u64>)> =
            entries.iter().map(|e| (e.file, size(e.file))).collect();
        let Some(&(first, first_size)) = queue.first() else { return Ok(()) };
        let version = status.hailort_version.clone().unwrap_or_default();
        let dir = PathBuf::from(&status.directory);
        let needed: u64 = queue.iter().filter_map(|(_, size)| *size).sum();
        if let Some(free) = status.free_bytes
            && needed > 0
            && free < needed + 1024 * 1024 * 1024
        {
            return Err(Error::Validation(format!(
                "Not enough free space in {} (needs {} MB plus 1 GB to spare)",
                dir.display(),
                needed / (1024 * 1024)
            )));
        }
        let begin = |file: &str, total_bytes| HailoModelDownload {
            file: file.to_owned(),
            total_bytes,
            ..Default::default()
        };
        {
            let mut lock = self.download.lock().map_err(|_| Error::Internal("lock".into()))?;
            if lock.as_ref().is_some_and(|d| !d.finished) {
                return Err(Error::Conflict("a model is already downloading".into()));
            }
            *lock = Some(begin(first, first_size));
        }
        let service = self.clone();
        tokio::spawn(async move {
            for (at, (file, _)) in queue.iter().enumerate() {
                let outcome = service.fetch(&version, &dir, file).await;
                let Ok(mut lock) = service.download.lock() else { return };
                // The next one replaces this one at once, so followers never see a pause.
                if outcome.is_ok()
                    && let Some((next, size)) = queue.get(at + 1)
                {
                    *lock = Some(begin(next, *size));
                    continue;
                }
                if let Some(d) = lock.as_mut() {
                    d.finished = true;
                    d.error = outcome
                        .err()
                        .map(|e| e.to_string().trim_start_matches("validation: ").to_owned());
                }
                return;
            }
        });
        Ok(())
    }

    async fn fetch(&self, version: &str, dir: &Path, file: &str) -> Result<()> {
        tokio::fs::create_dir_all(dir).await.map_err(Error::internal)?;
        let target = dir.join(file);
        let part = dir.join(format!("{file}.part"));
        let mut resp = self.http.get(url(version, file)).send().await.map_err(|e| {
            Error::External(format!("Could not reach Hailo's download server: {}", e.without_url()))
        })?;
        if !resp.status().is_success() {
            return Err(Error::External(format!(
                "Hailo's server has no {file} for HailoRT {version} ({})",
                resp.status()
            )));
        }
        let total = resp.content_length();
        let mut out = tokio::fs::File::create(&part).await.map_err(Error::internal)?;
        let mut received: u64 = 0;
        loop {
            let chunk = tokio::time::timeout(Duration::from_secs(60), resp.chunk())
                .await
                .map_err(|_| Error::External("The download stalled".into()))?
                .map_err(|e| {
                    Error::External(format!("The download broke off: {}", e.without_url()))
                })?;
            let Some(chunk) = chunk else { break };
            out.write_all(&chunk).await.map_err(Error::internal)?;
            received += chunk.len() as u64;
            if let Ok(mut lock) = self.download.lock()
                && let Some(d) = lock.as_mut()
            {
                d.received_bytes = received;
                d.total_bytes = total;
            }
        }
        out.flush().await.map_err(Error::internal)?;
        drop(out);
        if total.is_some_and(|t| t != received) {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(Error::External("The download is incomplete".into()));
        }
        // HailoRT must be able to read it, or it is no use.
        let check = tokio::process::Command::new("hailortcli")
            .arg("parse-hef")
            .arg(&part)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .status();
        if let Ok(Ok(status)) = tokio::time::timeout(Duration::from_secs(120), check).await
            && !status.success()
        {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(Error::External("HailoRT could not read the downloaded model".into()));
        }
        tokio::fs::rename(&part, &target).await.map_err(Error::internal)?;
        tracing::info!(file, bytes = received, "Hailo model installed");
        Ok(())
    }

    /// What MBL does with the NPU now, and whether it may use it.
    pub fn npu(&self, actor: &Actor) -> Result<mbl_hailo::NpuActivity> {
        actor.require_admin()?;
        Ok(mbl_hailo::npu_activity())
    }

    /// Let MBL use the NPU, or stop: everything it holds is released at once.
    pub async fn set_npu(&self, actor: &Actor, enabled: bool) -> Result<mbl_hailo::NpuActivity> {
        actor.require_admin()?;
        mbl_db::repo::settings::SettingsRepo::new(self.db.clone())
            .set(NPU_SETTING, if enabled { "true" } else { "false" })
            .await?;
        mbl_hailo::set_npu_enabled(enabled);
        tracing::info!(enabled, "NPU use by MBL changed");
        Ok(mbl_hailo::npu_activity())
    }

    /// Apply the saved switch at startup.
    pub async fn apply_saved_setting(&self) -> Result<()> {
        let saved =
            mbl_db::repo::settings::SettingsRepo::new(self.db.clone()).get(NPU_SETTING).await?;
        if let Ok(dir) = models_dir(&self.db).await {
            mbl_hwaccel::hailo::set_hailo_models_dir(dir);
        }
        mbl_hailo::set_npu_enabled(saved.as_deref() != Some("false"));
        Ok(())
    }

    /// Hailo-Ollama is no longer run by MBL: an assistant that used the one MBL started uses the
    /// same model on the NPU instead. One that somebody else runs on that address is left alone.
    /// Returns whether the assistant was moved.
    pub async fn move_from_hailo_ollama(&self) -> Result<bool> {
        /// Written when Hailo-Ollama was started or stopped from MBL.
        const STARTED_FROM_MBL: &str = "hailo_ollama_autostart";
        let settings = mbl_db::repo::settings::SettingsRepo::new(self.db.clone());
        if settings.get(STARTED_FROM_MBL).await?.is_none() {
            return Ok(false);
        }
        let address = settings.get("hailo_ollama_url").await?;
        let address = address.as_deref().unwrap_or("http://127.0.0.1:8000");
        let used =
            settings.get("assistant_provider").await?.is_none_or(|p| p == "openai_compatible")
                && settings.get("assistant_base_url").await?.is_some_and(|url| {
                    url.replace("//localhost", "//127.0.0.1").trim_end_matches('/')
                        == format!("{address}/v1")
                });
        // MBL's own stopped with MBL, so whatever answers now is somebody else's.
        let answers = used
            && reqwest::Client::new()
                .get(format!("{address}/api/version"))
                .timeout(Duration::from_secs(3))
                .send()
                .await
                .is_ok_and(|resp| resp.status().is_success());
        let moved = used && !answers;
        if moved {
            let model = match settings.get("assistant_model").await?.as_deref() {
                Some("qwen3:1.7b") => "Qwen3 1.7B",
                Some("qwen3:4b") => "Qwen3 4B",
                _ => "Qwen2.5 1.5B",
            };
            settings
                .set_many(&[
                    ("assistant_provider", "npu"),
                    ("assistant_base_url", ""),
                    ("assistant_model", model),
                ])
                .await?;
            tracing::info!(
                target: "mbl::npu",
                npu_model = model,
                "The assistant used Hailo-Ollama and now uses the model on the NPU; download it on \
                 the AI page"
            );
        }
        settings.delete(STARTED_FROM_MBL).await?;
        settings.delete("hailo_ollama_url").await?;
        Ok(moved)
    }

    /// Remove an installed model.
    pub async fn remove(&self, actor: &Actor, file: &str) -> Result<()> {
        actor.require_admin()?;
        let entry = Self::entry(file)?;
        if self
            .download
            .lock()
            .ok()
            .and_then(|d| d.clone())
            .is_some_and(|d| d.file == file && !d.finished)
        {
            return Err(Error::Conflict("this model is downloading".into()));
        }
        let path = models_dir(&self.db).await?.join(entry.file);
        match tokio::fs::remove_file(&path).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Error::NotFound),
            Err(e) => Err(Error::internal(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_addresses() {
        assert_eq!(parse_version("HailoRT-CLI version 5.4.0\n").as_deref(), Some("5.4.0"));
        assert_eq!(parse_version("5.5.0").as_deref(), Some("5.5.0"));
        assert_eq!(parse_version("no version here"), None);
        assert_eq!(
            url("5.4.0", "Whisper-Base.hef"),
            "https://dev-public.hailo.ai/v5.4.0/blob/Whisper-Base.hef"
        );
        assert!(HailoModelService::entry("../etc/passwd").is_err());
    }

    #[test]
    fn the_next_setup_step_is_one_command() {
        use mbl_hwaccel::NpuProfile::{Hailo8, Hailo10H, None as NoNpu};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for sub in ["proc/device-tree", "etc", "dev"] {
            std::fs::create_dir_all(root.join(sub)).unwrap();
        }
        let node = Some("/dev/h1x-0");
        let step = |profile, node, rt, gpp| next_setup_step(root, profile, node, rt, gpp);

        // Not a Raspberry Pi: say what is missing, but guess no package names.
        let other = step(Hailo10H, node, false, true).unwrap();
        assert_eq!((other.step, other.command), (HailoSetupStep::Driver, None));

        std::fs::write(root.join("proc/device-tree/model"), "Raspberry Pi 5 Model B\0").unwrap();
        std::fs::write(root.join("etc/os-release"), "VERSION_CODENAME=trixie\n").unwrap();
        assert_eq!(step(NoNpu, None, false, false), None);
        // The board shows on PCI, but there is no device file yet.
        let driver = step(Hailo10H, node, false, false).unwrap();
        assert_eq!(driver.step, HailoSetupStep::Driver);
        assert!(driver.command.unwrap().contains("install hailo-h10-all g++"));
        let eight = step(Hailo8, Some("/dev/hailo0"), false, true).unwrap();
        assert!(eight.command.unwrap().contains("install hailo-all g++"));

        std::fs::write(root.join("dev/h1x-0"), "").unwrap();
        assert_eq!(step(Hailo10H, node, false, true).unwrap().step, HailoSetupStep::Driver);
        assert_eq!(step(Hailo10H, node, true, false).unwrap().step, HailoSetupStep::Compiler);
        assert_eq!(step(Hailo10H, node, true, true), None);

        // Raspberry Pi has no Hailo-10H packages for Bookworm.
        std::fs::write(root.join("etc/os-release"), "VERSION_CODENAME=bookworm\n").unwrap();
        assert_eq!(step(Hailo10H, node, false, true).unwrap().step, HailoSetupStep::System);
        assert_eq!(step(Hailo10H, node, true, true), None, "working already");
    }

    #[test]
    fn recommended_is_one_model_per_job() {
        let files = |version, have: &[&str]| -> Vec<&str> {
            recommended_missing(Some(version), |f| have.contains(&f))
                .iter()
                .map(|e| e.file)
                .collect()
        };
        let both = ["Qwen2-VL-2B-Instruct.hef", "Whisper-Base.hef"];
        // 5.1.1 is what Raspberry Pi packages.
        assert_eq!(files("5.1.1", &[]), both);
        assert_eq!(files("5.5.0", &[]), both);
        assert!(files("5.0.0", &[]).is_empty());
        // Another model already does the job.
        assert_eq!(files("5.5.0", &["Qwen3-VL-2B-Instruct.hef"]), ["Whisper-Base.hef"]);
        assert!(files("5.5.0", &both).is_empty());
    }

    #[test]
    fn each_version_lists_what_it_adds() {
        let list = versions(Some("5.3.0"));
        let seen: Vec<_> = list.iter().map(|v| (v.version.as_str(), v.included)).collect();
        assert_eq!(seen, [("5.1.1", true), ("5.2.0", true), ("5.3.0", true), ("5.5.0", false)]);
        assert_eq!(list[2].models, ["Qwen3-VL 2B", "Qwen3 1.7B"]);
        assert!(versions(None).iter().all(|v| !v.included));
    }

    #[test]
    fn only_downloaded_language_models_can_answer() {
        use mbl_agent::LocalModel as _;
        let dir = tempfile::tempdir().unwrap();
        let npu = NpuLanguageModels::new(dir.path().to_owned());
        assert!(npu.models().is_empty());
        std::fs::write(dir.path().join("Qwen2.5-1.5B-Instruct.hef"), "").unwrap();
        std::fs::write(dir.path().join("Whisper-Base.hef"), "").unwrap();
        assert_eq!(npu.models(), ["Qwen2.5 1.5B"]);
        assert!(npu.path("Qwen2.5 1.5B").is_ok());
        assert!(npu.path("Whisper Base").is_err(), "not a language model");
        assert!(npu.path("../Whisper-Base").is_err());
    }

    #[test]
    fn newer_models_wait_for_their_hailort() {
        let big = HailoModelService::entry("Qwen3-VL-4B-Instruct.hef").unwrap();
        let small = HailoModelService::entry("Qwen2-VL-2B-Instruct.hef").unwrap();
        assert_eq!(needs_newer(big, Some("5.4.0")), Some("5.5.0"));
        assert_eq!(needs_newer(big, Some("5.5.0")), None);
        assert_eq!(needs_newer(big, Some("5.10.1")), None);
        assert_eq!(needs_newer(small, Some("5.4.0")), None);
        assert_eq!(needs_newer(big, None), None);
        assert!(version_key("5.10.0") > version_key("5.9.9"));
    }
}
