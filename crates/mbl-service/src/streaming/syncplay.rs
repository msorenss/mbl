//! Watching together: several people play the same title in step, each through their own
//! playback session. Only the position and play/pause are shared (like Jellyfin's SyncPlay).
//!
//! Groups live in memory. Every member has one WebSocket; the server keeps the group's
//! state (`waiting`, `paused` or `playing` at a position and a server time) and tells every
//! member when it changes. Members report when they are ready at a position, when they
//! buffer and when the title ended.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mbl_core::{Actor, Error, ItemId, Result, UserId, time::now_ms};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use utoipa::ToSchema;

/// At most this many groups at a time.
pub const MAX_GROUPS: usize = 64;
/// At most this many members in a group.
pub const MAX_MEMBERS: usize = 16;
/// At most this many titles in a group's queue.
pub const MAX_QUEUE: usize = 500;
/// How long the group waits for members to be ready after play or seek.
const READY_WAIT_MS: i64 = 8_000;
/// How long the group waits for a member that buffers.
const BUFFER_WAIT_MS: i64 = 15_000;
/// Playing starts this long after everyone is ready, so every member starts together.
const START_DELAY_MS: i64 = 500;
/// A waiting group also waits this long for a member whose socket is gone: a player opens a new
/// one for every title.
const BACK_WITHIN_MS: i64 = 5_000;
/// A member whose socket has been gone this long leaves the group.
const GONE_AFTER_MS: i64 = 60_000;
/// A group nobody has touched for this long ends.
const IDLE_GROUP_MS: i64 = 12 * 3600 * 1000;

/// Looks up a title for someone and returns its name, or an error when they may not see it.
pub type TitleCheck = Arc<
    dyn Fn(Actor, ItemId) -> Pin<Box<dyn Future<Output = Result<String>> + Send>> + Send + Sync,
>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum GroupState {
    /// Waiting for every member to be ready at `positionMs`.
    Waiting,
    Paused,
    Playing,
}

/// A member as the others see it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchMember {
    pub id: String,
    pub name: String,
    pub is_host: bool,
    pub connected: bool,
    /// Ready at the group's position (meaningful while the group waits).
    pub ready: bool,
    pub buffering: bool,
    /// Fell behind and catches up on its own; the group does not wait for it.
    pub lagging: bool,
}

/// The whole group, sent to members whenever it changes.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchGroup {
    pub id: String,
    pub name: String,
    pub host_user_id: i64,
    pub host_name: String,
    pub only_host_controls: bool,
    pub queue: Vec<ItemId>,
    pub index: usize,
    pub item_id: ItemId,
    pub item_title: String,
    pub state: GroupState,
    /// Position at server time `at` (ms since the epoch). While playing the position moves on
    /// from there; `at` may lie a little in the future when playing is about to start.
    pub position_ms: i64,
    pub at: i64,
    /// Set when the queue has been played to its end.
    pub finished: bool,
    pub members: Vec<WatchMember>,
    /// Why the state last changed ("play", "pause", "seek", "buffering", "ready", "next",
    /// "join", "leave", "timeout", "queue") and by whom.
    pub reason: String,
    pub by: Option<String>,
}

/// A group in the list of groups one may join.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchGroupSummary {
    pub id: String,
    pub name: String,
    pub host_name: String,
    pub item_id: ItemId,
    pub item_title: String,
    pub state: GroupState,
    pub position_ms: i64,
    pub members: usize,
}

/// What a member's socket sends.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WatchClientMessage {
    /// Clock check; answered with `pong`.
    #[serde(rename_all = "camelCase")]
    Ping { client_time: f64 },
    /// Loaded and standing at `positionMs` of `itemId`, able to play.
    #[serde(rename_all = "camelCase")]
    Ready { item_id: ItemId, position_ms: i64 },
    #[serde(rename_all = "camelCase")]
    Buffering { item_id: ItemId, position_ms: i64 },
    /// Start playing, from `positionMs` or where the group is.
    #[serde(rename_all = "camelCase")]
    Play { position_ms: Option<i64> },
    #[serde(rename_all = "camelCase")]
    Pause { position_ms: Option<i64> },
    #[serde(rename_all = "camelCase")]
    Seek { position_ms: i64 },
    /// The title played to its end on this member.
    #[serde(rename_all = "camelCase")]
    Ended { item_id: ItemId },
}

/// What the server sends to a member.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WatchServerMessage {
    #[serde(rename_all = "camelCase")]
    Pong {
        client_time: f64,
        server_time: i64,
    },
    State {
        group: Box<WatchGroup>,
    },
    /// This member is no longer in the group.
    Left {
        reason: String,
    },
    /// A request this member made was refused.
    Error {
        message: String,
    },
}

/// Answer to joining or creating a group.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchMembership {
    pub member_id: String,
    pub group: WatchGroup,
}

