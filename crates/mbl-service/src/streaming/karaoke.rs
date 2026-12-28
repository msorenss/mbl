//! Karaoke rooms: the device that plays the song (a TV, a laptop) opens a room, and phones,
//! tablets, laptops and headsets join it with a short code. Every member follows the song's
//! clock to show the lyrics and pitch bars; singers score themselves on their own device and
//! send only their points, so the room shows a live leaderboard.
//!
//! Rooms live in memory. The host sends the song's position now and then; the server stamps
//! it with its own time, so members can work out the position from their clock offset (they
//! ping the server for it). Each member gets a colour; singers can queue for a turn; when the
//! host says a song finished, the ranking goes to every device and the scores are kept as the
//! song's high scores (the only thing stored). The host may let guests without an account in:
//! a guest's token works only in that room.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mbl_core::{Actor, Error, ItemId, Result, UserId, time::now_ms};
use mbl_db::Db;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use utoipa::ToSchema;

use crate::karaoke_key::MAX_KEY;
use crate::syncplay::TitleCheck;

pub const MAX_ROOMS: usize = 32;
pub const MAX_MEMBERS: usize = 20;
/// The largest signalling message passed on (an audio-only SDP is 1–3 KiB).
pub const MAX_SIGNAL_BYTES: usize = 12 * 1024;
/// The highest score a song can give (as in UltraStar).
pub const MAX_SCORE: u32 = 10_000;
/// Songs a room's queue holds at most (karaoke K7 Y6c).
pub const MAX_QUEUED_SONGS: usize = 100;
/// Teams a room can have at most.
pub const MAX_TEAMS: u8 = 4;
/// Members get one of this many colours (the web app has a palette of the same size).
pub const COLOURS: u8 = 8;
/// Codes avoid letters and digits that look alike (0/O, 1/I/L).
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 5;
/// A member whose socket has been gone this long leaves the room.
const GONE_AFTER_MS: i64 = 120_000;
/// A room nobody has touched for this long ends.
const IDLE_ROOM_MS: i64 = 6 * 3600 * 1000;

/// Looks up a song played from a site (`youtube:<id>`) for someone and returns its name, or an
/// error when they may not see it (karaoke K7).
pub type SongCheck = Arc<
    dyn Fn(Actor, String) -> Pin<Box<dyn Future<Output = Result<String>> + Send>> + Send + Sync,
>;

/// The song's position as the host last reported it, stamped with server time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeClock {
    /// The library track; 0 when the song is a video from a site (`songKey`).
    pub item_id: ItemId,
    /// A song played from a site, e.g. `youtube:dQw4w9WgXcQ` (karaoke K7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    pub position_ms: i64,
    pub playing: bool,
    /// Server time (ms since 1970) when `position_ms` was true.
    pub at_ms: i64,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's `skip_serializing_if` gives a reference
fn is_own_key(key: &i8) -> bool {
    *key == 0
}

/// How far from the right note still gives points, chosen by each singer. The device that
/// scores holds the limits. Easy counts in the ranking and the history, but is no high score.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum KaraokeLevel {
    Easy,
    #[default]
    Normal,
    Hard,
}

impl KaraokeLevel {
    /// The name it is saved under.
    pub fn name(self) -> &'static str {
        match self {
            Self::Easy => "easy",
            Self::Normal => "normal",
            Self::Hard => "hard",
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name {
            "easy" => Self::Easy,
            "hard" => Self::Hard,
            _ => Self::Normal,
        }
    }

    #[allow(clippy::trivially_copy_pass_by_ref)] // serde's `skip_serializing_if` gives a reference
    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeMember {
    pub id: String,
    pub name: String,
    pub is_host: bool,
    pub connected: bool,
    pub singing: bool,
    /// Which part of a duet (0 or 1).
    pub voice: u8,
    /// Points for the current song (0–10 000).
    pub score: u32,
    /// The member's colour, 0–7 (an index into the apps' palette).
    pub colour: u8,
    /// Joined without an account.
    pub guest: bool,
    /// The member's team (0–3); absent without one, or when the room has no teams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u8>,
    /// How strict the points are; absent on normal.
    #[serde(default, skip_serializing_if = "KaraokeLevel::is_normal")]
    pub level: KaraokeLevel,
    /// The member's app takes the room's `key` off the pitch it measures; absent when it does
    /// not, and then a changed key gives it the wrong points.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follows_key: bool,
}

/// A team in a room. It scores the average of its singers, so a larger team does not win by
/// its size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeTeam {
    /// 0–3.
    pub id: u8,
    /// 0–10 000.
    pub score: u32,
    /// Members of the team who have points in this song: those the average is of.
    pub singers: u32,
}

/// Each of `teams` with its score, from everyone's team and points.
fn team_scores(
    teams: impl IntoIterator<Item = u8>,
    members: &[(Option<u8>, u32)],
) -> Vec<KaraokeTeam> {
    teams
        .into_iter()
        .map(|id| {
            let scores = members.iter().filter(|(t, s)| *t == Some(id) && *s > 0).map(|(_, s)| *s);
            let (sum, singers) = scores.fold((0u32, 0u32), |(sum, n), s| (sum + s, n + 1));
            let score = (sum + singers / 2).checked_div(singers).unwrap_or(0);
            KaraokeTeam { id, score, singers }
        })
        .collect()
}

/// The teams that sang, the best first; empty when nobody sang for a team.
pub fn team_ranking(members: impl IntoIterator<Item = (Option<u8>, u32)>) -> Vec<KaraokeTeam> {
    let members: Vec<_> = members.into_iter().collect();
    let mut teams = team_scores(0..MAX_TEAMS, &members);
    teams.retain(|t| t.singers > 0);
    teams.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    teams
}

/// A singer's place when a song finished.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeRanked {
    pub member_id: String,
    pub name: String,
    pub colour: u8,
    pub score: u32,
    /// How strict the points are; absent on normal.
    #[serde(default, skip_serializing_if = "KaraokeLevel::is_normal")]
    pub level: KaraokeLevel,
}

/// The ranking of a finished song, shown as the winner screen.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeResult {
    /// Counts up per room, so devices show each result once.
    pub id: u32,
    pub item_id: ItemId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    pub title: String,
    /// Highest score first; only members who scored.
    pub ranking: Vec<KaraokeRanked>,
    /// The winner beat the song's best saved score (or it had none).
    pub new_record: bool,
    /// The teams that sang, the best first; absent without teams.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teams: Vec<KaraokeTeam>,
}

/// A saved score for a song.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeHighScore {
    pub name: String,
    pub score: u32,
    /// When it was sung (ms since 1970).
    pub sung_at: i64,
    /// Sung by the asking account.
    pub mine: bool,
    /// How strict the points are; absent on normal.
    #[serde(default, skip_serializing_if = "KaraokeLevel::is_normal")]
    pub level: KaraokeLevel,
}

/// A song waiting for its turn in a room (karaoke K7 Y6c): a library track (`itemId`) or a
/// video from a site (`songKey`, with `itemId` 0), added by a member with an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeQueuedSong {
    /// Counts up per room.
    pub id: u32,
    pub item_id: ItemId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    /// The member who added it.
    pub added_by: String,
    pub added_by_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeRoom {
    pub code: String,
    pub title: String,
    pub clock: KaraokeClock,
    pub members: Vec<KaraokeMember>,
    /// Member ids waiting for a turn, the next singer first.
    pub queue: Vec<String>,
    /// Songs waiting for their turn, the next first (karaoke K7 Y6c). The host plays the next
    /// one; it leaves the queue when the host's clock reaches it.
    #[serde(default)]
    pub songs: Vec<KaraokeQueuedSong>,
    /// Guests without an account may join with the code.
    pub guests: bool,
    /// The last finished song's ranking.
    pub result: Option<KaraokeResult>,
    /// How many teams this server lets a room have; absent on servers without teams.
    #[serde(default)]
    pub max_teams: u8,
    /// This server keeps each singer's `level`; absent on servers without levels.
    #[serde(default)]
    pub has_levels: bool,
    /// How far this server lets the host change the key, up or down; absent on servers that do
    /// not know keys.
    #[serde(default)]
    pub max_key: i8,
    /// Semitones the song is played above (or below) its own key: singers' apps take it off the
    /// pitch they measure. Absent in the song's own key.
    #[serde(default, skip_serializing_if = "is_own_key")]
    pub key: i8,
    /// The room's teams with their points in this song, in order; absent without teams.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teams: Vec<KaraokeTeam>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeMembership {
    pub member_id: String,
    pub room: KaraokeRoom,
}

/// A guest's place in a room. The token goes in the `X-Mbl-Karaoke-Guest` header (or as
/// `guest.<token>` in the socket's `Sec-WebSocket-Protocol`) and works only in this room.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeGuestMembership {
    pub member_id: String,
    pub token: String,
    pub room: KaraokeRoom,
}

/// Who is calling: a signed-in account or a room guest (by token).
#[derive(Debug, Clone)]
pub enum Caller {
    User(Actor),
    Guest(String),
}

