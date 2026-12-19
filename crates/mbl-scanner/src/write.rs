//! Turning a probed file into items, versions, parts and streams (inside a transaction).

use mbl_core::{Error, ItemId, LibraryId, LibraryKind, MediaKind, Result, StreamKind};
use mbl_db::repo::media::{self, NewItem, NewPart, NewStream, VersionSummary};
use mbl_probe::{HdrKind, MediaInfo};
use sqlx::SqliteConnection;

use mbl_parser::walk::FoundFile;

/// What was written for one file.
#[derive(Debug, Default)]
pub struct Written {
    /// Newly created top-level items (movie/show/artist) that need metadata matching.
    pub new_top_items: Vec<ItemId>,
}

pub fn sort_title(title: &str) -> String {
    let lower = title.trim().to_lowercase();
    for article in ["the ", "a ", "an "] {
        if let Some(rest) = lower.strip_prefix(article)
            && !rest.is_empty()
        {
            return rest.to_owned();
        }
    }
    lower
}

pub fn hdr_name(h: HdrKind) -> String {
    match h {
        HdrKind::Hdr10 => "hdr10".into(),
        HdrKind::Hdr10Plus => "hdr10plus".into(),
        HdrKind::Hlg => "hlg".into(),
        HdrKind::DolbyVision { profile, .. } => format!("dv{profile}"),
    }
}

fn stream_kind(k: StreamKind) -> &'static str {
    match k {
        StreamKind::Video => "video",
        StreamKind::Audio => "audio",
        StreamKind::Subtitle => "subtitle",
        StreamKind::Attachment => "attachment",
    }
}

/// Owned strings backing a [`VersionSummary`].
pub struct Summary {
    container: String,
    video_codec: Option<String>,
    video_profile: Option<String>,
    hdr: Option<String>,
    audio_codec: Option<String>,
    bitrate: Option<i64>,
    width: Option<i64>,
    height: Option<i64>,
    bit_depth: Option<i64>,
    audio_channels: Option<i64>,
}

impl Summary {
    pub fn new(m: &MediaInfo) -> Self {
        let video = m.primary_video();
        let audio = m
            .streams_of(StreamKind::Audio)
            .find(|s| s.default)
            .or_else(|| m.streams_of(StreamKind::Audio).next());
        Self {
            container: m.container.clone(),
            video_codec: video.map(|v| v.codec.clone()),
            video_profile: video.and_then(|v| v.profile.clone()),
            hdr: video.and_then(|v| v.hdr).map(hdr_name),
            audio_codec: audio.map(|a| a.codec.clone()),
            bitrate: m.bitrate.and_then(|b| i64::try_from(b).ok()),
            width: video.and_then(|v| v.width).map(i64::from),
            height: video.and_then(|v| v.height).map(i64::from),
            bit_depth: video.and_then(|v| v.bit_depth).map(i64::from),
            audio_channels: audio.and_then(|a| a.channels).map(i64::from),
        }
    }

    pub fn as_version<'a>(&'a self, edition: Option<&'a str>) -> VersionSummary<'a> {
        VersionSummary {
            edition,
            container: Some(&self.container),
            bitrate: self.bitrate,
            width: self.width,
            height: self.height,
            video_codec: self.video_codec.as_deref(),
            video_profile: self.video_profile.as_deref(),
            bit_depth: self.bit_depth,
            hdr: self.hdr.as_deref(),
            audio_codec: self.audio_codec.as_deref(),
            audio_channels: self.audio_channels,
        }
    }
}

pub fn streams(m: &MediaInfo) -> Vec<NewStream<'_>> {
    m.streams
        .iter()
        .map(|s| NewStream {
            idx: i64::from(s.index),
            kind: stream_kind(s.kind),
            codec: &s.codec,
            profile: s.profile.as_deref(),
            language: s.language.as_deref(),
            title: s.title.as_deref(),
            is_default: s.default,
            is_forced: s.forced,
            external_path: s.external_path.as_deref(),
            width: s.width.map(i64::from),
            height: s.height.map(i64::from),
            bit_depth: s.bit_depth.map(i64::from),
            hdr: None,
            channels: s.channels.map(i64::from),
            channel_layout: s.channel_layout.as_deref(),
        })
        .collect()
}

pub struct FileCtx<'a> {
    pub library_id: LibraryId,
    pub kind: LibraryKind,
    pub file: &'a FoundFile,
    pub info: &'a MediaInfo,
    pub quick_hash: Option<&'a [u8]>,
    pub now: i64,
}

impl FileCtx<'_> {
    fn duration(&self) -> Option<i64> {
        i64::try_from(self.info.duration_ms).ok().filter(|d| *d > 0)
    }

    async fn add_part(
        &self,
        conn: &mut SqliteConnection,
        version_id: mbl_core::VersionId,
        part_index: i64,
    ) -> Result<()> {
        let probe = serde_json::to_string(self.info).map_err(Error::internal)?;
        let chapters = serde_json::to_string(&self.info.chapters).map_err(Error::internal)?;
        let part_id = media::insert_part(
            conn,
            &NewPart {
                version_id,
                path: &self.file.path,
                size: self.file.size,
                mtime: self.file.mtime,
                quick_hash: self.quick_hash,
                duration_ms: self.duration(),
                probe: &probe,
                chapters: &chapters,
                part_index,
            },
        )
        .await?;
        media::replace_streams(conn, part_id, &streams(self.info)).await
    }

    fn item<'b>(
        &self,
        kind: MediaKind,
        parent: Option<ItemId>,
        title: &'b str,
        sort: &'b str,
    ) -> NewItem<'b> {
        NewItem {
            library_id: self.library_id,
            kind: Some(kind),
            parent_id: parent,
            title,
            sort_title: sort,
            year: None,
            idx: None,
            parent_idx: None,
            originally_available_at: None,
            tmdb_id: None,
            tvdb_id: None,
            imdb_id: None,
            duration_ms: None,
        }
    }
}

