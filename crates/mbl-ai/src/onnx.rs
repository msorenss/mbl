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