/// What a member's device sends.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum KaraokeClientMessage {
    /// For the clock offset: answered with `pong`.
    #[serde(rename_all = "camelCase")]
    Ping { t: f64 },
    /// The host's song position (others are ignored). A new `itemId` (or `songKey`, for a
    /// video from a site, with `itemId` 0) starts a new song and sets every score back to 0.
    #[serde(rename_all = "camelCase")]
    Clock {
        item_id: ItemId,
        #[serde(default)]
        song_key: Option<String>,
        position_ms: i64,
        playing: bool,
    },
    /// The member starts or stops singing, with a name and a part, and the level when it is
    /// not normal. Another level starts the member's points over.
    #[serde(rename_all = "camelCase")]
    Singer {
        name: String,
        singing: bool,
        voice: u8,
        #[serde(default, skip_serializing_if = "KaraokeLevel::is_normal")]
        level: KaraokeLevel,
        /// The app takes the room's `key` off the pitch it measures.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        follows_key: bool,
    },
    /// The singer's points so far in this song.
    #[serde(rename_all = "camelCase")]
    Score { score: u32 },
    /// The member queues for a turn (`join`) or leaves the queue.
    #[serde(rename_all = "camelCase")]
    Queue { join: bool },
    /// Host only: the next singer in the queue takes over (the first leaves the queue).
    NextSinger,
    /// Host only: the song played to its end; the ranking is shown and saved.
    Finished,
    /// Adds a library track (`itemId`) or a video (`songKey`) the member may sing to the end of
    /// the room's song queue (members with an account). `title` and `artist` name a video
    /// nobody has played yet, as in a karaoke list.
    #[serde(rename_all = "camelCase")]
    AddSong {
        #[serde(default)]
        item_id: Option<ItemId>,
        #[serde(default)]
        song_key: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        artist: Option<String>,
    },
    /// Adds the songs of one of the member's karaoke lists to the song queue.
    #[serde(rename_all = "camelCase")]
    AddList { list_id: i64 },
    /// Takes a song off the queue (the host, or the member who added it).
    #[serde(rename_all = "camelCase")]
    RemoveSong { id: u32 },
    /// Host only: moves a song to place `to` (0 is next).
    #[serde(rename_all = "camelCase")]
    MoveSong { id: u32, to: u32 },
    /// Host only: let guests without an account join (on) or not (off; those in stay).
    #[serde(rename_all = "camelCase")]
    Guests { allowed: bool },
    /// Host only: sing in 2–4 teams, or without (0). The teams stay from song to song. Whoever
    /// sings without having chosen a team is put in the smallest.
    #[serde(rename_all = "camelCase")]
    Teams { count: u8 },
    /// Host only: the song now plays this many semitones above its own key (−6 to 6; 0 is its
    /// own). A new song starts in its own key, so send it once the room's clock is on that song.
    /// Everyone gets the room after each of these, also when nothing changed.
    #[serde(rename_all = "camelCase")]
    Key { semitones: i8 },
    /// The member changes to a team (0–3); the host may move another member (`memberId`).
    #[serde(rename_all = "camelCase")]
    Team {
        team: u8,
        #[serde(default)]
        member_id: Option<String>,
    },
    /// WebRTC signalling (offer, answer, ICE candidate) for a singer's voice on the host's
    /// speakers. Passed on as is, only between the host and a member.
    #[serde(rename_all = "camelCase")]
    Signal {
        to: String,
        #[schema(value_type = Value)]
        data: serde_json::Value,
    },
}

/// What the server sends to members.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum KaraokeServerMessage {
    #[serde(rename_all = "camelCase")]
    Pong { t: f64, server_ms: i64 },
    #[serde(rename_all = "camelCase")]
    Room { room: Box<KaraokeRoom> },
    #[serde(rename_all = "camelCase")]
    Clock { clock: KaraokeClock },
    /// WebRTC signalling from another member (see the client's `signal`).
    #[serde(rename_all = "camelCase")]
    Signal {
        from: String,
        #[schema(value_type = Value)]
        data: serde_json::Value,
    },
    /// The room ended or the member left; the socket closes after this.
    #[serde(rename_all = "camelCase")]
    Left { reason: String },
}

struct Member {
    id: String,
    user: Option<UserId>,
    guest_token: Option<String>,
    colour: u8,
    name: String,
    singing: bool,
    voice: u8,
    score: u32,
    level: KaraokeLevel,
    follows_key: bool,
    team: Option<u8>,
    connection: Option<(u64, mpsc::Sender<KaraokeServerMessage>)>,
    disconnected_at: Option<i64>,
}

struct Room {
    code: String,
    title: String,
    host: String,
    host_actor: Actor,
    clock: KaraokeClock,
    members: Vec<Member>,
    queue: Vec<String>,
    songs: Vec<KaraokeQueuedSong>,
    next_song: u32,
    guests: bool,
    result: Option<KaraokeResult>,
    /// 0 without teams.
    teams: u8,
    /// Semitones from the song's own key.
    key: i8,
    /// When the room was made: its code comes back later for another room.
    started_at: i64,
    touched_at: i64,
}

impl Room {
    fn view(&self) -> KaraokeRoom {
        KaraokeRoom {
            code: self.code.clone(),
            title: self.title.clone(),
            clock: self.clock.clone(),
            members: self
                .members
                .iter()
                .map(|m| KaraokeMember {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    is_host: m.id == self.host,
                    connected: m.connection.is_some(),
                    singing: m.singing,
                    voice: m.voice,
                    score: m.score,
                    colour: m.colour,
                    guest: m.guest_token.is_some(),
                    team: m.team,
                    level: m.level,
                    follows_key: m.follows_key,
                })
                .collect(),
            queue: self.queue.clone(),
            songs: self.songs.clone(),
            guests: self.guests,
            result: self.result.clone(),
            max_teams: MAX_TEAMS,
            has_levels: true,
            max_key: MAX_KEY,
            key: self.key,
            teams: team_scores(0..self.teams, &self.points()),
        }
    }

    fn points(&self) -> Vec<(Option<u8>, u32)> {
        self.members.iter().map(|m| (m.team, m.score)).collect()
    }

    /// Sets the number of teams. Members of a team that is gone, and singers without one, are
    /// spread over the teams there are.
    fn set_teams(&mut self, count: u8) {
        self.teams = count;
        for m in &mut self.members {
            m.team = m.team.filter(|t| *t < count);
        }
        self.place_singers();
    }

    /// Puts singers without a team in the smallest one, also for apps that know no teams.
    fn place_singers(&mut self) {
        for i in 0..self.members.len() {
            let m = &self.members[i];
            if m.team.is_some() || !(m.singing || m.score > 0) {
                continue;
            }
            let size = |t: u8| self.members.iter().filter(|m| m.team == Some(t)).count();
            let smallest = (0..self.teams).min_by_key(|t| size(*t));
            self.members[i].team = smallest;
        }
    }

    /// The lowest colour nobody in the room has.
    fn free_colour(&self) -> u8 {
        (0..COLOURS)
            .find(|c| self.members.iter().all(|m| m.colour != *c))
            .unwrap_or((self.members.len() % usize::from(COLOURS)) as u8)
    }

    fn remove_member(&mut self, id: &str) -> Option<Member> {
        self.queue.retain(|q| q != id);
        let index = self.members.iter().position(|m| m.id == id)?;
        Some(self.members.remove(index))
    }

    fn send_all(&self, message: &KaraokeServerMessage) {
        for member in &self.members {
            if let Some((_, tx)) = &member.connection {
                let _ = tx.try_send(message.clone());
            }
        }
    }

    fn broadcast(&self) {
        self.send_all(&KaraokeServerMessage::Room { room: Box::new(self.view()) });
    }
}

/// What a member adds to a room's song queue.
enum Pick {
    Song(crate::karaoke_lists::KaraokeSongRef),
    List(i64),
}

/// A member's socket; dropping it marks the member as gone (unless a newer one replaced it).
pub struct KaraokeConnection {
    pub messages: mpsc::Receiver<KaraokeServerMessage>,
    service: KaraokeService,
    code: String,
    member: String,
    generation: u64,
}

impl Drop for KaraokeConnection {
    fn drop(&mut self) {
        self.service.disconnected(&self.code, &self.member, self.generation);
    }
}

#[derive(Clone)]
pub struct KaraokeService {
    rooms: Arc<Mutex<HashMap<String, Room>>>,
    titles: TitleCheck,
    songs: SongCheck,
    sequence: Arc<AtomicU64>,
    /// For high scores; `None` keeps nothing (tests).
    db: Option<Db>,
    /// Checks songs added to a room's queue and reads karaoke lists (K7 Y6c).
    lists: Option<crate::karaoke_lists::KaraokeListService>,
}

