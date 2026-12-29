//! Find and download subtitles from OpenSubtitles.
//!
//! A downloaded subtitle is saved next to the video as `<name>.<language>.srt` (the same naming
//! the scanner reads, so it survives a rescan) and added to the file's tracks right away.

use std::path::{Path, PathBuf};

use mbl_core::plugin_api::{
    Capability, ExternalIds, SubtitleDownloadInput, SubtitleDownloadOutput, SubtitleSearchInput,
    SubtitleSearchOutput, TitleKind, TitleRef,
};
use mbl_core::{Actor, Error, ItemId, MediaKind, PartId, Result};
use mbl_db::Db;
use mbl_db::repo::media::StreamPart;
use mbl_db::repo::settings::SettingsRepo;
use mbl_metadata::{OpenSubtitlesClient, SubtitleQuery};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{ItemService, StreamService};

mod generate;
pub use generate::{GenerateSubtitlesRequest, GenerationState, SubtitleGeneration};

const KEY_API: &str = "opensubtitles_api_key";
const KEY_USER: &str = "opensubtitles_username";
const KEY_PASSWORD: &str = "opensubtitles_password";

/// OpenSubtitles settings as shown to an admin; the key and password are never returned.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpenSubtitlesSettings {
    pub has_api_key: bool,
    pub username: String,
    pub has_password: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOpenSubtitlesSettings {
    /// New API key; leave out to keep the stored one.
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub username: String,
    /// New password; leave out to keep the stored one.
    #[serde(default)]
    pub password: Option<String>,
    /// Remove the stored key, username and password.
    #[serde(default)]
    pub clear: bool,
}

/// One subtitle file found.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleSearchHit {
    /// OpenSubtitles' file id (0 for a plugin's hit).
    pub file_id: u64,
    /// The plugin that found it; left out for OpenSubtitles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The plugin's own id for the file, passed back when downloading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_file: Option<String>,
    pub language: String,
    pub release: String,
    pub file_name: String,
    pub downloads: u32,
    pub rating: f64,
    pub hearing_impaired: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadSubtitleRequest {
    #[serde(default)]
    pub file_id: u64,
    /// The plugin that found the file (from the search hit); OpenSubtitles when left out.
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub plugin_file: Option<String>,
    /// Language of the file (`sv`, `en`…), used in the file name.
    pub language: String,
    #[serde(default)]
    pub hearing_impaired: bool,
    /// The file that plays (`partId` of the playback); the original when left out.
    #[serde(default)]
    pub part_id: Option<PartId>,
}

/// A subtitle saved next to the video and added as a track.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedSubtitleTrack {
    pub part_id: PartId,
    /// Track index to choose in the player.
    pub stream_index: u32,
    pub language: String,
    pub file_name: String,
    /// Downloads left today, when OpenSubtitles says.
    pub remaining: Option<i64>,
    /// MBL is moving the cues to where people speak in the background; the file is rewritten
    /// only when that clearly fits better.
    pub retiming: bool,
}

#[derive(Debug, Clone)]
pub struct SubtitleSearchService {
    db: Db,
    items: ItemService,
    stream: StreamService,
    base_url: Option<String>,
    generations: std::sync::Arc<generate::Generations>,
    plugin_admin: Option<crate::plugin_admin::PluginAdminService>,
}

/// Plugins with the `subtitles` capability.
async fn subtitle_plugins(admin: Option<&crate::plugin_admin::PluginAdminService>) -> Vec<String> {
    match admin {
        Some(admin) => admin.host().with_capability(Capability::Subtitles).await,
        None => Vec::new(),
    }
}

