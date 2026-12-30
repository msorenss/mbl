//! A sung melody as notes (karaoke K6): pitch of a separated vocal track with YIN, held
//! pitches joined into notes on the semitone grid. The notes play the part of an UltraStar
//! file's: bars to sing along to and a score for each singer.

use serde::{Deserialize, Serialize};

/// The pitch is followed at this rate after downsampling.
const RATE: f32 = 11_025.0;
/// 46 ms windows, one every 10 ms.
const WINDOW: usize = 512;
const LOWEST_HZ: f32 = 70.0;
const HIGHEST_HZ: f32 = 1_100.0;
/// YIN's threshold, and the worst dip still taken as a pitch.
const THRESHOLD: f32 = 0.15;
const UNSURE: f32 = 0.35;
/// Shortest note kept, and the most a note may wander (semitones) before a new one starts.
const SHORTEST_MS: u64 = 90;
const WANDER: f32 = 0.8;
/// Notes of the same pitch this close are one.
const JOIN_MS: u64 = 50;
/// A note starts where the voice is first heard after a pause of this, at most this much earlier
/// than its pitch is held: singers slide into notes, and consonants have no pitch.
const PAUSE_FRAMES: usize = 10;
const MAX_LEAD_FRAMES: usize = 60;
/// Heard: this share of the loud singing, in windows of 20 ms.
const HEARD: f32 = 0.15;
pub const MAX_NOTES: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MelodyNote {
    pub start_ms: u64,
    pub duration_ms: u64,
    /// MIDI note number (60 is middle C).
    pub midi: i32,
}

/// The pitch of one window in Hz, or `None` when it has none (YIN, de Cheveigné & Kawahara).
fn yin(frame: &[f32], max_lag: usize, min_lag: usize, diff: &mut [f32]) -> Option<f32> {
    let span = frame.len() - max_lag;
    for (lag, d) in diff.iter_mut().enumerate().take(max_lag + 1).skip(1) {
        *d = (0..span).map(|i| (frame[i] - frame[i + lag]).powi(2)).sum();
    }
    // Cumulative mean normalised difference.
    diff[0] = 1.0;
    let mut running = 0.0;
    for (lag, d) in diff.iter_mut().enumerate().take(max_lag + 1).skip(1) {
        running += *d;
        *d = if running > 0.0 { *d * lag as f32 / running } else { 1.0 };
    }
    let mut pick = None;
    let mut lag = min_lag;
    while lag <= max_lag {
        if diff[lag] < THRESHOLD {
            while lag < max_lag && diff[lag + 1] < diff[lag] {
                lag += 1;
            }
            pick = Some(lag);
            break;
        }
        lag += 1;
    }
    let lag = match pick {
        Some(l) => l,
        None => {
            let (l, d) =
                (min_lag..=max_lag).map(|l| (l, diff[l])).min_by(|a, b| a.1.total_cmp(&b.1))?;
            if d > UNSURE {
                return None;
            }
            l
        }
    };
    // Between samples: the parabola through the dip and its neighbours.
    let exact = if lag > 1 && lag < max_lag {
        let (a, b, c) = (diff[lag - 1], diff[lag], diff[lag + 1]);
        let den = a - 2.0 * b + c;
        if den.abs() > f32::EPSILON { lag as f32 + 0.5 * (a - c) / den } else { lag as f32 }
    } else {
        lag as f32
    };
    let hz = RATE / exact;
    (LOWEST_HZ..=HIGHEST_HZ).contains(&hz).then_some(hz)
}

fn median(values: &mut [f32]) -> f32 {
    values.sort_by(f32::total_cmp);
    values[values.len() / 2]
}

/// The pitch every 10 ms of a mono vocal track at `rate` Hz, as MIDI numbers with fractions.
pub fn pitch_track(samples: &[f32], rate: u32) -> Vec<Option<f32>> {
    follow(samples, rate).0
}

