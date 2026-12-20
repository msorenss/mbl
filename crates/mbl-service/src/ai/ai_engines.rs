//! AI without a Hailo NPU, set up from the Hardware page (Windows plan W1–W3).
//!
//! The engines themselves are in `mbl-ai`. This service keeps their settings, installs what they
//! need into `<data dir>/ai/` (ONNX Runtime with DirectML, a YOLO model, whisper.cpp and its
//! models), shows what is installed and which engine does each job, and hands the configured
//! engines to `mbl-ai`. The NPU still comes first where MBL may use it and has the model.
//!
//! Everything is downloaded only when an administrator presses **Install**, with the size shown,
//! as for the NPU models.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mbl_core::{Actor, Error, Result};
use mbl_db::Db;
use mbl_db::repo::settings::SettingsRepo;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use utoipa::ToSchema;

const OLLAMA_URL: &str = "ai_ollama_url";
const OLLAMA_MODEL: &str = "ai_ollama_model";
const OBJECTS_ENABLED: &str = "ai_objects_enabled";
const SPEECH_MODEL: &str = "ai_speech_model";
const SCENE_PROMPT: &str = "ai_scene_prompt";
const SCENE_METADATA: &str = "ai_scene_metadata";
const SCENE_CHARACTERS: &str = "ai_scene_characters";
/// Tests point the downloads at a fake server: `{base}/nuget/…`, `{base}/hf/…`, `{base}/gh/…`.
const SOURCE_OVERRIDE: &str = "ai_download_base";

const NUGET: &str = "https://api.nuget.org/v3-flatcontainer";
const HUGGING_FACE: &str = "https://huggingface.co";
const GITHUB_API: &str = "https://api.github.com";
const ORT_VERSION: &str = "1.24.4";
const DIRECTML_VERSION: &str = "1.15.4";
/// Ultralytics' YOLO11s exported to ONNX at 640 px (AGPL-3.0, like MBL).
const YOLO_REPO: &str = "giangndm/yolo11-onnx";
/// HTDemucs' network for voice separation (`webnn/stem-separator`, MIT), at a fixed revision:
/// the files' sizes and SHA-256 are checked after the download.
const HTDEMUCS_REPO: &str = "webnn/stem-separator";
const HTDEMUCS_REVISION: &str = "b56f9e66ceffca2401f83d2469dadaddd06e4994";
const HTDEMUCS_DIR: &str = "htdemucs";
pub const HTDEMUCS_FILE: &str = "htdemucs_fwd.onnx";
const HTDEMUCS_FILES: [(&str, u64, &str); 2] = [
    (
        "htdemucs_fwd.onnx",
        2_385_507,
        "555f511fb653348a1c9495ab6b6091767d1920798f3fba68629a1fe5b135a45f",
    ),
    (
        "htdemucs_fwd.onnx.data",
        168_361_984,
        "23a7c68669c041363caaef94641e961dc8c4e16b9891cb87f58f0e199a5e8820",
    ),
];
const YOLO_FILE: &str = "yolo11s_640.onnx";
const WHISPER_MODELS: &[(&str, &str, u64)] = &[
    ("ggml-base.bin", "Whisper Base", 147_951_465),
    ("ggml-small.bin", "Whisper Small", 487_601_967),
];

/// What an install puts on the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AiComponentId {
    /// ONNX Runtime (with DirectML on Windows).
    OnnxRuntime,
    /// YOLO11s for objects.
    Yolo,
    /// The whisper.cpp program (Windows build).
    WhisperCpp,
    WhisperBase,
    WhisperSmall,
    /// HTDemucs for karaoke: the singer apart from the backing.
    #[serde(rename = "htdemucs")]
    HtDemucs,
}

impl AiComponentId {
    const ALL: [Self; 6] = [
        Self::OnnxRuntime,
        Self::Yolo,
        Self::WhisperCpp,
        Self::WhisperBase,
        Self::WhisperSmall,
        Self::HtDemucs,
    ];

