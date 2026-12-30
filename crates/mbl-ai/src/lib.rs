//! AI engines for servers without a Hailo NPU (Windows plan W0–W3).
//!
//! MBL has three AI jobs next to the language-model assistant: a sentence about the scene on
//! screen, the objects in a frame and speech to text. On a Raspberry Pi with a Hailo-10H the NPU
//! does all three. Elsewhere, usually a Windows PC with a graphics card, other engines do them:
//!
//! | Job | NPU | Without the NPU |
//! |---|---|---|
//! | Scene sentence | Qwen2/3-VL on the Hailo-10H | A vision model in Ollama ([`ollama`]) |
//! | Objects | YOLO `.hef` on the Hailo | YOLO through ONNX Runtime with DirectML ([`onnx`]) |
//! | Speech to text | Whisper on the Hailo-10H | whisper.cpp ([`whisper_cpp`]) |
//!
//! This crate is the engine layer: one interface per job ([`SceneDescriber`], [`ObjectDetector`],
//! [`SpeechRecognizer`]), the Hailo engines behind them, and [`Engines`], which picks the engine
//! for each job. The NPU always comes first when MBL may use it and has the model, so nothing
//! changes on a Pi. The service layer configures the other engines from the Hardware page.
//!
//! The graphics card is shared with NVENC transcoding: when the transcoder reports that it is
//! at full capacity ([`set_gpu_busy_probe`]), the engines that run on the card skip their work,
//! as the NPU gives way to Frigate.

pub mod scene;
pub use scene::{
    DEFAULT_SCENE_PROMPT, SceneContext, SceneSettings, scene_prompt, scene_settings,
    set_scene_settings, strip_filler,
};
pub mod ollama;
#[cfg(feature = "onnx")]
pub mod onnx;
#[cfg(feature = "onnx")]
mod onnx_edit;
pub mod spleeter;
pub mod stems;
pub mod whisper_cpp;
pub mod yolo;

use std::path::Path;
use std::sync::{Arc, RwLock};

use image::DynamicImage;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// One of MBL's AI jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AiJob {
    /// A sentence about what is on screen.
    SceneDescription,
    /// Objects and people in a frame.
    Objects,
    /// Speech to text.
    Speech,
    /// The singer apart from the backing (karaoke).
    VoiceSeparation,
}

/// Turns a frame into a sentence.
#[async_trait::async_trait]
pub trait SceneDescriber: Send + Sync {
    /// Label for the log and the Hardware page, e.g. `ollama(qwen2.5vl:7b)`.
    fn name(&self) -> String;
    /// Whether this engine runs on the graphics card (and gives way to transcoding).
    fn uses_gpu(&self) -> bool;
    /// A sentence about the JPEG frame, or `None` when the engine could not answer.
    async fn describe(&self, jpeg: &[u8], prompt: &str, max_tokens: u32) -> Option<String>;
}

/// Finds objects in a frame. Blocking: call it from a blocking task.
pub trait ObjectDetector: Send + Sync {
    fn name(&self) -> String;
    fn uses_gpu(&self) -> bool;
    fn detect(&self, img: &DynamicImage) -> Option<mbl_hailo::runtime::NpuFrameResult>;
}

/// Speech to text.
#[async_trait::async_trait]
pub trait SpeechRecognizer: Send + Sync {
    fn name(&self) -> String;
    fn uses_gpu(&self) -> bool;
    /// 16 kHz mono samples to text; `language` is a two-letter code or `None` for automatic.
    async fn transcribe(&self, pcm_16k: &[f32], language: Option<&str>) -> Option<String>;
}

// ---------------------------------------------------------------------------------------------
// Hailo behind the interfaces

/// The Hailo-10H vision-language model.
#[derive(Debug, Default)]
pub struct HailoDescriber;

#[async_trait::async_trait]
impl SceneDescriber for HailoDescriber {
    fn name(&self) -> String {
        "hailo-vlm".to_owned()
    }
    fn uses_gpu(&self) -> bool {
        false
    }
    async fn describe(&self, jpeg: &[u8], prompt: &str, max_tokens: u32) -> Option<String> {
        let (jpeg, prompt) = (jpeg.to_vec(), prompt.to_owned());
        tokio::task::spawn_blocking(move || {
            let image = image::load_from_memory(&jpeg).ok()?;
            hailo().describe_image_vlm(&image, &prompt, max_tokens).map(|(text, _)| text)
        })
        .await
        .ok()
        .flatten()
    }
}