/// WebVTT to SubRip (MBL stores downloaded subtitles as `.srt`): numbered cues, commas in the
/// times, cue settings and the header dropped.
pub(crate) fn vtt_to_srt(vtt: &str) -> String {
    let mut out = String::new();
    let mut n = 0;
    for block in vtt.replace("\r\n", "\n").split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let Some(at) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let mut times = lines[at].split_whitespace();
        let (Some(start), Some(_), Some(end)) = (times.next(), times.next(), times.next()) else {
            continue;
        };
        let fix = |t: &str| {
            let t = t.replace('.', ",");
            if t.matches(':').count() == 1 { format!("00:{t}") } else { t }
        };
        n += 1;
        out.push_str(&format!("{n}\n{} --> {}\n", fix(start), fix(end)));
        for line in &lines[at + 1..] {
            out.push_str(line);
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

/// `sv`, `en`, `pt-br`: letters and one optional region.
pub(crate) fn clean_language(raw: &str) -> Result<String> {
    let lang = raw.trim().to_ascii_lowercase();
    let ok = match lang.split_once('-') {
        Some((l, r)) => {
            l.len() == 2
                && l.chars().all(|c| c.is_ascii_lowercase())
                && (2..=3).contains(&r.len())
                && r.chars().all(|c| c.is_ascii_lowercase())
        }
        None => lang.len() == 2 && lang.chars().all(|c| c.is_ascii_lowercase()),
    };
    if !ok {
        return Err(Error::Validation("Choose a language such as sv or en".into()));
    }
    Ok(lang)
}

/// `<dir>/<stem>.<lang>[.sdh][.<n>].srt` that does not exist yet.
fn free_sidecar(video: &Path, language: &str, sdh: bool) -> Result<PathBuf> {
    let dir = video.parent().ok_or(Error::NotFound)?;
    let stem = video.file_stem().and_then(|s| s.to_str()).ok_or(Error::NotFound)?;
    let tags = if sdh { format!("{language}.sdh") } else { language.to_owned() };
    for n in 0..100 {
        let name =
            if n == 0 { format!("{stem}.{tags}.srt") } else { format!("{stem}.{tags}.{n}.srt") };
        let path = dir.join(name);
        if !path.exists() {
            return Ok(path);
        }
    }
    Err(Error::Conflict("there are already many subtitles in this language".into()))
}

/// Subtitle text as UTF-8 (read as Latin-1 when the file is not UTF-8, as older files often are).
fn subtitle_text(bytes: &[u8]) -> Result<String> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    };
    if !text.contains("-->") {
        return Err(Error::External("The downloaded file is not a subtitle".into()));
    }
    Ok(text)
}

impl SubtitleSearchService {
    pub fn new(db: Db, stream: StreamService) -> Self {
        Self {
            items: ItemService::new(db.clone()),
            db,
            stream,
            base_url: None,
            generations: Default::default(),
            plugin_admin: None,
        }
    }

    /// Ask plugins with the `subtitles` capability too.
    pub fn with_plugin_admin(mut self, admin: crate::plugin_admin::PluginAdminService) -> Self {
        self.plugin_admin = Some(admin);
        self
    }

    /// Use another OpenSubtitles address (tests).
    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    fn settings(&self) -> SettingsRepo {
        SettingsRepo::new(self.db.clone())
    }

    async fn stored(&self, key: &str) -> Result<Option<String>> {
        Ok(self.settings().get(key).await?.filter(|v| !v.is_empty()))
    }

    pub async fn get_settings(&self, actor: &Actor) -> Result<OpenSubtitlesSettings> {
        actor.require_admin()?;
        Ok(OpenSubtitlesSettings {
            has_api_key: self.stored(KEY_API).await?.is_some(),
            username: self.stored(KEY_USER).await?.unwrap_or_default(),
            has_password: self.stored(KEY_PASSWORD).await?.is_some(),
        })
    }