    fn parse(id: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|c| {
                serde_json::to_value(c).ok().and_then(|v| v.as_str().map(str::to_owned)).as_deref()
                    == Some(id)
            })
            .ok_or(Error::NotFound)
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::OnnxRuntime => "onnx-runtime",
            Self::Yolo => "yolo",
            Self::WhisperCpp => "whisper-cpp",
            Self::WhisperBase => "whisper-base",
            Self::WhisperSmall => "whisper-small",
            Self::HtDemucs => "htdemucs",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiComponent {
    pub id: AiComponentId,
    pub job: mbl_ai::AiJob,
    pub name: String,
    pub description: String,
    /// About this much is downloaded.
    pub size_bytes: Option<u64>,
    pub installed: bool,
    /// Can be installed from here on this server.
    pub available: bool,
    /// Why not, or how to get it otherwise.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiDownload {
    pub component: String,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    pub finished: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    /// Ollama's address for scene sentences (default: the assistant's Ollama, else this computer).
    pub ollama_url: String,
    /// The vision model; empty means scene sentences without the NPU are off.
    pub ollama_model: String,
    /// Find objects with ONNX Runtime when it and a model are installed.
    pub objects_enabled: bool,
    /// `ggml-base.bin` or `ggml-small.bin`.
    pub speech_model: String,
    /// The question for scene sentences (NPU and Ollama); empty means the default.
    pub scene_prompt: String,
    /// What is asked when `scene_prompt` is empty.
    pub default_scene_prompt: String,
    /// Give the model the title, year, genres and a short plot.
    pub scene_metadata: bool,
    /// Also give it the characters and who plays them.
    pub scene_characters: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAiSettings {
    #[serde(default)]
    pub ollama_url: Option<String>,
    #[serde(default)]
    pub ollama_model: Option<String>,
    #[serde(default)]
    pub objects_enabled: Option<bool>,
    #[serde(default)]
    pub speech_model: Option<String>,
    /// Empty restores the default question.
    #[serde(default)]
    pub scene_prompt: Option<String>,
    #[serde(default)]
    pub scene_metadata: Option<bool>,
    #[serde(default)]
    pub scene_characters: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AiEnginesStatus {
    /// Which engine does each job now.
    pub in_use: Vec<mbl_ai::EngineInUse>,
    pub settings: AiSettings,
    pub components: Vec<AiComponent>,
    pub download: Option<AiDownload>,
    pub directory: String,
    pub free_bytes: Option<u64>,
    /// Transcoding uses the graphics card fully; GPU engines wait.
    pub gpu_busy: bool,
    /// The last engine that could not start, and why.
    pub last_error: Option<String>,
}

/// The graphics card a vision model would run on, and its memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GpuMemory {
    pub name: String,
    pub vram_bytes: u64,
}

/// The card with the most memory: NVIDIA's own figure first, then Windows' adapters (leaving out
/// Microsoft's software adapter).
pub fn gpu_memory(fp: &mbl_hwaccel::HardwareFingerprint) -> Option<GpuMemory> {
    let nvidia = fp.nvidia_gpus.iter().filter_map(|g| {
        g.memory_total_mib
            .map(|mib| GpuMemory { name: g.name.clone(), vram_bytes: mib * 1024 * 1024 })
    });
    let dxgi = fp
        .dxgi_adapters
        .iter()
        .filter(|a| a.vendor_id != 0x1414 && a.dedicated_video_memory_bytes > 0)
        .map(|a| GpuMemory { name: a.name.clone(), vram_bytes: a.dedicated_video_memory_bytes });
    let best = |it: &mut dyn Iterator<Item = GpuMemory>| it.max_by_key(|g| g.vram_bytes);
    best(&mut nvidia.into_iter()).or_else(|| best(&mut dxgi.into_iter()))
}

/// One model in the vision catalog, as it stands on this server.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisionModel {
    pub name: String,
    pub title: String,
    pub description: String,
    pub download_bytes: u64,
    /// Estimated graphics memory while it describes a frame.
    pub vram_bytes: u64,
    pub fit: mbl_ai::ollama::VramFit,
    /// In Ollama already.
    pub installed: bool,
    /// The model scene sentences use now.
    pub selected: bool,
    /// The largest model that fits this card with room to spare.
    pub recommended: bool,
    /// Loaded in Ollama now: the real memory use, and how much is on the graphics card.
    pub loaded: Option<mbl_ai::ollama::LoadedModel>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VisionModels {
    /// This computer's graphics card, when Ollama runs here and a card with known memory was found.
    pub gpu: Option<GpuMemory>,
    /// Ollama is on this computer (so the card above is the one it uses).
    pub ollama_local: bool,
    /// Why Ollama could not be asked what it has, if it could not.
    pub ollama_error: Option<String>,
    pub models: Vec<VisionModel>,
    /// Loaded models that are not in the catalog (the assistant's, for example).
    pub other_loaded: Vec<mbl_ai::ollama::LoadedModel>,
}

/// Which vision model to suggest: the largest that fits with room to spare, or the smallest
/// when nothing is known about the card.
fn recommend(models: &mut [VisionModel]) {
    use mbl_ai::ollama::VramFit;
    let pick = models.iter().rposition(|m| m.fit == VramFit::Fits).or_else(|| {
        models
            .iter()
            .all(|m| m.fit == VramFit::Unknown)
            .then(|| models.iter().position(|m| m.name == "qwen3-vl:4b-instruct"))
            .flatten()
    });
    if let Some(i) = pick {
        models[i].recommended = true;
    }
}

#[derive(Clone)]
pub struct AiEngineService {
    db: Db,
    http: reqwest::Client,
    download: Arc<Mutex<Option<AiDownload>>>,
    last_error: Arc<Mutex<Option<String>>>,
    /// One `apply` at a time.
    applying: Arc<tokio::sync::Mutex<()>>,
    /// The graphics card with the most memory, found at start.
    gpu: Option<GpuMemory>,
}

impl std::fmt::Debug for AiEngineService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiEngineService").finish_non_exhaustive()
    }
}

fn windows_x64() -> bool {
    cfg!(windows) && std::env::consts::ARCH == "x86_64"
}

/// The NuGet runtime folder for this computer, when ONNX Runtime publishes one.
fn ort_runtime() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("win-x64"),
        ("linux", "x86_64") => Some("linux-x64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        _ => None,
    }
}

/// Which whisper.cpp release file to use: Vulkan (every card) first, then the plain x64 build.
fn pick_whisper_asset(names: &[String]) -> Option<(String, bool)> {
    let windows: Vec<&String> = names
        .iter()
        .filter(|n| {
            let l = n.to_ascii_lowercase();
            l.ends_with(".zip")
                && (l.contains("x64") || l.contains("win64") || l.contains("amd64"))
                && !l.contains("arm")
                && !l.contains("xcframework")
        })
        .collect();
    let find = |want: &dyn Fn(&str) -> bool| {
        windows.iter().find(|n| want(&n.to_ascii_lowercase())).map(|n| (*n).clone())
    };
    if let Some(n) = find(&|l| l.contains("vulkan")) {
        return Some((n, true));
    }
    find(&|l| {
        l.starts_with("whisper-bin-x64")
            || (!l.contains("cublas") && !l.contains("cuda") && !l.contains("blas"))
    })
    .map(|n| (n, false))
    .or_else(|| find(&|l| l.contains("blas") && !l.contains("cublas")).map(|n| (n, false)))
}

/// Unpack the files of `zip` whose path ends with one of `wanted` into `dir` (flat), or every
/// file when `wanted` is empty (keeping folders). Paths that leave `dir` are skipped.
fn unzip(zip: &Path, dir: &Path, wanted: &[&str]) -> Result<usize> {
    let file = std::fs::File::open(zip).map_err(Error::internal)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| Error::External(format!("The download is not a zip archive: {e}")))?;
    std::fs::create_dir_all(dir).map_err(Error::internal)?;
    let mut count = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| Error::External(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        let Some(inner) = entry.enclosed_name() else { continue };
        let name = inner.to_string_lossy().replace('\\', "/");
        let target = if wanted.is_empty() {
            dir.join(&inner)
        } else {
            let Some(want) = wanted.iter().find(|w| name.ends_with(*w)) else { continue };
            dir.join(want.rsplit('/').next().unwrap_or(want))
        };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(Error::internal)?;
        }
        let mut out = std::fs::File::create(&target).map_err(Error::internal)?;
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).map_err(Error::internal)?;
        std::io::Write::write_all(&mut out, &buf).map_err(Error::internal)?;
        #[cfg(unix)]
        if entry.unix_mode().is_some_and(|m| m & 0o111 != 0) {
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) =
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755))
            {
                tracing::warn!(target: "mbl::ai", file = %target.display(), error = %e, "could not mark an unpacked program as executable");
            }
        }
        count += 1;
    }
    Ok(count)
}

