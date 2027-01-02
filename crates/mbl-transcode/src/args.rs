//! Pure FFmpeg argument builder (`build_args`) from a typed [`Pipeline`] across software and
//! hardware backends (`Vaapi`, `Qsv`, `Nvenc`, `V4l2m2m`, `PiDrmDecode`, `D3d11Amf`), HDR
//! tone-mapping filters (M4.10), and GPU multi-rendition ABR ladders (M4.13).

use std::ffi::OsString;

use mbl_core::{Error, Result};

use crate::escape::{escape_filter_path, validate_filter_graph};
use mbl_core::video_layout::Packing;

use crate::pipeline::{
    AudioOp, Backend, Eyes, FfmpegCaps, Pipeline, SubtitleOp, VideoCodec, VideoOp,
};

/// Build the exact `ffmpeg` argv vector for `p` without invoking a shell.
pub fn build_args(p: &Pipeline, caps: &FfmpegCaps) -> Result<Vec<OsString>> {
    validate_pipeline(p, caps)?;

    let mut args: Vec<OsString> = Vec::with_capacity(64);
    push_str(&mut args, "-nostdin");
    push_str(&mut args, "-hide_banner");
    push_pair(&mut args, "-loglevel", "error");
    push_str(&mut args, "-y");

    if let Some(threads) = caps.threads {
        push_pair(&mut args, "-threads", &threads.to_string());
    }

    // Hardware input decode flags before `-i` (M4.4 – M4.8).
    if matches!(p.video, VideoOp::Encode { .. }) {
        push_input_hwaccel(&mut args, p.backend);
    }

    if p.start_ms > 0 {
        // Copied video can only start at the keyframe before the position. Without this the
        // re-encoded audio would start exactly at the position instead, and players that line
        // up the first frames would run the sound ahead by up to a keyframe interval.
        if matches!(p.video, VideoOp::Copy | VideoOp::CopyHevc)
            && !matches!(p.audio, AudioOp::EncodeShifted { .. })
        {
            push_str(&mut args, "-noaccurate_seek");
        }
        push_pair(&mut args, "-ss", &format_timestamp_ms(p.start_ms));
        push_str(&mut args, "-copyts");
        push_pair(&mut args, "-avoid_negative_ts", "disabled");
    }

    push_pair(&mut args, "-i", &format_input_uri(p.input.as_str()));

    // Multi-rendition GPU ABR ladder (M4.13).
    if p.output.renditions.len() > 1
        && let VideoOp::Encode { codec, deinterlace, tonemap, .. } = &p.video
    {
        build_abr_ladder_args(&mut args, p, caps, *codec, *deinterlace, *tonemap)?;
        return Ok(args);
    }

    // Single-rendition video mapping, filters, and codec options.
    match &p.video {
        VideoOp::None => {
            push_str(&mut args, "-vn");
        }
        VideoOp::Copy | VideoOp::CopyHevc => {
            push_pair(&mut args, "-map", "0:v:0");
            push_pair(&mut args, "-c:v", "copy");
            if matches!(p.video, VideoOp::CopyHevc) {
                push_pair(&mut args, "-tag:v", "hvc1");
            }
        }
        VideoOp::Encode {
            codec,
            width,
            max_bitrate,
            max_frame_rate,
            bounds,
            height,
            eyes,
            deinterlace,
            tonemap,
        } => {
            let size = Size { width: *width, height: *height };
            match &p.subtitle {
                SubtitleOp::BurnImage { index } => {
                    let graph = build_burn_image_graph(
                        p.backend,
                        *deinterlace,
                        *tonemap,
                        size,
                        *bounds,
                        *index,
                        *eyes,
                        caps,
                    )?;
                    push_pair(&mut args, "-filter_complex", &graph);
                    push_pair(&mut args, "-map", "[vout]");
                }
                SubtitleOp::BurnText { index } => {
                    let vf = build_video_filter_chain_for_backend(
                        p.backend,
                        *deinterlace,
                        *tonemap,
                        size,
                        *bounds,
                        Some(BurnText { path: p.input.as_str(), index: *index, eyes: *eyes }),
                        caps,
                    )?;
                    push_pair(&mut args, "-map", "0:v:0");
                    push_pair(&mut args, "-vf", &vf);
                }
                SubtitleOp::BurnTextFile { path } => {
                    let vf = build_video_filter_chain_for_backend(
                        p.backend,
                        *deinterlace,
                        *tonemap,
                        size,
                        *bounds,
                        Some(BurnText { path: path.as_str(), index: 0, eyes: *eyes }),
                        caps,
                    )?;
                    push_pair(&mut args, "-map", "0:v:0");
                    push_pair(&mut args, "-vf", &vf);
                }
                SubtitleOp::None => {
                    let vf = build_video_filter_chain_for_backend(
                        p.backend,
                        *deinterlace,
                        *tonemap,
                        size,
                        *bounds,
                        None,
                        caps,
                    )?;
                    push_pair(&mut args, "-map", "0:v:0");
                    push_pair(&mut args, "-vf", &vf);
                }
            }

            if let Some(fps) = max_frame_rate {
                push_pair(&mut args, "-r:v", &fps.to_string());
            }
            push_video_encoder(
                &mut args,
                p.backend,
                *codec,
                *max_bitrate,
                p.output.segment_secs,
                caps,
            );
        }
    }

    // Audio mapping and codec options.
    push_audio_args(&mut args, &p.audio, p.start_ms);

    // Never mux raw subtitle tracks into fMP4 segments; subtitles are either sidecar or burned in.
    push_str(&mut args, "-sn");

    // HLS fMP4 output flags.
    push_hls_output_args(&mut args, p, 0);

    Ok(args)
}

