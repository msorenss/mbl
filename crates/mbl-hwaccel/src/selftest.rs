//! Functional hardware self-test (M4.3), fallback chains with TTL bad-backend tracking (M4.9),
//! and live transcode capacity modeling (M4.11).

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, RwLock};
use std::time::Instant;

use mbl_core::time::now_ms;
use mbl_platform::PlatformProfile;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::ffmpeg::FfmpegProbeCaps;
use crate::fingerprint::HardwareFingerprint;

/// Default TTL (10 minutes) for a `(backend, codec)` marked bad after an early FFmpeg failure (M4.9).
pub const DEFAULT_BAD_BACKEND_TTL_MS: i64 = 10 * 60 * 1_000;

/// Minimum FPS required per concurrent 1080p stream when deriving `max_sessions` from self-test FPS (M4.11).
pub const FPS_PER_STREAM_BUDGET: f64 = 30.0;

/// One row in `hw_capabilities` recording the result of a functional decode/encode self-test (M4.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HwCapEntry {
    pub backend: String,
    pub codec: String,
    pub operation: String,
    pub ok: bool,
    pub fps: Option<f64>,
    pub error: Option<String>,
    /// The hardware is not in this computer, so there is nothing wrong to look into.
    #[serde(default)]
    pub absent: bool,
    pub ffmpeg_hash: String,
    pub driver_fingerprint: String,
    pub tested_at: i64,
}

const NO_INTEL_GPU: &str = "No Intel graphics in this computer";

/// Whether a failed test says that the hardware, or its driver, is not there at all.
pub fn hardware_absent(error: Option<&str>) -> bool {
    const SIGNS: [&str; 5] = [
        NO_INTEL_GPU,
        "Failed to find d3d11va adapter by vendor id",
        "Cannot load nvcuda.dll",
        "Cannot load libcuda.so.1",
        "amfrt64.dll failed to open",
    ];
    error.is_some_and(|error| SIGNS.iter().any(|sign| error.contains(sign)))
}

/// Record of a runtime transcode backend failure tracked with a TTL (M4.9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BadBackendFailure {
    pub backend: String,
    pub codec: String,
    pub reason: String,
    pub failed_at: i64,
    pub expires_at: i64,
}

/// Thread-safe tracker that marks `(backend, codec)` pairs bad with a TTL when FFmpeg exits
/// non-zero within 5 seconds (M4.9).
#[derive(Debug, Clone)]
pub struct BadBackendTracker {
    ttl_ms: i64,
    entries: Arc<RwLock<HashMap<(String, String), BadBackendFailure>>>,
}

impl Default for BadBackendTracker {
    fn default() -> Self {
        Self::new(DEFAULT_BAD_BACKEND_TTL_MS)
    }
}

impl BadBackendTracker {
    pub fn new(ttl_ms: i64) -> Self {
        Self { ttl_ms: ttl_ms.max(1_000), entries: Arc::new(RwLock::new(HashMap::new())) }
    }

    /// Record a failure for `(backend, codec)` at the current timestamp.
    pub fn mark_bad(&self, backend: &str, codec: &str, reason: impl Into<String>) {
        self.mark_bad_at(backend, codec, reason, now_ms());
    }

    pub fn mark_bad_at(&self, backend: &str, codec: &str, reason: impl Into<String>, now: i64) {
        let key = (backend.to_owned(), codec.to_ascii_lowercase());
        let failure = BadBackendFailure {
            backend: backend.to_owned(),
            codec: codec.to_ascii_lowercase(),
            reason: reason.into(),
            failed_at: now,
            expires_at: now.saturating_add(self.ttl_ms),
        };
        if let Ok(mut map) = self.entries.write() {
            map.insert(key, failure);
        }
    }

    /// Check whether `(backend, codec)` is currently marked bad (not yet expired).
    pub fn is_bad(&self, backend: &str, codec: &str) -> bool {
        self.is_bad_at(backend, codec, now_ms())
    }

