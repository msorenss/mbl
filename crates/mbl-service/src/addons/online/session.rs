use super::*;
use crate::Authenticated;
use mbl_core::{
    SessionId, UserId,
    online::{OnlinePlayback, OnlineProgress},
};
use mbl_db::repo::sessions::SessionsRepo;

#[derive(Debug, Clone)]
pub(super) struct Session {
    owner: UserId,
    login: SessionId,
    identity: Vec<u8>,
    source: Arc<OnlineSource>,
    playlist: Option<Arc<hls::Playlist>>,
    combined: Option<Arc<dash::Combined>>,
    /// Request headers the stream needs (a plugin's `Referer`), sent with every relayed fetch.
    headers: Vec<(&'static str, String)>,
    /// Subtitles from the site as WebVTT: (language, text).
    subtitles: Vec<(String, Arc<String>)>,
    expires: i64,
    active: Instant,
}
/// How many videos may play at once, for an account and for the whole server.
const MAX_PER_ACCOUNT: usize = 4;
const MAX_SESSIONS: usize = 16;

/// Forgets playbacks nobody watches any more, and says why when there is no room for another.
fn room_for(
    sessions: &mut std::collections::HashMap<String, Session>,
    owner: UserId,
) -> Result<()> {
    sessions.retain(|_, s| {
        s.expires > mbl_core::time::now_ms() && s.active.elapsed() < Duration::from_secs(90)
    });
    let why = if sessions.values().filter(|s| s.owner == owner).count() >= MAX_PER_ACCOUNT {
        "This account is already playing four WebTV videos. Stop one of them, or try again in two minutes."
    } else if sessions.len() >= MAX_SESSIONS {
        "The server is already playing as many WebTV videos as it can. Try again in a while."
    } else {
        return Ok(());
    };
    Err(Error::Unavailable(why.into()))
}

impl OnlineService {
    /// Whether the viewer may start another video now.
    pub(super) async fn has_room(&self, auth: &Authenticated) -> Result<()> {
        room_for(&mut *self.sessions.lock().await, auth.actor.user_id)
    }

    async fn login_identity(&self, auth: &Authenticated) -> Result<Vec<u8>> {
        Self::authorize(&auth.actor)?;
        let actor = mbl_db::repo::access::actor_for_user(&self.db, auth.actor.user_id)
            .await?
            .ok_or(Error::Unauthorized)?;
        Self::authorize(&actor)?;
        self.require_enabled().await?;
        let (owner, hash) = SessionsRepo::new(self.db.clone())
            .active_identity(auth.session_id, mbl_core::time::now_ms())
            .await?
            .ok_or(Error::Unauthorized)?;
        if owner != actor.user_id {
            return Err(Error::Forbidden);
        }
        Ok(hash)
    }
    async fn owned(&self, auth: &Authenticated, id: &str) -> Result<Session> {
        let hash = self.login_identity(auth).await?;
        let mut sessions = self.sessions.lock().await;
        sessions.retain(|_, s| {
            s.expires > mbl_core::time::now_ms() && s.active.elapsed() < Duration::from_secs(90)
        });
        let session = sessions.get_mut(id).ok_or(Error::NotFound)?;
        if session.owner != auth.actor.user_id
            || session.login != auth.session_id
            || session.identity != hash
        {
            return Err(Error::NotFound);
        }
        session.active = Instant::now();
        Ok(session.clone())
    }
    /// Plays a page or media address. A page on a site an extractor plugin handles (YouTube
    /// with the yt-dlp plugin) goes through the extractor, like an episode in "By series".
    pub async fn start_online(&self, auth: &Authenticated, url: &str) -> Result<OnlinePlayback> {
        let host = Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .unwrap_or_default();
        let extracted = match &self.plugin_admin {
            Some(admin) => !admin.host().extractors_for(&host).await.is_empty(),
            None => false,
        };
        if extracted {
            let request = mbl_core::online::PlayOnlineEpisode {
                provider: super::series::GENERIC_PROVIDER.into(),
                url: url.to_owned(),
                stream_url: None,
                series: None,
            };
            return self.play_episode(auth, request).await;
        }
        self.start_online_for(auth, url, None, &[]).await
    }