fn push_input_hwaccel(args: &mut Vec<OsString>, backend: Backend) {
    match backend {
        Backend::Software | Backend::V4l2m2m => {}
        Backend::Vaapi => {
            push_pair(args, "-hwaccel", "vaapi");
            push_pair(args, "-hwaccel_device", "/dev/dri/renderD128");
            push_pair(args, "-hwaccel_output_format", "vaapi");
        }
        Backend::Qsv => {
            push_pair(args, "-hwaccel", "qsv");
            push_pair(args, "-hwaccel_output_format", "qsv");
        }
        Backend::Nvenc => {
            push_pair(args, "-hwaccel", "cuda");
            push_pair(args, "-hwaccel_output_format", "cuda");
        }
        Backend::PiDrmDecode => {
            push_pair(args, "-hwaccel", "drm");
        }
        Backend::PiDrmHevc => {
            push_pair(args, "-hwaccel", "drm");
            push_pair(args, "-hwaccel_output_format", "drm_prime");
        }
        Backend::D3d11Amf => {
            push_pair(args, "-hwaccel", "d3d11va");
        }
    }
}

fn push_audio_args(args: &mut Vec<OsString>, audio: &AudioOp, start_ms: u64) {
    match audio {
        AudioOp::None => push_str(args, "-an"),
        AudioOp::Copy { index } | AudioOp::CopyAac { index } => {
            push_pair(args, "-map", &format!("0:{index}"));
            push_pair(args, "-c:a", "copy");
            if matches!(audio, AudioOp::CopyAac { .. }) {
                push_pair(args, "-bsf:a", "aac_adtstoasc");
            }
        }
        AudioOp::Encode { index, codec, channels, bitrate }
        | AudioOp::EncodeShifted { index, codec, channels, bitrate, .. } => {
            push_pair(args, "-map", &format!("0:{index}"));
            push_pair(args, "-c:a", codec.ffmpeg_encoder());
            push_pair(args, "-ac", &channels.to_string());
            push_pair(args, "-b:a", &bitrate.to_string());
            if let AudioOp::EncodeShifted { offset_ms, .. } = audio {
                let seconds = offset_ms.unsigned_abs() as f64 / 1000.0;
                // Retain the video's original timeline, including lazy HLS restarts.
                // Trim audio advanced before the seek point, then shift its PTS.
                let filter = if *offset_ms < 0 {
                    format!(
                        "atrim=start={:.3},asetpts=PTS-{seconds:.3}/TB",
                        start_ms as f64 / 1000.0 + seconds
                    )
                } else {
                    format!("asetpts=PTS+{seconds:.3}/TB")
                };
                push_pair(args, "-af", &filter);
            }
        }
    }
}

fn push_hls_output_args(args: &mut Vec<OsString>, p: &Pipeline, rendition_index: usize) {
    let target_dir = ffmpeg_path(p.output.rendition_dir(rendition_index).as_str());
    let segment_pattern = format!("{target_dir}/%d.m4s");
    let playlist_path = format!("{target_dir}/ffmpeg.m3u8");

    push_pair(args, "-f", "hls");
    push_pair(args, "-hls_time", &p.output.segment_secs.to_string());
    push_pair(args, "-hls_playlist_type", "event");
    push_pair(args, "-hls_segment_type", "fmp4");
    push_pair(args, "-hls_fmp4_init_filename", "init.mp4");
    push_pair(args, "-start_number", &p.output.start_number.to_string());
    push_pair(args, "-hls_segment_filename", &segment_pattern);
    push_str(args, &playlist_path);
}

