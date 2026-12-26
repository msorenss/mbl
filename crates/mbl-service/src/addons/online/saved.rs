//! Videos a person saved in WebTV, and what they searched for last. Both follow the account.
use mbl_core::online::{OnlineRecentSearch, OnlineSavedVideo, OnlineSource};
use mbl_core::time::now_ms;
use mbl_core::{Actor, Error, Result};
use mbl_db::repo::own_lists::{self, SavedVideo};

use super::http::public_url;
use super::{Availability, OnlineService, metadata, source};

impl OnlineService {
    async fn shown(&self, video: SavedVideo) -> OnlineSavedVideo {
        let SavedVideo { mut source, picture, saved_at } = video;
        self.recall_details(&source, picture.as_deref()).await;
        self.add_details(&mut source).await;
        OnlineSavedVideo { source, saved_at }
    }

    pub async fn saved_videos(&self, actor: &Actor) -> Result<Vec<OnlineSavedVideo>> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        let mut videos = Vec::new();
        for video in own_lists::saved(&self.db, actor.user_id).await? {
            videos.push(self.shown(video).await);
        }
        Ok(videos)
    }

    /// Saves a page, with what MBL knows about it from a search or a check. `title` is what the
    /// app shows for it, used when MBL has no title of its own.
    pub async fn save_video(
        &self,
        actor: &Actor,
        url: &str,
        title: Option<&str>,
    ) -> Result<OnlineSavedVideo> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        let url = public_url(url)?;
        let mut video = source(url.as_str());
        if let Some(known) = self.repo.get(actor.user_id, &video.id).await? {
            video = known;
        }
        if video.title == video.url {
            video.title = title
                .map(|t| metadata::text(t, 300))
                .filter(|t| !t.is_empty())
                .or_else(|| url.host_str().map(str::to_owned))
                .unwrap_or_default();
        }
        // A media address can expire, so a saved video is looked up again when it is played.
        let mut video = OnlineSource {
            availability: Availability::Unchecked,
            checked_at: None,
            media_url: None,
            has_video: None,
            detail: "Saved; playback has not been checked.".into(),
            ..video
        };
        self.add_details(&mut video).await;
        let picture = self.picture_of(&video.id).await;
        let saved_at =
            own_lists::save(&self.db, actor.user_id, &video, picture.as_deref(), now_ms()).await?;
        Ok(OnlineSavedVideo { source: video, saved_at })
    }

    pub async fn remove_saved_video(&self, actor: &Actor, id: &str) -> Result<()> {
        if own_lists::remove_saved(&self.db, actor.user_id, id).await? {
            Ok(())
        } else {
            Err(Error::NotFound)
        }
    }

    /// Remembers a search the person made themself.
    pub async fn note_search(&self, actor: &Actor, query: &str) {
        if let Err(error) = own_lists::note_search(&self.db, actor.user_id, query, now_ms()).await {
            tracing::warn!(target: "mbl::online", %error, "could not remember a search");
        }
    }

    pub async fn recent_searches(&self, actor: &Actor) -> Result<Vec<OnlineRecentSearch>> {
        Self::authorize(actor)?;
        own_lists::searches(&self.db, actor.user_id).await
    }

    pub async fn forget_searches(&self, actor: &Actor, query: Option<&str>) -> Result<()> {
        own_lists::forget_searches(&self.db, actor.user_id, query).await
    }
}
