//! Karaoke files made by MBL: the notes of a separated voice ([`crate::melody`]) with the words
//! of timed lyrics laid on them. The method only; when a file is made, kept and shown is
//! decided elsewhere. Raise [`METHOD`] with every change that gives another result.

use serde::{Deserialize, Serialize};

use crate::melody::MelodyNote;

/// The method's version, kept with each file so that a better one can make it again.
pub const METHOD: u32 = 1;

/// A singer may be this much before the line's time.
const EARLY_MS: u64 = 150;
/// The longest a line goes on: this, and this much for each syllable.
const LINE_BASE_MS: u64 = 1_500;
const SYLLABLE_MAX_MS: u64 = 600;
/// A note is not cut into pieces shorter than this.
const PIECE_MS: u64 = 80;
/// Another pitch inside a syllable is a note of its own from this length.
const OWN_NOTE_MS: u64 = 120;
/// Singing starts anew after a pause of this, and a line begins within this of such a start.
const PAUSE_MS: u64 = 200;
const NEAR_MS: u64 = 250;
/// What a file must have to be worth singing from (see [`MadeFile::is_good`]).
const MIN_COVERED: f32 = 0.7;
const MIN_ON_START: f32 = 0.35;
const MIN_USED: f32 = 0.8;
const MAX_ONE_TONE: f32 = 0.5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimedWord {
    /// Only in lyrics with a time per word.
    #[serde(default)]
    pub start_ms: Option<u64>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimedLine {
    pub start_ms: u64,
    /// No words: the line before ends here.
    pub words: Vec<TimedWord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MadeNote {
    pub start_ms: u64,
    pub duration_ms: u64,
    pub midi: i32,
    /// The syllable, with a space after a word's last. Empty when the one before goes on.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MadeFile {
    pub method: u32,
    pub lines: Vec<Vec<MadeNote>>,
    /// The share of the words that got a note (0–1).
    pub covered: f32,
    /// The share of the lines that begin where the singing starts after a pause.
    pub on_start: f32,
    /// The share of the singing that lies on the lines.
    pub used: f32,
    /// The share of the singing on its commonest pitch.
    pub one_tone: f32,
}

impl MadeFile {
    /// Whether the words seem to belong to this singing, and it has a melody.
    ///
    /// The limits were chosen on 20 songs and tried on 19 others: another song's words were
    /// stopped 95 times of 100, the right ones once in 19. Words moved three seconds were
    /// stopped about half the time, and wrong words with the right times never are: a person
    /// has to say so. The limit for a single pitch rests on one song only.
    pub fn is_good(&self) -> bool {
        self.covered >= MIN_COVERED
            && self.on_start >= MIN_ON_START
            && self.used >= MIN_USED
            && self.one_tone <= MAX_ONE_TONE
    }
}

fn is_vowel(c: char) -> bool {
    "aeiouyàáâãäåæèéêëìíîïòóôõöøœùúûüýÿаеёиоуыэюяіїєαεηιουωάέήίόύώ"
        .contains(c.to_lowercase().next().unwrap_or(c))
}

/// Scripts where each sign is sung by itself.
fn is_sign(c: char) -> bool {
    matches!(u32::from(c), 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF)
}

/// Splits a word where it is sung, near enough: a vowel or two in each syllable.
pub fn syllables(word: &str) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();
    if chars.iter().any(|c| is_sign(*c)) {
        return chars.iter().map(char::to_string).collect();
    }
    // Where each group of vowels starts and ends.
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        if !is_vowel(*c) {
            continue;
        }
        match groups.last_mut() {
            Some((_, end)) if *end == i => *end = i + 1,
            _ => groups.push((i, i + 1)),
        }
    }
    // A last "e" alone is mostly silent ("time"), but not after "l" ("little").
    let letters = chars.iter().rposition(|c| c.is_alphabetic()).map_or(0, |i| i + 1);
    if groups.len() > 1
        && let Some(&(start, end)) = groups.last()
        && end == letters
        && end - start == 1
        && chars[start].eq_ignore_ascii_case(&'e')
        && !chars[start - 1].eq_ignore_ascii_case(&'l')
    {
        groups.pop();
    }
    let mut cuts = vec![0];
    for pair in groups.windows(2) {
        let (from, to) = (pair[0].1, pair[1].0);
        // One consonant goes with the vowel after it; of several the first stays.
        cuts.push(if to - from > 1 { from + 1 } else { from });
    }
    cuts.push(chars.len());
    cuts.windows(2).map(|c| chars[c[0]..c[1]].iter().collect()).collect()
}

