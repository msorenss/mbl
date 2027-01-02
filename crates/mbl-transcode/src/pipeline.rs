//! Typed FFmpeg transcode pipeline model (IMPLEMENTATION.md Appendix A.8).

use std::str::FromStr;

use camino::Utf8PathBuf;
use mbl_core::video_layout::Packing;
use mbl_core::{Error, Result};
use serde::{Deserialize, Serialize};

/// Complete, typed specification of an FFmpeg transcode or remux job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pipeline {
    pub input: Utf8PathBuf,
    pub start_ms: u64,
    pub video: VideoOp,
    pub audio: AudioOp,
    pub subtitle: SubtitleOp,
    pub output: HlsOutput,
    pub backend: Backend,
}

/// Video stream operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum VideoOp {
    Copy,
    /// Copy HEVC using the hvc1 MP4 sample entry expected by the HLS declaration.
    CopyHevc,
    Encode {
        codec: VideoCodec,
        width: Option<u32>,
        max_bitrate: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_frame_rate: Option<u32>,
        /// Fit display geometry into this box and normalize to square pixels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bounds: Option<(u32, u32)>,
        /// Output height (with square pixels) when it is not the width's own height: a full
        /// side-by-side or over-under 3D picture encoded as half to keep each eye's height.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
        /// Where the eyes of a 3D picture are, so burned-in subtitles go into each eye.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        eyes: Option<Eyes>,
        deinterlace: bool,
        tonemap: bool,
    },
    None,
}

/// The eyes of a stereo 3D picture, for burning subtitles into each of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Eyes {
    pub packing: Packing,
    /// Each eye is squeezed to half in the encoded picture: text is drawn stretched back.
    pub half: bool,
    /// The source picture's size, to fit image subtitles to one eye before overlaying them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<(u32, u32)>,
}

impl VideoOp {
    /// What the server sends for video, e.g. `h264 · 1280 px · 4.0 Mbit/s · 30 fps` or `copy`.
    pub fn describe(&self) -> String {
        match self {
            Self::Copy | Self::CopyHevc => "copy".into(),
            Self::None => "none".into(),
            Self::Encode { codec, width, max_bitrate, max_frame_rate, bounds, tonemap, .. } => {
                let mut parts = vec![codec.as_str().to_string()];
                match (bounds, width) {
                    (Some((w, h)), _) => parts.push(format!("≤ {w}×{h}")),
                    (None, Some(w)) => parts.push(format!("{w} px")),
                    (None, None) => {}
                }
                parts.push(format!("≤ {:.1} Mbit/s", *max_bitrate as f64 / 1_000_000.0));
                if let Some(fps) = max_frame_rate {
                    parts.push(format!("≤ {fps} fps"));
                }
                if *tonemap {
                    parts.push("HDR → SDR".into());
                }
                parts.join(" · ")
            }
        }
    }
}

impl AudioOp {
    /// What the server sends for audio, e.g. `aac · 2 ch · 192 kbit/s` or `copy`.
    pub fn describe(&self) -> String {
        match self {
            Self::None => "none".into(),
            Self::Copy { .. } | Self::CopyAac { .. } => "copy".into(),
            Self::Encode { codec, channels, bitrate, .. }
            | Self::EncodeShifted { codec, channels, bitrate, .. } => {
                format!("{} · {channels} ch · {} kbit/s", codec.as_str(), bitrate / 1000)
            }
        }
    }
}

/// Target video codec for transcoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoCodec {
    H264,
    Hevc,
    Av1,
}

impl VideoCodec {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::Hevc => "hevc",
            Self::Av1 => "av1",
        }
    }
}

impl FromStr for VideoCodec {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "h264" | "avc" | "libx264" => Ok(Self::H264),
            "hevc" | "h265" | "libx265" => Ok(Self::Hevc),
            "av1" | "libsvtav1" => Ok(Self::Av1),
            other => Err(Error::Validation(format!("unsupported video encode codec '{other}'"))),
        }
    }
}