/// Whisper on the Hailo-10H.
#[derive(Debug, Default)]
pub struct HailoRecognizer;

#[async_trait::async_trait]
impl SpeechRecognizer for HailoRecognizer {
    fn name(&self) -> String {
        hailo_whisper_model()
            .and_then(|m| m.file_name().and_then(|n| n.to_str()).map(str::to_owned))
            .unwrap_or_else(|| "Whisper".to_owned())
    }
    fn uses_gpu(&self) -> bool {
        false
    }
    async fn transcribe(&self, pcm_16k: &[f32], language: Option<&str>) -> Option<String> {
        let (pcm, language) = (pcm_16k.to_vec(), language.map(str::to_owned));
        let (segments, _) = tokio::task::spawn_blocking(move || {
            hailo().transcribe_audio(&pcm, language.as_deref(), false)
        })
        .await
        .ok()
        .flatten()?;
        Some(
            segments
                .iter()
                .map(|s| s.text.trim())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
        )
    }
}

/// The NPU engine, opened once (it shares the device with other programs such as Frigate).
pub fn hailo() -> &'static mbl_hailo::HailoEngine {
    static ENGINE: std::sync::OnceLock<mbl_hailo::HailoEngine> = std::sync::OnceLock::new();
    ENGINE.get_or_init(mbl_hailo::HailoEngine::default)
}

fn npu_profile() -> mbl_hwaccel::NpuProfile {
    mbl_hwaccel::detect_fingerprint_from_root(Path::new("/"), std::env::consts::ARCH, None)
        .npu_profile
}

/// The installed Hailo vision-language model, if any.
pub fn hailo_vlm_model() -> Option<std::path::PathBuf> {
    mbl_hwaccel::hailo::discover_vlm_hef_model(Path::new("/"), npu_profile())
}

/// The installed Hailo Whisper model, if any.
pub fn hailo_whisper_model() -> Option<std::path::PathBuf> {
    mbl_hwaccel::hailo::discover_whisper_hef_model(Path::new("/"), npu_profile())
}

// ---------------------------------------------------------------------------------------------
// Choosing the engine per job

/// The engines configured besides the NPU (set by the service from the Hardware page).
#[derive(Clone, Default)]
pub struct Engines {
    pub describer: Option<Arc<dyn SceneDescriber>>,
    pub detector: Option<Arc<dyn ObjectDetector>>,
    pub recognizer: Option<Arc<dyn SpeechRecognizer>>,
}

impl std::fmt::Debug for Engines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engines")
            .field("describer", &self.describer.as_ref().map(|e| e.name()))
            .field("detector", &self.detector.as_ref().map(|e| e.name()))
            .field("recognizer", &self.recognizer.as_ref().map(|e| e.name()))
            .finish()
    }
}

static ENGINES: RwLock<Option<Engines>> = RwLock::new(None);

type BusyProbe = Arc<dyn Fn() -> bool + Send + Sync>;
static GPU_BUSY: RwLock<Option<BusyProbe>> = RwLock::new(None);

/// Install the engines used where the NPU cannot do a job. The object detector is also handed
/// to `mbl-hailo`, so every frame analysis (companion, scene search) uses it.
pub fn set_engines(engines: Engines) {
    let detector = engines
        .detector
        .clone()
        .map(|d| Arc::new(DetectorBridge(d)) as Arc<dyn mbl_hailo::FrameDetector>);
    mbl_hailo::set_fallback_detector(detector);
    tracing::info!(target: "mbl::ai", ?engines, "AI engines configured");
    if let Ok(mut slot) = ENGINES.write() {
        *slot = Some(engines);
    }
}

fn configured() -> Engines {
    ENGINES.read().ok().and_then(|e| e.clone()).unwrap_or_default()
}

/// Tell the engines how to see that the transcoder needs the whole graphics card.
pub fn set_gpu_busy_probe(probe: impl Fn() -> bool + Send + Sync + 'static) {
    if let Ok(mut slot) = GPU_BUSY.write() {
        *slot = Some(Arc::new(probe));
    }
}

/// True while transcoding uses the graphics card at full capacity.
pub fn gpu_busy() -> bool {
    GPU_BUSY.read().ok().and_then(|p| p.clone()).is_some_and(|probe| probe())
}

/// Hands detections to `mbl-hailo`, unless transcoding needs the card.
struct DetectorBridge(Arc<dyn ObjectDetector>);

impl mbl_hailo::FrameDetector for DetectorBridge {
    fn detect(&self, img: &DynamicImage) -> Option<mbl_hailo::runtime::NpuFrameResult> {
        if self.0.uses_gpu() && gpu_busy() {
            return None;
        }
        self.0.detect(img)
    }
}

