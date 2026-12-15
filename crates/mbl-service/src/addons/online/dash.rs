//! Separate video and audio (DASH, as YouTube serves 720p and higher) combined into HLS.
//!
//! Both streams are fragmented MP4 with a `sidx` index right after `moov`. MBL reads the
//! index once, plans HLS segments on the video's keyframe fragments, and builds each segment
//! on request: it fetches exactly those video bytes and the audio fragments covering the same
//! time through the pinned public HTTP client, then FFmpeg copies both into one MPEG-TS
//! segment. FFmpeg only ever reads local files, and nothing is re-encoded.
use super::*;

/// How much of each stream is read to find `moov` and `sidx`. YouTube's index for an hour of
/// video is ~10 KiB.
const HEAD_BYTES: usize = 512 * 1024;
/// The most bytes one segment may fetch from one stream.
const MAX_FETCH: usize = 24 * 1024 * 1024;
/// Fragments are joined until a segment is at least this long (seconds).
const TARGET_SECONDS: f64 = 4.0;
const MAX_SEGMENTS: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Fragment {
    pub start: u64,
    pub end: u64,
    pub offset: u64,
    pub size: u64,
    pub keyframe: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Track {
    pub url: String,
    /// `ftyp` + `moov`.
    pub init: Vec<u8>,
    pub timescale: u64,
    pub fragments: Vec<Fragment>,
}

impl Track {
    fn seconds(&self, ticks: u64) -> f64 {
        ticks as f64 / self.timescale as f64
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Segment {
    /// Video fragments `first..last` (exclusive).
    pub first: usize,
    pub last: usize,
}

#[derive(Debug, Clone)]
pub(super) struct Combined {
    pub video: Track,
    pub audio: Track,
    pub segments: Vec<Segment>,
    pub duration: f64,
    pub lines: Vec<String>,
}

fn unsupported(why: &str) -> Error {
    Error::Validation(format!("Unsupported separate video/audio stream: {why}"))
}

fn be32(b: &[u8], at: usize) -> Option<u64> {
    b.get(at..at + 4).map(|s| u64::from(u32::from_be_bytes([s[0], s[1], s[2], s[3]])))
}
fn be64(b: &[u8], at: usize) -> Option<u64> {
    b.get(at..at + 8).map(|s| u64::from_be_bytes(s.try_into().unwrap_or([0; 8])))
}

/// Reads `ftyp`, `moov` and `sidx` from the start of a stream.
pub(super) fn index(url: &str, head: &[u8], codecs: &[&[u8]]) -> Result<Track> {
    let mut at = 0usize;
    let mut init_end = None;
    let mut sidx = None;
    while at + 8 <= head.len() {
        let size = be32(head, at).ok_or_else(|| unsupported("truncated box"))? as usize;
        let kind = &head[at + 4..at + 8];
        let (size, header) = match size {
            1 => (be64(head, at + 8).ok_or_else(|| unsupported("truncated box"))? as usize, 16),
            0 => return Err(unsupported("open-ended box before the index")),
            n => (n, 8),
        };
        if size < header {
            return Err(unsupported("invalid box size"));
        }
        let end = at.checked_add(size).ok_or_else(|| unsupported("invalid box size"))?;
        match kind {
            b"ftyp" | b"free" | b"styp" => {}
            b"moov" => init_end = Some(end),
            b"sidx" => {
                if end > head.len() {
                    return Err(unsupported("the index is too large"));
                }
                sidx = Some((at + header, end));
                break;
            }
            b"moof" | b"mdat" => return Err(unsupported("media before the index")),
            _ => {}
        }
        at = end;
    }
    let init_end = init_end.filter(|e| *e <= head.len()).ok_or_else(|| unsupported("no moov"))?;
    let (body, sidx_end) = sidx.ok_or_else(|| unsupported("no sidx index"))?;
    let init = head[..init_end].to_vec();
    if !codecs.iter().any(|c| init.windows(c.len()).any(|w| w == *c)) {
        return Err(unsupported("only H.264 video with AAC audio can be combined"));
    }
    let version = head[body];
    let mut p = body + 8; // version/flags, reference_ID
    let timescale = be32(head, p).ok_or_else(|| unsupported("truncated sidx"))?;
    p += 4;
    let (earliest, first_offset) = if version == 0 {
        let e = be32(head, p).zip(be32(head, p + 4));
        p += 8;
        e
    } else {
        let e = be64(head, p).zip(be64(head, p + 8));
        p += 16;
        e
    }
    .ok_or_else(|| unsupported("truncated sidx"))?;
    p += 2; // reserved
    let count = head
        .get(p..p + 2)
        .map(|s| usize::from(u16::from_be_bytes([s[0], s[1]])))
        .ok_or_else(|| unsupported("truncated sidx"))?;
    p += 2;
    if timescale == 0 || count == 0 || p + count * 12 > sidx_end {
        return Err(unsupported("invalid sidx"));
    }
    let mut offset = sidx_end as u64 + first_offset;
    let mut start = earliest;
    let mut fragments = Vec::with_capacity(count);
    for i in 0..count {
        let q = p + i * 12;
        let reference = be32(head, q).unwrap_or(0);
        let duration = be32(head, q + 4).unwrap_or(0);
        let sap = be32(head, q + 8).unwrap_or(0);
        if reference >> 31 == 1 {
            return Err(unsupported("nested sidx indexes"));
        }
        let size = reference & 0x7fff_ffff;
        if size == 0 || duration == 0 {
            return Err(unsupported("empty fragment"));
        }
        fragments.push(Fragment {
            start,
            end: start + duration,
            offset,
            size,
            keyframe: sap >> 31 == 1,
        });
        start += duration;
        offset += size;
    }
    let track = Track { url: url.into(), init, timescale, fragments };
    if track.seconds(start) > 24.0 * 3600.0 {
        return Err(unsupported("longer than a day"));
    }
    Ok(track)
}

/// HLS segments on the video's fragments: each starts on a keyframe and lasts at least
/// [`TARGET_SECONDS`] (the last may be shorter).
pub(super) fn plan(video: &Track) -> Result<Vec<Segment>> {
    if !video.fragments[0].keyframe {
        return Err(unsupported("the video does not start on a keyframe"));
    }
    let mut segments: Vec<Segment> = Vec::new();
    let mut first = 0;
    for (i, fragment) in video.fragments.iter().enumerate().skip(1) {
        let long = video.seconds(fragment.start - video.fragments[first].start) >= TARGET_SECONDS;
        let bytes = fragment.offset + fragment.size - video.fragments[first].offset;
        if fragment.keyframe && (long || bytes > MAX_FETCH as u64) {
            segments.push(Segment { first, last: i });
            first = i;
        }
    }
    segments.push(Segment { first, last: video.fragments.len() });
    if segments.len() > MAX_SEGMENTS {
        return Err(unsupported("too many segments"));
    }
    for s in &segments {
        let f = &video.fragments;
        if f[s.last - 1].offset + f[s.last - 1].size - f[s.first].offset > MAX_FETCH as u64 {
            return Err(unsupported("a keyframe interval is too large"));
        }
    }
    Ok(segments)
}

impl Combined {
    pub(super) fn new(video: Track, audio: Track) -> Result<Self> {
        let segments = plan(&video)?;
        let last = video.fragments.last().map(|f| f.end).unwrap_or(0);
        let duration = video.seconds(last - video.fragments[0].start);
        let mut lines = vec![
            "#EXTM3U".to_string(),
            "#EXT-X-VERSION:3".into(),
            "#EXT-X-PLAYLIST-TYPE:VOD".into(),
            "#EXT-X-INDEPENDENT-SEGMENTS".into(),
        ];
        let mut longest = 1.0f64;
        let mut body = Vec::with_capacity(segments.len() * 2);
        for (n, s) in segments.iter().enumerate() {
            let (start, end) = (video.fragments[s.first].start, video.fragments[s.last - 1].end);
            let seconds = video.seconds(end - start);
            longest = longest.max(seconds);
            body.push(format!("#EXTINF:{seconds:.6},"));
            body.push(format!("resource/{n}"));
        }
        lines.push(format!("#EXT-X-TARGETDURATION:{}", longest.ceil() as u64));
        lines.push("#EXT-X-MEDIA-SEQUENCE:0".into());
        lines.extend(body);
        lines.push("#EXT-X-ENDLIST".into());
        Ok(Self { video, audio, segments, duration, lines })
    }

    /// Video byte range and time span (in microseconds) of segment `n`, and the audio byte
    /// range covering that time.
    fn parts(&self, n: usize) -> Result<(Span, Span, Span)> {
        let s = self.segments.get(n).ok_or(Error::NotFound)?;
        let v = &self.video.fragments;
        let video = (v[s.first].offset, v[s.last - 1].offset + v[s.last - 1].size);
        // Timescales come from the source's `sidx`; a result past u64 saturates instead of wrapping.
        let micros = |t: u64| {
            u64::try_from(u128::from(t) * 1_000_000 / u128::from(self.video.timescale))
                .unwrap_or(u64::MAX)
        };
        let span = (micros(v[s.first].start), micros(v[s.last - 1].end));
        let a = &self.audio.fragments;
        let ticks = |us: u64| {
            u64::try_from(u128::from(us) * u128::from(self.audio.timescale) / 1_000_000)
                .unwrap_or(u64::MAX)
        };
        let (from, to) = (ticks(span.0), ticks(span.1));
        let covering: Vec<&Fragment> = a.iter().filter(|f| f.end > from && f.start < to).collect();
        let audio = match (covering.first(), covering.last()) {
            (Some(first), Some(last)) => (first.offset, last.offset + last.size),
            _ => return Err(Error::Unavailable("The audio does not cover this part".into())),
        };
        if audio.1 - audio.0 > MAX_FETCH as u64 {
            return Err(unsupported("an audio fragment is too large"));
        }
        Ok((video, span, audio))
    }
}

/// A `(from, to)` pair: bytes, or microseconds.
type Span = (u64, u64);

fn micros_arg(us: u64) -> String {
    format!("{}.{:06}", us / 1_000_000, us % 1_000_000)
}

/// Reads the head of one stream and its index.
pub(super) async fn read_track(
    http: &dyn OnlineHttp,
    url: &str,
    codecs: &[&[u8]],
) -> Result<Track> {
    let head = http.fetch(public_url(url)?, HEAD_BYTES, true).await?;
    if !matches!(head.status, 200 | 206) {
        return Err(Error::Unavailable("The stream is unavailable".into()));
    }
    index(url, &head.body, codecs)
}

/// Whether the source serves the end of both streams too. YouTube serves the first megabytes
/// of some addresses (no PO token) and refuses the rest, which would stop an episode after a
/// few minutes; checking the last KiB finds that before playback starts.
pub(super) async fn check_ends(http: &dyn OnlineHttp, combined: &Combined) -> Result<()> {
    let tail = |track: &Track| {
        let end = track.fragments.last().map(|f| f.offset + f.size).unwrap_or(0);
        (end.saturating_sub(1024), end)
    };
    tokio::try_join!(
        range(http, &combined.video.url, tail(&combined.video)),
        range(http, &combined.audio.url, tail(&combined.audio)),
    )
    .map(|_| ())
    .map_err(|_| Error::Unavailable("The source only serves the start of the stream".into()))
}

async fn range(http: &dyn OnlineHttp, url: &str, (from, to): (u64, u64)) -> Result<Vec<u8>> {
    let size = usize::try_from(to - from).map_err(Error::internal)?;
    let response = http
        .fetch_with(public_url(url)?, size, &[("Range", format!("bytes={from}-{}", to - 1))])
        .await?;
    if response.status != 206 || response.body.len() != size {
        return Err(Error::Unavailable("The source did not send the requested part".into()));
    }
    Ok(response.body)
}

/// Builds MPEG-TS segment `n`.
pub(super) async fn segment(
    http: &dyn OnlineHttp,
    tools: Option<&mbl_probe::FfTools>,
    combined: &Combined,
    n: usize,
) -> Result<Vec<u8>> {
    let tools = tools.ok_or_else(|| {
        Error::Unavailable("FFmpeg is required to combine video and audio".into())
    })?;
    let (video_range, (start, end), audio_range) = combined.parts(n)?;
    let (video, audio) = tokio::try_join!(
        range(http, &combined.video.url, video_range),
        range(http, &combined.audio.url, audio_range),
    )?;
    let dir = tempfile::tempdir()?;
    // Up to 24 MiB each, so written through tokio::fs rather than on the worker thread.
    let write = async |name: &str, init: &[u8], body: &[u8]| -> Result<std::ffi::OsString> {
        let path = dir.path().join(name);
        let mut bytes = Vec::with_capacity(init.len() + body.len());
        bytes.extend_from_slice(init);
        bytes.extend_from_slice(body);
        tokio::fs::write(&path, bytes).await?;
        let mut arg = std::ffi::OsString::from("file:");
        arg.push(&path);
        Ok(arg)
    };
    let video_file = write("v.mp4", &combined.video.init, &video).await?;
    let audio_file = write("a.mp4", &combined.audio.init, &audio).await?;
    drop((video, audio));
    let mut trimmed_audio = std::ffi::OsString::from("file:");
    trimmed_audio.push(dir.path().join("a.ts"));
    let work = async {
        // 1. Trim the audio to the video's span. Audio has no reordered frames, so `-ss`/`-to`
        //    cut exactly; `-copyts` and the offset keep the stream's own timestamps.
        let mut audio = Vec::new();
        audio.extend(["-protocol_whitelist", "file", "-f", "mov", "-i"].map(Into::into));
        audio.push(audio_file);
        audio.extend(["-map", "0:a:0", "-c", "copy", "-ss"].map(Into::into));
        audio.extend([micros_arg(start), "-to".into(), micros_arg(end)].map(Into::into));
        audio.extend(["-output_ts_offset".into(), micros_arg(start).into()]);
        audio.extend(["-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts"].map(Into::into));
        audio.push(trimmed_audio.clone());
        ffmpeg(&tools.ffmpeg, &audio, n).await?;
        // 2. Copy the video's fragments whole (trimming them would drop a keyframe whose decode
        //    time is before its presentation time, as YouTube's first one is) with that audio.
        //    Every segment is shifted by the same `TS_OFFSET`, so none has negative times.
        let mut both = Vec::new();
        both.extend(["-protocol_whitelist", "file", "-f", "mov", "-i"].map(Into::into));
        both.push(video_file);
        both.extend(["-protocol_whitelist", "file", "-f", "mpegts", "-i"].map(Into::into));
        both.push(trimmed_audio);
        both.extend(["-map", "0:v:0", "-map", "1:a:0", "-c", "copy"].map(Into::into));
        both.extend(["-output_ts_offset".into(), micros_arg(TS_OFFSET_MICROS).into()]);
        both.extend(
            ["-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts", "pipe:1"].map(Into::into),
        );
        ffmpeg(&tools.ffmpeg, &both, n).await
    };
    tokio::time::timeout(Duration::from_secs(20), work)
        .await
        .map_err(|_| Error::Unavailable("Combining video and audio timed out".into()))?
}

/// Added to every segment's timestamps so that none is negative.
const TS_OFFSET_MICROS: u64 = 10_000_000;

/// Runs FFmpeg with `-copyts` on local files and returns what it wrote to stdout.
async fn ffmpeg(
    program: &std::path::Path,
    args: &[std::ffi::OsString],
    n: usize,
) -> Result<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let mut child = tokio::process::Command::new(program)
        .args(["-v", "error", "-nostdin", "-y", "-copyts"])
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| Error::Unavailable("FFmpeg is required to combine video and audio".into()))?;
    let unavailable = || Error::Unavailable("FFmpeg output is unavailable".into());
    let mut stdout = child.stdout.take().ok_or_else(unavailable)?.take(2 * MAX_FETCH as u64 + 1);
    let mut stderr = child.stderr.take().ok_or_else(unavailable)?.take(4096);
    let mut out = Vec::new();
    let mut err = Vec::new();
    let (read, _) = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
    read?;
    let status = child.wait().await?;
    let to_file = args.last().is_some_and(|a| a.to_string_lossy().starts_with("file:"));
    if !status.success() || (!to_file && out.is_empty()) || out.len() > 2 * MAX_FETCH {
        tracing::info!(
            target: "mbl::online",
            segment = n,
            error = %String::from_utf8_lossy(&err).trim(),
            "could not combine video and audio"
        );
        return Err(Error::Unavailable("Video and audio could not be combined".into()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(body);
        b
    }

    fn sidx(timescale: u32, refs: &[(u32, u32, bool)]) -> Vec<u8> {
        let mut b = vec![0, 0, 0, 0];
        b.extend_from_slice(&1u32.to_be_bytes());
        b.extend_from_slice(&timescale.to_be_bytes());
        b.extend_from_slice(&0u32.to_be_bytes());
        b.extend_from_slice(&0u32.to_be_bytes());
        b.extend_from_slice(&[0, 0]);
        b.extend_from_slice(&(refs.len() as u16).to_be_bytes());
        for (size, duration, key) in refs {
            b.extend_from_slice(&size.to_be_bytes());
            b.extend_from_slice(&duration.to_be_bytes());
            b.extend_from_slice(&(u32::from(*key) << 31).to_be_bytes());
        }
        boxed(b"sidx", &b)
    }

    fn head(codec: &[u8; 4], refs: &[(u32, u32, bool)]) -> Vec<u8> {
        let mut h = boxed(b"ftyp", b"dash\0\0\0\0");
        h.extend(boxed(b"moov", codec));
        h.extend(sidx(1000, refs));
        h
    }

    #[test]
    fn the_index_gives_fragments_and_segments_start_on_keyframes() {
        let refs = [(100, 2500, true), (200, 2500, false), (300, 2500, true), (400, 1000, true)];
        let bytes = head(b"avc1", &refs);
        let video = index("https://v.example/v", &bytes, &[b"avc1"]).unwrap();
        assert_eq!(video.fragments.len(), 4);
        assert_eq!(video.fragments[0].offset, bytes.len() as u64);
        assert_eq!(video.fragments[2].offset, bytes.len() as u64 + 300);
        assert_eq!(video.init.len(), bytes.len() - sidx(1000, &refs).len());
        // 0–5 s (two fragments, the second without a keyframe), then 5–8.5 s.
        assert_eq!(
            plan(&video).unwrap(),
            vec![Segment { first: 0, last: 2 }, Segment { first: 2, last: 4 }]
        );
        let audio = index(
            "https://a.example/a",
            &head(b"mp4a", &[(50, 4000, true), (60, 4500, true)]),
            &[b"mp4a"],
        )
        .unwrap();
        let combined = Combined::new(video, audio).unwrap();
        assert!((combined.duration - 8.5).abs() < 1e-9);
        assert!(combined.lines.contains(&"#EXT-X-TARGETDURATION:5".to_string()));
        let (_, span, audio_range) = combined.parts(1).unwrap();
        assert_eq!(span, (5_000_000, 8_500_000));
        // 5–8.5 s needs only the second audio fragment (the first ends at 4 s).
        let a0 = combined.audio.fragments[1].offset;
        assert_eq!(audio_range, (a0, a0 + 60));
        assert_eq!(micros_arg(5_000_123), "5.000123");
    }

    #[test]
    fn other_codecs_and_broken_indexes_are_refused() {
        let refs = [(100, 2500, true)];
        assert!(index("u", &head(b"vp09", &refs), &[b"avc1", b"avc3"]).is_err());
        let mut no_index = boxed(b"ftyp", b"dash");
        no_index.extend(boxed(b"moov", b"avc1"));
        no_index.extend(boxed(b"moof", b""));
        assert!(index("u", &no_index, &[b"avc1"]).is_err());
        let nested = head(b"avc1", &[(0x8000_0010, 2500, true)]);
        assert!(index("u", &nested, &[b"avc1"]).is_err());
        let video =
            index("u", &head(b"avc1", &[(10, 2500, false), (10, 2500, true)]), &[b"avc1"]).unwrap();
        assert!(plan(&video).is_err());
    }
}