struct Member {
    id: String,
    actor: Actor,
    name: String,
    joined_at: i64,
    connection: Option<(u64, mpsc::Sender<WatchServerMessage>)>,
    disconnected_at: Option<i64>,
    ready: bool,
    buffering: bool,
    lagging: bool,
}

impl Member {
    fn connected(&self) -> bool {
        self.connection.as_ref().is_some_and(|(_, tx)| !tx.is_closed())
    }
}

struct Group {
    id: String,
    name: String,
    host: UserId,
    host_name: String,
    only_host_controls: bool,
    queue: Vec<ItemId>,
    index: usize,
    item_title: String,
    state: GroupState,
    position_ms: i64,
    at: i64,
    /// While waiting: play once everyone is ready.
    resume: bool,
    wait_until: i64,
    finished: bool,
    members: Vec<Member>,
    reason: String,
    by: Option<String>,
    touched_at: i64,
}

impl Group {
    fn item(&self) -> ItemId {
        self.queue[self.index]
    }

    /// Where the group is now.
    fn position(&self, now: i64) -> i64 {
        match self.state {
            GroupState::Playing => self.position_ms + (now - self.at).max(0),
            _ => self.position_ms,
        }
    }

    fn view(&self) -> WatchGroup {
        WatchGroup {
            id: self.id.clone(),
            name: self.name.clone(),
            host_user_id: self.host.0,
            host_name: self.host_name.clone(),
            only_host_controls: self.only_host_controls,
            queue: self.queue.clone(),
            index: self.index,
            item_id: self.item(),
            item_title: self.item_title.clone(),
            state: self.state,
            position_ms: self.position_ms,
            at: self.at,
            finished: self.finished,
            members: self
                .members
                .iter()
                .map(|m| WatchMember {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    is_host: m.actor.user_id == self.host,
                    connected: m.connected(),
                    ready: m.ready,
                    buffering: m.buffering,
                    lagging: m.lagging,
                })
                .collect(),
            reason: self.reason.clone(),
            by: self.by.clone(),
        }
    }

    fn summary(&self, now: i64) -> WatchGroupSummary {
        WatchGroupSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            host_name: self.host_name.clone(),
            item_id: self.item(),
            item_title: self.item_title.clone(),
            state: self.state,
            position_ms: self.position(now),
            members: self.members.len(),
        }
    }

    fn broadcast(&mut self) {
        let message = WatchServerMessage::State { group: Box::new(self.view()) };
        for member in &mut self.members {
            if let Some((_, tx)) = &member.connection
                && tx.try_send(message.clone()).is_err()
            {
                // A member that cannot keep up gets the next state; closed sockets are
                // noticed when their lease drops.
                tracing::debug!(member = %member.id, "watch-together member missed a state");
            }
        }
    }

    fn send_to(&self, member_id: &str, message: WatchServerMessage) {
        if let Some((_, tx)) =
            self.members.iter().find(|m| m.id == member_id).and_then(|m| m.connection.as_ref())
        {
            let _ = tx.try_send(message);
        }
    }

    /// Members the group waits for: not lagging, and connected or gone only for a moment.
    fn waits_for(member: &Member, now: i64) -> bool {
        !member.lagging
            && (member.connected()
                || member.disconnected_at.is_some_and(|at| now - at < BACK_WITHIN_MS))
    }

    /// Wait at `position` until everyone is ready; then play if `resume`.
    fn wait_at(&mut self, now: i64, position: i64, resume: bool, wait_ms: i64) {
        self.state = GroupState::Waiting;
        self.position_ms = position.max(0);
        self.at = now;
        self.resume = resume;
        self.wait_until = now + wait_ms;
        for member in &mut self.members {
            member.ready = false;
            member.lagging = false;
        }
    }

    /// Leaves `waiting` when every member it waits for is ready. With nobody connected there is
    /// nobody to play for, so the group stays where it is.
    fn settle(&mut self, now: i64) {
        if self.state != GroupState::Waiting {
            return;
        }
        if !self.members.iter().any(Member::connected)
            || !self.members.iter().filter(|m| Self::waits_for(m, now)).all(|m| m.ready)
        {
            return;
        }
        if self.resume {
            self.state = GroupState::Playing;
            self.at = now + START_DELAY_MS;
        } else {
            self.state = GroupState::Paused;
            self.at = now;
        }
    }

    fn controls(&self, member: &Member) -> bool {
        !self.only_host_controls || member.actor.user_id == self.host || member.actor.is_admin
    }
}

struct Inner {
    groups: HashMap<String, Group>,
}

/// A member's socket. Dropping it marks the member as disconnected (unless a newer socket
/// replaced it).
pub struct WatchConnection {
    pub messages: mpsc::Receiver<WatchServerMessage>,
    service: SyncPlayService,
    group: String,
    member: String,
    generation: u64,
}