/// Audio stream operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum AudioOp {
    None,
    Copy {
        index: u32,
    },
    /// Copy AAC to MP4/HLS, converting transport ADTS headers to AudioSpecificConfig.
    CopyAac {
        index: u32,
    },
    Encode {
        index: u32,
        codec: AudioCodec,
        channels: u8,
        bitrate: u64,
    },
    /// Signed audio synchronization in milliseconds; positive delays, negative advances.
    EncodeShifted {
        index: u32,
        codec: AudioCodec,
        channels: u8,
        bitrate: u64,
        offset_ms: i64,
    },
}

/// Target audio codec for transcoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioCodec {
    Aac,
    Ac3,
    Opus,
}

impl AudioCodec {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Aac => "aac",
            Self::Ac3 => "ac3",
            Self::Opus => "opus",
        }
    }

    pub const fn ffmpeg_encoder(self) -> &'static str {
        match self {
            Self::Aac => "aac",
            Self::Ac3 => "ac3",
            Self::Opus => "libopus",
        }
    }
}

impl FromStr for AudioCodec {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "aac" => Ok(Self::Aac),
            "ac3" => Ok(Self::Ac3),
            "opus" | "libopus" => Ok(Self::Opus),
            other => Err(Error::Validation(format!("unsupported audio encode codec '{other}'"))),
        }
    }
}

/// Subtitle burn-in operation (`None` when subtitles are off or served as sidecar WebVTT/ASS).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum SubtitleOp {
    None,
    /// Burn a text subtitle stream (`index` is the 0-based subtitle stream ordinal).
    BurnText {
        index: u32,
    },
    /// Burn a standalone, validated text subtitle file.
    BurnTextFile {
        path: Utf8PathBuf,
    },
    /// Burn a bitmap subtitle stream (`index` is the FFmpeg stream index in the input file).
    BurnImage {
        index: u32,
    },
}

/// HLS fMP4 output configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HlsOutput {
    pub dir: Utf8PathBuf,
    pub segment_secs: u32,
    pub start_number: u32,
    pub renditions: Vec<Rendition>,
}

impl HlsOutput {
    /// Target directory for the given rendition (or `self.dir` when `renditions` is empty).
    pub fn rendition_dir(&self, index: usize) -> Utf8PathBuf {
        match self.renditions.get(index) {
            Some(r) if !r.name.is_empty() => self.dir.join(&r.name),
            _ => self.dir.clone(),
        }
    }
}

/// One HLS rendition in an output ladder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rendition {
    pub name: String,
    pub width: Option<u32>,
    pub max_bitrate: u64,
}

/// Hardware or software transcode backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Backend {
    Software,
    Vaapi,
    Qsv,
    Nvenc,
    V4l2m2m,
    PiDrmDecode,
    /// `PiDrmDecode` for an HEVC source: the Pi's HEVC block decodes into DRM frames, which are
    /// downloaded as 8-bit NV12. Letting FFmpeg convert 10-bit SAND frames itself cost a 4K HDR10
    /// title so much time that the first segment was not ready in time.
    PiDrmHevc,
    D3d11Amf,
}

impl Backend {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Software => "software",
            Self::Vaapi => "vaapi",
            Self::Qsv => "qsv",
            Self::Nvenc => "nvenc",
            Self::V4l2m2m => "v4l2m2m",
            Self::PiDrmDecode => "piDrmDecode",
            Self::PiDrmHevc => "piDrmHevc",
            Self::D3d11Amf => "d3d11Amf",
        }
    }

    /// True for full-GPU hardware encode backends that support multi-rendition ABR ladders (M4.13).
    pub const fn is_gpu(self) -> bool {
        matches!(self, Self::Vaapi | Self::Qsv | Self::Nvenc | Self::D3d11Amf)
    }

    /// True for Raspberry Pi specific backends where software tone mapping and ABR ladders are disabled.
    pub const fn is_pi(self) -> bool {
        matches!(self, Self::V4l2m2m | Self::PiDrmDecode | Self::PiDrmHevc)
    }
}

