//! The size limit for all recordings together, and which of them are kept by hand.
use super::Dvr;
use crate::LiveTvService;
use mbl_core::{
    Actor, Error, ItemId, RecordingId, Result,
    livetv::{ArchiveFull, Recording, RecordingSettings, RecordingSettingsStatus},
};
use mbl_db::repo::{recordings, settings::SettingsRepo};

const SETTING: &str = "recording_settings";
const GB: u64 = 1024 * 1024 * 1024;

pub(super) struct ArchiveState {
    pub bytes: u64,
    pub limit: Option<u64>,
    /// Nothing more can be recorded: over the limit with nothing that may be removed.
    pub full: bool,
}

impl Dvr {
    pub(super) async fn settings(&self) -> RecordingSettings {
        // An unreadable value means the defaults, which remove nothing.
        match SettingsRepo::new(self.db.clone()).get(SETTING).await {
            Ok(raw) => raw.and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default(),
            Err(error) => {
                tracing::warn!(%error, "recording settings could not be read");
                RecordingSettings::default()
            }
        }
    }

    /// What the recordings take on disk, counting captures that are still growing.
    async fn archive_bytes(&self) -> u64 {
        let root = self.root.clone();
        tokio::task::spawn_blocking(move || {
            let Ok(entries) = std::fs::read_dir(root) else { return 0 };
            entries
                .flatten()
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_str()
                        .and_then(|name| name.split_once('.'))
                        .is_some_and(|(id, _)| id.parse::<i64>().is_ok())
                })
                .filter_map(|entry| entry.metadata().ok())
                .filter(std::fs::Metadata::is_file)
                .map(|meta| meta.len())
                .sum()
        })
        .await
        .unwrap_or(0)
    }

    pub(super) async fn archive_state(&self) -> ArchiveState {
        let settings = self.settings().await;
        let bytes = self.archive_bytes().await;
        let limit = settings.archive_limit_gb.map(|gb| u64::from(gb) * GB);
        let full = match limit {
            Some(limit) if bytes >= limit => {
                settings.when_full == ArchiveFull::StopRecording
                    || recordings::removable_rows(&self.db).await.is_ok_and(|rows| rows.is_empty())
            }
            _ => false,
        };
        ArchiveState { bytes, limit, full }
    }

    /// Remove watched, then old recordings until the archive is within its limit.
    pub(super) async fn make_room_locked(&self, playing: &[ItemId]) -> Result<()> {
        let settings = self.settings().await;
        let (Some(gb), ArchiveFull::RemoveOldest) = (settings.archive_limit_gb, settings.when_full)
        else {
            return Ok(());
        };
        let limit = u64::from(gb) * GB;
        let mut bytes = self.archive_bytes().await;
        if bytes <= limit {
            return Ok(());
        }
        let rows = recordings::removable_rows(&self.db).await?;
        for (id, item, size) in
            rows.into_iter().filter(|r| !playing.contains(&ItemId(r.1))).take(16)
        {
            match self.delete_locked(RecordingId(id)).await {
                Ok(_) => {
                    tracing::info!(
                        recording_id = id,
                        item_id = item,
                        "recording removed: the archive is over its size limit"
                    );
                    bytes = bytes.saturating_sub(u64::try_from(size).unwrap_or(0));
                }
                Err(error) => {
                    tracing::warn!(recording_id = id, %error, "recording could not be removed");
                }
            }
            if bytes <= limit {
                break;
            }
        }
        Ok(())
    }
}

impl LiveTvService {
    fn recordings_dvr(&self) -> Result<&Dvr> {
        self.dvr.as_ref().ok_or_else(|| Error::Unavailable("DVR storage is not configured".into()))
    }

    pub async fn recording_settings(&self, actor: &Actor) -> Result<RecordingSettingsStatus> {
        if !actor.is_admin {
            return Err(Error::Forbidden);
        }
        let dvr = self.recordings_dvr()?;
        let status = dvr.storage_status().await;
        Ok(RecordingSettingsStatus {
            settings: dvr.settings().await,
            archive_bytes: status.archive_bytes,
            available_bytes: status.available_bytes,
        })
    }

    pub async fn save_recording_settings(
        &self,
        actor: &Actor,
        settings: RecordingSettings,
    ) -> Result<RecordingSettingsStatus> {
        if !actor.is_admin {
            return Err(Error::Forbidden);
        }
        if settings.archive_limit_gb == Some(0) {
            return Err(Error::Validation("The size limit must be at least 1 GB".into()));
        }
        let raw = serde_json::to_string(&settings).map_err(Error::internal)?;
        SettingsRepo::new(self.recordings_dvr()?.db.clone()).set(SETTING, &raw).await?;
        self.recording_settings(actor).await
    }

    /// Keep a recording when room is made, or let it go like the others.
    pub async fn keep_recording(
        &self,
        actor: &Actor,
        id: RecordingId,
        keep: bool,
    ) -> Result<Recording> {
        if !self.get_recording_for(actor, id).await?.can_delete {
            return Err(Error::Forbidden);
        }
        if !recordings::set_keep(&self.recordings_dvr()?.db, id, keep).await? {
            return Err(Error::NotFound);
        }
        self.get_recording_for(actor, id).await
    }
}
