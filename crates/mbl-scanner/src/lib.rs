//! Library filesystem walking, change detection and watching.
//!
//! A scan walks the library roots, compares files with known parts (path, size, mtime), detects
//! moves by quick hash, probes new/changed files with bounded concurrency, writes items in batched
//! transactions, and marks vanished files as missing (never deleting them).

mod book;
mod hash;
pub mod subtitles;
pub mod watch;
mod write;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use mbl_core::events::{Event, EventBus};
use mbl_core::{Error, ItemId, LibraryId, LibraryKind, PartId, Result, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::libraries::{LibrariesRepo, Library};
use mbl_db::repo::media::{self, PartFile};
use mbl_jobs::{JobCtx, JobHandler, JobQueue, Priority};
use mbl_probe::{DEFAULT_PROBE_TIMEOUT, FfTools, MediaInfo};
use serde_json::json;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

pub use mbl_parser::walk::{self, AUDIO_EXTS, FoundFile, VIDEO_EXTS};
pub use watch::{LibraryWatcher, WatchConfig};
pub use write::sort_title;

pub const SCAN_JOB: &str = mbl_jobs::kinds::LIBRARY_SCAN;
pub const MATCH_JOB: &str = mbl_jobs::kinds::METADATA_MATCH;
/// Files written per transaction.
const BATCH: usize = 50;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanStats {
    pub files_seen: usize,
    pub unchanged: usize,
    pub probed: usize,
    pub added: usize,
    pub changed: usize,
    pub moved: usize,
    pub missing: usize,
    pub failed: usize,
    pub new_items: usize,
    pub unavailable_roots: Vec<String>,
    pub available_roots: usize,
}

/// A file reported by a storage node, relative to its library root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub rel: String,
    pub size: i64,
    pub mtime: i64,
    /// The node cannot read it as media: keep what is known, but do not ask for it.
    pub unreadable: bool,
    /// Names of the subtitle files beside it; `None` from nodes that do not tell.
    pub subtitles: Option<Vec<String>>,
}

impl RemoteFile {
    /// Its subtitle files as (name, path), below `prefix`.
    fn sidecars(&self, prefix: &str) -> Vec<(String, String)> {
        let folder = self.rel.rsplit_once('/').map_or("", |(folder, _)| folder);
        let slash = if folder.is_empty() { "" } else { "/" };
        self.subtitles
            .iter()
            .flatten()
            .filter(|n| !n.contains(['/', '\\', '\0']))
            .filter(|n| subtitles::parse_sidecar_filename(self.stem(), n).is_some())
            .map(|n| (n.clone(), format!("{prefix}{folder}{slash}{n}")))
            .collect()
    }

    fn stem(&self) -> &str {
        let name = self.rel.rsplit('/').next().unwrap_or_default();
        name.rsplit_once('.').map_or(name, |(stem, _)| stem)
    }
}

/// Outcome of comparing a node listing with the catalog.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RemoteReconcile {
    /// New or changed files to probe now.
    pub need: Vec<String>,
    /// Further new or changed files left for the next sync.
    pub deferred: usize,
    pub unchanged: usize,
    pub missing: usize,
    /// The listing is empty although files are known: nothing was marked missing.
    pub looks_unmounted: bool,
}

#[derive(Clone)]
pub struct Scanner {
    db: Db,
    tools: Option<FfTools>,
    events: EventBus,
    jobs: Option<JobQueue>,
    probe_concurrency: usize,
}

struct Probed {
    file: FoundFile,
    existing: Option<PartId>,
    hash: Option<Vec<u8>>,
    info: Result<MediaInfo>,
}

impl Scanner {
    pub fn new(
        db: Db,
        tools: Option<FfTools>,
        events: EventBus,
        jobs: Option<JobQueue>,
        probe_concurrency: usize,
    ) -> Self {
        Self { db, tools, events, jobs, probe_concurrency: probe_concurrency.max(1) }
    }

    /// Scan one library. `on_progress` receives `0.0..=1.0`.
    pub async fn scan(
        &self,
        library_id: LibraryId,
        cancel: &CancellationToken,
        on_progress: impl Fn(f32) + Send + Sync,
    ) -> Result<ScanStats> {
        self.scan_folders(library_id, &[], cancel, on_progress).await
    }