impl Drop for WatchConnection {
    fn drop(&mut self) {
        self.service.disconnected(&self.group, &self.member, self.generation);
    }
}

#[derive(Clone)]
pub struct SyncPlayService {
    inner: Arc<Mutex<Inner>>,
    titles: TitleCheck,
    sequence: Arc<AtomicU64>,
}

impl std::fmt::Debug for SyncPlayService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let groups = self.inner.lock().map(|i| i.groups.len()).unwrap_or(0);
        f.debug_struct("SyncPlayService").field("groups", &groups).finish()
    }
}

fn random_id() -> String {
    let mut bytes = [0u8; 12];
    if aws_lc_rs::rand::fill(&mut bytes).is_err() {
        // aws-lc's generator does not fail in practice; fall back to the clock.
        bytes[..8].copy_from_slice(&now_ms().to_le_bytes());
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(80).collect()
}

impl SyncPlayService {
    pub fn new(titles: TitleCheck) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner { groups: HashMap::new() })),
            titles,
            sequence: Arc::new(AtomicU64::new(1)),
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Inner>> {
        self.inner.lock().map_err(|_| Error::Unavailable("watch-together is unavailable".into()))
    }

    async fn title_for(&self, actor: &Actor, item: ItemId) -> Result<String> {
        (self.titles)(actor.clone(), item).await
    }

    /// Groups whose current title `actor` may see.
    pub async fn list(&self, actor: &Actor) -> Result<Vec<WatchGroupSummary>> {
        let now = now_ms();
        let groups: Vec<WatchGroupSummary> =
            self.lock()?.groups.values().map(|g| g.summary(now)).collect();
        let mut visible = Vec::new();
        for group in groups {
            if self.title_for(actor, group.item_id).await.is_ok() {
                visible.push(group);
            }
        }
        visible.sort_by_key(|g| g.name.to_lowercase());
        Ok(visible)
    }

    /// One group, for someone who may see its title.
    pub async fn get(&self, actor: &Actor, id: &str) -> Result<WatchGroup> {
        let view = self.lock()?.groups.get(id).map(Group::view).ok_or(Error::NotFound)?;
        self.title_for(actor, view.item_id).await.map_err(|_| Error::NotFound)?;
        Ok(view)
    }

    /// Starts a group with `actor` as host and first member.
    #[allow(clippy::too_many_arguments)]
    pub async fn create(
        &self,
        actor: &Actor,
        user_name: &str,
        name: &str,
        queue: Vec<ItemId>,
        index: usize,
        start_ms: i64,
        only_host_controls: bool,
    ) -> Result<WatchMembership> {
        let (queue, index) = Self::check_queue(queue, index)?;
        let mut title = String::new();
        for (i, item) in queue.iter().enumerate() {
            let found = self.title_for(actor, *item).await?;
            if i == index {
                title = found;
            }
        }
        let now = now_ms();
        let user_name = clean_name(user_name);
        let name = match clean_name(name) {
            n if n.is_empty() => format!("{user_name} · {title}"),
            n => n,
        };
        let mut inner = self.lock()?;
        inner.groups.retain(|_, g| !g.members.is_empty());
        if inner.groups.len() >= MAX_GROUPS {
            return Err(Error::Conflict("too many watch-together groups; try again later".into()));
        }
        let member = Member {
            id: random_id(),
            actor: actor.clone(),
            name: user_name.clone(),
            joined_at: now,
            connection: None,
            disconnected_at: Some(now),
            ready: false,
            buffering: false,
            lagging: false,
        };
        let member_id = member.id.clone();
        let mut group = Group {
            id: random_id(),
            name,
            host: actor.user_id,
            host_name: user_name.clone(),
            only_host_controls,
            queue,
            index,
            item_title: title,
            state: GroupState::Paused,
            position_ms: start_ms.max(0),
            at: now,
            resume: false,
            wait_until: now,
            finished: false,
            members: vec![member],
            reason: "join".into(),
            by: Some(user_name),
            touched_at: now,
        };
        // The host starts it: wait for the host's player, then play.
        group.wait_at(now, start_ms, true, READY_WAIT_MS);
        group.reason = "play".into();
        let view = group.view();
        inner.groups.insert(group.id.clone(), group);
        Ok(WatchMembership { member_id, group: view })
    }

    fn check_queue(queue: Vec<ItemId>, index: usize) -> Result<(Vec<ItemId>, usize)> {
        if queue.is_empty() || queue.len() > MAX_QUEUE {
            return Err(Error::Validation(format!("the queue needs 1–{MAX_QUEUE} titles")));
        }
        if index >= queue.len() {
            return Err(Error::Validation("index is outside the queue".into()));
        }
        Ok((queue, index))
    }

    /// Joins a group. The group's other members see the new member as lagging until its
    /// player reports ready.
    pub async fn join(&self, actor: &Actor, user_name: &str, id: &str) -> Result<WatchMembership> {
        let item = self.lock()?.groups.get(id).map(Group::item).ok_or(Error::NotFound)?;
        self.title_for(actor, item).await.map_err(|_| Error::NotFound)?;
        let now = now_ms();
        let mut inner = self.lock()?;
        let group = inner.groups.get_mut(id).ok_or(Error::NotFound)?;
        if group.members.len() >= MAX_MEMBERS {
            return Err(Error::Conflict(format!("a group has at most {MAX_MEMBERS} members")));
        }
        let name = clean_name(user_name);
        let member = Member {
            id: random_id(),
            actor: actor.clone(),
            name: name.clone(),
            joined_at: now,
            connection: None,
            disconnected_at: Some(now),
            ready: false,
            buffering: false,
            lagging: true,
        };
        let member_id = member.id.clone();
        group.members.push(member);
        group.reason = "join".into();
        group.by = Some(name);
        group.touched_at = now;
        group.broadcast();
        Ok(WatchMembership { member_id, group: group.view() })
    }

    fn find_member<'a>(group: &'a Group, actor: &Actor, member: &str) -> Result<&'a Member> {
        group
            .members
            .iter()
            .find(|m| m.id == member && m.actor.user_id == actor.user_id)
            .ok_or(Error::NotFound)
    }

    /// Leaves a group. The last member to leave ends it.
    pub fn leave(&self, actor: &Actor, id: &str, member: &str) -> Result<()> {
        let mut inner = self.lock()?;
        let group = inner.groups.get_mut(id).ok_or(Error::NotFound)?;
        Self::find_member(group, actor, member)?;
        Self::remove_member(group, member, "You left the group.");
        if group.members.is_empty() {
            inner.groups.remove(id);
        }
        Ok(())
    }

    fn remove_member(group: &mut Group, member: &str, reason: &str) {
        let Some(pos) = group.members.iter().position(|m| m.id == member) else { return };
        let gone = group.members.remove(pos);
        if let Some((_, tx)) = &gone.connection {
            let _ = tx.try_send(WatchServerMessage::Left { reason: reason.into() });
        }
        // A host who leaves hands the group to the member who joined first.
        if gone.actor.user_id == group.host
            && !group.members.iter().any(|m| m.actor.user_id == group.host)
            && let Some(next) = group.members.iter().min_by_key(|m| m.joined_at)
        {
            group.host = next.actor.user_id;
            group.host_name = next.name.clone();
        }
        group.reason = "leave".into();
        group.by = Some(gone.name);
        let now = now_ms();
        group.settle(now);
        group.broadcast();
    }

    /// Ends a group (its host or an admin).
    pub fn end(&self, actor: &Actor, id: &str) -> Result<()> {
        let mut inner = self.lock()?;
        let group = inner.groups.get(id).ok_or(Error::NotFound)?;
        if group.host != actor.user_id && !actor.is_admin {
            if group.members.iter().any(|m| m.actor.user_id == actor.user_id) {
                return Err(Error::Forbidden);
            }
            return Err(Error::NotFound);
        }
        let group = inner.groups.remove(id).ok_or(Error::NotFound)?;
        for member in &group.members {
            if let Some((_, tx)) = &member.connection {
                let _ = tx.try_send(WatchServerMessage::Left {
                    reason: "The group was ended by its host.".into(),
                });
            }
        }
        Ok(())
    }

    /// Changes who may control playback (host or admin).
    pub fn set_settings(&self, actor: &Actor, id: &str, only_host_controls: bool) -> Result<()> {
        let mut inner = self.lock()?;
        let group = inner.groups.get_mut(id).ok_or(Error::NotFound)?;
        if group.host != actor.user_id && !actor.is_admin {
            return Err(Error::Forbidden);
        }
        group.only_host_controls = only_host_controls;
        group.reason = "settings".into();
        group.broadcast();
        Ok(())
    }

    /// Replaces the queue (any member who may control playback). Members who may not see the
    /// new title leave the group.
    pub async fn set_queue(
        &self,
        actor: &Actor,
        id: &str,
        member: &str,
        queue: Vec<ItemId>,
        index: usize,
        start_ms: i64,
    ) -> Result<WatchGroup> {
        let (queue, index) = Self::check_queue(queue, index)?;
        {
            let inner = self.lock()?;
            let group = inner.groups.get(id).ok_or(Error::NotFound)?;
            let me = Self::find_member(group, actor, member)?;
            if !group.controls(me) {
                return Err(Error::Forbidden);
            }
        }
        let mut title = String::new();
        for (i, item) in queue.iter().enumerate() {
            let found = self.title_for(actor, *item).await?;
            if i == index {
                title = found;
            }
        }
        let item = queue[index];
        let refused = self.members_who_cannot_see(id, item).await?;
        let now = now_ms();
        let mut inner = self.lock()?;
        let group = inner.groups.get_mut(id).ok_or(Error::NotFound)?;
        let by = Self::find_member(group, actor, member)?.name.clone();
        for gone in refused {
            Self::remove_member(group, &gone, "The group moved to a title you cannot watch.");
        }
        group.queue = queue;
        group.index = index;
        group.item_title = title;
        group.finished = false;
        group.wait_at(now, start_ms, true, READY_WAIT_MS);
        group.reason = "queue".into();
        group.by = Some(by);
        group.touched_at = now;
        group.broadcast();
        Ok(group.view())
    }

    async fn members_who_cannot_see(&self, id: &str, item: ItemId) -> Result<Vec<String>> {
        let members: Vec<(String, Actor)> = self
            .lock()?
            .groups
            .get(id)
            .ok_or(Error::NotFound)?
            .members
            .iter()
            .map(|m| (m.id.clone(), m.actor.clone()))
            .collect();
        let mut refused = Vec::new();
        for (member, actor) in members {
            if self.title_for(&actor, item).await.is_err() {
                refused.push(member);
            }
        }
        Ok(refused)
    }

    /// Opens a member's socket. A newer socket replaces an older one.
    pub fn connect(&self, actor: &Actor, id: &str, member: &str) -> Result<WatchConnection> {
        let mut inner = self.lock()?;
        let group = inner.groups.get_mut(id).ok_or(Error::NotFound)?;
        Self::find_member(group, actor, member)?;
        let (tx, messages) = mpsc::channel(32);
        let generation = self.sequence.fetch_add(1, Ordering::Relaxed);
        let view = {
            let me = group.members.iter_mut().find(|m| m.id == member).ok_or(Error::NotFound)?;
            if let Some((_, old)) = me.connection.take() {
                let _ = old.try_send(WatchServerMessage::Left {
                    reason: "This group was opened somewhere else.".into(),
                });
            }
            me.connection = Some((generation, tx.clone()));
            me.disconnected_at = None;
            group.view()
        };
        let _ = tx.try_send(WatchServerMessage::State { group: Box::new(view) });
        Ok(WatchConnection {
            messages,
            service: self.clone(),
            group: id.to_owned(),
            member: member.to_owned(),
            generation,
        })
    }

    fn disconnected(&self, id: &str, member: &str, generation: u64) {
        let Ok(mut inner) = self.inner.lock() else { return };
        let Some(group) = inner.groups.get_mut(id) else { return };
        let Some(me) = group.members.iter_mut().find(|m| m.id == member) else { return };
        if me.connection.as_ref().is_none_or(|(g, _)| *g != generation) {
            return;
        }
        me.connection = None;
        me.disconnected_at = Some(now_ms());
        me.ready = false;
        me.buffering = false;
        group.settle(now_ms());
        group.broadcast();
    }

    /// Handles one message from a member's socket.
    pub async fn handle(
        &self,
        actor: &Actor,
        id: &str,
        member: &str,
        message: WatchClientMessage,
    ) -> Result<()> {
        let now = now_ms();
        let advanced = {
            let mut inner = self.lock()?;
            let group = inner.groups.get_mut(id).ok_or(Error::NotFound)?;
            let me = Self::find_member(group, actor, member)?;
            let name = me.name.clone();
            let controls = group.controls(me);
            group.touched_at = now;
            match message {
                WatchClientMessage::Ping { client_time } => {
                    group.send_to(
                        member,
                        WatchServerMessage::Pong { client_time, server_time: now_ms() },
                    );
                    return Ok(());
                }
                WatchClientMessage::Ready { item_id, .. } => {
                    if item_id != group.item() {
                        return Ok(());
                    }
                    // A member marked as catching up that says it is ready again (also while
                    // the group plays) is in step: the others are told.
                    let mut caught_up = false;
                    if let Some(me) = group.members.iter_mut().find(|m| m.id == member) {
                        caught_up = me.lagging || me.buffering;
                        me.ready = true;
                        me.buffering = false;
                        me.lagging = false;
                    }
                    let before = group.state;
                    group.settle(now);
                    group.reason = "ready".into();
                    group.by = Some(name);
                    if before != group.state || group.state == GroupState::Waiting || caught_up {
                        group.broadcast();
                    }
                    false
                }
                WatchClientMessage::Buffering { item_id, .. } => {
                    if item_id != group.item() {
                        return Ok(());
                    }
                    let lagging = group.members.iter().any(|m| m.id == member && m.lagging);
                    if let Some(me) = group.members.iter_mut().find(|m| m.id == member) {
                        me.buffering = true;
                        me.ready = false;
                    }
                    // A member catching up on its own does not hold the others.
                    if group.state == GroupState::Playing && !lagging {
                        let position = group.position(now);
                        group.wait_at(now, position, true, BUFFER_WAIT_MS);
                        group.reason = "buffering".into();
                        group.by = Some(name);
                        group.broadcast();
                    }
                    false
                }
                WatchClientMessage::Play { position_ms } => {
                    if !controls {
                        group.send_to(member, refused());
                        return Ok(());
                    }
                    let position = position_ms.unwrap_or_else(|| group.position(now));
                    group.finished = false;
                    group.wait_at(now, position, true, READY_WAIT_MS);
                    group.reason = "play".into();
                    group.by = Some(name);
                    group.broadcast();
                    false
                }
                WatchClientMessage::Pause { position_ms } => {
                    if !controls {
                        group.send_to(member, refused());
                        return Ok(());
                    }
                    let position = position_ms.unwrap_or_else(|| group.position(now)).max(0);
                    group.state = GroupState::Paused;
                    group.position_ms = position;
                    group.at = now;
                    group.resume = false;
                    group.reason = "pause".into();
                    group.by = Some(name);
                    group.broadcast();
                    false
                }
                WatchClientMessage::Seek { position_ms } => {
                    if !controls {
                        group.send_to(member, refused());
                        return Ok(());
                    }
                    let resume = match group.state {
                        GroupState::Playing => true,
                        GroupState::Waiting => group.resume,
                        GroupState::Paused => false,
                    };
                    group.finished = false;
                    group.wait_at(now, position_ms, resume, READY_WAIT_MS);
                    group.reason = "seek".into();
                    group.by = Some(name);
                    group.broadcast();
                    false
                }
                WatchClientMessage::Ended { item_id } => {
                    if item_id != group.item() || group.finished {
                        return Ok(());
                    }
                    if group.index + 1 < group.queue.len() {
                        true
                    } else {
                        group.state = GroupState::Paused;
                        group.position_ms = group.position(now);
                        group.at = now;
                        group.resume = false;
                        group.finished = true;
                        group.reason = "ended".into();
                        group.by = Some(name);
                        group.broadcast();
                        false
                    }
                }
            }
        };
        if advanced {
            self.advance(id, member, now).await?;
        }
        Ok(())
    }

    /// Moves the group to the next title of its queue.
    async fn advance(&self, id: &str, member: &str, now: i64) -> Result<()> {
        let (next, index, host_actor) = {
            let inner = self.lock()?;
            let group = inner.groups.get(id).ok_or(Error::NotFound)?;
            let host = group
                .members
                .iter()
                .find(|m| m.actor.user_id == group.host)
                .or_else(|| group.members.first())
                .map(|m| m.actor.clone())
                .ok_or(Error::NotFound)?;
            (group.queue[group.index + 1], group.index + 1, host)
        };
        let title = self.title_for(&host_actor, next).await.unwrap_or_default();
        let refused = self.members_who_cannot_see(id, next).await?;
        let mut inner = self.lock()?;
        let group = inner.groups.get_mut(id).ok_or(Error::NotFound)?;
        // Another member's `ended` may have moved the group already.
        if group.index + 1 != index {
            return Ok(());
        }
        let by = group.members.iter().find(|m| m.id == member).map(|m| m.name.clone());
        for gone in refused {
            Self::remove_member(group, &gone, "The group moved to a title you cannot watch.");
        }
        group.index = index;
        group.item_title = title;
        group.wait_at(now, 0, true, READY_WAIT_MS);
        group.reason = "next".into();
        group.by = by;
        group.broadcast();
        if group.members.is_empty() {
            inner.groups.remove(id);
        }
        Ok(())
    }

    /// Time-outs: members not ready in time fall behind; members gone for a minute leave;
    /// idle and empty groups end. Run about twice a second.
    pub fn tick(&self) {
        let now = now_ms();
        let Ok(mut inner) = self.inner.lock() else { return };
        for group in inner.groups.values_mut() {
            let gone: Vec<String> = group
                .members
                .iter()
                .filter(|m| m.disconnected_at.is_some_and(|at| now - at >= GONE_AFTER_MS))
                .map(|m| m.id.clone())
                .collect();
            for member in gone {
                Self::remove_member(group, &member, "You were away for too long.");
            }
            if group.state == GroupState::Waiting && now < group.wait_until {
                // Someone who did not come back is no longer waited for.
                group.settle(now);
                if group.state != GroupState::Waiting {
                    group.broadcast();
                }
            } else if group.state == GroupState::Waiting {
                let mut changed = false;
                for member in &mut group.members {
                    if member.connection.is_some() && !member.ready && !member.lagging {
                        member.lagging = true;
                        changed = true;
                    }
                }
                let before = group.state;
                group.settle(now);
                if changed || before != group.state {
                    group.reason = "timeout".into();
                    group.by = None;
                    group.broadcast();
                }
            }
        }
        inner.groups.retain(|_, g| !g.members.is_empty() && now - g.touched_at < IDLE_GROUP_MS);
    }

    /// Whether `user`'s session still exists is checked by the socket; this tells whether the
    /// member belongs to `user` at all.
    pub fn is_member(&self, user: UserId, id: &str, member: &str) -> bool {
        self.inner.lock().ok().is_some_and(|inner| {
            inner.groups.get(id).is_some_and(|g| {
                g.members.iter().any(|m| m.id == member && m.actor.user_id == user)
            })
        })
    }
}

