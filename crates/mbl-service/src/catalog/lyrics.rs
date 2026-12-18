//! Song lyrics (M11.1 "synced lyrics"): `.lrc` sidecars and embedded lyric tags.

use std::path::{Path, PathBuf};

use mbl_core::{Actor, Error, ItemId, MediaKind, Result};
use mbl_db::Db;
use mbl_db::repo::items::{self, ItemFilter};
use mbl_db::repo::media;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

const MAX_SIDECAR_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LyricsSource {
    /// `.lrc` file next to the audio file.
    Sidecar,
    /// Lyrics tag embedded in the audio file (read during the scan).
    Embedded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    /// Start time in milliseconds (with `[offset:±ms]` applied).
    pub start_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    /// Start time in milliseconds; absent for unsynced lyrics.
    pub start_ms: Option<u64>,
    pub text: String,
    /// Enhanced LRC word timings (`<mm:ss.xx>`); absent when the line has no word stamps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<LyricWord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LyricsResponse {
    pub item_id: ItemId,
    /// True when every line has a `startMs` (LRC timestamps were present).
    pub synced: bool,
    pub source: LyricsSource,
    pub lines: Vec<LyricLine>,
}

/// Lyrics for a track the caller may access; a sidecar `.lrc` wins over embedded tags.
pub(crate) async fn lyrics_for_item(db: &Db, actor: &Actor, id: ItemId) -> Result<LyricsResponse> {
    let detail =
        items::detail(db, &ItemFilter::for_user(actor), id).await?.ok_or(Error::NotFound)?;
    if detail.kind != MediaKind::Track {
        return Err(Error::NotFound);
    }
    for part in media::parts_for_item(db, id).await? {
        if let Some(text) = read_sidecar(Path::new(&part.path)).await {
            let (synced, lines) = parse_lrc(&text);
            if !lines.is_empty() {
                return Ok(LyricsResponse {
                    item_id: id,
                    synced,
                    source: LyricsSource::Sidecar,
                    lines,
                });
            }
        }
    }
    let embedded = items::embedded_lyrics(db, id).await?;
    let (synced, lines) = embedded.as_deref().map(parse_lrc).unwrap_or_default();
    if lines.is_empty() {
        return Err(Error::NotFound);
    }
    Ok(LyricsResponse { item_id: id, synced, source: LyricsSource::Embedded, lines })
}

fn sidecar_candidates(audio: &Path) -> Vec<PathBuf> {
    ["lrc", "LRC"].iter().map(|ext| audio.with_extension(ext)).collect()
}

async fn read_sidecar(audio: &Path) -> Option<String> {
    for candidate in sidecar_candidates(audio) {
        let Ok(meta) = tokio::fs::metadata(&candidate).await else { continue };
        if !meta.is_file() || meta.len() > MAX_SIDECAR_BYTES {
            continue;
        }
        if let Ok(bytes) = tokio::fs::read(&candidate).await {
            return Some(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_owned());
        }
    }
    None
}

type RawWord = (i64, String);

struct RawTimedLine {
    ms: i64,
    text: String,
    words: Vec<RawWord>,
}

