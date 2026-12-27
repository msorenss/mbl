//! Karaoke files from USDB without anyone choosing them: when an admin has turned it on, MBL
//! looks for a song's file the first time its lyrics or notes are asked for. Every client gets
//! it that way, since they all read the same addresses.
//!
//! A file someone put beside the track or chose for a video always goes first. A lookup goes on
//! in the background when it takes longer than a client should wait; the file is there the next
//! time then.

use std::collections::HashMap;
use std::future::Future;

use mbl_db::repo::usdb_automatic as repo;
use tokio::sync::watch;

use super::*;
use crate::spotify::matching::{same_song, search_words};
use crate::ultrastar::UltraStar;

/// How long an answer about a track waits for USDB: the apps give up after eight seconds, and
/// other lyrics may have to be looked up after this.
const TRACK_WAIT: Duration = Duration::from_secs(4);
/// The same for a video, where up to three song pages are read too.
pub(crate) const VIDEO_WAIT: Duration = Duration::from_secs(8);
/// USDB is asked again for a song it had no file for after this long.
const MISS_FRESH_MS: i64 = 30 * 24 * 3600 * 1000;
/// USDB is left alone for this long after it failed or refused the account.
const PAUSE: Duration = Duration::from_secs(10 * 60);
/// Songs looked for or waiting at a time; more are left for the next time they are played.
const MAX_RUNNING: usize = 20;
/// Song pages read, and files fetched, for one song.
const MAX_CANDIDATES: usize = 3;
/// A file whose notes go on after the music ends belongs to another recording.
const LONGEST_OVERRUN_MS: i64 = 2_000;
/// So does one that ends long before it.
const LONGEST_OUTRO_MS: i64 = 90_000;

#[derive(Debug, Default)]
pub(super) struct Automatic {
    /// Lookups going on, by song. The sender goes when the lookup is done.
    running: HashMap<String, watch::Receiver<()>>,
    paused_until: Option<Instant>,
}

impl Automatic {
    pub(super) fn resume(&mut self) {
        self.paused_until = None;
    }
}

/// The song to find a file for.
#[derive(Debug, Clone)]
pub(crate) struct WantedSong {
    pub artist: String,
    pub title: String,
    pub duration_ms: Option<i64>,
    /// The YouTube video that is played, when it is one.
    pub video: Option<String>,
    /// USDB songs whose files an administrator took away from this song.
    pub rejected: Vec<i64>,
}

/// Whether the switch is on (and there is an account to use).
async fn is_on(db: &Db) -> Result<bool> {
    let repo = SettingsRepo::new(db.clone());
    Ok(repo.get(KEY_AUTOMATIC).await?.as_deref() == Some("true")
        && repo.get(KEY_USER).await?.is_some_and(|u| !u.is_empty())
        && repo.get(KEY_PASSWORD).await?.is_some_and(|p| !p.is_empty()))
}

/// The file MBL fetched for the track by itself, while the switch is on, and the USDB song it
/// is from.
pub(crate) async fn track_file(db: &Db, item: ItemId) -> Result<Option<(UltraStar, Option<i64>)>> {
    if !is_on(db).await? {
        return Ok(None);
    }
    let Some(row) = repo::track(db, item).await? else { return Ok(None) };
    let file = row.text.and_then(|text| crate::ultrastar::parse(&text));
    Ok(file.map(|file| (file, row.usdb_id)))
}

/// The tracks with a file MBL fetched by itself, while the switch is on.
pub(crate) async fn track_files(db: &Db) -> Result<Vec<(ItemId, String)>> {
    if is_on(db).await? { repo::tracks_with_file(db).await } else { Ok(Vec::new()) }
}

/// Whether a miss remembered at `checked_at` still counts.
pub(crate) fn still_missing(checked_at: i64) -> bool {
    mbl_core::time::now_ms() - checked_at < MISS_FRESH_MS
}

/// Whether the file's notes end where music of this length would let them.
fn fits(file: &UltraStar, duration_ms: Option<i64>) -> bool {
    let Some(length) = duration_ms.filter(|ms| *ms > 0) else { return true };
    let last = file
        .voices
        .iter()
        .flat_map(|v| &v.lines)
        .flat_map(|l| &l.notes)
        .map(|n| n.start_ms.saturating_add(n.duration_ms))
        .max()
        .and_then(|ms| i64::try_from(ms).ok());
    last.is_some_and(|end| end <= length + LONGEST_OVERRUN_MS && end >= length - LONGEST_OUTRO_MS)
}

