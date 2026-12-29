//! LRCLIB's `lyricsfile`: a small YAML text with a time for each word and the song's language.
//! It becomes enhanced LRC, which MBL already reads and keeps. Only the shape LRCLIB writes is
//! understood; anything else gives `None`, and the ordinary lyrics are used.

use std::fmt::Write as _;

const MAX_BYTES: usize = 512 * 1024;
const MAX_LINES: usize = 2_000;
const MAX_WORDS: usize = 20_000;
/// No song is longer; a time after this makes the file wrong.
const MAX_MS: u64 = 6 * 60 * 60 * 1000;

#[derive(Default)]
struct Line {
    text: String,
    start_ms: Option<u64>,
    words: Vec<(String, Option<u64>)>,
}

impl Line {
    /// The words with their times, when they make up the line and come in order.
    fn timed(&self) -> Option<Vec<(&str, u64)>> {
        let words: Vec<(&str, u64)> = self
            .words
            .iter()
            .map(|(text, at)| Some((text.as_str(), (*at)?)))
            .collect::<Option<_>>()?;
        let joined: String = words.iter().map(|(text, _)| *text).collect();
        (!words.is_empty()
            && joined.trim() == self.text.trim()
            && words.windows(2).all(|w| w[0].1 <= w[1].1))
        .then_some(words)
    }
}

/// Whether the times were most likely spread over the lines instead of heard.
fn spread_evenly(lines: &[Vec<(&str, u64)>]) -> bool {
    let long: Vec<_> = lines.iter().filter(|words| words.len() >= 4).collect();
    let even = long
        .iter()
        .filter(|words| {
            let steps = words.windows(2).map(|w| w[1].1 - w[0].1);
            let (least, most) = (steps.clone().min().unwrap_or(0), steps.max().unwrap_or(0));
            most - least <= 20
        })
        .count();
    long.len() >= 4 && even * 2 > long.len()
}

