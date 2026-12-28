//! Separates videos before their turn (karaoke K7 Y7e): those added to a karaoke list or a
//! room's song queue, one at a time, when an admin has turned it on.

use std::sync::Mutex as StdMutex;

use super::*;
use crate::stems::StemState;

const MAX_WAITING: usize = 200;
/// A job that was cancelled never reports back: the next video is taken after this.
const LONGEST: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Default)]
pub(super) struct Waiting {
    keys: VecDeque<String>,
    running: bool,
}

impl Waiting {
    /// Adds videos not waiting already. True when the caller is to work them off: nobody is.
    fn add(&mut self, keys: Vec<String>) -> bool {
        for key in keys {
            if self.keys.len() < MAX_WAITING && !self.keys.contains(&key) {
                self.keys.push_back(key);
            }
        }
        !std::mem::replace(&mut self.running, true)
    }

    /// The next video; `None` ends the work.
    fn next(&mut self) -> Option<String> {
        let next = self.keys.pop_front();
        self.running = next.is_some();
        next
    }
}

pub(super) type Ahead = Arc<StdMutex<Waiting>>;

impl OnlineService {
    /// Karaoke files for tracks that will be sung soon, when MBL makes them itself.
    pub fn prepare_tracks(&self, actor: &Actor, items: Vec<mbl_core::ItemId>) {
        if let Some(made) = &self.made {
            made.prepare(actor, items);
        }
    }

    /// Asks for these videos' voices to be separated when there is time. Never fails: the
    /// songs can be sung without it.
    pub fn separate_ahead(&self, keys: Vec<String>) {
        if keys.is_empty() || self.stems.is_none() {
            return;
        }
        let service = self.clone();
        tokio::spawn(async move {
            let Some(stems) = service.stems.clone() else { return };
            let setting = stems.video_stems().await;
            if !(setting.enabled && setting.ahead && setting.engine_installed) {
                return;
            }
            if !service.ahead.lock().is_ok_and(|mut waiting| waiting.add(keys)) {
                return; // The one already running takes them.
            }
            loop {
                let next = service.ahead.lock().ok().and_then(|mut waiting| waiting.next());
                let Some(key) = next else { return };
                if let Err(error) = service.separate_one(&stems, &key).await {
                    tracing::warn!(target: "mbl::ai", song = %key, %error, "could not separate a video ahead of time");
                }
            }
        });
    }

    async fn separate_one(&self, stems: &crate::stems::StemService, key: &str) -> Result<()> {
        let Some(song) = mbl_db::repo::online_songs::song(&self.db, key).await? else {
            return Ok(());
        };
        let setting = stems.video_stems().await;
        // A karaoke version has no voice, and the admin may have changed their mind meanwhile.
        if song.version_of.is_some() || !setting.enabled || !setting.ahead {
            return Ok(());
        }
        if stems.song_status(key, true).await.state == StemState::Ready {
            return Ok(());
        }
        // Asked for at its turn: the site's addresses work for some hours only.
        let audio = self.song_audio(key).await?;
        let mut status = stems.request_song(key, audio, None).await?;
        let started = std::time::Instant::now();
        while matches!(status.state, StemState::Queued | StemState::Running)
            && started.elapsed() < LONGEST
        {
            tokio::time::sleep(Duration::from_secs(2)).await;
            status = stems.song_status(key, true).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_works_off_the_waiting_videos_each_once() {
        let mut waiting = Waiting::default();
        assert!(waiting.add(vec!["a".into(), "b".into(), "a".into()]));
        assert_eq!(waiting.next().as_deref(), Some("a"));
        assert!(!waiting.add(vec!["b".into(), "c".into()]), "someone is at it already");
        assert_eq!(waiting.next().as_deref(), Some("b"));
        assert_eq!(waiting.next().as_deref(), Some("c"));
        assert_eq!(waiting.next(), None);
        assert!(waiting.add(vec!["d".into()]), "the next one starts again");
        waiting.add((0..500).map(|n| n.to_string()).collect());
        assert_eq!(waiting.keys.len(), MAX_WAITING);
    }
}