fn build_abr_ladder_args(
    args: &mut Vec<OsString>,
    p: &Pipeline,
    caps: &FfmpegCaps,
    codec: VideoCodec,
    deinterlace: bool,
    tonemap: bool,
) -> Result<()> {
    let count = p.output.renditions.len();
    let mut pre_filters: Vec<String> = Vec::new();
    match p.backend {
        Backend::Vaapi => {
            if deinterlace {
                pre_filters.push("deinterlace_vaapi=rate=frame:auto=1".to_owned());
            }
            if tonemap {
                pre_filters.push(
                    "tonemap_vaapi=format=nv12:matrix=bt709:primaries=bt709:transfer=bt709"
                        .to_owned(),
                );
            }
        }
        Backend::Qsv => {
            if deinterlace || tonemap {
                let mut opts = Vec::new();
                if deinterlace {
                    opts.push("deinterlace=2");
                }
                if tonemap {
                    opts.push("tonemap=1");
                }
                opts.push("format=nv12");
                pre_filters.push(format!("vpp_qsv={}", opts.join(":")));
            }
        }
        Backend::Nvenc => {
            if deinterlace {
                pre_filters.push("yadif_cuda=mode=send_frame:parity=auto:deint=all".to_owned());
            }
            if tonemap {
                pre_filters.extend(nvenc_tonemap(caps, Size::default()));
            }
        }
        _ => {
            if p.backend == Backend::PiDrmHevc {
                pre_filters.push(PI_HEVC_DOWNLOAD.to_owned());
            }
            if deinterlace {
                pre_filters.push("yadif=mode=send_frame:parity=auto:deint=all".to_owned());
            }
            if tonemap {
                pre_filters.push(software_tonemap_chain());
            }
        }
    }

    let split_outputs: String = (0..count).map(|i| format!("[s{i}]")).collect();
    let pre_chain = if pre_filters.is_empty() {
        format!("[0:v:0]split={count}{split_outputs}")
    } else {
        format!("[0:v:0]{},split={count}{split_outputs}", pre_filters.join(","))
    };

    let mut branches = Vec::with_capacity(count + 1);
    branches.push(pre_chain);

    for (i, r) in p.output.renditions.iter().enumerate() {
        let scale_expr = if let VideoOp::Encode { bounds: Some((w, h)), .. } = p.video {
            // Apply the device envelope independently to every branch, including
            // portrait/anamorphic inputs. Lower renditions also lower that envelope.
            let branch_width = r.width.unwrap_or(w).min(w);
            let branch_height =
                ((u64::from(h) * u64::from(branch_width) / u64::from(w)) as u32 / 2 * 2).max(2);
            build_video_filter_chain_for_backend(
                p.backend,
                false,
                false,
                Size::default(),
                Some((branch_width, branch_height)),
                None,
                caps,
            )?
        } else {
            match (p.backend, r.width) {
                (Backend::Vaapi, Some(w)) => format!("scale_vaapi=w={w}:h=-2:format=nv12"),
                (Backend::Vaapi, None) => "scale_vaapi=format=nv12".to_owned(),
                (Backend::Qsv, Some(w)) => format!("vpp_qsv=w={w}:h=-2:format=nv12"),
                (Backend::Qsv, None) => "vpp_qsv=format=nv12".to_owned(),
                (Backend::Nvenc, Some(w)) => format!("scale_cuda=w={w}:h=-2:format=yuv420p"),
                (Backend::Nvenc, None) => "scale_cuda=format=yuv420p".to_owned(),
                (_, Some(w)) => format!("scale=w={w}:h=-2,format=yuv420p"),
                (_, None) => "format=yuv420p".to_owned(),
            }
        };
        branches.push(format!("[s{i}]{scale_expr}[v{i}]"));
    }

    let filter_complex = branches.join(";");
    validate_filter_graph(&filter_complex)?;
    if p.backend == Backend::Software {
        push_pair(args, "-filter_complex_threads", "1");
    }
    push_pair(args, "-filter_complex", &filter_complex);

    for (i, r) in p.output.renditions.iter().enumerate() {
        push_pair(args, "-map", &format!("[v{i}]"));
        if let VideoOp::Encode { max_frame_rate: Some(fps), .. } = &p.video {
            push_pair(args, "-r:v", &fps.to_string());
        }
        push_video_encoder(args, p.backend, codec, r.max_bitrate, p.output.segment_secs, caps);
        if p.backend == Backend::Software {
            push_pair(args, "-threads:v", &caps.threads.unwrap_or(2).min(2).to_string());
        }
        push_audio_args(args, &p.audio, p.start_ms);
        push_str(args, "-sn");
        push_hls_output_args(args, p, i);
    }

    Ok(())
}

/// Use POSIX separators for FFmpeg output paths. The HLS muxer resolves its
/// fMP4 init file relative to the last `/`, even in Windows builds.
pub fn ffmpeg_path(path: &str) -> String {
    #[cfg(windows)]
    {
        path.replace('\\', "/")
    }
    #[cfg(not(windows))]
    {
        path.to_owned()
    }
}

