//! Mapping from raw `ffprobe -of json` output to [`MediaInfo`].

use std::collections::HashMap;

use mbl_core::{Error, Result, StreamKind};
use serde::Deserialize;
use serde_json::Value;

use mbl_core::video_layout::{Packing, Projection};

use crate::model::{Chapter, HdrKind, MediaInfo, StreamInfo};

#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    streams: Vec<RawStream>,
    #[serde(default)]
    chapters: Vec<RawChapter>,
    format: Option<RawFormat>,
}

#[derive(Deserialize)]
struct RawFormat {
    format_name: Option<String>,
    duration: Option<String>,
    size: Option<String>,
    bit_rate: Option<String>,
    #[serde(default)]
    tags: HashMap<String, Value>,
}

#[derive(Deserialize)]
struct RawChapter {
    start_time: Option<String>,
    end_time: Option<String>,
    #[serde(default)]
    tags: HashMap<String, Value>,
}

#[derive(Deserialize)]
struct RawStream {
    index: u32,
    codec_type: Option<String>,
    codec_name: Option<String>,
    profile: Option<String>,
    level: Option<i32>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<String>,
    sample_aspect_ratio: Option<String>,
    bits_per_raw_sample: Option<String>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    field_order: Option<String>,
    color_transfer: Option<String>,
    channels: Option<u8>,
    channel_layout: Option<String>,
    sample_rate: Option<String>,
    #[serde(default)]
    disposition: HashMap<String, i64>,
    #[serde(default)]
    tags: HashMap<String, Value>,
    #[serde(default)]
    side_data_list: Vec<Value>,
}

fn tag(tags: &HashMap<String, Value>, key: &str) -> Option<String> {
    tags.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, v)| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

fn secs_to_ms(s: Option<&str>) -> Option<u64> {
    let secs: f64 = s?.trim().parse().ok()?;
    (secs.is_finite() && secs >= 0.0).then(|| (secs * 1000.0).round() as u64)
}

fn parse_rate(s: Option<&str>) -> Option<f32> {
    let (n, d) = s?.split_once('/')?;
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    (n > 0.0 && d > 0.0).then(|| ((n / d) * 1000.0).round() as f32 / 1000.0)
}

fn bit_depth(raw: &RawStream) -> Option<u8> {
    if let Some(b) = raw.bits_per_raw_sample.as_deref().and_then(|b| b.parse::<u8>().ok()) {
        return Some(b);
    }
    let pix = raw.pix_fmt.as_deref()?;
    Some(if pix.contains("12") {
        12
    } else if pix.contains("10") {
        10
    } else {
        8
    })
}

fn hdr(raw: &RawStream) -> Option<HdrKind> {
    let side_type =
        |v: &Value| v.get("side_data_type").and_then(Value::as_str).unwrap_or_default().to_owned();
    if let Some(dv) = raw.side_data_list.iter().find(|v| side_type(v).contains("DOVI")) {
        let field = |k: &str| dv.get(k).and_then(Value::as_u64).and_then(|n| u8::try_from(n).ok());
        return Some(HdrKind::DolbyVision {
            profile: field("dv_profile").unwrap_or(0),
            compat_id: field("dv_bl_signal_compatibility_id").unwrap_or(0),
        });
    }
    match raw.color_transfer.as_deref() {
        Some("smpte2084") => {
            let plus = raw.side_data_list.iter().any(|v| side_type(v).contains("2094-40"));
            Some(if plus { HdrKind::Hdr10Plus } else { HdrKind::Hdr10 })
        }
        Some("arib-std-b67") => Some(HdrKind::Hlg),
        _ => None,
    }
}

fn side_data<'a>(raw: &'a RawStream, kind: &str) -> Option<&'a Value> {
    raw.side_data_list.iter().find(|v| {
        v.get("side_data_type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case(kind))
    })
}

