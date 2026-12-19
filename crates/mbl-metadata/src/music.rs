//! Matching music: an artist and its albums against MusicBrainz, covers from the Cover Art
//! Archive, and the artist's picture and biography from Wikidata/Wikipedia.
//!
//! What the files gave wins: an album's own cover and genres, the year in its tags, and the
//! MusicBrainz ids Picard wrote. Online values fill what is missing; locked fields are never
//! written. The library's "use only NFO files" mode keeps music offline too.

use mbl_core::events::Event;
use mbl_core::{ItemId, MediaKind, Result, time::now_ms};
use mbl_db::repo::metadata::{self, MatchTarget, MetadataUpdate, NfoMode};
use mbl_db::repo::music_info::{self, MusicInfo};
use mbl_db::repo::settings::SettingsRepo;

use crate::musicbrainz::{MbArtist, MusicBrainz, MusicSources, release_year};
use crate::worker::Matcher;

/// Artist names that are placeholders, not artists.
const PLACEHOLDER_ARTISTS: [&str; 3] = ["unknown artist", "various artists", "various"];

impl Matcher {
    /// The service addresses (settings `musicbrainz_base_url`, `coverart_base_url`,
    /// `wikidata_base_url`, `wikipedia_base_url`, `commons_base_url`, for tests).
    async fn music_sources(&self) -> MusicSources {
        let repo = SettingsRepo::new(self.db.clone());
        let mut sources = MusicSources::default();
        for (key, slot) in [
            ("musicbrainz_base_url", &mut sources.musicbrainz),
            ("coverart_base_url", &mut sources.cover_art),
            ("wikidata_base_url", &mut sources.wikidata),
            ("wikipedia_base_url", &mut sources.wikipedia),
            ("commons_base_url", &mut sources.commons),
        ] {
            if let Some(url) = repo.get(key).await.ok().flatten().filter(|u| !u.trim().is_empty()) {
                *slot = url.trim().to_owned();
            }
        }
        sources
    }

    /// Wikipedia languages to try: the metadata language's, then English.
    async fn wiki_languages(&self) -> Vec<String> {
        let language = SettingsRepo::new(self.db.clone())
            .get(mbl_core::actor::METADATA_LANGUAGE_KEY)
            .await
            .ok()
            .flatten()
            .and_then(|l| mbl_core::actor::valid_language(&l))
            .unwrap_or_else(|| "en".into());
        let primary = language.split(['-', '_']).next().unwrap_or("en").to_lowercase();
        let mut out = vec![primary];
        if out[0] != "en" {
            out.push("en".into());
        }
        out
    }

    /// Match an artist and its albums. A failure for one album is logged and the others go on.
    pub(crate) async fn match_artist(&self, t: &MatchTarget, mode: NfoMode) -> Result<()> {
        if mode == NfoMode::Only {
            return self.mark_checked(t.id).await;
        }
        let client = MusicBrainz::new(self.music_sources().await)?;
        let stored = music_info::musicbrainz_id(&self.db, t.id).await?;
        let placeholder = PLACEHOLDER_ARTISTS.contains(&t.title.trim().to_lowercase().as_str());
        let id = match stored {
            Some(id) => Some(id),
            None if placeholder => None,
            None => client.find_artist(&t.title).await?,
        };
        let artist = match &id {
            Some(id) => client.artist(id).await?,
            None => None,
        };
        if let Some(artist) = &artist {
            self.store_artist(&client, t, artist).await?;
        } else {
            tracing::debug!(item_id = %t.id, artist = %t.title, "no MusicBrainz artist");
            self.mark_checked(t.id).await?;
        }
        for album in metadata::children(&self.db, t.id).await? {
            if album.kind != MediaKind::Album {
                continue;
            }
            if let Err(error) = self.match_album(&client, artist.as_ref(), &album).await {
                tracing::warn!(item_id = %album.id, %error, "album lookup failed");
            }
        }
        Ok(())
    }

    async fn store_artist(
        &self,
        client: &MusicBrainz,
        t: &MatchTarget,
        a: &MbArtist,
    ) -> Result<()> {
        let languages = self.wiki_languages().await;
        let langs: Vec<&str> = languages.iter().map(String::as_str).collect();
        let (mut picture, mut article) = (None, None);
        if let Some(entity) = &a.wikidata {
            match client.wikidata(entity, &langs).await {
                Ok((p, art)) => (picture, article) = (p, art),
                Err(error) => tracing::debug!(%error, "Wikidata lookup failed"),
            }
        }
        if article.is_none() {
            article = a.wikipedia.as_deref().and_then(wikipedia_article);
        }
        let bio = match &article {
            Some((lang, title)) => match client.wikipedia_summary(lang, title).await {
                Ok(bio) => bio,
                Err(error) => {
                    tracing::debug!(%error, "Wikipedia summary failed");
                    None
                }
            },
            None => None,
        };
        let locked = |field: &str| metadata::is_locked(&t.locked_fields, field);
        let update = MetadataUpdate {
            summary: bio.as_ref().map(|b| b.text.clone()),
            ..MetadataUpdate::default()
        }
        .without_locked(&t.locked_fields);
        let genres_missing = !music_info::has_genres(&self.db, t.id).await?;
        let picture_missing = !music_info::has_artwork(&self.db, t.id, "poster").await?;

        let mut tx = self.db.write.begin().await?;
        metadata::apply(&mut tx, t.id, &update, now_ms()).await?;
        if genres_missing && !locked("genres") && !a.genres.is_empty() {
            metadata::replace_tags(&mut tx, t.id, "genre", &title_case_all(&a.genres)).await?;
        }
        if let Some(url) = picture.filter(|_| picture_missing && !locked("poster")) {
            metadata::replace_artwork_urls(&mut tx, t.id, "poster", &[url]).await?;
        }
        let info = MusicInfo {
            kind: a.kind.clone(),
            country: a.country.clone(),
            begin_date: a.begin.clone(),
            end_date: a.end.clone(),
            bio_url: bio.as_ref().filter(|_| update.summary.is_some()).map(|b| b.url.clone()),
            musicbrainz_id: Some(a.id.clone()),
            ..MusicInfo::default()
        };
        music_info::save(&mut tx, t.id, &info, now_ms()).await?;
        tx.commit().await?;
        self.events.publish(Event::ItemUpdated { item_id: t.id });
        Ok(())
    }

