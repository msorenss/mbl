//! What is being watched: live pictures, which viewers of the same camera share, and recordings.
//!
//! Each viewing has an address of its own that works without signing in, as players cannot always
//! send one. It lasts while files are fetched, and only as long as the login that started it is
//! valid and its account may see the cameras.
use super::frigate::Login;
use super::{CameraService, Connection, RecordedPart};
use crate::live_relay::LiveRelay;
use mbl_core::{Actor, Error, Result, SessionId, UserId, time::now_ms};
use mbl_db::repo::access;
use mbl_db::repo::sessions::SessionsRepo;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Mutex;
use utoipa::ToSchema;

/// A live player asks for the playlist every other second; one that stopped lets the camera go.
const LIVE_KEPT_MS: i64 = 30_000;
/// A paused recording costs nothing, so it may wait.
const RECORDED_KEPT_MS: i64 = 30 * 60_000;
const MOST_PER_LOGIN: usize = 16;
const MOST_RELAYS: usize = 16;

/// Something to play. Fetching its files keeps it; delete it when done.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CameraViewing {
    pub viewing_id: String,
    /// HLS playlist on this server. The address itself is the key: send no token with it.
    pub stream_url: String,
    pub live: bool,
    /// What time it was at each place in a recording, first part first. The time at a position is
    /// that of the last part that begins at or before it, plus what has been played of the part.
    /// Between two parts nothing was recorded. Left out for live pictures, and when Frigate does
    /// not say.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<RecordedPart>,
}

/// A file of a viewing, on disk or on its way from Frigate.
#[derive(Debug)]
pub enum CameraFile {
    Path(PathBuf),
    Playlist(String),
    Remote(reqwest::Response),
}

/// Who watches.
#[derive(Debug, Clone)]
pub(super) struct Watcher {
    owner: SessionId,
    user: UserId,
    login_hash: Vec<u8>,
}

#[derive(Debug, Clone)]
enum Source {
    Live { address: String, relay: Arc<LiveRelay> },
    Recorded { path: Vec<String> },
}

#[derive(Debug, Clone)]
struct Viewing {
    watcher: Watcher,
    source: Source,
    expires_at: i64,
}

#[derive(Debug, Default)]
struct State {
    viewings: HashMap<String, Viewing>,
    /// One per stream, however many watch it.
    relays: HashMap<String, Arc<LiveRelay>>,
}

impl State {
    /// Takes out the relays nobody watches.
    fn unwatched(&mut self) -> Vec<Arc<LiveRelay>> {
        let watched: std::collections::HashSet<String> = self
            .viewings
            .values()
            .filter_map(|viewing| match &viewing.source {
                Source::Live { address, .. } => Some(address.clone()),
                Source::Recorded { .. } => None,
            })
            .collect();
        self.relays.extract_if(|address, _| !watched.contains(address)).map(|(_, r)| r).collect()
    }