/// Stereo packing from `Stereo 3D` side data or, failing that, Matroska's `stereo_mode` tag.
/// Frame-sequential, checkerboard and interleaved packings are left out: headsets cannot split
/// them, so they play as ordinary video.
fn stereo(raw: &RawStream) -> Option<Packing> {
    let from_side_data = side_data(raw, "Stereo 3D")
        .and_then(|v| v.get("type"))
        .and_then(Value::as_str)
        .and_then(|t| match t {
            t if t.starts_with("side by side") => Some(Packing::SideBySide),
            "top and bottom" => Some(Packing::TopBottom),
            _ => None,
        });
    from_side_data.or_else(|| match tag(&raw.tags, "stereo_mode")?.as_str() {
        "left_right" | "right_left" => Some(Packing::SideBySide),
        "top_bottom" | "bottom_top" => Some(Packing::TopBottom),
        _ => None,
    })
}

/// 180°/360° from `Spherical Mapping` side data. Equirectangular is 360° unless it is the
/// "half" kind or its bounds crop away about half of the width (VR180). Cube maps and fish-eye
/// pictures are left out.
fn projection(raw: &RawStream) -> Option<Projection> {
    let v = side_data(raw, "Spherical Mapping")?;
    match v.get("projection").and_then(Value::as_str)? {
        "equirectangular" => Some(Projection::Equirect360),
        "half equirectangular" => Some(Projection::Equirect180),
        "tiled equirectangular" => {
            let bound = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0) as f64;
            let shown = 1.0 - (bound("bound_left") + bound("bound_right")) / 4_294_967_296.0;
            Some(if shown <= 0.6 { Projection::Equirect180 } else { Projection::Equirect360 })
        }
        _ => None,
    }
}

fn display_aspect(raw: &RawStream) -> Option<f32> {
    let (w, h) = (f64::from(raw.width?), f64::from(raw.height.filter(|h| *h > 0)?));
    let sar = raw
        .sample_aspect_ratio
        .as_deref()
        .and_then(|s| s.split_once(':'))
        .and_then(|(n, d)| Some((n.parse::<f64>().ok()?, d.parse::<f64>().ok()?)))
        .filter(|(n, d)| *n > 0.0 && *d > 0.0)
        .map_or(1.0, |(n, d)| n / d);
    let aspect = w * sar / h;
    aspect.is_finite().then(|| (aspect * 1000.0).round() as f32 / 1000.0)
}

fn stream(raw: RawStream) -> Option<StreamInfo> {
    let attached_pic = raw.disposition.get("attached_pic") == Some(&1);
    let kind = match raw.codec_type.as_deref()? {
        "video" if attached_pic => StreamKind::Attachment,
        "video" => StreamKind::Video,
        "audio" => StreamKind::Audio,
        "subtitle" => StreamKind::Subtitle,
        "attachment" => StreamKind::Attachment,
        _ => return None,
    };
    let is_video = kind == StreamKind::Video;
    let is_audio = kind == StreamKind::Audio;
    Some(StreamInfo {
        index: raw.index,
        kind,
        codec: raw.codec_name.clone().unwrap_or_else(|| "unknown".into()),
        profile: raw.profile.clone(),
        level: raw.level.filter(|l| is_video && *l > 0),
        language: tag(&raw.tags, "language").filter(|l| l != "und"),
        title: tag(&raw.tags, "title"),
        default: raw.disposition.get("default") == Some(&1),
        forced: raw.disposition.get("forced") == Some(&1),
        external_path: None,
        width: raw.width.filter(|_| is_video),
        height: raw.height.filter(|_| is_video),
        bit_depth: if is_video { bit_depth(&raw) } else { None },
        square_pixels_unrotated: Some(
            raw.sample_aspect_ratio.as_deref().is_none_or(|sar| sar == "1:1")
                && tag(&raw.tags, "rotate").is_none_or(|v| {
                    v.parse::<f64>().is_ok_and(|n| n.is_finite() && n % 360.0 == 0.0)
                })
                && raw.side_data_list.iter().all(|s| {
                    s.get("rotation").is_none_or(|r| {
                        r.as_f64().is_some_and(|n| n.is_finite() && n % 360.0 == 0.0)
                    })
                }),
        ),
        frame_rate: if is_video {
            parse_rate(raw.avg_frame_rate.as_deref())
                .or_else(|| parse_rate(raw.r_frame_rate.as_deref()))
        } else {
            None
        },
        stereo: if is_video { stereo(&raw) } else { None },
        projection: if is_video { projection(&raw) } else { None },
        display_aspect: if is_video { display_aspect(&raw) } else { None },
        interlaced: is_video
            && matches!(raw.field_order.as_deref(), Some("tt" | "bb" | "tb" | "bt")),
        hdr: if is_video { hdr(&raw) } else { None },
        channels: raw.channels.filter(|_| is_audio),
        channel_layout: raw.channel_layout.filter(|_| is_audio),
        sample_rate: raw.sample_rate.as_deref().and_then(|s| s.parse().ok()).filter(|_| is_audio),
    })
}