/// Insert a new file. Returns `Validation` when the path cannot be understood (e.g. an episode
/// without any episode marker).
pub async fn write_new(conn: &mut SqliteConnection, ctx: &FileCtx<'_>) -> Result<Written> {
    match ctx.kind {
        LibraryKind::Movie | LibraryKind::HomeVideo => write_movie(conn, ctx).await,
        LibraryKind::Show => write_episode(conn, ctx).await,
        LibraryKind::Music => write_track(conn, ctx).await,
        LibraryKind::Photo => write_photo(conn, ctx).await,
        LibraryKind::Audiobook => write_audiobook(conn, ctx).await,
        LibraryKind::Book => write_book(conn, ctx).await,
    }
}

async fn top_item(
    conn: &mut SqliteConnection,
    ctx: &FileCtx<'_>,
    kind: MediaKind,
    item: NewItem<'_>,
    written: &mut Written,
) -> Result<ItemId> {
    if let Some(id) =
        media::find_top_item(conn, ctx.library_id, kind, item.title, item.year, item.tmdb_id)
            .await?
    {
        return Ok(id);
    }
    let id = media::insert_item(conn, &item, ctx.now).await?;
    written.new_top_items.push(id);
    Ok(id)
}

async fn child_item(
    conn: &mut SqliteConnection,
    ctx: &FileCtx<'_>,
    kind: MediaKind,
    item: NewItem<'_>,
) -> Result<ItemId> {
    let parent = item.parent_id.ok_or_else(|| Error::Validation("child without parent".into()))?;
    if let Some(id) = media::find_child(conn, parent, kind, item.idx, item.title).await? {
        return Ok(id);
    }
    media::insert_item(conn, &item, ctx.now).await
}

