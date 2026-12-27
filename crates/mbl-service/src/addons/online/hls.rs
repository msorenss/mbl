//! Bounded VOD HLS parsing. Every URL becomes an opaque authenticated relay resource.
use super::*;

#[derive(Debug, Clone)]
pub(super) struct Playlist {
    pub lines: Vec<String>,
    pub urls: Vec<String>,
    pub init: Option<usize>,
    pub first: usize,
    pub duration: f64,
}
fn invalid() -> Error {
    Error::Validation("Unsupported HLS: use unencrypted VOD with TS/fMP4 segments, without external tracks, ranges or low-latency extensions".into())
}
fn link(base: &Url, raw: &str) -> Result<String> {
    Ok(public_url(base.join(raw).map_err(|_| invalid())?.as_str())?.to_string())
}
/// The largest playlist MBL reads. Long episodes with signed segment addresses (YouTube's
/// are ~700 characters each, ~720 segments an hour) need more than a few hundred KiB.
pub(super) const MAX_PLAYLIST_BYTES: usize = 2 * 1024 * 1024;

/// What a Cast receiver shows: width, height and frames a second that go together.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limit(&'static [(u32, u32, u32)]);

impl Limit {
    /// The limits of a profile, or an error when there is none by that name.
    pub(super) fn of(profile: Option<&str>) -> Result<Option<Self>> {
        let Some(name) = profile else { return Ok(None) };
        let modes = mbl_playback::cast_profiles::modes(name);
        if modes.is_empty() {
            return Err(Error::Validation("There is no Cast profile by that name".into()));
        }
        Ok(Some(Self(modes)))
    }

    pub(super) fn max_height(self) -> u32 {
        self.0.iter().map(|m| m.1).max().unwrap_or(720)
    }

    /// Unknown figures count as fitting: many playlists leave them out.
    fn takes(self, height: Option<u32>, fps: Option<f64>) -> bool {
        self.0.iter().any(|&(_, h, f)| {
            height.is_none_or(|x| x <= h) && fps.is_none_or(|x| x <= f64::from(f) + 0.5)
        })
    }

    /// Sorts what is too much for the receiver last, the smallest first, and keeps the rest.
    pub(super) fn order<T>(self, streams: &mut [T], height: impl Fn(&T) -> Option<u32>) {
        streams.sort_by_key(|s| height(s).filter(|_| !self.takes(height(s), None)).unwrap_or(0));
    }
}

/// One attribute of an `#EXT-X-STREAM-INF` line; quoted values are skipped as wholes.
fn attribute<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let mut quoted = false;
    line.split_once(':')?
        .1
        .split(|c| {
            quoted ^= c == '"';
            c == ',' && !quoted
        })
        .find_map(|part| part.trim().strip_prefix(name)?.strip_prefix('='))
}

/// The playlist to use of a master playlist, and its height: the first one listed, or with a
/// limit the tallest the receiver takes, else the smallest.
pub(super) fn variant(
    base: &Url,
    body: &str,
    limit: Option<Limit>,
) -> Result<Option<(String, Option<u32>)>> {
    if !body.trim_start().starts_with("#EXTM3U") || body.len() > MAX_PLAYLIST_BYTES {
        return Err(invalid());
    }
    let mut pending = None;
    let mut listed = Vec::new();
    for line in body.lines().map(str::trim) {
        if line.starts_with("#EXT-X-MEDIA:") || line.starts_with("#EXT-X-SESSION-KEY:") {
            return Err(invalid());
        }
        if line.starts_with("#EXT-X-STREAM-INF:") {
            let height = attribute(line, "RESOLUTION")
                .and_then(|r| r.split_once(['x', 'X'])?.1.parse::<u32>().ok());
            let fps = attribute(line, "FRAME-RATE").and_then(|f| f.parse::<f64>().ok());
            pending = Some((height, fps));
            continue;
        }
        if !line.is_empty()
            && !line.starts_with('#')
            && let Some((height, fps)) = pending.take()
        {
            listed.push((line, height, fps));
        }
    }
    if pending.is_some() {
        return Err(invalid());
    }
    let chosen = match limit {
        None => listed.first(),
        // `rev`: of equal ones the first listed, which the site prefers.
        Some(limit) => listed
            .iter()
            .rev()
            .filter(|v| limit.takes(v.1, v.2))
            .max_by_key(|v| v.1)
            .or_else(|| listed.iter().min_by_key(|v| v.1)),
    };
    chosen.map(|(line, height, _)| Ok((link(base, line)?, *height))).transpose()
}
pub(super) fn parse(base: &Url, body: &str) -> Result<Playlist> {
    if variant(base, body, None)?.is_some() {
        return Err(invalid());
    }
    let mut out =
        Playlist { lines: Vec::new(), urls: Vec::new(), init: None, first: 0, duration: 0.0 };
    let mut ended = false;
    let mut pending = false;
    let mut segments = 0;
    for line in body.lines().map(str::trim).filter(|s| !s.is_empty()).take(8193) {
        if out.lines.len() >= 8192 || out.urls.len() >= 2048 {
            return Err(invalid());
        }
        if line == "#EXT-X-ENDLIST" {
            ended = true;
            out.lines.push(line.into());
            continue;
        }
        if ended {
            return Err(invalid());
        }
        if let Some(value) = line.strip_prefix("#EXTINF:") {
            if pending {
                return Err(invalid());
            }
            let seconds =
                value.split(',').next().unwrap_or("").parse::<f64>().map_err(|_| invalid())?;
            if !seconds.is_finite() || !(0.001..=120.0).contains(&seconds) {
                return Err(invalid());
            }
            out.duration += seconds;
            pending = true;
            out.lines.push(format!("#EXTINF:{seconds},"));
            continue;
        }
        if let Some(value) = line.strip_prefix("#EXT-X-MAP:URI=\"") {
            if segments > 0 || out.init.is_some() {
                return Err(invalid());
            }
            let raw = value.strip_suffix('"').ok_or_else(invalid)?;
            if raw.contains('"') {
                return Err(invalid());
            }
            let index = out.urls.len();
            out.urls.push(link(base, raw)?);
            out.init = Some(index);
            out.lines.push(format!("#EXT-X-MAP:URI=\"resource/{index}\""));
            continue;
        }
        if line.starts_with('#') {
            let allowed = line == "#EXTM3U"
                || line == "#EXT-X-DISCONTINUITY"
                || line == "#EXT-X-INDEPENDENT-SEGMENTS"
                || line == "#EXT-X-PLAYLIST-TYPE:VOD"
                || [
                    "#EXT-X-VERSION:",
                    "#EXT-X-TARGETDURATION:",
                    "#EXT-X-MEDIA-SEQUENCE:",
                    "#EXT-X-DISCONTINUITY-SEQUENCE:",
                ]
                .iter()
                .any(|tag| line.strip_prefix(tag).is_some_and(|n| n.parse::<u32>().is_ok()));
            if !allowed {
                return Err(invalid());
            }
            out.lines.push(line.into());
            continue;
        }
        if !pending {
            return Err(invalid());
        }
        let index = out.urls.len();
        out.urls.push(link(base, line)?);
        if segments == 0 {
            out.first = index;
        }
        segments += 1;
        pending = false;
        out.lines.push(format!("resource/{index}"));
    }
    if !ended || pending || segments == 0 || out.duration > 24.0 * 3600.0 {
        return Err(invalid());
    }
    Ok(out)
}