impl std::fmt::Debug for KaraokeService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let rooms = self.rooms.lock().map(|r| r.len()).unwrap_or(0);
        f.debug_struct("KaraokeService").field("rooms", &rooms).finish()
    }
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    if aws_lc_rs::rand::fill(&mut bytes).is_err() {
        let clock = now_ms().to_le_bytes();
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = clock[i % clock.len()].wrapping_add(i as u8);
        }
    }
    bytes
}

fn new_code() -> String {
    random_bytes::<CODE_LEN>()
        .iter()
        .map(|b| char::from(CODE_ALPHABET[usize::from(*b) % CODE_ALPHABET.len()]))
        .collect()
}

fn new_member_id() -> String {
    random_bytes::<12>().iter().map(|b| format!("{b:02x}")).collect()
}

fn new_guest_token() -> String {
    random_bytes::<24>().iter().map(|b| format!("{b:02x}")).collect()
}

/// Compares secrets without stopping at the first difference.
fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Codes are typed by people: any case, spaces and dashes ignored.
pub fn normalise_code(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(40).collect()
}

impl KaraokeService {
    pub fn new(db: Option<Db>, titles: TitleCheck) -> Self {
        Self {
            rooms: Arc::new(Mutex::new(HashMap::new())),
            titles,
            songs: Arc::new(|_, _| Box::pin(async { Err(Error::NotFound) })),
            sequence: Arc::new(AtomicU64::new(1)),
            db,
            lists: None,
        }
    }

    /// Lets members add songs and karaoke lists to a room's song queue.
    #[must_use]
    pub fn with_lists(mut self, lists: crate::karaoke_lists::KaraokeListService) -> Self {
        self.lists = Some(lists);
        self
    }

    /// Lets rooms play songs from sites (YouTube videos), checked with `songs`.
    #[must_use]
    pub fn with_songs(mut self, songs: SongCheck) -> Self {
        self.songs = songs;
        self
    }

    /// The name of the room's song for `actor`, or an error when they may not see it.
    async fn title_of(&self, actor: Actor, item: ItemId, song: Option<String>) -> Result<String> {
        match song {
            Some(key) => (self.songs)(actor, key).await,
            None => (self.titles)(actor, item).await,
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, HashMap<String, Room>>> {
        self.rooms.lock().map_err(|_| Error::Unavailable("karaoke is unavailable".into()))
    }

    /// Opens a room for the song `item` with `actor`'s device as host.
    pub async fn create(
        &self,
        actor: &Actor,
        user_name: &str,
        item: ItemId,
        position_ms: i64,
    ) -> Result<KaraokeMembership> {
        self.create_for(actor, user_name, item, None, position_ms).await
    }

    /// Opens a room for a library track, or (with `song_key`) a video from a site.
    pub async fn create_for(
        &self,
        actor: &Actor,
        user_name: &str,
        item: ItemId,
        song_key: Option<String>,
        position_ms: i64,
    ) -> Result<KaraokeMembership> {
        let item = if song_key.is_some() { ItemId(0) } else { item };
        let title = self.title_of(actor.clone(), item, song_key.clone()).await?;
        let now = now_ms();
        let mut rooms = self.lock()?;
        if rooms.len() >= MAX_ROOMS {
            return Err(Error::Conflict("too many karaoke rooms are open".into()));
        }
        let code = loop {
            let code = new_code();
            if !rooms.contains_key(&code) {
                break code;
            }
        };
        let member = Member {
            id: new_member_id(),
            user: Some(actor.user_id),
            guest_token: None,
            colour: 0,
            name: clean_name(user_name),
            singing: false,
            voice: 0,
            score: 0,
            level: KaraokeLevel::Normal,
            follows_key: false,
            team: None,
            connection: None,
            disconnected_at: Some(now),
        };
        let room = Room {
            code: code.clone(),
            title,
            host: member.id.clone(),
            host_actor: actor.clone(),
            queue: Vec::new(),
            songs: Vec::new(),
            next_song: 1,
            guests: false,
            result: None,
            teams: 0,
            key: 0,
            clock: KaraokeClock {
                item_id: item,
                song_key,
                position_ms: position_ms.max(0),
                playing: false,
                at_ms: now,
            },
            members: vec![member],
            started_at: now,
            touched_at: now,
        };
        let membership = KaraokeMembership { member_id: room.host.clone(), room: room.view() };
        rooms.insert(code, room);
        Ok(membership)
    }

    /// The room behind a code, for someone who may see its song.
    pub async fn get(&self, actor: &Actor, code: &str) -> Result<KaraokeRoom> {
        let view =
            self.lock()?.get(&normalise_code(code)).map(Room::view).ok_or(Error::NotFound)?;
        self.title_of(actor.clone(), view.clock.item_id, view.clock.song_key.clone())
            .await
            .map_err(|_| Error::NotFound)?;
        Ok(view)
    }

    /// Joins with a code. Someone who may not see the song gets "not found", as for a wrong code.
    pub async fn join(
        &self,
        actor: &Actor,
        user_name: &str,
        code: &str,
    ) -> Result<KaraokeMembership> {
        let code = normalise_code(code);
        let (item, song) = self
            .lock()?
            .get(&code)
            .map(|r| (r.clock.item_id, r.clock.song_key.clone()))
            .ok_or(Error::NotFound)?;
        self.title_of(actor.clone(), item, song).await.map_err(|_| Error::NotFound)?;
        let mut rooms = self.lock()?;
        let room = rooms.get_mut(&code).ok_or(Error::NotFound)?;
        if room.members.len() >= MAX_MEMBERS {
            return Err(Error::Conflict("this karaoke room is full".into()));
        }
        let member_id = Self::add_member(room, Some(actor.user_id), None, user_name);
        Ok(KaraokeMembership { member_id, room: room.view() })
    }

    fn add_member(
        room: &mut Room,
        user: Option<UserId>,
        guest_token: Option<String>,
        name: &str,
    ) -> String {
        let now = now_ms();
        let member = Member {
            id: new_member_id(),
            user,
            guest_token,
            colour: room.free_colour(),
            name: clean_name(name),
            singing: false,
            voice: 0,
            score: 0,
            level: KaraokeLevel::Normal,
            follows_key: false,
            team: None,
            connection: None,
            disconnected_at: Some(now),
        };
        let member_id = member.id.clone();
        room.members.push(member);
        room.touched_at = now;
        room.broadcast();
        member_id
    }

    /// Joins without an account, when the host lets guests in. The name is required.
    pub fn join_guest(&self, code: &str, name: &str) -> Result<KaraokeGuestMembership> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err(Error::Validation("enter a name".into()));
        }
        let mut rooms = self.lock()?;
        let room = rooms.get_mut(&normalise_code(code)).ok_or(Error::NotFound)?;
        if !room.guests {
            return Err(Error::NotFound);
        }
        if room.members.len() >= MAX_MEMBERS {
            return Err(Error::Conflict("this karaoke room is full".into()));
        }
        let token = new_guest_token();
        let member_id = Self::add_member(room, None, Some(token.clone()), &name);
        Ok(KaraokeGuestMembership { member_id, token, room: room.view() })
    }

    /// A guest's room code and member id.
    pub fn guest(&self, token: &str) -> Result<(String, String)> {
        let rooms = self.lock()?;
        rooms
            .values()
            .find_map(|room| {
                room.members
                    .iter()
                    .find(|m| m.guest_token.as_deref().is_some_and(|t| same_secret(t, token)))
                    .map(|m| (room.code.clone(), m.id.clone()))
            })
            .ok_or(Error::Unauthorized)
    }

    /// The song a guest's room is on, with the host's account to read it as: a library
    /// track, or a video from a site when the key is set.
    pub fn guest_song(&self, token: &str) -> Result<(Actor, ItemId, Option<String>)> {
        let (code, _) = self.guest(token)?;
        let rooms = self.lock()?;
        let room = rooms.get(&code).ok_or(Error::Unauthorized)?;
        Ok((room.host_actor.clone(), room.clock.item_id, room.clock.song_key.clone()))
    }

    /// The room a guest is in.
    pub fn guest_room(&self, token: &str) -> Result<KaraokeRoom> {
        let (code, _) = self.guest(token)?;
        self.lock()?.get(&code).map(Room::view).ok_or(Error::Unauthorized)
    }

    /// A song's saved high scores, for someone who may see it.
    pub async fn high_scores(&self, actor: &Actor, item: ItemId) -> Result<Vec<KaraokeHighScore>> {
        (self.titles)(actor.clone(), item).await?;
        let Some(db) = &self.db else { return Ok(Vec::new()) };
        Ok(mbl_db::repo::karaoke_scores::top(db, item)
            .await?
            .into_iter()
            .map(|row| KaraokeHighScore {
                name: row.name,
                score: u32::try_from(row.score.clamp(0, i64::from(MAX_SCORE))).unwrap_or(0),
                sung_at: row.sung_at,
                mine: row.user_id == Some(actor.user_id),
                level: KaraokeLevel::from_name(&row.level),
            })
            .collect())
    }