    pub fn is_bad_at(&self, backend: &str, codec: &str, now: i64) -> bool {
        let key = (backend.to_owned(), codec.to_ascii_lowercase());
        let Ok(map) = self.entries.read() else {
            return false;
        };
        map.get(&key).is_some_and(|f| f.expires_at > now)
    }

    /// List all non-expired backend failures.
    pub fn recent_failures(&self) -> Vec<BadBackendFailure> {
        let now = now_ms();
        let Ok(mut map) = self.entries.write() else {
            return Vec::new();
        };
        map.retain(|_, v| v.expires_at > now);
        let mut list: Vec<BadBackendFailure> = map.values().cloned().collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.failed_at));
        list
    }

    pub fn clear(&self) {
        if let Ok(mut map) = self.entries.write() {
            map.clear();
        }
    }
}

/// Live transcode capacity summary derived from hardware profile, self-test FPS, and active sessions (M4.11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TranscodeCapacity {
    pub preferred_backend: String,
    pub fallback_backends: Vec<String>,
    pub encode_codecs: Vec<String>,
    pub can_tonemap: bool,
    pub supports_abr_ladder: bool,
    pub max_video_sessions: usize,
    pub active_video_sessions: usize,
    pub available_video_sessions: usize,
    pub can_transcode_video: bool,
}

/// Candidate hardware/software backends in priority order for a given [`PlatformProfile`] and [`FfmpegProbeCaps`].
pub fn candidate_backends_for_profile(
    profile: PlatformProfile,
    probe: &FfmpegProbeCaps,
) -> Vec<String> {
    let mut out = Vec::new();
    let has_vaapi = !cfg!(windows) && probe.has_encoder("h264_vaapi");
    match profile {
        PlatformProfile::X86Nvidia => {
            if probe.has_encoder("h264_nvenc") {
                out.push("nvenc".to_owned());
            }
            if has_vaapi {
                out.push("vaapi".to_owned());
            }
            if probe.has_encoder("h264_qsv") {
                out.push("qsv".to_owned());
            }
        }
        PlatformProfile::X86Intel => {
            if probe.has_encoder("h264_qsv") {
                out.push("qsv".to_owned());
            }
            if has_vaapi {
                out.push("vaapi".to_owned());
            }
        }
        PlatformProfile::X86Amd => {
            if probe.has_encoder("h264_amf") {
                out.push("d3d11Amf".to_owned());
            }
            if has_vaapi {
                out.push("vaapi".to_owned());
            }
        }
        PlatformProfile::Pi4 => {
            if probe.has_encoder("h264_v4l2m2m") {
                out.push("v4l2m2m".to_owned());
            }
        }
        PlatformProfile::Pi5 => {
            // M4.7: Pi 5 uses HEVC -hwaccel drm decode with software encode; never hardware H.264 encode.
            if probe.has_hwaccel("drm") {
                out.push("piDrmDecode".to_owned());
            }
        }
        PlatformProfile::GenericArm | PlatformProfile::Generic => {
            if probe.has_encoder("h264_nvenc") {
                out.push("nvenc".to_owned());
            }
            if probe.has_encoder("h264_qsv") {
                out.push("qsv".to_owned());
            }
            if has_vaapi {
                out.push("vaapi".to_owned());
            }
            if probe.has_encoder("h264_amf") {
                out.push("d3d11Amf".to_owned());
            }
        }
    }
    out.push("software".to_owned());
    out
}

/// Whether QSV can work here: an Intel adapter was found, or nothing was enumerated at all
/// (then we cannot tell and keep testing it).
fn may_have_intel_gpu(fp: &HardwareFingerprint) -> bool {
    const INTEL: u32 = 0x8086;
    if fp.dxgi_adapters.is_empty() && fp.drm_devices.is_empty() {
        return true;
    }
    fp.dxgi_adapters.iter().any(|a| a.vendor_id == INTEL)
        || fp.drm_devices.iter().any(|d| {
            d.vendor_id.as_deref().is_some_and(|v| {
                u32::from_str_radix(v.trim().trim_start_matches("0x"), 16) == Ok(INTEL)
            })
        })
}