fn validate_pipeline(p: &Pipeline, caps: &FfmpegCaps) -> Result<()> {
    if p.input.as_str().is_empty() || p.input.as_str().contains('\0') {
        return Err(Error::Validation("pipeline input path is invalid".into()));
    }
    if p.output.dir.as_str().is_empty() || p.output.dir.as_str().contains('\0') {
        return Err(Error::Validation("pipeline output dir is invalid".into()));
    }
    if let VideoOp::Encode { max_frame_rate: Some(fps), .. } = &p.video
        && !(1..=120).contains(fps)
    {
        return Err(Error::Validation("video frame rate must be between 1 and 120".into()));
    }
    if let VideoOp::Encode { bounds: Some((w, h)), .. } = &p.video
        && (!(2..=8192).contains(w) || !(2..=8192).contains(h) || w % 2 != 0 || h % 2 != 0)
    {
        return Err(Error::Validation(
            "video bounds must be even dimensions between 2 and 8192".into(),
        ));
    }
    if p.output.segment_secs == 0 {
        return Err(Error::Validation("HLS segment_secs must be >= 1".into()));
    }
    if !matches!(p.subtitle, SubtitleOp::None) && !matches!(p.video, VideoOp::Encode { .. }) {
        return Err(Error::Validation(
            "subtitle burn-in requires video encoding (VideoOp::Encode)".into(),
        ));
    }
    if let SubtitleOp::BurnTextFile { path } = &p.subtitle
        && (path.as_str().is_empty() || path.as_str().contains('\0'))
    {
        return Err(Error::Validation("subtitle file path is invalid".into()));
    }
    if let VideoOp::Encode { height: Some(h), width, bounds, .. } = &p.video
        && (!(2..=8192).contains(h) || h % 2 != 0 || width.is_none() || bounds.is_some())
    {
        return Err(Error::Validation(
            "video height must be even, between 2 and 8192, and come with a width".into(),
        ));
    }
    if p.output.renditions.len() > 1 && matches!(p.video, VideoOp::Encode { height: Some(_), .. }) {
        return Err(Error::Validation("a set video height requires a single rendition".into()));
    }
    if p.output.renditions.len() > 1 && !matches!(p.subtitle, SubtitleOp::None) {
        return Err(Error::Validation("subtitle burn-in requires a single rendition".into()));
    }
    if p.output.renditions.len() > 1 {
        if !p.backend.is_gpu() && p.backend != Backend::Software {
            return Err(Error::Validation(format!(
                "multi-rendition ABR ladder is unavailable for backend {:?}",
                p.backend
            )));
        }
        if !matches!(p.video, VideoOp::Encode { .. }) {
            return Err(Error::Validation(
                "multi-rendition ABR ladder requires VideoOp::Encode".into(),
            ));
        }
        for r in &p.output.renditions {
            if r.name.is_empty() {
                return Err(Error::Validation("ABR rendition name must not be empty".into()));
            }
            if r.max_bitrate == 0 {
                return Err(Error::Validation("ABR rendition max_bitrate must be > 0".into()));
            }
            if matches!(r.width, Some(0)) {
                return Err(Error::Validation(
                    "ABR rendition width must be > 0 when specified".into(),
                ));
            }
        }
    }
    if let VideoOp::Encode { codec, width, max_bitrate, tonemap, .. } = &p.video {
        if *max_bitrate == 0 {
            return Err(Error::Validation("video max_bitrate must be > 0".into()));
        }
        if matches!(width, Some(0)) {
            return Err(Error::Validation("video width must be > 0 when specified".into()));
        }
        if p.backend.is_pi() && *tonemap {
            return Err(Error::Validation(
                "HDR tone mapping is disabled on Raspberry Pi profiles".into(),
            ));
        }
        if p.backend == Backend::V4l2m2m && *codec != VideoCodec::H264 {
            return Err(Error::Validation(
                "v4l2m2m backend only supports H.264 video encoding".into(),
            ));
        }
        if matches!(p.backend, Backend::PiDrmDecode | Backend::PiDrmHevc)
            && *codec != VideoCodec::H264
        {
            return Err(Error::Validation(
                "piDrmDecode backend only supports software H.264 video encoding on Pi 5".into(),
            ));
        }
    }
    if let AudioOp::EncodeShifted { offset_ms, .. } = &p.audio
        && !(-10_000..=10_000).contains(offset_ms)
    {
        return Err(Error::Validation("audio offset must be within -10000..10000 ms".into()));
    }
    if let AudioOp::Encode { channels, bitrate, .. }
    | AudioOp::EncodeShifted { channels, bitrate, .. } = &p.audio
    {
        if *channels == 0 {
            return Err(Error::Validation("audio channels must be >= 1".into()));
        }
        if *bitrate == 0 {
            return Err(Error::Validation("audio bitrate must be > 0".into()));
        }
    }
    if caps.preset.trim().is_empty() {
        return Err(Error::Validation("ffmpeg preset must not be empty".into()));
    }
    Ok(())
}

// `dar` and `sar` refer to the frame after FFmpeg autorotation. Normalize
// anamorphic pixels without upscaling the displayed source, then fit both axes.
fn bounded_scale(w: u32, h: u32) -> String {
    format!(
        r"scale=w=max(2\,trunc(min(iw*sar\,min({w}\,{h}*dar))/2)*2):h=max(2\,trunc(ow/dar/2)*2),setsar=1"
    )
}

/// The output size of a video encode: a width, and a height when it is not the width's own
/// (a squeezed 3D picture), in which case the pixels are made square again.
#[derive(Clone, Copy, Default)]
struct Size {
    width: Option<u32>,
    height: Option<u32>,
}

impl Size {
    fn height_expr(self) -> String {
        self.height.map_or_else(|| "-2".to_owned(), |h| h.to_string())
    }

    /// FFmpeg's scalers keep the shown shape by changing the pixel shape; a squeezed 3D
    /// picture must keep square pixels instead.
    fn square(self) -> &'static str {
        if self.height.is_some() { ",setsar=1" } else { "" }
    }
}

/// A text subtitle track to burn in, into each eye when the picture is 3D.
#[derive(Clone, Copy)]
struct BurnText<'a> {
    path: &'a str,
    index: u32,
    eyes: Option<Eyes>,
}

