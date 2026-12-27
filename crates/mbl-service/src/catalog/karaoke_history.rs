//! Karaoke history and top lists (karaoke K7 Y6d). A room's host finishing a song saves it with
//! everyone who was in the room (`streaming::karaoke`). An account reads the songs of the rooms
//! it was in. Top lists, over a week, a month or all time: the best singers by their average
//! score, the most sung songs and the account's own best per song. A song in a top list is
//! shown only when the caller may sing it (a track they may open, a video when WebTV is open
//! to them). Guests count under the name they gave.

use mbl_core::{Actor, Result};
use mbl_db::Db;
use mbl_db::repo::karaoke_history as repo;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::karaoke::{KaraokeLevel, KaraokeTeam, MAX_TEAMS, team_ranking};
use crate::karaoke_lists::{KaraokeListService, KaraokeSongRef};

/// Songs one history page holds at most.
pub const HISTORY_PAGE: i64 = 50;
/// Rows in each top list.
pub const TOP_ROWS: usize = 20;
const DAY_MS: i64 = 24 * 3600 * 1000;

/// Someone who was in the room when the song ended. A score of 0: they did not sing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeHistorySinger {
    pub name: String,
    pub score: i64,
    /// The caller.
    pub mine: bool,
    /// The team they sang for (0–3); absent without teams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u8>,
    /// How strict their points were; absent on normal.
    #[serde(default, skip_serializing_if = "KaraokeLevel::is_normal")]
    pub level: KaraokeLevel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeHistorySong {
    pub id: i64,
    /// The room's code. With `roomStartedAtMs` it tells one evening's room from a later one
    /// with the same code.
    pub room: String,
    pub room_started_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub title: String,
    pub sung_at_ms: i64,
    /// The best score first.
    pub singers: Vec<KaraokeHistorySinger>,
    /// The teams that sang, the best first; absent without teams.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teams: Vec<KaraokeTeam>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeHistory {
    pub songs: Vec<KaraokeHistorySong>,
    /// Pass as `before` for the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct KaraokeHistoryQuery {
    /// A song id from `next`: the songs sung before it.
    #[serde(default)]
    pub before: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum KaraokeTopPeriod {
    Week,
    #[default]
    Month,
    All,
}

#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct KaraokeTopQuery {
    /// `week`, `month` (the default) or `all`.
    #[serde(default)]
    pub period: KaraokeTopPeriod,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeTopSinger {
    pub name: String,
    pub mine: bool,
    /// Songs they scored on.
    pub songs: i64,
    pub best: i64,
    pub average: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeTopSong {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub title: String,
    /// Times it was sung (in `mine`: times the caller scored on it).
    pub times: i64,
    pub best: i64,
    pub last_sung_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeTop {
    pub period: KaraokeTopPeriod,
    /// The best average score first.
    pub singers: Vec<KaraokeTopSinger>,
    /// The most sung first.
    pub songs: Vec<KaraokeTopSong>,
    /// The caller's own best score per song, the best first.
    pub mine: Vec<KaraokeTopSong>,
}

#[derive(Clone)]
pub struct KaraokeHistoryService {
    db: Db,
    lists: KaraokeListService,
}

impl std::fmt::Debug for KaraokeHistoryService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KaraokeHistoryService").finish_non_exhaustive()
    }
}

fn team(saved: Option<i64>) -> Option<u8> {
    saved.and_then(|t| u8::try_from(t).ok()).filter(|t| *t < MAX_TEAMS)
}

fn video_url(key: Option<&str>) -> Option<String> {
    key.and_then(crate::online::songs::video_id)
        .map(|v| format!("https://www.youtube.com/watch?v={v}"))
}

impl KaraokeHistoryService {
    pub fn new(db: Db, lists: KaraokeListService) -> Self {
        Self { db, lists }
    }

    /// The songs sung in rooms the caller was in, the latest first.
    pub async fn history(
        &self,
        actor: &Actor,
        query: KaraokeHistoryQuery,
    ) -> Result<KaraokeHistory> {
        let rows = repo::history(&self.db, actor.user_id, query.before, HISTORY_PAGE + 1).await?;
        let more = rows.len() as i64 > HISTORY_PAGE;
        let songs: Vec<KaraokeHistorySong> = rows
            .into_iter()
            .take(HISTORY_PAGE as usize)
            .map(|r| KaraokeHistorySong {
                id: r.id,
                room: r.room,
                room_started_at_ms: r.room_started_at,
                item_id: r.item_id.map(|i| i.0),
                url: video_url(r.song_key.as_deref()),
                song_key: r.song_key,
                title: r.title,
                sung_at_ms: r.sung_at,
                teams: team_ranking(
                    r.members.iter().map(|m| (team(m.team), u32::try_from(m.score).unwrap_or(0))),
                ),
                singers: r
                    .members
                    .into_iter()
                    .map(|m| KaraokeHistorySinger {
                        mine: m.user_id == Some(actor.user_id),
                        name: m.name,
                        score: m.score,
                        team: team(m.team),
                        level: KaraokeLevel::from_name(&m.level),
                    })
                    .collect(),
            })
            .collect();
        let next = if more { songs.last().map(|s| s.id) } else { None };
        Ok(KaraokeHistory { songs, next })
    }

    /// The songs among `rows` the caller may sing, at most [`TOP_ROWS`].
    async fn visible(&self, actor: &Actor, rows: Vec<repo::SongRow>) -> Vec<KaraokeTopSong> {
        let mut out = Vec::with_capacity(TOP_ROWS);
        for r in rows {
            if out.len() >= TOP_ROWS {
                break;
            }
            let song = KaraokeSongRef {
                item_id: r.item_id.map(|i| i.0),
                song_key: r.song_key,
                ..Default::default()
            };
            let Ok(checked) = self.lists.check_song(actor, &song).await else {
                continue;
            };
            out.push(KaraokeTopSong {
                item_id: song.item_id,
                url: video_url(song.song_key.as_deref()),
                song_key: song.song_key,
                title: match checked.artist {
                    Some(artist) if !artist.is_empty() => format!("{artist} – {}", checked.title),
                    _ => r.title,
                },
                times: r.times,
                best: r.best,
                last_sung_at_ms: r.last_sung_at,
            });
        }
        out
    }

    pub async fn top(&self, actor: &Actor, query: KaraokeTopQuery) -> Result<KaraokeTop> {
        let now = mbl_core::time::now_ms();
        let since = match query.period {
            KaraokeTopPeriod::Week => now - 7 * DAY_MS,
            KaraokeTopPeriod::Month => now - 30 * DAY_MS,
            KaraokeTopPeriod::All => 0,
        };
        // Songs the caller may not sing are left out, so ask for more than are shown.
        let wanted = (TOP_ROWS * 3) as i64;
        let singers = repo::top_singers(&self.db, since, TOP_ROWS as i64)
            .await?
            .into_iter()
            .map(|s| KaraokeTopSinger {
                mine: s.user_id == Some(actor.user_id),
                name: s.name,
                songs: s.songs,
                best: s.best,
                average: if s.songs > 0 { s.total / s.songs } else { 0 },
            })
            .collect();
        let songs = self.visible(actor, repo::top_songs(&self.db, since, wanted).await?).await;
        let mine =
            self.visible(actor, repo::my_best(&self.db, actor.user_id, since, wanted).await?).await;
        Ok(KaraokeTop { period: query.period, singers, songs, mine })
    }
}