/// Parse `ffprobe -show_format -show_streams -show_chapters -of json` output.
pub fn parse_ffprobe_json(bytes: &[u8]) -> Result<MediaInfo> {
    let raw: Raw = serde_json::from_slice(bytes)
        .map_err(|e| Error::Validation(format!("unreadable ffprobe output: {e}")))?;
    let format = raw
        .format
        .ok_or_else(|| Error::Validation("ffprobe output has no format section".into()))?;
    let mut tags = clean_tags(&format.tags);
    // Ogg keeps Vorbis/Opus comments (title, artist, ...) on the audio stream, not the
    // container: fill what the container lacks from the first audio stream.
    let container = format.format_name.as_deref().unwrap_or_default();
    if container.split(',').any(|f| f == "ogg")
        && let Some(audio) = raw.streams.iter().find(|st| st.codec_type.as_deref() == Some("audio"))
    {
        for (key, value) in clean_tags(&audio.tags) {
            tags.entry(key).or_insert(value);
        }
    }
    let chapters = raw
        .chapters
        .into_iter()
        .filter_map(|c| {
            Some(Chapter {
                start_ms: secs_to_ms(c.start_time.as_deref())?,
                end_ms: secs_to_ms(c.end_time.as_deref())?,
                title: tag(&c.tags, "title"),
            })
        })
        .collect();
    Ok(MediaInfo {
        container: format.format_name.unwrap_or_default(),
        duration_ms: secs_to_ms(format.duration.as_deref()).unwrap_or(0),
        bitrate: format.bit_rate.as_deref().and_then(|b| b.parse().ok()),
        size: format.size.as_deref().and_then(|s| s.parse().ok()).unwrap_or(0),
        streams: raw.streams.into_iter().filter_map(stream).collect(),
        chapters,
        tags,
    })
}

