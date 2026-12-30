//! Song lyrics (M11.1 "synced lyrics"): UltraStar `.txt` and `.lrc` sidecars, embedded lyric tags and optional
//! online lookup from Karalyr (word-synced enhanced LRC), LRCLIB and lyrics plugins, cached in SQLite.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mbl_core::plugin_api::{Capability, LyricsInput, LyricsOutput, PluginErrorCode};
use mbl_core::{Actor, Error, ItemId, MediaKind, Result};
use mbl_db::Db;
use mbl_db::repo::items::{self, ItemFilter};
use mbl_db::repo::lyrics::{self as cache, TrackLookupMeta};
use mbl_db::repo::media;
use mbl_db::repo::settings::SettingsRepo;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::plugin_admin::PluginAdminService;

const MAX_SIDECAR_BYTES: u64 = 1024 * 1024;
const MAX_ONLINE_BYTES: usize = 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// The time all lyrics plugins together get for one song.
const PLUGINS_DEADLINE: Duration = Duration::from_secs(12);
/// Re-try tracks that had no match on either online provider after seven days.
const NEGATIVE_CACHE_SECS: i64 = 7 * 24 * 60 * 60;

/// First in LRCLIB's lyrics in the cache once its word times have been looked for (an LRC tag, so
/// the text is read as before).
const WORDS_ASKED: &str = "[re:MBL words]\n";
/// How long after an answer, or a fault, older lyrics are asked about for word times.
const ASK_WORDS_AGAIN_SECS: i64 = 24 * 60 * 60;

const KEY_ENABLED: &str = "lyrics_online_enabled";
const KEY_KARALYR_URL: &str = "lyrics_karalyr_url";
const KEY_LRCLIB_URL: &str = "lyrics_lrclib_url";

pub const DEFAULT_KARALYR_URL: &str = "https://karalyr.com";
pub const DEFAULT_LRCLIB_URL: &str = "https://lrclib.net";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LyricsSource {
    /// `.lrc` file next to the audio file.
    Sidecar,
    /// Lyrics tag embedded in the audio file (read during the scan).
    Embedded,
    /// The syllables of an UltraStar karaoke file next to the audio file.
    UltraStar,
    /// Fetched online from Karalyr (supports word-synced enhanced LRC) and cached locally.
    Karalyr,
    /// Fetched online from LRCLIB and cached locally.
    Lrclib,
    /// From an installed plugin with the `lyrics` capability, and cached locally.
    Plugin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    /// Start time in milliseconds (with `[offset:±ms]` applied).
    pub start_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    /// Start time in milliseconds; absent for unsynced lyrics.
    pub start_ms: Option<u64>,
    pub text: String,
    /// Enhanced LRC word timings (`<mm:ss.xx>`); absent when the line has no word stamps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<LyricWord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LyricsResponse {
    /// The track; 0 for a song played from a site (see `songKey`).
    pub item_id: ItemId,
    /// The online song (`youtube:<id>`) these lyrics are for, instead of a track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    /// True when every line has a `startMs` (LRC timestamps were present).
    pub synced: bool,
    pub source: LyricsSource,
    pub lines: Vec<LyricLine>,
    /// The track's lyrics shift in milliseconds, already applied to every time above
    /// (positive: the words come later).
    #[serde(default)]
    pub offset_ms: i64,
    /// The shift was found by MBL (the karaoke file matched with the separated voice), not set
    /// by an admin.
    #[serde(default)]
    pub offset_auto: bool,
    /// The shift (`offsetMs`) MBL's own karaoke file was matched at, when there is one: show
    /// that as "on time", and other shifts from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed_ms: Option<i64>,
    /// MBL is comparing a karaoke version with the original: ask again in a few seconds.
    #[serde(default)]
    pub timing_pending: bool,
    /// The USDB song whose karaoke file the words come from, when MBL keeps that file itself (it
    /// does not lie beside the music). An admin can take it away: `DELETE …/karaoke/usdb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usdb_file: Option<i64>,
    /// Karaoke uses notes MBL made itself for these lyrics (`madeWithAi` in the notes). An admin
    /// can take them away: `DELETE …/karaoke/made`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub made_with_ai: bool,
    /// An admin took the made notes away; `POST …/karaoke/made` lets MBL make them again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub made_rejected: bool,
    /// The caller may have MBL make a karaoke file from these lyrics, and there is none yet:
    /// `POST …/karaoke/make`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_make_karaoke: bool,
}

/// The largest lyrics shift an admin may set, either way.
pub const MAX_LYRICS_OFFSET_MS: i64 = 30_000;

/// Sets the track's lyrics shift (admins; the track must be one they can see).
pub(crate) async fn set_offset(db: &Db, actor: &Actor, id: ItemId, offset_ms: i64) -> Result<i64> {
    actor.require_admin()?;
    check_offset(offset_ms)?;
    let detail =
        items::detail(db, &ItemFilter::for_user(actor), id).await?.ok_or(Error::NotFound)?;
    if detail.kind != MediaKind::Track {
        return Err(Error::Validation("Lyrics timing is for music tracks".into()));
    }
    cache::set_timing_offset(db, id, offset_ms).await?;
    tracing::info!(target: "mbl::lyrics", item = id.0, offset_ms, "lyrics timing changed");
    Ok(offset_ms)
}

/// Checks a lyrics shift an admin wants to set.
pub(crate) fn check_offset(offset_ms: i64) -> Result<()> {
    check_offset_within(offset_ms, MAX_LYRICS_OFFSET_MS)
}

pub(crate) fn check_offset_within(offset_ms: i64, max_ms: i64) -> Result<()> {
    if offset_ms.abs() > max_ms {
        return Err(Error::Validation(format!("The shift must be within ±{} s", max_ms / 1000)));
    }
    Ok(())
}

fn shifted(ms: u64, by: i64) -> u64 {
    ms.saturating_add_signed(by)
}

/// How long a line stays when no other follows it soon.
const LINE_STAYS_MS: u64 = 8_000;

/// Synced lines as WebVTT, for players that show subtitles but no lyrics (Chromecast). A line
/// stays until the next one, or a few seconds into a break. `None` when there is nothing to show.
pub(crate) fn web_vtt(lines: &[LyricLine]) -> Option<String> {
    let stamp = |ms: u64| {
        let (hours, minutes) = (ms / 3_600_000, ms / 60_000 % 60);
        format!("{hours:02}:{minutes:02}:{:02}.{:03}", ms / 1000 % 60, ms % 1000)
    };
    let mut timed: Vec<(u64, &LyricLine)> =
        lines.iter().filter_map(|line| Some((line.start_ms?, line))).collect();
    timed.sort_by_key(|(start, _)| *start);
    let mut out = String::from("WEBVTT\n");
    let mut any = false;
    for (index, (start, line)) in timed.iter().enumerate() {
        // One line in the file each: an empty line would end the cue.
        let text = line.text.split_whitespace().collect::<Vec<_>>().join(" ");
        // The last word of a long line can start later than the line would go.
        let sung = line.words.last().map_or(*start, |word| word.start_ms.max(*start));
        let next = timed[index + 1..].iter().map(|(at, _)| *at).find(|at| at > start);
        let end = next.unwrap_or(u64::MAX).min(sung.saturating_add(LINE_STAYS_MS));
        if text.is_empty() {
            continue;
        }
        let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        out.push_str(&format!("\n{} --> {}\n{text}\n", stamp(*start), stamp(end)));
        any = true;
    }
    any.then_some(out)
}