/// Length and SHA-256 (hex) of a file.
fn sha256_file(path: &Path) -> Result<(u64, String)> {
    use sha2::Digest;
    let mut file = std::fs::File::open(path).map_err(Error::internal)?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut len = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(Error::internal)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        len += n as u64;
    }
    let digest = hasher.finalize();
    Ok((len, digest.iter().map(|b| format!("{b:02x}")).collect()))
}

impl AiEngineService {
    pub fn new(db: Db, gpu: Option<GpuMemory>) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self {
            db,
            http,
            download: Arc::default(),
            last_error: Arc::default(),
            applying: Arc::default(),
            gpu,
        }
    }

    fn settings_repo(&self) -> SettingsRepo {
        SettingsRepo::new(self.db.clone())
    }

    /// `<data dir>/ai`.
    async fn base_dir(&self) -> Result<PathBuf> {
        let file = mbl_db::repo::maintenance::db_file(&self.db)
            .await?
            .ok_or_else(|| Error::Validation("The database is not a file".into()))?;
        Ok(Path::new(&file).parent().unwrap_or(Path::new(".")).join("ai"))
    }

    async fn sources(&self) -> (String, String, String) {
        match self.settings_repo().get(SOURCE_OVERRIDE).await.ok().flatten() {
            Some(base) => {
                let base = base.trim_end_matches('/').to_owned();
                (format!("{base}/nuget"), format!("{base}/hf"), format!("{base}/gh"))
            }
            None => (NUGET.into(), HUGGING_FACE.into(), GITHUB_API.into()),
        }
    }

    /// The saved settings, with defaults filled in.
    pub async fn settings(&self) -> Result<AiSettings> {
        let repo = self.settings_repo();
        let ollama_url = match repo.get(OLLAMA_URL).await?.filter(|u| !u.trim().is_empty()) {
            Some(url) => url,
            None => {
                // The assistant's Ollama, when it uses one.
                let provider = repo.get("assistant_provider").await?.unwrap_or_default();
                let base = repo.get("assistant_base_url").await?.unwrap_or_default();
                if provider.contains("ollama") && !provider.contains("hailo") && !base.is_empty() {
                    mbl_ai::ollama::native_base(&base)
                } else {
                    mbl_ai::ollama::DEFAULT_URL.to_owned()
                }
            }
        };
        Ok(AiSettings {
            ollama_url,
            ollama_model: repo.get(OLLAMA_MODEL).await?.unwrap_or_default(),
            objects_enabled: repo.get(OBJECTS_ENABLED).await?.as_deref() != Some("false"),
            speech_model: repo
                .get(SPEECH_MODEL)
                .await?
                .filter(|m| WHISPER_MODELS.iter().any(|(f, _, _)| f == m))
                .unwrap_or_else(|| WHISPER_MODELS[0].0.to_owned()),
            scene_prompt: repo.get(SCENE_PROMPT).await?.unwrap_or_default(),
            default_scene_prompt: mbl_ai::DEFAULT_SCENE_PROMPT.to_owned(),
            scene_metadata: repo.get(SCENE_METADATA).await?.as_deref() != Some("false"),
            scene_characters: repo.get(SCENE_CHARACTERS).await?.as_deref() == Some("true"),
        })
    }

    pub async fn update(&self, actor: &Actor, update: UpdateAiSettings) -> Result<AiEnginesStatus> {
        actor.require_admin()?;
        let repo = self.settings_repo();
        if let Some(url) = update.ollama_url {
            let url = url.trim();
            if !url.is_empty() {
                let parsed = reqwest::Url::parse(url)
                    .map_err(|_| Error::Validation("Ollama's address is not a URL".into()))?;
                if !matches!(parsed.scheme(), "http" | "https")
                    || parsed.host_str().is_none()
                    || !parsed.username().is_empty()
                    || parsed.password().is_some()
                {
                    return Err(Error::Validation(
                        "Ollama's address must be http(s)://host:port".into(),
                    ));
                }
            }
            repo.set(OLLAMA_URL, &mbl_ai::ollama::native_base(url)).await?;
        }
        if let Some(model) = update.ollama_model {
            let model = model.trim();
            if model.len() > 200 || model.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err(Error::Validation("That is not an Ollama model name".into()));
            }
            repo.set(OLLAMA_MODEL, model).await?;
        }
        if let Some(on) = update.objects_enabled {
            repo.set(OBJECTS_ENABLED, if on { "true" } else { "false" }).await?;
        }
        if let Some(model) = update.speech_model {
            if !WHISPER_MODELS.iter().any(|(f, _, _)| *f == model) {
                return Err(Error::Validation("Choose ggml-base.bin or ggml-small.bin".into()));
            }
            repo.set(SPEECH_MODEL, &model).await?;
        }
        if let Some(prompt) = update.scene_prompt {
            let prompt = prompt.trim();
            if prompt.chars().count() > mbl_ai::scene::MAX_PROMPT_CHARS {
                return Err(Error::Validation(format!(
                    "The question can be at most {} characters",
                    mbl_ai::scene::MAX_PROMPT_CHARS
                )));
            }
            let prompt = if prompt == mbl_ai::DEFAULT_SCENE_PROMPT { "" } else { prompt };
            repo.set(SCENE_PROMPT, prompt).await?;
        }
        if let Some(on) = update.scene_metadata {
            repo.set(SCENE_METADATA, if on { "true" } else { "false" }).await?;
        }
        if let Some(on) = update.scene_characters {
            repo.set(SCENE_CHARACTERS, if on { "true" } else { "false" }).await?;
        }
        self.apply().await;
        self.status(actor).await
    }

    /// Ollama's models at `url` (or the saved address), vision models first.
    pub async fn ollama_models(
        &self,
        actor: &Actor,
        url: Option<&str>,
    ) -> Result<Vec<mbl_ai::ollama::OllamaModelInfo>> {
        actor.require_admin()?;
        let url = match url.map(str::trim).filter(|u| !u.is_empty()) {
            Some(u) => u.to_owned(),
            None => self.settings().await?.ollama_url,
        };
        mbl_ai::ollama::list_models(&url).await.map_err(Error::Unavailable)
    }

    /// The vision models MBL offers for Ollama, with what each needs, whether it fits this
    /// computer's graphics card and what Ollama has installed and loaded.
    pub async fn vision_models(&self, actor: &Actor, url: Option<&str>) -> Result<VisionModels> {
        use mbl_ai::ollama;
        actor.require_admin()?;
        let settings = self.settings().await?;
        let url = url.map(str::trim).filter(|u| !u.is_empty()).unwrap_or(&settings.ollama_url);
        let local = ollama::is_this_computer(url).await;
        let gpu = if local { self.gpu.clone() } else { None };
        let (installed, loaded) =
            tokio::join!(ollama::list_models(url), ollama::loaded_models(url));
        let ollama_error = installed.as_ref().err().cloned();
        let installed: Vec<String> =
            installed.unwrap_or_default().into_iter().map(|m| m.name).collect();
        let mut loaded = loaded.unwrap_or_default();
        let same = |a: &str, b: &str| a == b || a.strip_suffix(":latest") == Some(b);
        let mut models: Vec<VisionModel> = ollama::VISION_CATALOG
            .iter()
            .map(|e| VisionModel {
                name: e.name.to_owned(),
                title: e.title.to_owned(),
                description: e.description.to_owned(),
                download_bytes: e.download_bytes,
                vram_bytes: e.vram_bytes,
                fit: ollama::vram_fit(e.vram_bytes, gpu.as_ref().map(|g| g.vram_bytes)),
                installed: installed.iter().any(|n| same(n, e.name)),
                selected: same(&settings.ollama_model, e.name),
                recommended: false,
                loaded: loaded.iter().position(|l| same(&l.name, e.name)).map(|i| loaded.remove(i)),
            })
            .collect();
        recommend(&mut models);
        Ok(VisionModels { gpu, ollama_local: local, ollama_error, models, other_loaded: loaded })
    }

    /// Pull a catalog model into Ollama in the background; progress is in `status` as the
    /// download `ollama:<name>`. The first model pulled becomes the scene model.
    pub async fn pull_vision(&self, actor: &Actor, name: &str) -> Result<()> {
        actor.require_admin()?;
        let entry = mbl_ai::ollama::vision_entry(name).ok_or(Error::NotFound)?;
        let url = self.settings().await?.ollama_url;
        // Fail now, not in the background, when Ollama is not there.
        mbl_ai::ollama::list_models(&url).await.map_err(Error::Unavailable)?;
        {
            let mut lock = self.download.lock().map_err(|_| Error::Internal("lock".into()))?;
            if lock.as_ref().is_some_and(|d| !d.finished) {
                return Err(Error::Conflict("something is already downloading".into()));
            }
            *lock = Some(AiDownload {
                component: format!("ollama:{}", entry.name),
                total_bytes: Some(entry.download_bytes),
                ..Default::default()
            });
        }
        let service = self.clone();
        tokio::spawn(async move {
            let progress = service.download.clone();
            let outcome = mbl_ai::ollama::pull(&url, entry.name, move |p| {
                if let Ok(mut lock) = progress.lock()
                    && let Some(d) = lock.as_mut()
                {
                    d.received_bytes = p.received();
                    if let Some(t) = p.total() {
                        d.total_bytes = Some(t);
                    }
                }
            })
            .await;
            match &outcome {
                Ok(()) => {
                    tracing::info!(target: "mbl::ai", model = entry.name, "vision model pulled into Ollama");
                    let repo = service.settings_repo();
                    if repo.get(OLLAMA_MODEL).await.ok().flatten().unwrap_or_default().is_empty() {
                        if let Err(e) = repo.set(OLLAMA_MODEL, entry.name).await {
                            tracing::warn!(target: "mbl::ai", model = entry.name, error = %e, "could not choose the pulled model for scene descriptions");
                        }
                        service.apply().await;
                    }
                }
                Err(e) => {
                    tracing::warn!(target: "mbl::ai", model = entry.name, error = %e, "Ollama pull failed");
                }
            }
            if let Ok(mut lock) = service.download.lock()
                && let Some(d) = lock.as_mut()
            {
                d.finished = true;
                d.error = outcome.err();
            }
        });
        Ok(())
    }

    /// Remove a catalog model from Ollama. When it was the scene model, scene sentences without
    /// the NPU turn off.
    pub async fn remove_vision(&self, actor: &Actor, name: &str) -> Result<()> {
        actor.require_admin()?;
        let entry = mbl_ai::ollama::vision_entry(name).ok_or(Error::NotFound)?;
        if self
            .download
            .lock()
            .ok()
            .and_then(|d| d.clone())
            .is_some_and(|d| !d.finished && d.component == format!("ollama:{}", entry.name))
        {
            return Err(Error::Conflict("the model is downloading".into()));
        }
        let settings = self.settings().await?;
        mbl_ai::ollama::delete(&settings.ollama_url, entry.name).await.map_err(Error::External)?;
        if settings.ollama_model == entry.name {
            self.settings_repo().set(OLLAMA_MODEL, "").await?;
            self.apply().await;
        }
        Ok(())
    }

    fn ort_dir(base: &Path) -> PathBuf {
        base.join("onnxruntime")
    }

    fn models_dir(base: &Path) -> PathBuf {
        base.join("models")
    }

    fn whisper_dir(base: &Path) -> PathBuf {
        base.join("whisper")
    }

    /// The YOLO model: the one MBL installs, or any `.onnx` an admin put in `ai/models`.
    fn yolo_model(base: &Path) -> Option<PathBuf> {
        let dir = Self::models_dir(base);
        let installed = dir.join(YOLO_FILE);
        if installed.is_file() {
            return Some(installed);
        }
        let mut found: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("onnx"))
            .collect();
        found.sort();
        found.into_iter().next()
    }

    fn whisper_gpu(base: &Path) -> bool {
        std::fs::read_to_string(Self::whisper_dir(base).join("variant.txt"))
            .is_ok_and(|v| v.trim() == "vulkan")
    }

    fn installed(base: &Path, id: AiComponentId) -> bool {
        match id {
            AiComponentId::OnnxRuntime => mbl_ai::onnx::library_in(&Self::ort_dir(base)).is_some(),
            AiComponentId::Yolo => Self::yolo_model(base).is_some(),
            AiComponentId::WhisperCpp => {
                mbl_ai::whisper_cpp::find_program(&Self::whisper_dir(base)).is_some()
            }
            AiComponentId::WhisperBase => {
                Self::models_dir(base).join(WHISPER_MODELS[0].0).is_file()
            }
            AiComponentId::WhisperSmall => {
                Self::models_dir(base).join(WHISPER_MODELS[1].0).is_file()
            }
            AiComponentId::HtDemucs => Self::htdemucs_model(base).is_some(),
        }
    }

    /// The installed HTDemucs network, when both its files are there in full.
    fn htdemucs_model(base: &Path) -> Option<PathBuf> {
        let dir = Self::models_dir(base).join(HTDEMUCS_DIR);
        HTDEMUCS_FILES
            .iter()
            .all(|(file, size, _)| {
                std::fs::metadata(dir.join(file)).is_ok_and(|m| m.is_file() && m.len() == *size)
            })
            .then(|| dir.join(HTDEMUCS_FILE))
    }

    /// ONNX Runtime and the HTDemucs network for voice separation, when both are installed;
    /// the flag asks for DirectML (Windows).
    pub async fn voice_separation(&self) -> Option<(PathBuf, PathBuf, bool)> {
        let base = self.base_dir().await.ok()?;
        tokio::task::spawn_blocking(move || {
            let lib = mbl_ai::onnx::library_in(&Self::ort_dir(&base))?;
            let model = Self::htdemucs_model(&base)?;
            Some((lib, model, windows_x64()))
        })
        .await
        .ok()
        .flatten()
    }

    fn components(base: &Path) -> Vec<AiComponent> {
        use mbl_ai::AiJob;
        let ort = ort_runtime();
        let mut out = vec![
            AiComponent {
                id: AiComponentId::OnnxRuntime,
                job: AiJob::Objects,
                name: if windows_x64() { "ONNX Runtime with DirectML" } else { "ONNX Runtime" }.into(),
                description: if windows_x64() {
                    "Runs the object model on any DirectX 12 graphics card (NVIDIA, AMD, Intel), or the processor.".into()
                } else {
                    "Runs the object model on the processor.".into()
                },
                size_bytes: Some(if windows_x64() { 12_458_649 + 202_292_617 } else { 125_194_303 }),
                installed: Self::installed(base, AiComponentId::OnnxRuntime),
                available: ort.is_some(),
                note: ort.is_none().then(|| "ONNX Runtime publishes no build for this computer.".to_owned()),
            },
            AiComponent {
                id: AiComponentId::Yolo,
                job: AiJob::Objects,
                name: "YOLO11s".into(),
                description: "Finds people and objects in the frame for the companion and scene search (AGPL-3.0, Ultralytics). You can also put your own YOLO .onnx in the models folder.".into(),
                size_bytes: Some(38_000_000),
                installed: Self::installed(base, AiComponentId::Yolo),
                available: true,
                note: None,
            },
            AiComponent {
                id: AiComponentId::WhisperCpp,
                job: AiJob::Speech,
                name: "whisper.cpp".into(),
                description: "Speech to text on the server (Vulkan build when the release has one, otherwise the processor).".into(),
                size_bytes: None,
                installed: Self::installed(base, AiComponentId::WhisperCpp),
                available: windows_x64(),
                note: (!windows_x64()).then(|| {
                    "Install whisper-cli from your system's packages or build whisper.cpp; MBL finds it on PATH or in the whisper folder.".to_owned()
                }),
            },
        ];
        out.push(AiComponent {
            id: AiComponentId::HtDemucs,
            job: AiJob::VoiceSeparation,
            name: "HTDemucs".into(),
            description: "Takes the singer apart from the backing for karaoke: a backing track without the voice, and the melody of songs that have no UltraStar file (MIT, Meta). Runs in ONNX Runtime; a graphics card on Windows is many times faster than the processor.".into(),
            size_bytes: Some(HTDEMUCS_FILES.iter().map(|(_, size, _)| size).sum()),
            installed: Self::installed(base, AiComponentId::HtDemucs),
            available: ort.is_some(),
            note: ort.is_none().then(|| "ONNX Runtime publishes no build for this computer.".to_owned()),
        });
        for (i, (file, name, size)) in WHISPER_MODELS.iter().enumerate() {
            out.push(AiComponent {
                id: if i == 0 { AiComponentId::WhisperBase } else { AiComponentId::WhisperSmall },
                job: AiJob::Speech,
                name: (*name).to_owned(),
                description: if i == 0 {
                    format!("{file}: the speech model for whisper.cpp (MIT).")
                } else {
                    format!("{file}: more accurate, about three times slower.")
                },
                size_bytes: Some(*size),
                installed: Self::models_dir(base).join(file).is_file(),
                available: true,
                note: None,
            });
        }
        out
    }

    pub async fn status(&self, actor: &Actor) -> Result<AiEnginesStatus> {
        actor.require_admin()?;
        let download = self.download.lock().ok().and_then(|d| d.clone());
        let base = self.base_dir().await?;
        let settings = self.settings().await?;
        let b = base.clone();
        let (components, in_use) =
            tokio::task::spawn_blocking(move || (Self::components(&b), mbl_ai::engines_in_use()))
                .await
                .map_err(Error::internal)?;
        let free_bytes = std::fs::create_dir_all(&base)
            .ok()
            .and_then(|()| mbl_platform::disk::available_bytes(&base).ok());
        Ok(AiEnginesStatus {
            in_use,
            settings,
            components,
            download,
            directory: base.display().to_string(),
            free_bytes,
            gpu_busy: mbl_ai::gpu_busy(),
            last_error: self.last_error.lock().ok().and_then(|e| e.clone()),
        })
    }

    /// Build the engines from the settings and what is installed, and hand them to `mbl-ai`.
    /// Called at start, after a change and after an install.
    pub async fn apply(&self) {
        let _turn = self.applying.lock().await;
        let (Ok(base), Ok(settings)) = (self.base_dir().await, self.settings().await) else {
            return;
        };
        mbl_ai::set_scene_settings(mbl_ai::SceneSettings {
            prompt: Some(settings.scene_prompt.clone()).filter(|p| !p.trim().is_empty()),
            metadata: settings.scene_metadata,
            characters: settings.scene_characters,
        });
        let mut engines = mbl_ai::Engines::default();
        let mut errors = Vec::new();
        if !settings.ollama_model.trim().is_empty() {
            engines.describer = Some(Arc::new(mbl_ai::ollama::OllamaVision::new(
                &settings.ollama_url,
                &settings.ollama_model,
            )));
        }
        #[cfg(feature = "onnx")]
        if settings.objects_enabled
            && let (Some(lib), Some(model)) =
                (mbl_ai::onnx::library_in(&Self::ort_dir(&base)), Self::yolo_model(&base))
        {
            let opened = tokio::task::spawn_blocking(move || {
                mbl_ai::onnx::YoloOnnx::open(&lib, &model, cfg!(windows))
            })
            .await;
            match opened {
                Ok(Ok(yolo)) => engines.detector = Some(Arc::new(yolo)),
                Ok(Err(e)) => errors.push(format!("ONNX Runtime: {e}")),
                Err(e) => errors.push(format!("ONNX Runtime: {e}")),
            }
        }
        let model = Self::models_dir(&base).join(&settings.speech_model);
        let model = if model.is_file() {
            Some(model)
        } else {
            // The other size, when only that one is installed.
            WHISPER_MODELS
                .iter()
                .map(|(f, _, _)| Self::models_dir(&base).join(f))
                .find(|p| p.is_file())
        };
        if let (Some(program), Some(model)) =
            (mbl_ai::whisper_cpp::find_program(&Self::whisper_dir(&base)), model)
        {
            engines.recognizer = Some(Arc::new(mbl_ai::whisper_cpp::WhisperCpp::new(
                program,
                model,
                Self::whisper_gpu(&base),
            )));
        }
        if let Ok(mut last) = self.last_error.lock() {
            *last = (!errors.is_empty()).then(|| errors.join("; "));
        }
        for e in &errors {
            tracing::warn!(target: "mbl::ai", error = %e, "an AI engine could not start");
        }
        mbl_ai::set_engines(engines);
    }

    /// Start installing a component (one at a time). Progress is in `status`.
    pub async fn install(&self, actor: &Actor, id: &str) -> Result<()> {
        let status = self.status(actor).await?;
        let id = AiComponentId::parse(id)?;
        let component =
            status.components.iter().find(|c| c.id == id).ok_or(Error::NotFound)?.clone();
        if !component.available {
            return Err(Error::Validation(component.note.unwrap_or_default()));
        }
        if let (Some(size), Some(free)) = (component.size_bytes, status.free_bytes)
            && free < size * 2 + 512 * 1024 * 1024
        {
            return Err(Error::Validation(format!(
                "Not enough free space in {} (needs about {} MB plus room to unpack)",
                status.directory,
                size / (1024 * 1024)
            )));
        }
        {
            let mut lock = self.download.lock().map_err(|_| Error::Internal("lock".into()))?;
            if lock.as_ref().is_some_and(|d| !d.finished) {
                return Err(Error::Conflict("something is already downloading".into()));
            }
            *lock = Some(AiDownload {
                component: id.as_str().to_owned(),
                total_bytes: component.size_bytes,
                ..Default::default()
            });
        }
        let service = self.clone();
        let base = PathBuf::from(&status.directory);
        tokio::spawn(async move {
            let outcome = service.fetch_component(&base, id).await;
            if let Err(e) = &outcome {
                tracing::warn!(target: "mbl::ai", component = id.as_str(), error = %e, "install failed");
            } else {
                tracing::info!(target: "mbl::ai", component = id.as_str(), "installed");
            }
            // Finished only after the engines know about it, so the page shows it in use.
            if outcome.is_ok() {
                service.apply().await;
            }
            if let Ok(mut lock) = service.download.lock()
                && let Some(d) = lock.as_mut()
            {
                d.finished = true;
                d.error = outcome.err().map(|e| {
                    e.to_string()
                        .trim_start_matches("validation: ")
                        .trim_start_matches("external service: ")
                        .to_owned()
                });
            }
        });
        Ok(())
    }

    async fn fetch_component(&self, base: &Path, id: AiComponentId) -> Result<()> {
        let (nuget, hf, gh) = self.sources().await;
        let tmp = base.join("downloads");
        tokio::fs::create_dir_all(&tmp).await.map_err(Error::internal)?;
        match id {
            AiComponentId::OnnxRuntime => {
                let runtime = ort_runtime().ok_or_else(|| Error::Validation("no build".into()))?;
                let package = if windows_x64() {
                    "microsoft.ml.onnxruntime.directml"
                } else {
                    "microsoft.ml.onnxruntime"
                };
                let url = format!("{nuget}/{package}/{ORT_VERSION}/{package}.{ORT_VERSION}.nupkg");
                let file = tmp.join("onnxruntime.nupkg");
                self.fetch(&url, &file).await?;
                let dir = Self::ort_dir(base);
                let lib = mbl_ai::onnx::library_name();
                let shared = lib.replace("onnxruntime", "onnxruntime_providers_shared");
                let wanted = [
                    format!("runtimes/{runtime}/native/{lib}"),
                    format!("runtimes/{runtime}/native/{shared}"),
                ];
                let (f, d) = (file.clone(), dir.clone());
                let n = tokio::task::spawn_blocking(move || {
                    let w: Vec<&str> = wanted.iter().map(String::as_str).collect();
                    unzip(&f, &d, &w)
                })
                .await
                .map_err(Error::internal)??;
                let _ = tokio::fs::remove_file(&file).await;
                if n == 0 || mbl_ai::onnx::library_in(&dir).is_none() {
                    return Err(Error::External("The package has no ONNX Runtime library".into()));
                }
                if windows_x64() {
                    // DirectML itself: Windows' own copy is often too old for ONNX Runtime.
                    let package = "microsoft.ai.directml";
                    let url = format!(
                        "{nuget}/{package}/{DIRECTML_VERSION}/{package}.{DIRECTML_VERSION}.nupkg"
                    );
                    let file = tmp.join("directml.nupkg");
                    self.fetch(&url, &file).await?;
                    let (f, d) = (file.clone(), dir.clone());
                    let n = tokio::task::spawn_blocking(move || {
                        unzip(&f, &d, &["bin/x64-win/DirectML.dll"])
                    })
                    .await
                    .map_err(Error::internal)??;
                    let _ = tokio::fs::remove_file(&file).await;
                    if n == 0 {
                        return Err(Error::External("The package has no DirectML.dll".into()));
                    }
                }
                Ok(())
            }
            AiComponentId::Yolo => {
                let url = format!("{hf}/{YOLO_REPO}/resolve/main/{YOLO_FILE}");
                let target = Self::models_dir(base).join(YOLO_FILE);
                self.fetch(&url, &target).await?;
                // An HTML error page instead of a model would fail later in ONNX Runtime.
                let head = tokio::fs::read(&target).await.map_err(Error::internal)?;
                if head.len() < 1024 || head.starts_with(b"<") {
                    let _ = tokio::fs::remove_file(&target).await;
                    return Err(Error::External("The download is not an ONNX model".into()));
                }
                Ok(())
            }
            AiComponentId::HtDemucs => {
                let dir = Self::models_dir(base).join(HTDEMUCS_DIR);
                for (file, size, sha) in HTDEMUCS_FILES {
                    let target = dir.join(file);
                    let url =
                        format!("{hf}/{HTDEMUCS_REPO}/resolve/{HTDEMUCS_REVISION}/onnx/{file}");
                    self.fetch(&url, &target).await?;
                    let t = target.clone();
                    let (len, digest) = tokio::task::spawn_blocking(move || sha256_file(&t))
                        .await
                        .map_err(Error::internal)??;
                    if len != size || digest != sha {
                        let _ = tokio::fs::remove_file(&target).await;
                        return Err(Error::External(format!(
                            "{file} is not the expected file (size or checksum differs)"
                        )));
                    }
                }
                Ok(())
            }
            AiComponentId::WhisperBase | AiComponentId::WhisperSmall => {
                let file = WHISPER_MODELS[usize::from(id == AiComponentId::WhisperSmall)].0;
                let url = format!("{hf}/ggerganov/whisper.cpp/resolve/main/{file}");
                self.fetch(&url, &Self::models_dir(base).join(file)).await
            }
            AiComponentId::WhisperCpp => {
                #[derive(Deserialize)]
                struct Release {
                    tag_name: String,
                    #[serde(default)]
                    draft: bool,
                    #[serde(default)]
                    assets: Vec<Asset>,
                }
                #[derive(Deserialize)]
                struct Asset {
                    name: String,
                    browser_download_url: String,
                }
                // whisper.cpp's version releases (v1.9.x) carry only the source; the Windows
                // builds come with its numbered builds (b5454…). Take the newest release that
                // has one.
                let releases: Vec<Release> = self
                    .http
                    .get(format!("{gh}/repos/ggml-org/whisper.cpp/releases?per_page=30"))
                    .header("Accept", "application/vnd.github+json")
                    .timeout(Duration::from_secs(20))
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(|e| {
                        Error::External(format!("GitHub did not answer: {}", e.without_url()))
                    })?
                    .json()
                    .await
                    .map_err(|_| Error::External("GitHub's answer could not be read".into()))?;
                let newest = releases.iter().find(|r| !r.draft).map(|r| r.tag_name.clone());
                let (release, (name, vulkan)) = releases
                    .into_iter()
                    .filter(|r| !r.draft)
                    .find_map(|r| {
                        let names: Vec<String> = r.assets.iter().map(|a| a.name.clone()).collect();
                        pick_whisper_asset(&names).map(|picked| (r, picked))
                    })
                    .ok_or_else(|| {
                        Error::External(format!(
                            "No recent whisper.cpp release has a Windows x64 build (newest: {})",
                            newest.as_deref().unwrap_or("none")
                        ))
                    })?;
                let url = release
                    .assets
                    .iter()
                    .find(|a| a.name == name)
                    .map(|a| a.browser_download_url.clone())
                    .unwrap_or_default();
                if !url.starts_with("https://") && !url.starts_with("http://127.0.0.1") {
                    return Err(Error::External("Unexpected download address".into()));
                }
                let file = tmp.join("whisper.zip");
                self.fetch(&url, &file).await?;
                let dir = Self::whisper_dir(base);
                let _ = tokio::fs::remove_dir_all(&dir).await;
                let (f, d) = (file.clone(), dir.clone());
                tokio::task::spawn_blocking(move || unzip(&f, &d, &[]))
                    .await
                    .map_err(Error::internal)??;
                let _ = tokio::fs::remove_file(&file).await;
                if mbl_ai::whisper_cpp::find_program(&dir).is_none_or(|p| !p.starts_with(&dir)) {
                    return Err(Error::External(format!("{name} has no whisper-cli in it")));
                }
                tokio::fs::write(
                    dir.join("variant.txt"),
                    format!(
                        "{}\n{} {name}\n",
                        if vulkan { "vulkan" } else { "cpu" },
                        release.tag_name
                    ),
                )
                .await
                .map_err(Error::internal)?;
                Ok(())
            }
        }
    }

    /// Download `url` to `target` through a `.part` file, recording progress.
    async fn fetch(&self, url: &str, target: &Path) -> Result<()> {
        if let Some(dir) = target.parent() {
            tokio::fs::create_dir_all(dir).await.map_err(Error::internal)?;
        }
        let mut part = target.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let mut resp = self.http.get(url).send().await.map_err(|e| {
            Error::External(format!("The download server did not answer: {}", e.without_url()))
        })?;
        if !resp.status().is_success() {
            return Err(Error::External(format!("The download server answered {}", resp.status())));
        }
        let total = resp.content_length();
        if let Ok(mut lock) = self.download.lock()
            && let Some(d) = lock.as_mut()
        {
            d.received_bytes = 0;
            d.total_bytes = total.or(d.total_bytes);
        }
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
            }
        }
        out.flush().await.map_err(Error::internal)?;
        drop(out);
        if total.is_some_and(|t| t != received) {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(Error::External("The download is incomplete".into()));
        }
        tokio::fs::rename(&part, target).await.map_err(Error::internal)?;
        Ok(())
    }

    /// Remove an installed component.
    pub async fn remove(&self, actor: &Actor, id: &str) -> Result<()> {
        actor.require_admin()?;
        let id = AiComponentId::parse(id)?;
        if self
            .download
            .lock()
            .ok()
            .and_then(|d| d.clone())
            .is_some_and(|d| d.component == id.as_str() && !d.finished)
        {
            return Err(Error::Conflict("this is downloading".into()));
        }
        let base = self.base_dir().await?;
        if !Self::installed(&base, id) {
            return Err(Error::NotFound);
        }
        match id {
            AiComponentId::OnnxRuntime => {
                // A loaded library stays in memory until MBL restarts (Windows keeps the file
                // locked meanwhile); the engine stops using it at once.
                mbl_ai::set_engines(mbl_ai::Engines::default());
                let _ = tokio::fs::remove_dir_all(Self::ort_dir(&base)).await;
            }
            AiComponentId::Yolo => {
                let _ = tokio::fs::remove_file(Self::models_dir(&base).join(YOLO_FILE)).await;
            }
            AiComponentId::WhisperCpp => {
                let _ = tokio::fs::remove_dir_all(Self::whisper_dir(&base)).await;
            }
            AiComponentId::WhisperBase | AiComponentId::WhisperSmall => {
                let file = WHISPER_MODELS[usize::from(id == AiComponentId::WhisperSmall)].0;
                let _ = tokio::fs::remove_file(Self::models_dir(&base).join(file)).await;
            }
            AiComponentId::HtDemucs => {
                let _ = tokio::fs::remove_dir_all(Self::models_dir(&base).join(HTDEMUCS_DIR)).await;
            }
        }
        self.apply().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_release_files() {
        let names = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            pick_whisper_asset(&names(&[
                "whisper-bin-Win32.zip",
                "whisper-bin-x64.zip",
                "whisper-blas-bin-x64.zip",
                "whisper-cublas-12.4.0-bin-x64.zip",
                "whisper-vulkan-bin-x64.zip",
                "whisper-v1.9.5-xcframework.zip",
            ])),
            Some(("whisper-vulkan-bin-x64.zip".into(), true))
        );
        assert_eq!(
            pick_whisper_asset(&names(&[
                "whisper-bin-Win32.zip",
                "whisper-cublas-12.4.0-bin-x64.zip",
                "whisper-bin-x64.zip",
            ])),
            Some(("whisper-bin-x64.zip".into(), false))
        );
        assert_eq!(pick_whisper_asset(&names(&["whisper-bin-win-cuda-arm64.zip"])), None);
        // A numbered build (b5454, October 2026): the plain x64 build, not CUDA.
        assert_eq!(
            pick_whisper_asset(&names(&[
                "whisper-b5454-xcframework.zip",
                "whisper-bin-ubuntu-x64.tar.gz",
                "whisper-bin-win-cpu-arm64.zip",
                "whisper-bin-win-cuda-11.8.0-x64.zip",
                "whisper-bin-win-cuda-12.4.0-x64.zip",
                "whisper-bin-Win32.zip",
                "whisper-bin-x64.zip",
                "whisper-blas-bin-x64.zip",
            ])),
            Some(("whisper-bin-x64.zip".into(), false))
        );
        // A version release carries only the source.
        assert_eq!(pick_whisper_asset(&[]), None);
        assert!(AiComponentId::parse("../x").is_err());
        assert_eq!(AiComponentId::parse("whisper-small").ok(), Some(AiComponentId::WhisperSmall));
        for id in AiComponentId::ALL {
            assert_eq!(AiComponentId::parse(id.as_str()).ok(), Some(id));
        }
    }

    #[test]
    fn unzip_takes_wanted_files_flat_and_skips_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("a.zip");
        {
            let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            for (name, body) in [
                ("runtimes/win-x64/native/onnxruntime.dll", "dll"),
                ("runtimes/linux-x64/native/libonnxruntime.so", "so"),
                ("Release/whisper-cli.exe", "exe"),
            ] {
                w.start_file(name, opts).unwrap();
                std::io::Write::write_all(&mut w, body.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        let flat = dir.path().join("flat");
        assert_eq!(
            unzip(&zip_path, &flat, &["runtimes/win-x64/native/onnxruntime.dll"]).unwrap(),
            1
        );
        assert_eq!(std::fs::read_to_string(flat.join("onnxruntime.dll")).unwrap(), "dll");
        let all = dir.path().join("all");
        assert_eq!(unzip(&zip_path, &all, &[]).unwrap(), 3);
        assert!(all.join("Release/whisper-cli.exe").is_file());
    }

    #[test]
    fn gpu_memory_prefers_nvidia_then_largest_adapter() {
        use mbl_hwaccel::{DxgiAdapter, NvidiaGpu};
        let mut fp = mbl_hwaccel::detect_fingerprint();
        fp.nvidia_gpus.clear();
        let adapter = |name: &str, vendor_id, gb: u64| DxgiAdapter {
            name: name.into(),
            vendor_id,
            device_id: 1,
            dedicated_video_memory_bytes: gb << 30,
        };
        fp.dxgi_adapters = vec![
            adapter("Microsoft Basic Render Driver", 0x1414, 64),
            adapter("Intel(R) UHD", 0x8086, 1),
            adapter("AMD Radeon RX 7800 XT", 0x1002, 16),
        ];
        assert_eq!(gpu_memory(&fp).map(|g| g.name), Some("AMD Radeon RX 7800 XT".into()));
        fp.nvidia_gpus = vec![NvidiaGpu {
            index: 0,
            name: "NVIDIA GeForce RTX 4060".into(),
            uuid: None,
            driver_version: None,
            memory_total_mib: Some(8188),
            max_enc_sessions: 8,
        }];
        assert_eq!(gpu_memory(&fp).map(|g| g.vram_bytes), Some(8188 << 20));
        fp.nvidia_gpus.clear();
        fp.dxgi_adapters.clear();
        assert_eq!(gpu_memory(&fp), None);
    }

    #[test]
    fn recommends_the_largest_model_that_fits() {
        let catalog = |vram: Option<u64>| {
            let mut models: Vec<VisionModel> = mbl_ai::ollama::VISION_CATALOG
                .iter()
                .map(|e| VisionModel {
                    name: e.name.into(),
                    title: e.title.into(),
                    description: String::new(),
                    download_bytes: e.download_bytes,
                    vram_bytes: e.vram_bytes,
                    fit: mbl_ai::ollama::vram_fit(e.vram_bytes, vram),
                    installed: false,
                    selected: false,
                    recommended: false,
                    loaded: None,
                })
                .collect();
            recommend(&mut models);
            models.into_iter().find(|m| m.recommended).map(|m| m.name)
        };
        // An RTX 4060 (8 GB): the 7–8B models only just fit, so the 4B ones are suggested.
        assert_eq!(catalog(Some(8188 << 20)).as_deref(), Some("gemma3:4b"));
        assert_eq!(catalog(Some(12 << 30)).as_deref(), Some("gemma3:12b"));
        assert_eq!(catalog(None).as_deref(), Some("qwen3-vl:4b-instruct"));
        assert_eq!(catalog(Some(2 << 30)), None);
    }
}