async fn write_movie(conn: &mut SqliteConnection, ctx: &FileCtx<'_>) -> Result<Written> {
    let rel = ctx.file.relative();
    if let Some(owner) = mbl_parser::extra_owner(rel) {
        return write_extra(conn, ctx, &owner).await;
    }
    let guess = mbl_parser::parse_movie(rel);
    let stem = std::path::Path::new(&ctx.file.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled");
    let title = if guess.title.is_empty() { stem.to_owned() } else { guess.title.clone() };
    let sort = sort_title(&title);

    let mut written = Written::default();
    let mut item = ctx.item(MediaKind::Movie, None, &title, &sort);
    item.year = guess.year;
    item.tmdb_id = guess.ids.tmdb;
    item.imdb_id = guess.ids.imdb.as_deref();
    item.duration_ms = ctx.duration();
    let item_id = top_item(conn, ctx, MediaKind::Movie, item, &mut written).await?;

    let edition = guess.edition.as_deref();
    let summary = Summary::new(ctx.info);
    let existing = match guess.part {
        Some(_) => {
            let dir = std::path::Path::new(&ctx.file.path)
                .parent()
                .and_then(|p| p.to_str())
                .unwrap_or("");
            media::find_multipart_version(
                conn,
                item_id,
                edition,
                &format!("{dir}{}", std::path::MAIN_SEPARATOR),
            )
            .await?
        }
        None => None,
    };
    let version_id = match existing {
        Some(v) => v,
        None => media::insert_version(conn, item_id, &summary.as_version(edition)).await?,
    };
    ctx.add_part(conn, version_id, i64::from(guess.part.unwrap_or(0))).await?;
    Ok(written)
}

/// An extra (`Movie-trailer.mkv`, `trailer.mp4`, `Trailers/…`) becomes an `extra` item under
/// its movie: the movie whose file name matches, else the only movie in that folder. Without
/// one it is skipped (and tried again on the next scan).
async fn write_extra(
    conn: &mut SqliteConnection,
    ctx: &FileCtx<'_>,
    owner: &mbl_parser::ExtraOwner,
) -> Result<Written> {
    let path = std::path::Path::new(&ctx.file.path);
    let mut dir = path.parent();
    for _ in 0..owner.up {
        dir = dir.and_then(std::path::Path::parent);
    }
    let Some(dir) = dir.and_then(|d| d.to_str()) else { return Ok(Written::default()) };
    if !dir.starts_with(ctx.file.root.trim_end_matches(['/', '\\'])) {
        return Ok(Written::default());
    }
    let owner_id = if ctx.kind == LibraryKind::Show {
        // Series: the show whose episodes lie under the folder.
        match media::shows_under_folder(conn, ctx.library_id, dir).await?.as_slice() {
            [only] => *only,
            _ => {
                tracing::debug!(path = %ctx.file.path, "extra without a series; skipped");
                return Ok(Written::default());
            }
        }
    } else {
        let movies = media::movies_in_folder(conn, ctx.library_id, dir).await?;
        let by_stem = owner
            .movie_stem
            .as_deref()
            .and_then(|s| movies.iter().find(|(_, stem)| stem.eq_ignore_ascii_case(s)));
        let mut ids: Vec<ItemId> = movies.iter().map(|(id, _)| *id).collect();
        ids.sort_by_key(|id| id.0);
        ids.dedup();
        match (by_stem, ids.as_slice()) {
            (Some((id, _)), _) => *id,
            (None, [only]) => *only,
            _ => {
                tracing::debug!(path = %ctx.file.path, "extra without a movie; skipped");
                return Ok(Written::default());
            }
        }
    };
    let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Extra");
    let sort = sort_title(title);
    let mut item = ctx.item(MediaKind::Extra, Some(owner_id), title, &sort);
    item.duration_ms = ctx.duration();
    let item_id = child_item(conn, ctx, MediaKind::Extra, item).await?;
    media::set_extra_kind(conn, item_id, owner.kind.as_str()).await?;
    let summary = Summary::new(ctx.info);
    let version_id = media::insert_version(conn, item_id, &summary.as_version(None)).await?;
    ctx.add_part(conn, version_id, 0).await?;
    Ok(Written::default())
}

async fn write_episode(conn: &mut SqliteConnection, ctx: &FileCtx<'_>) -> Result<Written> {
    let rel = ctx.file.relative();
    if let Some(owner) = mbl_parser::extra_owner(rel) {
        return write_extra(conn, ctx, &owner).await;
    }
    if mbl_parser::classify_extra(rel).is_some() {
        return Ok(Written::default());
    }
    let g = mbl_parser::parse_episode(rel);
    if g.show.is_empty() {
        return Err(Error::Validation(format!("cannot determine show for {rel}")));
    }
    let mut episodes: Vec<u32> = g.episodes.clone();
    if episodes.is_empty()
        && let Some(abs) = g.absolute
    {
        episodes.push(abs);
    }
    if episodes.is_empty() && g.air_date.is_none() {
        return Err(Error::Validation(format!("no episode number in {rel}")));
    }

    let mut written = Written::default();
    let show_sort = sort_title(&g.show);
    let mut show = ctx.item(MediaKind::Show, None, &g.show, &show_sort);
    show.year = g.show_year;
    show.tmdb_id = g.ids.tmdb;
    show.tvdb_id = g.ids.tvdb;
    show.imdb_id = g.ids.imdb.as_deref();
    let show_id = top_item(conn, ctx, MediaKind::Show, show, &mut written).await?;
    if written.new_top_items.last() == Some(&show_id) {
        media::set_scan_name(conn, show_id, &g.show).await?;
    }

    let season_no = g.season.or_else(|| g.air_date.map(|d| d.year().unsigned_abs())).unwrap_or(1);
    let season_title =
        if season_no == 0 { "Specials".to_owned() } else { format!("Season {season_no}") };
    let season_sort = season_title.to_lowercase();
    let mut season = ctx.item(MediaKind::Season, Some(show_id), &season_title, &season_sort);
    season.idx = Some(i64::from(season_no));
    let season_id = child_item(conn, ctx, MediaKind::Season, season).await?;

    let date = g.air_date.map(|d| d.to_string());
    let summary = Summary::new(ctx.info);
    let mut version_id = None;
    let targets: Vec<Option<u32>> =
        if episodes.is_empty() { vec![None] } else { episodes.into_iter().map(Some).collect() };
    for (i, ep) in targets.into_iter().enumerate() {
        let title = match (&g.title, ep, &date) {
            (Some(t), _, _) if i == 0 => t.clone(),
            (_, Some(n), _) => format!("Episode {n}"),
            (_, None, Some(d)) => d.clone(),
            _ => "Episode".to_owned(),
        };
        let sort = title.to_lowercase();
        let mut item = ctx.item(MediaKind::Episode, Some(season_id), &title, &sort);
        item.idx = ep.map(i64::from);
        item.parent_idx = Some(i64::from(season_no));
        item.originally_available_at = date.as_deref();
        item.duration_ms = ctx.duration();
        let episode_id = child_item(conn, ctx, MediaKind::Episode, item).await?;
        match version_id {
            None => {
                let v = media::insert_version(conn, episode_id, &summary.as_version(None)).await?;
                ctx.add_part(conn, v, 0).await?;
                version_id = Some(v);
            }
            Some(v) => media::link_item_version(conn, episode_id, v).await?,
        }
    }
    Ok(written)
}

async fn write_track(conn: &mut SqliteConnection, ctx: &FileCtx<'_>) -> Result<Written> {
    let g = mbl_parser::parse_music(ctx.file.relative());
    let tags = &ctx.info.tags;
    let tag = |k: &str| tags.get(k).cloned().filter(|v| !v.is_empty());
    let leading_number =
        |v: String| v.split(['/', ' ']).next().and_then(|n| n.trim().parse::<u32>().ok());

    // A file without tags may have an UltraStar karaoke file beside it that names the song
    // (song packs keep `Artist - Title/audio.mp3` with an untagged `audio.mp3`).
    let untagged =
        tag("title").is_none() || (tag("artist").is_none() && tag("album_artist").is_none());
    let karaoke = if untagged {
        let path = std::path::PathBuf::from(&ctx.file.path);
        tokio::task::spawn_blocking(move || mbl_parser::ultrastar::header_for(&path))
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    let sung = karaoke.clone().unwrap_or_default();

    let artist = tag("album_artist")
        .or_else(|| tag("artist"))
        .or(sung.artist)
        .or(g.artist)
        .unwrap_or_else(|| "Unknown Artist".into());
    // A folder named "Artist - Album" (or "Artist - Title" in song packs) is the album's name
    // without the artist.
    let folder_album = g.album.map(|a| {
        let prefix = format!("{artist} - ");
        match a.get(..prefix.len()) {
            Some(head) if head.eq_ignore_ascii_case(&prefix) => a[prefix.len()..].to_owned(),
            _ => a,
        }
    });
    let album =
        tag("album").or(sung.album).or(folder_album).unwrap_or_else(|| "Unknown Album".into());
    let stem = std::path::Path::new(&ctx.file.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Track");
    let title = tag("title").or(sung.title).or(g.title).unwrap_or_else(|| stem.to_owned());
    let track = tag("track").and_then(leading_number).or(g.track);
    let disc = tag("disc").and_then(leading_number).or(g.disc);
    let year = tag("date")
        .and_then(|d| d.get(..4).and_then(|y| y.parse::<i32>().ok()))
        .or(sung.year)
        .or(g.album_year);

    let mut written = Written::default();
    let artist_sort = sort_title(&artist);
    let artist_id = top_item(
        conn,
        ctx,
        MediaKind::Artist,
        ctx.item(MediaKind::Artist, None, &artist, &artist_sort),
        &mut written,
    )
    .await?;

    let album_sort = sort_title(&album);
    let mut album_item = ctx.item(MediaKind::Album, Some(artist_id), &album, &album_sort);
    album_item.year = year;
    let album_id = child_item(conn, ctx, MediaKind::Album, album_item).await?;

    let track_sort = title.to_lowercase();
    let mut track_item = ctx.item(MediaKind::Track, Some(album_id), &title, &track_sort);
    track_item.idx = track.map(i64::from);
    track_item.parent_idx = disc.map(i64::from);
    track_item.duration_ms = ctx.duration();
    // Tracks are matched by title: numbers repeat across discs.
    let track_id = match media::find_child(conn, album_id, MediaKind::Track, None, &title).await? {
        Some(id) => id,
        None => media::insert_item(conn, &track_item, ctx.now).await?,
    };

    let summary = Summary::new(ctx.info);
    let version_id = media::insert_version(conn, track_id, &summary.as_version(None)).await?;
    ctx.add_part(conn, version_id, 0).await?;

    // Pictures: a folder picture or the one inside the file for the album, a picture in the
    // artist's folder for the artist (each only when it has none yet).
    let embedded = ctx.info.streams.iter().any(|st| st.kind == StreamKind::Attachment);
    set_cover(conn, album_id, album_cover(ctx.file, embedded)).await?;
    set_cover(conn, artist_id, artist_picture(ctx.file)).await?;
    let genres = music_genres(tag("genre").or(sung.genre).as_deref());
    if !genres.is_empty() {
        mbl_db::repo::metadata::replace_tags(conn, track_id, "genre", &genres).await?;
        add_tags(conn, album_id, "genre", &genres).await?;
        add_tags(conn, artist_id, "genre", &genres).await?;
    }

    // MusicBrainz ids from Picard-tagged files: exact matches for the online lookup. ID3
    // keeps them in TXXX frames ("MusicBrainz Release Group Id"), Vorbis comments and MP4
    // as "MUSICBRAINZ_RELEASEGROUPID"; probe keys are lowercase. Several artists are
    // separated by "/" or ";": the first one is the album artist.
    let mb_id = |names: &[&str]| {
        names.iter().find_map(|k| tag(k)).and_then(|v| {
            v.split(['/', ';', ',']).map(str::trim).find(|id| is_mbid(id)).map(str::to_lowercase)
        })
    };
    if let Some(id) = mb_id(&["musicbrainz release group id", "musicbrainz_releasegroupid"]) {
        set_musicbrainz_id(conn, album_id, &id).await?;
    }
    if let Some(id) = mb_id(&[
        "musicbrainz album artist id",
        "musicbrainz_albumartistid",
        "musicbrainz artist id",
        "musicbrainz_artistid",
    ]) {
        set_musicbrainz_id(conn, artist_id, &id).await?;
    }

    let parse_rg = |k: &str| {
        tag(k).and_then(|v| v.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()))
    };
    let mb_track = tag("musicbrainz_trackid")
        .or_else(|| tag("musicbrainz_recordingid"))
        .or_else(|| tag("MUSICBRAINZ_TRACKID"));
    let lyrics = tag("lyrics")
        .or_else(|| tag("unsyncedlyrics"))
        .or_else(|| tag("unsynced lyrics"))
        .or_else(|| tag("USLT"));
    let rg_track_gain =
        parse_rg("replaygain_track_gain").or_else(|| parse_rg("REPLAYGAIN_TRACK_GAIN"));
    let rg_track_peak =
        parse_rg("replaygain_track_peak").or_else(|| parse_rg("REPLAYGAIN_TRACK_PEAK"));
    let rg_album_gain =
        parse_rg("replaygain_album_gain").or_else(|| parse_rg("REPLAYGAIN_ALBUM_GAIN"));
    let rg_album_peak =
        parse_rg("replaygain_album_peak").or_else(|| parse_rg("REPLAYGAIN_ALBUM_PEAK"));

    let _ = sqlx::query(
        r#"UPDATE media_items SET
             musicbrainz_id = COALESCE(?, musicbrainz_id),
             disc_number = COALESCE(?, disc_number),
             track_number = COALESCE(?, track_number),
             replaygain_track_gain = COALESCE(?, replaygain_track_gain),
             replaygain_track_peak = COALESCE(?, replaygain_track_peak),
             replaygain_album_gain = COALESCE(?, replaygain_album_gain),
             replaygain_album_peak = COALESCE(?, replaygain_album_peak),
             lyrics = COALESCE(?, lyrics)
           WHERE id = ?"#,
    )
    .bind(mb_track)
    .bind(disc.map(i64::from))
    .bind(track.map(i64::from))
    .bind(rg_track_gain)
    .bind(rg_track_peak)
    .bind(rg_album_gain)
    .bind(rg_album_peak)
    .bind(lyrics)
    .bind(track_id.0)
    .execute(&mut *conn)
    .await;

    Ok(written)
}

async fn write_photo(conn: &mut SqliteConnection, ctx: &FileCtx<'_>) -> Result<Written> {
    let stem = std::path::Path::new(&ctx.file.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Photo");
    let sort = stem.to_lowercase();
    let item = ctx.item(MediaKind::Photo, None, stem, &sort);
    let mut written = Written::default();
    let item_id = top_item(conn, ctx, MediaKind::Photo, item, &mut written).await?;

    let summary = Summary::new(ctx.info);
    let version_id = media::insert_version(conn, item_id, &summary.as_version(None)).await?;
    ctx.add_part(conn, version_id, 0).await?;

    let tags = &ctx.info.tags;
    let make = tags.get("make").or_else(|| tags.get("Make")).cloned();
    let model = tags.get("model").or_else(|| tags.get("Model")).cloned();
    let exif_date = tags
        .get("date")
        .or_else(|| tags.get("DateTimeOriginal"))
        .or_else(|| tags.get("creation_time"))
        .and_then(|d| {
            time::OffsetDateTime::parse(d, &time::format_description::well_known::Rfc3339).ok()
        })
        .map(|dt| dt.unix_timestamp() * 1000)
        .unwrap_or(ctx.file.mtime);

    let _ = sqlx::query(
        "UPDATE media_items SET exif_date = ?, camera_make = ?, camera_model = ? WHERE id = ?",
    )
    .bind(exif_date)
    .bind(make)
    .bind(model)
    .bind(item_id.0)
    .execute(&mut *conn)
    .await;

    Ok(written)
}

/// A picture next to a book or in its folder: `<stem>.jpg`, then `cover`/`folder`/`poster`.
fn folder_cover(file: &str) -> Option<String> {
    let path = std::path::Path::new(file);
    let dir = path.parent()?;
    let stem = path.file_stem()?.to_str()?;
    let mut names: Vec<String> = Vec::new();
    for ext in ["jpg", "jpeg", "png", "webp"] {
        names.push(format!("{stem}.{ext}"));
    }
    for base in ["cover", "folder", "poster", "front"] {
        for ext in ["jpg", "jpeg", "png", "webp"] {
            names.push(format!("{base}.{ext}"));
        }
    }
    let entries: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .collect();
    names.iter().find_map(|want| {
        entries
            .iter()
            .find(|have| have.eq_ignore_ascii_case(want))
            .and_then(|have| dir.join(have).to_str().map(|p| format!("file:{p}")))
    })
}

const PICTURE_EXTS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

/// The first of `bases` (any picture extension, any case) in `dir`, as a `file:` source.
fn picture_in(dir: &std::path::Path, bases: &[&str]) -> Option<String> {
    let entries: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .collect();
    bases.iter().find_map(|base| {
        PICTURE_EXTS.iter().find_map(|ext| {
            let want = format!("{base}.{ext}");
            entries
                .iter()
                .find(|have| have.eq_ignore_ascii_case(&want))
                .and_then(|have| dir.join(have).to_str().map(|p| format!("file:{p}")))
        })
    })
}

/// An album's cover: a picture in its folder, else the picture inside the track (`embedded`).
fn album_cover(file: &FoundFile, embedded: bool) -> Option<String> {
    let dir = std::path::Path::new(&file.path).parent()?;
    picture_in(dir, &["cover", "folder", "front", "album", "albumart", "albumartlarge"])
        .or_else(|| embedded.then(|| mbl_images::embedded_source(&file.path)))
}

/// An artist's picture: `artist.*` in the album folder, or `artist.*`/`folder.*` in the artist
/// folder. The album folder's parent counts as the artist folder only when the track sits at
/// least two folders below the library root (`Artist/Album/track`), so a flat `Album/track`
/// library never takes a picture from the library root.
fn artist_picture(file: &FoundFile) -> Option<String> {
    let path = std::path::Path::new(&file.path);
    let album_dir = path.parent()?;
    if let Some(found) = picture_in(album_dir, &["artist"]) {
        return Some(found);
    }
    let depth = file.relative().split(['/', '\\']).filter(|c| !c.is_empty()).count();
    if depth < 3 {
        return None;
    }
    picture_in(album_dir.parent()?, &["artist", "folder"])
}

/// Genres from a `genre` tag: split on `;`, `/`, `,` and NUL (ID3v2.4 lists), trimmed,
/// without duplicates or bare numbers (FFmpeg already names ID3v1 genre numbers), at most 8.
fn music_genres(raw: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw.unwrap_or_default().split([';', '/', ',', '\0']) {
        let name = part.trim().trim_matches(|c| c == '(' || c == ')').trim();
        if name.is_empty() || name.chars().count() > 60 || name.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        if !out.iter().any(|have| have.eq_ignore_ascii_case(name)) {
            out.push(name.to_owned());
        }
        if out.len() == 8 {
            break;
        }
    }
    out
}

/// Pictures and genres for music written before the scanner read them: albums and artists
/// without a picture get one from their files' folders (or the picture inside the first
/// track), tracks without genres get them from the tags stored with their probe. Returns how
/// many items changed.
pub async fn fill_music_details(
    db: &mbl_db::Db,
    library: &mbl_db::repo::libraries::Library,
) -> Result<usize> {
    let rows: Vec<(i64, i64, Option<i64>, String, String)> = sqlx::query_as(
        "SELECT t.id, al.id, al.parent_id, mp.path, mp.probe \
         FROM media_items t \
         JOIN media_items al ON al.id = t.parent_id AND al.kind = 'album' \
         JOIN media_versions mv ON mv.item_id = t.id \
         JOIN media_parts mp ON mp.version_id = mv.id \
         WHERE t.library_id = ? AND t.kind = 'track' \
         AND (NOT EXISTS (SELECT 1 FROM artwork a WHERE a.item_id = al.id AND a.kind = 'poster') \
              OR NOT EXISTS (SELECT 1 FROM artwork a WHERE a.item_id = al.parent_id AND a.kind = 'poster') \
              OR NOT EXISTS (SELECT 1 FROM item_tags it JOIN tags g ON g.id = it.tag_id \
                             WHERE it.item_id = t.id AND g.kind = 'genre')) \
         ORDER BY al.id, COALESCE(t.parent_idx, 0), COALESCE(t.idx, 0), mp.id",
    )
    .bind(library.id.0)
    .fetch_all(&db.read)
    .await?;
    let mut changed = 0;
    let mut albums_done = std::collections::HashSet::new();
    for (track, album, artist, path, probe) in rows {
        // One write connection per track, so other writers are not held up by folder reads.
        let mut conn = db.write.acquire().await?;
        let Some(root) =
            library.paths.iter().filter(|r| path.starts_with(r.as_str())).max_by_key(|r| r.len())
        else {
            continue;
        };
        let file = FoundFile { path: path.clone(), root: root.clone(), size: 0, mtime: 0 };
        let info: Option<MediaInfo> = serde_json::from_str(&probe).ok();
        let embedded = info
            .as_ref()
            .is_some_and(|i| i.streams.iter().any(|st| st.kind == StreamKind::Attachment));
        // Pictures once per album (its first track), genres per track.
        if albums_done.insert(album) {
            let before = poster_count(&mut conn, album).await?
                + match artist {
                    Some(a) => poster_count(&mut conn, a).await?,
                    None => 0,
                };
            set_cover(&mut conn, ItemId(album), album_cover(&file, embedded)).await?;
            if let Some(artist) = artist {
                set_cover(&mut conn, ItemId(artist), artist_picture(&file)).await?;
            }
            let after = poster_count(&mut conn, album).await?
                + match artist {
                    Some(a) => poster_count(&mut conn, a).await?,
                    None => 0,
                };
            changed += usize::try_from(after - before).unwrap_or(0);
        }
        let genres =
            music_genres(info.as_ref().and_then(|i| i.tags.get("genre")).map(String::as_str));
        let has_genres: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM item_tags it JOIN tags g ON g.id = it.tag_id \
             WHERE it.item_id = ? AND g.kind = 'genre'",
        )
        .bind(track)
        .fetch_one(&mut *conn)
        .await?;
        if !genres.is_empty() && has_genres == 0 {
            mbl_db::repo::metadata::replace_tags(&mut conn, ItemId(track), "genre", &genres)
                .await?;
            add_tags(&mut conn, ItemId(album), "genre", &genres).await?;
            if let Some(artist) = artist {
                add_tags(&mut conn, ItemId(artist), "genre", &genres).await?;
            }
            changed += 1;
        }
    }
    Ok(changed)
}

async fn poster_count(conn: &mut SqliteConnection, item: i64) -> Result<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM artwork WHERE item_id = ? AND kind = 'poster'")
        .bind(item)
        .fetch_one(&mut *conn)
        .await?)
}