pub(crate) fn shift_lines(lines: &mut [LyricLine], by: i64) {
    for line in lines {
        line.start_ms = line.start_ms.map(|ms| shifted(ms, by));
        for word in &mut line.words {
            word.start_ms = shifted(word.start_ms, by);
        }
    }
}

/// Moves a song's notes by the track's shift. A melody taken from the recording's own voice
/// already matches it and is left alone.
pub(crate) fn shift_song(song: &mut crate::ultrastar::KaraokeSong, by: i64) {
    if !song.from_vocals {
        move_song(song, by);
    }
}

/// Moves every time in the song, whatever its notes came from.
pub(crate) fn move_song(song: &mut crate::ultrastar::KaraokeSong, by: i64) {
    if by == 0 {
        return;
    }
    for line in song.voices.iter_mut().flat_map(|v| &mut v.lines) {
        line.start_ms = shifted(line.start_ms, by);
        line.end_ms = shifted(line.end_ms, by);
        for note in &mut line.notes {
            note.start_ms = shifted(note.start_ms, by);
        }
    }
}

/// Admin settings for optional online lyrics lookup (Karalyr → LRCLIB).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LyricsSettings {
    /// Off by default so track metadata is not sent outside the server unless enabled.
    pub enabled: bool,
    /// Karalyr-compatible base URL; empty disables Karalyr.
    pub karalyr_url: String,
    /// LRCLIB-compatible base URL; empty disables LRCLIB.
    pub lrclib_url: String,
    /// Number of tracks with cached lyrics.
    pub cached_tracks: i64,
    /// Number of tracks negatively cached as having no online match.
    pub cache_misses: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLyricsSettings {
    pub enabled: bool,
    /// Leave empty to disable Karalyr.
    #[serde(default)]
    pub karalyr_url: String,
    /// Leave empty to disable LRCLIB.
    #[serde(default)]
    pub lrclib_url: String,
}

#[derive(Debug, Clone)]
struct OnlineConfig {
    enabled: bool,
    karalyr_url: String,
    lrclib_url: String,
}

/// Whether lyrics found online are shown.
pub(crate) async fn online_is_on(db: &Db) -> Result<bool> {
    Ok(read_config(db).await?.enabled)
}

async fn read_config(db: &Db) -> Result<OnlineConfig> {
    let repo = SettingsRepo::new(db.clone());
    let enabled = repo.get(KEY_ENABLED).await?.as_deref() == Some("true");
    let karalyr_url = match repo.get(KEY_KARALYR_URL).await? {
        Some(v) => v,
        None => DEFAULT_KARALYR_URL.to_owned(),
    };
    let lrclib_url = match repo.get(KEY_LRCLIB_URL).await? {
        Some(v) => v,
        None => DEFAULT_LRCLIB_URL.to_owned(),
    };
    Ok(OnlineConfig { enabled, karalyr_url, lrclib_url })
}

/// Validates an optional provider base URL. Empty disables the provider.
pub(crate) fn validate_provider_url(raw: &str, name: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| Error::Validation(format!("{name} URL is not valid")))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(Error::Validation(format!("{name} URL must use http:// or https://")));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(Error::Validation(format!("{name} URL must not include credentials")));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(Error::Validation(format!("{name} URL must not include a query or fragment")));
    }
    Ok(trimmed.to_owned())
}

pub(crate) async fn get_settings(db: &Db, actor: &Actor) -> Result<LyricsSettings> {
    actor.require_admin()?;
    let config = read_config(db).await?;
    let counts = cache::cache_counts(db).await?;
    Ok(LyricsSettings {
        enabled: config.enabled,
        karalyr_url: config.karalyr_url,
        lrclib_url: config.lrclib_url,
        cached_tracks: counts.cached_tracks,
        cache_misses: counts.cache_misses,
    })
}

pub(crate) async fn update_settings(
    db: &Db,
    actor: &Actor,
    update: UpdateLyricsSettings,
) -> Result<LyricsSettings> {
    actor.require_admin()?;
    let karalyr_url = validate_provider_url(&update.karalyr_url, "Karalyr")?;
    let lrclib_url = validate_provider_url(&update.lrclib_url, "LRCLIB")?;
    let repo = SettingsRepo::new(db.clone());
    repo.set_many(&[
        (KEY_ENABLED, if update.enabled { "true" } else { "false" }),
        (KEY_KARALYR_URL, &karalyr_url),
        (KEY_LRCLIB_URL, &lrclib_url),
    ])
    .await?;
    get_settings(db, actor).await
}

pub(crate) async fn clear_cache(db: &Db, actor: &Actor) -> Result<LyricsSettings> {
    actor.require_admin()?;
    cache::clear_cache(db).await?;
    get_settings(db, actor).await
}

/// Lyrics for a track the caller may access. Order: sidecar `.lrc`, embedded tag, then
/// (when enabled by an admin) cached online lookup from Karalyr → LRCLIB → lyrics plugins.
/// The track's UltraStar notes (pitch bars for karaoke); not found without a file.
pub(crate) async fn karaoke_for_item(
    db: &Db,
    actor: &Actor,
    id: ItemId,
) -> Result<crate::ultrastar::KaraokeSong> {
    let mut song = karaoke_from_file(db, actor, id).await?;
    shift_song(&mut song, cache::timing_offset(db, id).await?);
    Ok(song)
}

async fn karaoke_from_file(
    db: &Db,
    actor: &Actor,
    id: ItemId,
) -> Result<crate::ultrastar::KaraokeSong> {
    let detail =
        items::detail(db, &ItemFilter::for_user(actor), id).await?.ok_or(Error::NotFound)?;
    if detail.kind != MediaKind::Track {
        return Err(Error::NotFound);
    }
    for part in media::parts_for_item(db, id).await? {
        if let Some(song) = crate::ultrastar::find_for(Path::new(&part.path)).await {
            return Ok(song.song(id));
        }
    }
    let fetched = crate::usdb::automatic::track_file(db, id).await?;
    fetched.map(|(file, _)| file.song(id)).ok_or(Error::NotFound)
}

pub(crate) async fn lyrics_for_item(
    db: &Db,
    plugins: Option<&PluginAdminService>,
    actor: &Actor,
    id: ItemId,
) -> Result<LyricsResponse> {
    let mut lyrics = lyrics_from_sources(db, plugins, actor, id).await?;
    let offset = cache::timing_offset(db, id).await?;
    if offset != 0 && lyrics.synced {
        shift_lines(&mut lyrics.lines, offset);
        lyrics.offset_ms = offset;
    }
    Ok(lyrics)
}

