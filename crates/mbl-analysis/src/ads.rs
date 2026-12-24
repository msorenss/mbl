//! Ad breaks in a TV recording.
//!
//! Broadcasters cut to black and silence for a few frames between spots, and spots are sold in
//! lengths of whole five seconds. A break is therefore a row of such cuts close together where
//! most of the distances are 5, 10, 15 … seconds. A single dark, quiet moment in a film has no
//! such row round it. Channels that go straight from spot to spot show no cuts, and then nothing
//! is found.

use std::ffi::OsString;
use std::path::Path;

use mbl_core::{Error, Result};
use tokio::io::AsyncReadExt;

/// Longest distance between two cuts of the same break (the longest spot, or a channel's own
/// trailer).
const MAX_SPOT_MS: u64 = 95_000;
/// Longest distance at either end of a break. One in four dark moments in the programme lies near
/// whole five seconds from the break by chance, and rather a long spot is shown than a minute of
/// the programme skipped.
const MAX_EDGE_MS: u64 = 46_000;
/// A distance this close to whole five seconds counts as a spot.
const SPOT_SLACK_MS: u64 = 700;
const MIN_BREAK_MS: u64 = 60_000;
const MAX_BREAK_MS: u64 = 15 * 60_000;
/// Black and silence belong to the same cut when they are this close.
const NEAR_MS: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdBreak {
    pub start_ms: u64,
    pub end_ms: u64,
    pub confidence: f64,
}

/// Finds the breaks from the places where the picture is black and the sound silent.
pub fn find_breaks(duration_ms: u64, cuts: &[u64]) -> Vec<AdBreak> {
    let mut breaks = Vec::new();
    let mut start = 0;
    while start < cuts.len() {
        let mut end = start;
        while end + 1 < cuts.len() && cuts[end + 1].saturating_sub(cuts[end]) <= MAX_SPOT_MS {
            end += 1;
        }
        breaks.extend(judge(&cuts[start..=end], duration_ms));
        start = end + 1;
    }
    breaks
}

fn is_spot(ms: u64) -> bool {
    let rest = ms % 5_000;
    ms >= 4_000 && rest.min(5_000 - rest) <= SPOT_SLACK_MS
}

fn is_edge(ms: u64) -> bool {
    is_spot(ms) && ms <= MAX_EDGE_MS
}

fn judge(row: &[u64], duration_ms: u64) -> Option<AdBreak> {
    let mut row = row;
    // A quiet dark moment in the programme just before or after is not part of the break.
    while row.len() > 1 && !is_edge(row[1] - row[0]) {
        row = &row[1..];
    }
    while row.len() > 1 && !is_edge(row[row.len() - 1] - row[row.len() - 2]) {
        row = &row[..row.len() - 1];
    }
    let (first, last) = (*row.first()?, *row.last()?);
    let length = last - first;
    if !(MIN_BREAK_MS..=MAX_BREAK_MS).contains(&length) || last > duration_ms {
        return None;
    }
    let gaps = row.len() - 1;
    let spots = row.windows(2).filter(|w| is_spot(w[1] - w[0])).count();
    // Chance alone puts more than a quarter of all distances near whole five seconds.
    if spots < 3 || spots * 3 < gaps * 2 {
        return None;
    }
    let confidence = 0.6 + 0.3 * spots as f64 / gaps as f64;
    Some(AdBreak { start_ms: first, end_ms: last, confidence })
}

/// Collects FFmpeg's `blackdetect` and `silencedetect` lines as they come.
#[derive(Debug, Default)]
struct Log {
    blacks: Vec<(u64, u64)>,
    silences: Vec<(u64, u64)>,
    silence_from: Option<u64>,
}

impl Log {
    fn line(&mut self, line: &str) {
        if let (Some(from), Some(to)) = (value(line, "black_start:"), value(line, "black_end:")) {
            self.blacks.push((from, to));
        } else if let Some(from) = value(line, "silence_start:") {
            self.silence_from = Some(from);
        } else if let Some(to) = value(line, "silence_end:")
            && let Some(from) = self.silence_from.take()
        {
            self.silences.push((from, to));
        }
    }

    /// The middle of every black moment that is also silent.
    fn cuts(&self) -> Vec<u64> {
        let mut cuts: Vec<u64> = self
            .blacks
            .iter()
            .filter(|(from, to)| {
                self.silences.iter().any(|(quiet_from, quiet_to)| {
                    *from <= quiet_to + NEAR_MS && *quiet_from <= to + NEAR_MS
                })
            })
            .map(|(from, to)| from.midpoint(*to))
            .collect();
        cuts.sort_unstable();
        cuts.dedup_by(|b, a| b.abs_diff(*a) < 1_000);
        cuts
    }
}

fn value(line: &str, name: &str) -> Option<u64> {
    let rest = line.split_once(name)?.1.trim_start();
    let end = rest.find(|c: char| !matches!(c, '0'..='9' | '.' | '-')).unwrap_or(rest.len());
    let seconds: f64 = rest[..end].parse().ok()?;
    (seconds.is_finite() && seconds < 1e7).then(|| (seconds.max(0.0) * 1000.0).round() as u64)
}

