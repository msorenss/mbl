//! Karaoke files made by MBL: the notes of a separated voice ([`crate::melody`]) with the words
//! of timed lyrics laid on them. The method only; when a file is made, kept and shown is
//! decided elsewhere. Raise [`METHOD`] with every change that gives another result.

use serde::{Deserialize, Serialize};

use crate::language::{self, Language};
use crate::melody::MelodyNote;

/// The method's version, kept with each file so that a better one can make it again.
pub const METHOD: u32 = 3;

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
/// A word with a time but no note is shown this long for each of its letters.
const LETTER_MS: u64 = 100;
/// What a file must have to be worth singing from (see [`MadeFile::is_good`]).
const MIN_COVERED: f32 = 0.7;
const MIN_ON_START: f32 = 0.35;
const MIN_USED: f32 = 0.8;
const MAX_ONE_TONE: f32 = 0.5;
const MIN_FIT: f32 = 2.0;
/// Fewer words with times than this say too little about how they fit.
const FIT_WORDS: usize = 40;
/// A word fits when a note starts within this of it.
const FIT_NEAR_MS: u64 = 150;
/// Looking for another place for the words: how fine, how near counts as the same place, how few
/// lines say too little, and how clear the best place must be (see [`find_place`]).
const PLACE_STEP_MS: i64 = 50;
const PLACE_ALONE_MS: i64 = 1_000;
const PLACE_LINES: usize = 10;
const PLACE_ABOVE: f32 = 5.8;
const PLACE_LEAD: f32 = 1.4;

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
    /// The word was given this time but nothing was heard there: `midi` only says where to draw it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_pitch: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MadeFile {
    pub method: u32,
    pub lines: Vec<Vec<MadeNote>>,
    /// The share of the words whose line has singing (0–1).
    pub covered: f32,
    /// The share of the lines that begin where the singing starts after a pause.
    pub on_start: f32,
    /// The share of the singing that lies on the lines.
    pub used: f32,
    /// The share of the singing on its commonest pitch.
    pub one_tone: f32,
    /// Only for words with times: how much better they fit the notes where they are than moved
    /// up to five seconds, in standard deviations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<f32>,
}

impl MadeFile {
    /// Whether the words seem to belong to this singing, and it has a melody.
    ///
    /// The limits were chosen on 20 songs and tried on 19 others: another song's words were
    /// stopped 95 times of 100, the right ones once in 19. Words moved three seconds were
    /// stopped about half the time, and wrong words with the right times never are: a person
    /// has to say so. The limit for a single pitch rests on one song only. Words with a time
    /// each are told apart better: on all 39 songs another song's and those moved three seconds
    /// were stopped every time, at no cost for the right ones.
    pub fn is_good(&self) -> bool {
        self.covered >= MIN_COVERED
            && self.on_start >= MIN_ON_START
            && self.used >= MIN_USED
            && self.one_tone <= MAX_ONE_TONE
            && self.fit.is_none_or(|fit| fit >= MIN_FIT)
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

/// Splits a word where it is sung, near enough: a vowel or two in each syllable. In the
/// languages of the Philippines each vowel is one ("maaari", "tao"), and "ng" one sound.
pub fn syllables(word: &str, language: Language) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();
    if chars.iter().any(|c| is_sign(*c)) {
        return chars.iter().map(char::to_string).collect();
    }
    let philippine = language.is_philippine();
    // Sung "ma-nga", but written without its first vowel.
    if philippine && chars.len() >= 3 && word.to_lowercase().trim_end_matches(is_mark) == "mga" {
        return vec![chars[0].to_string(), chars[1..].iter().collect()];
    }
    let vowel = |i: usize| chars.get(i).is_some_and(|c| is_vowel(*c));
    // "y" beside a vowel is a consonant there ("bahay", "yelo").
    let sung = |i: usize| {
        vowel(i)
            && !(philippine
                && chars[i].eq_ignore_ascii_case(&'y')
                && (vowel(i + 1) || (i > 0 && vowel(i - 1))))
    };
    // Where each group of vowels starts and ends.
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for i in (0..chars.len()).filter(|i| sung(*i)) {
        match groups.last_mut() {
            Some((_, end)) if *end == i && !philippine => *end = i + 1,
            _ => groups.push((i, i + 1)),
        }
    }
    // In English a last "e" alone is mostly silent ("time"), but not after "l" ("little").
    let letters = chars.iter().rposition(|c| c.is_alphabetic()).map_or(0, |i| i + 1);
    if language == Language::English
        && groups.len() > 1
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
        let ng = philippine
            && to - from > 1
            && chars[from].eq_ignore_ascii_case(&'n')
            && chars[from + 1].eq_ignore_ascii_case(&'g');
        // One consonant goes with the vowel after it; of several the first stays.
        cuts.push(match to - from {
            0 | 1 => from,
            2 if ng => from,
            _ if ng => from + 2,
            _ => from + 1,
        });
    }
    cuts.push(chars.len());
    cuts.windows(2).map(|c| chars[c[0]..c[1]].iter().collect()).collect()
}