    /// Scan only `folders` (the whole library when empty). Folders outside the library's roots
    /// are ignored; known files outside them are left untouched.
    pub async fn scan_folders(
        &self,
        library_id: LibraryId,
        folders: &[String],
        cancel: &CancellationToken,
        on_progress: impl Fn(f32) + Send + Sync,
    ) -> Result<ScanStats> {
        let started = std::time::Instant::now();
        let mut library =
            LibrariesRepo::new(self.db.clone()).get(library_id).await?.ok_or(Error::NotFound)?;
        // DVR publishes only finalized, probed files atomically. A filesystem scan could
        // otherwise import an active/failed recording and bypass that publication gate.
        if mbl_db::repo::dvr::is_library(&self.db, library_id).await? {
            on_progress(1.0);
            return Ok(ScanStats::default());
        }
        // Folders on storage nodes are kept in sync by their node, not by walking a filesystem.
        let on_node = |path: &str| path.starts_with(mbl_core::NODE_URI_SCHEME);
        let folders_in_all = library.paths.len();
        library.paths.retain(|p| !on_node(p));
        if library.paths.is_empty() && folders_in_all > 0 {
            on_progress(1.0);
            return Ok(ScanStats::default());
        }
        let tools = self
            .tools
            .clone()
            .ok_or_else(|| Error::Unavailable("ffprobe is not available; install FFmpeg".into()))?;
        tracing::info!(library_id = library_id.0, "library scan started");
        let mut stats = ScanStats::default();

        let known: HashMap<String, PartFile> = media::parts_for_library(&self.db, library_id)
            .await?
            .into_iter()
            .filter(|p| !on_node(&p.path))
            .map(|p| (p.path.clone(), p))
            .collect();

        let (found, unavailable) = self.walk_roots(&library, folders, &known, &mut stats).await?;
        if stats.available_roots == 0 && !stats.unavailable_roots.is_empty() {
            return Ok(stats);
        }
        stats.files_seen = found.len();

        let sorted = sort_found(found, &known, folders, &unavailable, &mut stats);
        // Hash new files; a match with a vanished part of the same size is a move.
        let hashes = self.hash_all(&sorted.new_files).await;
        let moves = pair_moves(sorted.new_files, hashes, &sorted.vanished);

        let now = now_ms();
        self.record_moves_and_missing(
            &sorted.reappeared,
            &moves,
            &sorted.vanished,
            now,
            &mut stats,
        )
        .await?;
        stats.moved = moves.moved.len();

        // Probe changed + new files; extras last, so the movie they belong to is written first.
        let mut work: Vec<(FoundFile, Option<PartId>, Option<Vec<u8>>)> =
            sorted.changed.into_iter().map(|(f, id)| (f, Some(id), None)).collect();
        work.extend(moves.new_files.into_iter().map(|(f, h)| (f, None, h)));
        work.sort_by_key(|(f, _, _)| mbl_parser::classify_extra(f.relative()).is_some());
        let total = work.len();
        let new_top_items = self
            .import_files(&library, &tools, work, now, cancel, &on_progress, &mut stats)
            .await?;

        stats.new_items = new_top_items.len();
        if library.kind == LibraryKind::Music {
            // Albums and artists scanned before pictures and genres were read get them now.
            match write::fill_music_details(&self.db, &library).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(
                    library_id = library_id.0,
                    items = n,
                    "music pictures and genres filled in"
                ),
                Err(e) => {
                    tracing::warn!(library_id = library_id.0, error = %e, "could not fill in music pictures")
                }
            }
        }
        self.queue_follow_up(&library, new_top_items, total).await?;
        media::touch_library_paths(&self.db, library_id, now).await?;
        // One show per series, also across folders and after metadata renamed one.
        match media::merge_duplicate_shows(&self.db, library_id).await {
            Ok(0) => {}
            Ok(n) => {
                tracing::info!(library_id = library_id.0, merged = n, "merged duplicate shows")
            }
            Err(error) => tracing::warn!(%error, "could not merge duplicate shows"),
        }
        self.events.publish(Event::ScanProgress {
            library_id,
            scanned: total as u64,
            total: Some(total as u64),
            done: true,
        });
        self.events.publish(Event::LibraryUpdated { library_id });
        self.events.publish(Event::ScanCompleted {
            library_id,
            added: stats.new_items as u64,
            missing: stats.missing as u64,
        });
        tracing::info!(library_id = library_id.0, elapsed = ?started.elapsed(), ?stats, "scan finished");
        Ok(stats)
    }

    /// Walks the library's roots (or the `folders` inside them), off the executor. A root
    /// that cannot be read is reported and its prefix returned, so its files are not marked
    /// missing.
    async fn walk_roots(
        &self,
        library: &Library,
        folders: &[String],
        known: &HashMap<String, PartFile>,
        stats: &mut ScanStats,
    ) -> Result<(Vec<FoundFile>, Vec<String>)> {
        let sep = std::path::MAIN_SEPARATOR;
        let mut found = Vec::new();
        let mut unavailable = Vec::new();
        for root in &library.paths {
            let prefix = format!("{root}{sep}");
            let starts: Vec<String> = if folders.is_empty() {
                vec![root.clone()]
            } else {
                folders.iter().filter(|f| *f == root || f.starts_with(&prefix)).cloned().collect()
            };
            if starts.is_empty() {
                continue;
            }
            let has_known = known.keys().any(|p| p.starts_with(&prefix));
            let (root_c, kind) = (root.clone(), library.kind);
            let files = tokio::task::spawn_blocking(move || {
                walk::root_available(&root_c, has_known).then(|| {
                    starts
                        .iter()
                        .flat_map(|s| walk::walk_from(&root_c, s, kind))
                        .collect::<Vec<_>>()
                })
            })
            .await
            .map_err(Error::internal)?;
            match files {
                Some(f) => {
                    stats.available_roots += 1;
                    found.extend(f);
                }
                None => {
                    tracing::warn!(
                        library_id = library.id.0,
                        root,
                        "library root unavailable; not marking files missing"
                    );
                    self.events.publish(Event::LibraryUnavailable {
                        library_id: library.id,
                        path: root.clone(),
                    });
                    unavailable.push(prefix);
                    stats.unavailable_roots.push(root.clone());
                }
            }
        }
        Ok((found, unavailable))
    }

    /// Writes the outcome of comparing with the catalogue: files back again, moved files at
    /// their new path, and files that went missing (once, keeping the first time).
    async fn record_moves_and_missing(
        &self,
        reappeared: &[PartId],
        moves: &Moves,
        vanished: &[&PartFile],
        now: i64,
        stats: &mut ScanStats,
    ) -> Result<()> {
        let mut tx = self.db.write.begin().await?;
        for id in reappeared {
            media::clear_missing(&mut tx, *id).await?;
        }
        for (id, file) in &moves.moved {
            tracing::info!(part_id = %id, to = %file.path, "file moved");
            media::move_part(&mut tx, *id, &file.path, file.mtime).await?;
        }
        let moved: HashSet<PartId> = moves.moved.iter().map(|(id, _)| *id).collect();
        for part in vanished.iter().filter(|p| !moved.contains(&p.id) && p.missing_since.is_none())
        {
            media::set_missing(&mut tx, part.id, now).await?;
            stats.missing += 1;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Probes `work` in chunks of [`BATCH`] and writes each chunk in one transaction, with
    /// progress after each. Returns the new top-level items (films, shows, albums …).
    #[allow(clippy::too_many_arguments)]
    async fn import_files(
        &self,
        library: &Library,
        tools: &FfTools,
        work: Vec<(FoundFile, Option<PartId>, Option<Vec<u8>>)>,
        now: i64,
        cancel: &CancellationToken,
        on_progress: &(impl Fn(f32) + Send + Sync),
        stats: &mut ScanStats,
    ) -> Result<Vec<ItemId>> {
        let library_id = library.id;
        let total = work.len();
        let mut new_top_items: Vec<ItemId> = Vec::new();
        let mut done = 0usize;
        on_progress(if total == 0 { 1.0 } else { 0.0 });

        let mut iter = work.into_iter().peekable();
        while iter.peek().is_some() {
            if cancel.is_cancelled() {
                tracing::info!(library_id = %library_id, "scan cancelled");
                break;
            }
            let chunk: Vec<_> = iter.by_ref().take(BATCH).collect();
            let probed = self.probe_all(tools, chunk).await;
            stats.probed += probed.len();
            let mut tx = self.db.write.begin().await?;
            for p in probed {
                match self.write_one(&mut tx, library_id, library.kind, &p, now).await {
                    Ok(Some(items)) => {
                        stats.added += 1;
                        new_top_items.extend(items);
                    }
                    Ok(None) => stats.changed += 1,
                    Err(e) => {
                        stats.failed += 1;
                        tracing::warn!(path = %p.file.path, error = %e, "could not import file");
                    }
                }
            }
            tx.commit().await?;
            done += BATCH.min(total - done);
            on_progress(done as f32 / total.max(1) as f32);
            self.events.publish(Event::ScanProgress {
                library_id,
                scanned: done as u64,
                total: Some(total as u64),
                done: false,
            });
        }
        Ok(new_top_items)
    }

    /// Jobs after a scan: covers for books, metadata matching for new titles (and older ones
    /// without metadata, or whose NFO changed), and, when files were probed, trickplay,
    /// subtitles, intro markers and music analysis.
    async fn queue_follow_up(
        &self,
        library: &Library,
        new_top_items: Vec<ItemId>,
        total: usize,
    ) -> Result<()> {
        let Some(jobs) = &self.jobs else { return Ok(()) };
        let library_id = library.id;
        let books =
            matches!(library.kind, mbl_core::LibraryKind::Audiobook | mbl_core::LibraryKind::Book);
        if books {
            // Books and audiobooks are not looked up on TMDB: their covers come from the files.
            for id in new_top_items {
                jobs.enqueue(
                    mbl_jobs::kinds::ARTWORK_FETCH,
                    &json!({ "itemId": id }),
                    Priority::Normal,
                )
                .await?;
            }
        } else {
            let mut to_match: HashSet<ItemId> = new_top_items.into_iter().collect();
            // Automatically look for metadata on any existing items in this library that lack metadata if enabled
            let auto_fetch = mbl_db::repo::settings::SettingsRepo::new(self.db.clone())
                .get("auto_fetch_missing_metadata")
                .await
                .ok()
                .flatten()
                .map(|v| v != "false")
                .unwrap_or(true);
            if auto_fetch {
                let missing =
                    mbl_db::repo::metadata::top_level_items_without_metadata(&self.db, library_id)
                        .await
                        .unwrap_or_default();
                to_match.extend(missing);
            }
            // Items whose NFO files changed since their metadata was stored.
            if library.paths.iter().any(|p| !p.starts_with(mbl_core::NODE_URI_SCHEME)) {
                let mut files = mbl_db::repo::metadata::files_by_top_item(&self.db, library_id)
                    .await
                    .unwrap_or_default();
                files.retain(|(.., path)| !path.starts_with(mbl_core::NODE_URI_SCHEME));
                let changed = tokio::task::spawn_blocking(move || changed_nfo_items(&files))
                    .await
                    .unwrap_or_default();
                to_match.extend(changed);
            }
            for id in to_match {
                jobs.enqueue(MATCH_JOB, &json!({ "itemId": id }), Priority::Normal).await?;
            }
        }
        if total == 0 {
            return Ok(());
        }
        let library_job = json!({"libraryId": library_id});
        if matches!(
            library.kind,
            mbl_core::LibraryKind::Movie
                | mbl_core::LibraryKind::Show
                | mbl_core::LibraryKind::HomeVideo
        ) {
            jobs.enqueue(mbl_jobs::kinds::MEDIA_TRICKPLAY, &library_job, Priority::Idle).await?;
            // Subtitles inside the files, ready before anyone presses play.
            jobs.enqueue(mbl_jobs::kinds::MEDIA_SUBTITLES, &library_job, Priority::Idle).await?;
            // Intro and credits markers for "Skip intro" / "Skip credits".
            if !matches!(library.kind, mbl_core::LibraryKind::HomeVideo) {
                jobs.enqueue(mbl_jobs::kinds::MEDIA_INTRO_DETECT, &library_job, Priority::Idle)
                    .await?;
            }
        }
        // Sonic analysis for radio and mixes.
        if library.kind == mbl_core::LibraryKind::Music {
            jobs.enqueue(mbl_jobs::kinds::MUSIC_ANALYSIS, &library_job, Priority::Idle).await?;
        }
        Ok(())
    }

    /// Compare a storage node's listing for `root` with the known parts: unchanged files are kept,
    /// vanished ones marked missing, and up to `limit` new or changed relative paths returned for
    /// probing on the node. With `may_be_unmounted` an empty listing where files are known changes
    /// nothing: it looks like a drive that is not connected.
    pub async fn reconcile_remote(
        &self,
        library_id: LibraryId,
        root: &str,
        files: &[RemoteFile],
        limit: usize,
        may_be_unmounted: bool,
    ) -> Result<RemoteReconcile> {
        let prefix = format!("{root}/");
        let known: HashMap<String, PartFile> = media::parts_for_library(&self.db, library_id)
            .await?
            .into_iter()
            .filter(|p| p.path.starts_with(&prefix))
            .map(|p| (p.path.clone(), p))
            .collect();
        let mut out = RemoteReconcile::default();
        if may_be_unmounted && files.is_empty() && known.values().any(|p| p.missing_since.is_none())
        {
            out.looks_unmounted = true;
            return Ok(out);
        }
        let subtitles = media::node_subtitles(&self.db, library_id).await?;
        let none = HashSet::new();
        let mut seen = HashSet::new();
        let mut reappeared = Vec::new();
        for file in files {
            let path = format!("{prefix}{}", file.rel);
            match known.get(&path) {
                Some(part)
                    if file.unreadable
                        || part.size == file.size
                            && part.mtime == file.mtime
                            && (file.subtitles.is_none()
                                || file
                                    .sidecars(&prefix)
                                    .into_iter()
                                    .map(|(_, path)| path)
                                    .collect::<HashSet<_>>()
                                    == *subtitles.get(&part.id).unwrap_or(&none)) =>
                {
                    out.unchanged += 1;
                    if part.missing_since.is_some() {
                        reappeared.push(part.id);
                    }
                }
                None if file.unreadable => {}
                _ if out.need.len() < limit => out.need.push(file.rel.clone()),
                _ => out.deferred += 1,
            }
            seen.insert(path);
        }
        let now = now_ms();
        let mut tx = self.db.write.begin().await?;
        for id in reappeared {
            media::clear_missing(&mut tx, id).await?;
        }
        for part in known.values() {
            if !seen.contains(&part.path) && part.missing_since.is_none() {
                media::set_missing(&mut tx, part.id, now).await?;
                out.missing += 1;
            }
        }
        tx.commit().await?;
        if out.missing > 0 {
            self.events.publish(Event::LibraryUpdated { library_id });
        }
        Ok(out)
    }

    /// Marks everything below `root` missing: the node does not share that folder any more.
    pub async fn forget_remote(&self, library_id: LibraryId, root: &str) -> Result<usize> {
        let prefix = format!("{root}/");
        let now = now_ms();
        let mut missing = 0;
        let mut tx = self.db.write.begin().await?;
        for part in media::parts_for_library(&self.db, library_id).await? {
            if part.path.starts_with(&prefix) && part.missing_since.is_none() {
                media::set_missing(&mut tx, part.id, now).await?;
                missing += 1;
            }
        }
        tx.commit().await?;
        if missing > 0 {
            self.events.publish(Event::LibraryUpdated { library_id });
        }
        Ok(missing)
    }

    /// Tells clients that the contents of a library changed.
    pub fn library_changed(&self, library_id: LibraryId) {
        self.events.publish(Event::LibraryUpdated { library_id });
    }

    /// Import node files probed on the node (`root` is the library's node root).
    pub async fn import_remote(
        &self,
        library_id: LibraryId,
        root: &str,
        files: Vec<(RemoteFile, MediaInfo)>,
    ) -> Result<ScanStats> {
        let library =
            LibrariesRepo::new(self.db.clone()).get(library_id).await?.ok_or(Error::NotFound)?;
        let prefix = format!("{root}/");
        let known: HashMap<String, PartId> = media::parts_for_library(&self.db, library_id)
            .await?
            .into_iter()
            .filter(|p| p.path.starts_with(&prefix))
            .map(|p| (p.path, p.id))
            .collect();
        let now = now_ms();
        let mut stats = ScanStats::default();
        let mut new_top_items = Vec::new();
        let mut tx = self.db.write.begin().await?;
        for (file, mut info) in files {
            let path = format!("{prefix}{}", file.rel);
            // Only the names the node lists count, never paths it made up itself.
            info.streams.retain(|s| s.external_path.is_none());
            let next = info.streams.iter().map(|s| s.index + 1).max().unwrap_or(0);
            info.streams.extend(subtitles::sidecar_streams(
                file.stem(),
                file.sidecars(&prefix),
                next,
            ));
            let probed = Probed {
                existing: known.get(&path).copied(),
                file: FoundFile { path, root: root.to_owned(), size: file.size, mtime: file.mtime },
                hash: None,
                info: Ok(info),
            };
            match self.write_one(&mut tx, library_id, library.kind, &probed, now).await {
                Ok(Some(items)) => {
                    stats.added += 1;
                    new_top_items.extend(items);
                }
                Ok(None) => stats.changed += 1,
                Err(e) => {
                    stats.failed += 1;
                    tracing::warn!(path = %probed.file.path, error = %e, "could not import node file");
                }
            }
        }
        tx.commit().await?;
        stats.new_items = new_top_items.len();
        if let Some(jobs) = &self.jobs {
            for id in new_top_items.iter().collect::<HashSet<_>>() {
                jobs.enqueue(MATCH_JOB, &json!({ "itemId": id }), Priority::Normal).await?;
            }
        }
        media::touch_library_paths(&self.db, library_id, now).await?;
        self.events.publish(Event::LibraryUpdated { library_id });
        Ok(stats)
    }

    /// Returns `Some(new top-level items)` for an added file, `None` for an updated one.
    async fn write_one(
        &self,
        conn: &mut sqlx::SqliteConnection,
        library_id: LibraryId,
        kind: mbl_core::LibraryKind,
        p: &Probed,
        now: i64,
    ) -> Result<Option<Vec<ItemId>>> {
        let info = p.info.as_ref().map_err(|e| Error::Validation(e.to_string()))?;
        if let Some(part_id) = p.existing {
            let probe = serde_json::to_string(info).map_err(Error::internal)?;
            let chapters = serde_json::to_string(&info.chapters).map_err(Error::internal)?;
            let duration = i64::try_from(info.duration_ms).ok();
            let version = media::update_part_probe(
                conn,
                part_id,
                &media::PartUpdate {
                    size: p.file.size,
                    mtime: p.file.mtime,
                    quick_hash: p.hash.as_deref(),
                    duration_ms: duration,
                    probe: &probe,
                    chapters: &chapters,
                },
            )
            .await?;
            media::replace_streams(conn, part_id, &write::streams(info)).await?;
            let summary = write::Summary::new(info);
            media::update_version_summary(conn, version, &summary.as_version(None)).await?;
            return Ok(None);
        }
        let ctx = write::FileCtx {
            library_id,
            kind,
            file: &p.file,
            info,
            quick_hash: p.hash.as_deref(),
            now,
        };
        Ok(Some(write::write_new(conn, &ctx).await?.new_top_items))
    }

    async fn hash_all(&self, files: &[FoundFile]) -> Vec<Option<Vec<u8>>> {
        let sem = Arc::new(Semaphore::new(self.probe_concurrency));
        let mut set = JoinSet::new();
        for (i, f) in files.iter().enumerate() {
            let (sem, path) = (sem.clone(), f.path.clone());
            set.spawn(async move {
                let _permit = sem.acquire_owned().await;
                let hash = tokio::task::spawn_blocking(move || hash::quick_hash(&path).ok())
                    .await
                    .ok()
                    .flatten();
                (i, hash)
            });
        }
        let mut out = vec![None; files.len()];
        while let Some(res) = set.join_next().await {
            if let Ok((i, h)) = res {
                out[i] = h;
            }
        }
        out
    }

    async fn probe_all(
        &self,
        tools: &FfTools,
        chunk: Vec<(FoundFile, Option<PartId>, Option<Vec<u8>>)>,
    ) -> Vec<Probed> {
        let sem = Arc::new(Semaphore::new(self.probe_concurrency));
        let mut set = JoinSet::new();
        for (i, (file, existing, hash)) in chunk.into_iter().enumerate() {
            let (sem, tools) = (sem.clone(), tools.clone());
            set.spawn(async move {
                let _permit = sem.acquire_owned().await;
                let hash = match hash {
                    Some(h) => Some(h),
                    None => {
                        let path = file.path.clone();
                        tokio::task::spawn_blocking(move || hash::quick_hash(&path).ok())
                            .await
                            .ok()
                            .flatten()
                    }
                };
                let mut info = if mbl_books::BookFormat::from_path(std::path::Path::new(&file.path))
                    .is_some()
                {
                    book::probe(&file).await
                } else {
                    tools.probe(std::path::Path::new(&file.path), DEFAULT_PROBE_TIMEOUT).await
                };
                if let Ok(media_info) = &mut info {
                    let next_idx =
                        media_info.streams.iter().map(|s| s.index + 1).max().unwrap_or(0);
                    let sidecars =
                        subtitles::discover_sidecars(std::path::Path::new(&file.path), next_idx);
                    media_info.streams.extend(sidecars);
                }
                (i, Probed { file, existing, hash, info })
            });
        }
        let mut out: Vec<(usize, Probed)> = Vec::new();
        while let Some(res) = set.join_next().await {
            if let Ok(p) = res {
                out.push(p);
            }
        }
        // Deterministic write order (e.g. cd1 before cd2).
        out.sort_by_key(|(i, _)| *i);
        out.into_iter().map(|(_, p)| p).collect()
    }
}

/// `library.scan` job: payload `{"libraryId": n}`, optionally with `"folders": [..]` for a
/// partial scan.
pub struct ScanHandler {
    pub scanner: Scanner,
}

#[async_trait]
impl JobHandler for ScanHandler {
    fn kind(&self) -> &'static str {
        SCAN_JOB
    }

    async fn run(&self, ctx: JobCtx, payload: serde_json::Value) -> Result<()> {
        let library_id = payload["libraryId"]
            .as_i64()
            .map(LibraryId)
            .ok_or_else(|| Error::Validation("scan job without libraryId".into()))?;
        let folders: Vec<String> = payload["folders"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let progress = ctx.progress.clone();
        let last = std::sync::Mutex::new(-1i32);
        let handle = tokio::runtime::Handle::current();
        let stats = self
            .scanner
            .scan_folders(library_id, &folders, &ctx.cancel, move |p| {
                let pct = (p * 100.0) as i32;
                let mut last = last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if pct > *last {
                    *last = pct;
                    let progress = progress.clone();
                    handle.spawn(async move {
                        let _ = progress.report(p).await;
                    });
                }
            })
            .await?;
        if stats.available_roots == 0 && !stats.unavailable_roots.is_empty() {
            return Err(Error::Unavailable("MBL cannot read any folders in this library".into()));
        }
        Ok(())
    }
}

/// Top-level items with an NFO newer than their stored metadata: `<stem>.nfo` and `movie.nfo`
/// next to a file, `season.nfo` in its folder and `tvshow.nfo` up to two folders above.
fn changed_nfo_items(files: &[(ItemId, Option<i64>, String)]) -> Vec<ItemId> {
    use std::path::Path;
    let mut seen: HashMap<std::path::PathBuf, Option<i64>> = HashMap::new();
    let mut mtime = |path: std::path::PathBuf| -> Option<i64> {
        *seen.entry(path).or_insert_with_key(|p| {
            let modified = std::fs::metadata(p).ok()?.modified().ok()?;
            let ms = modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
            i64::try_from(ms).ok()
        })
    };
    let mut changed: Vec<ItemId> = Vec::new();
    for (item, refreshed, path) in files {
        let Some(refreshed) = refreshed else { continue };
        if changed.last() == Some(item) {
            continue;
        }
        let file = Path::new(path);
        let Some(dir) = file.parent() else { continue };
        let mut candidates =
            vec![file.with_extension("nfo"), dir.join("movie.nfo"), dir.join("season.nfo")];
        candidates.extend(dir.ancestors().take(3).map(|d| d.join("tvshow.nfo")));
        if candidates.into_iter().filter_map(&mut mtime).any(|m| m > *refreshed) {
            changed.push(*item);
        }
    }
    changed
}

/// Found files compared with the catalogue.
struct Sorted<'a> {
    /// Known files whose size or mtime changed.
    changed: Vec<(FoundFile, PartId)>,
    /// Files the catalogue does not have.
    new_files: Vec<FoundFile>,
    /// Known files marked missing that are back unchanged.
    reappeared: Vec<PartId>,
    /// Known files in scope that were not found (on roots that could be read).
    vanished: Vec<&'a PartFile>,
}