impl BurnText<'_> {
    /// `subtitles=…`, or for 3D: split the picture into its eyes, draw the subtitles on each
    /// (stretched back to its real shape first when the eye is squeezed), and join them again.
    fn filter(&self) -> Result<String> {
        let subtitles =
            format!("subtitles=filename={}:si={}", escape_filter_path(self.path)?, self.index);
        let Some(eyes) = self.eyes else {
            return Ok(subtitles);
        };
        let (a, b) = crops(eyes.packing);
        let draw = if eyes.half {
            let (stretch, back) = match eyes.packing {
                Packing::SideBySide => ("scale=iw*2:ih", "scale=iw/2:ih"),
                Packing::TopBottom => ("scale=iw:ih*2", "scale=iw:ih/2"),
            };
            format!("{stretch},{subtitles},{back},setsar=1")
        } else {
            subtitles
        };
        Ok(format!(
            "split[mbl_eye_a][mbl_eye_b];[mbl_eye_a]{a},{draw}[mbl_eye_l];\
             [mbl_eye_b]{b},{draw}[mbl_eye_r];[mbl_eye_l][mbl_eye_r]{}",
            stack(eyes.packing)
        ))
    }
}

/// Crops for the first (left or top) and second eye, at even sizes.
fn crops(packing: Packing) -> (&'static str, &'static str) {
    match packing {
        Packing::SideBySide => {
            ("crop=trunc(iw/4)*2:ih:0:0", "crop=trunc(iw/4)*2:ih:iw-trunc(iw/4)*2:0")
        }
        Packing::TopBottom => {
            ("crop=iw:trunc(ih/4)*2:0:0", "crop=iw:trunc(ih/4)*2:0:ih-trunc(ih/4)*2")
        }
    }
}

fn stack(packing: Packing) -> &'static str {
    match packing {
        Packing::SideBySide => "hstack",
        Packing::TopBottom => "vstack",
    }
}

/// Frames from the Pi's HEVC decoder (`PiDrmHevc`), downloaded as 8-bit NV12.
const PI_HEVC_DOWNLOAD: &str = "hwdownload,format=nv12";

/// Tone mapping on the card, for frames in the computer's memory and back there. Without the
/// peak detection, as on the processor: the picture's brightness does not wander.
/// (`tonemap_opencl` is as fast, but always detects the peak and the brightness wanders.)
const CARD_TONEMAP: &str = "libplacebo=tonemapping=hable:peak_detect=false:colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv:format=nv12";

/// Tries tone mapping with libplacebo (Vulkan) on the card. That FFmpeg has the filter does not say that
/// the computer can run it. Takes up to a second.
pub fn card_tonemap_works(ffmpeg: &std::path::Path) -> bool {
    std::process::Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-f", "lavfi"])
        .args(["-i", "color=s=256x144:d=0.2"])
        .arg("-vf")
        .arg(format!(
            "format=p010le,setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc,{CARD_TONEMAP}"
        ))
        .args(["-f", "null", "-"])
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|out| out.status.success())
}

/// The widest picture tone mapped without `tonemap_cuda`: 4K is then slower than it is watched.
const TONEMAP_WIDTH: u32 = 1920;

/// HDR → SDR for NVENC: on the card with `tonemap_cuda`, otherwise (FFmpeg builds without it,
/// such as Gyan's builds that MBL ships on Windows) download the frames, tone map them with
/// libplacebo or else with zscale on the processor, and upload them again. The card first makes the
/// picture no wider than [`TONEMAP_WIDTH`]. Ends in CUDA `nv12` frames either way.
fn nvenc_tonemap(caps: &FfmpegCaps, size: Size) -> Vec<String> {
    let (h, sq) = (size.height_expr(), size.square());
    if caps.cuda_tonemap {
        let mut out = vec!["tonemap_cuda=tonemap=hable:desat=0:format=nv12".to_owned()];
        if let Some(w) = size.width {
            out.push(format!("scale_cuda=w={w}:h={h}:format=nv12{sq}"));
        }
        return out;
    }
    let mut out = vec![match size.width {
        // A squeezed 3D picture has its own height, and is left as it is.
        Some(w) if size.height.is_some() => format!("scale_cuda=w={w}:h={h}{sq}"),
        Some(w) => format!("scale_cuda=w={}:h={h}{sq}", w.min(TONEMAP_WIDTH)),
        None => format!(r"scale_cuda=w=min({TONEMAP_WIDTH}\,iw):h=-2"),
    }];
    out.push("hwdownload,format=p010le".to_owned());
    out.push(if caps.card_tonemap { CARD_TONEMAP.to_owned() } else { software_tonemap_chain() });
    out.push("format=nv12,hwupload_cuda".to_owned());
    out
}

fn software_tonemap_chain() -> String {
    "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv"
        .to_owned()
}