/// Tags with lowercase keys and trimmed, non-empty values.
fn clean_tags(tags: &HashMap<String, Value>) -> std::collections::BTreeMap<String, String> {
    tags.iter()
        .filter_map(|(k, v)| Some((k.to_lowercase(), v.as_str()?.trim().to_owned())))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ogg_comments_on_the_audio_stream_are_the_files_tags() {
        let json = br#"{"format": {"format_name": "ogg", "duration": "194.9", "size": "100",
              "tags": {"comment": "from the container"}},
            "streams": [
              {"index": 0, "codec_type": "audio", "codec_name": "vorbis",
               "tags": {"ARTIST": "Silver Note", "TITLE": "Chasing Marks", "DATE": "2015",
                        "COMMENT": "from the stream"}},
              {"index": 1, "codec_type": "video", "codec_name": "png", "tags": {"comment": "Cover (front)"}}]}"#;
        let info = parse_ffprobe_json(json).unwrap();
        assert_eq!(info.tags.get("title").map(String::as_str), Some("Chasing Marks"));
        assert_eq!(info.tags.get("artist").map(String::as_str), Some("Silver Note"));
        assert_eq!(info.tags.get("date").map(String::as_str), Some("2015"));
        // The container's own tag wins.
        assert_eq!(info.tags.get("comment").map(String::as_str), Some("from the container"));

        // Not for other containers: a film's audio track title is not the film's title.
        let mkv = br#"{"format": {"format_name": "matroska,webm", "duration": "10", "size": "1"},
            "streams": [{"index": 0, "codec_type": "audio", "codec_name": "aac",
                         "tags": {"title": "English 5.1"}}]}"#;
        assert!(parse_ffprobe_json(mkv).unwrap().tags.is_empty());
    }

    #[test]
    fn rates_and_times() {
        assert_eq!(parse_rate(Some("24000/1001")), Some(23.976));
        assert_eq!(parse_rate(Some("0/0")), None);
        assert_eq!(secs_to_ms(Some("7380.5")), Some(7_380_500));
        assert_eq!(secs_to_ms(Some("N/A")), None);
    }

    fn video(side_data: &str, tags: &str, size: &str) -> StreamInfo {
        let json = format!(
            r#"{{"format": {{"format_name": "matroska"}}, "streams": [{{"index": 0,
            "codec_type": "video", "codec_name": "h264", {size},
            "side_data_list": [{side_data}], "tags": {{{tags}}}}}]}}"#
        );
        parse_ffprobe_json(json.as_bytes()).unwrap().streams.remove(0)
    }

    #[test]
    fn stereo_and_spherical_side_data() {
        let s = video(
            r#"{"side_data_type": "Stereo 3D", "type": "side by side", "inverted": 0}"#,
            "",
            r#""width": 1920, "height": 1080, "sample_aspect_ratio": "2:1""#,
        );
        assert_eq!(s.stereo, Some(Packing::SideBySide));
        assert_eq!(s.display_aspect, Some(3.556));
        assert_eq!(s.projection, None);
        let s = video(
            r#"{"side_data_type": "Stereo 3D", "type": "top and bottom"},
               {"side_data_type": "Spherical Mapping", "projection": "equirectangular",
                "yaw": 0, "pitch": 0, "roll": 0}"#,
            "",
            r#""width": 3840, "height": 3840"#,
        );
        assert_eq!(
            (s.stereo, s.projection),
            (Some(Packing::TopBottom), Some(Projection::Equirect360))
        );
        // VR180: tiled equirectangular with a quarter cropped away on each side.
        let s = video(
            r#"{"side_data_type": "Spherical Mapping", "projection": "tiled equirectangular",
                "bound_left": 1073741824, "bound_top": 0, "bound_right": 1073741824,
                "bound_bottom": 0}"#,
            "",
            r#""width": 5760, "height": 2880"#,
        );
        assert_eq!(s.projection, Some(Projection::Equirect180));
        let s = video(
            r#"{"side_data_type": "Spherical Mapping", "projection": "half equirectangular"}"#,
            "",
            r#""width": 4096, "height": 2048"#,
        );
        assert_eq!(s.projection, Some(Projection::Equirect180));
        // Packings a headset cannot split, cube maps, and no metadata at all.
        let s = video(
            r#"{"side_data_type": "Stereo 3D", "type": "frame alternate"},
               {"side_data_type": "Spherical Mapping", "projection": "cubemap"}"#,
            "",
            r#""width": 1920, "height": 1080"#,
        );
        assert_eq!((s.stereo, s.projection), (None, None));
        // Matroska's tag alone.
        let s = video("", r#""stereo_mode": "top_bottom""#, r#""width": 1920, "height": 1080"#);
        assert_eq!(s.stereo, Some(Packing::TopBottom));
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_ffprobe_json(b"not json").is_err());
        assert!(parse_ffprobe_json(b"{}").is_err());
    }
}