/// Compares the walk with the known parts. `folders` limits which known files can vanish
/// (empty: the whole library); files under an `unavailable` root prefix never do.
fn sort_found<'a>(
    found: Vec<FoundFile>,
    known: &'a HashMap<String, PartFile>,
    folders: &[String],
    unavailable: &[String],
    stats: &mut ScanStats,
) -> Sorted<'a> {
    let sep = std::path::MAIN_SEPARATOR;
    let in_scope = |path: &str| {
        folders.is_empty() || folders.iter().any(|f| path.starts_with(&format!("{f}{sep}")))
    };
    let mut seen: HashSet<&str> = HashSet::new();
    let mut changed = Vec::new();
    let mut new_files = Vec::new();
    let mut reappeared = Vec::new();
    for file in found {
        match known.get(&file.path) {
            Some(part) if part.size == file.size && part.mtime == file.mtime => {
                seen.insert(part.path.as_str());
                stats.unchanged += 1;
                if part.missing_since.is_some() {
                    reappeared.push(part.id);
                }
            }
            Some(part) => {
                seen.insert(part.path.as_str());
                changed.push((file, part.id));
            }
            None => new_files.push(file),
        }
    }
    let vanished = known
        .values()
        .filter(|p| !seen.contains(p.path.as_str()) && in_scope(&p.path))
        .filter(|p| !unavailable.iter().any(|root| p.path.starts_with(root)))
        .collect();
    Sorted { changed, new_files, reappeared, vanished }
}