/// Compute the ordered fallback chain of backends for `codec` (M4.9), filtering out backends
/// that failed self-test or are currently marked bad in [`BadBackendTracker`].
pub fn fallback_chain(
    profile: PlatformProfile,
    probe: &FfmpegProbeCaps,
    results: &[HwCapEntry],
    tracker: &BadBackendTracker,
    codec: &str,
) -> Vec<String> {
    let candidates = candidate_backends_for_profile(profile, probe);
    let mut chain = Vec::new();

    for backend in candidates {
        // Never use v4l2m2m on Pi 5 (M4.7).
        if profile == PlatformProfile::Pi5 && backend == "v4l2m2m" {
            continue;
        }
        if tracker.is_bad(&backend, codec) {
            continue;
        }
        // Check if self-test explicitly recorded a failure for this backend + codec
        let explicit_fail = results.iter().any(|r| {
            r.backend == backend
                && r.operation == "encode"
                && r.codec.eq_ignore_ascii_case(codec)
                && !r.ok
        });
        if explicit_fail && backend != "software" {
            continue;
        }
        // Ensure backend actually supports the requested codec (or is software h264 fallback)
        let supported = probe.supported_encode_codecs_for_backend(&backend);
        if supported.iter().any(|c| c.eq_ignore_ascii_case(codec)) || backend == "software" {
            chain.push(backend);
        }
    }

    if chain.is_empty() {
        chain.push("software".to_owned());
    }
    chain
}

/// Compute [`TranscodeCapacity`] from hardware fingerprint, FFmpeg probe, self-test FPS rows,
/// bad-backend tracker, and active session count (M4.11).
pub fn compute_capacity(
    fp: &HardwareFingerprint,
    probe: &FfmpegProbeCaps,
    results: &[HwCapEntry],
    tracker: &BadBackendTracker,
    active_video_sessions: usize,
) -> TranscodeCapacity {
    let chain = fallback_chain(fp.profile, probe, results, tracker, "h264");
    let preferred_backend = chain.first().cloned().unwrap_or_else(|| "software".to_owned());
    let fallback_backends = chain.into_iter().skip(1).collect::<Vec<_>>();

    let mut encode_codecs = probe.supported_encode_codecs_for_backend(&preferred_backend);
    // Filter out codecs that failed self-test on the preferred backend
    encode_codecs.retain(|codec| {
        !tracker.is_bad(&preferred_backend, codec)
            && !results.iter().any(|r| {
                r.backend == preferred_backend
                    && r.operation == "encode"
                    && r.codec.eq_ignore_ascii_case(codec)
                    && !r.ok
            })
    });
    if encode_codecs.is_empty() {
        encode_codecs.push("h264".to_owned());
    }

    let can_tonemap = probe.can_tonemap_on_backend(&preferred_backend, fp.profile);
    let supports_abr_ladder = !fp.profile.is_pi_or_arm()
        && (matches!(preferred_backend.as_str(), "vaapi" | "qsv" | "nvenc" | "d3d11Amf")
            || (preferred_backend == "software" && fp.arch == "x86_64" && fp.cpu_cores >= 4));

    let max_video_sessions = estimate_max_sessions(fp, &preferred_backend, results);
    let available_video_sessions = max_video_sessions.saturating_sub(active_video_sessions);
    let can_transcode_video = available_video_sessions > 0;

    TranscodeCapacity {
        preferred_backend,
        fallback_backends,
        encode_codecs,
        can_tonemap,
        supports_abr_ladder,
        max_video_sessions,
        active_video_sessions,
        available_video_sessions,
        can_transcode_video,
    }
}

