//! Public web discovery metadata. A search hit is not a verified playback source.
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnlineAvailability {
    Unchecked,
    ExternalPage,
    ExternalPlayer,
    MediaDetected,
    Restricted,
    Unavailable,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineEpisode {
    pub title: String,
    pub url: String,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSource {
    pub id: String,
    pub url: String,
    pub title: String,
    pub summary: Option<String>,
    pub kind: String,
    pub series_title: Option<String>,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub episodes: Vec<OnlineEpisode>,
    pub availability: OnlineAvailability,
    pub checked_at: Option<i64>,
    pub media_url: Option<String>,
    pub has_video: Option<bool>,
    pub detail: String,
    /// How long the video is, when the search said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Who published it: a YouTube channel or the like.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// When it was published (UTC, milliseconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<i64>,
    /// A picture on this server, `/api/v1/online/thumbnails/{key}`: apps never ask the site.
    /// It can answer 404 later; show none then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    /// `POST /api/v1/online/playback` is expected to work at once, without a check first.
    /// Others may still play: check them, or try and show the error.
    #[serde(default)]
    pub can_play: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSearchResponse {
    pub query: String,
    pub provider: String,
    pub results: Vec<OnlineSource>,
    pub indexed: Vec<OnlineSource>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlinePlayback {
    pub id: String,
    pub stream_url: String,
    pub hls: bool,
    pub position: f64,
    pub expires_at: i64,
    /// Lets a player that cannot send a sign-in, such as a Chromecast, read this playback's
    /// stream and subtitles: add `?token=` with it to their addresses. It opens nothing else and
    /// ends with the playback. Never give such a player the account's own token.
    pub cast_token: String,
    /// The picture's height, when it is known. With a Cast profile in the request it can still be
    /// more than the receiver takes: then the video had nothing smaller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Subtitles the site offers (from a plugin), as WebVTT served by MBL.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<OnlineSubtitleTrack>,
    /// The song, when the page is a video MBL can sing along with (a YouTube video): lyrics,
    /// karaoke notes and timing are read with its key under `/api/v1/online/songs/{key}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song: Option<OnlineSong>,
    /// Parts of a music video that are not music (a scene, speech), for the player to skip.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<crate::plugin_api::SkipSegment>,
}

/// A song played from a site rather than the library, for lyrics and karaoke (plan K7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSong {
    /// `youtube:<video id>`.
    pub key: String,
    /// The song's title: the extractor's track name, or the video title without the artist
    /// and additions such as "(Official Video)".
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// The video's length (often longer than the record's).
    pub duration_ms: Option<u64>,
    /// A karaoke version: the video of the same song whose lyrics and notes it borrows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_of: Option<String>,
}

/// A subtitle track for an online playback session.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSubtitleTrack {
    /// ISO 639-1 code (or whatever the site said).
    pub language: String,
    /// `/api/v1/online/playback/{id}/subtitles/{n}.vtt`.
    pub url: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineProgress {
    pub position: f64,
    pub duration: f64,
    #[serde(default)]
    pub ended: bool,
    #[serde(default)]
    pub heartbeat_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineHistoryEntry {
    pub source: OnlineSource,
    pub position: f64,
    pub duration: f64,
    pub updated_at: i64,
}

/// A video someone saved in WebTV.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSavedVideo {
    pub source: OnlineSource,
    pub saved_at: i64,
}

/// Something someone searched for in WebTV.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineRecentSearch {
    pub query: String,
    pub searched_at: i64,
}

/// A show to pick when searching by series (from TMDB).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSeriesHit {
    pub tmdb_id: i64,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster: Option<String>,
    pub origin_country: Vec<String>,
}

/// One season of a show with the sources found per episode.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSeason {
    pub tmdb_id: i64,
    pub title: String,
    pub original_title: Option<String>,
    pub season: u32,
    /// Season numbers the show has (without specials).
    pub seasons: Vec<u32>,
    pub poster: Option<String>,
    pub episodes: Vec<OnlineSeasonEpisode>,
    /// What each source provider did, for the "why nothing was found" view.
    pub providers: Vec<OnlineProviderReport>,
    /// Streaming services that carry the show in the viewer's region (TMDB/JustWatch), shown
    /// as "Available on". Most need a subscription and DRM, so MBL only links to them.
    #[serde(default)]
    pub watch_on: Vec<OnlineWatchProvider>,
    /// The region `watch_on` is for (ISO 3166-1 alpha-2).
    #[serde(default)]
    pub watch_region: Option<String>,
    /// TMDB's page with links to each service, for `watch_on`.
    #[serde(default)]
    pub watch_link: Option<String>,
    pub checked_at: i64,
}

/// A streaming service that carries a show.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OnlineWatchProvider {
    pub name: String,
    pub logo: Option<String>,
    /// `free`, `ads`, `flatrate` (subscription), `rent` or `buy`.
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSeasonEpisode {
    pub number: u32,
    pub title: Option<String>,
    pub air_date: Option<String>,
    pub still: Option<String>,
    /// Found sources, best first. Empty when no provider found this episode.
    pub sources: Vec<OnlineEpisodeSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OnlineEpisodeSource {
    /// Plugin id, or `mbl.generic-web` for MBL's own page reader.
    pub provider: String,
    pub provider_name: String,
    /// The episode's page.
    pub url: String,
    /// A media address the provider gave directly; verified when played.
    pub stream_url: Option<String>,
    /// Set when the site needs sign-in, payment, DRM or a region: shown as a link only.
    pub restriction: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OnlineProviderReport {
    pub id: String,
    pub name: String,
    pub pages: u32,
    pub episodes: u32,
    pub error: Option<String>,
}

/// Play one episode source.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlayOnlineEpisode {
    pub provider: String,
    pub url: String,
    #[serde(default)]
    pub stream_url: Option<String>,
    /// The show and episode being played, so it can be continued from Home.
    #[serde(default)]
    pub series: Option<OnlineSeriesProgress>,
    /// The song the viewer chose in the karaoke search, for a video of it.
    #[serde(default)]
    pub song: Option<ChosenSong>,
    /// The Cast profile of the receiver that will show it, by the same names as for the
    /// library's videos: MBL then picks a stream it takes. Nothing is re-encoded.
    #[serde(default)]
    pub profile: Option<String>,
}

/// The song a viewer chose before a video of it started: its lyrics are looked up by this name
/// instead of the video's title. Used only for a video that is plausibly that song.
#[derive(Debug, Clone, Default, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChosenSong {
    pub artist: String,
    pub title: String,
    /// USDB's song id, when it was chosen from USDB.
    #[serde(default)]
    pub usdb_id: Option<i64>,
}

/// A show and the episode last played in WebTV "By series".
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSeriesProgress {
    pub tmdb_id: i64,
    pub title: String,
    #[serde(default)]
    pub poster: Option<String>,
    pub season: u32,
    pub episode: u32,
}

/// A show watched online, for the "Online series" row on Home.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OnlineRecentSeries {
    pub tmdb_id: i64,
    pub title: String,
    pub poster: Option<String>,
    pub season: u32,
    pub episode: u32,
    pub updated_at: i64,
}