async fn lyrics_from_sources(
    db: &Db,
    plugins: Option<&PluginAdminService>,
    actor: &Actor,
    id: ItemId,
) -> Result<LyricsResponse> {
    let detail =
        items::detail(db, &ItemFilter::for_user(actor), id).await?.ok_or(Error::NotFound)?;
    if detail.kind != MediaKind::Track {
        return Err(Error::NotFound);
    }
    // An UltraStar file first: its syllables are timed, and karaoke draws its notes.
    for part in media::parts_for_item(db, id).await? {
        if let Some(song) = crate::ultrastar::find_for(Path::new(&part.path)).await {
            let lines = song.lyric_lines();
            if !lines.is_empty() {
                return Ok(LyricsResponse {
                    item_id: id,
                    song_key: None,
                    synced: true,
                    source: LyricsSource::UltraStar,
                    lines,
                    offset_ms: 0,
                    offset_auto: false,
                    placed_ms: None,
                    timing_pending: false,
                    usdb_file: None,
                    made_with_ai: false,
                    made_rejected: false,
                    can_make_karaoke: false,
                });
            }
        }
    }
    let fetched = crate::usdb::automatic::track_file(db, id).await?;
    if let Some((lines, usdb_file)) = fetched
        .map(|(file, usdb_id)| (file.lyric_lines(), usdb_id))
        .filter(|(lines, _)| !lines.is_empty())
    {
        return Ok(LyricsResponse {
            item_id: id,
            song_key: None,
            synced: true,
            source: LyricsSource::UltraStar,
            lines,
            offset_ms: 0,
            offset_auto: false,
            placed_ms: None,
            timing_pending: false,
            usdb_file,
            made_with_ai: false,
            made_rejected: false,
            can_make_karaoke: false,
        });
    }
    for part in media::parts_for_item(db, id).await? {
        if let Some(text) = read_sidecar(Path::new(&part.path)).await {
            let (synced, lines) = parse_lrc(&text);
            if !lines.is_empty() {
                return Ok(LyricsResponse {
                    item_id: id,
                    song_key: None,
                    synced,
                    source: LyricsSource::Sidecar,
                    lines,
                    offset_ms: 0,
                    offset_auto: false,
                    placed_ms: None,
                    timing_pending: false,
                    usdb_file: None,
                    made_with_ai: false,
                    made_rejected: false,
                    can_make_karaoke: false,
                });
            }
        }
    }
    let embedded = items::embedded_lyrics(db, id).await?;
    let (synced, lines) = embedded.as_deref().map(parse_lrc).unwrap_or_default();
    if !lines.is_empty() {
        return Ok(LyricsResponse {
            item_id: id,
            song_key: None,
            synced,
            source: LyricsSource::Embedded,
            lines,
            offset_ms: 0,
            offset_auto: false,
            placed_ms: None,
            timing_pending: false,
            usdb_file: None,
            made_with_ai: false,
            made_rejected: false,
            can_make_karaoke: false,
        });
    }

    let (synced, source, lines) =
        online_lyrics(db, plugins, SongRef::Item(id), || cache::track_lookup_meta(db, id)).await?;
    Ok(LyricsResponse {
        item_id: id,
        song_key: None,
        synced,
        source,
        lines,
        offset_ms: 0,
        offset_auto: false,
        placed_ms: None,
        timing_pending: false,
        usdb_file: None,
        made_with_ai: false,
        made_rejected: false,
        can_make_karaoke: false,
    })
}

/// A song whose lyrics are cached: a library track or a song played from a site.
#[derive(Debug, Clone, Copy)]
pub(crate) enum SongRef<'a> {
    Item(ItemId),
    /// `youtube:<id>` (`online_songs`).
    Online(&'a str),
}

/// Online lyrics (Karalyr → LRCLIB → lyrics plugins) through the cache, when an admin turned them on. `meta`
/// is only read when the cache has no answer. Not found when off, unknown or not found.
pub(crate) async fn online_lyrics<F, Fut>(
    db: &Db,
    plugins: Option<&PluginAdminService>,
    song: SongRef<'_>,
    meta: F,
) -> Result<(bool, LyricsSource, Vec<LyricLine>)>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Option<TrackLookupMeta>>>,
{
    let config = read_config(db).await?;
    if !config.enabled {
        return Err(Error::NotFound);
    }
    let plugin_ids = match plugins {
        Some(admin) => admin.host().with_capability(Capability::Lyrics).await,
        None => Vec::new(),
    };
    if config.karalyr_url.is_empty() && config.lrclib_url.is_empty() && plugin_ids.is_empty() {
        return Err(Error::NotFound);
    }

    let now = mbl_core::time::now_ms() / 1000;
    let row = match song {
        SongRef::Item(id) => cache::get_cached(db, id).await?,
        SongRef::Online(key) => mbl_db::repo::online_songs::get_cached(db, key).await?,
    };
    if let Some(row) = row {
        match row.provider.as_deref().and_then(source_from_key) {
            Some(source) => {
                let (synced, lines) = parse_lrc(&row.lyrics);
                if !lines.is_empty() {
                    let old = source == LyricsSource::Lrclib
                        && synced
                        && !row.lyrics.starts_with(WORDS_ASKED)
                        && now - row.fetched_at >= ASK_WORDS_AGAIN_SECS;
                    if old
                        && !config.lrclib_url.is_empty()
                        && let Some(meta) = meta().await?
                        && let Some(lines) =
                            add_word_times(db, song, &config.lrclib_url, &meta, &row.lyrics, now)
                                .await
                    {
                        return Ok((true, source, lines));
                    }
                    return Ok((synced, source, lines));
                }
            }
            None if now - row.fetched_at < NEGATIVE_CACHE_SECS => {
                return Err(Error::NotFound);
            }
            None => {}
        }
    }

    let Some(meta) = meta().await? else {
        return Err(Error::NotFound);
    };
    if meta.artist.as_deref().is_none_or(|a| a.trim().is_empty()) || meta.title.trim().is_empty() {
        return Err(Error::NotFound);
    }

    let mut outcome = fetch_online_lyrics(&config.karalyr_url, &config.lrclib_url, &meta).await;
    if let Some(admin) = plugins
        && !plugin_ids.is_empty()
        && !matches!(&outcome, FetchOutcome::Found(hit) if hit.synced)
    {
        outcome = ask_plugins(admin, &plugin_ids, &meta, outcome).await;
    }
    match outcome {
        FetchOutcome::Found(hit) => {
            let (synced, lines) = parse_lrc(&hit.text);
            if lines.is_empty() {
                remember(db, song, None, false, "", now).await;
                return Err(Error::NotFound);
            }
            let asked = hit.source == LyricsSource::Lrclib && synced;
            let text = format!("{}{}", if asked { WORDS_ASKED } else { "" }, hit.text);
            remember(db, song, Some(source_key(hit.source)), synced, &text, now).await;
            Ok((synced, hit.source, lines))
        }
        FetchOutcome::NotFound => {
            remember(db, song, None, false, "", now).await;
            Err(Error::NotFound)
        }
        FetchOutcome::TransientError => Err(Error::NotFound),
    }
}