#[allow(clippy::too_many_arguments)]
fn build_video_filter_chain_for_backend(
    backend: Backend,
    deinterlace: bool,
    tonemap: bool,
    size: Size,
    bounds: Option<(u32, u32)>,
    burn_text: Option<BurnText<'_>>,
    caps: &FfmpegCaps,
) -> Result<String> {
    let width = size.width;
    let h = size.height_expr();
    let sq = size.square();
    if let Some((w, h)) = bounds {
        let mut chain = build_video_filter_chain_for_backend(
            backend,
            deinterlace,
            tonemap,
            Size::default(),
            None,
            None,
            caps,
        )?;
        let (download, upload) = match backend {
            Backend::Vaapi => (",hwdownload,format=nv12", ",format=nv12,hwupload"),
            Backend::Qsv => {
                (",hwdownload,format=nv12", ",format=nv12,hwupload=extra_hw_frames=64,format=qsv")
            }
            Backend::Nvenc if tonemap => (",hwdownload,format=nv12", ",format=nv12,hwupload_cuda"),
            Backend::Nvenc => (",hwdownload,format=yuv420p", ",format=yuv420p,hwupload_cuda"),
            _ => ("", ""),
        };
        chain.push_str(download);
        chain.push(',');
        chain.push_str(&bounded_scale(w, h));
        if let Some(burn) = burn_text {
            chain.push(',');
            chain.push_str(&burn.filter()?);
        }
        chain.push_str(upload);
        validate_filter_graph(&chain)?;
        return Ok(chain);
    }
    let mut filters: Vec<String> = Vec::with_capacity(6);
    match backend {
        Backend::Vaapi => {
            if deinterlace {
                filters.push("deinterlace_vaapi=rate=frame:auto=1".to_owned());
            }
            if tonemap {
                filters.push(
                    "tonemap_vaapi=format=nv12:matrix=bt709:primaries=bt709:transfer=bt709"
                        .to_owned(),
                );
            }
            if let Some(w) = width {
                filters.push(format!("scale_vaapi=w={w}:h={h}:format=nv12{sq}"));
            } else if !tonemap {
                filters.push("scale_vaapi=format=nv12".to_owned());
            }
            if let Some(burn) = burn_text {
                filters.push(format!("hwdownload,format=nv12,{},hwupload", burn.filter()?));
            }
        }
        Backend::Qsv => {
            let mut opts: Vec<String> = Vec::new();
            if deinterlace {
                opts.push("deinterlace=2".to_owned());
            }
            if tonemap {
                opts.push("tonemap=1".to_owned());
            }
            if let Some(w) = width {
                opts.push(format!("w={w}:h={h}"));
            }
            opts.push("format=nv12".to_owned());
            filters.push(format!("vpp_qsv={}{sq}", opts.join(":")));

            if let Some(burn) = burn_text {
                filters.push(format!(
                    "hwdownload,format=nv12,{},hwupload=extra_hw_frames=64,format=qsv",
                    burn.filter()?
                ));
            }
        }
        Backend::Nvenc => {
            if deinterlace {
                filters.push("yadif_cuda=mode=send_frame:parity=auto:deint=all".to_owned());
            }
            if tonemap {
                filters.extend(nvenc_tonemap(caps, size));
            } else if let Some(w) = width {
                filters.push(format!("scale_cuda=w={w}:h={h}:format=yuv420p{sq}"));
            } else if !tonemap {
                filters.push("scale_cuda=format=yuv420p".to_owned());
            }
            if let Some(burn) = burn_text {
                let fmt = if tonemap { "nv12" } else { "yuv420p" };
                filters.push(format!("hwdownload,format={fmt},{},hwupload_cuda", burn.filter()?));
            }
        }
        Backend::Software
        | Backend::V4l2m2m
        | Backend::PiDrmDecode
        | Backend::PiDrmHevc
        | Backend::D3d11Amf => {
            if backend == Backend::PiDrmHevc {
                filters.push(PI_HEVC_DOWNLOAD.to_owned());
            }
            if deinterlace {
                filters.push("yadif=mode=send_frame:parity=auto:deint=all".to_owned());
            }
            if tonemap {
                filters.push(software_tonemap_chain());
            }
            if let Some(w) = width {
                // Bilinear is enough when shrinking 4K for the Pi and saves a quarter of the time.
                if backend == Backend::PiDrmHevc {
                    filters.push(format!("scale=w={w}:h={h}:flags=bilinear{sq}"));
                } else {
                    filters.push(format!("scale=w={w}:h={h}{sq}"));
                }
            }
            if let Some(burn) = burn_text {
                filters.push(burn.filter()?);
            }
            filters.push("format=yuv420p".to_owned());
        }
    }

    let chain = filters.join(",");
    validate_filter_graph(&chain)?;
    Ok(chain)
}

/// FFmpeg repeats the subtitle picture many times over, far more often than the film has pictures
/// when the sound comes in small packets (TrueHD has about 1200 a second), and each one would be
/// scaled: a 4K film was then converted at a fifth of the speed it is watched at. A picture that
/// is left out here comes again with the next packet.
const THIN_SUBTITLES: &str = r"select=isnan(prev_selected_t)+gte(t-prev_selected_t\,0.03)";