struct Syllable {
    text: String,
    /// Its share of the line, by the letters.
    weight: f32,
}

fn line_syllables(words: &[TimedWord]) -> Vec<Syllable> {
    let mut out = Vec::new();
    for word in words {
        let mut parts = syllables(word.text.trim());
        if let Some(last) = parts.last_mut() {
            last.push(' ');
        }
        out.extend(parts.into_iter().filter(|t| !t.trim().is_empty()).map(|text| {
            let letters = text.chars().filter(|c| c.is_alphanumeric()).count();
            Syllable { weight: 2.0 + letters as f32, text }
        }));
    }
    out
}

fn end(note: &MelodyNote) -> u64 {
    note.start_ms + note.duration_ms
}

/// Cuts the longest notes until there is a piece for every syllable, or none can be cut.
fn cut_to(mut pieces: Vec<MelodyNote>, wanted: usize) -> Vec<MelodyNote> {
    while pieces.len() < wanted {
        let Some((at, longest)) = pieces
            .iter()
            .copied()
            .enumerate()
            .max_by_key(|(_, n)| n.duration_ms)
            .filter(|(_, n)| n.duration_ms >= 2 * PIECE_MS)
        else {
            break;
        };
        let half = longest.duration_ms / 2;
        pieces[at].duration_ms = half;
        let rest = MelodyNote {
            start_ms: longest.start_ms + half,
            duration_ms: longest.duration_ms - half,
            midi: longest.midi,
        };
        pieces.insert(at + 1, rest);
    }
    pieces
}

/// The first piece of each syllable: every syllable gets one or more pieces in a row, so that
/// few pauses and leaps fall inside a syllable and each starts about where its letters say,
/// when the words are sung evenly over `span` (start and length in ms).
fn lay_out(syllables: &[Syllable], pieces: &[MelodyNote], span: (u64, f32)) -> Vec<usize> {
    let (n, m) = (syllables.len(), pieces.len());
    let letters: f32 = syllables.iter().map(|s| s.weight).sum();
    let at: Vec<f32> =
        pieces.iter().map(|p| (p.start_ms as f32 - span.0 as f32) / span.1).collect();
    let mut told = 0.0;
    let expected: Vec<f32> = syllables
        .iter()
        .map(|s| {
            let before = told / letters;
            told += s.weight;
            before
        })
        .collect();
    // What it costs that piece `p` belongs to the same syllable as the one before it.
    let join = |p: usize| {
        let (a, b) = (&pieces[p - 1], &pieces[p]);
        let pause = b.start_ms.saturating_sub(end(a)) as f32 / 100.0;
        pause + 0.4 * (a.midi - b.midi).abs().min(5) as f32
    };
    // How far from its place a syllable starts, counted in syllables.
    let place = |s: usize, p: usize| ((at[p] - expected[s]) * n as f32).powi(2);
    let mut cost = vec![vec![f32::INFINITY; m]; n];
    let mut starts = vec![vec![false; m]; n];
    for s in 0..n {
        for p in s..m {
            let begins = match (s, p) {
                (0, 0) => 0.0,
                (0, _) | (_, 0) => f32::INFINITY,
                _ => cost[s - 1][p - 1],
            } + place(s, p);
            let goes_on = if p > s { cost[s][p - 1] + join(p) } else { f32::INFINITY };
            starts[s][p] = begins <= goes_on;
            cost[s][p] = begins.min(goes_on);
        }
    }
    let mut first = vec![0; n];
    let (mut s, mut p) = (n - 1, m - 1);
    loop {
        if starts[s][p] {
            first[s] = p;
            if s == 0 || p == 0 {
                break;
            }
            s -= 1;
        }
        if p == 0 {
            break;
        }
        p -= 1;
    }
    first
}

