//! Sonic analysis of music tracks: a few numbers that describe how a track sounds (tempo,
//! energy, brightness, how steady the beat is, key and the pitch classes heard), so tracks that
//! sound alike can be found for radio and mixes.
//!
//! FFmpeg decodes up to a minute from the body of the track to mono 11,025 Hz samples; the
//! rest is plain DSP here (a small FFT, spectral features, an onset envelope whose
//! autocorrelation gives the tempo, and a chroma profile matched against key profiles).

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// Bump when the features change meaning, so stored tracks are analysed again.
pub const VERSION: i64 = 1;
pub const SAMPLE_RATE: u32 = 11_025;
const FRAME: usize = 1024;
const HOP: usize = 256;
/// Seconds of audio analysed.
const WINDOW_SECS: u64 = 60;

/// What a track sounds like. All scalars except `bpm`, `key` and `mode` are roughly 0–1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SonicFeatures {
    /// Beats per minute (60–200).
    pub bpm: f64,
    /// Loudness of the body of the track (0 quiet – 1 loud).
    pub energy: f64,
    /// How much the loudness moves (0 steady – 1 very dynamic).
    pub dynamics: f64,
    /// Spectral centroid (0 dark – 1 bright).
    pub brightness: f64,
    /// Where 85 % of the energy lies (0 low – 1 high).
    pub rolloff: f64,
    /// Spectral flatness (0 tonal – 1 noisy).
    pub flatness: f64,
    /// How clearly a beat stands out (0 none – 1 strong).
    pub pulse: f64,
    /// Pitch class of the key, 0 = C … 11 = B.
    pub key: i64,
    /// 1 major, 0 minor.
    pub mode: i64,
    /// Share of each pitch class C … B, summing to 1.
    pub chroma: Vec<f64>,
}

impl SonicFeatures {
    /// Distance between two tracks: 0 the same, larger further apart (about 0–4).
    pub fn distance(&self, other: &Self) -> f64 {
        let tempo = tempo_distance(self.bpm, other.bpm);
        let parts = [
            (2.0, self.energy - other.energy),
            (1.0, self.dynamics - other.dynamics),
            (1.5, self.brightness - other.brightness),
            (1.0, self.rolloff - other.rolloff),
            (1.0, self.flatness - other.flatness),
            (1.0, self.pulse - other.pulse),
            (1.5, tempo),
            (0.3, (self.mode - other.mode) as f64),
        ];
        let scalar: f64 = parts.iter().map(|(w, d)| w * d * d).sum::<f64>();
        let chroma = 1.0 - cosine(&self.chroma, &other.chroma);
        (scalar + 0.8 * chroma * chroma).sqrt()
    }

    /// The average of several tracks (for album or artist radio).
    pub fn mean<'a>(tracks: impl IntoIterator<Item = &'a Self>) -> Option<Self> {
        let tracks: Vec<&Self> = tracks.into_iter().collect();
        if tracks.is_empty() {
            return None;
        }
        let n = tracks.len() as f64;
        let avg = |f: fn(&Self) -> f64| tracks.iter().map(|t| f(t)).sum::<f64>() / n;
        let mut chroma = vec![0.0; 12];
        for t in &tracks {
            for (c, v) in chroma.iter_mut().zip(&t.chroma) {
                *c += v / n;
            }
        }
        let major = tracks.iter().filter(|t| t.mode == 1).count() * 2 >= tracks.len();
        Some(Self {
            bpm: avg(|t| t.bpm),
            energy: avg(|t| t.energy),
            dynamics: avg(|t| t.dynamics),
            brightness: avg(|t| t.brightness),
            rolloff: avg(|t| t.rolloff),
            flatness: avg(|t| t.flatness),
            pulse: avg(|t| t.pulse),
            key: tracks[0].key,
            mode: i64::from(major),
            chroma,
        })
    }
}

/// Tempo difference on a log scale, where double or half time counts as close.
fn tempo_distance(a: f64, b: f64) -> f64 {
    if a <= 0.0 || b <= 0.0 {
        return 0.0;
    }
    let octaves = (a / b).log2();
    let direct = octaves.abs();
    let folded = (octaves.abs() - 1.0).abs() + 0.15;
    direct.min(folded).min(1.0)
}