/// New files split into moves of vanished parts and truly new files (with their hash).
struct Moves {
    moved: Vec<(PartId, FoundFile)>,
    new_files: Vec<(FoundFile, Option<Vec<u8>>)>,
}

/// A new file is a vanished part that moved when it has the same size and quick hash; each
/// vanished part is matched at most once.
fn pair_moves(
    new_files: Vec<FoundFile>,
    hashes: Vec<Option<Vec<u8>>>,
    vanished: &[&PartFile],
) -> Moves {
    let mut moved: Vec<(PartId, FoundFile)> = Vec::new();
    let mut moved_ids: HashSet<PartId> = HashSet::new();
    let mut fresh = Vec::new();
    for (file, hash) in new_files.into_iter().zip(hashes) {
        let target = hash.as_ref().and_then(|h| {
            vanished.iter().find(|p| {
                !moved_ids.contains(&p.id)
                    && p.size == file.size
                    && p.quick_hash.as_deref() == Some(h.as_slice())
            })
        });
        match target {
            Some(p) => {
                moved_ids.insert(p.id);
                moved.push((p.id, file));
            }
            None => fresh.push((file, hash)),
        }
    }
    Moves { moved, new_files: fresh }
}

#[cfg(test)]
mod sort_tests {
    use super::*;

