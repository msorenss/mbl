//! UltraStar karaoke files (`.txt` next to the audio): every syllable with its time, length
//! and pitch, golden and freestyle notes, line breaks and duets. Karaoke uses them for pitch
//! bars (and later scores); their syllables also make word-timed lyrics.
//!
//! Format: header lines `#KEY:value` (`#BPM`, `#GAP` in ms, `#RELATIVE`, `#MP3`/`#AUDIO`,
//! `#P1`/`#DUETSINGERP1` names), then notes `<kind> <beat> <length> <pitch> <syllable>` with kind
//! `:` normal, `*` golden, `F` freestyle, `R` rap, `G` golden rap; `- <beat> [<next>]` ends a line;
//! `P1`/`P2` switch singer in duets (`P3`: both sing); `E` ends the song. A beat lasts `60 / (BPM × 4)` seconds.

use std::path::Path;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::lyrics::{LyricLine, LyricWord};

const MAX_NOTES: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum NoteKind {
    Normal,
    /// Worth double points.
    Golden,
    /// Sung freely: shown, never scored.
    Freestyle,
    /// Spoken in rhythm: timing counts, pitch does not.
    Rap,
    RapGolden,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeNote {
    pub start_ms: u64,
    pub duration_ms: u64,
    /// Semitones; 0 is middle C (C4) in UltraStar files, so MIDI = pitch + 60.
    pub pitch: i32,
    /// The syllable with its spaces as written (a word ends where a space follows).
    pub text: String,
    pub kind: NoteKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeLine {
    pub start_ms: u64,
    pub end_ms: u64,
    pub notes: Vec<KaraokeNote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeVoice {
    /// The singer's name in a duet (`#P1:`), when the file gives one.
    pub name: Option<String>,
    pub lines: Vec<KaraokeLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeSong {
    /// The track; 0 for a song played from a site (see `songKey`).
    pub item_id: mbl_core::ItemId,
    /// The online song (`youtube:<id>`) these notes are for, instead of a track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    /// One voice, or two for a duet.
    pub voices: Vec<KaraokeVoice>,
    /// Lowest and highest pitch in the song, for drawing.
    pub min_pitch: i32,
    pub max_pitch: i32,
    /// The notes were found in the vocals separated by HTDemucs, not read from a file: they
    /// have no syllables.
    #[serde(default)]
    pub from_vocals: bool,
    /// MBL made the notes and laid the words on them itself: they may be wrong, and any
    /// points are no high score. Left out for a file someone made.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub made_with_ai: bool,
    /// The notes are shown but give no points.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_points: bool,
}

impl KaraokeSong {
    /// Moves every note `semitones` up, for music played in another key.
    pub(crate) fn transpose(&mut self, semitones: i32) {
        for note in self.voices.iter_mut().flat_map(|v| &mut v.lines).flat_map(|l| &mut l.notes) {
            note.pitch += semitones;
        }
        self.min_pitch += semitones;
        self.max_pitch += semitones;
    }
}

/// The parsed file, before it is tied to an item.
#[derive(Debug, Clone, PartialEq)]
pub struct UltraStar {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub audio: Option<String>,
    pub voices: Vec<KaraokeVoice>,
}

impl UltraStar {
    /// The song as word-timed lyrics (each syllable a "word"): every singer's lines in the
    /// order they are sung, once where a duet's singers sing the same line together.
    pub fn lyric_lines(&self) -> Vec<LyricLine> {
        let mut sung: Vec<&KaraokeLine> = self.voices.iter().flat_map(|v| &v.lines).collect();
        sung.sort_by_key(|line| line.start_ms);
        let mut lines: Vec<LyricLine> = Vec::new();
        for line in sung
            .into_iter()
            .map(|line| LyricLine {
                start_ms: Some(line.start_ms),
                text: line
                    .notes
                    .iter()
                    .map(|n| n.text.as_str())
                    .collect::<String>()
                    .trim()
                    .to_owned(),
                words: line
                    .notes
                    .iter()
                    .map(|n| LyricWord { start_ms: n.start_ms, text: n.text.clone() })
                    .collect(),
            })
            .filter(|line| !line.text.is_empty())
        {
            let together = lines.iter().rev().take(2).any(|before| {
                before.text.eq_ignore_ascii_case(&line.text)
                    && line.start_ms.unwrap_or(0).abs_diff(before.start_ms.unwrap_or(0)) < 500
            });
            if !together {
                lines.push(line);
            }
        }
        lines
    }

    /// The notes with a pitch, of every singer, for matching them with a recording.
    pub fn sung_notes(&self) -> Vec<mbl_analysis::melody::MelodyNote> {
        self.voices
            .iter()
            .flat_map(|v| &v.lines)
            .flat_map(|l| &l.notes)
            .filter(|n| matches!(n.kind, NoteKind::Normal | NoteKind::Golden))
            .map(|n| mbl_analysis::melody::MelodyNote {
                start_ms: n.start_ms,
                duration_ms: n.duration_ms,
                midi: n.pitch.saturating_add(60),
            })
            .collect()
    }

    pub fn song(&self, item_id: mbl_core::ItemId) -> KaraokeSong {
        let pitches = || {
            self.voices
                .iter()
                .flat_map(|v| &v.lines)
                .flat_map(|l| &l.notes)
                .filter(|n| {
                    !matches!(n.kind, NoteKind::Freestyle | NoteKind::Rap | NoteKind::RapGolden)
                })
                .map(|n| n.pitch)
        };
        KaraokeSong {
            item_id,
            song_key: None,
            voices: self.voices.clone(),
            min_pitch: pitches().min().unwrap_or(0),
            max_pitch: pitches().max().unwrap_or(0),
            from_vocals: false,
            made_with_ai: false,
            no_points: false,
        }
    }
}

pub use mbl_parser::ultrastar::decode;

fn number(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    value.is_finite().then_some(value)
}

/// Parses an UltraStar file. `None` when it has no BPM or no notes (not an UltraStar file).
pub fn parse(text: &str) -> Option<UltraStar> {
    let mut title = None;
    let mut artist = None;
    let mut audio = None;
    let mut bpm = None;
    let mut gap_ms = 0.0;
    let mut relative = false;
    let mut names: [Option<String>; 2] = [None, None];

    let mut voices: Vec<Vec<KaraokeLine>> = vec![Vec::new()];
    // Who sings: the first singer, the second, or both.
    let mut singers: &[usize] = &[0];
    let mut current: Vec<KaraokeNote> = Vec::new();
    let mut line_base = 0.0; // beats, for #RELATIVE files
    let mut notes = 0usize;

    let flush = |current: &mut Vec<KaraokeNote>,
                 voices: &mut [Vec<KaraokeLine>],
                 singers: &[usize]| {
        if current.is_empty() {
            return;
        }
        let start_ms = current[0].start_ms;
        let end_ms = current.iter().map(|n| n.start_ms + n.duration_ms).max().unwrap_or(start_ms);
        let line = KaraokeLine { start_ms, end_ms, notes: std::mem::take(current) };
        for &singer in singers {
            voices[singer].push(line.clone());
        }
    };

    for raw in text.trim_start_matches('\u{feff}').lines() {
        let line = raw.trim_end_matches(['\r', '\n']);
        if let Some(header) = line.strip_prefix('#') {
            let Some((key, value)) = header.split_once(':') else { continue };
            let value = value.trim();
            match key.trim().to_ascii_uppercase().as_str() {
                "TITLE" => title = Some(value.to_owned()),
                "ARTIST" => artist = Some(value.to_owned()),
                "MP3" | "AUDIO" => audio = Some(value.to_owned()),
                "BPM" => bpm = number(value).filter(|b| *b > 0.0),
                "GAP" => gap_ms = number(value).unwrap_or(0.0),
                "RELATIVE" => relative = value.eq_ignore_ascii_case("yes"),
                "P1" | "DUETSINGERP1" => names[0] = Some(value.to_owned()),
                "P2" | "DUETSINGERP2" => names[1] = Some(value.to_owned()),
                _ => {}
            }
            continue;
        }
        let trimmed = line.trim_start();
        let Some(tag) = trimmed.chars().next() else { continue };
        // Notes before a BPM cannot be timed: not a usable file. Anything else is skipped.
        let Some(bpm) = bpm else {
            if matches!(tag, ':' | '*' | 'F' | 'R' | 'G') {
                return None;
            }
            continue;
        };
        // One beat in ms: UltraStar counts quarter beats.
        let beat_ms = 60_000.0 / (bpm * 4.0);
        let at = |beat: f64| (gap_ms + beat * beat_ms).max(0.0).round() as u64;
        match tag {
            'E' => break,
            'P' => {
                flush(&mut current, &mut voices, singers);
                singers = match trimmed[1..].trim().chars().next() {
                    Some('2') => &[1],
                    Some('3') => &[0, 1],
                    _ => &[0],
                };
                if singers.contains(&1) && voices.len() < 2 {
                    voices.push(Vec::new());
                }
                line_base = 0.0;
            }
            '-' => {
                flush(&mut current, &mut voices, singers);
                let mut fields = trimmed[1..].split_whitespace().filter_map(number);
                if relative {
                    let first = fields.next().unwrap_or(0.0);
                    line_base += fields.next().unwrap_or(first);
                }
            }
            ':' | '*' | 'F' | 'R' | 'G' => {
                let rest = &trimmed[1..];
                // Three numbers, then the syllable (which may start with a space).
                let mut parts = rest.trim_start().splitn(4, ' ');
                let (Some(beat), Some(length), Some(pitch)) = (
                    parts.next().and_then(number),
                    parts.next().and_then(number),
                    parts.next().and_then(|p| p.trim().parse::<i32>().ok()),
                ) else {
                    continue;
                };
                notes += 1;
                if notes > MAX_NOTES {
                    break;
                }
                let syllable = parts.next().unwrap_or("").replace('~', "");
                let beat = beat + if relative { line_base } else { 0.0 };
                let start_ms = at(beat);
                current.push(KaraokeNote {
                    start_ms,
                    duration_ms: at(beat + length.max(0.0)).saturating_sub(start_ms),
                    pitch,
                    text: syllable,
                    kind: match tag {
                        '*' => NoteKind::Golden,
                        'F' => NoteKind::Freestyle,
                        'R' => NoteKind::Rap,
                        'G' => NoteKind::RapGolden,
                        _ => NoteKind::Normal,
                    },
                });
            }
            _ => {}
        }
    }
    flush(&mut current, &mut voices, singers);
    if notes == 0 {
        return None;
    }
    let voices = voices
        .into_iter()
        .zip(names.into_iter().chain(std::iter::repeat(None)))
        .filter(|(lines, _)| !lines.is_empty())
        .map(|(mut lines, name)| {
            lines.sort_by_key(|l| l.start_ms);
            KaraokeVoice { name, lines }
        })
        .collect();
    Some(UltraStar { title, artist, audio, voices })
}

/// UltraStar files that may belong to `audio`: same name with `.txt`, or any `.txt` in the
/// folder whose `#MP3`/`#AUDIO` names this file.
pub async fn find_for(audio: &Path) -> Option<UltraStar> {
    let audio = audio.to_owned();
    let (_, text) = tokio::task::spawn_blocking(move || mbl_parser::ultrastar::find_file(&audio))
        .await
        .ok()??;
    parse(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made-up song: 240 BPM → one beat is 62.5 ms; GAP 1000 ms.
    const SONG: &str = "\u{feff}#TITLE:Test Song\n#ARTIST:Nobody\n#MP3:test.mp3\n#BPM:240\n#GAP:1000\n\
: 0 4 5 La\n: 4 4 7  la\n* 8 8 9  lu\n- 20\nF 24 4 0 Hey\nR 28 4 0  ho\n: 32 2 -3  lo~\nE\n: 99 1 1 ignored\n";

    #[test]
    fn notes_lines_and_times() {
        let song = parse(SONG).expect("parses");
        assert_eq!(song.title.as_deref(), Some("Test Song"));
        assert_eq!(song.audio.as_deref(), Some("test.mp3"));
        assert_eq!(song.voices.len(), 1);
        let lines = &song.voices[0].lines;
        assert_eq!(lines.len(), 2);
        let first = &lines[0];
        assert_eq!((first.start_ms, first.end_ms), (1000, 2000));
        assert_eq!(first.notes[1].start_ms, 1250);
        assert_eq!(first.notes[1].text, " la");
        assert_eq!(first.notes[2].kind, NoteKind::Golden);
        assert_eq!(first.notes[2].duration_ms, 500);
        let second = &lines[1];
        assert_eq!(second.notes[0].kind, NoteKind::Freestyle);
        assert_eq!(second.notes[1].kind, NoteKind::Rap);
        // "~" continues a syllable and is not shown.
        assert_eq!(second.notes[2].text, " lo");
        // Freestyle and rap pitches do not count for the range.
        let karaoke = song.song(mbl_core::ItemId(7));
        assert_eq!((karaoke.min_pitch, karaoke.max_pitch), (-3, 9));
    }

    #[test]
    fn syllables_become_word_timed_lyrics() {
        let lines = parse(SONG).expect("parses").lyric_lines();
        assert_eq!(lines[0].text, "La la lu");
        assert_eq!(lines[0].start_ms, Some(1000));
        assert_eq!(lines[0].words.len(), 3);
        assert_eq!(lines[1].text, "Hey ho lo");
    }

    #[test]
    fn duets_relative_beats_and_decimal_bpm() {
        let text = "#BPM:120,5\n#GAP:0\n#RELATIVE:YES\n#P1:Ann\n#P2:Bo\nP1\n: 0 2 0 a\n- 4 8\n: 0 2 2 b\nP2\n: 2 2 4 c\nE";
        let song = parse(text).expect("parses");
        assert_eq!(song.voices.len(), 2);
        assert_eq!(song.voices[0].name.as_deref(), Some("Ann"));
        assert_eq!(song.voices[1].name.as_deref(), Some("Bo"));
        // Second line of P1 starts 8 beats in: 8 × 60000 / 482 ≈ 996 ms.
        assert_eq!(song.voices[0].lines[1].start_ms, 996);
        assert_eq!(song.voices[1].lines[0].start_ms, 249);
    }

    #[test]
    fn a_duets_lyrics_have_both_singers_and_shared_lines_once() {
        let text = "#BPM:240\n#GAP:0\nP 1\n: 0 4 0 Ann sings\n- 8\nP 2\n: 32 4 2 Bo sings\n- 40\nP 3\n: 64 4 4 Both sing\nE";
        let song = parse(text).expect("parses");
        let first: Vec<_> = song.voices.iter().map(|v| v.lines.len()).collect();
        assert_eq!(first, [2, 2], "the shared line belongs to both singers");
        assert_eq!(song.voices[0].lines[1], song.voices[1].lines[1]);
        let texts: Vec<_> = song.lyric_lines().into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["Ann sings", "Bo sings", "Both sing"]);
    }

    #[test]
    fn not_ultrastar_and_old_encodings() {
        assert!(parse("just some notes\nfor myself").is_none());
        assert!(parse("#BPM:200\n#TITLE:x\n").is_none());
        // Windows-1252: 0xE5 is "å", 0x92 a right quote.
        let decoded = decode(b"#TITLE:P\xe5 v\xe4g\x92s\n");
        assert_eq!(decoded, "#TITLE:På väg’s\n");
        assert!(parse("#GAP:5\n: 0 1 0 x\n").is_none(), "notes before a BPM");
    }
}