fn is_mark(c: char) -> bool {
    !c.is_alphanumeric()
}

struct Syllable {
    text: String,
    /// Its share of the line, by the letters.
    weight: f32,
}

fn line_syllables(words: &[TimedWord], language: Language) -> Vec<Syllable> {
    let mut out = Vec::new();
    for word in words {
        let mut parts = syllables(word.text.trim(), language);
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
            no_pitch: false,
        });
    }
    if let Some(first) = out.get_mut(from) {
        first.text = text;
    }
}

/// Lays the words between two times on the notes there. They start at `start` and are sung in
/// `length` ms, or until the last note when that is sooner.
fn lay_words(
    (words, language): (&[TimedWord], Language),
    notes: &[MelodyNote],
    (start, length): (u64, f32),
    out: &mut Vec<MadeNote>,
) {
    let mut parts = line_syllables(words, language);
    let Some(last) = notes.last().filter(|_| !parts.is_empty()) else { return };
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
}

/// Lays words that have a time each on the notes of their line, which ends at `until`. Every word
/// keeps its time: where nothing is heard within reach it gets a note without a pitch.
fn lay_timed(
    (line, language): (&TimedLine, Language),
    here: &[MelodyNote],
    until: u64,
    out: &mut Vec<MadeNote>,
) {
    let time = |w: usize| line.words[w].start_ms.unwrap_or(line.start_ms);
    let (mut w, mut at) = (0, 0);
    while w < line.words.len() {
        // Words with no room for a note of their own go with the one before.
        let start = time(w);
        let next = (w + 1..line.words.len()).find(|&n| time(n) >= start + PIECE_MS);
        let words = &line.words[w..next.unwrap_or(line.words.len())];
        // Up to where the next word starts; a note across that is cut there.
        let stop = next.map_or(u64::MAX, time);
        let from = if w == 0 { 0 } else { start };
        let mut mine = Vec::new();
        while let Some(note) = here.get(at) {
            let (a, b) = (note.start_ms.max(from), end(note).min(stop));
            if b >= a + PIECE_MS {
                mine.push(MelodyNote { start_ms: a, duration_ms: b - a, ..*note });
            }
            if end(note) > stop {
                break;
            }
            at += 1;
        }
        match mine.first().map(|n| n.start_ms) {
            Some(first) if first <= start + NEAR_MS => {
                lay_words((words, language), &mine, (first, f32::INFINITY), out);
            }
            first => {
                let text: String = words.iter().map(|w| format!("{} ", w.text.trim())).collect();
                let longest = start + LETTER_MS * text.chars().count() as u64;
                let stop = longest.min(first.unwrap_or(stop)).min(until).max(start + PIECE_MS);
                out.push(MadeNote {
                    start_ms: start,
                    duration_ms: stop - start,
                    midi: out.last().map(|n| n.midi).or(here.first().map(|n| n.midi)).unwrap_or(60),
                    text,
                    no_pitch: true,
                });
                sing(String::new(), &mine, out);
            }
        }
        w = next.unwrap_or(line.words.len());
    }
}

/// How long the song takes for a letter, by its faster lines: the time to the next line often
/// has a pause in it. `None` with a single line.
fn pace(lines: &[TimedLine], languages: &[Language]) -> Option<f32> {
    let sung: Vec<(&TimedLine, &Language)> =
        lines.iter().zip(languages).filter(|(l, _)| !l.words.is_empty()).collect();
    let mut paces: Vec<f32> = sung
        .windows(2)
        .map(|pair| (pair[0], pair[1].0.start_ms))
        .filter(|((line, _), next)| *next > line.start_ms)
        .map(|((line, language), next)| {
            (next - line.start_ms) as f32 / weight(&line.words, *language)
        })
        .collect();
    paces.sort_by(f32::total_cmp);
    paces.get(paces.len() / 4).copied()
}