/// Parse LRC text. Returns `(synced, lines)`.
///
/// Supports multiple timestamps per line, `[offset:±ms]`, metadata tags and enhanced word
/// timings (`<mm:ss.xx>`). Text without any timestamps is returned as unsynced lines.
pub fn parse_lrc(text: &str) -> (bool, Vec<LyricLine>) {
    let mut offset_ms: i64 = 0;
    let mut timed: Vec<RawTimedLine> = Vec::new();
    let mut plain: Vec<String> = Vec::new();

    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        let mut is_tag = false;
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let inner = &stripped[..end];
            if let Some(ms) = parse_timestamp(inner) {
                stamps.push(ms);
            } else if let Some((key, value)) = inner.split_once(':') {
                if key.trim().eq_ignore_ascii_case("offset") {
                    offset_ms = value.trim().parse().unwrap_or(0);
                }
                is_tag = true;
            } else {
                break;
            }
            rest = stripped[end + 1..].trim_start();
        }
        let (line, raw_words) = parse_word_timings(rest, stamps.first().copied());
        if !stamps.is_empty() {
            let base = stamps[0];
            for stamp in stamps {
                let delta = stamp - base;
                let words = if raw_words.is_empty() {
                    Vec::new()
                } else {
                    raw_words.iter().map(|(ms, word)| (*ms + delta, word.clone())).collect()
                };
                timed.push(RawTimedLine { ms: stamp, text: line.clone(), words });
            }
        } else if !is_tag && !line.is_empty() {
            plain.push(line);
        }
    }

    if timed.is_empty() {
        return (
            false,
            plain
                .into_iter()
                .map(|text| LyricLine { start_ms: None, text, words: Vec::new() })
                .collect(),
        );
    }
    timed.sort_by_key(|line| line.ms);
    // LRC defines a positive offset as "lyrics appear earlier".
    let lines = timed
        .into_iter()
        .map(|line| LyricLine {
            start_ms: Some(u64::try_from((line.ms - offset_ms).max(0)).unwrap_or(0)),
            text: line.text,
            words: line
                .words
                .into_iter()
                .map(|(word_ms, word)| LyricWord {
                    start_ms: u64::try_from((word_ms - offset_ms).max(0)).unwrap_or(0),
                    text: word,
                })
                .collect(),
        })
        .collect();
    (true, lines)
}

fn parse_timestamp(inner: &str) -> Option<i64> {
    let (min, sec) = inner.trim().split_once(':')?;
    let minutes: i64 = min.parse().ok()?;
    let (whole, frac) = sec.split_once(['.', ':']).unwrap_or((sec, ""));
    if whole.len() != 2 || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seconds: i64 = whole.parse().ok()?;
    if seconds >= 60 || !frac.bytes().all(|b| b.is_ascii_digit()) || frac.len() > 3 {
        return None;
    }
    let frac_ms = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().ok()? * 100,
        2 => frac.parse::<i64>().ok()? * 10,
        _ => frac.parse::<i64>().ok()?,
    };
    Some(minutes * 60_000 + seconds * 1000 + frac_ms)
}