/// The notes of one syllable: its pieces, with short slides taken into their neighbours.
fn sing(text: String, pieces: &[MelodyNote], out: &mut Vec<MadeNote>) {
    let from = out.len();
    for piece in pieces {
        if out.len() > from
            && let Some(last) = out.last_mut()
        {
            let last_end = last.start_ms + last.duration_ms;
            let near = piece.start_ms.saturating_sub(last_end) <= 50;
            if near && (last.midi == piece.midi || piece.duration_ms < OWN_NOTE_MS) {
                last.duration_ms = end(piece) - last.start_ms;
                continue;
            }
            if near && last.duration_ms < OWN_NOTE_MS {
                last.midi = piece.midi;
                last.duration_ms = end(piece) - last.start_ms;
                continue;
            }
        }
        out.push(MadeNote {
            start_ms: piece.start_ms,
            duration_ms: piece.duration_ms,
            midi: piece.midi,
            text: String::new(),
        });
    }
    if let Some(first) = out.get_mut(from) {
        first.text = text;
    }
}

/// Lays the words between two times on the notes there. They start at `start` and are sung in
/// `length` ms, or until the last note when that is sooner.
fn lay_words(
    words: &[TimedWord],
    notes: &[MelodyNote],
    (start, length): (u64, f32),
    out: &mut Vec<MadeNote>,
) -> usize {
    let mut parts = line_syllables(words);
    let Some(last) = notes.last().filter(|_| !parts.is_empty()) else { return 0 };
    let span = (start, length.min(end(last).saturating_sub(start) as f32).max(200.0));
    let pieces = cut_to(notes.to_vec(), parts.len());
    // Too little singing for the words: syllables share a note.
    while parts.len() > pieces.len() {
        let at = (1..parts.len())
            .min_by(|a, b| {
                let size = |i: usize| parts[i - 1].weight + parts[i].weight;
                size(*a).total_cmp(&size(*b))
            })
            .unwrap_or(1);
        let next = parts.remove(at);
        parts[at - 1].text.push_str(&next.text);
        parts[at - 1].weight += next.weight;
    }
    let first = lay_out(&parts, &pieces, span);
    for (s, part) in parts.into_iter().enumerate() {
        let to = first.get(s + 1).copied().unwrap_or(pieces.len());
        sing(part.text, &pieces[first[s]..to], out);
    }
    words.len()
}

/// How long the song takes for a letter, by its faster lines: the time to the next line often
/// has a pause in it. `None` with a single line.
fn pace(lines: &[TimedLine]) -> Option<f32> {
    let sung: Vec<&TimedLine> = lines.iter().filter(|l| !l.words.is_empty()).collect();
    let mut paces: Vec<f32> = sung
        .windows(2)
        .filter(|pair| pair[1].start_ms > pair[0].start_ms)
        .map(|pair| (pair[1].start_ms - pair[0].start_ms) as f32 / weight(&pair[0].words))
        .collect();
    paces.sort_by(f32::total_cmp);
    paces.get(paces.len() / 4).copied()
}

/// The share of the lines with words that begin close to where the singing starts anew.
fn on_start(lines: &[TimedLine], notes: &[MelodyNote]) -> f32 {
    let begins: Vec<u64> = (0..notes.len())
        .filter(|&i| i == 0 || notes[i].start_ms >= end(&notes[i - 1]) + PAUSE_MS)
        .map(|i| notes[i].start_ms)
        .collect();
    let (mut near, mut all) = (0, 0);
    for line in lines.iter().filter(|l| !l.words.is_empty()) {
        let next = begins.partition_point(|b| *b < line.start_ms);
        let close = |i: usize| begins.get(i).is_some_and(|b| b.abs_diff(line.start_ms) <= NEAR_MS);
        all += 1;
        near += usize::from(close(next) || (next > 0 && close(next - 1)));
    }
    near as f32 / all.max(1) as f32
}

