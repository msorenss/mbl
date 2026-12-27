//! Karaoke versions of a song (plan K7, Y7d): instrumental videos made for singing. One is
//! recognised by its title when it plays, borrows the lyrics and the karaoke file of the video
//! MBL already knows for the song, and is lined up with it by its music.

use mbl_analysis::music_match::{Chroma, MusicMatch, match_music};
use mbl_db::repo::online_songs::{self as repo, TimingSource};

use super::songs::song_key_for;
use super::*;
use crate::stems::SongAudio;

/// The largest shift between two recordings: some music videos open with minutes of film.
pub(super) const MAX_SHIFT_MS: i64 = 180_000;
const MAX_VERSIONS: usize = 12;

/// Words that make a video a version to sing to.
const MARKS: &[&str] = &["karaoke", "instrumental", "singalong", "karafun"];
/// Words in such titles that are not the song's name or its artist.
const EXTRA: &[&str] = &[
    "karaoke",
    "instrumental",
    "singalong",
    "karafun",
    "version",
    "with",
    "lyrics",
    "lyric",
    "on",
    "screen",
    "official",
    "video",
    "original",
    "in",
    "the",
    "style",
    "of",
    "by",
    "made",
    "famous",
    "studio",
    "backing",
    "track",
    "hd",
    "hq",
    "4k",
    "music",
    "sing",
    "king",
    "zoom",
    "vocal",
    "star",
    "vocals",
    "guide",
    "and",
    "no",
    "songs",
    "song",
    "a",
    "as",
    "popularized",
    "cover",
    "from",
    "youtube",
    "key",
    "lower",
    "higher",
    "party",
    "tyme",
    "stingray",
    "audio",
    "feat",
    "ft",
];
/// Several songs in one video fit none of them.
const SEVERAL: &[&str] = &["medley", "mashup", "megamix", "nonstop", "playlist"];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace(['\'', '’'], "")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whether every word of `wanted` (at least one) is in `title`.
pub(super) fn has_words(title: &str, wanted: &str) -> bool {
    let (said, wanted) = (words(title), words(wanted));
    !wanted.is_empty() && wanted.iter().all(|w| said.contains(w))
}

/// Whether the title says the video is made for singing to.
pub fn is_karaoke_title(title: &str) -> bool {
    let words = words(title);
    words.iter().any(|w| MARKS.contains(&w.as_str()))
        && !words.iter().any(|w| SEVERAL.contains(&w.as_str()))
}

/// Whether `title` names this song: every word of its artist and title is there, and at most
/// two words belong to neither (a longer title is another song).
pub fn names_song(title: &str, artist: &str, song: &str) -> bool {
    let said = words(title);
    let (artist, song) = (words(artist), words(song));
    if artist.is_empty() || song.is_empty() {
        return false;
    }
    let wanted: HashSet<&String> = artist.iter().chain(&song).collect();
    wanted.iter().all(|w| said.contains(w))
        && said.iter().filter(|w| !wanted.contains(w) && !EXTRA.contains(&w.as_str())).count() <= 2
}

/// A video to sing to instead of the song's own.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeVersion {
    pub url: String,
    pub title: String,
}

/// Words that make an upload something else than what was asked for, unless both have them.
const OTHER_KIND: &[&str] = &[
    "karaoke",
    "instrumental",
    "cover",
    "live",
    "remix",
    "reaction",
    "tutorial",
    "lesson",
    "nightcore",
    "slowed",
    "sped",
    "trailer",
    "8d",
];
const MAX_UPLOADS: usize = 6;

/// Whether `title` is likely the same recording or programme as `wanted`: most of its words are
/// there, and neither is a cover, a karaoke version and so on when the other is not.
fn same_content(wanted: &str, title: &str) -> bool {
    let (wanted, said) = (words(wanted), words(title));
    let kind = |list: &[String], word: &str| list.iter().any(|w| w == word);
    if OTHER_KIND.iter().any(|word| kind(&wanted, word) != kind(&said, word))
        || SEVERAL.iter().any(|word| kind(&wanted, word) != kind(&said, word))
    {
        return false;
    }
    let telling: HashSet<&String> =
        wanted.iter().filter(|w| !EXTRA.contains(&w.as_str())).collect();
    let found = telling.iter().filter(|w| said.contains(w)).count();
    !telling.is_empty() && found * 4 >= telling.len() * 3
}