fn cosine(a: &[f64], b: &[f64]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na: f64 = a.iter().map(|x| x * x).sum::<f64>().sqrt();
    let nb: f64 = b.iter().map(|x| x * x).sum::<f64>().sqrt();
    if na == 0.0 || nb == 0.0 { 0.0 } else { dot / (na * nb) }
}

/// Where in the track to start reading: past the intro, at most 90 s in.
pub fn start_secs(duration_ms: Option<i64>) -> u64 {
    let secs = duration_ms.unwrap_or(0).max(0) as u64 / 1000;
    if secs <= WINDOW_SECS + 10 { 0 } else { (secs / 5).min(90).min(secs - WINDOW_SECS) }
}

/// FFmpeg arguments that write mono 32-bit float samples at [`SAMPLE_RATE`] to stdout.
pub fn ffmpeg_args(input: &Path, start_secs: u64) -> Vec<String> {
    let mut args: Vec<String> =
        ["-hide_banner", "-nostdin", "-v", "error"].map(String::from).to_vec();
    if start_secs > 0 {
        args.extend(["-ss".into(), start_secs.to_string()]);
    }
    args.extend([
        "-i".into(),
        input.to_string_lossy().into_owned(),
        "-t".into(),
        WINDOW_SECS.to_string(),
        "-map".into(),
        "0:a:0".into(),
        "-vn".into(),
        "-ac".into(),
        "1".into(),
        "-ar".into(),
        SAMPLE_RATE.to_string(),
        "-f".into(),
        "f32le".into(),
        "pipe:1".into(),
    ]);
    args
}

#[derive(Debug, thiserror::Error)]
pub enum SonicError {
    #[error("FFmpeg could not decode the audio: {0}")]
    Decode(String),
    #[error("the track is too short or silent to analyse")]
    TooShort,
    #[error("decoding took too long")]
    TimedOut,
}

/// Decodes and analyses one file.
pub async fn analyze_file(
    ffmpeg: &Path,
    input: &Path,
    duration_ms: Option<i64>,
) -> Result<SonicFeatures, SonicError> {
    let mut child = Command::new(ffmpeg)
        .args(ffmpeg_args(input, start_secs(duration_ms)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| SonicError::Decode(e.to_string()))?;
    let mut stdout = child.stdout.take().ok_or_else(|| SonicError::Decode("no output".into()))?;
    let mut stderr = child.stderr.take().ok_or_else(|| SonicError::Decode("no output".into()))?;
    let read = async {
        let max = (SAMPLE_RATE as usize) * (WINDOW_SECS as usize + 1) * 4;
        let mut bytes = Vec::with_capacity(max);
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let n = stdout.read(&mut chunk).await.map_err(|e| SonicError::Decode(e.to_string()))?;
            if n == 0 {
                break;
            }
            let room = max.saturating_sub(bytes.len());
            bytes.extend_from_slice(&chunk[..n.min(room)]);
        }
        let mut err = String::new();
        let _ = stderr.read_to_string(&mut err).await;
        let status = child.wait().await.map_err(|e| SonicError::Decode(e.to_string()))?;
        if !status.success() && bytes.is_empty() {
            let line = err.lines().last().unwrap_or("exit status").trim().to_string();
            return Err(SonicError::Decode(line.chars().take(200).collect()));
        }
        Ok(bytes)
    };
    let bytes = tokio::time::timeout(Duration::from_secs(120), read)
        .await
        .map_err(|_| SonicError::TimedOut)??;
    let samples: Vec<f32> =
        bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    analyze_samples(&samples, SAMPLE_RATE).ok_or(SonicError::TooShort)
}

