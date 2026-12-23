//! Lines two recordings of the same song up by their music (karaoke K7 Y7d): a karaoke version
//! has no voice to compare, but its chords come in the same order as the original's.

use crate::sonic::fft;

/// Samples a second the sound is read at.
pub const RATE: u32 = 11_025;
const WINDOW: usize = 4096;
/// Frames a second.
const FRAMES: usize = 10;
/// How alike the recordings must be (1 = the same). Karaoke versions of two songs gave
/// 0.28–0.62 against their original, and at most 0.13 against another song.
const MIN_SCORE: f32 = 0.22;
/// How much better the best shift must be than those more than a second away: music repeats.
const MIN_LEAD: f32 = 1.3;

/// How strong each of the 12 notes is, less what is normal for the song.
pub type Chroma = [f32; 12];

/// Where another recording of a song is against the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusicMatch {
    /// Positive: everything comes later in the other recording.
    pub shift_ms: i64,
    /// How many semitones higher it is played (−5…6).
    pub semitones: i32,
}

/// The notes heard ten times a second in mono sound at [`RATE`].
pub fn chroma(samples: &[f32]) -> Vec<Chroma> {
    let hz = |bin: usize| bin as f32 * RATE as f32 / WINDOW as f32;
    let notes: Vec<(usize, usize)> = (1..WINDOW / 2)
        .filter(|b| (65.0..2_100.0).contains(&hz(*b)))
        .map(|b| (b, (69.0 + 12.0 * (hz(b) / 440.0).log2()).round() as usize % 12))
        .collect();
    let hann: Vec<f64> = (0..WINDOW)
        .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (WINDOW - 1) as f64).cos())
        .collect();
    let mut out = Vec::new();
    // The nearest sample to every tenth of a second, so the times do not drift.
    while let Some(window) = {
        let start = out.len() * RATE as usize / FRAMES;
        samples.get(start..start + WINDOW)
    } {
        let mut re: Vec<f64> = window.iter().zip(&hann).map(|(s, h)| f64::from(*s) * h).collect();
        let mut im = vec![0.0; WINDOW];
        fft(&mut re, &mut im);
        let mut frame: Chroma = [0.0; 12];
        for &(bin, note) in &notes {
            // Compressed, so the bass drum does not drown the chords.
            frame[note] += (1.0 + 20.0 * re[bin].hypot(im[bin])).ln() as f32;
        }
        let mean = frame.iter().sum::<f32>() / 12.0;
        frame.iter_mut().for_each(|v| *v -= mean);
        let norm = frame.iter().map(|v| v * v).sum::<f32>().sqrt();
        frame.iter_mut().for_each(|v| *v = if norm > 1e-3 { *v / norm } else { 0.0 });
        out.push(frame);
    }
    // The song's own key says nothing about where in the song we are.
    let count = out.len().max(1) as f32;
    let mut usual: Chroma = [0.0; 12];
    out.iter().for_each(|f| usual.iter_mut().zip(f).for_each(|(u, v)| *u += v / count));
    out.iter_mut().for_each(|f| f.iter_mut().zip(&usual).for_each(|(v, u)| *v -= u));
    out
}

/// How alike the parts that overlap are when `b` comes `shift` frames later, `up` semitones
/// higher.
fn alike(a: &[Chroma], b: &[Chroma], shift: i64, up: usize) -> f32 {
    let (from_a, from_b) = (shift.min(0).unsigned_abs() as usize, shift.max(0) as usize);
    a.iter()
        .skip(from_a)
        .zip(b.iter().skip(from_b))
        .map(|(x, y)| (0..12).map(|n| x[n] * y[(n + up) % 12]).sum::<f32>())
        .sum()
}

fn energy(frames: &[Chroma]) -> f32 {
    frames.iter().flatten().map(|v| v * v).sum()
}

/// Where `other` is against `original`, at most `max_ms` either way, or `None` when it is
/// another song, another arrangement, or played at another speed.
pub fn match_music(original: &[Chroma], other: &[Chroma], max_ms: i64) -> Option<MusicMatch> {
    let whole = (energy(original) * energy(other)).sqrt();
    if original.len() < 30 * FRAMES || other.len() < 30 * FRAMES || whole <= 0.0 {
        return None;
    }
    let max = max_ms * FRAMES as i64 / 1000;
    let scores: Vec<(f32, i64, usize)> = (-max..=max)
        .flat_map(|shift| (0..12).map(move |up| (shift, up)))
        .map(|(shift, up)| (alike(original, other, shift, up) / whole, shift, up))
        .collect();
    let &(score, shift, up) = scores.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    let next = scores
        .iter()
        .filter(|s| (s.1 - shift).abs() > FRAMES as i64)
        .map(|s| s.0)
        .fold(0.0, f32::max);
    if score < MIN_SCORE || score < next * MIN_LEAD {
        return None;
    }
    // One shift has to hold through the song: at another speed the quarters drift apart.
    let quarter = original.len() / 4;
    let steady = (0..4)
        .filter(|q| {
            let part = &original[q * quarter..(q + 1) * quarter];
            let at = shift + (q * quarter) as i64;
            (-10..=10i64)
                .map(|d| (alike(part, other, at + d, up), d))
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .is_some_and(|(_, d)| d.abs() <= 3)
        })
        .count();
    if steady < 3 {
        return None;
    }
    let semitones = if up > 6 { up as i32 - 12 } else { up as i32 };
    Some(MusicMatch { shift_ms: shift * 1000 / FRAMES as i64, semitones })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chords of three notes, one a half second, in an order that does not repeat; `lead` seconds of
    /// silence first, `up` semitones higher, at `speed`.
    fn song(seed: u32, lead: f32, up: i32, speed: f32) -> Vec<f32> {
        let mut state = seed;
        let mut out = vec![0.0; (lead * RATE as f32) as usize];
        for _ in 0..90 {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let root = 48 + ((state >> 16) % 12) as i32 + up;
            let third = if state >> 28 & 1 == 0 { 3 } else { 4 };
            for i in 0..(0.5 / speed * RATE as f32) as usize {
                let t = i as f32 / RATE as f32;
                let sum: f32 = [root, root + third, root + 7]
                    .iter()
                    .map(|n| {
                        let hz = 440.0 * ((*n as f32 - 69.0) / 12.0).exp2();
                        (std::f32::consts::TAU * hz * t).sin()
                    })
                    .sum();
                out.push(sum * 0.2);
            }
        }
        out
    }

    #[test]
    fn another_recording_is_found_later_and_in_another_key() {
        let original = chroma(&song(7, 0.0, 0, 1.0));
        let version = chroma(&song(7, 4.0, -1, 1.0));
        let found = match_music(&original, &version, 60_000);
        assert_eq!(found, Some(MusicMatch { shift_ms: 4_000, semitones: -1 }));
        let back = match_music(&version, &original, 60_000);
        assert_eq!(back, Some(MusicMatch { shift_ms: -4_000, semitones: 1 }));
    }

    #[test]
    fn another_song_or_another_speed_is_refused() {
        let original = chroma(&song(7, 0.0, 0, 1.0));
        assert_eq!(match_music(&original, &chroma(&song(99, 0.0, 0, 1.0)), 60_000), None);
        assert_eq!(match_music(&original, &chroma(&song(7, 0.0, 0, 1.06)), 60_000), None);
        assert_eq!(match_music(&original, &chroma(&vec![0.0; 500_000]), 60_000), None);
        assert_eq!(match_music(&original, &[], 60_000), None);
    }
}