fn estimate_max_sessions(
    fp: &HardwareFingerprint,
    preferred_backend: &str,
    results: &[HwCapEntry],
) -> usize {
    // Check if we have a measured FPS from self-test for the preferred backend
    let measured_fps = results
        .iter()
        .find(|r| {
            r.backend == preferred_backend && r.operation == "encode" && r.codec == "h264" && r.ok
        })
        .and_then(|r| r.fps);

    let raw_limit = if let Some(fps) = measured_fps {
        if fps < 24.0 { 0 } else { ((fps / FPS_PER_STREAM_BUDGET).floor() as usize).clamp(1, 16) }
    } else {
        match fp.profile {
            PlatformProfile::Pi4 | PlatformProfile::Pi5 | PlatformProfile::GenericArm => 1,
            PlatformProfile::Generic => 2,
            PlatformProfile::X86Intel | PlatformProfile::X86Nvidia | PlatformProfile::X86Amd => 4,
        }
    };

    // Cap by NVENC session limit when running on NVIDIA
    if preferred_backend == "nvenc"
        && let Some(gpu) = fp.nvidia_gpus.first()
    {
        return raw_limit.min(gpu.max_enc_sessions as usize);
    }

    // Cap Pi profiles at 1 concurrent video transcode to keep thermal & CPU headroom safe
    if fp.profile.is_pi_or_arm() {
        return raw_limit.min(1);
    }

    raw_limit
}

/// Run functional 2 s decode and 1080p encode self-tests across candidate backends (M4.3).
pub fn run_selftest(
    ffmpeg_bin: &Path,
    fp: &HardwareFingerprint,
    probe: &FfmpegProbeCaps,
) -> Vec<HwCapEntry> {
    let mut entries = Vec::new();
    let now = now_ms();
    let candidates = candidate_backends_for_profile(fp.profile, probe);
    let sample_dir = tempfile::tempdir();
    let decode_samples = [("h264", "libx264"), ("hevc", "libx265")].map(|(codec, encoder)| {
        let sample = sample_dir.as_ref().map_err(ToString::to_string).and_then(|dir| {
            create_decode_sample(ffmpeg_bin, &dir.path().join(format!("{codec}.mkv")), encoder)
        });
        (codec, sample)
    });

    for backend in candidates {
        // FFmpeg builds bring every backend, also for hardware that is not here. One answer is
        // enough then. The rows stay, as they keep the backend out of the fallback chain.
        let mut absent =
            (backend == "qsv" && !may_have_intel_gpu(fp)).then(|| NO_INTEL_GPU.to_owned());
        // 1. Decode test (h264 + hevc)
        for (decode_codec, sample) in &decode_samples {
            let (ok, fps, error) = match (&absent, sample) {
                (Some(error), _) | (None, Err(error)) => (false, None, Some(error.clone())),
                (None, Ok(path)) => run_single_decode_test(ffmpeg_bin, &backend, path),
            };
            if !ok && hardware_absent(error.as_deref()) {
                absent.clone_from(&error);
            }
            entries.push(HwCapEntry {
                backend: backend.clone(),
                codec: (*decode_codec).to_owned(),
                operation: "decode".to_owned(),
                ok,
                fps,
                absent: hardware_absent(error.as_deref()),
                error,
                ffmpeg_hash: probe.binary_hash.clone(),
                driver_fingerprint: fp.driver_fingerprint.clone(),
                tested_at: now,
            });
        }

        // 2. Encode test (per supported codec on this backend)
        let mut encode_codecs = probe.supported_encode_codecs_for_backend(&backend);
        if encode_codecs.is_empty() && backend == "software" {
            encode_codecs.push("h264".to_owned());
        }
        for encode_codec in encode_codecs {
            let (ok, fps, error) = match &absent {
                Some(error) => (false, None, Some(error.clone())),
                None => run_single_encode_test(ffmpeg_bin, &backend, &encode_codec),
            };
            entries.push(HwCapEntry {
                backend: backend.clone(),
                codec: encode_codec,
                operation: "encode".to_owned(),
                ok,
                fps,
                absent: hardware_absent(error.as_deref()),
                error,
                ffmpeg_hash: probe.binary_hash.clone(),
                driver_fingerprint: fp.driver_fingerprint.clone(),
                tested_at: now,
            });
        }
    }

    // 3. Hailo NPU cooperative inference self-test when a Hailo-8 / 8L / 10H is present
    if fp.npu_profile.is_present() {
        let (codec, ok, fps, error) = run_hailo_npu_selftest(fp);
        entries.push(HwCapEntry {
            backend: fp.npu_profile.as_str().to_owned(),
            codec,
            operation: "inference".to_owned(),
            ok,
            fps,
            absent: hardware_absent(error.as_deref()),
            error,
            ffmpeg_hash: probe.binary_hash.clone(),
            driver_fingerprint: fp.driver_fingerprint.clone(),
            tested_at: now,
        });
    }

    entries
}

