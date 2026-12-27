use super::*;
use crate::Authenticated;
use mbl_core::{
    SessionId, UserId,
    online::{OnlinePlayback, OnlineProgress},
};
use mbl_db::repo::online::OnlinePlay;
use mbl_db::repo::sessions::SessionsRepo;

#[derive(Debug, Clone)]
pub(super) struct Session {
    owner: UserId,
    login: SessionId,
    identity: Vec<u8>,
    /// Who plays, and the hash of the key that reads the stream on their behalf.
    viewer: Authenticated,
    cast_hash: Vec<u8>,
    source: Arc<OnlineSource>,
    playlist: Option<Arc<hls::Playlist>>,
    combined: Option<Arc<dash::Combined>>,
    /// Request headers the stream needs (a plugin's `Referer`), sent with every relayed fetch.
    headers: Vec<(&'static str, String)>,
    /// Subtitles from the site as WebVTT: (language, text).
    subtitles: Vec<(String, Arc<String>)>,
    expires: i64,
    active: Instant,
    /// What the statistics page is told about this playback.
    play: OnlinePlay,
    /// When the player last reported, and where it was: what has played since then.
    reported: (Instant, f64),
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

/// How much was played between two reports: how far the position moved, but never more than
/// the time that passed, so that a jump ahead does not count as watched.
fn played_between(passed: Duration, moved: f64) -> i64 {
    Duration::try_from_secs_f64(moved.max(0.0)).unwrap_or(passed).min(passed).as_millis() as i64
}

const MAX_PLAY_TITLE: usize = 300;

fn short(text: &str) -> String {
    text.trim().chars().take(MAX_PLAY_TITLE).collect()
}

/// The site of an address without `www.`, e.g. `youtube.com`.
fn site(url: &str) -> String {
    let host = Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_ascii_lowercase));
    let host = host.unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(&host).to_owned()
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
        self.start_song(auth, url, None).await
    }

    /// Like [`Self::start_online`], for a video of the `song` the viewer chose in the karaoke
    /// search.
    pub async fn start_song(
        &self,
        auth: &Authenticated,
        url: &str,
        song: Option<mbl_core::online::ChosenSong>,
    ) -> Result<OnlinePlayback> {
        self.start_for(auth, url, song, None).await
    }

    /// Like [`Self::start_song`], with a stream the Cast receiver of `profile` takes.
    pub async fn start_for(
        &self,
        auth: &Authenticated,
        url: &str,
        song: Option<mbl_core::online::ChosenSong>,
        profile: Option<String>,
    ) -> Result<OnlinePlayback> {
        let limit = hls::Limit::of(profile.as_deref())?;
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
                song,
                profile,
            };
            return self.play_episode(auth, request).await;
        }
        self.start_online_for(auth, url, None, &[], limit).await
    }

    /// Like [`Self::start_online`]; with `page`, resume and history follow that page instead
    /// of the stream address.
    pub(super) async fn start_online_for(
        &self,
        auth: &Authenticated,
        url: &str,
        page: Option<&str>,
        headers: &[(&'static str, String)],
        limit: Option<hls::Limit>,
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
        let _permit = self.inspection_turn().await?;
        let mut height = None;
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
                return Err(Error::Unavailable(
                    "MBL found no video it can play on this page.".into(),
                ));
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
                if let Some((variant, tall)) = hls::variant(&response.url, body, limit)? {
                    height = tall;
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
        let mut playback =
            self.open_session(auth, hash, checked, playlist, None, direct, headers).await?;
        playback.height = height;
        Ok(playback)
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
        let _permit = self.inspection_turn().await?;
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
        let random = || {
            let mut bytes = [0u8; 24];
            getrandom::fill(&mut bytes).map_err(Error::internal)?;
            Ok::<_, Error>(bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
        };
        let id = random()?;
        let cast_token = format!("cast_{}", random()?);
        let expires = mbl_core::time::now_ms() + 4 * 3600 * 1000;
        let position = self.repo.position(auth.actor.user_id, &checked).await?;
        let is_hls = playlist.is_some() || combined.is_some();
        let stream_url =
            if is_hls { format!("/api/v1/online/playback/{id}/index.m3u8") } else { direct };
        let mut sessions = self.sessions.lock().await;
        room_for(&mut sessions, auth.actor.user_id)?;
        let play = OnlinePlay {
            source_id: checked.id.clone(),
            kind: "video",
            title: short(&checked.title),
            parent_title: None,
            site: site(&checked.url),
            started_at: mbl_core::time::now_ms(),
            played_ms: 0,
            duration_ms: 0,
            // The browser fetches a single file itself; the rest goes through MBL unchanged.
            method: if is_hls { "directStream" } else { "directPlay" },
            device: None,
            network: None,
        };
        sessions.insert(
            id.clone(),
            Session {
                play,
                reported: (Instant::now(), position),
                owner: auth.actor.user_id,
                login: auth.session_id,
                identity: hash,
                viewer: auth.clone(),
                cast_hash: mbl_auth::hash_token(&cast_token),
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
            cast_token,
            height: None,
            subtitles: Vec::new(),
            song: None,
            skip: Vec::new(),
        })
    }
    /// Who a playback's `cast_token` reads for. Every read still checks that the sign-in it was
    /// started with is valid.
    pub async fn cast_viewer(&self, id: &str, cast_token: &str) -> Option<Authenticated> {
        let sessions = self.sessions.lock().await;
        let session = sessions.get(id)?;
        (session.cast_hash == mbl_auth::hash_token(cast_token)).then(|| session.viewer.clone())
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

    /// The lyrics of the song that plays as WebVTT, for a Chromecast. Not found without a song or
    /// without timed lyrics.
    pub async fn online_lyrics_vtt(&self, auth: &Authenticated, id: &str) -> Result<String> {
        let session = self.owned(auth, id).await?;
        let key = super::songs::song_key_for(&session.source.url).ok_or(Error::NotFound)?;
        let lyrics = self.song_lyrics(&auth.actor, &key).await?;
        lyrics
            .synced
            .then(|| crate::lyrics::web_vtt(&lyrics.lines))
            .flatten()
            .ok_or(Error::NotFound)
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
        self.repo.progress(session.owner, &session.source, position, duration).await?;
        self.count_play(id, progress.position, duration).await;
        Ok(())
    }

    /// Adds what has played since the last report to the statistics (best effort).
    async fn count_play(&self, id: &str, position: f64, duration: f64) {
        let (owner, play) = {
            let mut sessions = self.sessions.lock().await;
            let Some(session) = sessions.get_mut(id) else { return };
            let (at, from) = std::mem::replace(&mut session.reported, (Instant::now(), position));
            session.play.played_ms += played_between(at.elapsed(), position - from);
            session.play.duration_ms = (duration * 1000.0) as i64;
            (session.owner, session.play.clone())
        };
        if let Err(error) = self.repo.record_play(owner, &play).await {
            tracing::warn!(target: "mbl::online", %error, "could not count the playback");
        }
    }

    /// Where a playback is watched, for the statistics page; `network` is `lan`, `tailnet` or
    /// `wan`.
    pub async fn note_device(&self, id: &str, device: Option<String>, network: &'static str) {
        if let Some(session) = self.sessions.lock().await.get_mut(id) {
            session.play.device = device;
            session.play.network = Some(network);
        }
    }

    /// What a playback is called on the statistics page: the episode, the song or the video.
    pub(super) async fn name_play(
        &self,
        playback: &OnlinePlayback,
        series: Option<&mbl_core::online::OnlineSeriesProgress>,
        page_title: Option<&str>,
    ) {
        let (kind, title, parent) = if let Some(s) = series.filter(|s| !s.title.trim().is_empty()) {
            ("episode", format!("S{:02}E{:02}", s.season, s.episode), Some(s.title.as_str()))
        } else if let Some(song) = &playback.song {
            ("song", song.title.clone(), song.artist.as_deref())
        } else if let Some(title) = page_title.filter(|t| !t.trim().is_empty()) {
            ("video", title.to_owned(), None)
        } else {
            return;
        };
        if let Some(session) = self.sessions.lock().await.get_mut(&playback.id) {
            session.play.kind = kind;
            session.play.title = short(&title);
            session.play.parent_title = parent.map(short);
        }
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
            self.add_details(&mut row.source).await;
            // Started by its address alone, as the apps do with a karaoke video.
            if row.source.title == row.source.url
                && let Some(title) = self.repo.played_title(actor.user_id, &row.source.id).await?
            {
                row.source.title = title;
            }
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
    use super::{played_between, site};
    use std::time::Duration;

    #[test]
    fn a_jump_or_a_pause_does_not_count_as_watched() {
        let ten = Duration::from_secs(10);
        assert_eq!(played_between(ten, 10.0), 10_000);
        assert_eq!(played_between(ten, 600.0), 10_000, "a jump ahead");
        assert_eq!(played_between(ten, 4.0), 4_000, "paused for a while");
        assert_eq!(played_between(ten, 0.0), 0);
        assert_eq!(played_between(ten, -300.0), 0, "a jump back");
    }

    #[test]
    fn a_site_is_its_host_without_www() {
        assert_eq!(site("https://www.YouTube.com/watch?v=x"), "youtube.com");
        assert_eq!(site("nonsense"), "");
    }

    #[test]
    fn srt_becomes_vtt() {
        let vtt = super::srt_to_vtt("\u{feff}1\n00:00:01,500 --> 00:00:03,000\nHi, there\n");
        assert_eq!(vtt, "WEBVTT\n\n1\n00:00:01.500 --> 00:00:03.000\nHi, there\n");
    }
}