/// Reads the whole recording once at low priority and returns its ad breaks.
pub async fn detect_ads(ffmpeg: &Path, media: &Path, duration_ms: u64) -> Result<Vec<AdBreak>> {
    let mut input = OsString::from("file:");
    input.push(media.as_os_str());
    let mut child = tokio::process::Command::new(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-nostats", "-threads", "2", "-i"])
        .arg(input)
        .args(["-map", "0:v:0", "-map", "0:a:0", "-sn", "-dn"])
        // A small picture is enough to tell black, and much faster to look through.
        .args(["-vf", "scale=160:90:flags=fast_bilinear,blackdetect=d=0.06:pix_th=0.10"])
        .args(["-af", "silencedetect=n=-50dB:d=0.06"])
        .args(["-f", "null", "-"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(Error::internal)?;
    let mut log = Log::default();
    if let Some(mut errors) = child.stderr.take() {
        // A damaged broadcast can fill the log: keep the lines asked for, not the whole text.
        let mut pending = Vec::new();
        let mut buffer = vec![0; 16 * 1024];
        loop {
            let read = errors.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            for byte in &buffer[..read] {
                if matches!(byte, b'\n' | b'\r') {
                    log.line(&String::from_utf8_lossy(&pending));
                    pending.clear();
                } else if pending.len() < 4096 {
                    pending.push(*byte);
                }
            }
        }
        log.line(&String::from_utf8_lossy(&pending));
    }
    let status = child.wait().await?;
    if !status.success() {
        return Err(Error::Unavailable(format!("FFmpeg exited with {status}")));
    }
    Ok(find_breaks(duration_ms, &log.cuts()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuts(from: u64, spots: &[u64]) -> Vec<u64> {
        let mut at = from;
        let mut out = vec![at];
        for spot in spots {
            at += spot * 1000;
            out.push(at);
        }
        out
    }

    #[test]
    fn rows_of_spots_are_breaks_and_single_dark_moments_are_not() {
        let hour = 3_600_000;
        let mut all = vec![300_000];
        all.extend(cuts(900_000, &[30, 20, 15, 30, 10, 20]));
        all.push(1_800_000);
        all.extend(cuts(2_400_000, &[30, 30, 30, 15]));
        let found = find_breaks(hour, &all);
        let spans: Vec<_> = found.iter().map(|b| (b.start_ms, b.end_ms)).collect();
        assert_eq!(spans, [(900_000, 1_025_000), (2_400_000, 2_505_000)]);
        assert!(found.iter().all(|b| b.confidence > 0.8));
        // Three dark moments in a film, at no particular distance from each other.
        assert!(find_breaks(hour, &[100_000, 137_300, 171_900, 222_100]).is_empty());
        // Too short to be a break.
        assert!(find_breaks(hour, &cuts(100_000, &[10, 10, 10])).is_empty());
        assert!(find_breaks(hour, &[]).is_empty());
    }

    #[test]
    fn a_dark_moment_next_to_the_break_stays_in_the_programme() {
        let mut row = vec![857_800];
        row.extend(cuts(900_000, &[30, 20, 30, 20]));
        row.push(1_052_300);
        let found = find_breaks(3_600_000, &row);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].start_ms, found[0].end_ms), (900_000, 1_000_000));
        // Also when it happens to lie whole five seconds away.
        let mut row = vec![840_000];
        row.extend(cuts(900_000, &[30, 20, 30, 20]));
        row.push(1_050_000);
        let found = find_breaks(3_600_000, &row);
        assert_eq!((found[0].start_ms, found[0].end_ms), (900_000, 1_000_000));
    }

    #[test]
    fn black_counts_only_with_silence() {
        let mut log = Log::default();
        for line in [
            "[silencedetect @ 0x1] silence_start: 9.95",
            "[blackdetect @ 0x2] black_start:10 black_end:10.2 black_duration:0.2",
            "[silencedetect @ 0x1] silence_end: 10.3 | silence_duration: 0.35",
            "[blackdetect @ 0x2] black_start:50 black_end:52 black_duration:2",
            "[silencedetect @ 0x1] silence_start: -0.01",
            "[silencedetect @ 0x1] silence_end: nonsense",
        ] {
            log.line(line);
        }
        assert_eq!(log.cuts(), [10_100]);
    }

    /// A made-up broadcast: 70 s of programme, spots of 15, 20, 15 and 10 s with black and
    /// silence between them, then programme with one dark, quiet moment.
    #[tokio::test]
    async fn a_break_is_found_in_a_real_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("broadcast.ts");
        let dark = "between(t,70,70.2)+between(t,85,85.2)+between(t,105,105.2)+between(t,120,120.2)\
                    +between(t,130,130.2)+between(t,190,191)";
        let made = std::process::Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y"])
            .args(["-f", "lavfi", "-i", "testsrc2=s=64x36:r=25:d=220"])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=16000:duration=220"])
            .args(["-vf", &format!("drawbox=t=fill:color=black:enable='{dark}'")])
            .args(["-af", &format!("volume=0:enable='{dark}'")])
            .args(["-c:v", "mpeg2video", "-b:v", "300k", "-c:a", "mp2", "-b:a", "32k"])
            .arg(&file)
            .status()
            .unwrap();
        assert!(made.success());
        let found = detect_ads(Path::new("ffmpeg"), &file, 220_000).await.unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].start_ms.abs_diff(70_100) < 300, "{found:?}");
        assert!(found[0].end_ms.abs_diff(130_100) < 300, "{found:?}");
    }
}