/// Lyrics kept before MBL read LRCLIB's word times: asks once more for them. The old text stays
/// when there are none, and is asked about again another day when LRCLIB does not answer.
async fn add_word_times(
    db: &Db,
    song: SongRef<'_>,
    lrclib_url: &str,
    meta: &TrackLookupMeta,
    kept: &str,
    now: i64,
) -> Option<Vec<LyricLine>> {
    let key = Some(source_key(LyricsSource::Lrclib));
    let client = lookup_client().ok()?;
    match fetch_provider(&client, LyricsSource::Lrclib, lrclib_url, meta).await {
        FetchOutcome::Found(hit) if hit.synced => {
            let (_, lines) = parse_lrc(&hit.text);
            if lines.iter().any(|line| !line.words.is_empty()) {
                remember(db, song, key, true, &format!("{WORDS_ASKED}{}", hit.text), now).await;
                return Some(lines);
            }
        }
        FetchOutcome::TransientError => {
            remember(db, song, key, true, kept, now).await;
            return None;
        }
        _ => {}
    }
    remember(db, song, key, true, &format!("{WORDS_ASKED}{kept}"), now).await;
    None
}

/// Stores an online result; a failure is logged and the lyrics are still returned.
async fn remember(
    db: &Db,
    song: SongRef<'_>,
    provider: Option<&str>,
    synced: bool,
    text: &str,
    now: i64,
) {
    let saved = match song {
        SongRef::Item(id) => cache::save_cached(db, id, provider, synced, text, now).await,
        SongRef::Online(key) => {
            mbl_db::repo::online_songs::save_cached(db, key, provider, synced, text, now).await
        }
    };
    if let Err(error) = saved {
        tracing::warn!(?song, %error, "could not cache online lyrics");
    }
}

fn source_key(source: LyricsSource) -> &'static str {
    match source {
        LyricsSource::Karalyr => "karalyr",
        LyricsSource::Lrclib => "lrclib",
        LyricsSource::Plugin => "plugin",
        LyricsSource::Sidecar => "sidecar",
        LyricsSource::Embedded => "embedded",
        LyricsSource::UltraStar => "ultrastar",
    }
}

fn source_from_key(key: &str) -> Option<LyricsSource> {
    match key {
        "karalyr" => Some(LyricsSource::Karalyr),
        "lrclib" => Some(LyricsSource::Lrclib),
        "plugin" => Some(LyricsSource::Plugin),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OnlineHit {
    source: LyricsSource,
    synced: bool,
    text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FetchOutcome {
    Found(OnlineHit),
    /// Every enabled provider answered cleanly with no lyrics (safe to negative-cache).
    NotFound,
    /// At least one provider failed transiently (timeout, 429, 5xx); do not negative-cache.
    TransientError,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibPayload {
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    plain_lyrics: Option<String>,
    /// LRCLIB's file with a time for each word, for some songs.
    #[serde(default)]
    lyricsfile: Option<String>,
}

fn lookup_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(format!("MBL/{} (https://github.com/msorenss/mbl)", env!("CARGO_PKG_VERSION")))
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
}

/// Queries Karalyr first (for word-synced enhanced LRC), falling back to LRCLIB.
/// Prefers synced lyrics from LRCLIB over plain-only lyrics from Karalyr.
async fn fetch_online_lyrics(
    karalyr_url: &str,
    lrclib_url: &str,
    meta: &TrackLookupMeta,
) -> FetchOutcome {
    let Ok(client) = lookup_client() else {
        return FetchOutcome::TransientError;
    };

    let mut plain_fallback: Option<OnlineHit> = None;
    let mut saw_transient = false;

    for (source, base) in [(LyricsSource::Karalyr, karalyr_url), (LyricsSource::Lrclib, lrclib_url)]
    {
        if base.is_empty() {
            continue;
        }
        match fetch_provider(&client, source, base, meta).await {
            FetchOutcome::Found(hit) if hit.synced => return FetchOutcome::Found(hit),
            FetchOutcome::Found(hit) => {
                if plain_fallback.is_none() {
                    plain_fallback = Some(hit);
                }
            }
            FetchOutcome::NotFound => {}
            FetchOutcome::TransientError => saw_transient = true,
        }
    }

    if let Some(hit) = plain_fallback {
        FetchOutcome::Found(hit)
    } else if saw_transient {
        FetchOutcome::TransientError
    } else {
        FetchOutcome::NotFound
    }
}

/// Asks the lyrics plugins in turn until one has timed lyrics. `built_in` is what MBL's own
/// sources answered: their plain text wins over a plugin's, and their fault still keeps the
/// song from being remembered as one without lyrics.
async fn ask_plugins(
    admin: &PluginAdminService,
    ids: &[String],
    meta: &TrackLookupMeta,
    built_in: FetchOutcome,
) -> FetchOutcome {
    let input = LyricsInput {
        title: meta.title.trim().to_owned(),
        artist: meta.artist.as_deref().unwrap_or_default().trim().to_owned(),
        album: meta.album.as_deref().map(str::trim).filter(|a| !a.is_empty()).map(str::to_owned),
        duration_ms: meta.duration_secs.map(|s| s.saturating_mul(1000)),
    };
    let (mut plain, mut fault) = match built_in {
        FetchOutcome::Found(hit) => (Some(hit), false),
        FetchOutcome::NotFound => (None, false),
        FetchOutcome::TransientError => (None, true),
    };
    let asking = async {
        for id in ids {
            let settings = admin.settings_for(id).await;
            let answer = admin
                .host()
                .call_as::<_, LyricsOutput>(id, Capability::Lyrics, "get", settings, &input)
                .await;
            match answer {
                Ok(out) if out.text.len() > MAX_ONLINE_BYTES => fault = true,
                Ok(out) => {
                    let (synced, lines) = parse_lrc(&out.text);
                    if lines.is_empty() {
                        continue;
                    }
                    let hit = OnlineHit { source: LyricsSource::Plugin, synced, text: out.text };
                    if synced {
                        return Some(hit);
                    }
                    plain.get_or_insert(hit);
                }
                Err(mbl_plugins::CallError::Plugin(e)) if e.code == PluginErrorCode::NotFound => {}
                Err(error) => {
                    tracing::info!(plugin = %id, %error, "lyrics plugin gave no answer");
                    fault = true;
                }
            }
        }
        None
    };
    match tokio::time::timeout(PLUGINS_DEADLINE, asking).await {
        Ok(Some(timed)) => return FetchOutcome::Found(timed),
        Ok(None) => {}
        Err(_) => fault = true,
    }
    match plain {
        Some(hit) => FetchOutcome::Found(hit),
        None if fault => FetchOutcome::TransientError,
        None => FetchOutcome::NotFound,
    }
}

async fn fetch_provider(
    client: &reqwest::Client,
    source: LyricsSource,
    base_url: &str,
    meta: &TrackLookupMeta,
) -> FetchOutcome {
    let artist = meta.artist.as_deref().unwrap_or_default().trim();
    let mut url = match reqwest::Url::parse(&format!("{base_url}/api/get")) {
        Ok(u) => u,
        Err(_) => return FetchOutcome::TransientError,
    };
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("track_name", meta.title.trim());
        query.append_pair("artist_name", artist);
        if let Some(album) = meta.album.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            query.append_pair("album_name", album);
        }
        if let Some(secs) = meta.duration_secs {
            query.append_pair("duration", &secs.to_string());
        }
    }

    let response = match client.get(url).send().await {
        Ok(res) => res,
        Err(error) => {
            let error = error.without_url();
            tracing::debug!(provider = source_key(source), %error, "online lyrics request failed");
            return FetchOutcome::TransientError;
        }
    };
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return FetchOutcome::NotFound;
    }
    if !status.is_success() {
        tracing::debug!(provider = source_key(source), %status, "online lyrics unexpected status");
        return FetchOutcome::TransientError;
    }
    if response.content_length().is_some_and(|len| len > MAX_ONLINE_BYTES as u64) {
        return FetchOutcome::TransientError;
    }
    let bytes = match response.bytes().await {
        Ok(b) if b.len() <= MAX_ONLINE_BYTES => b,
        _ => return FetchOutcome::TransientError,
    };
    let Ok(LrcLibHit { duration, lyrics: payload, .. }) = serde_json::from_slice(&bytes) else {
        return FetchOutcome::TransientError;
    };
    if let Some(mut text) = payload.timed_text() {
        let mut length = meta.duration_secs.map(|s| s as f64).or(duration);
        // The text of another recording: one as long as the video goes first.
        if source == LyricsSource::Lrclib
            && let Some(video) = meta.video_secs.map(|s| s as f64)
            && duration.is_none_or(|theirs| (theirs - video).abs() > SAME_LENGTH_SECS)
            && let Some(hits) = search(client, base_url, meta).await
            && let Some(better) = as_long(&hits, meta, video).into_iter().next()
        {
            (text, length) = (better, Some(video));
        }
        if source == LyricsSource::Lrclib
            && Shape::of(&text).translated()
            && let Some(better) = without_translation(client, base_url, meta, length, &text).await
        {
            text = better;
        }
        return FetchOutcome::Found(OnlineHit { source, synced: true, text });
    }
    if let Some(plain) = payload.plain_lyrics.filter(|s| !s.trim().is_empty()) {
        return FetchOutcome::Found(OnlineHit { source, synced: false, text: plain });
    }
    FetchOutcome::NotFound
}