    fn insert(&mut self, watcher: Watcher, source: Source, kept: i64) -> Result<String> {
        if self.viewings.values().filter(|v| v.watcher.owner == watcher.owner).count()
            >= MOST_PER_LOGIN
        {
            return Err(Error::Conflict("Too many cameras are open. Close some first.".into()));
        }
        let id = mbl_auth::new_token()?.value;
        self.viewings.insert(id.clone(), Viewing { watcher, source, expires_at: now_ms() + kept });
        Ok(id)
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Viewings {
    state: Arc<Mutex<State>>,
    closed: Arc<AtomicBool>,
}

/// The address with the name and the password in it, the only way FFmpeg takes them. It goes to
/// FFmpeg and nowhere else: viewings are kept under the address without them.
fn with_login(address: &str, login: Option<&Login>) -> Result<String> {
    let Some(login) = login else { return Ok(address.to_owned()) };
    let wrong = || Error::Validation("The streams' address is not usable".into());
    let mut url = reqwest::Url::parse(address).map_err(|_| wrong())?;
    // `Url` escapes everything but the percent sign, which FFmpeg would take for an escape.
    let escaped = |text: &str| text.replace('%', "%25");
    url.set_username(&escaped(&login.user)).map_err(|()| wrong())?;
    url.set_password(Some(&escaped(&login.password))).map_err(|()| wrong())?;
    Ok(url.into())
}

async fn shut_down(relays: Vec<Arc<LiveRelay>>) {
    for relay in relays {
        relay.shutdown().await;
    }
}

impl Viewings {
    pub async fn add_live(
        &self,
        watcher: Watcher,
        address: &str,
        login: Option<&Login>,
        ffmpeg: &Path,
        root: &Path,
    ) -> Result<CameraViewing> {
        let (id, relay, broken) = {
            let mut state = self.state.lock().await;
            if self.closed.load(Ordering::Acquire) {
                return Err(Error::Unavailable("The server is shutting down".into()));
            }
            let mut broken = Vec::new();
            let running = match state.relays.get(address) {
                Some(relay) if relay.ended().await => {
                    broken.extend(state.relays.remove(address));
                    None
                }
                relay => relay.cloned(),
            };
            let relay = match running {
                Some(relay) => relay,
                None if state.relays.len() >= MOST_RELAYS => {
                    return Err(Error::Conflict(
                        "Too many cameras are open. Close some first.".into(),
                    ));
                }
                None => LiveRelay::spawn_camera(ffmpeg, root, &with_login(address, login)?)?,
            };
            state.relays.insert(address.to_owned(), relay.clone());
            let source = Source::Live { address: address.to_owned(), relay: relay.clone() };
            match state.insert(watcher, source, LIVE_KEPT_MS) {
                Ok(id) => (id, relay, broken),
                Err(error) => {
                    broken.extend(state.unwatched());
                    drop(state);
                    shut_down(broken).await;
                    return Err(error);
                }
            }
        };
        shut_down(broken).await;
        if relay.prepare().await.is_err() {
            self.remove(&id).await;
            return Err(Error::Unavailable("The camera's live stream could not be opened".into()));
        }
        Ok(CameraViewing {
            stream_url: format!("/api/v1/stream/cameras/{id}/index.m3u8"),
            viewing_id: id,
            live: true,
            parts: Vec::new(),
        })
    }

    pub async fn add_recorded(
        &self,
        watcher: Watcher,
        path: Vec<String>,
        parts: Vec<RecordedPart>,
    ) -> Result<CameraViewing> {
        let id =
            self.state.lock().await.insert(watcher, Source::Recorded { path }, RECORDED_KEPT_MS)?;
        Ok(CameraViewing {
            stream_url: format!("/api/v1/stream/cameras/{id}/master.m3u8"),
            viewing_id: id,
            live: false,
            parts,
        })
    }

    async fn remove(&self, id: &str) {
        let relays = {
            let mut state = self.state.lock().await;
            state.viewings.remove(id);
            state.unwatched()
        };
        shut_down(relays).await;
    }

    pub async fn stop(&self, owner: SessionId, id: &str) {
        let own = self
            .state
            .lock()
            .await
            .viewings
            .get(id)
            .is_some_and(|viewing| viewing.watcher.owner == owner);
        if own {
            self.remove(id).await;
        }
    }

    pub async fn stop_all(&self) {
        let relays = {
            let mut state = self.state.lock().await;
            state.viewings.clear();
            state.unwatched()
        };
        shut_down(relays).await;
    }

    pub async fn maintain(&self) {
        let relays = {
            let mut state = self.state.lock().await;
            if state.viewings.is_empty() && state.relays.is_empty() {
                return;
            }
            let now = now_ms();
            state.viewings.retain(|_, viewing| viewing.expires_at > now);
            state.unwatched()
        };
        shut_down(relays).await;
    }

    pub async fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.stop_all().await;
    }

    async fn find(&self, id: &str) -> Result<Viewing> {
        let mut state = self.state.lock().await;
        let viewing = state.viewings.get_mut(id).ok_or(Error::NotFound)?;
        let now = now_ms();
        if viewing.expires_at <= now {
            return Err(Error::NotFound);
        }
        viewing.expires_at = now
            + match viewing.source {
                Source::Live { .. } => LIVE_KEPT_MS,
                Source::Recorded { .. } => RECORDED_KEPT_MS,
            };
        Ok(viewing.clone())
    }
}

/// Playlists and media as Frigate names them, e.g. `seg-12-v1.m4s`.
fn valid_file(name: &str) -> bool {
    name.len() <= 80
        && !name.starts_with('.')
        && [".m3u8", ".m4s", ".mp4", ".ts", ".vtt"].iter().any(|end| name.ends_with(end))
        && name.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
}

/// Keeps only the file names in a playlist: players must come back here, not go to Frigate.
fn local_playlist(playlist: &str) -> String {
    let name = |address: &str| {
        let path = address.split(['?', '#']).next().unwrap_or_default();
        path.rsplit('/').next().unwrap_or_default().to_owned()
    };
    let mut lines = String::with_capacity(playlist.len());
    for line in playlist.lines() {
        if line.starts_with('#') {
            match line.split_once("URI=\"").and_then(|(a, rest)| Some((a, rest.split_once('"')?))) {
                Some((before, (address, after))) => {
                    lines.push_str(&format!("{before}URI=\"{}\"{after}", name(address)));
                }
                None => lines.push_str(line),
            }
        } else {
            lines.push_str(&name(line));
        }
        lines.push('\n');
    }
    lines
}

impl CameraService {
    pub(super) async fn watcher(&self, actor: &Actor, owner: SessionId) -> Result<Watcher> {
        let (user, login_hash) = SessionsRepo::new(self.db.clone())
            .active_identity(owner, now_ms())
            .await?
            .filter(|(user, _)| *user == actor.user_id)
            .ok_or(Error::Unauthorized)?;
        Ok(Watcher { owner, user, login_hash })
    }