    /// Like [`Self::start_online`]; with `page`, resume and history follow that page instead
    /// of the stream address.
    pub(super) async fn start_online_for(
        &self,
        auth: &Authenticated,
        url: &str,
        page: Option<&str>,
        headers: &[(&'static str, String)],
    ) -> Result<OnlinePlayback> {
        let hash = self.login_identity(auth).await?;
        let mut checked = self.inspect_with(&auth.actor, url, headers).await?;
        let http = self.http_with(headers);
        if let Some(page) = page.filter(|p| *p != url) {
            let named = source(page);
            checked.id = named.id;
            checked.url = named.url;
            checked.title = named.title;
        }
        let _permit = self
            .inspections
            .try_acquire()
            .map_err(|_| Error::RateLimited { retry_after_secs: 1 })?;
        let prepared = tokio::time::timeout(Duration::from_secs(45), async {
            if checked.availability == Availability::MediaDetected {
                // The browser fetches a single file itself and cannot send these headers.
                if !headers.is_empty() {
                    return Err(Error::Unavailable(
                        "This file needs request headers only MBL's relay can send (HLS or \
                         combined streams)"
                            .into(),
                    ));
                }
                return Ok((None, checked.media_url.clone().ok_or(Error::NotFound)?));
            }
            if checked.availability != Availability::ExternalPlayer {
                return Err(Error::Unavailable("No supported playable source was verified".into()));
            }
            let mut response = http.fetch(public_url(url)?, hls::MAX_PLAYLIST_BYTES, false).await?;
            if is_html(&response) {
                let mut metadata = source(url);
                let media = metadata::extract(
                    &mut metadata,
                    &response.url,
                    &String::from_utf8_lossy(&response.body),
                )
                .ok_or(Error::NotFound)?;
                response = http.fetch(public_url(&media)?, hls::MAX_PLAYLIST_BYTES, false).await?;
            }
            for _ in 0..3 {
                if response.status != 200 {
                    return Err(Error::Unavailable("HLS playlist is unavailable".into()));
                }
                let body = std::str::from_utf8(&response.body)
                    .map_err(|_| Error::Validation("Invalid HLS text".into()))?;
                if let Some(variant) = hls::variant(&response.url, body)? {
                    response =
                        http.fetch(public_url(&variant)?, hls::MAX_PLAYLIST_BYTES, false).await?;
                    continue;
                }
                let playlist = hls::parse(&response.url, body)?;
                if playlist.urls.iter().map(String::len).sum::<usize>() > hls::MAX_PLAYLIST_BYTES {
                    return Err(Error::Validation("HLS resource map exceeds limit".into()));
                }
                let mut sample = Vec::new();
                for index in playlist.init.into_iter().chain(std::iter::once(playlist.first)) {
                    let segment = http
                        .fetch(public_url(&playlist.urls[index])?, 16 * 1024 * 1024, false)
                        .await?;
                    if segment.status != 200 {
                        return Err(Error::Unavailable("HLS media is unavailable".into()));
                    }
                    sample.extend_from_slice(&segment.body);
                }
                probe::media_sample(&sample, self.tools.as_ref()).await?;
                return Ok((Some(Arc::new(playlist)), String::new()));
            }
            Err(Error::Validation("HLS master nesting exceeds limit".into()))
        })
        .await
        .map_err(|_| Error::Unavailable("Online playback preparation timed out".into()))??;
        let (playlist, direct) = prepared;
        self.open_session(auth, hash, checked, playlist, None, direct, headers).await
    }

    /// Plays a video-only stream with a separate audio stream (DASH), combined by MBL into
    /// HLS segments on request. `page` is the episode page, used for resume and history.
    pub(super) async fn start_combined(
        &self,
        auth: &Authenticated,
        page: &str,
        video: &str,
        audio: &str,
        headers: &[(&'static str, String)],
    ) -> Result<OnlinePlayback> {
        let hash = self.login_identity(auth).await?;
        public_url(page)?;
        let http = self.http_with(headers);
        let _permit = self
            .inspections
            .try_acquire()
            .map_err(|_| Error::RateLimited { retry_after_secs: 1 })?;
        let combined = tokio::time::timeout(Duration::from_secs(45), async {
            let (video, audio) = tokio::try_join!(
                dash::read_track(http.as_ref(), video, &[b"avc1", b"avc3"]),
                dash::read_track(http.as_ref(), audio, &[b"mp4a"]),
            )?;
            let combined = dash::Combined::new(video, audio)?;
            dash::check_ends(http.as_ref(), &combined).await?;
            let first = dash::segment(http.as_ref(), self.tools.as_ref(), &combined, 0).await?;
            if !probe::media_sample(&first, self.tools.as_ref()).await? {
                return Err(Error::Unavailable("The combined stream has no picture".into()));
            }
            Ok(combined)
        })
        .await
        .map_err(|_| Error::Unavailable("Online playback preparation timed out".into()))??;
        let mut checked = source(page);
        checked.availability = Availability::ExternalPlayer;
        checked.has_video = Some(true);
        checked.checked_at = Some(mbl_core::time::now_ms());
        checked.detail = "Video and audio combined by MBL.".into();
        tracing::info!(
            target: "mbl::online",
            segments = combined.segments.len(),
            duration = combined.duration,
            "prepared combined video and audio"
        );
        self.open_session(
            auth,
            hash,
            checked,
            None,
            Some(Arc::new(combined)),
            String::new(),
            headers,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn open_session(
        &self,
        auth: &Authenticated,
        hash: Vec<u8>,
        checked: OnlineSource,
        playlist: Option<Arc<hls::Playlist>>,
        combined: Option<Arc<dash::Combined>>,
        direct: String,
        headers: &[(&'static str, String)],
    ) -> Result<OnlinePlayback> {
        if self.login_identity(auth).await? != hash {
            return Err(Error::Unauthorized);
        }
        let mut random = [0u8; 24];
        getrandom::fill(&mut random).map_err(Error::internal)?;
        let id = random.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let expires = mbl_core::time::now_ms() + 4 * 3600 * 1000;
        let position = self.repo.position(auth.actor.user_id, &checked).await?;
        let is_hls = playlist.is_some() || combined.is_some();
        let stream_url =
            if is_hls { format!("/api/v1/online/playback/{id}/index.m3u8") } else { direct };
        let mut sessions = self.sessions.lock().await;
        room_for(&mut sessions, auth.actor.user_id)?;
        sessions.insert(
            id.clone(),
            Session {
                owner: auth.actor.user_id,
                login: auth.session_id,
                identity: hash,
                source: Arc::new(checked),
                playlist,
                combined,
                headers: headers.to_vec(),
                subtitles: Vec::new(),
                expires,
                active: Instant::now(),
            },
        );
        tracing::info!(
            target: "mbl::online",
            session_id = %id,
            user_id = auth.actor.user_id.0,
            is_hls,
            position,
            "created active WebTV playback session"
        );
        Ok(OnlinePlayback {
            id,
            stream_url,
            hls: is_hls,
            position,
            expires_at: expires,
            subtitles: Vec::new(),
            song: None,
            skip: Vec::new(),
        })
    }
    pub async fn online_manifest(
        &self,
        auth: &Authenticated,
        id: &str,
        token: Option<&str>,
    ) -> Result<String> {
        let session = self.owned(auth, id).await?;
        let lines = match (&session.playlist, &session.combined) {
            (Some(playlist), _) => &playlist.lines,
            (None, Some(combined)) => &combined.lines,
            (None, None) => return Err(Error::NotFound),
        };
        if let Some(tok) = token.filter(|t| !t.is_empty()) {
            let lines: Vec<String> = lines
                .iter()
                .map(|line| {
                    if let Some(res) =
                        line.strip_prefix("#EXT-X-MAP:URI=\"").and_then(|s| s.strip_suffix('"'))
                    {
                        return format!("#EXT-X-MAP:URI=\"{res}?token={tok}\"");
                    }
                    if line.starts_with("resource/") {
                        format!("{line}?token={tok}")
                    } else {
                        line.clone()
                    }
                })
                .collect();
            Ok(lines.join("\n") + "\n")
        } else {
            Ok(lines.join("\n") + "\n")
        }
    }
    /// Fetches the site's subtitles (at most [`MAX_SUBTITLES`], each at most 2 MiB) for a new
    /// session and lists them in `playback`. A subtitle that cannot be fetched is left out.
    pub(super) async fn attach_subtitles(
        &self,
        playback: &mut OnlinePlayback,
        offered: &[mbl_core::plugin_api::OnlineSubtitle],
        headers: &[(&'static str, String)],
    ) {
        let http = self.http_with(headers);
        let mut tracks: Vec<(String, Arc<String>)> = Vec::new();
        for sub in offered {
            if tracks.len() >= MAX_SUBTITLES {
                break;
            }
            let language: String = sub
                .language
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .take(16)
                .collect();
            if language.is_empty() || !matches!(sub.format.as_str(), "vtt" | "srt") {
                continue;
            }
            let Ok(url) = public_url(&sub.url) else { continue };
            let fetched = tokio::time::timeout(
                Duration::from_secs(10),
                http.fetch(url, 2 * 1024 * 1024, false),
            )
            .await;
            let Ok(Ok(fetched)) = fetched else { continue };
            if fetched.status != 200 {
                continue;
            }
            let Ok(text) = String::from_utf8(fetched.body) else { continue };
            let vtt = if text.trim_start_matches('\u{feff}').starts_with("WEBVTT") {
                text
            } else {
                srt_to_vtt(&text)
            };
            if !vtt.contains("-->") {
                continue;
            }
            tracks.push((language, Arc::new(vtt)));
        }
        if tracks.is_empty() {
            return;
        }
        playback.subtitles = (0..tracks.len())
            .map(|n| mbl_core::online::OnlineSubtitleTrack {
                language: tracks[n].0.clone(),
                url: format!("/api/v1/online/playback/{}/subtitles/{n}.vtt", playback.id),
            })
            .collect();
        if let Some(session) = self.sessions.lock().await.get_mut(&playback.id) {
            session.subtitles = tracks;
        }
    }

    /// One of the session's subtitles as WebVTT.
    pub async fn online_subtitle(
        &self,
        auth: &Authenticated,
        id: &str,
        index: usize,
    ) -> Result<Arc<String>> {
        let session = self.owned(auth, id).await?;
        session.subtitles.get(index).map(|(_, text)| text.clone()).ok_or(Error::NotFound)
    }

    pub async fn online_resource(
        &self,
        auth: &Authenticated,
        id: &str,
        index: usize,
    ) -> Result<Vec<u8>> {
        let session = self.owned(auth, id).await?;
        let http = self.http_with(&session.headers);
        if let Some(combined) = &session.combined {
            let _permit = self
                .transfers
                .try_acquire()
                .map_err(|_| Error::RateLimited { retry_after_secs: 1 })?;
            let body = dash::segment(http.as_ref(), self.tools.as_ref(), combined, index).await?;
            self.owned(auth, id).await?;
            return Ok(body);
        }
        let url =
            session.playlist.as_ref().and_then(|p| p.urls.get(index)).ok_or(Error::NotFound)?;
        let _permit =
            self.transfers.try_acquire().map_err(|_| Error::RateLimited { retry_after_secs: 1 })?;
        let response = tokio::time::timeout(
            Duration::from_secs(12),
            http.fetch(public_url(url)?, 16 * 1024 * 1024, false),
        )
        .await
        .map_err(|_| Error::Unavailable("HLS segment timed out".into()))??;
        if response.status != 200 {
            return Err(Error::Unavailable("HLS segment is unavailable".into()));
        }
        self.owned(auth, id).await?;
        Ok(response.body)
    }
    pub async fn online_progress(
        &self,
        auth: &Authenticated,
        id: &str,
        progress: OnlineProgress,
    ) -> Result<()> {
        let session = self.owned(auth, id).await?;
        if !progress.position.is_finite()
            || !progress.duration.is_finite()
            || !(0.01..=86400.0).contains(&progress.duration)
            || !(0.0..=progress.duration + 1.0).contains(&progress.position)
        {
            return Err(Error::Validation("Invalid online playback position".into()));
        }
        if progress.heartbeat_only {
            return Ok(());
        }
        let duration = match (&session.playlist, &session.combined) {
            (Some(p), _) => p.duration,
            (None, Some(c)) => c.duration,
            (None, None) => progress.duration,
        };
        if progress.position > duration + 1.0 {
            return Err(Error::Validation("Position exceeds programme duration".into()));
        }
        let position = if progress.ended && progress.position >= duration - 2.0 {
            0.0
        } else {
            progress.position.min(duration)
        };
        self.repo.progress(session.owner, &session.source, position, duration).await
    }
    pub async fn stop_online(&self, auth: &Authenticated, id: &str) -> Result<()> {
        self.owned(auth, id).await?;
        self.sessions.lock().await.remove(id);
        Ok(())
    }
}

impl OnlineService {
    pub async fn online_history(
        &self,
        actor: &Actor,
    ) -> Result<Vec<mbl_core::online::OnlineHistoryEntry>> {
        Self::authorize(actor)?;
        let actor = mbl_db::repo::access::actor_for_user(&self.db, actor.user_id)
            .await?
            .ok_or(Error::Unauthorized)?;
        Self::authorize(&actor)?;
        self.require_enabled().await?;
        let mut rows = self.repo.history(actor.user_id).await?;
        for row in &mut rows {
            row.source = fresh(row.source.clone());
        }
        Ok(rows)
    }
}

/// Subtitles kept per online session.
pub(super) const MAX_SUBTITLES: usize = 8;

/// SubRip to WebVTT: a header, and commas in the times become dots.
pub(super) fn srt_to_vtt(srt: &str) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for line in srt.trim_start_matches('\u{feff}').lines() {
        if line.contains("-->") {
            out.push_str(&line.replace(',', "."));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod subtitle_tests {
    #[test]
    fn srt_becomes_vtt() {
        let vtt = super::srt_to_vtt("\u{feff}1\n00:00:01,500 --> 00:00:03,000\nHi, there\n");
        assert_eq!(vtt, "WEBVTT\n\n1\n00:00:01.500 --> 00:00:03.000\nHi, there\n");
    }
}