fn run_hailo_npu_selftest(fp: &HardwareFingerprint) -> (String, bool, Option<f64>, Option<String>) {
    let hef_opt = crate::hailo::discover_hef_model_for_profile(Path::new("/"), fp.npu_profile);
    let hailortcli = Path::new("/usr/bin/hailortcli");

    if hailortcli.exists() {
        if let Some(hef_path) = hef_opt {
            let model_name =
                hef_path.file_name().and_then(|f| f.to_str()).unwrap_or("hef").to_owned();
            let out = Command::new(hailortcli)
                .args([
                    "run2",
                    "--group-id",
                    crate::hailo::DEFAULT_VDEVICE_GROUP_ID,
                    "-t",
                    "1",
                    "set-net",
                    &hef_path.to_string_lossy(),
                ])
                .output();
            match out {
                Ok(res) if res.status.success() => {
                    let stdout = String::from_utf8_lossy(&res.stdout);
                    let parsed_fps = stdout.lines().find_map(|line| {
                        let (_, after) = line.split_once("avg fps:")?;
                        after.split_whitespace().next()?.parse::<f64>().ok()
                    });
                    return (model_name, true, parsed_fps, None);
                }
                Ok(res) => {
                    let stderr = String::from_utf8_lossy(&res.stderr).trim().to_owned();
                    let stdout = String::from_utf8_lossy(&res.stdout).trim().to_owned();
                    let err = if !stderr.is_empty() { stderr } else { stdout };
                    return (model_name, false, None, Some(err));
                }
                Err(e) => return (model_name, false, None, Some(e.to_string())),
            }
        }

        // No .hef model on disk yet: verify physical NPU link via `hailortcli fw-control identify`
        match Command::new(hailortcli).args(["fw-control", "identify"]).output() {
            Ok(res) if res.status.success() => {
                return ("vdevice-shared".to_owned(), true, None, None);
            }
            Ok(res) => {
                let err = String::from_utf8_lossy(&res.stderr).trim().to_owned();
                return ("vdevice-shared".to_owned(), false, None, Some(err));
            }
            Err(e) => return ("vdevice-shared".to_owned(), false, None, Some(e.to_string())),
        }
    }

    let node_exists = fp.hailo_devices.iter().any(|d| Path::new(&d.device_node).exists());
    if node_exists {
        ("vdevice-shared".to_owned(), true, None, None)
    } else {
        (
            "vdevice-shared".to_owned(),
            false,
            None,
            Some("Hailo device node not accessible".to_owned()),
        )
    }
}

const SELFTEST_FRAMES: u32 = 30;

fn create_decode_sample(
    ffmpeg_bin: &Path,
    path: &Path,
    encoder: &str,
) -> Result<std::path::PathBuf, String> {
    let mut cmd = selftest_command(ffmpeg_bin);
    cmd.args([
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=1280x720:rate=30",
        "-frames:v",
        &SELFTEST_FRAMES.to_string(),
        "-pix_fmt",
        "yuv420p",
        "-c:v",
        encoder,
        "-preset",
        "ultrafast",
        "-threads",
        "2",
    ])
    .arg(path);
    let (_, _, error) = execute_timed_ffmpeg(cmd, SELFTEST_FRAMES);
    match error {
        None => Ok(path.to_path_buf()),
        Some(error) => Err(format!("Could not generate {encoder} decode sample: {error}")),
    }
}