fn refused() -> WatchServerMessage {
    WatchServerMessage::Error { message: "Only the host controls playback in this group.".into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Titles 1–9 are visible to everyone; 10 and above only to admins.
    fn service() -> SyncPlayService {
        SyncPlayService::new(Arc::new(|actor: Actor, item: ItemId| {
            Box::pin(async move {
                if item.0 < 10 || actor.is_admin {
                    Ok(format!("Title {}", item.0))
                } else {
                    Err(Error::NotFound)
                }
            })
        }))
    }

    fn state(rx: &mut mpsc::Receiver<WatchServerMessage>) -> WatchGroup {
        let mut last = None;
        while let Ok(message) = rx.try_recv() {
            if let WatchServerMessage::State { group } = message {
                last = Some(*group);
            }
        }
        last.expect("a state")
    }

    #[tokio::test]
    async fn everyone_waits_for_everyone_then_plays_together() {
        let service = service();
        let host = Actor::admin(UserId(1));
        let guest = Actor::user(UserId(2));
        let created = service
            .create(&host, "Anna", "", vec![ItemId(1), ItemId(2)], 0, 60_000, false)
            .await
            .unwrap();
        assert_eq!(created.group.name, "Anna · Title 1");
        assert_eq!(created.group.state, GroupState::Waiting);
        let id = created.group.id.clone();
        let mut a = service.connect(&host, &id, &created.member_id).unwrap();

        // Others see the group and may join; a stranger without the title does not.
        assert_eq!(service.list(&guest).await.unwrap().len(), 1);
        let joined = service.join(&guest, "Bo", &id).await.unwrap();
        let mut b = service.connect(&guest, &id, &joined.member_id).unwrap();
        assert!(service.connect(&host, &id, &joined.member_id).is_err());

        // The host is ready: the newcomer is lagging, so the group plays.
        let ready = WatchClientMessage::Ready { item_id: ItemId(1), position_ms: 60_000 };
        service.handle(&host, &id, &created.member_id, ready).await.unwrap();
        let group = state(&mut a.messages);
        assert_eq!(group.state, GroupState::Playing);
        assert!(group.at > now_ms());
        assert_eq!(group.position_ms, 60_000);

        // The guest seeks: everyone waits at the new position until both are ready.
        let seek = WatchClientMessage::Seek { position_ms: 90_000 };
        service.handle(&guest, &id, &joined.member_id, seek).await.unwrap();
        let group = state(&mut b.messages);
        assert_eq!((group.state, group.position_ms), (GroupState::Waiting, 90_000));
        let ready = WatchClientMessage::Ready { item_id: ItemId(1), position_ms: 90_000 };
        service.handle(&guest, &id, &joined.member_id, ready.clone()).await.unwrap();
        assert_eq!(state(&mut a.messages).state, GroupState::Waiting);
        service.handle(&host, &id, &created.member_id, ready).await.unwrap();
        assert_eq!(state(&mut b.messages).state, GroupState::Playing);

        // Buffering holds the group; pause and the host-only setting.
        let buffering = WatchClientMessage::Buffering { item_id: ItemId(1), position_ms: 91_000 };
        service.handle(&guest, &id, &joined.member_id, buffering).await.unwrap();
        let group = state(&mut a.messages);
        assert_eq!((group.state, group.reason.as_str()), (GroupState::Waiting, "buffering"));
        service.set_settings(&host, &id, true).unwrap();
        assert!(service.set_settings(&guest, &id, false).is_err());
        let pause = WatchClientMessage::Pause { position_ms: Some(1) };
        service.handle(&guest, &id, &joined.member_id, pause).await.unwrap();
        assert!(matches!(b.messages.try_recv(), Ok(WatchServerMessage::State { .. })));
        let refused = loop {
            match b.messages.try_recv() {
                Ok(WatchServerMessage::Error { message }) => break message,
                Ok(_) => continue,
                Err(_) => panic!("no refusal"),
            }
        };
        assert!(refused.contains("host"));

        // End of the first title moves everyone to the next one.
        let ended = WatchClientMessage::Ended { item_id: ItemId(1) };
        service.handle(&host, &id, &created.member_id, ended.clone()).await.unwrap();
        service.handle(&guest, &id, &joined.member_id, ended).await.unwrap();
        let group = state(&mut a.messages);
        assert_eq!((group.index, group.item_id, group.state), (1, ItemId(2), GroupState::Waiting));
        assert_eq!(group.item_title, "Title 2");
    }

    #[tokio::test]
    async fn members_who_cannot_see_a_title_leave_and_timeouts_drop_slow_members() {
        let service = service();
        let host = Actor::admin(UserId(1));
        let guest = Actor::user(UserId(2));
        let created =
            service.create(&host, "Anna", "Film", vec![ItemId(1)], 0, 0, false).await.unwrap();
        let id = created.group.id.clone();
        let joined = service.join(&guest, "Bo", &id).await.unwrap();
        let mut b = service.connect(&guest, &id, &joined.member_id).unwrap();
        // The guest may not pick a title it cannot see; the host may, and the guest leaves.
        assert!(
            service
                .set_queue(&guest, &id, &joined.member_id, vec![ItemId(12)], 0, 0)
                .await
                .is_err()
        );
        service.set_queue(&host, &id, &created.member_id, vec![ItemId(12)], 0, 0).await.unwrap();
        let left = loop {
            match b.messages.try_recv() {
                Ok(WatchServerMessage::Left { reason }) => break reason,
                Ok(_) => continue,
                Err(_) => panic!("guest not removed"),
            }
        };
        assert!(left.contains("cannot watch"));
        assert!(service.list(&guest).await.unwrap().is_empty());
        assert!(service.get(&guest, &id).await.is_err());

        // A member that does not answer is left behind after the wait.
        let mut a = service.connect(&host, &id, &created.member_id).unwrap();
        {
            let mut inner = service.inner.lock().unwrap();
            let group = inner.groups.get_mut(&id).unwrap();
            group.wait_until = now_ms() - 1;
        }
        service.tick();
        let group = state(&mut a.messages);
        assert_eq!(group.state, GroupState::Playing);
        assert!(group.members[0].lagging);

        // Once in step again it says so while the group plays, and everyone is told.
        let ready = WatchClientMessage::Ready { item_id: ItemId(12), position_ms: 1_000 };
        service.handle(&host, &id, &created.member_id, ready).await.unwrap();
        let group = state(&mut a.messages);
        assert_eq!(group.state, GroupState::Playing);
        assert!(!group.members[0].lagging);

        // A dropped socket marks the member as away; the host ends the group.
        drop(a);
        assert!(!service.get(&host, &id).await.unwrap().members[0].connected);
        assert!(service.end(&guest, &id).is_err());
        service.end(&host, &id).unwrap();
        assert!(service.get(&host, &id).await.is_err());
    }

    /// Every player opens a new socket for the next title, so for a moment nobody is connected.
    #[tokio::test]
    async fn the_next_title_waits_for_players_that_connect_again() {
        let service = service();
        let host = Actor::admin(UserId(1));
        let guest = Actor::user(UserId(2));
        let created = service
            .create(&host, "Anna", "", vec![ItemId(1), ItemId(2)], 0, 0, false)
            .await
            .unwrap();
        let id = created.group.id.clone();
        let a = service.connect(&host, &id, &created.member_id).unwrap();
        let joined = service.join(&guest, "Bo", &id).await.unwrap();
        let b = service.connect(&guest, &id, &joined.member_id).unwrap();
        let ended = WatchClientMessage::Ended { item_id: ItemId(1) };
        service.handle(&host, &id, &created.member_id, ended).await.unwrap();
        drop(a);
        drop(b);
        service.tick();
        let now = service.get(&host, &id).await.unwrap();
        assert_eq!((now.item_id, now.state), (ItemId(2), GroupState::Waiting));

        // The first one back is ready at once, and the group still waits for the other.
        let mut a = service.connect(&host, &id, &created.member_id).unwrap();
        let ready = WatchClientMessage::Ready { item_id: ItemId(2), position_ms: 0 };
        service.handle(&host, &id, &created.member_id, ready.clone()).await.unwrap();
        assert_eq!(state(&mut a.messages).state, GroupState::Waiting);
        let b = service.connect(&guest, &id, &joined.member_id).unwrap();
        service.handle(&guest, &id, &joined.member_id, ready.clone()).await.unwrap();
        let group = state(&mut a.messages);
        assert_eq!((group.state, group.position_ms), (GroupState::Playing, 0));

        // Someone who does not come back holds the others for a few seconds only.
        let seek = WatchClientMessage::Seek { position_ms: 5_000 };
        service.handle(&host, &id, &created.member_id, seek).await.unwrap();
        drop(b);
        service.handle(&host, &id, &created.member_id, ready).await.unwrap();
        assert_eq!(state(&mut a.messages).state, GroupState::Waiting);
        {
            let mut inner = service.inner.lock().unwrap();
            let group = inner.groups.get_mut(&id).unwrap();
            let bo = group.members.iter_mut().find(|m| m.id == joined.member_id).unwrap();
            bo.disconnected_at = Some(now_ms() - BACK_WITHIN_MS);
        }
        service.tick();
        assert_eq!(state(&mut a.messages).state, GroupState::Playing);
    }
}