/// The file as enhanced LRC, with `[la:…]` first when it says a language. `None` without word
/// times that can be used.
pub(super) fn to_lrc(file: &str) -> Option<String> {
    let (language, lines) = read(file)?;
    let timed: Vec<Vec<(&str, u64)>> = lines.iter().filter_map(Line::timed).collect();
    if timed.is_empty() || spread_evenly(&timed) {
        return None;
    }
    let mut out = String::new();
    if let Some(language) = language {
        let _ = writeln!(out, "[la:{language}]");
    }
    let stamp = |ms: u64| format!("{:02}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000);
    for line in &lines {
        let _ = write!(out, "[{}]", stamp(line.start_ms?));
        match line.timed() {
            Some(words) => {
                for (text, at) in words {
                    let _ = write!(out, "<{}>{text}", stamp(at));
                }
            }
            None => out.push_str(line.text.trim()),
        }
        out.push('\n');
    }
    Some(out)
}

fn read(file: &str) -> Option<(Option<String>, Vec<Line>)> {
    if file.len() > MAX_BYTES {
        return None;
    }
    let mut section = "";
    let mut language = None;
    let mut lines: Vec<Line> = Vec::new();
    let mut words = 0;
    for raw in file.lines().filter(|l| !l.trim().is_empty()) {
        if !raw.starts_with([' ', '-']) {
            section = raw.split_once(':')?.0;
            continue;
        }
        let entry = raw.trim_start_matches([' ', '-']);
        let depth = raw.len() - entry.len();
        match section {
            "metadata" => {
                if let Some(value) = entry.strip_prefix("language:") {
                    language = scalar(value).filter(|l| is_language(l));
                }
            }
            "lines" => {
                let (key, value) = entry.split_once(':')?;
                let new = raw.trim_start().starts_with("- ");
                match (depth, new, key) {
                    (2, true, "text") => {
                        lines.push(Line { text: scalar(value)?, ..Line::default() });
                    }
                    (4, true, "text") => {
                        words += 1;
                        lines.last_mut()?.words.push((scalar(value)?, None));
                    }
                    (2, false, "start_ms") => lines.last_mut()?.start_ms = Some(time(value)?),
                    (4, false, "start_ms") => {
                        lines.last_mut()?.words.last_mut()?.1 = Some(time(value)?);
                    }
                    // An entry that does not begin with its text is a shape not known here.
                    (_, true, _) => return None,
                    _ => {}
                }
                if lines.len() > MAX_LINES || words > MAX_WORDS {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some((language, lines))
}

fn time(value: &str) -> Option<u64> {
    value.trim().parse().ok().filter(|ms| *ms <= MAX_MS)
}

/// `tl`, `pt-BR`, `fil`.
fn is_language(value: &str) -> bool {
    let mut parts = value.split('-');
    parts
        .next()
        .is_some_and(|p| matches!(p.len(), 2 | 3) && p.bytes().all(|b| b.is_ascii_alphabetic()))
        && parts.all(|p| (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// A YAML string on one line: bare, 'quoted' or "quoted".
fn scalar(value: &str) -> Option<String> {
    let value = value.trim();
    let text = if let Some(rest) = value.strip_prefix('\'') {
        let inner = rest.strip_suffix('\'')?.replace("''", "\u{0}");
        if inner.contains('\'') {
            return None;
        }
        inner.replace('\u{0}', "'")
    } else if value.starts_with('"') {
        // JSON's strings are nearly YAML's; other escapes make the file unknown.
        serde_json::from_str(value).ok()?
    } else if value.starts_with(['|', '>', '&', '*', '!', '{', '[']) {
        return None;
    } else {
        value.to_owned()
    };
    (!text.contains(char::is_control)).then_some(text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::lyrics::parse_lrc;

    const FILE: &str = "version: '1.0'\nmetadata:\n  title: Made up\n  duration_ms: 9000\n  language: tl\nlines:\n- text: It's a <made> song\n  start_ms: 1000\n  end_ms: 3000\n  words:\n  - text: 'It''s '\n    start_ms: 1000\n  - text: 'a '\n    start_ms: 1310\n  - text: '<made> '\n    start_ms: 1500\n  - text: song\n    start_ms: 2345\n- text: \"No \\\"words\\\"\"\n  start_ms: 4000\n  end_ms: 5000\nplain: |-\n  It's a <made> song\n  lines: here\n";

    #[test]
    fn word_times_and_language_are_read() {
        let lrc = to_lrc(FILE).unwrap();
        assert!(lrc.starts_with("[la:tl]\n"));
        let (synced, lines) = parse_lrc(&lrc);
        assert!(synced);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "It's a <made> song");
        let words: Vec<_> = lines[0].words.iter().map(|w| (w.start_ms, w.text.as_str())).collect();
        assert_eq!(words, [(1000, "It's "), (1310, "a "), (1500, "<made> "), (2345, "song")]);
        assert_eq!((lines[1].start_ms, lines[1].text.as_str()), (Some(4000), "No \"words\""));
        assert!(lines[1].words.is_empty());
    }

    #[test]
    fn a_line_whose_words_do_not_fit_keeps_its_own_time() {
        for (from, to) in [("text: song", "text: tune"), ("start_ms: 1310", "start_ms: 9999")] {
            // The other line has words here, so the file is still of use.
            let file = FILE.replace(from, to).replace(
                "  end_ms: 5000\n",
                "  end_ms: 5000\n  words:\n  - text: No \"words\"\n    start_ms: 4100\n",
            );
            let (_, lines) = parse_lrc(&to_lrc(&file).unwrap());
            assert!(lines[0].words.is_empty(), "{to}");
            assert_eq!((lines[0].start_ms, lines[1].words.len()), (Some(1000), 1));
        }
    }

    #[test]
    fn odd_files_are_left_alone() {
        for (from, to) in [
            ("start_ms: 2345", "start_ms: -5"),
            ("start_ms: 2345", "start_ms: 99999999999999999999999"),
            ("start_ms: 2345", "start_ms: 86400000"),
            ("text: song", "text: |"),
            ("text: song", "text: 'song"),
            ("text: song", "text: \"so\\nng\""),
            ("- text: It's", "- start_ms: 1\n  text: It's"),
            ("  words:", "  no words"),
        ] {
            assert_eq!(to_lrc(&FILE.replace(from, to)), None, "{to}");
        }
        for file in ["", "lines:\n", "lines:\n  start_ms: 4\n", "- ", ":", "lines:\n  - text: a\n"]
        {
            assert_eq!(to_lrc(file), None);
        }
        assert_eq!(to_lrc(&"lines:\n".repeat(MAX_BYTES)), None);
        let unnamed = to_lrc(&FILE.replace("language: tl", "language: ']x'")).unwrap();
        assert!(unnamed.starts_with("[00:01.000]"));
    }

    #[test]
    fn times_spread_evenly_over_the_lines_are_not_trusted() {
        let mut file = String::from("lines:\n");
        for line in 0..6 {
            file += &format!("- text: la la la la\n  start_ms: {}\n  words:\n", line * 4000);
            for word in 0..4 {
                file += &format!("  - text: 'la '\n    start_ms: {}\n", line * 4000 + word * 500);
            }
        }
        assert_eq!(to_lrc(&file), None);
    }
}