/// The share of the lines with words that begin close to where the singing starts anew.
fn on_start(lines: &[TimedLine], notes: &[MelodyNote]) -> f32 {
    let begins = begins(notes);
    let (mut near, mut all) = (0, 0);
    for line in lines.iter().filter(|l| !l.words.is_empty()) {
        let next = begins.partition_point(|b| *b < line.start_ms);
        let close = |i: usize| begins.get(i).is_some_and(|b| b.abs_diff(line.start_ms) <= NEAR_MS);
        all += 1;
        near += usize::from(close(next) || (next > 0 && close(next - 1)));
    }
    near as f32 / all.max(1) as f32
}

/// The times where singing starts anew.
fn begins(notes: &[MelodyNote]) -> Vec<u64> {
    (0..notes.len())
        .filter(|&i| i == 0 || notes[i].start_ms >= end(&notes[i - 1]) + PAUSE_MS)
        .map(|i| notes[i].start_ms)
        .collect()
}

/// The share of `times`, all moved by `by`, that have one of `marks` within `near` of them.
fn share_near(times: &[u64], marks: &[u64], by: i64, near: u64) -> f32 {
    let hits = times
        .iter()
        .filter_map(|time| time.checked_add_signed(by))
        .filter(|time| {
            let next = marks.partition_point(|m| m < time);
            let close = |i: usize| marks.get(i).is_some_and(|m| m.abs_diff(*time) <= near);
            close(next) || (next > 0 && close(next - 1))
        })
        .count();
    hits as f32 / times.len().max(1) as f32
}

/// Looks for one move, within `from..=to` ms, that puts the words on the singing: for lyrics of
/// a recording with another intro. `None` when no place is clearly better than every other, or
/// the file would not be good there either.
pub fn find_place(lines: &[TimedLine], notes: &[MelodyNote], from: i64, to: i64) -> Option<i64> {
    let words: Vec<u64> =
        lines.iter().flat_map(|l| &l.words).filter_map(|word| word.start_ms).collect();
    let (times, marks, near) = if words.len() >= FIT_WORDS {
        (words, notes.iter().map(|n| n.start_ms).collect(), FIT_NEAR_MS)
    } else {
        let starts: Vec<u64> =
            lines.iter().filter(|l| !l.words.is_empty()).map(|l| l.start_ms).collect();
        (starts, begins(notes), NEAR_MS)
    };
    if times.len() < PLACE_LINES || marks.is_empty() || from > to {
        return None;
    }
    let shares: Vec<(i64, f32)> = (from / PLACE_STEP_MS..=to / PLACE_STEP_MS)
        .map(|step| step * PLACE_STEP_MS)
        .map(|by| (by, share_near(&times, &marks, by, near)))
        .collect();
    let best = shares.iter().map(|(_, share)| *share).fold(0.0, f32::max);
    // The middle of the places that are as good: the limit for "near" is wider than a step.
    let top: Vec<i64> =
        shares.iter().filter(|(_, share)| *share >= best).map(|(by, _)| *by).collect();
    let (first, last) = (*top.first()?, *top.last()?);
    if last - first > PLACE_ALONE_MS {
        return None;
    }
    let by = first.midpoint(last);
    let others: Vec<f32> = shares
        .iter()
        .filter(|(other, _)| (other - by).abs() > PLACE_ALONE_MS)
        .map(|(_, share)| *share)
        .collect();
    let mean = others.iter().sum::<f32>() / others.len().max(1) as f32;
    let spread = (others.iter().map(|s| (s - mean).powi(2)).sum::<f32>()
        / others.len().max(1) as f32)
        .sqrt();
    let next = others.iter().copied().fold(0.0, f32::max);
    // How far the best is above the ordinary, and above the best of the other places.
    if best - mean < PLACE_ABOVE * spread || best - mean < PLACE_LEAD * (next - mean) {
        return None;
    }
    let moved: Vec<TimedLine> = lines
        .iter()
        .map(|line| TimedLine {
            start_ms: line.start_ms.saturating_add_signed(by),
            words: line
                .words
                .iter()
                .map(|word| TimedWord {
                    start_ms: word.start_ms.map(|ms| ms.saturating_add_signed(by)),
                    text: word.text.clone(),
                })
                .collect(),
        })
        .collect();
    make(&moved, notes).is_good().then_some(by)
}

