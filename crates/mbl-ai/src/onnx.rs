//! Objects in a frame with YOLO through ONNX Runtime (plan W2).
//!
//! ONNX Runtime is loaded at run time from the library the Hardware page installs
//! (`onnxruntime.dll` with DirectML on Windows, `libonnxruntime.so` elsewhere), so MBL starts
//! and builds without it. On Windows the DirectML provider runs the model on any DirectX 12
//! card (NVIDIA, AMD, Intel, integrated graphics too); ONNX Runtime falls back to the processor
//! when DirectML is missing.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use image::DynamicImage;
use mbl_hailo::runtime::NpuFrameResult;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;

use crate::ObjectDetector;
use crate::yolo;

/// The ONNX Runtime library, loaded once per process.
static ENVIRONMENT: OnceLock<std::result::Result<Environment, String>> = OnceLock::new();

/// Load ONNX Runtime from `library`. A process can load it only once; later calls with another
/// path use the first one.
fn environment(library: &Path) -> std::result::Result<&'static Environment, String> {
    ENVIRONMENT
        .get_or_init(|| {
            let builder = ort::init_from(library).map_err(|e| e.to_string())?;
            builder.with_name("mbl").build().map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// YOLO (v8/v11, COCO) in ONNX Runtime.
pub struct YoloOnnx {
    session: Mutex<Session>,
    size: u32,
    label: String,
    gpu: bool,
}

impl std::fmt::Debug for YoloOnnx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("YoloOnnx").field("label", &self.label).finish_non_exhaustive()
    }
}

impl YoloOnnx {
    /// Open `model` with the ONNX Runtime in `library`. `directml` asks for the DirectML
    /// provider (Windows); without it, or if it fails, the processor runs the model.
    pub fn open(library: &Path, model: &Path, directml: bool) -> std::result::Result<Self, String> {
        let env = environment(library)?;
        let file = model.file_name().and_then(|n| n.to_str()).unwrap_or("yolo.onnx").to_owned();
        let mut builder = Session::builder(env).map_err(|e| e.to_string())?;
        let mut gpu = false;
        if directml {
            match builder.with_execution_providers([ort::ep::DirectML::default().build()]) {
                Ok(b) => {
                    builder = b;
                    gpu = true;
                }
                Err(e) => {
                    tracing::warn!(target: "mbl::ai", error = %e, "DirectML is not available; YOLO runs on the processor");
                    builder = e.recover();
                }
            }
        }
        let session = builder.commit_from_file(model).map_err(|e| e.to_string())?;
        // The input is `[1, 3, size, size]`; dynamic sizes count as 640.
        let size = session
            .inputs()
            .first()
            .and_then(|i| i.dtype().tensor_shape().map(|s| s.to_vec()))
            .and_then(|dims| dims.last().copied())
            .filter(|d| *d >= 32 && *d <= 2048)
            .map_or(640, |d| d as u32);
        let provider = if gpu { "directml" } else { "cpu" };
        Ok(Self {
            session: Mutex::new(session),
            size,
            label: format!("onnx-{provider}({file})"),
            gpu,
        })
    }
}

impl ObjectDetector for YoloOnnx {
    fn name(&self) -> String {
        self.label.clone()
    }

    fn uses_gpu(&self) -> bool {
        self.gpu
    }

    fn detect(&self, img: &DynamicImage) -> Option<NpuFrameResult> {
        let (input, letterbox) = yolo::preprocess(img, self.size);
        let size = self.size as usize;
        let tensor = Tensor::from_array(([1usize, 3, size, size], input)).ok()?;
        let mut session = self.session.lock().ok()?;
        let outputs = match session.run(ort::inputs![tensor]) {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!(target: "mbl::ai", error = %e, "YOLO failed");
                return None;
            }
        };
        let (shape, data) = outputs[0].try_extract_tensor::<f32>().ok()?;
        let shape: Vec<usize> = shape.iter().map(|d| (*d).max(0) as usize).collect();
        let detections = yolo::decode(data, &shape, &letterbox);
        Some(NpuFrameResult {
            backend_name: self.label.clone(),
            model_name: self.label.clone(),
            detections,
            dense_features: Vec::new(),
            chip_temp_c: None,
        })
    }
}