/// Analyses mono samples. `None` when there are fewer than about five seconds or only silence.
pub fn analyze_samples(samples: &[f32], rate: u32) -> Option<SonicFeatures> {
    if samples.len() < rate as usize * 5 {
        return None;
    }
    let rate = f64::from(rate);
    let bin_hz = rate / FRAME as f64;
    let window: Vec<f64> = (0..FRAME)
        .map(|n| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / FRAME as f64).cos())
        .collect();
    let bins = FRAME / 2;
    let mut prev_log = vec![0.0_f64; bins];
    let mut rms_db = Vec::new();
    let mut flux = Vec::new();
    let (mut centroid_sum, mut rolloff_sum, mut flat_sum, mut weight_sum) = (0.0, 0.0, 0.0, 0.0);
    let mut chroma = [0.0_f64; 12];
    let mut re = vec![0.0_f64; FRAME];
    let mut im = vec![0.0_f64; FRAME];
    let mut start = 0;
    while start + FRAME <= samples.len() {
        let frame = &samples[start..start + FRAME];
        let rms = (frame.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / FRAME as f64)
            .sqrt();
        let db = 20.0 * rms.max(1e-6).log10();
        rms_db.push(db);
        for (i, s) in frame.iter().enumerate() {
            re[i] = f64::from(*s) * window[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        let mags: Vec<f64> = (0..bins).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt()).collect();
        let total: f64 = mags.iter().sum();
        let mut f = 0.0;
        for k in 0..bins {
            let l = (1.0 + 10.0 * mags[k]).ln();
            f += (l - prev_log[k]).max(0.0);
            prev_log[k] = l;
        }
        flux.push(f);
        if total > 1e-4 && db > -60.0 {
            let w = rms;
            let centroid =
                mags.iter().enumerate().map(|(k, m)| k as f64 * bin_hz * m).sum::<f64>() / total;
            let mut acc = 0.0;
            let mut roll = 0.0;
            for (k, m) in mags.iter().enumerate() {
                acc += m;
                if acc >= 0.85 * total {
                    roll = k as f64 * bin_hz;
                    break;
                }
            }
            let positive: Vec<f64> = mags[1..].iter().map(|m| m.max(1e-10)).collect();
            let geo = (positive.iter().map(|m| m.ln()).sum::<f64>() / positive.len() as f64).exp();
            let arith = positive.iter().sum::<f64>() / positive.len() as f64;
            centroid_sum += centroid * w;
            rolloff_sum += roll * w;
            flat_sum += (geo / arith) * w;
            weight_sum += w;
            for (k, m) in mags.iter().enumerate() {
                let hz = k as f64 * bin_hz;
                if !(55.0..=2000.0).contains(&hz) {
                    continue;
                }
                let pc = ((12.0 * (hz / 440.0).log2()).round() as i64 + 9).rem_euclid(12);
                chroma[pc as usize] += m * m;
            }
        }
        start += HOP;
    }
    if weight_sum <= 0.0 || rms_db.len() < 20 {
        return None;
    }
    let loud: Vec<f64> = rms_db.iter().copied().filter(|d| *d > -60.0).collect();
    if loud.len() < 10 {
        return None;
    }
    let mean_db = loud.iter().sum::<f64>() / loud.len() as f64;
    let var = loud.iter().map(|d| (d - mean_db).powi(2)).sum::<f64>() / loud.len() as f64;
    let (bpm, pulse) = tempo(&flux, rate / HOP as f64);
    let chroma_total: f64 = chroma.iter().sum();
    let chroma: Vec<f64> = if chroma_total > 0.0 {
        chroma.iter().map(|c| c / chroma_total).collect()
    } else {
        vec![1.0 / 12.0; 12]
    };
    let (key, mode) = key_of(&chroma);
    Some(SonicFeatures {
        bpm,
        energy: ((mean_db + 50.0) / 45.0).clamp(0.0, 1.0),
        dynamics: (var.sqrt() / 15.0).clamp(0.0, 1.0),
        brightness: (centroid_sum / weight_sum / 3000.0).clamp(0.0, 1.0),
        rolloff: (rolloff_sum / weight_sum / (rate / 2.0)).clamp(0.0, 1.0),
        flatness: (flat_sum / weight_sum * 3.0).clamp(0.0, 1.0),
        pulse,
        key,
        mode,
        chroma,
    })
}