/// See [`MadeFile::fit`].
fn fit(lines: &[TimedLine], notes: &[MelodyNote]) -> Option<f32> {
    let times: Vec<u64> =
        lines.iter().flat_map(|l| &l.words).filter_map(|word| word.start_ms).collect();
    if times.len() < FIT_WORDS || notes.is_empty() {
        return None;
    }
    let share = |moved: i64| {
        let near = |time: &&u64| {
            let Some(time) = time.checked_add_signed(moved) else { return false };
            let next = notes.partition_point(|n| n.start_ms < time);
            let close =
                |i: usize| notes.get(i).is_some_and(|n| n.start_ms.abs_diff(time) <= FIT_NEAR_MS);
            close(next) || (next > 0 && close(next - 1))
        };
        times.iter().filter(near).count() as f32 / times.len() as f32
    };
    // All words a little early or late is common, and no other place.
    let here = (-4..=4).map(|step| share(step * 50)).fold(0.0, f32::max);
    let elsewhere: Vec<f32> =
        (13..=100).flat_map(|step| [share(-step * 50), share(step * 50)]).collect();
    let count = elsewhere.len() as f32;
    let mean = elsewhere.iter().sum::<f32>() / count;
    let spread = (elsewhere.iter().map(|s| (s - mean).powi(2)).sum::<f32>() / count).sqrt();
    (spread > 0.0).then(|| (here - mean) / spread)
}

fn one_tone(notes: &[MelodyNote]) -> f32 {
    let mut tones = std::collections::HashMap::<i32, u64>::new();
    for note in notes {
        *tones.entry(note.midi).or_default() += note.duration_ms;
    }
    let all: u64 = tones.values().sum();
    tones.values().max().map_or(0.0, |most| *most as f32 / all.max(1) as f32)
}

fn weight(words: &[TimedWord], language: Language) -> f32 {
    line_syllables(words, language).iter().map(|s| s.weight).sum::<f32>().max(1.0)
}

