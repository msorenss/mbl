//! Karaoke rooms: the device that plays the song (a TV, a laptop) opens a room, and phones,
//! tablets, laptops and headsets join it with a short code. Every member follows the song's
//! clock to show the lyrics and pitch bars; singers score themselves on their own device and
//! send only their points, so the room shows a live leaderboard.
//!
//! Rooms live in memory. The host sends the song's position now and then; the server stamps
//! it with its own time, so members can work out the position from their clock offset (they
//! ping the server for it). Nothing is stored.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mbl_core::{Actor, Error, ItemId, Result, UserId, time::now_ms};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use utoipa::ToSchema;

use crate::syncplay::TitleCheck;

pub const MAX_ROOMS: usize = 32;
pub const MAX_MEMBERS: usize = 20;
/// The largest signalling message passed on (an audio-only SDP is 1–3 KiB).
pub const MAX_SIGNAL_BYTES: usize = 12 * 1024;
/// The highest score a song can give (as in UltraStar).
pub const MAX_SCORE: u32 = 10_000;
/// Codes avoid letters and digits that look alike (0/O, 1/I/L).
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 5;
/// A member whose socket has been gone this long leaves the room.
const GONE_AFTER_MS: i64 = 120_000;
/// A room nobody has touched for this long ends.
const IDLE_ROOM_MS: i64 = 6 * 3600 * 1000;

/// The song's position as the host last reported it, stamped with server time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeClock {
    pub item_id: ItemId,
    pub position_ms: i64,
    pub playing: bool,
    /// Server time (ms since 1970) when `position_ms` was true.
    pub at_ms: i64,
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
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeRoom {
    pub code: String,
    pub title: String,
    pub clock: KaraokeClock,
    pub members: Vec<KaraokeMember>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeMembership {
    pub member_id: String,
    pub room: KaraokeRoom,
}

/// What a member's device sends.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum KaraokeClientMessage {
    /// For the clock offset: answered with `pong`.
    #[serde(rename_all = "camelCase")]
    Ping { t: f64 },
    /// The host's song position (others are ignored). A new `itemId` starts a new song and
    /// sets every score back to 0.
    #[serde(rename_all = "camelCase")]
    Clock { item_id: ItemId, position_ms: i64, playing: bool },
    /// The member starts or stops singing, with a name and a part.
    #[serde(rename_all = "camelCase")]
    Singer { name: String, singing: bool, voice: u8 },
    /// The singer's points so far in this song.
    #[serde(rename_all = "camelCase")]
    Score { score: u32 },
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
    user: UserId,
    name: String,
    singing: bool,
    voice: u8,
    score: u32,
    connection: Option<(u64, mpsc::Sender<KaraokeServerMessage>)>,
    disconnected_at: Option<i64>,
}

struct Room {
    code: String,
    title: String,
    host: String,
    clock: KaraokeClock,
    members: Vec<Member>,
    touched_at: i64,
}

impl Room {
    fn view(&self) -> KaraokeRoom {
        KaraokeRoom {
            code: self.code.clone(),
            title: self.title.clone(),
            clock: self.clock,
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
                })
                .collect(),
        }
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
    sequence: Arc<AtomicU64>,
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

/// Codes are typed by people: any case, spaces and dashes ignored.
pub fn normalise_code(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(40).collect()
}