/// Adds tags of `kind` to an item without removing the ones it has (albums and artists
/// collect their tracks' genres).
/// Stores a MusicBrainz id on an album or artist that has none yet.
async fn set_musicbrainz_id(conn: &mut SqliteConnection, item: ItemId, id: &str) -> Result<()> {
    sqlx::query(
        "UPDATE media_items SET musicbrainz_id = ? WHERE id = ? AND musicbrainz_id IS NULL",
    )
    .bind(id)
    .bind(item.0)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// A MusicBrainz id: a UUID.
fn is_mbid(s: &str) -> bool {
    s.len() == 36
        && s.char_indices().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() }
        })
}

async fn add_tags(
    conn: &mut SqliteConnection,
    item: ItemId,
    kind: &str,
    names: &[String],
) -> Result<()> {
    for name in names {
        sqlx::query("INSERT OR IGNORE INTO tags (kind, name) VALUES (?, ?)")
            .bind(kind)
            .bind(name)
            .execute(&mut *conn)
            .await?;
        sqlx::query(
            "INSERT OR IGNORE INTO item_tags (item_id, tag_id) \
             SELECT ?, id FROM tags WHERE kind = ? AND name = ?",
        )
        .bind(item.0)
        .bind(kind)
        .bind(name)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Sets the item's poster to `source` unless it already has artwork.
async fn set_cover(
    conn: &mut SqliteConnection,
    item: ItemId,
    source: Option<String>,
) -> Result<()> {
    let Some(source) = source else { return Ok(()) };
    let has: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM artwork WHERE item_id = ? AND kind = 'poster'")
            .bind(item.0)
            .fetch_one(&mut *conn)
            .await?;
    if has == 0 {
        mbl_db::repo::metadata::replace_artwork_urls(conn, item, "poster", &[source]).await?;
    }
    Ok(())
}

/// Authors, narrators and series are tags (kinds `author`, `narrator`, `series`).
async fn set_people(
    conn: &mut SqliteConnection,
    item: ItemId,
    kind: &str,
    names: &[String],
) -> Result<()> {
    let names: Vec<String> = names
        .iter()
        .flat_map(|n| n.split([';', '&']))
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty() && n.chars().count() <= 200)
        .take(16)
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    mbl_db::repo::metadata::replace_tags(conn, item, kind, &names).await
}

async fn set_book_details(
    conn: &mut SqliteConnection,
    item: ItemId,
    summary: Option<&str>,
    publisher: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "UPDATE media_items SET summary = COALESCE(summary, ?), studio = COALESCE(studio, ?) WHERE id = ?",
    )
    .bind(summary)
    .bind(publisher)
    .bind(item.0)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The leading number of a name ("03 - Chapter", "Part 2"), for ordering parts.
fn leading_number(name: &str) -> Option<u32> {
    let digits: String = name
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// An e-book, PDF or comic: one item per file.
async fn write_book(conn: &mut SqliteConnection, ctx: &FileCtx<'_>) -> Result<Written> {
    let info = crate::book::info(ctx.info);
    let path = std::path::Path::new(&ctx.file.path);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Book");
    let title =
        info.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| stem.to_owned());
    let sort = sort_title(&title);
    let mut written = Written::default();
    let mut item = ctx.item(MediaKind::Book, None, &title, &sort);
    item.year = info.year;
    item.idx = info.number.filter(|n| n.is_finite() && *n >= 0.0).map(|n| n as i64);
    // Same title by another author is another book: look for one with this file's authors.
    let existing =
        match media::find_top_item(conn, ctx.library_id, MediaKind::Book, &title, info.year, None)
            .await?
        {
            Some(id) if same_authors(conn, id, &info.authors).await? => Some(id),
            _ => None,
        };
    let item_id = match existing {
        Some(id) => id,
        None => {
            let id = media::insert_item(conn, &item, ctx.now).await?;
            written.new_top_items.push(id);
            id
        }
    };
    let summary = Summary::new(ctx.info);
    let version_id = media::insert_version(conn, item_id, &summary.as_version(None)).await?;
    ctx.add_part(conn, version_id, 0).await?;

    set_people(conn, item_id, "author", &info.authors).await?;
    if let Some(series) = &info.series {
        set_people(conn, item_id, "series", std::slice::from_ref(series)).await?;
    }
    set_book_details(conn, item_id, info.description.as_deref(), info.publisher.as_deref()).await?;
    let cover = info
        .cover
        .as_deref()
        .and_then(|entry| mbl_images::zip_source(&ctx.file.path, entry))
        .or_else(|| folder_cover(&ctx.file.path));
    set_cover(conn, item_id, cover).await?;
    Ok(written)
}

async fn same_authors(
    conn: &mut SqliteConnection,
    item: ItemId,
    authors: &[String],
) -> Result<bool> {
    let have: Vec<String> = sqlx::query_scalar(
        "SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id
         WHERE it.item_id = ? AND t.kind = 'author'",
    )
    .bind(item.0)
    .fetch_all(&mut *conn)
    .await?;
    Ok(have.is_empty()
        || authors.is_empty()
        || authors.iter().any(|a| have.iter().any(|h| h.eq_ignore_ascii_case(a.trim()))))
}

/// An audiobook file. A book is one `.m4b` or a folder of parts: the album tag, else the folder.
async fn write_audiobook(conn: &mut SqliteConnection, ctx: &FileCtx<'_>) -> Result<Written> {
    let tags = &ctx.info.tags;
    let tag = |k: &str| tags.get(k).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let rel = std::path::Path::new(ctx.file.relative());
    let stem = rel.file_stem().and_then(|s| s.to_str()).unwrap_or("Part").to_owned();
    let folders: Vec<String> = rel
        .parent()
        .map(|p| p.iter().filter_map(|c| c.to_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let single_file =
        rel.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("m4b"));

    let book = tag("album")
        .or_else(|| if single_file { tag("title") } else { None })
        .or_else(|| folders.last().cloned())
        .unwrap_or_else(|| stem.clone());
    let authors: Vec<String> = tag("album_artist")
        .or_else(|| tag("artist"))
        .or_else(|| tag("author"))
        .or_else(|| (folders.len() >= 2).then(|| folders[0].clone()))
        .into_iter()
        .collect();
    let narrators: Vec<String> = tag("narrator")
        .or_else(|| tag("narratedby"))
        .or_else(|| tag("composer"))
        .into_iter()
        .collect();
    let series = tag("series").or_else(|| tag("mvnm")).or_else(|| tag("grouping"));
    let number = tag("series-part")
        .or_else(|| tag("mvin"))
        .and_then(|n| n.split('/').next().and_then(|n| n.trim().parse::<f64>().ok()));
    let year = tag("date").and_then(|d| d.get(..4).and_then(|y| y.parse::<i32>().ok()));

    let mut written = Written::default();
    let sort = sort_title(&book);
    let mut item = ctx.item(MediaKind::Audiobook, None, &book, &sort);
    item.year = year;
    item.idx = number.filter(|n| n.is_finite() && *n >= 0.0).map(|n| n as i64);
    let existing =
        match media::find_top_item(conn, ctx.library_id, MediaKind::Audiobook, &book, None, None)
            .await?
        {
            Some(id) if same_authors(conn, id, &authors).await? => Some(id),
            _ => None,
        };
    let book_id = match existing {
        Some(id) => id,
        None => {
            let id = media::insert_item(conn, &item, ctx.now).await?;
            written.new_top_items.push(id);
            id
        }
    };

    let part_title =
        if single_file { book.clone() } else { tag("title").unwrap_or_else(|| stem.clone()) };
    let track = tag("track")
        .and_then(|t| t.split('/').next().and_then(|n| n.trim().parse::<u32>().ok()))
        .or_else(|| leading_number(&stem));
    let disc =
        tag("disc").and_then(|t| t.split('/').next().and_then(|n| n.trim().parse::<u32>().ok()));
    let part_sort =
        format!("{:05}-{:05}-{}", disc.unwrap_or(0), track.unwrap_or(0), stem.to_lowercase());
    let mut part = ctx.item(MediaKind::Track, Some(book_id), &part_title, &part_sort);
    part.idx = track.map(i64::from);
    part.parent_idx = disc.map(i64::from);
    part.duration_ms = ctx.duration();
    // Parts are found by their file name: titles like "Chapter 1" repeat across discs.
    let part_id =
        match media::find_child(conn, book_id, MediaKind::Track, None, &part_title).await? {
            Some(id) if !single_file && tag("title").is_some() => {
                // Two files with the same title tag: keep them apart by file name.
                let same_file: Option<i64> =
                    sqlx::query_scalar("SELECT 1 FROM media_items WHERE id = ? AND sort_title = ?")
                        .bind(id.0)
                        .bind(&part_sort)
                        .fetch_optional(&mut *conn)
                        .await?;
                match same_file {
                    Some(_) => id,
                    None => media::insert_item(conn, &part, ctx.now).await?,
                }
            }
            Some(id) => id,
            None => media::insert_item(conn, &part, ctx.now).await?,
        };
    let summary = Summary::new(ctx.info);
    let version_id = media::insert_version(conn, part_id, &summary.as_version(None)).await?;
    ctx.add_part(conn, version_id, 0).await?;

    set_people(conn, book_id, "author", &authors).await?;
    set_people(conn, book_id, "narrator", &narrators).await?;
    if let Some(series) = &series {
        set_people(conn, book_id, "series", std::slice::from_ref(series)).await?;
    }
    let description = tag("description").or_else(|| tag("comment")).or_else(|| tag("synopsis"));
    set_book_details(conn, book_id, description.as_deref(), tag("publisher").as_deref()).await?;
    set_cover(conn, book_id, folder_cover(&ctx.file.path)).await?;
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_numbers_come_from_the_name() {
        assert_eq!(leading_number("03 - Chapter Three"), Some(3));
        assert_eq!(leading_number("Part 12"), Some(12));
        assert_eq!(leading_number("Prologue"), None);
    }

    #[test]
    fn sort_titles_drop_articles() {
        assert_eq!(sort_title("The Matrix"), "matrix");
        assert_eq!(sort_title("A Quiet Place"), "quiet place");
        assert_eq!(sort_title("An Education"), "education");
        assert_eq!(sort_title("The"), "the");
        assert_eq!(sort_title("Theory"), "theory");
    }
}

#[cfg(test)]
mod music_tests {
    use super::music_genres;

    #[test]
    fn genre_tags_become_a_short_clean_list() {
        assert_eq!(music_genres(Some("Electronic; Synthwave")), ["Electronic", "Synthwave"]);
        assert_eq!(music_genres(Some("Rock/Pop,rock\0(Jazz)")), ["Rock", "Pop", "Jazz"]);
        assert!(music_genres(Some("17")).is_empty());
        assert!(music_genres(Some("  ;  ")).is_empty());
        assert!(music_genres(None).is_empty());
        assert_eq!(music_genres(Some("a;b;c;d;e;f;g;h;i;j")).len(), 8);
    }
}