/// Tempo from the autocorrelation of the onset envelope, preferring 80–160 BPM, and how much
/// the best period stands out.
fn tempo(flux: &[f64], fps: f64) -> (f64, f64) {
    if flux.len() < 64 {
        return (0.0, 0.0);
    }
    // Remove the slow trend so only the onsets are left.
    let n = flux.len();
    let span = 16;
    let env: Vec<f64> = (0..n)
        .map(|i| {
            let lo = i.saturating_sub(span);
            let hi = (i + span + 1).min(n);
            let local = flux[lo..hi].iter().sum::<f64>() / (hi - lo) as f64;
            (flux[i] - local).max(0.0)
        })
        .collect();
    let energy: f64 = env.iter().map(|x| x * x).sum();
    if energy <= 0.0 {
        return (0.0, 0.0);
    }
    let lag_for = |bpm: f64| 60.0 * fps / bpm;
    let lo = lag_for(200.0).floor().max(1.0) as usize;
    let hi = (lag_for(60.0).ceil() as usize).min(n / 2);
    let ac: Vec<f64> =
        (0..=hi).map(|lag| env.iter().zip(&env[lag..]).map(|(a, b)| a * b).sum::<f64>()).collect();
    let mut best = (0.0, lo);
    let mut sum = 0.0;
    for (lag, value) in ac.iter().enumerate().take(hi + 1).skip(lo) {
        let bpm = 60.0 * fps / lag as f64;
        let prior = (-0.5 * ((bpm / 120.0).log2() / 0.9).powi(2)).exp();
        let score = value / energy * prior;
        sum += value / energy;
        if score > best.0 {
            best = (score, lag);
        }
    }
    let lag = best.1;
    // Parabolic interpolation around the peak for a finer tempo.
    let refined = if lag > lo && lag < hi {
        let (a, b, c) = (ac[lag - 1], ac[lag], ac[lag + 1]);
        let denom = a - 2.0 * b + c;
        if denom.abs() > 1e-12 { lag as f64 + 0.5 * (a - c) / denom } else { lag as f64 }
    } else {
        lag as f64
    };
    let bpm = (60.0 * fps / refined).clamp(60.0, 200.0);
    let mean = sum / (hi - lo + 1) as f64;
    let peak = ac[lag] / energy;
    let pulse = if peak > 0.0 { ((peak - mean) / peak).clamp(0.0, 1.0) } else { 0.0 };
    ((bpm * 10.0).round() / 10.0, pulse)
}

/// Krumhansl–Schmuckler key finding: the major or minor profile, at the rotation that
/// correlates best with the chroma.
fn key_of(chroma: &[f64]) -> (i64, i64) {
    const MAJOR: [f64; 12] =
        [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const MINOR: [f64; 12] =
        [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    let corr = |profile: &[f64; 12], root: usize| {
        let rotated: Vec<f64> = (0..12).map(|i| profile[(i + 12 - root) % 12]).collect();
        pearson(chroma, &rotated)
    };
    let mut best = (f64::MIN, 0, 1);
    for root in 0..12 {
        for (mode, profile) in [(1, &MAJOR), (0, &MINOR)] {
            let c = corr(profile, root);
            if c > best.0 {
                best = (c, root as i64, mode);
            }
        }
    }
    (best.1, best.2)
}

fn pearson(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let ma = a.iter().sum::<f64>() / n;
    let mb = b.iter().sum::<f64>() / n;
    let cov: f64 = a.iter().zip(b).map(|(x, y)| (x - ma) * (y - mb)).sum();
    let va: f64 = a.iter().map(|x| (x - ma).powi(2)).sum();
    let vb: f64 = b.iter().map(|y| (y - mb).powi(2)).sum();
    if va == 0.0 || vb == 0.0 { 0.0 } else { cov / (va * vb).sqrt() }
}

/// In-place iterative radix-2 FFT; `re.len()` must be a power of two.
pub(crate) fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (angle.cos(), angle.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let next = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = next;
            }
        }
        len <<= 1;
    }
}

/// Chroma as 12 little-endian f32 values, for storage.
pub fn chroma_to_bytes(chroma: &[f64]) -> Vec<u8> {
    chroma.iter().take(12).flat_map(|c| (*c as f32).to_le_bytes()).collect()
}