impl LrcLibPayload {
    /// The lyrics with a time per word when they have it, else per line.
    fn timed_text(&self) -> Option<String> {
        let words = self.lyricsfile.as_deref().and_then(super::lyricsfile::to_lrc);
        words.or_else(|| self.synced_lyrics.clone().filter(|s| !s.trim().is_empty()))
    }
}

/// What is compared between two texts of a song.
struct Shape {
    lines: usize,
    words: usize,
    word_times: bool,
    /// See [`mbl_analysis::language::mixed_lines`].
    mixed: f32,
}

impl Shape {
    fn of(lrc: &str) -> Self {
        let (_, mut lines) = parse_lrc(lrc);
        lines.retain(|line| !line.text.is_empty());
        let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
        Self {
            lines: texts.len(),
            words: texts.iter().map(|text| text.split_whitespace().count()).sum(),
            word_times: lines.iter().any(|line| !line.words.is_empty()),
            mixed: mbl_analysis::language::mixed_lines(&texts),
        }
    }

    /// Whether the lines seem to carry a translation. A song that mixes languages was below
    /// half in every text tried, and one with its translation at nine lines of ten.
    fn translated(&self) -> bool {
        self.lines >= 8 && self.mixed >= 0.6
    }

    /// Whether this is `other` without its translation: as many lines, and far fewer words.
    fn is_part_of(&self, other: &Self) -> bool {
        let near = self.lines * 5 >= other.lines * 4 && self.lines * 4 <= other.lines * 5;
        near && self.words * 10 <= other.words * 7 && self.words * 4 >= other.words
    }
}

/// How long the search for a text without its translation may take: somebody waits for it.
const BETTER_TEXT_TIMEOUT: Duration = Duration::from_secs(8);

/// What LRCLIB has under the song's title and artist, of any length.
async fn search(
    client: &reqwest::Client,
    base_url: &str,
    meta: &TrackLookupMeta,
) -> Option<Vec<LrcLibHit>> {
    let mut url = reqwest::Url::parse(&format!("{base_url}/api/search")).ok()?;
    url.query_pairs_mut()
        .append_pair("track_name", meta.title.trim())
        .append_pair("artist_name", meta.artist.as_deref().unwrap_or_default().trim());
    let asking = async {
        let mut response = client.get(url).timeout(BETTER_TEXT_TIMEOUT).send().await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_SEARCH_BYTES {
                return None;
            }
        }
        serde_json::from_slice::<Vec<LrcLibHit>>(&body).ok()
    };
    asking.await
}

/// How much two lengths of the same recording may differ, in seconds.
const SAME_LENGTH_SECS: f64 = 3.0;
/// Texts tried on one song's voice.
const MAX_OTHER_TEXTS: usize = 5;

/// The song's timed texts for recordings about `secs` long, those with word times first.
fn as_long(hits: &[LrcLibHit], meta: &TrackLookupMeta, secs: f64) -> Vec<String> {
    let plain = |name: &str| -> String {
        name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
    };
    let same = |theirs: &Option<String>, ours: &str| {
        let (theirs, ours) = (plain(theirs.as_deref().unwrap_or_default()), plain(ours));
        !ours.is_empty() && theirs.starts_with(&ours)
    };
    let mut texts: Vec<(bool, String)> = Vec::new();
    for hit in hits {
        if hit.duration.is_none_or(|theirs| (theirs - secs).abs() > SAME_LENGTH_SECS)
            || !same(&hit.track_name, &meta.title)
            || !same(&hit.artist_name, meta.artist.as_deref().unwrap_or_default())
        {
            continue;
        }
        if let Some(text) = hit.lyrics.timed_text()
            && !texts.iter().any(|(_, known)| *known == text)
        {
            texts.push((Shape::of(&text).word_times, text));
        }
    }
    texts.sort_by_key(|(words, _)| !words);
    texts.into_iter().map(|(_, text)| text).take(MAX_OTHER_TEXTS).collect()
}

/// Other timed texts for a video's song, when online lyrics are on: those for a recording as
/// long as the video. Whether they fit its singing is for the caller to find out.
pub(crate) async fn other_texts(
    db: &Db,
    meta: &TrackLookupMeta,
) -> Result<Vec<(String, Vec<LyricLine>)>> {
    let config = read_config(db).await?;
    let Some(secs) = meta.video_secs.filter(|_| config.enabled && !config.lrclib_url.is_empty())
    else {
        return Ok(Vec::new());
    };
    let Ok(client) = lookup_client() else { return Ok(Vec::new()) };
    let hits = search(&client, &config.lrclib_url, meta).await.unwrap_or_default();
    Ok(as_long(&hits, meta, secs as f64)
        .into_iter()
        .map(|text| (parse_lrc(&text).1, text))
        .map(|(lines, text)| (text, lines))
        .collect())
}