impl KaraokeService {
    pub fn new(titles: TitleCheck) -> Self {
        Self {
            rooms: Arc::new(Mutex::new(HashMap::new())),
            titles,
            sequence: Arc::new(AtomicU64::new(1)),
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
        let title = (self.titles)(actor.clone(), item).await?;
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
            user: actor.user_id,
            name: clean_name(user_name),
            singing: false,
            voice: 0,
            score: 0,
            connection: None,
            disconnected_at: Some(now),
        };
        let room = Room {
            code: code.clone(),
            title,
            host: member.id.clone(),
            clock: KaraokeClock {
                item_id: item,
                position_ms: position_ms.max(0),
                playing: false,
                at_ms: now,
            },
            members: vec![member],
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
        (self.titles)(actor.clone(), view.clock.item_id).await.map_err(|_| Error::NotFound)?;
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
        let item = self.lock()?.get(&code).map(|r| r.clock.item_id).ok_or(Error::NotFound)?;
        (self.titles)(actor.clone(), item).await.map_err(|_| Error::NotFound)?;
        let mut rooms = self.lock()?;
        let room = rooms.get_mut(&code).ok_or(Error::NotFound)?;
        if room.members.len() >= MAX_MEMBERS {
            return Err(Error::Conflict("this karaoke room is full".into()));
        }
        let now = now_ms();
        let member = Member {
            id: new_member_id(),
            user: actor.user_id,
            name: clean_name(user_name),
            singing: false,
            voice: 0,
            score: 0,
            connection: None,
            disconnected_at: Some(now),
        };
        let member_id = member.id.clone();
        room.members.push(member);
        room.touched_at = now;
        room.broadcast();
        Ok(KaraokeMembership { member_id, room: room.view() })
    }

    fn check_member<'a>(room: &'a mut Room, actor: &Actor, member: &str) -> Result<&'a mut Member> {
        room.members
            .iter_mut()
            .find(|m| m.id == member && (m.user == actor.user_id || actor.is_admin))
            .ok_or(Error::NotFound)
    }

    /// Leaves a room; when the host leaves, the room ends.
    pub fn leave(&self, actor: &Actor, code: &str, member: &str) -> Result<()> {
        let code = normalise_code(code);
        let mut rooms = self.lock()?;
        let room = rooms.get_mut(&code).ok_or(Error::NotFound)?;
        Self::check_member(room, actor, member)?;
        if room.host == member {
            let room = rooms.remove(&code).ok_or(Error::NotFound)?;
            room.send_all(&KaraokeServerMessage::Left { reason: "The room was closed.".into() });
            return Ok(());
        }
        if let Some(index) = room.members.iter().position(|m| m.id == member) {
            let gone = room.members.remove(index);
            if let Some((_, tx)) = gone.connection {
                let _ =
                    tx.try_send(KaraokeServerMessage::Left { reason: "You left the room.".into() });
            }
        }
        room.broadcast();
        Ok(())
    }

    /// Opens a member's socket; a newer one replaces an older one.
    pub fn connect(&self, actor: &Actor, code: &str, member: &str) -> Result<KaraokeConnection> {
        let code = normalise_code(code);
        let mut rooms = self.lock()?;
        let room = rooms.get_mut(&code).ok_or(Error::NotFound)?;
        let (tx, messages) = mpsc::channel(64);
        let generation = self.sequence.fetch_add(1, Ordering::Relaxed);
        {
            let me = Self::check_member(room, actor, member)?;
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
        actor: &Actor,
        code: &str,
        member: &str,
        message: KaraokeClientMessage,
    ) -> Result<()> {
        let code = normalise_code(code);
        // A new song must be one the host may see; check before taking the lock.
        if let KaraokeClientMessage::Clock { item_id, .. } = &message {
            let current = {
                let rooms = self.lock()?;
                let room = rooms.get(&code).ok_or(Error::NotFound)?;
                (room.host == member).then_some(room.clock.item_id)
            };
            if current.is_some_and(|c| c != *item_id) {
                let title = (self.titles)(actor.clone(), *item_id).await?;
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
        let me = Self::check_member(room, actor, member)?;
        match message {
            KaraokeClientMessage::Ping { t } => {
                if let Some((_, tx)) = &me.connection {
                    let _ = tx.try_send(KaraokeServerMessage::Pong { t, server_ms: now });
                }
                return Ok(());
            }
            KaraokeClientMessage::Singer { name, singing, voice } => {
                let name = clean_name(&name);
                if !name.is_empty() {
                    me.name = name;
                }
                me.singing = singing;
                me.voice = voice.min(1);
            }
            KaraokeClientMessage::Score { score } => {
                me.score = score.min(MAX_SCORE);
            }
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
            KaraokeClientMessage::Clock { item_id, position_ms, playing } => {
                if !is_host {
                    return Err(Error::Forbidden);
                }
                let new_song = room.clock.item_id != item_id;
                room.clock =
                    KaraokeClock { item_id, position_ms: position_ms.max(0), playing, at_ms: now };
                room.touched_at = now;
                if new_song {
                    for m in &mut room.members {
                        m.score = 0;
                    }
                    room.broadcast();
                } else {
                    room.send_all(&KaraokeServerMessage::Clock { clock: room.clock });
                }
                return Ok(());
            }
        }
        room.touched_at = now;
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

    fn service() -> KaraokeService {
        // User 3 may not see song 99.
        KaraokeService::new(Arc::new(|actor: Actor, item: ItemId| {
            Box::pin(async move {
                if actor.user_id == UserId(3) && item == ItemId(99) {
                    Err(Error::NotFound)
                } else {
                    Ok(format!("Song {}", item.0))
                }
            })
        }))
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
        let mut host_socket = karaoke.connect(&actor(1), &code, &host.member_id).unwrap();
        let mut phone_socket = karaoke.connect(&actor(2), &code, &phone.member_id).unwrap();
        drain(&mut host_socket);
        drain(&mut phone_socket);

        karaoke
            .handle(
                &actor(1),
                &code,
                &host.member_id,
                KaraokeClientMessage::Clock {
                    item_id: ItemId(5),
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
                &actor(2),
                &code,
                &phone.member_id,
                KaraokeClientMessage::Clock { item_id: ItemId(5), position_ms: 0, playing: false },
            )
            .await;
        assert!(matches!(refused, Err(Error::Forbidden)));

        karaoke
            .handle(
                &actor(2),
                &code,
                &phone.member_id,
                KaraokeClientMessage::Singer { name: "Ann\u{7}".into(), singing: true, voice: 4 },
            )
            .await
            .unwrap();
        karaoke
            .handle(
                &actor(2),
                &code,
                &phone.member_id,
                KaraokeClientMessage::Score { score: 99_999 },
            )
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
                &actor(1),
                &code,
                &host.member_id,
                KaraokeClientMessage::Clock { item_id: ItemId(6), position_ms: 0, playing: true },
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
            .handle(&actor(2), &code, &phone.member_id, KaraokeClientMessage::Ping { t: 1.5 })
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
        assert!(karaoke.connect(&actor(2), &code, &host.member_id).is_err());
    }

    #[tokio::test]
    async fn the_room_ends_when_the_host_leaves() {
        let karaoke = service();
        let host = karaoke.create(&actor(1), "TV", ItemId(5), 0).await.unwrap();
        let code = host.room.code.clone();
        let phone = karaoke.join(&actor(2), "Ann", &code).await.unwrap();
        let mut phone_socket = karaoke.connect(&actor(2), &code, &phone.member_id).unwrap();
        drain(&mut phone_socket);
        karaoke.leave(&actor(1), &code, &host.member_id).unwrap();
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
        let mut tv = karaoke.connect(&actor(1), &code, &host.member_id).unwrap();
        let mut bo_socket = karaoke.connect(&actor(3), &code, &bo.member_id).unwrap();
        drain(&mut tv);
        drain(&mut bo_socket);
        let offer = serde_json::json!({"sdp": {"type": "offer", "sdp": "v=0"}});
        karaoke
            .handle(
                &actor(2),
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
                &actor(2),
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
                &actor(2),
                &code,
                &ann.member_id,
                KaraokeClientMessage::Signal { to: host.member_id.clone(), data: huge },
            )
            .await;
        assert!(refused.is_err());
    }
}