fn run_single_decode_test(
    ffmpeg_bin: &Path,
    backend: &str,
    sample: &Path,
) -> (bool, Option<f64>, Option<String>) {
    let mut cmd = selftest_command(ffmpeg_bin);
    match backend {
        "vaapi" => {
            cmd.args(["-hwaccel", "vaapi", "-hwaccel_device", "/dev/dri/renderD128"]);
        }
        "qsv" => {
            cmd.args(["-hwaccel", "qsv"]);
        }
        "nvenc" => {
            cmd.args(["-hwaccel", "cuda"]);
        }
        "piDrmDecode" => {
            cmd.args(["-hwaccel", "drm"]);
        }
        "d3d11Amf" => {
            cmd.args(["-hwaccel", "d3d11va"]);
        }
        _ => {}
    }

    cmd.arg("-i").arg(sample).args(["-f", "null", "-"]);

    execute_timed_ffmpeg(cmd, SELFTEST_FRAMES)
}

/// Whether a program given with its folder is not there. A bare name (`ffmpeg`, or `ffmpeg.exe` on
/// Windows) is found through PATH when it is started.
fn binary_missing(bin: &Path) -> bool {
    bin.parent().is_some_and(|dir| !dir.as_os_str().is_empty()) && !bin.exists()
}

fn run_single_encode_test(
    ffmpeg_bin: &Path,
    backend: &str,
    codec: &str,
) -> (bool, Option<f64>, Option<String>) {
    if binary_missing(ffmpeg_bin) {
        return (false, None, Some("ffmpeg binary not found".to_owned()));
    }

    let frames = SELFTEST_FRAMES;
    let mut cmd = selftest_command(ffmpeg_bin);

    match backend {
        "vaapi" => {
            cmd.args([
                "-vaapi_device",
                "/dev/dri/renderD128",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=30",
                "-frames:v",
                &frames.to_string(),
                "-vf",
                "format=nv12,hwupload",
                "-c:v",
                match codec {
                    "hevc" => "hevc_vaapi",
                    "av1" => "av1_vaapi",
                    _ => "h264_vaapi",
                },
                "-f",
                "null",
                "-",
            ]);
        }
        "qsv" => {
            cmd.args([
                "-init_hw_device",
                "qsv=hw",
                "-filter_hw_device",
                "hw",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=30",
                "-frames:v",
                &frames.to_string(),
                "-vf",
                "format=nv12,hwupload=extra_hw_frames=64,format=qsv",
                "-c:v",
                match codec {
                    "hevc" => "hevc_qsv",
                    "av1" => "av1_qsv",
                    _ => "h264_qsv",
                },
                "-f",
                "null",
                "-",
            ]);
        }
        "nvenc" => {
            cmd.args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=30",
                "-frames:v",
                &frames.to_string(),
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                match codec {
                    "hevc" => "hevc_nvenc",
                    "av1" => "av1_nvenc",
                    _ => "h264_nvenc",
                },
                "-f",
                "null",
                "-",
            ]);
        }
        "v4l2m2m" => {
            cmd.args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=30",
                "-frames:v",
                &frames.to_string(),
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                "h264_v4l2m2m",
                "-num_output_buffers",
                "32",
                "-num_capture_buffers",
                "16",
                "-f",
                "null",
                "-",
            ]);
        }
        "d3d11Amf" => {
            cmd.args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=30",
                "-frames:v",
                &frames.to_string(),
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                match codec {
                    "hevc" => "hevc_amf",
                    "av1" => "av1_amf",
                    _ => "h264_amf",
                },
                "-f",
                "null",
                "-",
            ]);
        }
        _ => {
            // Software & piDrmDecode (software libx264/libx265/libsvtav1 encode)
            let enc = match codec {
                "hevc" => "libx265",
                "av1" => "libsvtav1",
                _ => "libx264",
            };
            cmd.args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=30",
                "-frames:v",
                &frames.to_string(),
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                enc,
            ]);
            if enc != "libsvtav1" {
                cmd.args(["-preset", "ultrafast"]);
            }
            cmd.args(["-f", "null", "-"]);
        }
    }

    execute_timed_ffmpeg(cmd, frames)
}