pub fn chroma_from_bytes(bytes: &[u8]) -> Vec<f64> {
    let mut out: Vec<f64> =
        bytes.as_chunks::<4>().0.iter().map(|b| f64::from(f32::from_le_bytes(*b))).collect();
    out.resize(12, 1.0 / 12.0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click track at `bpm` over a tone, `secs` long.
    fn clicks(bpm: f64, tone_hz: f64, secs: f64, loudness: f32) -> Vec<f32> {
        let rate = f64::from(SAMPLE_RATE);
        let n = (secs * rate) as usize;
        let period = (60.0 / bpm * rate) as usize;
        (0..n)
            .map(|i| {
                let t = i as f64 / rate;
                let tone = (2.0 * std::f64::consts::PI * tone_hz * t).sin() * 0.3;
                let phase = i % period;
                let click = if phase < 300 {
                    (1.0 - phase as f64 / 300.0) * ((i as f64 * 1.7).sin())
                } else {
                    0.0
                };
                ((tone + click) as f32) * loudness
            })
            .collect()
    }

    #[test]
    fn finds_the_tempo_of_a_click_track() {
        for bpm in [90.0, 120.0, 140.0] {
            let f = analyze_samples(&clicks(bpm, 220.0, 30.0, 0.8), SAMPLE_RATE).unwrap();
            let off =
                (f.bpm - bpm).abs().min((f.bpm - bpm * 2.0).abs()).min((f.bpm - bpm / 2.0).abs());
            assert!(off < 4.0, "expected about {bpm}, got {}", f.bpm);
            assert!(f.pulse > 0.2, "a click track has a clear beat: {}", f.pulse);
        }
    }

    #[test]
    fn similar_tracks_are_closer_than_different_ones() {
        let a = analyze_samples(&clicks(120.0, 220.0, 20.0, 0.8), SAMPLE_RATE).unwrap();
        let b = analyze_samples(&clicks(122.0, 220.0, 20.0, 0.7), SAMPLE_RATE).unwrap();
        let quiet: Vec<f32> = (0..SAMPLE_RATE as usize * 20)
            .map(|i| {
                ((i as f64 * 2.0 * std::f64::consts::PI * 523.0 / f64::from(SAMPLE_RATE)).sin()
                    * 0.02) as f32
            })
            .collect();
        let c = analyze_samples(&quiet, SAMPLE_RATE).unwrap();
        assert!(a.distance(&b) < a.distance(&c), "{} vs {}", a.distance(&b), a.distance(&c));
        assert!(a.energy > c.energy);
        assert!(a.distance(&a) < 1e-9);
    }

    #[test]
    fn a_tone_gives_its_pitch_class() {
        // A 440 Hz tone: pitch class A (9) dominates the chroma.
        let tone: Vec<f32> = (0..SAMPLE_RATE as usize * 10)
            .map(|i| {
                ((i as f64 * 2.0 * std::f64::consts::PI * 440.0 / f64::from(SAMPLE_RATE)).sin()
                    * 0.5) as f32
            })
            .collect();
        let f = analyze_samples(&tone, SAMPLE_RATE).unwrap();
        let top = f.chroma.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert_eq!(top, 9);
        let bytes = chroma_to_bytes(&f.chroma);
        assert_eq!(bytes.len(), 48);
        assert!((chroma_from_bytes(&bytes)[9] - f.chroma[9]).abs() < 1e-6);
    }

    #[test]
    fn silence_and_short_audio_are_refused() {
        assert!(analyze_samples(&vec![0.0; SAMPLE_RATE as usize * 10], SAMPLE_RATE).is_none());
        assert!(analyze_samples(&clicks(120.0, 220.0, 2.0, 0.8), SAMPLE_RATE).is_none());
    }

    #[test]
    fn reads_the_body_of_long_tracks() {
        assert_eq!(start_secs(Some(50_000)), 0);
        assert_eq!(start_secs(Some(240_000)), 48);
        assert_eq!(start_secs(Some(3_600_000)), 90);
        assert!(ffmpeg_args(Path::new("a.flac"), 48).contains(&"-ss".to_string()));
    }

    #[test]
    fn double_time_counts_as_close() {
        assert!(tempo_distance(120.0, 240.0) < tempo_distance(120.0, 170.0));
        assert_eq!(tempo_distance(120.0, 120.0), 0.0);
    }
}
