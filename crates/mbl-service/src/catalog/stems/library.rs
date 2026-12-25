//! What separated videos take on disk (karaoke K7 Y7e): a size limit that removes the videos
//! played longest ago, and a list for admins. A removed video can be separated again.

use super::*;

const LIMIT: &str = "karaoke.video_stems_limit_gb";
const AHEAD: &str = "karaoke.video_stems_ahead";
/// Room for some two thousand songs.
const DEFAULT_LIMIT_GB: u32 = 10;
const MAX_LIMIT_GB: u32 = 10_000;
const GB: u64 = 1_000_000_000;

/// A change to voice separation for videos; what is left out stays as it is.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateVideoStems {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub ahead: Option<bool>,
    #[serde(default)]
    pub limit_gb: Option<u32>,
}

/// A separated video.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeparatedVideo {
    /// `youtube:<video id>`.
    pub song_key: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub bytes: u64,
    /// When someone last played it (or when it was separated).
    pub last_played_at_ms: i64,
}

/// The separated videos, the longest unplayed last.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeparatedVideos {
    pub total_bytes: u64,
    pub videos: Vec<SeparatedVideo>,
}

/// The videos to remove, the longest unplayed first, until the rest fits in `limit` bytes.
/// `keep` stays: it was just made.
fn over_limit(videos: &[SeparatedVideo], limit: u64, keep: &str) -> Vec<String> {
    let mut left: u64 = videos.iter().map(|v| v.bytes).sum();
    let mut oldest: Vec<&SeparatedVideo> = videos.iter().filter(|v| v.song_key != keep).collect();
    oldest.sort_by_key(|v| v.last_played_at_ms);
    let mut remove = Vec::new();
    for video in oldest {
        if left <= limit {
            break;
        }
        left -= video.bytes;
        remove.push(video.song_key.clone());
    }
    remove
}

impl StemService {
    pub(super) async fn setting(&self, key: &str) -> Option<String> {
        mbl_db::repo::settings::SettingsRepo::new(self.db.clone()).get(key).await.ok().flatten()
    }

    /// Whether videos may be separated (off unless turned on), ahead of time, and the limit.
    pub async fn video_stems(&self) -> VideoStemsSetting {
        VideoStemsSetting {
            enabled: self.setting(VIDEO_STEMS).await.is_some_and(|v| v == "true"),
            engine_installed: self.engine_installed().await,
            ahead: self.setting(AHEAD).await.is_some_and(|v| v == "true"),
            limit_gb: self
                .setting(LIMIT)
                .await
                .and_then(|v| v.parse().ok())
                .unwrap_or(DEFAULT_LIMIT_GB),
        }
    }

    /// Changes voice separation for videos (admins). A lower limit counts at once.
    pub async fn set_video_stems(
        &self,
        actor: &Actor,
        change: UpdateVideoStems,
    ) -> Result<VideoStemsSetting> {
        actor.require_admin()?;
        if change.limit_gb.is_some_and(|gb| gb > MAX_LIMIT_GB) {
            return Err(Error::Validation(format!("The limit is at most {MAX_LIMIT_GB} GB")));
        }
        let settings = mbl_db::repo::settings::SettingsRepo::new(self.db.clone());
        for (key, value) in [(VIDEO_STEMS, change.enabled), (AHEAD, change.ahead)] {
            if let Some(on) = value {
                settings.set(key, if on { "true" } else { "false" }).await?;
            }
        }
        if let Some(gb) = change.limit_gb {
            settings.set(LIMIT, &gb.to_string()).await?;
            self.keep_within_limit("").await?;
        }
        tracing::info!(target: "mbl::ai", ?change, "voice separation for videos changed");
        Ok(self.video_stems().await)
    }

    /// The separated videos with their size and when they were last played (admins).
    pub async fn separated_videos(&self, actor: &Actor) -> Result<SeparatedVideos> {
        actor.require_admin()?;
        self.videos_on_disk().await
    }