    pub async fn update_settings(
        &self,
        actor: &Actor,
        update: UpdateOpenSubtitlesSettings,
    ) -> Result<OpenSubtitlesSettings> {
        actor.require_admin()?;
        let repo = self.settings();
        if update.clear {
            for key in [KEY_API, KEY_USER, KEY_PASSWORD] {
                repo.delete(key).await?;
            }
            return self.get_settings(actor).await;
        }
        if let Some(key) = update.api_key.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()) {
            repo.set(KEY_API, &key).await?;
        }
        repo.set(KEY_USER, update.username.trim()).await?;
        if let Some(password) = update.password.filter(|p| !p.is_empty()) {
            repo.set(KEY_PASSWORD, &password).await?;
        }
        self.get_settings(actor).await
    }

    /// Whether searching is possible (an API key is stored, or a subtitle plugin is on).
    pub async fn available(&self) -> Result<bool> {
        Ok(self.stored(KEY_API).await?.is_some()
            || !subtitle_plugins(self.plugin_admin.as_ref()).await.is_empty())
    }

    async fn client(&self) -> Result<OpenSubtitlesClient> {
        let key = self.stored(KEY_API).await?.ok_or_else(|| {
            Error::Validation(
                "Subtitle search is not set up: an admin adds an OpenSubtitles API key under \
                 Server settings"
                    .into(),
            )
        })?;
        // Another address (a test server) can be set in the settings table; there is no API for it.
        let base = match &self.base_url {
            Some(url) => Some(url.clone()),
            None => self.stored("opensubtitles_base_url").await?,
        };
        Ok(match base {
            Some(url) => OpenSubtitlesClient::with_base_url(&url, Some(key)),
            None => OpenSubtitlesClient::new(Some(key)),
        })
    }

    /// Check the key (and sign-in, when a username is stored).
    pub async fn test(&self, actor: &Actor) -> Result<()> {
        actor.require_admin()?;
        let client = self.client().await?;
        if let (Some(user), Some(password)) =
            (self.stored(KEY_USER).await?, self.stored(KEY_PASSWORD).await?)
        {
            client.login(&user, &password).await?;
        } else {
            client
                .search(&SubtitleQuery {
                    language: "en",
                    imdb_id: Some("0133093"),
                    ..Default::default()
                })
                .await?;
        }
        Ok(())
    }

    /// Who may fetch subtitles: anyone who can see the title, except managed profiles.
    async fn video(&self, actor: &Actor, item: ItemId) -> Result<mbl_db::repo::items::ItemDetail> {
        if actor.is_managed {
            return Err(Error::Forbidden);
        }
        let detail = self.items.get(actor, item).await?;
        if !matches!(detail.kind, MediaKind::Movie | MediaKind::Episode) {
            return Err(Error::Validation("Subtitles can be found for movies and episodes".into()));
        }
        Ok(detail)
    }

    pub async fn search(
        &self,
        actor: &Actor,
        item: ItemId,
        language: &str,
    ) -> Result<Vec<SubtitleSearchHit>> {
        let language = clean_language(language)?;
        let detail = self.video(actor, item).await?;
        let plugins = subtitle_plugins(self.plugin_admin.as_ref()).await;
        let client = match self.client().await {
            Ok(client) => Some(client),
            Err(error) if plugins.is_empty() => return Err(error),
            Err(_) => None,
        };
        let name = detail.title.clone();
        let mut query = SubtitleQuery { language: &language, ..Default::default() };
        let mut show_tmdb = None;
        let mut show_imdb = None;
        if detail.kind == MediaKind::Episode {
            // Episode → season → show.
            let season = match detail.parent_id {
                Some(id) => self.items.get(actor, id).await.ok(),
                None => None,
            };
            let show = match season.as_ref().and_then(|s| s.parent_id) {
                Some(id) => self.items.get(actor, id).await.ok(),
                None => None,
            };
            show_tmdb = show.as_ref().and_then(|s| s.tmdb_id);
            show_imdb = show.as_ref().and_then(|s| s.imdb_id.clone());
            query.parent_tmdb_id = show_tmdb;
            query.season = detail.parent_idx.or(season.as_ref().and_then(|s| s.idx));
            query.episode = detail.idx;
        } else {
            query.tmdb_id = detail.tmdb_id;
            query.imdb_id = detail.imdb_id.as_deref();
        }
        if query.tmdb_id.is_none() && query.imdb_id.is_none() && show_tmdb.is_none() {
            query.query = Some(&name);
        }
        let mut hits: Vec<SubtitleSearchHit> = Vec::new();
        let mut failure = None;
        if let Some(client) = client {
            match client.search(&query).await {
                Ok(found) => hits.extend(found.into_iter().take(50).map(|c| SubtitleSearchHit {
                    file_id: c.file_id,
                    provider: None,
                    plugin_file: None,
                    language: c.language,
                    release: c.release_name,
                    file_name: c.file_name,
                    downloads: c.download_count,
                    rating: c.rating,
                    hearing_impaired: c.hearing_impaired,
                })),
                Err(error) => failure = Some(error),
            }
        }
        if let Some(admin) = &self.plugin_admin {
            let episode = detail.kind == MediaKind::Episode;
            let title = TitleRef {
                kind: if episode { TitleKind::Episode } else { TitleKind::Movie },
                ids: ExternalIds {
                    tmdb: detail.tmdb_id,
                    imdb: detail.imdb_id.clone(),
                    ..Default::default()
                },
                title: Some(name.clone()),
                original_title: detail.original_title.clone(),
                year: detail.year.and_then(|y| i32::try_from(y).ok()),
                season: query.season.and_then(|s| u32::try_from(s).ok()),
                episode: query.episode.and_then(|e| u32::try_from(e).ok()),
                series_ids: episode.then(|| ExternalIds {
                    tmdb: show_tmdb,
                    imdb: show_imdb.clone(),
                    ..Default::default()
                }),
                language: None,
            };
            let input = SubtitleSearchInput {
                title,
                languages: vec![language.clone()],
                duration_ms: detail.duration_ms.and_then(|d| u64::try_from(d).ok()),
            };
            for id in &plugins {
                let settings = admin.settings_for(id).await;
                match admin
                    .host()
                    .call_as::<_, SubtitleSearchOutput>(
                        id,
                        Capability::Subtitles,
                        "search",
                        settings,
                        &input,
                    )
                    .await
                {
                    Ok(out) => {
                        hits.extend(out.results.into_iter().take(50).map(|c| SubtitleSearchHit {
                            file_id: 0,
                            provider: Some(id.clone()),
                            plugin_file: Some(c.id),
                            language: c.language,
                            release: c.name.clone(),
                            file_name: c.name,
                            downloads:
                                c.downloads.map_or(0, |d| u32::try_from(d).unwrap_or(u32::MAX)),
                            rating: 0.0,
                            hearing_impaired: c.hearing_impaired,
                        }))
                    }
                    Err(error) => {
                        tracing::info!(plugin = %id, %error, "subtitle plugin search failed");
                    }
                }
            }
        }
        match failure {
            Some(error) if hits.is_empty() => Err(error),
            _ => Ok(hits),
        }
    }

    /// The subtitle text from the plugin that found it, as SubRip.
    async fn plugin_file(&self, provider: &str, file: &str) -> Result<String> {
        let admin = self.plugin_admin.as_ref().ok_or(Error::NotFound)?;
        if !subtitle_plugins(Some(admin)).await.iter().any(|p| p == provider) {
            return Err(Error::Validation(
                "That subtitle plugin is not installed or is off".into(),
            ));
        }
        let settings = admin.settings_for(provider).await;
        let out: SubtitleDownloadOutput = admin
            .host()
            .call_as(
                provider,
                Capability::Subtitles,
                "download",
                settings,
                &SubtitleDownloadInput { id: file.to_owned() },
            )
            .await
            .map_err(|e| Error::External(format!("The subtitle plugin failed: {e}")))?;
        if out.text.len() > 2 * 1024 * 1024 {
            return Err(Error::External("The plugin's subtitle is larger than 2 MiB".into()));
        }
        match out.format.as_str() {
            "srt" => Ok(out.text),
            "vtt" => Ok(vtt_to_srt(&out.text)),
            other => Err(Error::External(format!(
                "MBL keeps SRT and WebVTT subtitles; the plugin sent {other}"
            ))),
        }
    }

    /// The file a new subtitle belongs to: `wanted`, or the one playback prefers. A track on
    /// another file of the title cannot be chosen in the player.
    async fn subtitle_part(&self, item: ItemId, wanted: Option<PartId>) -> Result<StreamPart> {
        let mut parts = mbl_db::repo::media::parts_for_item(&self.db, item).await?;
        parts.retain(|p| p.missing_since.is_none());
        if let Some(id) = wanted {
            return parts.into_iter().find(|p| p.id == id).ok_or(Error::NotFound);
        }
        crate::playback::originals_first(&mut parts);
        parts
            .into_iter()
            .next()
            .ok_or_else(|| Error::Validation("This title has no video file".into()))
    }

    /// Puts a subtitle from another server next to this file and adds it as a track (admins).
    /// It was made for this file, or one as long, so its times stay as they are.
    pub(crate) async fn import(
        &self,
        actor: &Actor,
        part: PartId,
        language: &str,
        sdh: bool,
        bytes: &[u8],
    ) -> Result<()> {
        actor.require_admin()?;
        // Files the user put there may say `eng`; the language becomes a part of the name.
        let three = language.len() == 3 && language.bytes().all(|b| b.is_ascii_lowercase());
        let language = if three { language.to_owned() } else { clean_language(language)? };
        let video = self.stream.resolve_part(actor, part).await?.path;
        if video.to_str().is_some_and(crate::stream::is_node_path) {
            return Err(Error::Validation(
                "Subtitles cannot be saved next to files on a storage node yet".into(),
            ));
        }
        let text = subtitle_text(bytes)
            .map_err(|_| Error::Validation("the file is not a subtitle".into()))?;
        let target = free_sidecar(&video, &language, sdh)?;
        let path = target.to_str().ok_or(Error::NotFound)?.to_owned();
        tokio::fs::write(&target, text.as_bytes()).await.map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => {
                Error::Conflict("MBL may not write to the film's folder".into())
            }
            _ => Error::internal(e),
        })?;
        mbl_db::repo::media::add_external_subtitle(
            &self.db,
            part,
            &language,
            sdh.then_some("SDH"),
            &path,
        )
        .await?;
        Ok(())
    }

    /// Download a subtitle next to the title's video and add it as a track.
    pub async fn download(
        &self,
        actor: &Actor,
        item: ItemId,
        req: DownloadSubtitleRequest,
    ) -> Result<DownloadedSubtitleTrack> {
        let language = clean_language(&req.language)?;
        let detail = self.video(actor, item).await?;
        let part = self.subtitle_part(detail.id, req.part_id).await?;
        let resolved = self.stream.resolve_part(actor, part.id).await?;
        if resolved.path.to_str().is_some_and(|p| p.starts_with(mbl_core::NODE_URI_SCHEME)) {
            return Err(Error::Validation(
                "Subtitles cannot be saved next to files on a storage node yet".into(),
            ));
        }
        let target = free_sidecar(&resolved.path, &language, req.hearing_impaired)?;

        let (text, remaining) = match (&req.provider, &req.plugin_file) {
            (Some(provider), Some(file)) => {
                (subtitle_text(self.plugin_file(provider, file).await?.as_bytes())?, None)
            }
            (Some(_), None) => {
                return Err(Error::Validation("Which file of the plugin's is missing".into()));
            }
            _ => {
                let client = self.client().await?;
                let token = match (self.stored(KEY_USER).await?, self.stored(KEY_PASSWORD).await?) {
                    (Some(user), Some(password)) => Some(client.login(&user, &password).await?),
                    _ => None,
                };
                let file = client.download(req.file_id, token.as_deref()).await?;
                (subtitle_text(&file.bytes)?, file.remaining)
            }
        };
        tokio::fs::write(&target, text.as_bytes()).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                Error::Validation(format!(
                    "MBL may not write in the folder {}; give the MBL service write access there",
                    target.parent().map(|p| p.display().to_string()).unwrap_or_default()
                ))
            } else {
                Error::internal(e)
            }
        })?;

        let target_str = target.to_str().ok_or(Error::NotFound)?.to_owned();
        let stream_index = mbl_db::repo::media::add_external_subtitle(
            &self.db,
            part.id,
            &language,
            req.hearing_impaired.then_some("SDH"),
            &target_str,
        )
        .await?;
        tracing::info!(part = part.id.0, stream_index, "subtitle downloaded");
        // Files from OpenSubtitles are often timed for another release of the film. Matching
        // them to the speech can mean reading the whole video, so it runs after the answer.
        let stream = self.stream.clone();
        let (part_id, saved) = (part.id, target.clone());
        tokio::spawn(async move {
            if let Err(error) = stream.retime_subtitle_file(part_id, stream_index, &saved).await {
                tracing::warn!(%error, part = part_id.0, stream_index, "downloaded subtitles were not re-timed");
            }
        });
        Ok(DownloadedSubtitleTrack {
            part_id: part.id,
            stream_index,
            language,
            file_name: target.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned(),
            remaining,
            retiming: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_and_file_names() {
        assert_eq!(clean_language(" SV ").unwrap(), "sv");
        assert_eq!(clean_language("pt-BR").unwrap(), "pt-br");
        assert!(clean_language("swedish").is_err());
        assert!(clean_language("../x").is_err());

        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Heat (1995).mkv");
        let first = free_sidecar(&video, "sv", false).unwrap();
        assert_eq!(first.file_name().unwrap(), "Heat (1995).sv.srt");
        std::fs::write(&first, "x").unwrap();
        assert_eq!(
            free_sidecar(&video, "sv", false).unwrap().file_name().unwrap(),
            "Heat (1995).sv.1.srt"
        );
        assert_eq!(
            free_sidecar(&video, "sv", true).unwrap().file_name().unwrap(),
            "Heat (1995).sv.sdh.srt"
        );
    }

    #[test]
    fn webvtt_from_plugins_is_kept_as_srt() {
        let vtt = "WEBVTT\n\nNOTE hi\n\nintro\n00:01.500 --> 00:03.000 align:start\nHej\nDå\n\n01:00:00.000 --> 01:00:01.000\nX\n";
        assert_eq!(
            vtt_to_srt(vtt),
            "1\n00:00:01,500 --> 00:00:03,000\nHej\nDå\n\n2\n01:00:00,000 --> 01:00:01,000\nX\n\n"
        );
    }

    #[test]
    fn only_subtitle_text_is_saved() {
        let srt = "\u{feff}1\n00:00:01,000 --> 00:00:02,000\nHej\n";
        assert!(subtitle_text(srt.as_bytes()).unwrap().starts_with('1'));
        assert_eq!(
            subtitle_text(b"1\n00:00:01,000 --> 00:00:02,000\nCaf\xe9\n").unwrap().lines().nth(2),
            Some("Café")
        );
        assert!(subtitle_text(b"<html>").is_err());
    }
}