/// Which engine does a job now, for the Hardware page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EngineInUse {
    pub job: AiJob,
    /// `hailo-vlm`, `ollama(qwen2.5vl:7b)`, `onnx-directml(yolo11s_640.onnx)`, … or none.
    pub engine: Option<String>,
    /// True when it is the Hailo NPU.
    pub npu: bool,
    /// The engine runs on the graphics card and is paused while transcoding needs all of it.
    pub paused_for_transcoding: bool,
}

/// The engine for scene sentences: the NPU when it has a vision model, otherwise the configured
/// one (Ollama). `None` while a GPU engine must give way to transcoding.
pub fn describer() -> Option<Arc<dyn SceneDescriber>> {
    if mbl_hailo::npu_enabled() && hailo_vlm_model().is_some() {
        return Some(Arc::new(HailoDescriber));
    }
    configured().describer.filter(|d| !(d.uses_gpu() && gpu_busy()))
}

/// The engine for speech to text: Whisper on the NPU when installed, otherwise whisper.cpp.
pub fn recognizer() -> Option<Arc<dyn SpeechRecognizer>> {
    if mbl_hailo::npu_enabled() && hailo_whisper_model().is_some() {
        return Some(Arc::new(HailoRecognizer));
    }
    configured().recognizer
}

/// What does each job right now. Speech is never paused: someone is waiting for the answer.
pub fn engines_in_use() -> Vec<EngineInUse> {
    let npu = mbl_hailo::npu_enabled();
    let engines = configured();
    let busy = gpu_busy();
    let hailo_detects = npu && hailo().active_backend_name() != "cpu-heuristic";
    let mut out = Vec::new();
    out.push(if npu && hailo_vlm_model().is_some() {
        EngineInUse {
            job: AiJob::SceneDescription,
            engine: Some("hailo-vlm".into()),
            npu: true,
            paused_for_transcoding: false,
        }
    } else {
        EngineInUse {
            job: AiJob::SceneDescription,
            engine: engines.describer.as_ref().map(|d| d.name()),
            npu: false,
            paused_for_transcoding: engines.describer.as_ref().is_some_and(|d| d.uses_gpu())
                && busy,
        }
    });
    out.push(if hailo_detects {
        EngineInUse {
            job: AiJob::Objects,
            engine: Some(hailo().active_backend_name()),
            npu: true,
            paused_for_transcoding: false,
        }
    } else {
        EngineInUse {
            job: AiJob::Objects,
            engine: engines.detector.as_ref().map(|d| d.name()),
            npu: false,
            paused_for_transcoding: engines.detector.as_ref().is_some_and(|d| d.uses_gpu()) && busy,
        }
    });
    out.push(if npu && hailo_whisper_model().is_some() {
        EngineInUse {
            job: AiJob::Speech,
            engine: Some(HailoRecognizer.name()),
            npu: true,
            paused_for_transcoding: false,
        }
    } else {
        EngineInUse {
            job: AiJob::Speech,
            engine: engines.recognizer.as_ref().map(|r| r.name()),
            npu: false,
            paused_for_transcoding: false,
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(bool);

    #[async_trait::async_trait]
    impl SceneDescriber for Fake {
        fn name(&self) -> String {
            "fake".into()
        }
        fn uses_gpu(&self) -> bool {
            self.0
        }
        async fn describe(&self, _: &[u8], _: &str, _: u32) -> Option<String> {
            Some("A man.".into())
        }
    }

    #[test]
    fn gpu_engines_give_way_to_transcoding() {
        // Without a Hailo board in the test machine, the configured engine is used.
        set_engines(Engines { describer: Some(Arc::new(Fake(true))), ..Default::default() });
        let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let probe = busy.clone();
        set_gpu_busy_probe(move || probe.load(std::sync::atomic::Ordering::Relaxed));
        if hailo_vlm_model().is_none() {
            assert_eq!(describer().map(|d| d.name()).as_deref(), Some("fake"));
            busy.store(true, std::sync::atomic::Ordering::Relaxed);
            assert!(describer().is_none());
            let scene = &engines_in_use()[0];
            assert!(scene.paused_for_transcoding);
            // A CPU engine keeps going.
            set_engines(Engines { describer: Some(Arc::new(Fake(false))), ..Default::default() });
            assert!(describer().is_some());
        }
        set_engines(Engines::default());
        set_gpu_busy_probe(|| false);
    }
}