    fn found(path: &str, size: i64, mtime: i64) -> FoundFile {
        FoundFile { path: path.into(), root: "/lib".into(), size, mtime }
    }
    fn part(id: i64, path: &str, size: i64, mtime: i64, hash: &[u8], missing: bool) -> PartFile {
        PartFile {
            id: PartId(id),
            path: path.into(),
            size,
            mtime,
            quick_hash: Some(hash.to_vec()),
            missing_since: missing.then_some(1),
        }
    }
    fn known(parts: Vec<PartFile>) -> HashMap<String, PartFile> {
        parts.into_iter().map(|p| (p.path.clone(), p)).collect()
    }
    fn p(s: &str) -> String {
        s.replace('/', std::path::MAIN_SEPARATOR_STR)
    }

    #[test]
    fn sorts_unchanged_changed_new_back_and_vanished() {
        let known = known(vec![
            part(1, &p("/lib/a.mkv"), 10, 1, b"a", false),
            part(2, &p("/lib/b.mkv"), 10, 1, b"b", false),
            part(3, &p("/lib/c.mkv"), 10, 1, b"c", true),
            part(4, &p("/lib/gone.mkv"), 10, 1, b"g", false),
        ]);
        let mut stats = ScanStats::default();
        let sorted = sort_found(
            vec![
                found(&p("/lib/a.mkv"), 10, 1),
                found(&p("/lib/b.mkv"), 11, 2),
                found(&p("/lib/c.mkv"), 10, 1),
                found(&p("/lib/new.mkv"), 5, 1),
            ],
            &known,
            &[],
            &[],
            &mut stats,
        );
        assert_eq!(stats.unchanged, 2);
        assert_eq!(sorted.changed.iter().map(|(_, id)| *id).collect::<Vec<_>>(), [PartId(2)]);
        assert_eq!(sorted.reappeared, [PartId(3)]);
        assert_eq!(sorted.new_files.len(), 1);
        assert_eq!(sorted.vanished.iter().map(|v| v.id).collect::<Vec<_>>(), [PartId(4)]);
    }