#[allow(clippy::too_many_arguments)]
fn build_burn_image_graph(
    backend: Backend,
    deinterlace: bool,
    tonemap: bool,
    size: Size,
    bounds: Option<(u32, u32)>,
    subtitle_stream_index: u32,
    eyes: Option<Eyes>,
    caps: &FfmpegCaps,
) -> Result<String> {
    // One eye's size in the source picture: the subtitle picture is fitted to it and laid
    // over each eye, so a 3D viewer sees the subtitles in both.
    let eye = eyes.and_then(|e| {
        let (mut w, mut h) = e.source?;
        if backend == Backend::Nvenc && tonemap && !caps.cuda_tonemap && w > TONEMAP_WIDTH {
            // `nvenc_tonemap` makes the picture smaller first.
            h = (f64::from(h) * f64::from(TONEMAP_WIDTH) / f64::from(w) / 2.0).round() as u32 * 2;
            w = TONEMAP_WIDTH;
        }
        Some(match e.packing {
            Packing::SideBySide => (e.packing, w / 2 / 2 * 2, h),
            Packing::TopBottom => (e.packing, w, h / 2 / 2 * 2),
        })
    });
    // These keep the picture on the graphics card, where the subtitle cannot be laid on it.
    let on_card = match backend {
        Backend::Vaapi => Some(("nv12", ",format=nv12,hwupload[vout]")),
        Backend::Qsv => Some(("nv12", ",format=nv12[vout]")),
        Backend::Nvenc if tonemap => Some(("nv12", ",format=yuv420p[vout]")),
        Backend::Nvenc => Some(("yuv420p", ",format=yuv420p[vout]")),
        _ => None,
    };
    // The card makes a flat picture its final size before the subtitle is laid on it.
    let card_size =
        if on_card.is_some() && eye.is_none() && bounds.is_none() { size } else { Size::default() };
    let mut tail = match eye {
        Some((packing, _, _)) => format!("[mbl_eye_ol][mbl_eye_or]{}", stack(packing)),
        None => String::from("overlay=x=0:y=H-h:eof_action=pass"),
    };
    if let Some((w, h)) = bounds {
        tail.push(',');
        tail.push_str(&bounded_scale(w, h));
    } else if let Some(w) = size.width.filter(|_| card_size.width.is_none()) {
        tail.push_str(&format!(",scale=w={w}:h={}{}", size.height_expr(), size.square()));
    }
    // The picture (after `pre`) and the subtitle stream, ready for the tail.
    let inputs = |video: &str| -> String {
        match eye {
            Some((packing, w, h)) => {
                let (a, b) = crops(packing);
                format!(
                    "{video}split[mbl_eye_a][mbl_eye_b];[mbl_eye_a]{a}[mbl_eye_l];[mbl_eye_b]{b}[mbl_eye_r];\
                     [0:{subtitle_stream_index}]{THIN_SUBTITLES},scale={w}:{h},split[mbl_eye_sa][mbl_eye_sb];\
                     [mbl_eye_l][mbl_eye_sa]overlay=eof_action=pass[mbl_eye_ol];\
                     [mbl_eye_r][mbl_eye_sb]overlay=eof_action=pass[mbl_eye_or];"
                )
            }
            // A subtitle is drawn for a picture of its own size, often 1920×1080 for a 4K film or
            // for one without its black bars: as wide as the film, and from its lower edge.
            None => format!(
                "{video}null[mbl_film];[0:{subtitle_stream_index}]{THIN_SUBTITLES}[mbl_thin];\
                 [mbl_thin][mbl_film]scale2ref=w=iw:h=ow/mdar[mbl_sub][mbl_ref];[mbl_ref][mbl_sub]"
            ),
        }
    };
    let mut pre = Vec::new();
    if let Some((format, end)) = on_card {
        tail.push_str(end);
        pre.push(build_video_filter_chain_for_backend(
            backend,
            deinterlace,
            tonemap,
            card_size,
            None,
            None,
            caps,
        )?);
        pre.push(format!("hwdownload,format={format}"));
    } else {
        tail.push_str(",format=yuv420p[vout]");
        if backend == Backend::PiDrmHevc {
            pre.push(PI_HEVC_DOWNLOAD.to_owned());
        }
        if deinterlace {
            pre.push("yadif=mode=send_frame:parity=auto:deint=all".to_owned());
        }
        if tonemap {
            pre.push(software_tonemap_chain());
        }
    }
    let graph = if pre.is_empty() {
        format!("{}{tail}", inputs("[0:v:0]"))
    } else {
        format!("{}{tail}", inputs(&format!("[0:v:0]{}[v0];[v0]", pre.join(","))))
    };
    validate_filter_graph(&graph)?;
    Ok(graph)
}

