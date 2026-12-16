use mbl_core::StreamKind;
use mbl_core::video_layout::{self, Packing, Projection, StereoMode};
use serde::{Deserialize, Serialize};

/// Normalized result of probing one media file. Stored as JSON in `media_parts.probe`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    pub container: String,
    pub duration_ms: u64,
    pub bitrate: Option<u64>,
    pub size: u64,
    pub streams: Vec<StreamInfo>,
    pub chapters: Vec<Chapter>,
    /// Container-level tags with lowercase keys (artist, album, title, track, date, ...).
    #[serde(default)]
    pub tags: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamInfo {
    pub index: u32,
    pub kind: StreamKind,
    pub codec: String,
    pub profile: Option<String>,
    pub level: Option<i32>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub default: bool,
    pub forced: bool,
    /// Set for sidecar subtitle files found next to the media file.
    pub external_path: Option<String>,
    // video
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bit_depth: Option<u8>,
    pub frame_rate: Option<f32>,
    /// None for cached probes predating geometry verification.
    #[serde(default)]
    pub square_pixels_unrotated: Option<bool>,
    /// Stereo 3D packing from the file's metadata (`Stereo 3D` side data, Matroska
    /// `stereo_mode`); None when it says nothing (or the probe is older than this field).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stereo: Option<Packing>,
    /// 180°/360° mapping from the file's `Spherical Mapping` side data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection: Option<Projection>,
    /// Shown width over height, counting the sample aspect ratio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_aspect: Option<f32>,
    pub interlaced: bool,
    pub hdr: Option<HdrKind>,
    // audio
    pub channels: Option<u8>,
    pub channel_layout: Option<String>,
    pub sample_rate: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum HdrKind {
    Hdr10,
    Hdr10Plus,
    Hlg,
    DolbyVision { profile: u8, compat_id: u8 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub start_ms: u64,
    pub end_ms: u64,
    pub title: Option<String>,
}

impl StreamInfo {
    /// The stereo and 180°/360° layout to report for this video stream in the file at `path`:
    /// the stream's own metadata first, then tags in the file name.
    pub fn layout(&self, path: &str) -> (StereoMode, Projection) {
        let aspect = self.display_aspect.map(f64::from).or_else(|| {
            let (w, h) = (self.width?, self.height.filter(|h| *h > 0)?);
            Some(f64::from(w) / f64::from(h))
        });
        video_layout::resolve(self.stereo, self.projection, path, aspect)
    }
}

impl MediaInfo {
    pub fn streams_of(&self, kind: StreamKind) -> impl Iterator<Item = &StreamInfo> {
        self.streams.iter().filter(move |s| s.kind == kind)
    }

    /// The default video stream, or the first one.
    pub fn primary_video(&self) -> Option<&StreamInfo> {
        let mut videos = self.streams_of(StreamKind::Video);
        let first = videos.next()?;
        Some(std::iter::once(first).chain(videos).find(|s| s.default).unwrap_or(first))
    }
}