impl UsdbService {
    /// Whether MBL is to fetch files by itself. A setting that cannot be read counts as off.
    pub(crate) async fn is_automatic(&self) -> bool {
        is_on(&self.db).await.unwrap_or(false)
    }

    /// Looks for the track's file when it has none and the caller may open the track. Never
    /// fails: the song plays without it.
    pub(crate) async fn look_for_track(&self, actor: &Actor, item: ItemId) {
        if !self.is_automatic().await {
            return;
        }
        match self.track_needs_file(actor, item).await {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                tracing::warn!(target: "mbl::usdb", item = item.0, %error, "could not look for a karaoke file");
                return;
            }
        }
        let service = self.clone();
        self.once(&format!("item:{}", item.0), TRACK_WAIT, async move {
            service.fetch_for_track(item).await
        })
        .await;
    }

    async fn track_needs_file(&self, actor: &Actor, item: ItemId) -> Result<bool> {
        let detail = items::detail(&self.db, &ItemFilter::for_user(actor), item).await?;
        if !detail.is_some_and(|d| d.kind == MediaKind::Track) {
            return Ok(false);
        }
        if let Some(row) = repo::track(&self.db, item).await?
            && (row.text.is_some() || still_missing(row.checked_at))
        {
            return Ok(false);
        }
        Ok(!self.has_own_file(item).await?)
    }

    /// Whether a karaoke file lies beside the track's audio.
    async fn has_own_file(&self, item: ItemId) -> Result<bool> {
        for part in media::parts_for_item(&self.db, item).await? {
            if crate::ultrastar::find_for(Path::new(&part.path)).await.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Takes away the file MBL fetched for the track by itself from USDB song `song_id`, and
    /// does not fetch that one for it again (admins). The next one that fits is looked for when
    /// the song is asked for again. Not found when the track uses another file.
    pub async fn reject_for_track(&self, actor: &Actor, item: ItemId, song_id: i64) -> Result<()> {
        actor.require_admin()?;
        items::detail(&self.db, &ItemFilter::for_user(actor), item)
            .await?
            .ok_or(Error::NotFound)?;
        // A file beside the music is somebody's own and goes first.
        if self.has_own_file(item).await?
            || !repo::reject_track(&self.db, item, song_id, mbl_core::time::now_ms()).await?
        {
            return Err(Error::NotFound);
        }
        tracing::info!(target: "mbl::usdb", item = item.0, song = song_id, "karaoke file rejected");
        Ok(())
    }

    async fn fetch_for_track(&self, item: ItemId) -> Result<()> {
        let meta = mbl_db::repo::lyrics::track_lookup_meta(&self.db, item).await?;
        let rejected = repo::rejected_for_track(&self.db, item).await?;
        let wanted = meta.and_then(|meta| {
            Some(WantedSong {
                artist: meta.artist?,
                title: meta.title,
                duration_ms: meta.duration_secs.and_then(|s| i64::try_from(s * 1000).ok()),
                video: None,
                rejected,
            })
        });
        let found = match &wanted {
            Some(wanted) => self.find_file(wanted).await?,
            None => None,
        };
        let now = mbl_core::time::now_ms();
        repo::save_track(
            &self.db,
            item,
            found.as_ref().map(|(id, text)| (*id, text.as_str())),
            now,
        )
        .await?;
        if let Some((id, text)) = found {
            self.record(item, &text, "usdb", Some(id)).await?;
            tracing::info!(target: "mbl::usdb", item = item.0, song = id, "karaoke file fetched");
        }
        Ok(())
    }

    /// The song's file on USDB: the one made for the video that is played, else the most viewed
    /// of those with the same artist, title and kind of recording whose length fits. Those an
    /// administrator took away from the song are left out.
    pub(crate) async fn find_file(&self, wanted: &WantedSong) -> Result<Option<(i64, String)>> {
        let (artist, title) = search_words(&wanted.artist, &wanted.title);
        if artist.is_empty() || title.is_empty() {
            return Ok(None);
        }
        let mut songs = self.find_songs(&artist, &title).await?;
        songs.retain(|s| {
            !wanted.rejected.contains(&s.id)
                && same_song((&s.artist, &s.title), (&wanted.artist, &wanted.title))
        });
        songs.sort_by_key(|s| std::cmp::Reverse(s.views));
        songs.truncate(MAX_CANDIDATES);
        let mut same_video = false;
        if let Some(video) = &wanted.video {
            for at in 0..songs.len() {
                if self.videos_of(songs[at].id).await?.contains(video) {
                    songs[..=at].rotate_right(1);
                    same_video = true;
                    break;
                }
            }
        }
        for (at, song) in songs.iter().enumerate() {
            let text = match self.text_of(song.id).await {
                Ok(text) => text,
                Err(Error::NotFound) => continue,
                Err(error) => return Err(error),
            };
            let Some(file) = crate::ultrastar::parse(&text) else { continue };
            let made_for_it = same_video && at == 0;
            if !file.sung_notes().is_empty() && (made_for_it || fits(&file, wanted.duration_ms)) {
                return Ok(Some((song.id, text)));
            }
        }
        Ok(None)
    }

    /// Runs `work` for `song` in the background unless it is running, and waits for it, `wait`
    /// at most. After a failure USDB is left alone for a while.
    pub(crate) async fn once<F>(&self, song: &str, wait: Duration, work: F)
    where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        let mut done = {
            let Ok(mut state) = self.automatic.lock() else { return };
            if let Some(running) = state.running.get(song) {
                running.clone()
            } else {
                if state.running.len() >= MAX_RUNNING
                    || state.paused_until.is_some_and(|until| until > Instant::now())
                {
                    return;
                }
                let (finished, done) = watch::channel(());
                state.running.insert(song.to_owned(), done.clone());
                let shared = self.automatic.clone();
                let song = song.to_owned();
                tokio::spawn(async move {
                    let result = work.await;
                    if let Ok(mut state) = shared.lock() {
                        state.running.remove(&song);
                        if result.is_err() {
                            state.paused_until = Some(Instant::now() + PAUSE);
                        }
                    }
                    if let Err(error) = result {
                        tracing::warn!(target: "mbl::usdb", %song, %error, "could not fetch a karaoke file; trying again in ten minutes");
                    }
                    drop(finished);
                });
                done
            }
        };
        // Ends with an error when the sender is gone, which is what is waited for.
        let _ = tokio::time::timeout(wait, done.changed()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(last_beat: u32) -> UltraStar {
        // 300 BPM: a beat is 50 ms.
        let text =
            format!("#TITLE:A\n#ARTIST:B\n#BPM:300\n#GAP:0\n: 0 4 5 La\n: {last_beat} 4 5 la\nE\n");
        crate::ultrastar::parse(&text).unwrap()
    }

    #[test]
    fn a_file_for_a_longer_or_much_shorter_recording_does_not_fit() {
        let file = file(3_600); // Ends at 180.2 s.
        assert!(fits(&file, Some(200_000)));
        assert!(fits(&file, Some(179_000)));
        assert!(!fits(&file, Some(150_000)));
        assert!(!fits(&file, Some(300_000)));
        assert!(fits(&file, None), "an unknown length rules nothing out");
    }

    #[tokio::test]
    async fn one_lookup_serves_everyone_who_asks_and_a_failure_pauses() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let path = camino::Utf8Path::from_path(dir.path()).unwrap().join("mbl.db");
        let db = Db::connect(&path, &mbl_db::DbOptions::default()).await.unwrap();
        let service = UsdbService::new(db);
        let runs = std::sync::Arc::new(AtomicU32::new(0));
        let work = |fails: bool| {
            let runs = runs.clone();
            async move {
                runs.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(100)).await;
                if fails { Err(Error::External("down".into())) } else { Ok(()) }
            }
        };
        let wait = Duration::from_secs(5);
        tokio::join!(service.once("a", wait, work(false)), service.once("a", wait, work(false)));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        // Not waited for longer than asked, but finished all the same.
        service.once("b", Duration::from_millis(1), work(true)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        service.once("c", wait, work(false)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 2, "paused");
        service.automatic.lock().unwrap().resume();
        service.once("c", wait, work(false)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }
}