    async fn videos_on_disk(&self) -> Result<SeparatedVideos> {
        let items = self.dir(ItemId(0)).await?;
        let root = items.parent().unwrap_or(Path::new(".")).join("youtube");
        let found = tokio::task::spawn_blocking(move || {
            let mut found = Vec::new();
            for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
                let key = format!("youtube:{}", entry.file_name().to_string_lossy());
                if crate::online::songs::video_id(&key).is_none()
                    || !entry.path().join(BACKING).is_file()
                {
                    continue;
                }
                let (mut bytes, mut made) = (0, 0);
                for file in std::fs::read_dir(entry.path()).into_iter().flatten().flatten() {
                    if let Ok(meta) = file.metadata() {
                        bytes += meta.len();
                        made = made.max(modified_ms(&meta));
                    }
                }
                found.push((key, bytes, made));
            }
            found
        })
        .await
        .map_err(Error::internal)?;
        let mut videos = Vec::with_capacity(found.len());
        for (song_key, bytes, made) in found {
            let song = mbl_db::repo::online_songs::song(&self.db, &song_key).await?;
            let played = mbl_db::repo::online_songs::last_played(&self.db, &song_key).await?;
            videos.push(SeparatedVideo {
                title: song.as_ref().map(|s| s.title.clone()),
                artist: song.and_then(|s| s.artist),
                song_key,
                bytes,
                last_played_at_ms: played.unwrap_or(0).max(made),
            });
        }
        videos.sort_by_key(|v| std::cmp::Reverse(v.last_played_at_ms));
        Ok(SeparatedVideos { total_bytes: videos.iter().map(|v| v.bytes).sum(), videos })
    }

    /// Removes a video's backing track and notes (admins).
    pub async fn remove_video(&self, actor: &Actor, key: &str) -> Result<()> {
        actor.require_admin()?;
        if self.busy(key) {
            return Err(Error::Conflict("The video is being separated now".into()));
        }
        self.remove_song(key).await
    }

    fn busy(&self, key: &str) -> bool {
        self.work.lock().is_ok_and(|w| matches!(w.get(key), Some(Work::Queued | Work::Running(_))))
    }

    /// Only the two files MBL made, then the folder when nothing else is in it.
    async fn remove_song(&self, key: &str) -> Result<()> {
        let dir = self.song_dir(key).await?;
        if !tokio::fs::try_exists(dir.join(BACKING)).await.unwrap_or(false) {
            return Err(Error::NotFound);
        }
        tokio::fs::remove_file(dir.join(BACKING)).await.map_err(Error::internal)?;
        let _ = tokio::fs::remove_file(dir.join(MELODY)).await;
        let _ = tokio::fs::remove_dir(&dir).await;
        self.set_work(key, None);
        tracing::info!(target: "mbl::ai", key, "separated video removed");
        Ok(())
    }

    /// Removes the videos played longest ago while they take more than the limit.
    pub(super) async fn keep_within_limit(&self, keep: &str) -> Result<()> {
        let limit = self.video_stems().await.limit_gb;
        if limit == 0 {
            return Ok(());
        }
        let videos = self.videos_on_disk().await?.videos;
        for key in over_limit(&videos, u64::from(limit) * GB, keep) {
            // One being played now stays locked on Windows: it goes the next time.
            if !self.busy(&key)
                && let Err(error) = self.remove_song(&key).await
            {
                tracing::warn!(target: "mbl::ai", key, %error, "could not remove a separated video");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_unplayed_go_first_and_the_new_one_stays() {
        let video = |key: &str, bytes, at| SeparatedVideo {
            song_key: key.into(),
            title: None,
            artist: None,
            bytes,
            last_played_at_ms: at,
        };
        let videos = [video("new", 5, 1), video("b", 5, 30), video("a", 5, 20), video("c", 5, 40)];
        assert_eq!(over_limit(&videos, 10, "new"), ["a", "b"]);
        assert_eq!(over_limit(&videos, 20, "new"), [""; 0]);
        assert_eq!(over_limit(&videos, 0, "new"), ["a", "b", "c"]);
    }
}
