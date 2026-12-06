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
/// Tests point the downloads at a fake server: `{base}/nuget/…`, `{base}/hf/…`, `{base}/gh/…`.
const SOURCE_OVERRIDE: &str = "ai_download_base";

const NUGET: &str = "https://api.nuget.org/v3-flatcontainer";
const HUGGING_FACE: &str = "https://huggingface.co";
const GITHUB_API: &str = "https://api.github.com";
const ORT_VERSION: &str = "1.24.4";
const DIRECTML_VERSION: &str = "1.15.4";
/// Ultralytics' YOLO11s exported to ONNX at 640 px (AGPL-3.0, like MBL).
const YOLO_REPO: &str = "giangndm/yolo11-onnx";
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
}

impl AiComponentId {
    const ALL: [Self; 5] =
        [Self::OnnxRuntime, Self::Yolo, Self::WhisperCpp, Self::WhisperBase, Self::WhisperSmall];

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

#[derive(Clone)]
pub struct AiEngineService {
    db: Db,
    http: reqwest::Client,
    download: Arc<Mutex<Option<AiDownload>>>,
    last_error: Arc<Mutex<Option<String>>>,
    /// One `apply` at a time.
    applying: Arc<tokio::sync::Mutex<()>>,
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
            let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
        }
        count += 1;
    }
    Ok(count)
}

impl AiEngineService {
    pub fn new(db: Db) -> Self {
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
        }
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
                        .trim_start_matches("external: ")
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
            AiComponentId::WhisperBase | AiComponentId::WhisperSmall => {
                let file = WHISPER_MODELS[usize::from(id == AiComponentId::WhisperSmall)].0;
                let url = format!("{hf}/ggerganov/whisper.cpp/resolve/main/{file}");
                self.fetch(&url, &Self::models_dir(base).join(file)).await
            }
            AiComponentId::WhisperCpp => {
                #[derive(Deserialize)]
                struct Release {
                    tag_name: String,
                    assets: Vec<Asset>,
                }
                #[derive(Deserialize)]
                struct Asset {
                    name: String,
                    browser_download_url: String,
                }
                let release: Release = self
                    .http
                    .get(format!("{gh}/repos/ggml-org/whisper.cpp/releases/latest"))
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
                let names: Vec<String> = release.assets.iter().map(|a| a.name.clone()).collect();
                let (name, vulkan) = pick_whisper_asset(&names).ok_or_else(|| {
                    Error::External(format!(
                        "whisper.cpp {} has no Windows x64 build",
                        release.tag_name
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
}