    /// The saved high scores of a song played from a site, for someone who may see it.
    pub async fn song_high_scores(
        &self,
        actor: &Actor,
        key: &str,
    ) -> Result<Vec<KaraokeHighScore>> {
        (self.songs)(actor.clone(), key.to_owned()).await?;
        let Some(db) = &self.db else { return Ok(Vec::new()) };
        Ok(mbl_db::repo::online_songs::top_scores(db, key)
            .await?
            .into_iter()
            .map(|row| KaraokeHighScore {
                name: row.name,
                score: u32::try_from(row.score.clamp(0, i64::from(MAX_SCORE))).unwrap_or(0),
                sung_at: row.sung_at,
                mine: row.user_id == Some(actor.user_id),
                level: KaraokeLevel::from_name(&row.level),
            })
            .collect())
    }

    fn check_member<'a>(
        room: &'a mut Room,
        caller: &Caller,
        member: &str,
    ) -> Result<&'a mut Member> {
        room.members
            .iter_mut()
            .find(|m| {
                m.id == member
                    && match caller {
                        Caller::User(actor) => m.user == Some(actor.user_id) || actor.is_admin,
                        Caller::Guest(token) => {
                            m.guest_token.as_deref().is_some_and(|t| same_secret(t, token))
                        }
                    }
            })
            .ok_or(Error::NotFound)
    }

    /// Leaves a room; when the host leaves, the room ends.
    pub fn leave(&self, caller: &Caller, code: &str, member: &str) -> Result<()> {
        let code = normalise_code(code);
        let mut rooms = self.lock()?;
        let room = rooms.get_mut(&code).ok_or(Error::NotFound)?;
        Self::check_member(room, caller, member)?;
        if room.host == member {
            let room = rooms.remove(&code).ok_or(Error::NotFound)?;
            room.send_all(&KaraokeServerMessage::Left { reason: "The room was closed.".into() });
            return Ok(());
        }
        if let Some((_, tx)) = room.remove_member(member).and_then(|gone| gone.connection) {
            let _ = tx.try_send(KaraokeServerMessage::Left { reason: "You left the room.".into() });
        }
        room.broadcast();
        Ok(())
    }

    /// Opens a member's socket; a newer one replaces an older one.
    pub fn connect(&self, caller: &Caller, code: &str, member: &str) -> Result<KaraokeConnection> {
        let code = normalise_code(code);
        let mut rooms = self.lock()?;
        let room = rooms.get_mut(&code).ok_or(Error::NotFound)?;
        let (tx, messages) = mpsc::channel(64);
        let generation = self.sequence.fetch_add(1, Ordering::Relaxed);
        {
            let me = Self::check_member(room, caller, member)?;
            if let Some((_, old)) = me.connection.take() {
                let _ = old.try_send(KaraokeServerMessage::Left {
                    reason: "This room was opened somewhere else.".into(),
                });
            }
            me.connection = Some((generation, tx));
            me.disconnected_at = None;
        }
        room.touched_at = now_ms();
        room.broadcast();
        Ok(KaraokeConnection {
            messages,
            service: self.clone(),
            code,
            member: member.to_owned(),
            generation,
        })
    }

    fn disconnected(&self, code: &str, member: &str, generation: u64) {
        let Ok(mut rooms) = self.rooms.lock() else { return };
        let Some(room) = rooms.get_mut(code) else { return };
        let Some(me) = room.members.iter_mut().find(|m| m.id == member) else { return };
        if me.connection.as_ref().is_none_or(|(g, _)| *g != generation) {
            return;
        }
        me.connection = None;
        me.disconnected_at = Some(now_ms());
        me.singing = false;
        room.broadcast();
    }

    /// One message from a member's socket.
    pub async fn handle(
        &self,
        caller: &Caller,
        code: &str,
        member: &str,
        message: KaraokeClientMessage,
    ) -> Result<()> {
        let code = normalise_code(code);
        // A new song must be one the host may see; check before taking the lock.
        match &message {
            KaraokeClientMessage::Finished => return self.finish(caller, &code, member).await,
            KaraokeClientMessage::AddSong { item_id, song_key, title, artist } => {
                let song = crate::karaoke_lists::KaraokeSongRef {
                    item_id: if song_key.is_some() { None } else { item_id.map(|i| i.0) },
                    song_key: song_key.clone(),
                    title: title.clone(),
                    artist: artist.clone(),
                };
                return self.add_songs(caller, &code, member, Pick::Song(song)).await;
            }
            KaraokeClientMessage::AddList { list_id } => {
                return self.add_songs(caller, &code, member, Pick::List(*list_id)).await;
            }
            _ => {}
        }
        if let KaraokeClientMessage::Clock { item_id, song_key, .. } = &message {
            let wanted = (if song_key.is_some() { ItemId(0) } else { *item_id }, song_key.clone());
            let current = {
                let rooms = self.lock()?;
                let room = rooms.get(&code).ok_or(Error::NotFound)?;
                (room.host == member).then(|| {
                    ((room.clock.item_id, room.clock.song_key.clone()), room.host_actor.clone())
                })
            };
            if let Some((_, host)) = current.filter(|(c, _)| *c != wanted) {
                let title = self.title_of(host, wanted.0, wanted.1).await?;
                let mut rooms = self.lock()?;
                if let Some(room) = rooms.get_mut(&code) {
                    room.title = title;
                }
            }
        }
        let now = now_ms();
        let mut rooms = self.lock()?;
        let room = rooms.get_mut(&code).ok_or(Error::NotFound)?;
        let is_host = room.host == member;
        let me = Self::check_member(room, caller, member)?;
        match message {
            KaraokeClientMessage::Ping { t } => {
                if let Some((_, tx)) = &me.connection {
                    let _ = tx.try_send(KaraokeServerMessage::Pong { t, server_ms: now });
                }
                return Ok(());
            }
            KaraokeClientMessage::Singer { name, singing, voice, level, follows_key } => {
                let name = clean_name(&name);
                if !name.is_empty() {
                    me.name = name;
                }
                me.singing = singing;
                me.voice = voice.min(1);
                // Points stay on the level they were sung on: who stops singing may leave it out.
                if singing && me.level != level {
                    me.level = level;
                    me.score = 0;
                }
                me.follows_key = follows_key || (!singing && me.follows_key);
                room.place_singers();
            }
            KaraokeClientMessage::Score { score } => {
                me.score = score.min(MAX_SCORE);
            }
            KaraokeClientMessage::Queue { join } => {
                let id = me.id.clone();
                let queued = room.queue.contains(&id);
                if join && !queued {
                    room.queue.push(id);
                } else if !join && queued {
                    room.queue.retain(|q| *q != id);
                }
            }
            KaraokeClientMessage::NextSinger => {
                if !is_host {
                    return Err(Error::Forbidden);
                }
                if !room.queue.is_empty() {
                    room.queue.remove(0);
                }
            }
            KaraokeClientMessage::Guests { allowed } => {
                if !is_host {
                    return Err(Error::Forbidden);
                }
                room.guests = allowed;
            }
            KaraokeClientMessage::Teams { count } => {
                if !is_host {
                    return Err(Error::Forbidden);
                }
                if count == 1 || count > MAX_TEAMS {
                    return Err(Error::Validation(format!("choose 2 to {MAX_TEAMS} teams")));
                }
                room.set_teams(count);
            }
            KaraokeClientMessage::Key { semitones } => {
                if !is_host {
                    return Err(Error::Forbidden);
                }
                if semitones.unsigned_abs() > MAX_KEY.unsigned_abs() {
                    return Err(Error::Validation(format!("the key goes {MAX_KEY} up or down")));
                }
                room.key = semitones;
            }
            KaraokeClientMessage::Team { team, member_id } => {
                let id = member_id.unwrap_or_else(|| member.to_owned());
                if id != member && !is_host {
                    return Err(Error::Forbidden);
                }
                if team >= room.teams {
                    return Err(Error::Validation("the room has no such team".into()));
                }
                let target = room.members.iter_mut().find(|m| m.id == id).ok_or(Error::NotFound)?;
                target.team = Some(team);
            }
            KaraokeClientMessage::RemoveSong { id } => {
                let mine = me.id.clone();
                let index = room.songs.iter().position(|s| s.id == id).ok_or(Error::NotFound)?;
                if !(is_host || room.songs[index].added_by == mine) {
                    return Err(Error::Forbidden);
                }
                room.songs.remove(index);
            }
            KaraokeClientMessage::MoveSong { id, to } => {
                if !is_host {
                    return Err(Error::Forbidden);
                }
                let index = room.songs.iter().position(|s| s.id == id).ok_or(Error::NotFound)?;
                let song = room.songs.remove(index);
                let to = usize::try_from(to).unwrap_or(usize::MAX).min(room.songs.len());
                room.songs.insert(to, song);
            }
            // Handled above.
            KaraokeClientMessage::Finished
            | KaraokeClientMessage::AddSong { .. }
            | KaraokeClientMessage::AddList { .. } => return Ok(()),
            KaraokeClientMessage::Signal { to, data } => {
                let from = me.id.clone();
                if !(is_host || to == room.host) {
                    return Err(Error::Forbidden);
                }
                if serde_json::to_string(&data).map_or(true, |json| json.len() > MAX_SIGNAL_BYTES) {
                    return Err(Error::Validation("signal too large".into()));
                }
                let target = room.members.iter().find(|m| m.id == to).ok_or(Error::NotFound)?;
                if let Some((_, tx)) = &target.connection {
                    let _ = tx.try_send(KaraokeServerMessage::Signal { from, data });
                }
                return Ok(());
            }
            KaraokeClientMessage::Clock { item_id, song_key, position_ms, playing } => {
                if !is_host {
                    return Err(Error::Forbidden);
                }
                let item_id = if song_key.is_some() { ItemId(0) } else { item_id };
                let new_song = room.clock.item_id != item_id || room.clock.song_key != song_key;
                room.clock = KaraokeClock {
                    item_id,
                    song_key,
                    position_ms: position_ms.max(0),
                    playing,
                    at_ms: now,
                };
                room.touched_at = now;
                if new_song {
                    room.key = 0;
                    for m in &mut room.members {
                        m.score = 0;
                    }
                    // The queued song the host started leaves the queue.
                    let clock = &room.clock;
                    if let Some(index) = room
                        .songs
                        .iter()
                        .position(|s| s.item_id == clock.item_id && s.song_key == clock.song_key)
                    {
                        room.songs.remove(index);
                    }
                    room.broadcast();
                } else {
                    room.send_all(&KaraokeServerMessage::Clock { clock: room.clock.clone() });
                }
                return Ok(());
            }
        }
        room.touched_at = now;
        room.broadcast();
        Ok(())
    }

    /// Adds a song, or a karaoke list's songs, to the room's queue: checked for the member's
    /// own account (guests cannot add songs).
    async fn add_songs(&self, caller: &Caller, code: &str, member: &str, pick: Pick) -> Result<()> {
        let Caller::User(actor) = caller else { return Err(Error::Forbidden) };
        {
            let mut rooms = self.lock()?;
            let room = rooms.get_mut(code).ok_or(Error::NotFound)?;
            Self::check_member(room, caller, member)?;
        }
        let lists = self
            .lists
            .as_ref()
            .ok_or_else(|| Error::Unavailable("songs cannot be queued here".into()))?;
        let songs = match pick {
            Pick::Song(song) => vec![lists.song_to_add(actor, &song).await?.0],
            Pick::List(id) => lists.songs_to_sing(actor, id).await?,
        };
        let coming = songs.clone();
        let mut rooms = self.lock()?;
        let room = rooms.get_mut(code).ok_or(Error::NotFound)?;
        let name = Self::check_member(room, caller, member)?.name.clone();
        if room.songs.len() >= MAX_QUEUED_SONGS {
            return Err(Error::Conflict(format!("a room queues at most {MAX_QUEUED_SONGS} songs")));
        }
        for song in songs.into_iter().take(MAX_QUEUED_SONGS - room.songs.len()) {
            let id = room.next_song;
            room.next_song = room.next_song.wrapping_add(1);
            room.songs.push(KaraokeQueuedSong {
                id,
                item_id: if song.song_key.is_some() {
                    ItemId(0)
                } else {
                    song.item_id.unwrap_or(ItemId(0))
                },
                song_key: song.song_key,
                title: song.title,
                artist: song.artist,
                added_by: member.to_owned(),
                added_by_name: name.clone(),
            });
        }
        room.touched_at = now_ms();
        room.broadcast();
        drop(rooms);
        lists.prepare(actor, &coming);
        Ok(())
    }

    /// The host's song ended: rank who scored, save the scores, move the queue on.
    async fn finish(&self, caller: &Caller, code: &str, member: &str) -> Result<()> {
        let (item, song, title, ranking, teams, scores, sung) = {
            let mut rooms = self.lock()?;
            let room = rooms.get_mut(code).ok_or(Error::NotFound)?;
            Self::check_member(room, caller, member)?;
            if room.host != member {
                return Err(Error::Forbidden);
            }
            let mut ranking: Vec<KaraokeRanked> = room
                .members
                .iter()
                .filter(|m| m.score > 0)
                .map(|m| KaraokeRanked {
                    member_id: m.id.clone(),
                    name: m.name.clone(),
                    colour: m.colour,
                    score: m.score,
                    level: m.level,
                })
                .collect();
            ranking.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
            let scores: Vec<mbl_db::repo::karaoke_scores::NewScore> = room
                .members
                .iter()
                .filter(|m| m.score > 0 && m.level != KaraokeLevel::Easy)
                .map(|m| mbl_db::repo::karaoke_scores::NewScore {
                    user_id: m.user,
                    name: m.name.clone(),
                    score: i64::from(m.score),
                    level: m.level.name().to_owned(),
                })
                .collect();
            // Everyone in the room for the history (karaoke K7 Y6d); 0 is "did not sing".
            let members: Vec<mbl_db::repo::karaoke_history::MemberRow> = room
                .members
                .iter()
                .map(|m| mbl_db::repo::karaoke_history::MemberRow {
                    user_id: m.user,
                    name: m.name.clone(),
                    score: i64::from(m.score),
                    team: m.team.map(i64::from),
                    level: m.level.name().to_owned(),
                })
                .collect();
            let teams = team_ranking(room.points());
            let new = mbl_db::repo::karaoke_history::NewSung {
                room: room.code.clone(),
                room_started_at: room.started_at,
                item_id: (room.clock.song_key.is_none() && room.clock.item_id.0 > 0)
                    .then_some(room.clock.item_id),
                song_key: room.clock.song_key.clone(),
                title: room.title.clone(),
                sung_at: now_ms(),
            };
            let sung = (new, members);
            for m in &mut room.members {
                m.score = 0;
            }
            if !room.queue.is_empty() {
                room.queue.remove(0);
            }
            room.touched_at = now_ms();
            (
                room.clock.item_id,
                room.clock.song_key.clone(),
                room.title.clone(),
                ranking,
                teams,
                scores,
                sung,
            )
        };
        // Points on notes MBL made itself are shown, but are no high score.
        let on_made = match &self.db {
            Some(db) => {
                use mbl_db::repo::karaoke_made::Song;
                let sung = song.clone().map_or(Song::Item(item), Song::Online);
                crate::karaoke_made::in_use(db, &sung).await.unwrap_or_else(|error| {
                    tracing::warn!(%error, "could not tell what the song was sung from");
                    false
                })
            }
            None => false,
        };
        let scores = if on_made { Vec::new() } else { scores };
        if let Some(db) = &self.db {
            let (song, members) = sung;
            if let Err(e) = mbl_db::repo::karaoke_history::record(db, &song, &members).await {
                tracing::warn!(error = %e, "the karaoke history was not saved");
            }
        }
        let mut new_record = false;
        if let (Some(db), Some(top)) = (&self.db, ranking.first()) {
            let saved = match &song {
                Some(key) => {
                    mbl_db::repo::online_songs::record_scores(db, key, &scores, now_ms()).await
                }
                None => mbl_db::repo::karaoke_scores::record(db, item, &scores, now_ms()).await,
            };
            match saved {
                Ok(best) => {
                    new_record = !on_made
                        && top.level != KaraokeLevel::Easy
                        && best.is_none_or(|b| i64::from(top.score) > b);
                }
                Err(e) => tracing::warn!(error = %e, "karaoke scores were not saved"),
            }
        }
        let mut rooms = self.lock()?;
        let room = rooms.get_mut(code).ok_or(Error::NotFound)?;
        if !ranking.is_empty() {
            let id = room.result.as_ref().map_or(1, |r| r.id + 1);
            room.result = Some(KaraokeResult {
                id,
                item_id: item,
                song_key: song,
                title,
                ranking,
                new_record,
                teams,
            });
        }
        room.broadcast();
        Ok(())
    }

    /// Drops members who have been gone a while, and idle rooms or rooms without a host.
    pub fn tick(&self) {
        let now = now_ms();
        let Ok(mut rooms) = self.rooms.lock() else { return };
        rooms.retain(|_, room| {
            let before = room.members.len();
            let host = room.host.clone();
            room.members.retain(|m| {
                m.id == host || m.disconnected_at.is_none_or(|at| now - at < GONE_AFTER_MS)
            });
            let members = &room.members;
            room.queue.retain(|q| members.iter().any(|m| m.id == *q));
            let host_gone = room
                .members
                .iter()
                .find(|m| m.id == host)
                .is_none_or(|m| m.disconnected_at.is_some_and(|at| now - at >= GONE_AFTER_MS));
            if host_gone || now - room.touched_at > IDLE_ROOM_MS {
                room.send_all(&KaraokeServerMessage::Left {
                    reason: "The room was closed.".into(),
                });
                return false;
            }
            if room.members.len() != before {
                room.broadcast();
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use mbl_core::UserId;

    fn actor(id: i64) -> Actor {
        Actor::user(UserId(id))
    }

    fn who(id: i64) -> Caller {
        Caller::User(actor(id))
    }

    fn service() -> KaraokeService {
        // User 3 may not see song 99.
        KaraokeService::new(
            None,
            Arc::new(|actor: Actor, item: ItemId| {
                Box::pin(async move {
                    if actor.user_id == UserId(3) && item == ItemId(99) {
                        Err(Error::NotFound)
                    } else {
                        Ok(format!("Song {}", item.0))
                    }
                })
            }),
        )
    }

    /// User 3 may not see `youtube:hiddenvideo`; other keys are titled after their key.
    fn with_songs() -> KaraokeService {
        service().with_songs(Arc::new(|actor: Actor, key: String| {
            Box::pin(async move {
                if actor.user_id == UserId(3) && key == "youtube:hiddenvideo" {
                    Err(Error::NotFound)
                } else {
                    Ok(format!("Video {key}"))
                }
            })
        }))
    }

    #[tokio::test]
    async fn a_room_can_sing_along_with_a_video() {
        let karaoke = with_songs();
        let key = "youtube:Sj_9CiNkkn4".to_owned();
        let host =
            karaoke.create_for(&actor(1), "TV", ItemId(7), Some(key.clone()), 0).await.unwrap();
        assert_eq!(host.room.title, "Video youtube:Sj_9CiNkkn4");
        assert_eq!(host.room.clock.item_id, ItemId(0), "a video is not a library track");
        assert_eq!(host.room.clock.song_key.as_deref(), Some(key.as_str()));
        let code = host.room.code.clone();
        let phone = karaoke.join(&actor(2), "Ann", &code).await.unwrap();
        assert_eq!(phone.room.clock.song_key.as_deref(), Some(key.as_str()));

        // The host moves on to another video: a new title, scores back to 0.
        let mut phone_socket = karaoke.connect(&who(2), &code, &phone.member_id).unwrap();
        karaoke
            .handle(&who(2), &code, &phone.member_id, KaraokeClientMessage::Score { score: 500 })
            .await
            .unwrap();
        drain(&mut phone_socket);
        karaoke
            .handle(
                &who(1),
                &code,
                &host.member_id,
                KaraokeClientMessage::Clock {
                    item_id: ItemId(0),
                    song_key: Some("youtube:FTQbiNvZqaY".into()),
                    position_ms: 0,
                    playing: true,
                },
            )
            .await
            .unwrap();
        let room = karaoke.get(&actor(2), &code).await.unwrap();
        assert_eq!(room.title, "Video youtube:FTQbiNvZqaY");
        assert!(room.members.iter().all(|m| m.score == 0));

        // Someone who may not see the video gets "not found", as for a library track.
        let hidden = karaoke
            .create_for(&actor(1), "TV", ItemId(0), Some("youtube:hiddenvideo".into()), 0)
            .await
            .unwrap();
        assert!(matches!(
            karaoke.join(&actor(3), "Bo", &hidden.room.code).await,
            Err(Error::NotFound)
        ));
        // Without a song check (the default), videos are refused.
        assert!(service().create_for(&actor(1), "TV", ItemId(0), Some(key), 0).await.is_err());
    }

    fn drain(connection: &mut KaraokeConnection) -> Vec<KaraokeServerMessage> {
        let mut out = Vec::new();
        while let Ok(m) = connection.messages.try_recv() {
            out.push(m);
        }
        out
    }

    #[tokio::test]
    async fn host_clock_reaches_members_and_scores_make_a_leaderboard() {
        let karaoke = service();
        let host = karaoke.create(&actor(1), "TV", ItemId(5), 0).await.unwrap();
        let code = host.room.code.clone();
        assert_eq!(code.len(), CODE_LEN);
        let phone = karaoke.join(&actor(2), "Ann", &code.to_lowercase()).await.unwrap();
        let mut host_socket = karaoke.connect(&who(1), &code, &host.member_id).unwrap();
        let mut phone_socket = karaoke.connect(&who(2), &code, &phone.member_id).unwrap();
        drain(&mut host_socket);
        drain(&mut phone_socket);

        karaoke
            .handle(
                &who(1),
                &code,
                &host.member_id,
                KaraokeClientMessage::Clock {
                    item_id: ItemId(5),
                    song_key: None,
                    position_ms: 12_000,
                    playing: true,
                },
            )
            .await
            .unwrap();
        let got = drain(&mut phone_socket);
        assert!(
            matches!(got.as_slice(), [KaraokeServerMessage::Clock { clock }] if clock.position_ms == 12_000 && clock.playing)
        );

        // Only the host moves the song.
        let refused = karaoke
            .handle(
                &who(2),
                &code,
                &phone.member_id,
                KaraokeClientMessage::Clock {
                    item_id: ItemId(5),
                    song_key: None,
                    position_ms: 0,
                    playing: false,
                },
            )
            .await;
        assert!(matches!(refused, Err(Error::Forbidden)));

        karaoke
            .handle(
                &who(2),
                &code,
                &phone.member_id,
                KaraokeClientMessage::Singer {
                    name: "Ann\u{7}".into(),
                    singing: true,
                    voice: 4,
                    level: KaraokeLevel::Normal,
                    follows_key: false,
                },
            )
            .await
            .unwrap();
        karaoke
            .handle(&who(2), &code, &phone.member_id, KaraokeClientMessage::Score { score: 99_999 })
            .await
            .unwrap();
        let room = karaoke.get(&actor(1), &code).await.unwrap();
        let ann = room.members.iter().find(|m| m.id == phone.member_id).unwrap();
        assert_eq!(
            (ann.name.as_str(), ann.singing, ann.voice, ann.score),
            ("Ann", true, 1, MAX_SCORE)
        );

        // A new song sets the scores back to 0.
        karaoke
            .handle(
                &who(1),
                &code,
                &host.member_id,
                KaraokeClientMessage::Clock {
                    item_id: ItemId(6),
                    song_key: None,
                    position_ms: 0,
                    playing: true,
                },
            )
            .await
            .unwrap();
        let room = karaoke.get(&actor(2), &code).await.unwrap();
        assert_eq!(room.title, "Song 6");
        assert!(room.members.iter().all(|m| m.score == 0));

        // Ping is answered to the sender only.
        drain(&mut host_socket);
        drain(&mut phone_socket);
        karaoke
            .handle(&who(2), &code, &phone.member_id, KaraokeClientMessage::Ping { t: 1.5 })
            .await
            .unwrap();
        assert!(
            matches!(drain(&mut phone_socket).as_slice(), [KaraokeServerMessage::Pong { t, .. }] if *t == 1.5)
        );
        assert!(drain(&mut host_socket).is_empty());
    }

    #[tokio::test]
    async fn codes_hide_rooms_from_people_who_may_not_see_the_song() {
        let karaoke = service();
        let host = karaoke.create(&actor(1), "TV", ItemId(99), 0).await.unwrap();
        let code = host.room.code;
        assert!(matches!(karaoke.join(&actor(3), "Bo", &code).await, Err(Error::NotFound)));
        assert!(matches!(karaoke.get(&actor(3), &code).await, Err(Error::NotFound)));
        assert!(matches!(karaoke.join(&actor(2), "Bo", "ZZZZZ").await, Err(Error::NotFound)));
        // Someone else's member id cannot be used.
        assert!(karaoke.connect(&who(2), &code, &host.member_id).is_err());
    }

    #[tokio::test]
    async fn the_room_ends_when_the_host_leaves() {
        let karaoke = service();
        let host = karaoke.create(&actor(1), "TV", ItemId(5), 0).await.unwrap();
        let code = host.room.code.clone();
        let phone = karaoke.join(&actor(2), "Ann", &code).await.unwrap();
        let mut phone_socket = karaoke.connect(&who(2), &code, &phone.member_id).unwrap();
        drain(&mut phone_socket);
        karaoke.leave(&who(1), &code, &host.member_id).unwrap();
        assert!(matches!(drain(&mut phone_socket).as_slice(), [KaraokeServerMessage::Left { .. }]));
        assert!(karaoke.get(&actor(1), &code).await.is_err());
        assert_eq!(normalise_code(" ab-c2 d"), "ABC2D");
    }

    #[tokio::test]
    async fn voice_signalling_goes_between_host_and_member_only() {
        let karaoke = service();
        let host = karaoke.create(&actor(1), "TV", ItemId(5), 0).await.unwrap();
        let code = host.room.code.clone();
        let ann = karaoke.join(&actor(2), "Ann", &code).await.unwrap();
        let bo = karaoke.join(&actor(3), "Bo", &code).await.unwrap();
        let mut tv = karaoke.connect(&who(1), &code, &host.member_id).unwrap();
        let mut bo_socket = karaoke.connect(&who(3), &code, &bo.member_id).unwrap();
        drain(&mut tv);
        drain(&mut bo_socket);
        let offer = serde_json::json!({"sdp": {"type": "offer", "sdp": "v=0"}});
        karaoke
            .handle(
                &who(2),
                &code,
                &ann.member_id,
                KaraokeClientMessage::Signal { to: host.member_id.clone(), data: offer.clone() },
            )
            .await
            .unwrap();
        let got = drain(&mut tv);
        assert!(
            matches!(got.as_slice(), [KaraokeServerMessage::Signal { from, data }] if *from == ann.member_id && *data == offer)
        );
        // Members cannot signal each other, and huge messages are refused.
        let sideways = karaoke
            .handle(
                &who(2),
                &code,
                &ann.member_id,
                KaraokeClientMessage::Signal { to: bo.member_id.clone(), data: offer },
            )
            .await;
        assert!(matches!(sideways, Err(Error::Forbidden)));
        assert!(drain(&mut bo_socket).is_empty());
        let huge = serde_json::json!({"sdp": "x".repeat(MAX_SIGNAL_BYTES)});
        let refused = karaoke
            .handle(
                &who(2),
                &code,
                &ann.member_id,
                KaraokeClientMessage::Signal { to: host.member_id.clone(), data: huge },
            )
            .await;
        assert!(refused.is_err());
    }

    #[tokio::test]
    async fn colours_queue_and_the_finished_song_ranking() {
        let karaoke = service();
        let host = karaoke.create(&actor(1), "TV", ItemId(5), 0).await.unwrap();
        let code = host.room.code.clone();
        let ann = karaoke.join(&actor(2), "Ann", &code).await.unwrap();
        let bo = karaoke.join(&actor(3), "Bo", &code).await.unwrap();
        let colours: Vec<u8> = bo.room.members.iter().map(|m| m.colour).collect();
        assert_eq!(colours, [0, 1, 2]);
        // Ann leaves and Cy gets her colour back.
        karaoke.leave(&who(2), &code, &ann.member_id).unwrap();
        let cy = karaoke.join(&actor(4), "Cy", &code).await.unwrap();
        assert_eq!(cy.room.members.last().unwrap().colour, 1);

        let send = |caller: Caller, member: String, message| {
            let karaoke = karaoke.clone();
            let code = code.clone();
            async move { karaoke.handle(&caller, &code, &member, message).await }
        };
        send(who(3), bo.member_id.clone(), KaraokeClientMessage::Queue { join: true })
            .await
            .unwrap();
        send(who(4), cy.member_id.clone(), KaraokeClientMessage::Queue { join: true })
            .await
            .unwrap();
        // Queueing twice keeps one place.
        send(who(4), cy.member_id.clone(), KaraokeClientMessage::Queue { join: true })
            .await
            .unwrap();
        assert_eq!(
            karaoke.get(&actor(1), &code).await.unwrap().queue,
            [bo.member_id.clone(), cy.member_id.clone()]
        );
        // Only the host moves the queue on or finishes a song.
        assert!(matches!(
            send(who(3), bo.member_id.clone(), KaraokeClientMessage::NextSinger).await,
            Err(Error::Forbidden)
        ));
        assert!(matches!(
            send(who(3), bo.member_id.clone(), KaraokeClientMessage::Finished).await,
            Err(Error::Forbidden)
        ));

        send(who(3), bo.member_id.clone(), KaraokeClientMessage::Score { score: 7_200 })
            .await
            .unwrap();
        send(who(4), cy.member_id.clone(), KaraokeClientMessage::Score { score: 8_100 })
            .await
            .unwrap();
        send(who(1), host.member_id.clone(), KaraokeClientMessage::Finished).await.unwrap();
        let room = karaoke.get(&actor(1), &code).await.unwrap();
        let result = room.result.unwrap();
        assert_eq!(result.id, 1);
        assert_eq!(result.title, "Song 5");
        let ranking: Vec<(&str, u32)> =
            result.ranking.iter().map(|r| (r.name.as_str(), r.score)).collect();
        assert_eq!(ranking, [("Cy", 8_100), ("Bo", 7_200)]);
        assert!(room.members.iter().all(|m| m.score == 0));
        assert_eq!(room.queue, std::slice::from_ref(&cy.member_id));
        send(who(1), host.member_id.clone(), KaraokeClientMessage::NextSinger).await.unwrap();
        assert!(karaoke.get(&actor(1), &code).await.unwrap().queue.is_empty());
        // A song nobody sang leaves the last result alone.
        send(who(1), host.member_id.clone(), KaraokeClientMessage::Finished).await.unwrap();
        assert_eq!(karaoke.get(&actor(1), &code).await.unwrap().result.unwrap().id, 1);
    }

    #[tokio::test]
    async fn teams_score_their_average_and_stay_from_song_to_song() {
        let s = service();
        let host = s.create(&actor(1), "TV", ItemId(5), 0).await.unwrap();
        let code = host.room.code.clone();
        let tv = host.member_id.clone();
        let mut ids = Vec::new();
        for (user, name) in [(2, "Anna"), (4, "Bo"), (5, "Cy")] {
            ids.push(s.join(&actor(user), name, &code).await.unwrap().member_id);
        }
        let users = [2, 4, 5];
        let send = |i: usize, message| {
            let (s, code, id) = (s.clone(), code.clone(), ids[i].clone());
            async move { s.handle(&who(users[i]), &code, &id, message).await }
        };
        let host_sends = |message| {
            let (s, code, id) = (s.clone(), code.clone(), tv.clone());
            async move { s.handle(&who(1), &code, &id, message).await }
        };
        let sing = |name: &str| KaraokeClientMessage::Singer {
            name: name.into(),
            singing: true,
            voice: 0,
            level: KaraokeLevel::Normal,
            follows_key: false,
        };
        let team = |team, member_id| KaraokeClientMessage::Team { team, member_id };
        let teams_of = |room: &KaraokeRoom| {
            ids.iter()
                .map(|id| room.members.iter().find(|m| m.id == *id).unwrap().team)
                .collect::<Vec<_>>()
        };

        assert!(send(0, team(0, None)).await.is_err(), "the room has no teams yet");
        assert!(send(0, KaraokeClientMessage::Teams { count: 2 }).await.is_err(), "host only");
        for count in [1, 5] {
            assert!(host_sends(KaraokeClientMessage::Teams { count }).await.is_err());
        }
        send(0, sing("Anna")).await.unwrap();
        host_sends(KaraokeClientMessage::Teams { count: 2 }).await.unwrap();
        // Bo's app knows no teams and only sings; Cy chooses.
        send(1, sing("Bo")).await.unwrap();
        send(2, team(1, None)).await.unwrap();
        let room = s.get(&actor(1), &code).await.unwrap();
        assert_eq!(teams_of(&room), [Some(0), Some(1), Some(1)]);
        assert!(send(0, team(1, Some(ids[1].clone()))).await.is_err(), "not somebody else");
        assert!(send(0, team(2, None)).await.is_err(), "no such team");

        for (i, score) in [6_000, 9_000, 2_001].into_iter().enumerate() {
            send(i, KaraokeClientMessage::Score { score }).await.unwrap();
        }
        let room = s.get(&actor(1), &code).await.unwrap();
        let [first, second] = &room.teams[..] else { panic!("{:?}", room.teams) };
        assert_eq!((first.id, first.score, first.singers), (0, 6_000, 1));
        assert_eq!((second.id, second.score, second.singers), (1, 5_501, 2));

        host_sends(KaraokeClientMessage::Finished).await.unwrap();
        let room = s.get(&actor(1), &code).await.unwrap();
        let result = room.result.clone().unwrap();
        assert_eq!(result.teams.iter().map(|t| t.id).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(result.ranking[0].name, "Bo", "the singers are ranked as before");
        // The next song: the same teams, no points.
        assert_eq!(teams_of(&room), [Some(0), Some(1), Some(1)]);
        assert!(room.teams.iter().all(|t| t.score == 0 && t.singers == 0));

        // The host moves someone, then ends the teams.
        host_sends(team(0, Some(ids[2].clone()))).await.unwrap();
        let room = s.get(&actor(1), &code).await.unwrap();
        assert_eq!(teams_of(&room), [Some(0), Some(1), Some(0)]);
        host_sends(KaraokeClientMessage::Teams { count: 0 }).await.unwrap();
        let room = s.get(&actor(1), &code).await.unwrap();
        assert_eq!(teams_of(&room), [None, None, None]);
        assert!(room.teams.is_empty());
    }

    #[tokio::test]
    async fn a_level_is_shown_only_when_it_is_not_normal() {
        let s = service();
        let host = s.create(&actor(1), "TV", ItemId(5), 0).await.unwrap();
        let code = host.room.code.clone();
        let ann = s.join(&actor(2), "Ann", &code).await.unwrap().member_id;
        // What an app sends: with a level, and without one as released apps do.
        let sing = |level: &str| {
            let json = format!(r#"{{"type":"singer","name":"","singing":true,"voice":0{level}}}"#);
            serde_json::from_str::<KaraokeClientMessage>(&json).unwrap()
        };
        let shown = |room: KaraokeRoom| {
            assert!(room.has_levels);
            serde_json::to_value(room).unwrap()["members"][1].get("level").cloned()
        };
        s.handle(&who(2), &code, &ann, sing(r#","level":"easy""#)).await.unwrap();
        assert_eq!(shown(s.get(&actor(1), &code).await.unwrap()), Some("easy".into()));
        s.handle(&who(2), &code, &ann, KaraokeClientMessage::Score { score: 700 }).await.unwrap();
        s.handle(&who(1), &code, &host.member_id, KaraokeClientMessage::Finished).await.unwrap();
        let result = s.get(&actor(1), &code).await.unwrap().result.unwrap();
        assert_eq!(serde_json::to_value(&result).unwrap()["ranking"][0]["level"], "easy");
        // Stopping without naming the level keeps the points on easy.
        let stop = r#"{"type":"singer","name":"","singing":false,"voice":0}"#;
        s.handle(&who(2), &code, &ann, KaraokeClientMessage::Score { score: 400 }).await.unwrap();
        s.handle(&who(2), &code, &ann, serde_json::from_str(stop).unwrap()).await.unwrap();
        assert_eq!(shown(s.get(&actor(1), &code).await.unwrap()), Some("easy".into()));
        s.handle(&who(2), &code, &ann, sing("")).await.unwrap();
        assert_eq!(s.get(&actor(1), &code).await.unwrap().members[1].score, 0);
        assert_eq!(shown(s.get(&actor(1), &code).await.unwrap()), None);
    }

    #[tokio::test]
    async fn the_host_changes_the_key_until_the_next_song() {
        let s = service();
        let host = s.create(&actor(1), "TV", ItemId(5), 0).await.unwrap();
        let (code, tv) = (host.room.code.clone(), host.member_id.clone());
        let ann = s.join(&actor(2), "Ann", &code).await.unwrap().member_id;
        let room = async || s.get(&actor(1), &code).await.unwrap();
        let json = async || serde_json::to_value(room().await).unwrap();
        let key = |semitones| KaraokeClientMessage::Key { semitones };
        assert!(matches!(s.handle(&who(2), &code, &ann, key(1)).await, Err(Error::Forbidden)));
        for far in [7, -7, i8::MIN] {
            assert!(s.handle(&who(1), &code, &tv, key(far)).await.is_err(), "{far}");
        }
        assert_eq!(json().await["maxKey"], 6);
        assert!(json().await.get("key").is_none());
        s.handle(&who(1), &code, &tv, key(-3)).await.unwrap();
        assert_eq!(json().await["key"], -3);

        // An app says that it follows; one that is out does not, and stopping changes nothing.
        let sing = |singing: bool, more: &str| {
            let json =
                format!(r#"{{"type":"singer","name":"","singing":{singing},"voice":0{more}}}"#);
            serde_json::from_str::<KaraokeClientMessage>(&json).unwrap()
        };
        s.handle(&who(2), &code, &ann, sing(true, "")).await.unwrap();
        assert!(json().await["members"][1].get("followsKey").is_none());
        s.handle(&who(2), &code, &ann, sing(true, r#","followsKey":true"#)).await.unwrap();
        s.handle(&who(2), &code, &ann, sing(false, "")).await.unwrap();
        assert_eq!(json().await["members"][1]["followsKey"], true);

        let clock = |item| KaraokeClientMessage::Clock {
            item_id: ItemId(item),
            song_key: None,
            position_ms: 10,
            playing: true,
        };
        s.handle(&who(1), &code, &tv, clock(5)).await.unwrap();
        assert_eq!(room().await.key, -3);
        s.handle(&who(1), &code, &tv, clock(6)).await.unwrap();
        assert_eq!(room().await.key, 0);
    }

    /// Apps that are out read a room by these names and types, and drop it silently when they
    /// cannot. New fields may be added; none of these may change.
    #[tokio::test]
    async fn a_room_keeps_what_older_apps_read() {
        let s = service();
        let host = s.create(&actor(1), "TV", ItemId(5), 0).await.unwrap();
        let (code, tv) = (host.room.code.clone(), host.member_id.clone());
        let anna = s.join(&actor(2), "Anna", &code).await.unwrap().member_id;
        let send = |user, id: &str, message| {
            let (s, code, id) = (s.clone(), code.clone(), id.to_owned());
            async move { s.handle(&who(user), &code, &id, message).await.unwrap() }
        };
        let keys = |v: &serde_json::Value| {
            let mut keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            keys
        };
        // Without teams, levels and a changed key a room has three fields more than before, which
        // say there could be.
        let plain = serde_json::to_value(s.get(&actor(1), &code).await.unwrap()).unwrap();
        assert_eq!(
            keys(&plain),
            [
                "clock",
                "code",
                "guests",
                "hasLevels",
                "maxKey",
                "maxTeams",
                "members",
                "queue",
                "result",
                "songs",
                "title"
            ]
        );
        assert_eq!(
            keys(&plain["members"][0]),
            ["colour", "connected", "guest", "id", "isHost", "name", "score", "singing", "voice"]
        );

        send(1, &tv, KaraokeClientMessage::Teams { count: 2 }).await;
        send(2, &anna, KaraokeClientMessage::Score { score: 5_000 }).await;
        send(2, &anna, KaraokeClientMessage::Team { team: 1, member_id: None }).await;
        send(2, &anna, KaraokeClientMessage::Queue { join: true }).await;
        send(1, &tv, KaraokeClientMessage::Finished).await;
        send(2, &anna, KaraokeClientMessage::Queue { join: true }).await;
        let message =
            KaraokeServerMessage::Room { room: Box::new(s.get(&actor(1), &code).await.unwrap()) };
        let json = serde_json::to_value(message).unwrap();
        assert_eq!(json["type"], "room");
        let room = &json["room"];
        assert!(room["code"].is_string() && room["title"].is_string());
        assert!(room["guests"].is_boolean() && room["songs"].is_array());
        assert_eq!(room["queue"], serde_json::json!([anna]));
        assert!(room["clock"]["positionMs"].is_i64() && room["clock"]["itemId"].is_i64());
        let member = &room["members"][1];
        for text in ["id", "name"] {
            assert!(member[text].is_string(), "{text}");
        }
        for number in ["voice", "score", "colour"] {
            assert!(member[number].is_u64(), "{number}");
        }
        for flag in ["isHost", "connected", "singing", "guest"] {
            assert!(member[flag].is_boolean(), "{flag}");
        }
        let result = &room["result"];
        assert!(result["id"].is_u64() && result["title"].is_string());
        assert!(result["newRecord"].is_boolean());
        assert_eq!(keys(&result["ranking"][0]), ["colour", "memberId", "name", "score"]);
    }

    #[tokio::test]
    async fn guests_join_only_when_the_host_allows_and_only_their_room() {
        let karaoke = service();
        let host = karaoke.create(&actor(1), "TV", ItemId(5), 0).await.unwrap();
        let code = host.room.code.clone();
        assert!(matches!(karaoke.join_guest(&code, "Dee"), Err(Error::NotFound)));
        karaoke
            .handle(&who(1), &code, &host.member_id, KaraokeClientMessage::Guests { allowed: true })
            .await
            .unwrap();
        assert!(matches!(karaoke.join_guest(&code, "  "), Err(Error::Validation(_))));
        let dee = karaoke.join_guest(&code.to_lowercase(), "Dee").unwrap();
        assert!(dee.room.members.iter().any(|m| m.guest && m.name == "Dee"));
        assert_eq!(karaoke.guest(&dee.token).unwrap(), (code.clone(), dee.member_id.clone()));
        let (reader, item, _) = karaoke.guest_song(&dee.token).unwrap();
        assert_eq!((reader.user_id, item), (UserId(1), ItemId(5)));
        assert!(matches!(karaoke.guest("not-a-token"), Err(Error::Unauthorized)));

        let guest = Caller::Guest(dee.token.clone());
        let mut socket = karaoke.connect(&guest, &code, &dee.member_id).unwrap();
        karaoke
            .handle(&guest, &code, &dee.member_id, KaraokeClientMessage::Score { score: 500 })
            .await
            .unwrap();
        // The token is no use for another member or for host messages.
        assert!(karaoke.connect(&guest, &code, &host.member_id).is_err());
        assert!(matches!(
            karaoke
                .handle(
                    &guest,
                    &code,
                    &dee.member_id,
                    KaraokeClientMessage::Guests { allowed: false }
                )
                .await,
            Err(Error::Forbidden)
        ));
        // Turning guests off stops new ones; Dee stays.
        karaoke
            .handle(
                &who(1),
                &code,
                &host.member_id,
                KaraokeClientMessage::Guests { allowed: false },
            )
            .await
            .unwrap();
        assert!(matches!(karaoke.join_guest(&code, "Eve"), Err(Error::NotFound)));
        assert!(
            drain(&mut socket)
                .iter()
                .any(|m| matches!(m, KaraokeServerMessage::Room { room } if !room.guests))
        );
        karaoke.leave(&guest, &code, &dee.member_id).unwrap();
        assert!(karaoke.guest(&dee.token).is_err());
    }
}
