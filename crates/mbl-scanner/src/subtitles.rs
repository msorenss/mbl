//! External sidecar subtitle discovery (`Movie.en.srt`, `Movie.en.forced.srt`, `Movie.eng.sdh.srt`).

use std::path::Path;

use mbl_core::StreamKind;
use mbl_probe::StreamInfo;

pub use mbl_parser::sidecar::{SUBTITLE_EXTS, SidecarMeta, parse_sidecar_filename};

/// Discover external sidecar subtitle files sitting alongside `media_path` and build
/// [`StreamInfo`] descriptors numbered starting from `next_stream_index`.
pub fn discover_sidecars(media_path: &Path, next_stream_index: u32) -> Vec<StreamInfo> {
    let Some(parent) = media_path.parent() else {
        return Vec::new();
    };
    let Some(media_stem) = media_path.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };

    let names = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|ft| ft.is_file()))
        .filter_map(|e| Some((e.file_name().to_str()?.to_owned(), e.path().to_str()?.to_owned())));
    sidecar_streams(media_stem, names, next_stream_index)
}

/// [`StreamInfo`] for the files (name, path) that are subtitles of `media_stem`, in path order.
pub fn sidecar_streams(
    media_stem: &str,
    files: impl IntoIterator<Item = (String, String)>,
    next_stream_index: u32,
) -> Vec<StreamInfo> {
    let mut matches: Vec<(String, SidecarMeta)> = files
        .into_iter()
        .filter_map(|(name, path)| Some((path, parse_sidecar_filename(media_stem, &name)?)))
        .collect();
    matches.sort_by(|a, b| a.0.cmp(&b.0));

    matches
        .into_iter()
        .enumerate()
        .map(|(offset, (path_str, meta))| StreamInfo {
            index: next_stream_index.saturating_add(u32::try_from(offset).unwrap_or(0)),
            kind: StreamKind::Subtitle,
            codec: meta.codec,
            profile: None,
            level: None,
            language: meta.language,
            title: if meta.generated {
                Some("Whisper".to_owned())
            } else {
                meta.sdh.then(|| "SDH".to_owned())
            },
            default: meta.default,
            forced: meta.forced,
            external_path: Some(path_str),
            width: None,
            height: None,
            bit_depth: None,
            square_pixels_unrotated: Some(true),
            stereo: None,
            projection: None,
            display_aspect: None,
            frame_rate: None,
            interlaced: false,
            hdr: None,
            channels: None,
            channel_layout: None,
            sample_rate: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn parses_sidecar_filenames() {
        let en = parse_sidecar_filename("Movie", "Movie.en.srt").unwrap();
        assert_eq!(
            en,
            SidecarMeta {
                codec: "srt".into(),
                language: Some("en".into()),
                forced: false,
                default: false,
                sdh: false,
                generated: false,
            }
        );

        let forced = parse_sidecar_filename("Movie", "Movie.en.forced.srt").unwrap();
        assert_eq!(
            forced,
            SidecarMeta {
                codec: "srt".into(),
                language: Some("en".into()),
                forced: true,
                default: false,
                sdh: false,
                generated: false,
            }
        );

        let sdh = parse_sidecar_filename("Movie", "Movie.eng.sdh.srt").unwrap();
        assert_eq!(
            sdh,
            SidecarMeta {
                codec: "srt".into(),
                language: Some("eng".into()),
                forced: false,
                default: false,
                sdh: true,
                generated: false,
            }
        );

        let ass = parse_sidecar_filename("Show - S01E01", "Show - S01E01.jpn.default.ass").unwrap();
        assert_eq!(
            ass,
            SidecarMeta {
                codec: "ass".into(),
                language: Some("jpn".into()),
                forced: false,
                default: true,
                sdh: false,
                generated: false,
            }
        );

        let whisper = parse_sidecar_filename("Movie", "Movie.sv.whisper.srt").unwrap();
        assert_eq!(whisper.language.as_deref(), Some("sv"));
        assert!(whisper.generated);

        assert!(parse_sidecar_filename("Movie", "OtherMovie.en.srt").is_none());
        assert!(parse_sidecar_filename("Movie", "Movie.mkv").is_none());
    }

    #[test]
    fn discovers_sidecars_in_directory() {
        let dir = tempfile::tempdir().unwrap();
        let movie = dir.path().join("Heat (1995).mkv");
        std::fs::write(&movie, b"video").unwrap();
        std::fs::write(
            dir.path().join("Heat (1995).en.srt"),
            b"1\n00:00:01,000 --> 00:00:02,000\nHi\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("Heat (1995).en.forced.srt"),
            b"1\n00:00:01,000 --> 00:00:02,000\nForced\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("Heat (1995).eng.sdh.srt"),
            b"1\n00:00:01,000 --> 00:00:02,000\n[doorbell]\n",
        )
        .unwrap();

        let streams = discover_sidecars(&movie, 2);
        assert_eq!(streams.len(), 3);

        assert_eq!(streams[0].index, 2);
        assert_eq!(streams[0].language.as_deref(), Some("en"));
        assert!(streams[0].forced);
        assert!(
            streams[0]
                .external_path
                .as_ref()
                .unwrap()
                .as_str()
                .ends_with("Heat (1995).en.forced.srt")
        );

        assert_eq!(streams[1].index, 3);
        assert_eq!(streams[1].language.as_deref(), Some("en"));
        assert!(!streams[1].forced);
        assert!(
            streams[1].external_path.as_ref().unwrap().as_str().ends_with("Heat (1995).en.srt")
        );

        assert_eq!(streams[2].index, 4);
        assert_eq!(streams[2].language.as_deref(), Some("eng"));
        assert_eq!(streams[2].title.as_deref(), Some("SDH"));
        assert!(
            streams[2]
                .external_path
                .as_ref()
                .unwrap()
                .as_str()
                .ends_with("Heat (1995).eng.sdh.srt")
        );
    }
}