/// Keeps one of [`other_texts`] as the song's lyrics.
pub(crate) async fn keep_text(db: &Db, key: &str, text: &str) {
    let now = mbl_core::time::now_ms() / 1000;
    let source = Some(source_key(LyricsSource::Lrclib));
    remember(db, SongRef::Online(key), source, true, &format!("{WORDS_ASKED}{text}"), now).await;
}

/// The same song's lyrics without the translation in `text`, when LRCLIB has them for a
/// recording as long. A song that is meant to mix languages has no such text and is kept.
async fn without_translation(
    client: &reqwest::Client,
    base_url: &str,
    meta: &TrackLookupMeta,
    length: Option<f64>,
    text: &str,
) -> Option<String> {
    let hits = search(client, base_url, meta).await?;
    let whole = Shape::of(text);
    hits.iter()
        .filter(|hit| match (hit.duration, length) {
            (Some(theirs), Some(ours)) => (theirs - ours).abs() <= 3.0,
            _ => false,
        })
        .filter_map(|hit| hit.lyrics.timed_text())
        .map(|text| (Shape::of(&text), text))
        .filter(|(shape, _)| shape.is_part_of(&whole) && !shape.translated())
        // LRCLIB's order among those as good.
        .min_by_key(|(shape, _)| !shape.word_times)
        .map(|(_, text)| text)
}

/// How long LRCLIB's search may take; it is slower than looking up one song.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(20);
/// Its answer has the lyrics of every song in it.
const MAX_SEARCH_BYTES: usize = 8 * 1024 * 1024;

/// A song LRCLIB has lyrics for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FoundSong {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub duration_ms: Option<i64>,
    pub synced: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibHit {
    #[serde(default)]
    track_name: Option<String>,
    #[serde(default)]
    artist_name: Option<String>,
    #[serde(default)]
    album_name: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    #[serde(flatten)]
    lyrics: LrcLibPayload,
}

/// Whether songs can be searched by their lyrics' source: online lyrics are on, with LRCLIB.
pub(crate) async fn searches_songs(db: &Db) -> Result<bool> {
    let config = read_config(db).await?;
    Ok(config.enabled && !config.lrclib_url.is_empty())
}

/// Songs with lyrics on LRCLIB for some words, or for an (artist, title), each once; those
/// whose lyrics follow the song first. The caller checks who is asking.
pub(crate) async fn search_songs(
    db: &Db,
    query: &str,
    named: Option<(&str, &str)>,
) -> Result<Vec<FoundSong>> {
    let config = read_config(db).await?;
    let mut url = reqwest::Url::parse(&format!("{}/api/search", config.lrclib_url))
        .map_err(|_| Error::Unavailable("LRCLIB's address is not valid".into()))?;
    match named {
        Some((artist, title)) => {
            url.query_pairs_mut()
                .append_pair("track_name", title)
                .append_pair("artist_name", artist);
        }
        None => {
            url.query_pairs_mut().append_pair("q", query);
        }
    }
    let client = reqwest::Client::builder()
        .user_agent(format!("MBL/{} (https://github.com/msorenss/mbl)", env!("CARGO_PKG_VERSION")))
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(SEARCH_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
        .map_err(Error::internal)?;
    let failed = |_| Error::External("LRCLIB did not answer".into());
    let mut response = client.get(url).send().await.map_err(failed)?;
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(Error::RateLimited { retry_after_secs: 60 });
    }
    if !response.status().is_success() {
        return Err(Error::External(format!("LRCLIB answered {}", response.status())));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_SEARCH_BYTES {
            return Err(Error::External("LRCLIB's answer is too large".into()));
        }
    }
    let hits: Vec<LrcLibHit> = serde_json::from_slice(&body)
        .map_err(|_| Error::External("LRCLIB's answer could not be read".into()))?;
    Ok(one_of_each(hits))
}

fn one_of_each(hits: Vec<LrcLibHit>) -> Vec<FoundSong> {
    let filled = |text: Option<String>| {
        text.map(|t| t.trim().chars().take(200).collect::<String>()).filter(|t| !t.is_empty())
    };
    let has = |text: &Option<String>| text.as_ref().is_some_and(|t| !t.trim().is_empty());
    let name = |song: &FoundSong| {
        format!("{} {}", song.artist, song.title)
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut songs: Vec<FoundSong> = hits
        .into_iter()
        .filter(|h| {
            !h.instrumental && (has(&h.lyrics.synced_lyrics) || has(&h.lyrics.plain_lyrics))
        })
        .filter_map(|h| {
            Some(FoundSong {
                synced: has(&h.lyrics.synced_lyrics),
                artist: filled(h.artist_name)?,
                title: filled(h.track_name)?,
                album: filled(h.album_name),
                duration_ms: h
                    .duration
                    .filter(|s| s.is_finite() && *s > 0.0 && *s < 86_400.0)
                    .map(|s| (s * 1000.0) as i64),
            })
        })
        .collect();
    // Stable: LRCLIB's order within each group.
    songs.sort_by_key(|s| !s.synced);
    let mut seen = std::collections::HashSet::new();
    songs.retain(|song| seen.insert(name(song)));
    songs
}

fn sidecar_candidates(audio: &Path) -> Vec<PathBuf> {
    ["lrc", "LRC"].iter().map(|ext| audio.with_extension(ext)).collect()
}

async fn read_sidecar(audio: &Path) -> Option<String> {
    for candidate in sidecar_candidates(audio) {
        let Ok(meta) = tokio::fs::metadata(&candidate).await else { continue };
        if !meta.is_file() || meta.len() > MAX_SIDECAR_BYTES {
            continue;
        }
        if let Ok(bytes) = tokio::fs::read(&candidate).await {
            return Some(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_owned());
        }
    }
    None
}

type RawWord = (i64, String);

struct RawTimedLine {
    ms: i64,
    text: String,
    words: Vec<RawWord>,
}

/// Parse LRC text. Returns `(synced, lines)`.
///
/// Supports multiple timestamps per line, `[offset:±ms]`, metadata tags and enhanced word
/// timings (`<mm:ss.xx>`). Text without any timestamps is returned as unsynced lines.
pub fn parse_lrc(text: &str) -> (bool, Vec<LyricLine>) {
    let mut offset_ms: i64 = 0;
    let mut timed: Vec<RawTimedLine> = Vec::new();
    let mut plain: Vec<String> = Vec::new();

    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        let mut is_tag = false;
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let inner = &stripped[..end];
            if let Some(ms) = parse_timestamp(inner) {
                stamps.push(ms);
            } else if let Some((key, value)) = inner.split_once(':') {
                if key.trim().eq_ignore_ascii_case("offset") {
                    offset_ms = value.trim().parse().unwrap_or(0);
                }
                is_tag = true;
            } else {
                break;
            }
            rest = stripped[end + 1..].trim_start();
        }
        let (line, raw_words) = parse_word_timings(rest, stamps.first().copied());
        if !stamps.is_empty() {
            let base = stamps[0];
            for stamp in stamps {
                let delta = stamp.saturating_sub(base);
                let words = if raw_words.is_empty() {
                    Vec::new()
                } else {
                    raw_words
                        .iter()
                        .map(|(ms, word)| (ms.saturating_add(delta), word.clone()))
                        .collect()
                };
                timed.push(RawTimedLine { ms: stamp, text: line.clone(), words });
            }
        } else if !is_tag && !line.is_empty() {
            plain.push(line);
        }
    }

    if timed.is_empty() {
        return (
            false,
            plain
                .into_iter()
                .map(|text| LyricLine { start_ms: None, text, words: Vec::new() })
                .collect(),
        );
    }
    timed.sort_by_key(|line| line.ms);
    // LRC defines a positive offset as "lyrics appear earlier".
    let lines = timed
        .into_iter()
        .map(|line| LyricLine {
            start_ms: Some(u64::try_from(line.ms.saturating_sub(offset_ms).max(0)).unwrap_or(0)),
            text: line.text,
            words: line
                .words
                .into_iter()
                .map(|(word_ms, word)| LyricWord {
                    start_ms: u64::try_from(word_ms.saturating_sub(offset_ms).max(0)).unwrap_or(0),
                    text: word,
                })
                .collect(),
        })
        .collect();
    (true, lines)
}