/// The pitch every 10 ms, and whether the voice is heard there.
fn follow(samples: &[f32], rate: u32) -> (Vec<Option<f32>>, Vec<bool>) {
    // Average blocks of samples down to about 11 kHz; voices sit far below its Nyquist.
    let step = ((rate as f32 / RATE).round() as usize).max(1);
    let rate = rate as f32 / step as f32;
    let low: Vec<f32> =
        samples.chunks(step).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    let hop = rate / 100.0;
    let max_lag = ((rate / LOWEST_HZ) as usize).min(WINDOW - 64);
    let min_lag = ((rate / HIGHEST_HZ) as usize).max(2);
    if low.len() < WINDOW || hop < 1.0 {
        return (Vec::new(), Vec::new());
    }
    let frames = ((low.len() - WINDOW) as f32 / hop) as usize + 1;
    // The nearest sample to every 10 ms: a rounded hop (110 for 110.25) would let the times
    // drift by 0.4 s over three minutes.
    let window = |f: usize| {
        let start = ((f as f64 * f64::from(hop)).round() as usize).min(low.len() - WINDOW);
        &low[start..start + WINDOW]
    };
    let rms: Vec<f32> = (0..frames)
        .map(|f| (window(f).iter().map(|v| v * v).sum::<f32>() / WINDOW as f32).sqrt())
        .collect();
    // Quiet windows are breaths and bleed from the backing: under a tenth of the loud singing.
    let mut sorted = rms.clone();
    sorted.sort_by(f32::total_cmp);
    let loud = sorted[(sorted.len() * 95 / 100).min(sorted.len() - 1)];
    let gate = (loud * 0.1).max(1e-3);
    let short = (hop * 2.0) as usize;
    let heard = (0..frames)
        .map(|f| {
            let power = window(f)[..short].iter().map(|v| v * v).sum::<f32>() / short as f32;
            power.sqrt() >= (loud * HEARD).max(1e-3)
        })
        .collect();
    let mut diff = vec![0.0f32; max_lag + 1];
    let raw: Vec<Option<f32>> = (0..frames)
        .map(|f| {
            if rms[f] < gate {
                return None;
            }
            let hz = yin(window(f), max_lag, min_lag, &mut diff)?;
            Some(69.0 + 12.0 * (hz / 440.0).log2())
        })
        .collect();
    // A median over five windows takes out single octave slips.
    let track = (0..raw.len())
        .map(|i| {
            raw[i]?;
            let mut around: Vec<f32> = raw[i.saturating_sub(2)..(i + 3).min(raw.len())]
                .iter()
                .flatten()
                .copied()
                .collect();
            Some(median(&mut around))
        })
        .collect();
    (track, heard)
}

/// Lets the notes after a pause start where the voice is first heard.
fn start_when_heard(notes: &mut [MelodyNote], heard: &[bool]) {
    let mut free_from = 0;
    for note in notes {
        let held = (note.start_ms / 10) as usize;
        let after = note.start_ms + note.duration_ms;
        let (mut first, mut quiet) = (held, 0);
        for frame in (free_from..held.min(heard.len())).rev() {
            if heard[frame] {
                first = frame;
                quiet = 0;
            } else {
                quiet += 1;
            }
            if quiet == PAUSE_FRAMES || held - first > MAX_LEAD_FRAMES {
                break;
            }
        }
        // Without a pause it may as well be the end of the note before.
        if quiet == PAUSE_FRAMES && held - first <= MAX_LEAD_FRAMES {
            note.start_ms = first as u64 * 10;
            note.duration_ms = after - note.start_ms;
        }
        free_from = after.div_ceil(10) as usize;
    }
}

/// Notes from a pitch track (one value every 10 ms).
pub fn notes_from_pitch(track: &[Option<f32>]) -> Vec<MelodyNote> {
    let mut notes: Vec<MelodyNote> = Vec::new();
    let mut current: Option<(usize, Vec<f32>)> = None;
    let close = |start: usize, values: &mut Vec<f32>, notes: &mut Vec<MelodyNote>| {
        let duration_ms = values.len() as u64 * 10;
        if duration_ms < SHORTEST_MS {
            return;
        }
        let midi = median(values).round() as i32;
        let start_ms = start as u64 * 10;
        if let Some(last) = notes.last_mut()
            && last.midi == midi
            && start_ms <= last.start_ms + last.duration_ms + JOIN_MS
        {
            last.duration_ms = start_ms + duration_ms - last.start_ms;
            return;
        }
        if notes.len() < MAX_NOTES {
            notes.push(MelodyNote { start_ms, duration_ms, midi });
        }
    };
    for (i, value) in track.iter().enumerate() {
        let fits = match (value, &current) {
            (Some(v), Some((_, values))) => {
                let mut sorted = values.clone();
                (v - median(&mut sorted)).abs() < WANDER
            }
            _ => false,
        };
        if fits {
            if let (Some(v), Some((_, values))) = (value, current.as_mut()) {
                values.push(*v);
            }
            continue;
        }
        if let Some((start, mut values)) = current.take() {
            close(start, &mut values, &mut notes);
        }
        current = value.map(|v| (i, vec![v]));
    }
    if let Some((start, mut values)) = current.take() {
        close(start, &mut values, &mut notes);
    }
    notes
}

/// Notes of a mono vocal track.
pub fn melody(samples: &[f32], rate: u32) -> Vec<MelodyNote> {
    let (track, heard) = follow(samples, rate);
    let mut notes = notes_from_pitch(&track);
    start_when_heard(&mut notes, &heard);
    notes
}

