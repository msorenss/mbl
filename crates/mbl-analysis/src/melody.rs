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
    // Average blocks of samples down to about 11 kHz; voices sit far below its Nyquist.
    let step = ((rate as f32 / RATE).round() as usize).max(1);
    let rate = rate as f32 / step as f32;
    let low: Vec<f32> =
        samples.chunks(step).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    let hop = (rate / 100.0).round() as usize;
    let max_lag = ((rate / LOWEST_HZ) as usize).min(WINDOW - 64);
    let min_lag = ((rate / HIGHEST_HZ) as usize).max(2);
    if low.len() < WINDOW || hop == 0 {
        return Vec::new();
    }
    let frames = (low.len() - WINDOW) / hop + 1;
    let rms: Vec<f32> = (0..frames)
        .map(|f| {
            let w = &low[f * hop..f * hop + WINDOW];
            (w.iter().map(|v| v * v).sum::<f32>() / WINDOW as f32).sqrt()
        })
        .collect();
    // Quiet windows are breaths and bleed from the backing: under a tenth of the loud singing.
    let mut sorted = rms.clone();
    sorted.sort_by(f32::total_cmp);
    let loud = sorted[(sorted.len() * 95 / 100).min(sorted.len() - 1)];
    let gate = (loud * 0.1).max(1e-3);
    let mut diff = vec![0.0f32; max_lag + 1];
    let raw: Vec<Option<f32>> = (0..frames)
        .map(|f| {
            if rms[f] < gate {
                return None;
            }
            let hz = yin(&low[f * hop..f * hop + WINDOW], max_lag, min_lag, &mut diff)?;
            Some(69.0 + 12.0 * (hz / 440.0).log2())
        })
        .collect();
    // A median over five windows takes out single octave slips.
    (0..raw.len())
        .map(|i| {
            raw[i]?;
            let mut around: Vec<f32> = raw[i.saturating_sub(2)..(i + 3).min(raw.len())]
                .iter()
                .flatten()
                .copied()
                .collect();
            Some(median(&mut around))
        })
        .collect()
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
    notes_from_pitch(&pitch_track(samples, rate))
}

#[cfg(test)]
mod tests {
    use super::*;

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