/// Makes the file. `lines` in the order they are sung, `notes` as [`crate::melody::melody`]
/// gives them.
pub fn make(lines: &[TimedLine], notes: &[MelodyNote]) -> MadeFile {
    let mut made = Vec::new();
    let (mut words, mut covered, mut used) = (0, 0, 0);
    let mut next_note = 0;
    let texts: Vec<String> = lines
        .iter()
        .map(|l| l.words.iter().map(|w| w.text.trim()).collect::<Vec<_>>().join(" "))
        .collect();
    let languages = language::of_lines(&texts);
    let pace = pace(lines, &languages);
    for (i, line) in lines.iter().enumerate() {
        if line.words.is_empty() {
            continue;
        }
        let language = languages[i];
        words += line.words.len();
        let count = line_syllables(&line.words, language).len() as u64;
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
        if !here.is_empty() {
            covered += line.words.len();
        }
        let mut out = Vec::new();
        if line.words.iter().all(|w| w.start_ms.is_some()) {
            lay_timed((line, language), here, until, &mut out);
            // Not by what each word got: a word's time a little off says nothing about whether
            // the words belong to the singing.
            used += here.iter().map(|n| n.duration_ms).sum::<u64>();
        } else {
            let length = pace.map_or(f32::INFINITY, |p| p * weight(&line.words, language));
            lay_words((&line.words, language), here, (line.start_ms, length), &mut out);
            used += out.iter().map(|n| n.duration_ms).sum::<u64>();
        }
        if !out.is_empty() {
            made.push(out);
        }
    }
    let sung: u64 = notes.iter().map(|n| n.duration_ms).sum();
    MadeFile {
        method: METHOD,
        lines: made,
        covered: covered as f32 / words.max(1) as f32,
        on_start: on_start(lines, notes),
        used: used as f32 / sung.max(1) as f32,
        one_tone: one_tone(notes),
        fit: fit(lines, notes),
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
        use Language::{Cebuano, English, German, Swedish, Tagalog, Unknown};
        for (language, words) in [
            (English, "ba-na-na win-ter, time lit-tle the psst さ-く-ら rai-ning"),
            (Swedish, "må-ne stjär-na ha-ve säng"),
            (German, "lie-be mei-ne hal-te du"),
            (Tagalog, "ma-a-a-ri ba-ba-e ta-o ka-hit m-ga ba-hay ha-li-ka nga-yon ka-ngi-nang"),
            (Tagalog, "hang-gang mang-ga i-yong u-u-wi sa'-yo i-kaw"),
            (Cebuano, "ka-a-yo M-ga, bu-ot"),
            (Unknown, "ti-me lu-na sue-ño"),
        ] {
            for word in words.split(' ') {
                let whole = word.replace('-', "");
                assert_eq!(syllables(&whole, language).join("-"), word, "{language:?}");
            }
        }
        assert_eq!(syllables("oo", Tagalog), ["o", "o"]);
        assert_eq!(syllables("baby", Tagalog), ["ba", "by"]);
    }

    #[test]
    fn a_line_is_split_by_its_own_language() {
        let lines =
            [line(1000, "ikaw ang tao sa bahay"), line(5000, "you are the time of my life")];
        let notes: Vec<_> = (0..16).map(|i| note(1000 + i * 500, 450, 60 + i as i32 % 3)).collect();
        let made = make(&lines, &notes);
        assert_eq!(texts(&made.lines[0]), ["i", "kaw ", "ang ", "ta", "o ", "sa ", "ba", "hay "]);
        let said = |line: &[MadeNote]| texts(line).into_iter().filter(|t| !t.is_empty()).count();
        assert_eq!(said(&made.lines[1]), 7);
    }

    /// A made-up song of `count` lines at uneven times, and the notes that sing them.
    fn song(count: u64, seed: u64, word_times: bool) -> (Vec<TimedLine>, Vec<MelodyNote>) {
        let mut state = seed;
        let mut random = |below: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % below
        };
        let (mut lines, mut notes, mut at) = (Vec::new(), Vec::new(), 40_000);
        for _ in 0..count {
            let words = (0..4 + random(3))
                .map(|_| {
                    let length = 220 + random(300);
                    notes.push(note(at, length, 57 + random(8) as i32));
                    let word = TimedWord { start_ms: word_times.then_some(at), text: "la".into() };
                    at += length + random(120);
                    word
                })
                .collect::<Vec<_>>();
            let start = notes[notes.len() - words.len()].start_ms;
            lines.push(TimedLine { start_ms: start, words });
            at += 400 + random(2_500);
        }
        (lines, notes)
    }

    fn moved(lines: &[TimedLine], by: i64) -> Vec<TimedLine> {
        lines
            .iter()
            .map(|l| TimedLine {
                start_ms: l.start_ms.saturating_add_signed(by),
                words: l
                    .words
                    .iter()
                    .map(|w| TimedWord {
                        start_ms: w.start_ms.map(|ms| ms.saturating_add_signed(by)),
                        text: w.text.clone(),
                    })
                    .collect(),
            })
            .collect()
    }

    #[test]
    fn words_for_another_intro_find_their_place() {
        for word_times in [false, true] {
            for seed in 1..=20 {
                let (mut lines, notes) = song(30, seed, word_times);
                // People time the lines: most a little off, and some a lot.
                for (i, line) in lines.iter_mut().enumerate() {
                    let off = if i % 4 == 0 { 700 } else { (i as i64 * 97) % 300 - 150 };
                    line.start_ms = line.start_ms.saturating_add_signed(off);
                    for word in &mut line.words {
                        word.start_ms = word.start_ms.map(|ms| ms.saturating_add_signed(off));
                    }
                }
                for by in [-21_000, -7_300, 4_200, 18_450] {
                    let found = find_place(&moved(&lines, by), &notes, -30_000, 30_000);
                    let found = found.unwrap_or_else(|| panic!("song {seed} moved {by}"));
                    assert!((found + by).abs() <= 150, "song {seed} moved {by}: {found}");
                }
            }
        }
    }

    #[test]
    fn the_words_of_another_song_find_no_place() {
        let mut taken = 0;
        for word_times in [false, true] {
            for seed in 1..=60 {
                let (lines, _) = song(30, seed, word_times);
                let (_, notes) = song(30, seed + 1_000, word_times);
                taken += usize::from(find_place(&lines, &notes, -30_000, 30_000).is_some());
            }
        }
        assert_eq!(taken, 0, "of 120");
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
    fn words_with_times_from_elsewhere_in_the_song_do_not_fit() {
        // 60 words at uneven distances, five to a line, and a note for each.
        let mut at = 1000;
        let times: Vec<u64> = (0..60)
            .map(|i: u64| {
                at += 250 + i * i * 37 % 500;
                at
            })
            .collect();
        let notes: Vec<MelodyNote> =
            (60..).zip(&times).map(|(i, t)| note(*t, 200, 60 + i % 5)).collect();
        let song = |late: u64| -> Vec<TimedLine> {
            let line =
                |five: &[u64]| timed(&five.iter().map(|t| (t + late, "la")).collect::<Vec<_>>());
            times.chunks(5).map(line).collect()
        };
        assert!(make(&song(0), &notes).fit.unwrap() >= MIN_FIT);
        assert!(make(&song(150), &notes).fit.unwrap() >= MIN_FIT, "a little late");
        assert!(make(&song(3000), &notes).fit.unwrap() < MIN_FIT);
        assert!(make(&song(0)[..2], &notes).fit.is_none(), "too few words to tell");
        assert!(make(&[line(0, &"la ".repeat(80))], &notes).fit.is_none(), "no times to judge");
    }

    #[test]
    fn times_for_each_word_are_kept() {
        let mut timed = line(1000, "sun two");
        timed.words[0].start_ms = Some(1000);
        timed.words[1].start_ms = Some(1600);
        let made = make(&[timed], &[note(1000, 1000, 60)]);
        let got: Vec<_> = made.lines[0].iter().map(|n| (n.start_ms, n.text.as_str())).collect();
        assert_eq!(got, [(1000, "sun "), (1600, "two ")]);
    }

    /// Words with a time each, from the line's start on.
    fn timed(words: &[(u64, &str)]) -> TimedLine {
        let words: Vec<TimedWord> = words
            .iter()
            .map(|(at, text)| TimedWord { start_ms: Some(*at), text: (*text).to_owned() })
            .collect();
        TimedLine { start_ms: words[0].start_ms.unwrap(), words }
    }

    fn sung(line: &[MadeNote]) -> Vec<(u64, &str, bool)> {
        line.iter().map(|n| (n.start_ms, n.text.as_str(), n.no_pitch)).collect()
    }

    #[test]
    fn a_word_without_a_note_keeps_its_time_and_says_that_it_has_no_pitch() {
        // Nothing is heard at "two", and only the end of "four".
        let words = timed(&[(1000, "sun"), (1600, "two"), (2000, "three"), (2600, "four")]);
        let notes = [note(1000, 500, 60), note(2000, 500, 64), note(3200, 400, 67)];
        let made = make(&[words], &notes);
        assert_eq!(
            sung(&made.lines[0]),
            [
                (1000, "sun ", false),
                (1600, "two ", true),
                (2000, "three ", false),
                (2600, "four ", true),
                (3200, "", false),
            ]
        );
        let ends: Vec<u64> = made.lines[0].iter().map(|n| n.start_ms + n.duration_ms).collect();
        let starts = made.lines[0].iter().skip(1).map(|n| n.start_ms);
        assert!(ends.iter().zip(starts).all(|(end, next)| *end <= next), "{ends:?}");
        // Drawn beside the note before it.
        assert_eq!(made.lines[0][1].midi, 60);
    }

    #[test]
    fn words_close_together_are_all_kept() {
        let words = timed(&[(1000, "a"), (1040, "b"), (1040, "c"), (1100, "d")]);
        let made = make(&[words], &[note(1000, 600, 60)]);
        assert_eq!(texts(&made.lines[0]).concat(), "a b c d ");
        assert!(made.lines[0].iter().all(|n| n.duration_ms > 0));
    }

    #[test]
    fn word_times_do_not_decide_whether_the_words_belong_to_the_singing() {
        let notes: Vec<MelodyNote> = (0..12)
            .map(|i| note(i / 3 * 4000 + i % 3 * 500, 300, 60 + i32::try_from(i % 3).unwrap()))
            .collect();
        // Each word just after its note, so that the last one finds none.
        let right: Vec<TimedLine> = (0..4)
            .map(|i| i * 4000 + 200)
            .map(|t| timed(&[(t, "one"), (t + 620, "two"), (t + 1120, "three")]))
            .collect();
        let made = make(&right, &notes);
        assert!(made.is_good(), "{} {} {}", made.covered, made.on_start, made.used);
        // No singing at all where these are.
        let wrong: Vec<TimedLine> = (0..4)
            .map(|i| i * 4000 + 2000)
            .map(|t| timed(&[(t, "one"), (t + 300, "two"), (t + 800, "three")]))
            .collect();
        assert!(!make(&wrong, &notes).is_good());
    }
}
