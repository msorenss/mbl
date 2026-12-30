//! YOLO through a real ONNX Runtime. Runs when `MBL_ORT_LIB` names the library
//! (`libonnxruntime.so` / `onnxruntime.dll`, e.g. from the `Microsoft.ML.OnnxRuntime` NuGet
//! package); skipped otherwise, since CI does not download it.
//!
//! The model is a 1.6 KB stand-in with YOLO's input and output shape (`[1,3,64,64]` →
//! `[1,84,64]`) that finds one person in the middle of any frame.

#![cfg(feature = "onnx")]

use mbl_ai::ObjectDetector;

#[test]
fn a_yolo_shaped_model_runs_in_onnx_runtime() {
    let Some(lib) = std::env::var_os("MBL_ORT_LIB") else {
        eprintln!("MBL_ORT_LIB not set; skipped");
        return;
    };
    let model =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny-yolo.onnx");
    // DirectML is asked for; off Windows ONNX Runtime falls back to the processor.
    let yolo = mbl_ai::onnx::YoloOnnx::open(std::path::Path::new(&lib), &model, cfg!(windows))
        .expect("model opens");
    let frame = image::DynamicImage::new_rgb8(1280, 720);
    let result = yolo.detect(&frame).expect("inference ran");
    assert_eq!(mbl_hailo::count_labels(&result.detections), vec!["person"]);
    let b = result.detections[0].bbox;
    // Box 16×16 around (32,32) in a 64 px square holding a 16:9 frame.
    assert!((b[1] - 0.375).abs() < 0.01 && (b[3] - 0.625).abs() < 0.01, "{b:?}");
    assert!(yolo.name().starts_with("onnx-"), "{}", yolo.name());
    // Every frame analysis picks it up through mbl-hailo when the NPU has nothing.
    mbl_ai::set_engines(mbl_ai::Engines {
        detector: Some(std::sync::Arc::new(yolo)),
        ..Default::default()
    });
    let analysis = mbl_hailo::HailoEngine::default().analyze_image(&frame, None);
    if !std::path::Path::new("/dev/hailo0").exists() {
        assert!(analysis.backend.starts_with("onnx-"), "{}", analysis.backend);
        assert_eq!(analysis.objects, vec!["person"]);
    }
}

/// The real network, when `MBL_HTDEMUCS` names it (170 MB): on Windows with a graphics card it
/// must run there.
#[test]
fn htdemucs_runs_on_the_graphics_card() {
    let (Some(lib), Some(model)) =
        (std::env::var_os("MBL_ORT_LIB"), std::env::var_os("MBL_HTDEMUCS"))
    else {
        eprintln!("MBL_ORT_LIB or MBL_HTDEMUCS not set; skipped");
        return;
    };
    let opened = mbl_ai::onnx::HtDemucsOnnx::open(lib.as_ref(), model.as_ref(), cfg!(windows))
        .expect("model opens");
    use mbl_ai::stems::StemModel;
    assert_eq!(opened.uses_gpu(), cfg!(windows), "{}", opened.name());
}
