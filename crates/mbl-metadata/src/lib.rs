//! Metadata agents (local NFO, TMDB, ...) and matching.
//!
//! The agent chain for movies and shows is Local → TMDB: values from local NFO files win, TMDB
//! fills the rest. Locked fields are never overwritten.

pub mod anilist;
pub mod episode_order;
mod matcher;
pub mod mdblist;
mod music;
pub mod musicbrainz;
mod nfo;
pub mod opensubtitles;
mod tmdb;
pub mod tvmaze;
mod worker;

use mbl_db::repo::metadata::PersonCredit;

pub use matcher::{normalize_title, score};
pub use musicbrainz::{Biography, MbAlbum, MbArtist, MusicBrainz, MusicSources};
pub use nfo::{
    LocalArtwork, find_episode_thumbs, find_local_artwork, find_season_posters, parse_episode_nfo,
    parse_nfo, parse_nfo_for, trailer_link,
};
pub use opensubtitles::{
    DownloadedSubtitle, OpenSubtitlesClient, SubtitleCandidate, SubtitleQuery,
};
pub use tmdb::{
    TmdbClient, TmdbCollectionPart, TmdbConfig, TmdbEpisode, TmdbEpisodeGroup, TmdbGroupSeason,
    TmdbSeason, TmdbSeasonSummary, TmdbShowOverview, TmdbTvHit, TmdbWatchProvider,
    TmdbWatchProviders,
};
pub use worker::{CERTIFICATION_COUNTRY_KEY, MatchHandler, Matcher, RefreshHandler, valid_country};

/// Everything an agent knows about one item. Fields left `None`/empty are filled by later agents.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MetadataBundle {
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub summary: Option<String>,
    pub tagline: Option<String>,
    pub year: Option<i32>,
    pub release_date: Option<String>,
    pub rating: Option<f64>,
    /// Age rating label (`PG-13`, `TV-MA`, `15`, ...), already cleaned.
    pub content_rating: Option<String>,
    pub studio: Option<String>,
    pub genres: Vec<String>,
    pub people: Vec<Credit>,
    pub posters: Vec<String>,
    pub backdrops: Vec<String>,
    pub logos: Vec<String>,
    pub banners: Vec<String>,
    pub landscapes: Vec<String>,
    pub tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    /// Free tags (NFO `<tag>`).
    pub tags: Vec<String>,
    /// Every studio or network; `studio` is the first.
    pub studios: Vec<String>,
    pub countries: Vec<String>,
    /// The collection the title belongs to (NFO `<set>`, TMDB `belongs_to_collection`).
    pub collection: Option<CollectionRef>,
    /// A trailer page (YouTube/Vimeo) or file.
    pub trailer: Option<String>,
    /// Ratings from named sources (NFO `<ratings>`, later MDBList).
    pub ratings: Vec<SourceRating>,
    /// TMDB keywords.
    pub keywords: Vec<String>,
    /// `Ended`, `Returning Series`, `Released`, ...
    pub status: Option<String>,
    /// ISO 639-1, e.g. `ko`.
    pub original_language: Option<String>,
    /// Fields this agent asks to lock (an NFO with `<lockdata>true</lockdata>`).
    pub lock: Vec<String>,
    /// AniList's id (NFO `<uniqueid type="anilist">`).
    pub anilist_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionRef {
    pub name: String,
    pub overview: Option<String>,
    pub tmdb_id: Option<i64>,
}

/// One source's rating: `source` is `imdb`, `tmdb`, `trakt`, `letterboxd`, `rt_critics`,
/// `rt_audience`, `metacritic`, `metacritic_user` or `nfo:<name>`.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceRating {
    pub source: String,
    pub value: f64,
    pub max: f64,
    pub votes: Option<i64>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credit {
    pub name: String,
    pub tmdb_id: Option<i64>,
    pub thumb_url: Option<String>,
    /// `actor`, `director` or `writer`.
    pub role: String,
    pub character: Option<String>,
}

impl From<&Credit> for PersonCredit {
    fn from(c: &Credit) -> Self {
        PersonCredit {
            name: c.name.clone(),
            tmdb_id: c.tmdb_id,
            thumb_url: c.thumb_url.clone(),
            role: c.role.clone(),
            character: c.character.clone(),
        }
    }
}

impl MetadataBundle {
    /// Keep our values, fill gaps from `other` (agent-chain merge).
    pub fn or(self, other: MetadataBundle) -> MetadataBundle {
        fn pick<T>(a: Vec<T>, b: Vec<T>) -> Vec<T> {
            if a.is_empty() { b } else { a }
        }
        MetadataBundle {
            title: self.title.or(other.title),
            original_title: self.original_title.or(other.original_title),
            summary: self.summary.or(other.summary),
            tagline: self.tagline.or(other.tagline),
            year: self.year.or(other.year),
            release_date: self.release_date.or(other.release_date),
            rating: self.rating.or(other.rating),
            content_rating: self.content_rating.or(other.content_rating),
            studio: self.studio.or(other.studio),
            genres: pick(self.genres, other.genres),
            people: pick(self.people, other.people),
            posters: [self.posters, other.posters].concat(),
            backdrops: [self.backdrops, other.backdrops].concat(),
            logos: [self.logos, other.logos].concat(),
            banners: [self.banners, other.banners].concat(),
            landscapes: [self.landscapes, other.landscapes].concat(),
            tmdb_id: self.tmdb_id.or(other.tmdb_id),
            tvdb_id: self.tvdb_id.or(other.tvdb_id),
            imdb_id: self.imdb_id.or(other.imdb_id),
            tags: pick(self.tags, other.tags),
            studios: pick(self.studios, other.studios),
            countries: pick(self.countries, other.countries),
            collection: self.collection.or(other.collection),
            trailer: self.trailer.or(other.trailer),
            ratings: {
                let mut all = self.ratings;
                for r in other.ratings {
                    if !all.iter().any(|a| a.source == r.source) {
                        all.push(r);
                    }
                }
                all
            },
            keywords: pick(self.keywords, other.keywords),
            status: self.status.or(other.status),
            original_language: self.original_language.or(other.original_language),
            lock: self.lock,
            anilist_id: self.anilist_id.or(other.anilist_id),
        }
    }

    /// The metadata fields this bundle sets (names as in `locked_fields`).
    pub fn set_fields(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut add = |set: bool, name: &str| {
            if set {
                out.push(name.to_string());
            }
        };
        add(self.title.is_some(), "title");
        add(self.original_title.is_some(), "original_title");
        add(self.summary.is_some(), "summary");
        add(self.tagline.is_some(), "tagline");
        add(self.year.is_some(), "year");
        add(self.release_date.is_some(), "originally_available_at");
        add(self.content_rating.is_some(), "content_rating");
        add(self.studio.is_some(), "studio");
        add(self.rating.is_some(), "rating");
        add(!self.genres.is_empty(), "genres");
        add(!self.tags.is_empty(), "tags");
        out
    }
}

/// A search hit from an online agent.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub tmdb_id: i64,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
}