/// Where the Hardware page puts ONNX Runtime, per platform.
pub fn library_name() -> &'static str {
    if cfg!(windows) {
        "onnxruntime.dll"
    } else if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else {
        "libonnxruntime.so"
    }
}

/// The library file under `dir`, when present.
pub fn library_in(dir: &Path) -> Option<PathBuf> {
    let path = dir.join(library_name());
    path.is_file().then_some(path)
}

/// HTDemucs' network (`htdemucs_fwd.onnx` with its `.onnx.data` beside it) in ONNX Runtime.
pub struct HtDemucsOnnx {
    session: Mutex<Session>,
    label: String,
    gpu: bool,
}

impl std::fmt::Debug for HtDemucsOnnx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HtDemucsOnnx").field("label", &self.label).finish_non_exhaustive()
    }
}

impl HtDemucsOnnx {
    /// Open `model` with the ONNX Runtime in `library`. With `directml` the graphics card is
    /// tried first (Windows); when DirectML cannot run the network, or does not compute what the
    /// processor does, the processor runs it.
    pub fn open(library: &Path, model: &Path, directml: bool) -> std::result::Result<Self, String> {
        let env = environment(library)?;
        let file = model.file_name().and_then(|n| n.to_str()).unwrap_or("htdemucs.onnx").to_owned();
        let label = |provider: &str| format!("onnx-{provider}({file})");
        let session = Self::session(env, model, false)?;
        let processor = Self { session: Mutex::new(session), label: label("cpu"), gpu: false };
        if directml {
            let card = Self::session(env, model, true).and_then(|session| {
                let session = Mutex::new(session);
                let card = Self { session, label: label("directml"), gpu: true };
                card.agrees_with(&processor).map(|()| card)
            });
            match card {
                Ok(card) => return Ok(card),
                Err(e) => {
                    tracing::warn!(target: "mbl::ai", error = %e, "HTDemucs does not run with DirectML; voice separation runs on the processor");
                }
            }
        }
        Ok(processor)
    }

    /// Runs a made-up piece on both. A card can start the network, report no fault and still
    /// answer with noise.
    fn agrees_with(&self, other: &Self) -> std::result::Result<(), String> {
        use crate::stems::{StemModel, X_LEN, XT_LEN};
        let piece = |model: &Self| {
            let wave =
                |count: usize, step: f32| (0..count).map(|i| (i as f32 * step).sin()).collect();
            model.run(wave(X_LEN, 0.37), wave(XT_LEN, 0.013))
        };
        let (ours, theirs) = (piece(self)?, piece(other)?);
        if same(&ours.0, &theirs.0) && same(&ours.1, &theirs.1) {
            Ok(())
        } else {
            Err("the graphics card does not compute the same as the processor".to_owned())
        }
    }

    fn session(
        env: &'static Environment,
        model: &Path,
        directml: bool,
    ) -> std::result::Result<Session, String> {
        let mut builder = Session::builder(env).map_err(|e| e.to_string())?;
        if directml {
            // DirectML runs neither with memory patterns nor with parallel execution.
            builder = builder
                .with_memory_pattern(false)
                .map_err(|e| e.to_string())?
                .with_parallel_execution(false)
                .map_err(|e| e.to_string())?
                // Merged into one graph, DirectML 1.15.4 answers with values a million times off.
                .with_config_entry("ep.dml.disable_graph_fusion", "1")
                .map_err(|e| e.to_string())?
                .with_execution_providers([ort::ep::DirectML::default().build()])
                .map_err(|e| e.to_string())?;
        }
        let session = if directml {
            let bytes = std::fs::read(model).map_err(|e| e.to_string())?;
            let bytes = crate::onnx_edit::without_zero_padding(&bytes)
                .ok_or("the model file cannot be read")?;
            // The weights are in a file beside the model.
            let folder = model.parent().and_then(Path::to_str).ok_or("the model has no folder")?;
            builder
                .with_config_entry("session.model_external_initializers_file_folder_path", folder)
                .map_err(|e| e.to_string())?
                .commit_from_memory(&bytes)
        } else {
            builder.commit_from_file(model)
        };
        let session = session.map_err(|e| e.to_string())?;
        let names: Vec<String> = session.inputs().iter().map(|i| i.name().to_owned()).collect();
        if !(names.iter().any(|n| n == "x") && names.iter().any(|n| n == "xt")) {
            return Err(format!("the model is not HTDemucs' network (inputs {names:?})"));
        }
        Ok(session)
    }
}