fn one_tone(notes: &[MelodyNote]) -> f32 {
    let mut tones = std::collections::HashMap::<i32, u64>::new();
    for note in notes {
        *tones.entry(note.midi).or_default() += note.duration_ms;
    }
    let all: u64 = tones.values().sum();
    tones.values().max().map_or(0.0, |most| *most as f32 / all.max(1) as f32)
}

fn weight(words: &[TimedWord]) -> f32 {
    line_syllables(words).iter().map(|s| s.weight).sum::<f32>().max(1.0)
}

/// Makes the file. `lines` in the order they are sung, `notes` as [`crate::melody::melody`]
/// gives them.
pub fn make(lines: &[TimedLine], notes: &[MelodyNote]) -> MadeFile {
    let mut made = Vec::new();
    let (mut words, mut covered) = (0, 0);
    let mut next_note = 0;
    let pace = pace(lines);
    for (i, line) in lines.iter().enumerate() {
        if line.words.is_empty() {
            continue;
        }
        words += line.words.len();
        let count = line_syllables(&line.words).len() as u64;
        let longest = line.start_ms + LINE_BASE_MS + count * SYLLABLE_MAX_MS;
        let until = lines
            .get(i + 1)
            .map_or(longest, |next| longest.min(next.start_ms.saturating_sub(EARLY_MS)));
        // A note belongs to the line its middle is in.
        let middle = |n: &MelodyNote| n.start_ms + n.duration_ms / 2;
        while notes
            .get(next_note)
            .is_some_and(|n| middle(n) < line.start_ms.saturating_sub(EARLY_MS))
        {
            next_note += 1;
        }
        let from = next_note;
        while notes.get(next_note).is_some_and(|n| middle(n) < until) {
            next_note += 1;
        }
        let here = &notes[from..next_note];
        let mut out = Vec::new();
        if line.words.iter().all(|w| w.start_ms.is_some()) {
            let mut at = 0;
            for (w, word) in line.words.iter().enumerate() {
                // Up to where the next word starts; a note across that is cut there.
                let stop = line.words.get(w + 1).and_then(|n| n.start_ms).unwrap_or(u64::MAX);
                let start = if w == 0 { 0 } else { word.start_ms.unwrap_or(0) };
                let mut mine = Vec::new();
                while let Some(note) = here.get(at) {
                    let (a, b) = (note.start_ms.max(start), end(note).min(stop));
                    if b >= a + PIECE_MS {
                        mine.push(MelodyNote { start_ms: a, duration_ms: b - a, ..*note });
                    }
                    if end(note) > stop {
                        break;
                    }
                    at += 1;
                }
                covered += lay_words(
                    std::slice::from_ref(word),
                    &mine,
                    (mine.first().map_or(start, |n| n.start_ms), f32::INFINITY),
                    &mut out,
                );
            }
        } else {
            let length = pace.map_or(f32::INFINITY, |p| p * weight(&line.words));
            covered += lay_words(&line.words, here, (line.start_ms, length), &mut out);
        }
        if !out.is_empty() {
            made.push(out);
        }
    }
    let sung: u64 = notes.iter().map(|n| n.duration_ms).sum();
    let used: u64 = made.iter().flatten().map(|n| n.duration_ms).sum();
    MadeFile {
        method: METHOD,
        lines: made,
        covered: covered as f32 / words.max(1) as f32,
        on_start: on_start(lines, notes),
        used: used as f32 / sung.max(1) as f32,
        one_tone: one_tone(notes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(start_ms: u64, duration_ms: u64, midi: i32) -> MelodyNote {
        MelodyNote { start_ms, duration_ms, midi }
    }

    fn line(start_ms: u64, text: &str) -> TimedLine {
        let words = text
            .split_whitespace()
            .map(|t| TimedWord { start_ms: None, text: t.to_owned() })
            .collect();
        TimedLine { start_ms, words }
    }

    fn texts(line: &[MadeNote]) -> Vec<&str> {
        line.iter().map(|n| n.text.as_str()).collect()
    }

    #[test]
    fn words_are_split_where_they_are_sung() {
        assert_eq!(syllables("banana"), ["ba", "na", "na"]);
        assert_eq!(syllables("winter,"), ["win", "ter,"]);
        assert_eq!(syllables("time"), ["time"]);
        assert_eq!(syllables("little"), ["lit", "tle"]);
        assert_eq!(syllables("the"), ["the"]);
        assert_eq!(syllables("måne"), ["måne"]);
        assert_eq!(syllables("psst"), ["psst"]);
        assert_eq!(syllables("さくら"), ["さ", "く", "ら"]);
    }

    #[test]
    fn a_note_for_each_syllable() {
        let notes = [note(1000, 300, 60), note(1350, 300, 62), note(1700, 600, 64)];
        let made = make(&[line(1000, "winter sun")], &notes);
        assert_eq!(texts(&made.lines[0]), ["win", "ter ", "sun "]);
        assert_eq!(made.lines[0].iter().map(|n| n.midi).collect::<Vec<_>>(), [60, 62, 64]);
        assert!((made.covered - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_held_word_keeps_its_leaps_and_a_long_note_is_shared() {
        // "sun" goes over two pitches; no pause inside a word.
        let notes = [note(0, 400, 60), note(700, 400, 64), note(1100, 400, 67)];
        let made = make(&[line(0, "my sun")], &notes);
        assert_eq!(texts(&made.lines[0]), ["my ", "sun ", ""]);
        // One long note for three syllables.
        let made = make(&[line(0, "banana")], &[note(0, 900, 60)]);
        assert_eq!(texts(&made.lines[0]), ["ba", "na", "na "]);
        // Far too short for the words: they share what there is.
        let made = make(&[line(0, "one two three four")], &[note(0, 160, 60)]);
        assert_eq!(texts(&made.lines[0]).concat(), "one two three four ");
    }

    #[test]
    fn lines_take_their_own_notes_and_silent_ones_are_counted() {
        let notes = [note(900, 400, 60), note(5000, 400, 62), note(30_000, 400, 70)];
        let made = make(&[line(1000, "one"), line(5000, "two"), line(9000, "three")], &notes);
        assert_eq!(made.lines.len(), 2, "a note long after the line is not its");
        assert!((made.covered - 2.0 / 3.0).abs() < 1e-6);
        assert!(make(&[], &notes).lines.is_empty());
        assert!(make(&[line(0, "la")], &[]).covered.abs() < 1e-6);
    }

    #[test]
    fn words_that_do_not_belong_to_the_singing_and_a_single_tone_are_no_good() {
        // Four lines of three notes each, with a pause before every line.
        let notes: Vec<MelodyNote> = (0..12)
            .map(|i| note(i / 3 * 4000 + i % 3 * 500, 450, 60 + i32::try_from(i % 3).unwrap()))
            .collect();
        let at = |late: u64| -> Vec<TimedLine> {
            (0..4).map(|i| line(i * 4000 + late, "one two three")).collect()
        };
        assert!(make(&at(100), &notes).is_good());
        assert!(!make(&at(1800), &notes).is_good(), "no line begins where the singing does");
        assert!(!make(&at(100)[..2], &notes).is_good(), "half the singing has no words");
        let flat: Vec<MelodyNote> = notes.iter().map(|n| MelodyNote { midi: 60, ..*n }).collect();
        assert!(!make(&at(100), &flat).is_good(), "no melody");
        assert!(!make(&at(100), &[]).is_good());
    }

    #[test]
    fn times_for_each_word_are_kept() {
        let mut timed = line(1000, "one two");
        timed.words[0].start_ms = Some(1000);
        timed.words[1].start_ms = Some(1600);
        let made = make(&[timed], &[note(1000, 1000, 60)]);
        let got: Vec<_> = made.lines[0].iter().map(|n| (n.start_ms, n.text.as_str())).collect();
        assert_eq!(got, [(1000, "one "), (1600, "two ")]);
    }
}