/// Times written before the pitch was followed every 10 ms exactly: windows were 110 samples
/// apart at 11 025 Hz but counted as 10 ms.
pub fn undo_drift(notes: &mut [MelodyNote]) {
    let exact = |ms: u64| (ms as f64 * 110.0 / 110.25).round() as u64;
    for note in notes {
        note.start_ms = exact(note.start_ms);
        note.duration_ms = exact(note.duration_ms);
    }
}

/// Step of the search in [`find_shift`].
const SHIFT_FRAME_MS: i64 = 20;
/// The share of the file's notes that must be sung in the recording, and how much better than
/// any other shift the best one must be. Three real songs gave 0.48–0.73 and at least 2.1
/// times the next best; files for other songs 0.16 at most.
const SHIFT_MIN_SCORE: f64 = 0.25;
const SHIFT_MIN_LEAD: f64 = 1.4;
/// Too little to tell from: less than this much sung.
const SHIFT_MIN_SUNG_MS: i64 = 5_000;
/// Closer than this the file fits as it is: singers are seldom nearer the beat.
const SHIFT_FITS_MS: i64 = 100;

/// How much later (ms, negative: earlier) the notes of a karaoke file must come to lie on the
/// voice in a recording, up to `max_ms` either way. Pitches are compared without octaves, and
/// the recording may be in another key. `None` when no shift clearly fits (another song, a
/// remix).
pub fn find_shift(file: &[MelodyNote], voice: &[MelodyNote], max_ms: i64) -> Option<i64> {
    let end = file.iter().chain(voice).map(|n| n.start_ms + n.duration_ms).max()?;
    // Files come from people: a wild time must not ask for gigabytes.
    let frames = (end.min(3_600_000) as i64 / SHIFT_FRAME_MS + 1) as usize;
    let lay_out = |notes: &[MelodyNote]| {
        let mut out = vec![-1i32; frames];
        for note in notes {
            let from = (note.start_ms as i64 / SHIFT_FRAME_MS) as usize;
            let to = ((note.start_ms + note.duration_ms) as i64 / SHIFT_FRAME_MS) as usize;
            for frame in out.iter_mut().take(to).skip(from) {
                *frame = note.midi.rem_euclid(12);
            }
        }
        out
    };
    let voice = lay_out(voice);
    let sung: Vec<(i64, i32)> = lay_out(file)
        .into_iter()
        .enumerate()
        .filter(|(_, pitch)| *pitch >= 0)
        .map(|(at, pitch)| (at as i64, pitch))
        .collect();
    if (sung.len() as i64) * SHIFT_FRAME_MS < SHIFT_MIN_SUNG_MS {
        return None;
    }
    let steps = max_ms / SHIFT_FRAME_MS;
    let scores: Vec<(i64, f64)> = (-steps..=steps)
        .map(|shift| {
            // How often the voice is each number of semitones above the file.
            let mut above = [0u32; 12];
            for (at, pitch) in &sung {
                if let Ok(at) = usize::try_from(at + shift)
                    && let Some(&heard) = voice.get(at)
                    && heard >= 0
                {
                    above[(heard - pitch).rem_euclid(12) as usize] += 1;
                }
            }
            // The best key; a semitone beside it counts half (a voice slides into its notes).
            let best = (0..12)
                .map(|k| 2 * above[k] + above[(k + 1) % 12] + above[(k + 11) % 12])
                .max()
                .unwrap_or(0);
            (shift * SHIFT_FRAME_MS, f64::from(best) / 2.0 / sung.len() as f64)
        })
        .collect();
    let (shift, score) = scores.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let next = scores
        .iter()
        .filter(|(other, _)| (other - shift).abs() > 1_000)
        .map(|(_, score)| *score)
        .fold(0.0, f64::max);
    if score < SHIFT_MIN_SCORE || score < next * SHIFT_MIN_LEAD {
        return None;
    }
    Some(if shift.abs() < SHIFT_FITS_MS { 0 } else { shift })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up tune: notes of uneven length and pitch from a small generator.
    fn tune(seed: u64, count: usize) -> Vec<MelodyNote> {
        let mut state = seed;
        let mut next = |below: u64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888);
            (state >> 33) % below
        };
        let mut at = 12_000;
        (0..count)
            .map(|_| {
                let note = MelodyNote {
                    start_ms: at,
                    duration_ms: 200 + next(500),
                    midi: 55 + next(14) as i32,
                };
                at += note.duration_ms + next(400);
                note
            })
            .collect()
    }

    #[test]
    fn a_file_for_another_recording_is_moved_onto_the_voice() {
        let file = tune(7, 120);
        // The video starts 7.3 s later, sung an octave and two semitones up, every fifth note
        // missed.
        let voice: Vec<MelodyNote> = file
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 5 != 0)
            .map(|(_, n)| MelodyNote { start_ms: n.start_ms + 7_300, midi: n.midi + 14, ..*n })
            .collect();
        assert_eq!(find_shift(&file, &voice, 30_000), Some(7_300));
        assert_eq!(find_shift(&voice, &file, 30_000), Some(-7_300));
        assert_eq!(find_shift(&file, &file, 30_000), Some(0));
        assert_eq!(find_shift(&file, &tune(99, 120), 30_000), None, "another song");
        assert_eq!(find_shift(&file[..5], &voice, 30_000), None, "too little to tell");
        assert_eq!(find_shift(&file, &[], 30_000), None);
    }

    #[test]
    fn times_do_not_drift_through_a_long_song() {
        let audio = sung(&[(1.0, 1.5, 220.0), (118.0, 118.5, 330.0)], 44_100, 120.0);
        let notes = melody(&audio, 44_100);
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes[1].start_ms.abs_diff(118_000) <= 60, "{notes:?}");
        let mut old = vec![MelodyNote { start_ms: 180_409, duration_ms: 500, midi: 60 }];
        undo_drift(&mut old);
        assert_eq!((old[0].start_ms, old[0].duration_ms), (180_000, 499));
    }

    /// `(start s, end s, Hz)` tones (with a little overtone) in silence.
    fn sung(parts: &[(f32, f32, f32)], rate: u32, total: f32) -> Vec<f32> {
        let n = (total * rate as f32) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / rate as f32;
                parts
                    .iter()
                    .filter(|(a, b, _)| t >= *a && t < *b)
                    .map(|(_, _, hz)| {
                        let p = 2.0 * std::f32::consts::PI * hz * t;
                        0.4 * p.sin() + 0.15 * (2.0 * p).sin()
                    })
                    .sum()
            })
            .collect()
    }

    #[test]
    fn held_tones_become_notes_on_the_grid() {
        // A3 (57), E4 (64), then C5 (72) after a gap; slightly out of tune.
        let audio = sung(&[(0.5, 1.2, 222.0), (1.2, 2.0, 327.0), (2.5, 3.0, 526.0)], 44_100, 3.5);
        let notes = melody(&audio, 44_100);
        let midis: Vec<i32> = notes.iter().map(|n| n.midi).collect();
        assert_eq!(midis, vec![57, 64, 72], "{notes:?}");
        let near = |a: u64, b: u64| a.abs_diff(b) <= 60;
        assert!(near(notes[0].start_ms, 500) && near(notes[1].start_ms, 1200), "{notes:?}");
        assert!(near(notes[2].start_ms, 2500) && near(notes[2].duration_ms, 500), "{notes:?}");
    }

    #[test]
    fn a_phrase_starts_where_the_voice_is_heard() {
        // A slide of 300 ms up into a held A3, and a hiss before the second.
        let rate = 44_100;
        let mut phase = 0.0f32;
        let mut noise = 1u32;
        let audio: Vec<f32> = (0..rate as usize * 4)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let hz = if t < 0.8 { 110.0 + (t - 0.5).max(0.0) * 366.0 } else { 220.0 };
                phase += std::f32::consts::TAU * hz / rate as f32;
                noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                match t {
                    t if (0.5..1.5).contains(&t) || (2.7..3.4).contains(&t) => 0.4 * phase.sin(),
                    t if (2.5..2.7).contains(&t) => ((noise >> 16) as f32 / 65_536.0 - 0.5) * 0.8,
                    _ => 0.0,
                }
            })
            .collect();
        let notes = melody(&audio, rate);
        for at in [500, 2_500] {
            assert!(notes.iter().any(|n| n.start_ms.abs_diff(at) <= 30), "{at}: {notes:?}");
        }
        let far = [MelodyNote { start_ms: 2_000, duration_ms: 500, midi: 60 }];
        for heard_from in [100, 195] {
            let heard: Vec<bool> = (0..300).map(|f| f >= heard_from).collect();
            let mut notes = far;
            start_when_heard(&mut notes, &heard);
            let start = if heard_from == 195 { 1_950 } else { 2_000 };
            assert_eq!(
                (notes[0].start_ms, notes[0].start_ms + notes[0].duration_ms),
                (start, 2_500)
            );
        }
    }

    #[test]
    fn silence_and_short_blips_give_nothing() {
        assert!(melody(&vec![0.0; 44_100], 44_100).is_empty());
        let blip = sung(&[(0.5, 0.55, 300.0)], 44_100, 1.0);
        assert!(melody(&blip, 44_100).is_empty());
    }

    #[test]
    fn a_short_gap_of_the_same_pitch_is_one_note() {
        let track: Vec<Option<f32>> =
            (0..40).map(|i| if (20..23).contains(&i) { None } else { Some(60.1) }).collect();
        let notes = notes_from_pitch(&track);
        assert_eq!(notes, vec![MelodyNote { start_ms: 0, duration_ms: 400, midi: 60 }]);
    }
}