    async fn match_album(
        &self,
        client: &MusicBrainz,
        artist: Option<&MbArtist>,
        t: &MatchTarget,
    ) -> Result<()> {
        let found = match music_info::musicbrainz_id(&self.db, t.id).await? {
            Some(id) => client.album(&id).await?,
            None => match artist {
                Some(artist) => client.find_album(&artist.id, &t.title, t.year).await?,
                None => None,
            },
        };
        let Some(album) = found else {
            tracing::debug!(item_id = %t.id, album = %t.title, "no MusicBrainz release group");
            return self.mark_checked(t.id).await;
        };
        let locked = |field: &str| metadata::is_locked(&t.locked_fields, field);
        let genres_missing = !music_info::has_genres(&self.db, t.id).await?;
        let cover_missing = !music_info::has_artwork(&self.db, t.id, "poster").await?;
        let genres = if genres_missing && !locked("genres") {
            client.album_genres(&album.id).await?
        } else {
            Vec::new()
        };
        let label = if locked("studio") {
            None
        } else {
            client.album_label(&album.id, artist.and_then(|a| a.country.as_deref())).await?
        };
        let cover = if cover_missing && !locked("poster") {
            client.front_cover(&album.id).await.unwrap_or_else(|error| {
                tracing::debug!(%error, "Cover Art Archive lookup failed");
                None
            })
        } else {
            None
        };
        let update = MetadataUpdate {
            // The tags' year wins (it may be the edition the files are from).
            year: t
                .year
                .is_none()
                .then(|| release_year(album.first_release_date.as_deref()))
                .flatten(),
            originally_available_at: album.first_release_date.clone(),
            studio: label,
            ..MetadataUpdate::default()
        }
        .without_locked(&t.locked_fields);

        let mut tx = self.db.write.begin().await?;
        metadata::apply(&mut tx, t.id, &update, now_ms()).await?;
        if !genres.is_empty() {
            metadata::replace_tags(&mut tx, t.id, "genre", &title_case_all(&genres)).await?;
        }
        if let Some(url) = cover {
            metadata::replace_artwork_urls(&mut tx, t.id, "poster", &[url]).await?;
        }
        let info = MusicInfo {
            kind: album.primary_type.clone(),
            secondary_types: (!album.secondary_types.is_empty())
                .then(|| album.secondary_types.join(", ")),
            musicbrainz_id: Some(album.id.clone()),
            ..MusicInfo::default()
        };
        music_info::save(&mut tx, t.id, &info, now_ms()).await?;
        tx.commit().await?;
        self.events.publish(Event::ItemUpdated { item_id: t.id });
        Ok(())
    }

    /// Records that the item was looked at, so the catch-up after scans does not ask again.
    async fn mark_checked(&self, id: ItemId) -> Result<()> {
        let mut conn = self.db.write.acquire().await?;
        metadata::apply(&mut conn, id, &MetadataUpdate::default(), now_ms()).await
    }
}

/// `("en", "ABBA")` from `https://en.wikipedia.org/wiki/ABBA`.
fn wikipedia_article(url: &str) -> Option<(String, String)> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let lang = parsed.host_str()?.strip_suffix(".wikipedia.org")?.to_owned();
    let title = parsed.path().strip_prefix("/wiki/")?;
    let title = percent_decode(title).replace('_', " ");
    (!lang.is_empty() && !title.is_empty()).then_some((lang, title))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(b) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// MusicBrainz genres are lowercase ("synth-pop"); shown like the files' ("Synth-Pop").
fn title_case_all(genres: &[String]) -> Vec<String> {
    genres.iter().map(|g| title_case(g)).collect()
}

fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for c in s.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        start = matches!(c, ' ' | '-' | '/');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wikipedia_links_and_genres() {
        assert_eq!(
            wikipedia_article("https://sv.wikipedia.org/wiki/Bj%C3%B6rk_Gu%C3%B0mundsd%C3%B3ttir"),
            Some(("sv".into(), "Björk Guðmundsdóttir".into()))
        );
        assert_eq!(wikipedia_article("https://example.org/wiki/X"), None);
        assert_eq!(title_case("synth-pop"), "Synth-Pop");
        assert_eq!(title_case("hip hop"), "Hip Hop");
    }
}