/// Whether `title` is a cover, a live recording, several songs in one and so on, when what was
/// asked for is not. A karaoke version is not one: it is made for singing to.
fn is_another_kind(wanted: &str, title: &str) -> bool {
    let (wanted, said) = (words(wanted), words(title));
    OTHER_KIND
        .iter()
        .chain(SEVERAL)
        .filter(|word| !MARKS.contains(word))
        .any(|word| said.iter().any(|w| w == word) && !wanted.iter().any(|w| w == word))
}

/// A YouTube video found by words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundVideo {
    pub url: String,
    pub title: String,
    pub song_key: String,
    pub duration_ms: Option<u64>,
}

/// Another upload of a video that does not play.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OtherUpload {
    pub url: String,
    pub title: String,
}

/// The versions being lined up now (`true`), and those that failed since the server started.
pub(super) type Matching = Arc<std::sync::Mutex<std::collections::HashMap<String, bool>>>;

impl OnlineService {
    /// The known song a karaoke video is a version of: its title names the artist and the song.
    /// A song with a karaoke file is preferred, then the one with the longest name.
    pub(super) async fn original_of(&self, key: &str, title: &str) -> Result<Option<String>> {
        if !is_karaoke_title(title) {
            return Ok(None);
        }
        Ok(repo::originals(&self.db)
            .await?
            .into_iter()
            .filter(|(song, _)| {
                song.key != key
                    && !is_karaoke_title(&song.title)
                    && names_song(title, song.artist.as_deref().unwrap_or_default(), &song.title)
            })
            .max_by_key(|(song, has_file)| (*has_file, song.title.len()))
            .map(|(song, _)| song.key))
    }

    /// Whether the caller may use sources outside the server at all (WebTV's rule).
    pub fn may_search(actor: &Actor) -> bool {
        Self::authorize(actor).is_ok()
    }

    /// Whether an admin has turned WebTV on.
    pub async fn is_on(&self) -> bool {
        self.require_enabled().await.is_ok()
    }

    /// Whether YouTube videos can be found and played: WebTV is on, and a plugin plays them.
    pub async fn plays_youtube(&self) -> bool {
        self.require_enabled().await.is_ok() && !self.youtube_plugins().await.is_empty()
    }

    pub(super) async fn youtube_plugins(&self) -> Vec<String> {
        match &self.plugin_admin {
            Some(admin) => admin.host().extractors_for("www.youtube.com").await,
            None => Vec::new(),
        }
    }

    /// YouTube's own search, asked from the plugin that plays its videos (yt-dlp plugin 0.6.0).
    /// `None` when no plugin answered.
    pub(super) async fn youtube_hits(
        &self,
        query: &str,
        limit: u32,
        patience: Duration,
    ) -> Option<Vec<Hit>> {
        let admin = self.plugin_admin.as_ref()?;
        for id in self.youtube_plugins().await {
            let input = WebSearchInput { query: query.to_owned(), limit };
            let settings = admin.settings_for(&id).await;
            let call = admin.host().call_as::<_, OnlineSearchOutput>(
                &id,
                Capability::OnlineResolve,
                "search",
                settings,
                &input,
            );
            match tokio::time::timeout(patience, call).await {
                Ok(Ok(found)) => {
                    let hits = found.hits.into_iter().take(limit as usize);
                    return Some(
                        hits.map(|h| Hit {
                            url: h.url,
                            title: h.title,
                            duration_ms: h.duration_ms,
                            // This search has the channel as its summary.
                            channel: h.summary,
                            ..Hit::default()
                        })
                        .collect(),
                    );
                }
                Ok(Err(error)) => {
                    tracing::debug!(target: "mbl::online", plugin = %id, %error, "plugin does not search YouTube");
                }
                Err(_) => {
                    tracing::info!(target: "mbl::online", plugin = %id, "YouTube's search took too long");
                }
            }
        }
        None
    }