impl FromStr for Backend {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim() {
            "software" | "Software" => Ok(Self::Software),
            "vaapi" | "Vaapi" => Ok(Self::Vaapi),
            "qsv" | "Qsv" => Ok(Self::Qsv),
            "nvenc" | "Nvenc" | "cuda" => Ok(Self::Nvenc),
            "v4l2m2m" | "V4l2m2m" => Ok(Self::V4l2m2m),
            "piDrmDecode" | "PiDrmDecode" | "pi_drm_decode" => Ok(Self::PiDrmDecode),
            "piDrmHevc" | "PiDrmHevc" | "pi_drm_hevc" => Ok(Self::PiDrmHevc),
            "d3d11Amf" | "D3d11Amf" | "d3d11_amf" | "amf" => Ok(Self::D3d11Amf),
            other => Err(Error::Validation(format!("unknown transcode backend '{other}'"))),
        }
    }
}

/// Encoder tuning and capabilities discovered for the active FFmpeg binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegCaps {
    /// x264/x265 preset (default `"veryfast"`).
    pub preset: String,
    /// Constant Rate Factor quality target (default `21`).
    pub crf: u8,
    /// Optional explicit thread count (`-threads`).
    pub threads: Option<u32>,
    /// FFmpeg has `tonemap_cuda`. Without it (Gyan's essentials build on Windows) NVENC
    /// pipelines tone map HDR with zscale on the processor between `hwdownload` and
    /// `hwupload_cuda`.
    #[serde(default = "yes")]
    pub cuda_tonemap: bool,
    /// NVENC without `tonemap_cuda`: tone map with libplacebo (Vulkan) on the card, tried and found to work.
    #[serde(default)]
    pub card_tonemap: bool,
}

fn yes() -> bool {
    true
}

impl Default for FfmpegCaps {
    fn default() -> Self {
        Self {
            preset: "veryfast".to_owned(),
            crf: 21,
            threads: None,
            cuda_tonemap: true,
            card_tonemap: false,
        }
    }
}

impl FfmpegCaps {
    /// Software encoding tuned for the machine. A Raspberry Pi or other ARM board has no video
    /// encoder MBL can use, so every re-encode is x264 on a few slow cores: `superfast` with CRF
    /// 23 keeps up with real time where `veryfast` does not. Measured on a Pi 5 with Frigate
    /// running (30 s of 1080p H.264 scaled to 1280 px): `veryfast` CRF 21 0.91× real time,
    /// 1.79 Mbit/s, PSNR 31.08 dB; `superfast` CRF 23 1.08×, 2.01 Mbit/s, 31.05 dB; `ultrafast`
    /// 1.17× but 2.98 Mbit/s and 30.74 dB. Other machines keep the default.
    pub fn for_profile(profile: mbl_platform::PlatformProfile) -> Self {
        use mbl_platform::PlatformProfile as P;
        match profile {
            P::Pi4 | P::Pi5 | P::GenericArm => {
                Self { preset: "superfast".to_owned(), crf: 23, ..Self::default() }
            }
            P::X86Intel | P::X86Nvidia | P::X86Amd | P::Generic => Self::default(),
        }
    }
}

#[cfg(test)]
mod describe_tests {
    use super::*;

    #[test]
    fn encoder_output_is_described_for_the_statistics() {
        assert_eq!(VideoOp::Copy.describe(), "copy");
        let video = VideoOp::Encode {
            codec: VideoCodec::H264,
            width: Some(1280),
            max_bitrate: 4_000_000,
            max_frame_rate: Some(30),
            bounds: None,
            height: None,
            eyes: None,
            deinterlace: false,
            tonemap: true,
        };
        assert_eq!(video.describe(), "h264 · 1280 px · ≤ 4.0 Mbit/s · ≤ 30 fps · HDR → SDR");
        let audio =
            AudioOp::Encode { index: 1, codec: AudioCodec::Aac, channels: 2, bitrate: 192_000 };
        assert_eq!(audio.describe(), "aac · 2 ch · 192 kbit/s");
        assert_eq!(AudioOp::CopyAac { index: 1 }.describe(), "copy");
    }
}