fn parse_timestamp(inner: &str) -> Option<i64> {
    let (min, sec) = inner.trim().split_once(':')?;
    let minutes: i64 = min.parse().ok()?;
    let (whole, frac) = sec.split_once(['.', ':']).unwrap_or((sec, ""));
    if whole.len() != 2 || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seconds: i64 = whole.parse().ok()?;
    if seconds >= 60 || !frac.bytes().all(|b| b.is_ascii_digit()) || frac.len() > 3 {
        return None;
    }
    let frac_ms = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().ok()? * 100,
        2 => frac.parse::<i64>().ok()? * 10,
        _ => frac.parse::<i64>().ok()?,
    };
    minutes.checked_mul(60_000)?.checked_add(seconds * 1000 + frac_ms)
}

/// Splits enhanced LRC word timings (`<mm:ss.xx>`) out of a line while keeping exact text.
/// Returns `(plain_text, words)` where `words` is empty when no valid word stamps exist.
fn parse_word_timings(text: &str, line_start_ms: Option<i64>) -> (String, Vec<RawWord>) {
    let mut chunks: Vec<(Option<i64>, String)> = Vec::new();
    let mut current_ms: Option<i64> = None;
    let mut current = String::new();
    let mut saw_stamp = false;
    let mut rest = text;

    while let Some(start) = rest.find('<') {
        current.push_str(&rest[..start]);
        match rest[start..].find('>') {
            Some(end) => {
                if let Some(ms) = parse_timestamp(&rest[start + 1..start + end]) {
                    saw_stamp = true;
                    if !current.is_empty() {
                        chunks.push((current_ms, std::mem::take(&mut current)));
                    }
                    current_ms = Some(ms);
                    rest = &rest[start + end + 1..];
                } else {
                    current.push('<');
                    rest = &rest[start + 1..];
                }
            }
            None => {
                current.push('<');
                rest = &rest[start + 1..];
            }
        }
    }
    current.push_str(rest);
    if !current.is_empty() {
        chunks.push((current_ms, current));
    }

    if !saw_stamp {
        let plain = chunks.into_iter().map(|(_, s)| s).collect::<String>().trim().to_owned();
        return (plain, Vec::new());
    }

    let plain: String =
        chunks.iter().map(|(_, s)| s.as_str()).collect::<String>().trim().to_owned();
    let mut words: Vec<RawWord> = Vec::new();
    if let Some(fallback_ms) = line_start_ms {
        for (ms_opt, chunk) in chunks {
            let ms = ms_opt.unwrap_or(fallback_ms);
            if chunk.trim().is_empty() {
                if let Some((_, prev)) = words.last_mut() {
                    prev.push_str(&chunk);
                }
            } else {
                words.push((ms, chunk));
            }
        }
        if let Some((_, first)) = words.first_mut() {
            let trimmed = first.trim_start().to_owned();
            *first = trimmed;
        }
        if let Some((_, last)) = words.last_mut() {
            let trimmed = last.trim_end().to_owned();
            *last = trimmed;
        }
    }
    (plain, words)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use axum::Json;
    use axum::Router;
    use axum::http::StatusCode;
    use axum::routing::get;
    use serde_json::json;

    async fn spawn_mock(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        format!("http://{addr}")
    }

    #[test]
    fn synced_lines_become_subtitles() {
        let line =
            |start_ms, text: &str| LyricLine { start_ms, text: text.into(), words: Vec::new() };
        let mut long = line(Some(60_000), "a long  line");
        long.words = vec![LyricWord { start_ms: 65_000, text: "line".into() }];
        let lines = [
            line(Some(1_500), "You & <me>"),
            line(Some(4_000), "until the break"),
            line(Some(5_000), ""),
            long,
            line(None, "not timed"),
            line(Some(3_600_000), "last"),
        ];
        assert_eq!(
            web_vtt(&lines).unwrap(),
            "WEBVTT\n\n00:00:01.500 --> 00:00:04.000\nYou &amp; &lt;me&gt;\n\n\
             00:00:04.000 --> 00:00:05.000\nuntil the break\n\n\
             00:01:00.000 --> 00:01:13.000\na long line\n\n\
             01:00:00.000 --> 01:00:08.000\nlast\n"
        );
        assert_eq!(web_vtt(&[line(None, "not timed"), line(Some(1), " ")]), None);
    }

    #[test]
    fn parses_synced_lrc_with_tags_offset_and_repeats() {
        let text = "\u{feff}[ar:Artist]\n[offset:+500]\n[00:12.50][01:02.00]Chorus\n[00:05.3]<00:05.30>First <00:06.00>line\n\n[00:20]Bridge";
        let (synced, lines) = parse_lrc(text.trim_start_matches('\u{feff}'));
        assert!(synced);
        let got: Vec<_> = lines.iter().map(|l| (l.start_ms.unwrap(), l.text.as_str())).collect();
        assert_eq!(
            got,
            vec![(4800, "First line"), (12_000, "Chorus"), (19_500, "Bridge"), (61_500, "Chorus")]
        );
        assert_eq!(
            lines[0].words,
            vec![
                LyricWord { start_ms: 4800, text: "First ".into() },
                LyricWord { start_ms: 5500, text: "line".into() },
            ]
        );
        assert!(lines[1].words.is_empty());
    }

    #[test]
    fn enhanced_lrc_handles_prefix_trailing_stamp_whitespace_and_repeats() {
        let text =
            "[offset:+200]\n[00:10.00][01:10.00]Oh <00:10.50>la <00:11.00> <00:11.50>la<00:12.00>";
        let (synced, lines) = parse_lrc(text);
        assert!(synced);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Oh la  la");
        assert_eq!(
            lines[0].words,
            vec![
                LyricWord { start_ms: 9800, text: "Oh ".into() },
                LyricWord { start_ms: 10_300, text: "la  ".into() },
                LyricWord { start_ms: 11_300, text: "la".into() },
            ]
        );
        // Repeated timestamp shifts word timings by the same delta (+60 s).
        assert_eq!(lines[1].start_ms, Some(69_800));
        assert_eq!(lines[1].words[0].start_ms, 69_800);
        assert_eq!(lines[1].words[1].start_ms, 70_300);
        assert_eq!(lines[1].words[2].start_ms, 71_300);
        let joined: String = lines[0].words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(joined, lines[0].text);
    }

    #[test]
    fn plain_text_is_unsynced() {
        let (synced, lines) = parse_lrc("Hello\n\nWorld <3\n");
        assert!(!synced);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].text, "World <3");
        assert!(lines.iter().all(|l| l.start_ms.is_none() && l.words.is_empty()));
    }

    #[test]
    fn invalid_timestamps_are_text_and_offset_never_goes_negative() {
        let (synced, lines) = parse_lrc("[offset:5000]\n[00:01.00]Early\n[ab:cd]x");
        assert!(synced);
        assert_eq!(
            lines,
            vec![LyricLine { start_ms: Some(0), text: "Early".into(), words: Vec::new() }]
        );
        assert_eq!(parse_timestamp("1:75.00"), None);
        assert_eq!(parse_timestamp("9223372036854775807:00"), None);
        assert_eq!(parse_timestamp("03:04.123"), Some(184_123));
    }

    #[test]
    fn empty_words_are_omitted_from_json() {
        let line = LyricLine { start_ms: Some(1500), text: "Hello".into(), words: Vec::new() };
        let value = serde_json::to_value(line).unwrap();
        assert_eq!(value, serde_json::json!({ "startMs": 1500, "text": "Hello" }));
    }

    #[test]
    fn validates_provider_urls() {
        assert_eq!(validate_provider_url("  ", "Karalyr").unwrap(), "");
        assert_eq!(
            validate_provider_url("https://lrclib.net/", "LRCLIB").unwrap(),
            "https://lrclib.net"
        );
        assert_eq!(
            validate_provider_url("http://127.0.0.1:8080/", "LRCLIB").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert!(validate_provider_url("ftp://example.com", "LRCLIB").is_err());
        assert!(validate_provider_url("https://user:pass@example.com", "LRCLIB").is_err());
        assert!(validate_provider_url("https://example.com?x=1", "LRCLIB").is_err());
    }

    #[tokio::test]
    async fn karalyr_synced_wins_and_lrclib_synced_beats_karalyr_plain() {
        let meta = TrackLookupMeta {
            title: "Song".into(),
            artist: Some("Band".into()),
            album: Some("Album".into()),
            duration_secs: Some(180),
            video_secs: None,
        };
        let karalyr_synced = spawn_mock(Router::new().route(
            "/api/get",
            get(|| async {
                Json(json!({ "syncedLyrics": "[00:01.00]<00:01.00>Hi <00:02.00>all" }))
            }),
        ))
        .await;
        let lrclib_404 =
            spawn_mock(Router::new().route("/api/get", get(|| async { StatusCode::NOT_FOUND })))
                .await;
        let hit = fetch_online_lyrics(&karalyr_synced, &lrclib_404, &meta).await;
        assert_eq!(
            hit,
            FetchOutcome::Found(OnlineHit {
                source: LyricsSource::Karalyr,
                synced: true,
                text: "[00:01.00]<00:01.00>Hi <00:02.00>all".into(),
            })
        );

        let karalyr_plain = spawn_mock(
            Router::new()
                .route("/api/get", get(|| async { Json(json!({ "plainLyrics": "Plain only" })) })),
        )
        .await;
        let lrclib_synced = spawn_mock(Router::new().route(
            "/api/get",
            get(|| async { Json(json!({ "syncedLyrics": "[00:01.00]Synced fallback" })) }),
        ))
        .await;
        let hit = fetch_online_lyrics(&karalyr_plain, &lrclib_synced, &meta).await;
        assert_eq!(
            hit,
            FetchOutcome::Found(OnlineHit {
                source: LyricsSource::Lrclib,
                synced: true,
                text: "[00:01.00]Synced fallback".into(),
            })
        );
    }

    #[tokio::test]
    async fn distinguishes_clean_miss_from_transient_error() {
        let meta = TrackLookupMeta {
            title: "Missing".into(),
            artist: Some("Band".into()),
            album: None,
            duration_secs: None,
            video_secs: None,
        };
        let not_found =
            spawn_mock(Router::new().route("/api/get", get(|| async { StatusCode::NOT_FOUND })))
                .await;
        let rate_limited = spawn_mock(
            Router::new().route("/api/get", get(|| async { StatusCode::TOO_MANY_REQUESTS })),
        )
        .await;

        assert_eq!(
            fetch_online_lyrics(&not_found, &not_found, &meta).await,
            FetchOutcome::NotFound
        );
        assert_eq!(
            fetch_online_lyrics(&rate_limited, &not_found, &meta).await,
            FetchOutcome::TransientError
        );
    }

    #[tokio::test]
    async fn a_text_with_its_translation_gives_way_to_the_song_alone() {
        let song = ["Ang ulan ay tapos na", "Hindi ka pa umuuwi", "Ikaw ang hanap ko", "Sa gabi"];
        let english =
            ["The rain is over now", "You are not home", "I look for you", "In the night"];
        let lrc = |line: &dyn Fn(usize) -> String| {
            (0..12).map(|i| format!("[00:{:02}.00]{}\n", i * 4, line(i))).collect::<String>()
        };
        let alone = lrc(&|i| song[i % 4].to_owned());
        let both = lrc(&|i| format!("{} ({})", song[i % 4], english[i % 4]));
        // A song that is sung in two languages, and so is every text of it.
        let mixed = lrc(&|i| format!("{} and you know {}", song[i % 4], english[i % 4]));
        let meta = TrackLookupMeta {
            title: "Song".into(),
            artist: Some("Band".into()),
            album: None,
            duration_secs: None,
            video_secs: None,
        };
        for (first, others, wanted) in [
            (&both, vec![(270.0, &both), (229.0, &mixed), (271.0, &alone)], &alone),
            // Another recording's times would be wrong.
            (&both, vec![(270.0, &both), (229.0, &alone)], &both),
            (&mixed, vec![(270.0, &mixed), (270.0, &mixed)], &mixed),
            (&alone, vec![], &alone),
        ] {
            let row = |(duration, text): (f64, &String)| json!({ "duration": duration, "syncedLyrics": text });
            let get_answer = row((270.0, first));
            let search_answer: Vec<_> = others.into_iter().map(row).collect();
            let searches = !search_answer.is_empty();
            let mut router =
                Router::new().route("/api/get", get(move || async move { Json(get_answer) }));
            if searches {
                router =
                    router.route("/api/search", get(move || async move { Json(search_answer) }));
            }
            let base = spawn_mock(router).await;
            let FetchOutcome::Found(hit) = fetch_online_lyrics("", &base, &meta).await else {
                panic!("no lyrics");
            };
            assert_eq!(&hit.text, wanted);
        }
    }
}