/// Splits enhanced LRC word timings (`<mm:ss.xx>`) out of a line while keeping exact text.
/// Returns `(plain_text, words)` where `words` is empty when no valid word stamps exist.
fn parse_word_timings(text: &str, line_start_ms: Option<i64>) -> (String, Vec<RawWord>) {
    let mut chunks: Vec<(Option<i64>, String)> = Vec::new();
    let mut current_ms: Option<i64> = None;
    let mut current = String::new();
    let mut saw_stamp = false;
    let mut rest = text;

    while let Some(start) = rest.find('<') {
        current.push_str(&rest[..start]);
        match rest[start..].find('>') {
            Some(end) => {
                if let Some(ms) = parse_timestamp(&rest[start + 1..start + end]) {
                    saw_stamp = true;
                    if !current.is_empty() {
                        chunks.push((current_ms, std::mem::take(&mut current)));
                    }
                    current_ms = Some(ms);
                    rest = &rest[start + end + 1..];
                } else {
                    current.push('<');
                    rest = &rest[start + 1..];
                }
            }
            None => {
                current.push('<');
                rest = &rest[start + 1..];
            }
        }
    }
    current.push_str(rest);
    if !current.is_empty() {
        chunks.push((current_ms, current));
    }

    if !saw_stamp {
        let plain = chunks.into_iter().map(|(_, s)| s).collect::<String>().trim().to_owned();
        return (plain, Vec::new());
    }

    let plain: String =
        chunks.iter().map(|(_, s)| s.as_str()).collect::<String>().trim().to_owned();
    let mut words: Vec<(i64, String)> = Vec::new();
    if let Some(fallback_ms) = line_start_ms {
        for (ms_opt, chunk) in chunks {
            let ms = ms_opt.unwrap_or(fallback_ms);
            if chunk.trim().is_empty() {
                if let Some((_, prev)) = words.last_mut() {
                    prev.push_str(&chunk);
                }
            } else {
                words.push((ms, chunk));
            }
        }
        if let Some((_, first)) = words.first_mut() {
            let trimmed = first.trim_start().to_owned();
            *first = trimmed;
        }
        if let Some((_, last)) = words.last_mut() {
            let trimmed = last.trim_end().to_owned();
            *last = trimmed;
        }
    }
    (plain, words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synced_lrc_with_tags_offset_and_repeats() {
        let text = "\u{feff}[ar:Artist]\n[offset:+500]\n[00:12.50][01:02.00]Chorus\n[00:05.3]<00:05.30>First <00:06.00>line\n\n[00:20]Bridge";
        let (synced, lines) = parse_lrc(text.trim_start_matches('\u{feff}'));
        assert!(synced);
        let got: Vec<_> = lines.iter().map(|l| (l.start_ms.unwrap(), l.text.as_str())).collect();
        assert_eq!(
            got,
            vec![(4800, "First line"), (12_000, "Chorus"), (19_500, "Bridge"), (61_500, "Chorus")]
        );
        assert_eq!(
            lines[0].words,
            vec![
                LyricWord { start_ms: 4800, text: "First ".into() },
                LyricWord { start_ms: 5500, text: "line".into() },
            ]
        );
        assert!(lines[1].words.is_empty());
    }

    #[test]
    fn enhanced_lrc_handles_prefix_trailing_stamp_whitespace_and_repeats() {
        let text =
            "[offset:+200]\n[00:10.00][01:10.00]Oh <00:10.50>la <00:11.00> <00:11.50>la<00:12.00>";
        let (synced, lines) = parse_lrc(text);
        assert!(synced);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Oh la  la");
        assert_eq!(
            lines[0].words,
            vec![
                LyricWord { start_ms: 9800, text: "Oh ".into() },
                LyricWord { start_ms: 10_300, text: "la  ".into() },
                LyricWord { start_ms: 11_300, text: "la".into() },
            ]
        );
        // Repeated timestamp shifts word timings by the same delta (+60 s).
        assert_eq!(lines[1].start_ms, Some(69_800));
        assert_eq!(lines[1].words[0].start_ms, 69_800);
        assert_eq!(lines[1].words[1].start_ms, 70_300);
        assert_eq!(lines[1].words[2].start_ms, 71_300);
        let joined: String = lines[0].words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(joined, lines[0].text);
    }

    #[test]
    fn plain_text_is_unsynced() {
        let (synced, lines) = parse_lrc("Hello\n\nWorld <3\n");
        assert!(!synced);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].text, "World <3");
        assert!(lines.iter().all(|l| l.start_ms.is_none() && l.words.is_empty()));
    }

    #[test]
    fn invalid_timestamps_are_text_and_offset_never_goes_negative() {
        let (synced, lines) = parse_lrc("[offset:5000]\n[00:01.00]Early\n[ab:cd]x");
        assert!(synced);
        assert_eq!(
            lines,
            vec![LyricLine { start_ms: Some(0), text: "Early".into(), words: Vec::new() }]
        );
        assert_eq!(parse_timestamp("1:75.00"), None);
        assert_eq!(parse_timestamp("03:04.123"), Some(184_123));
    }

    #[test]
    fn empty_words_are_omitted_from_json() {
        let line = LyricLine { start_ms: Some(1500), text: "Hello".into(), words: Vec::new() };
        let value = serde_json::to_value(line).unwrap();
        assert_eq!(value, serde_json::json!({ "startMs": 1500, "text": "Hello" }));
    }
}