    /// Frigate's connection, if the one who started the viewing is still signed in and allowed.
    async fn still_allowed(&self, watcher: &Watcher) -> Result<Connection> {
        let (user, hash) = SessionsRepo::new(self.db.clone())
            .active_identity(watcher.owner, now_ms())
            .await?
            .ok_or(Error::Unauthorized)?;
        if user != watcher.user || hash != watcher.login_hash {
            return Err(Error::Unauthorized);
        }
        let actor = access::actor_for_user(&self.db, user).await?.ok_or(Error::Unauthorized)?;
        self.connection(&actor).await
    }

    pub async fn file(&self, id: &str, name: &str) -> Result<CameraFile> {
        let viewing = self.viewings.find(id).await?;
        let to = match self.still_allowed(&viewing.watcher).await {
            Ok(to) => to,
            Err(error) => {
                if matches!(error, Error::Unauthorized | Error::Forbidden) {
                    self.viewings.remove(id).await;
                }
                return Err(error);
            }
        };
        match viewing.source {
            Source::Live { relay, .. } => {
                if relay.ended().await {
                    self.viewings.remove(id).await;
                    return Err(Error::NotFound);
                }
                let path = relay.file(name).await?;
                if name != "index.m3u8" {
                    return Ok(CameraFile::Path(path));
                }
                match tokio::fs::read_to_string(path).await {
                    Ok(playlist) => Ok(CameraFile::Playlist(playlist)),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        Err(Error::NotFound)
                    }
                    Err(error) => Err(Error::internal(error)),
                }
            }
            Source::Recorded { path } => {
                if !valid_file(name) {
                    return Err(Error::NotFound);
                }
                let mut parts: Vec<&str> = path.iter().map(String::as_str).collect();
                parts.push(name);
                if name.ends_with(".m3u8") {
                    let playlist = self.frigate.bytes(&to, &parts, &[]).await?;
                    let playlist = String::from_utf8_lossy(&playlist);
                    return Ok(CameraFile::Playlist(local_playlist(&playlist)));
                }
                Ok(CameraFile::Remote(self.frigate.get(&to, &parts, &[]).await?))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_is_escaped_in_the_address() {
        let login = Login { user: "a@b".into(), password: "p%41:/ +".into() };
        assert_eq!(
            with_login("rtsp://nvr:8554/Yard", Some(&login)).ok().as_deref(),
            Some("rtsp://a%40b:p%2541%3A%2F%20+@nvr:8554/Yard")
        );
        assert_eq!(with_login("rtsp://nvr/a", None).ok().as_deref(), Some("rtsp://nvr/a"));
    }

    #[test]
    fn playlists_only_name_files_here() {
        assert_eq!(
            local_playlist(
                "#EXTM3U\n#EXT-X-MAP:URI=\"http://nvr:5000/vod/a/init-v1.mp4\",X=1\n#EXTINF:4,\nseg-1-v1.m4s?t=1\n/vod/a/seg-2-v1.m4s"
            ),
            "#EXTM3U\n#EXT-X-MAP:URI=\"init-v1.mp4\",X=1\n#EXTINF:4,\nseg-1-v1.m4s\nseg-2-v1.m4s\n"
        );
    }

    #[test]
    fn only_media_files_can_be_asked_for() {
        assert!(valid_file("index-v1-a1.m3u8") && valid_file("seg-1-v1.m4s"));
        for wrong in ["../config", "config", "a/b.mp4", ".mp4", "a%2f.mp4", "x.json"] {
            assert!(!valid_file(wrong), "{wrong}");
        }
    }
}
