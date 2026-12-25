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