/// Whether two answers are the same but for rounding: the difference is 40 dB below them.
fn same(ours: &[f32], theirs: &[f32]) -> bool {
    let power =
        |values: &mut dyn Iterator<Item = f32>| values.map(|v| f64::from(v).powi(2)).sum::<f64>();
    let off = power(&mut ours.iter().zip(theirs).map(|(a, b)| a - b));
    ours.len() == theirs.len() && off <= power(&mut theirs.iter().copied()) * 1e-4
}

impl crate::stems::StemModel for HtDemucsOnnx {
    fn name(&self) -> String {
        self.label.clone()
    }

    fn uses_gpu(&self) -> bool {
        self.gpu
    }

    fn run(&self, x: Vec<f32>, xt: Vec<f32>) -> std::result::Result<(Vec<f32>, Vec<f32>), String> {
        use crate::stems::{X_SHAPE, XT_SHAPE};
        let x = Tensor::from_array((X_SHAPE, x)).map_err(|e| e.to_string())?;
        let xt = Tensor::from_array((XT_SHAPE, xt)).map_err(|e| e.to_string())?;
        let mut session = self.session.lock().map_err(|_| "the model is poisoned".to_owned())?;
        let outputs = session.run(ort::inputs!["x" => x, "xt" => xt]).map_err(|e| e.to_string())?;
        let take = |name: &str, index: usize| -> std::result::Result<Vec<f32>, String> {
            let value = outputs.get(name).unwrap_or(&outputs[index]);
            let (_, data) = value.try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
            Ok(data.to_vec())
        };
        Ok((take("x_out", 0)?, take("xt_out", 1)?))
    }
}

/// Spleeter's two networks (`vocals.fp16.onnx`, `accompaniment.fp16.onnx`) in ONNX Runtime, on
/// the processor.
pub struct SpleeterOnnx {
    voice: Mutex<Session>,
    backing: Mutex<Session>,
}

impl std::fmt::Debug for SpleeterOnnx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpleeterOnnx").finish_non_exhaustive()
    }
}

impl SpleeterOnnx {
    /// Open both networks with the ONNX Runtime in `library`, using `threads` of the processor.
    pub fn open(
        library: &Path,
        voice: &Path,
        backing: &Path,
        threads: usize,
    ) -> std::result::Result<Self, String> {
        let env = environment(library)?;
        let session = |model: &Path| {
            Session::builder(env)
                .map_err(|e| e.to_string())?
                .with_intra_threads(threads)
                .map_err(|e| e.to_string())?
                .commit_from_file(model)
                .map_err(|e| e.to_string())
        };
        Ok(Self { voice: Mutex::new(session(voice)?), backing: Mutex::new(session(backing)?) })
    }
}

impl crate::spleeter::MaskModel for SpleeterOnnx {
    fn name(&self) -> String {
        "onnx-cpu(spleeter)".into()
    }

    fn run(&self, sizes: Vec<f32>) -> std::result::Result<(Vec<f32>, Vec<f32>), String> {
        let sizes =
            Tensor::from_array((crate::spleeter::SHAPE, sizes)).map_err(|e| e.to_string())?;
        let part = |session: &Mutex<Session>| {
            let mut session = session.lock().map_err(|_| "the model is poisoned".to_owned())?;
            let outputs = session.run(ort::inputs![&sizes]).map_err(|e| e.to_string())?;
            let (_, data) = outputs[0].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
            Ok::<_, String>(data.to_vec())
        };
        Ok((part(&self.voice)?, part(&self.backing)?))
    }
}