fn push_video_encoder(
    args: &mut Vec<OsString>,
    backend: Backend,
    codec: VideoCodec,
    max_bitrate: u64,
    segment_secs: u32,
    caps: &FfmpegCaps,
) {
    let bufsize = max_bitrate.saturating_mul(2);
    match backend {
        Backend::Software | Backend::PiDrmDecode | Backend::PiDrmHevc => {
            push_software_video_encoder(args, codec, max_bitrate, segment_secs, caps);
            return;
        }
        Backend::Vaapi => {
            match codec {
                VideoCodec::H264 => push_pair(args, "-c:v", "h264_vaapi"),
                VideoCodec::Hevc => {
                    push_pair(args, "-c:v", "hevc_vaapi");
                    push_pair(args, "-tag:v", "hvc1");
                }
                VideoCodec::Av1 => push_pair(args, "-c:v", "av1_vaapi"),
            }
            push_pair(args, "-b:v", &max_bitrate.to_string());
            push_pair(args, "-maxrate", &max_bitrate.to_string());
            push_pair(args, "-bufsize", &bufsize.to_string());
        }
        Backend::Qsv => {
            match codec {
                VideoCodec::H264 => push_pair(args, "-c:v", "h264_qsv"),
                VideoCodec::Hevc => {
                    push_pair(args, "-c:v", "hevc_qsv");
                    push_pair(args, "-tag:v", "hvc1");
                }
                VideoCodec::Av1 => push_pair(args, "-c:v", "av1_qsv"),
            }
            push_pair(args, "-forced_idr", "1");
            push_pair(args, "-low_power", "1");
            push_pair(args, "-b:v", &max_bitrate.to_string());
            push_pair(args, "-maxrate", &max_bitrate.to_string());
            push_pair(args, "-bufsize", &bufsize.to_string());
        }
        Backend::Nvenc => {
            match codec {
                VideoCodec::H264 => push_pair(args, "-c:v", "h264_nvenc"),
                VideoCodec::Hevc => {
                    push_pair(args, "-c:v", "hevc_nvenc");
                    push_pair(args, "-tag:v", "hvc1");
                }
                VideoCodec::Av1 => push_pair(args, "-c:v", "av1_nvenc"),
            }
            // Without it the forced keyframes are no places to cut, and every segment
            // becomes as long as the encoder's own keyframe interval (10 seconds).
            push_pair(args, "-forced-idr", "1");
            push_pair(args, "-preset", "p4");
            push_pair(args, "-rc", "vbr");
            push_pair(args, "-cq", &caps.crf.to_string());
            push_pair(args, "-b:v", &max_bitrate.to_string());
            push_pair(args, "-maxrate", &max_bitrate.to_string());
            push_pair(args, "-bufsize", &bufsize.to_string());
        }
        Backend::V4l2m2m => {
            push_pair(args, "-c:v", "h264_v4l2m2m");
            push_pair(args, "-num_output_buffers", "32");
            push_pair(args, "-num_capture_buffers", "16");
            push_pair(args, "-b:v", &max_bitrate.to_string());
            push_pair(args, "-maxrate", &max_bitrate.to_string());
            push_pair(args, "-bufsize", &bufsize.to_string());
            push_pair(args, "-pix_fmt", "yuv420p");
        }
        Backend::D3d11Amf => {
            match codec {
                VideoCodec::H264 => push_pair(args, "-c:v", "h264_amf"),
                VideoCodec::Hevc => {
                    push_pair(args, "-c:v", "hevc_amf");
                    push_pair(args, "-tag:v", "hvc1");
                }
                VideoCodec::Av1 => push_pair(args, "-c:v", "av1_amf"),
            }
            push_pair(args, "-forced_idr", "1");
            push_pair(args, "-quality", "balanced");
            push_pair(args, "-rc", "vbr_peak");
            push_pair(args, "-b:v", &max_bitrate.to_string());
            push_pair(args, "-maxrate", &max_bitrate.to_string());
            push_pair(args, "-bufsize", &bufsize.to_string());
        }
    }
    push_pair(args, "-force_key_frames", &format!("expr:gte(t,n_forced*{segment_secs})"));
}

fn push_software_video_encoder(
    args: &mut Vec<OsString>,
    codec: VideoCodec,
    max_bitrate: u64,
    segment_secs: u32,
    caps: &FfmpegCaps,
) {
    let bufsize = max_bitrate.saturating_mul(2);
    match codec {
        VideoCodec::H264 => {
            push_pair(args, "-c:v", "libx264");
            push_pair(args, "-preset", &caps.preset);
            push_pair(args, "-crf", &caps.crf.to_string());
            push_pair(args, "-maxrate", &max_bitrate.to_string());
            push_pair(args, "-bufsize", &bufsize.to_string());
            push_pair(args, "-pix_fmt", "yuv420p");
            push_pair(args, "-sc_threshold", "0");
        }
        VideoCodec::Hevc => {
            push_pair(args, "-c:v", "libx265");
            push_pair(args, "-preset", &caps.preset);
            push_pair(args, "-crf", &caps.crf.to_string());
            push_pair(args, "-maxrate", &max_bitrate.to_string());
            push_pair(args, "-bufsize", &bufsize.to_string());
            push_pair(args, "-pix_fmt", "yuv420p");
            push_pair(args, "-tag:v", "hvc1");
        }
        VideoCodec::Av1 => {
            push_pair(args, "-c:v", "libsvtav1");
            push_pair(args, "-crf", &caps.crf.to_string());
            push_pair(args, "-maxrate", &max_bitrate.to_string());
            push_pair(args, "-bufsize", &bufsize.to_string());
            push_pair(args, "-pix_fmt", "yuv420p");
        }
    }
    push_pair(args, "-force_key_frames", &format!("expr:gte(t,n_forced*{segment_secs})"));
}

fn format_timestamp_ms(ms: u64) -> String {
    let secs = ms / 1000;
    let rem_ms = ms % 1000;
    format!("{secs}.{rem_ms:03}")
}

fn format_input_uri(input: &str) -> String {
    if input.starts_with("http://") || input.starts_with("https://") || input.starts_with("file:") {
        input.to_owned()
    } else {
        format!("file:{input}")
    }
}

fn push_str(args: &mut Vec<OsString>, val: &str) {
    args.push(OsString::from(val));
}

fn push_pair(args: &mut Vec<OsString>, flag: &str, val: &str) {
    args.push(OsString::from(flag));
    args.push(OsString::from(val));
}