    #[test]
    fn files_outside_the_scanned_folder_or_on_an_unreadable_root_do_not_vanish() {
        let known = known(vec![
            part(1, &p("/lib/show/e1.mkv"), 10, 1, b"1", false),
            part(2, &p("/lib/film.mkv"), 10, 1, b"2", false),
            part(3, &p("/nas/x.mkv"), 10, 1, b"3", false),
        ]);
        let mut stats = ScanStats::default();
        let folder = p("/lib/show");
        let nas = p("/nas/");
        let sorted = sort_found(Vec::new(), &known, &[folder], &[nas], &mut stats);
        assert_eq!(sorted.vanished.iter().map(|v| v.id).collect::<Vec<_>>(), [PartId(1)]);
    }

    #[test]
    fn a_new_file_with_a_vanished_files_size_and_hash_is_a_move_once() {
        let a = part(1, "/lib/old.mkv", 10, 1, b"h", false);
        let vanished = vec![&a];
        let moves = pair_moves(
            vec![
                found("/lib/new1.mkv", 10, 2),
                found("/lib/new2.mkv", 10, 2),
                found("/lib/x.mkv", 9, 2),
            ],
            vec![Some(b"h".to_vec()), Some(b"h".to_vec()), Some(b"h".to_vec())],
            &vanished,
        );
        assert_eq!(moves.moved.len(), 1);
        assert_eq!(moves.moved[0].0, PartId(1));
        assert_eq!(moves.moved[0].1.path, "/lib/new1.mkv");
        // The same hash again, or another size, is a new file.
        assert_eq!(moves.new_files.len(), 2);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod nfo_change_tests {
    use super::*;

    #[test]
    fn items_with_newer_nfo_files_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let show = dir.path().join("Show/Season 1");
        std::fs::create_dir_all(&show).unwrap();
        let movie = dir.path().join("Heat (1995)");
        std::fs::create_dir_all(&movie).unwrap();
        let ep = show.join("Show S01E01.mkv");
        let film = movie.join("Heat.mkv");
        for f in [&ep, &film] {
            std::fs::write(f, b"x").unwrap();
        }
        std::fs::write(dir.path().join("Show/tvshow.nfo"), "<tvshow/>").unwrap();
        std::fs::write(movie.join("Heat.nfo"), "<movie/>").unwrap();
        let now = mbl_core::time::now_ms();
        let files = |show_at: i64, movie_at: Option<i64>| {
            vec![
                (ItemId(1), Some(show_at), ep.to_string_lossy().into_owned()),
                (ItemId(2), movie_at, film.to_string_lossy().into_owned()),
            ]
        };
        // Stored before the NFO files were written: both changed. Never matched: skipped.
        assert_eq!(
            changed_nfo_items(&files(now - 60_000, Some(now - 60_000))),
            [ItemId(1), ItemId(2)]
        );
        assert_eq!(changed_nfo_items(&files(now + 60_000, None)), Vec::<ItemId>::new());
    }
}