    /// YouTube videos for some words, in YouTube's own order: asked from the plugin that plays
    /// them (yt-dlp plugin 0.6.0), else found with WebTV's search.
    pub async fn youtube_videos(&self, actor: &Actor, query: &str) -> Result<Vec<FoundVideo>> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        let hits = match self.youtube_hits(query, 20, Duration::from_secs(12)).await {
            Some(hits) => hits,
            None => self.remote_hits(&format!("{query} youtube"), query, true).await?.1,
        };
        let mut seen = HashSet::new();
        Ok(hits
            .into_iter()
            .filter_map(|hit| {
                let song_key = song_key_for(&hit.url)?;
                let url = format!(
                    "https://www.youtube.com/watch?v={}",
                    super::songs::video_id(&song_key)?
                );
                seen.insert(song_key.clone()).then(|| FoundVideo {
                    url,
                    title: metadata::text(&hit.title, 300),
                    song_key,
                    duration_ms: hit.duration_ms,
                })
            })
            .collect())
    }

    /// The videos among YouTube's that are this song, covers and live recordings last.
    pub async fn videos_of_song(
        &self,
        actor: &Actor,
        artist: &str,
        title: &str,
    ) -> Result<Vec<FoundVideo>> {
        let name = format!("{artist} {title}");
        let mut found = self.youtube_videos(actor, name.trim()).await?;
        found.retain(|v| has_words(&v.title, title));
        found.sort_by_key(|v| is_another_kind(&name, &v.title));
        Ok(found)
    }

    /// Videos to sing the song to, found with WebTV's search.
    pub async fn karaoke_versions(&self, actor: &Actor, key: &str) -> Result<Vec<KaraokeVersion>> {
        let song = self.song(actor, key).await?;
        let artist = song.artist.clone().unwrap_or_default();
        if artist.is_empty() {
            return Err(Error::Validation("MBL does not know who sings this song".into()));
        }
        let query = format!("{artist} {} karaoke version", song.title);
        let (_, hits) = self.remote_hits(&query, &query, true).await?;
        let mut seen = HashSet::from([song.key.clone()]);
        Ok(hits
            .into_iter()
            .filter(|hit| {
                is_karaoke_title(&hit.title)
                    && names_song(&hit.title, &artist, &song.title)
                    && song_key_for(&hit.url).is_some_and(|k| seen.insert(k))
            })
            .take(MAX_VERSIONS)
            .map(|hit| KaraokeVersion { url: hit.url, title: metadata::text(&hit.title, 300) })
            .collect())
    }

    /// Other uploads of a YouTube video that does not play, found with WebTV's search. `title` is
    /// what the viewer was shown; a song someone played before is looked for by its own name.
    pub async fn other_uploads(
        &self,
        actor: &Actor,
        url: &str,
        title: &str,
    ) -> Result<Vec<OtherUpload>> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        let key = song_key_for(url).ok_or_else(|| {
            Error::Validation("MBL looks for other uploads of YouTube videos only".into())
        })?;
        let name = match repo::song(&self.db, &key).await? {
            Some(song) => match &song.artist {
                Some(artist) if !artist.is_empty() => format!("{artist} {}", song.title),
                _ => song.title,
            },
            None => metadata::text(title, 200),
        };
        // An address in place of a title, or a word or two of it, would find anything.
        if words(&name).iter().all(|w| EXTRA.contains(&w.as_str())) || name.contains("://") {
            return Err(Error::Validation("MBL does not know what this video is called".into()));
        }
        let query = format!("{name} youtube");
        let (_, hits) = self.remote_hits(&query, &query, true).await?;
        let mut seen = HashSet::from([key]);
        Ok(hits
            .into_iter()
            .filter(|hit| {
                same_content(&name, &hit.title)
                    && song_key_for(&hit.url).is_some_and(|k| seen.insert(k))
            })
            .take(MAX_UPLOADS)
            .map(|hit| OtherUpload { url: hit.url, title: metadata::text(&hit.title, 300) })
            .collect())
    }

    /// The version's shift against its original, whether MBL found it, and whether it is being
    /// looked for now (in the background: it takes some seconds).
    pub(super) async fn version_timing(
        &self,
        key: &str,
        original: &str,
    ) -> Result<(repo::Timing, bool)> {
        if let Some(timing) = repo::timing(&self.db, key).await? {
            return Ok((timing, false));
        }
        let unknown = repo::Timing { offset_ms: 0, transpose: 0, source: TimingSource::NotFound };
        if !self.can_hear(key, original).await {
            return Ok((unknown, false));
        }
        {
            let Ok(mut matching) = self.matching.lock() else { return Ok((unknown, false)) };
            if let Some(running) = matching.get(key) {
                return Ok((unknown, *running));
            }
            matching.insert(key.to_owned(), true);
        }
        let (service, key, original) = (self.clone(), key.to_owned(), original.to_owned());
        tokio::spawn(async move {
            let outcome = service.line_up(&key, &original).await;
            if let Err(error) = &outcome {
                tracing::warn!(target: "mbl::lyrics", song = %key, %error, "could not compare the karaoke version with the original");
            }
            if let Ok(mut matching) = service.matching.lock() {
                match outcome {
                    Ok(_) => matching.remove(&key),
                    Err(_) => matching.insert(key, false),
                };
            }
        });
        Ok((unknown, true))
    }

    /// Whether both videos' sound can be read: separated already, or MBL may fetch it.
    async fn can_hear(&self, key: &str, original: &str) -> bool {
        let Some(stems) = &self.stems else { return false };
        stems.video_stems().await.enabled
            || (stems.song_backing(key).await.is_ok() && stems.song_backing(original).await.is_ok())
    }

    /// Compares the two recordings and keeps what was found.
    pub(super) async fn line_up(&self, key: &str, original: &str) -> Result<Option<MusicMatch>> {
        let original_music = self.music(original).await?;
        let version_music = self.music(key).await?;
        let found = tokio::task::spawn_blocking(move || {
            match_music(&original_music, &version_music, MAX_SHIFT_MS)
        })
        .await
        .map_err(Error::internal)?;
        tracing::info!(target: "mbl::lyrics", song = %key, %original, ?found, "compared a karaoke version with the original");
        let timing = match found {
            Some(m) => repo::Timing {
                offset_ms: m.shift_ms,
                transpose: m.semitones,
                source: TimingSource::Auto,
            },
            None => repo::Timing { offset_ms: 0, transpose: 0, source: TimingSource::NotFound },
        };
        repo::set_timing(&self.db, key, timing).await?;
        Ok(found)
    }

    async fn music(&self, key: &str) -> Result<Vec<Chroma>> {
        let stems =
            self.stems.as_ref().ok_or_else(|| Error::Unavailable("no voice separation".into()))?;
        let fetch: Option<SongAudio> = if stems.song_backing(key).await.is_ok() {
            None
        } else if stems.video_stems().await.enabled {
            Some(self.song_audio(key).await?)
        } else {
            return Err(Error::Validation("Turn on voice separation for videos first".into()));
        };
        stems.song_music(key, fetch).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_uploads_are_of_the_same_thing() {
        let wanted = "ABBA Dancing Queen";
        for title in [
            "ABBA - Dancing Queen (Official Music Video)",
            "Abba Dancing Queen lyrics HQ",
            "Dancing Queen — ABBA 1976",
        ] {
            assert!(same_content(wanted, title), "{title}");
        }
        for title in [
            "ABBA - Dancing Queen (Karaoke Version)",
            "Dancing Queen ABBA guitar cover",
            "ABBA - Dancing Queen live 1977",
            "ABBA - Waterloo",
            "ABBA megamix Dancing Queen",
        ] {
            assert!(!same_content(wanted, title), "{title}");
        }
        assert!(same_content("Queen Karaoke Radio Ga Ga", "Radio Ga Ga - Queen (Karaoke)"));
        assert!(!same_content("Official Video", "Official Video"));
    }

    #[test]
    fn karaoke_titles_name_their_song() {
        for title in [
            "ABBA - Waterloo - Karaoke Version from Zoom Karaoke - YouTube",
            "Waterloo in the style of ABBA | Karaoke with Lyrics",
            "Abba - Waterloo (Karaoke Studio Version) (With Vocal Guide) with Lyrics On Screen",
            "Waterloo (Eurovision Sweden) - ABBA | Karaoke Version | KaraFun",
        ] {
            assert!(is_karaoke_title(title) && names_song(title, "ABBA", "Waterloo"), "{title}");
        }
        assert!(names_song("DONT STOP ME NOW Queen Karaoke", "Queen", "Don't Stop Me Now"));
        assert!(!is_karaoke_title("ABBA - Waterloo (Official Music Video)"));
        assert!(!is_karaoke_title("Abba Karaoke Medley (Waterloo, Dancing Queen)"));
        assert!(!names_song("Queen - Bohemian Rhapsody (Karaoke)", "ABBA", "Waterloo"));
        assert!(
            !names_song("Adele - Hello Goodbye My Old Friend (Karaoke)", "Adele", "Hello"),
            "a longer title is another song"
        );
    }
}