fn selftest_command(ffmpeg_bin: &Path) -> Command {
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-progress",
        "pipe:1",
        "-nostats",
    ]);
    cmd
}

fn execute_timed_ffmpeg(mut cmd: Command, frames: u32) -> (bool, Option<f64>, Option<String>) {
    let started = Instant::now();
    match cmd.output() {
        Ok(out) if out.status.success() => {
            let progress = String::from_utf8_lossy(&out.stdout);
            let processed = progress
                .lines()
                .rev()
                .find_map(|line| line.strip_prefix("frame=")?.trim().parse::<u32>().ok())
                .unwrap_or_default();
            if processed < frames {
                return (
                    false,
                    None,
                    Some(format!("FFmpeg processed {processed} of {frames} frames")),
                );
            }
            let elapsed = started.elapsed().as_secs_f64().max(0.005);
            let fps = ((f64::from(processed) / elapsed) * 10.0).round() / 10.0;
            (true, Some(fps), None)
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            let msg = if stderr.is_empty() {
                format!("ffmpeg exited with status {}", out.status)
            } else {
                stderr
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .take(6)
                    .collect::<Vec<_>>()
                    .join("\n")
                    .chars()
                    .take(1024)
                    .collect()
            };
            (false, None, Some(msg))
        }
        Err(e) => (false, None, Some(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::ffmpeg::parse_from_outputs;
    use crate::fingerprint::detect_fingerprint_from_root;

    #[test]
    fn ffmpeg_from_the_search_path_is_not_missing() {
        assert!(!binary_missing(Path::new("ffmpeg")));
        assert!(!binary_missing(Path::new("ffmpeg.exe")));
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("ffmpeg.exe");
        assert!(binary_missing(&bin));
        std::fs::write(&bin, "").unwrap();
        assert!(!binary_missing(&bin));
    }

    #[test]
    fn qsv_is_tested_only_with_an_intel_adapter() {
        let mut fp = detect_fingerprint_from_root(Path::new("/nonexistent-root"), "x86_64", None);
        fp.drm_devices.clear();
        fp.dxgi_adapters.clear();
        assert!(may_have_intel_gpu(&fp), "nothing enumerated: keep testing");
        let adapter = |vendor_id| crate::fingerprint::DxgiAdapter {
            name: "GPU".into(),
            vendor_id,
            device_id: 1,
            dedicated_video_memory_bytes: 0,
        };
        fp.dxgi_adapters = vec![adapter(0x10de)];
        assert!(!may_have_intel_gpu(&fp), "NVIDIA only");
        fp.dxgi_adapters.push(adapter(0x8086));
        assert!(may_have_intel_gpu(&fp));
        fp.dxgi_adapters.clear();
        fp.drm_devices = vec![crate::fingerprint::DrmDevice {
            card: "card0".into(),
            render_node: None,
            vendor_id: Some("0x8086".into()),
            device_id: None,
            driver: Some("i915".into()),
        }];
        assert!(may_have_intel_gpu(&fp));
    }

    #[test]
    fn decode_selftest_processes_encoded_video() {
        let ffmpeg = Path::new("ffmpeg");
        if !Command::new(ffmpeg).arg("-version").output().is_ok_and(|out| out.status.success()) {
            return;
        }
        let dir = TempDir::new().unwrap();
        let sample = create_decode_sample(ffmpeg, &dir.path().join("h264.mkv"), "libx264").unwrap();
        let (ok, fps, error) = run_single_decode_test(ffmpeg, "software", &sample);
        assert!(ok, "{error:?}");
        assert!(fps.is_some_and(|fps| fps > 0.0));
    }

    #[test]
    fn bad_backend_tracker_marks_and_expires_entries() {
        let tracker = BadBackendTracker::new(5_000);
        assert!(!tracker.is_bad_at("vaapi", "h264", 1_000));
        tracker.mark_bad_at("vaapi", "h264", "Driver error", 1_000);
        assert!(tracker.is_bad_at("vaapi", "h264", 3_000));
        assert!(!tracker.is_bad_at("vaapi", "h264", 7_000));
    }

    #[test]
    fn capacity_model_scales_sessions_from_selftest_fps_and_respects_pi_limits() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("sys/class/drm/card0/device")).unwrap();
        std::fs::write(root.join("sys/class/drm/card0/device/vendor"), "0x8086\n").unwrap();

        let fp = detect_fingerprint_from_root(root, "x86_64", None);
        let probe = parse_from_outputs(
            "hash1".to_owned(),
            "ffmpeg version 7.0",
            "Hardware acceleration methods:\nvaapi\nqsv\n",
            "------\n V....D h264_qsv test\n V....D hevc_qsv test\n V....D h264_vaapi test\n V....D libx264 test\n",
            "------\n",
            " ... vpp_qsv V->V test\n",
        );

        let results = vec![HwCapEntry {
            backend: "qsv".to_owned(),
            codec: "h264".to_owned(),
            operation: "encode".to_owned(),
            ok: true,
            fps: Some(155.0),
            error: None,
            absent: false,
            ffmpeg_hash: "hash1".to_owned(),
            driver_fingerprint: fp.driver_fingerprint.clone(),
            tested_at: 100,
        }];

        let tracker = BadBackendTracker::default();
        let cap = compute_capacity(&fp, &probe, &results, &tracker, 2);
        assert_eq!(cap.preferred_backend, "qsv");
        let fallback = if cfg!(windows) { vec!["software"] } else { vec!["vaapi", "software"] };
        assert_eq!(cap.fallback_backends, fallback);
        // 155 fps / 30 fps per stream = 5 max sessions
        assert_eq!(cap.max_video_sessions, 5);
        assert_eq!(cap.available_video_sessions, 3);
        assert!(cap.can_transcode_video);
        assert!(cap.can_tonemap);
        assert!(cap.supports_abr_ladder);

        // If QSV is marked bad, use the next supported backend.
        tracker.mark_bad("qsv", "h264", "GPU hang");
        let cap_after_fail = compute_capacity(&fp, &probe, &results, &tracker, 0);
        assert_eq!(cap_after_fail.preferred_backend, fallback[0]);
        assert_eq!(cap_after_fail.fallback_backends, fallback[1..]);
    }

    #[test]
    fn hardware_that_is_not_here_is_told_from_hardware_that_fails() {
        let missing = "[D3D11VA @ 0000020798ef3800] Failed to find d3d11va adapter by vendor id \
                       0x8086\nDevice creation failed: -1313558101.";
        assert!(hardware_absent(Some(missing)));
        assert!(!hardware_absent(Some("Driver does not support the required nvenc API version")));
        assert!(!hardware_absent(None));

        // It is not run, but its rows keep it out of the chain of backends to try.
        let mut fp = detect_fingerprint_from_root(Path::new("/nonexistent-root"), "x86_64", None);
        fp.profile = PlatformProfile::X86Nvidia;
        fp.dxgi_adapters = vec![crate::fingerprint::DxgiAdapter {
            name: "GPU".into(),
            vendor_id: 0x10de,
            device_id: 1,
            dedicated_video_memory_bytes: 0,
        }];
        let mut probe = FfmpegProbeCaps::default();
        probe.encoders.push("h264_qsv".into());
        let rows = run_selftest(Path::new("no-such-ffmpeg"), &fp, &probe);
        let qsv: Vec<_> = rows.iter().filter(|r| r.backend == "qsv").collect();
        assert!(!qsv.is_empty() && qsv.iter().all(|r| r.absent && !r.ok));
        let chain =
            fallback_chain(fp.profile, &probe, &rows, &BadBackendTracker::default(), "h264");
        assert_eq!(chain, ["software"]);
    }
}
