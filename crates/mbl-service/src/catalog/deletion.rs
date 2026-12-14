//! Deleting films, shows, seasons and episodes from disk to free space (admin only).
//!
//! A preview lists exactly what would go. Only files inside the item's library folders are
//! touched, links are removed but never followed, and storage-node and DVR libraries are
//! refused. When every media file in a title's folder belongs to what is deleted, the whole
//! folder goes (NFO files, artwork, subtitles); otherwise only the media files, their stored
//! subtitles and their own NFO/artwork next to them. Folders left empty are removed, up to but
//! never including the library folder.

use std::collections::{BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};

use mbl_core::{Actor, Error, ItemId, LibraryId, Result};
use mbl_db::Db;
use mbl_db::repo::libraries::LibrariesRepo;
use mbl_db::repo::maintenance;
use serde::Serialize;
use utoipa::ToSchema;

use crate::arr::{ArrMonitored, ArrService, ArrTitle};
use crate::stream::{is_node_path, path_starts_with, verify_under_library_roots};

/// Files shown in a preview; the rest are counted.
const LISTED: usize = 200;
/// A folder with more entries than this is never removed whole.
const MAX_FOLDER_ENTRIES: usize = 20_000;
const SUBTITLE_EXTS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "idx", "sup"];
const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "tbn"];
const ART_SUFFIXES: &[&str] = &["thumb", "poster", "fanart", "landscape", "banner", "clearlogo"];

/// What deleting an item removes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeletionPlan {
    pub item_id: ItemId,
    pub title: String,
    pub kind: String,
    /// Catalogue entries removed (the item, its seasons, episodes and extras).
    pub items: i64,
    /// Files removed, at most 200 of them listed.
    pub files: Vec<String>,
    pub file_count: i64,
    pub bytes: i64,
    /// Folders removed whole.
    pub folders: Vec<String>,
    /// Radarr or Sonarr has the title and can stop monitoring it when it is deleted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_service: Option<ArrMonitored>,
    /// Why the item cannot be deleted; nothing is removed then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
}

/// What a deletion removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeletionResult {
    pub items: i64,
    pub files: i64,
    pub bytes: i64,
    /// Radarr or Sonarr stopped monitoring the title.
    pub unmonitored: bool,
}

#[derive(Clone, Debug)]
pub struct DeletionService {
    db: Db,
    arr: Option<ArrService>,
    libraries: LibrariesRepo,
    lock: std::sync::Arc<tokio::sync::Mutex<()>>,
}

struct Prepared {
    plan: DeletionPlan,
    ids: Vec<i64>,
    parent: Option<i64>,
    files: Vec<(PathBuf, u64)>,
    folders: Vec<PathBuf>,
    roots: Vec<PathBuf>,
}

impl DeletionService {
    pub fn new(db: Db) -> Self {
        Self {
            libraries: LibrariesRepo::new(db.clone()),
            arr: None,
            db,
            lock: std::sync::Arc::default(),
        }
    }

    /// Stop Radarr/Sonarr monitoring deleted titles when asked.
    #[must_use]
    pub fn with_arr(mut self, arr: ArrService) -> Self {
        self.arr = Some(arr);
        self
    }

    async fn arr_title(&self, item: ItemId) -> Result<Option<ArrTitle>> {
        let Some(id) = maintenance::arr_identity(&self.db, item.0).await? else { return Ok(None) };
        let (tmdb, tvdb) = (id.tmdb, id.tvdb);
        Ok(match (id.kind.as_str(), id.season, id.episode) {
            ("movie", _, _) => Some(ArrTitle::Movie { tmdb }),
            ("show", _, _) => Some(ArrTitle::Show { tmdb, tvdb }),
            ("season", Some(season), _) => Some(ArrTitle::Season { tmdb, tvdb, season }),
            ("episode", Some(season), Some(episode)) => {
                Some(ArrTitle::Episode { tmdb, tvdb, season, episode })
            }
            _ => None,
        })
    }

    /// What deleting `item` would remove.
    pub async fn preview(&self, actor: &Actor, item: ItemId) -> Result<DeletionPlan> {
        actor.require_admin()?;
        let mut plan = self.prepare(item).await?.plan;
        if plan.blocked.is_none()
            && let (Some(arr), Some(title)) = (&self.arr, self.arr_title(item).await?)
        {
            match arr.monitored(title).await {
                Ok(found) => plan.download_service = found,
                Err(e) => tracing::warn!(error = %e, "could not ask the download service"),
            }
        }
        Ok(plan)
    }

    /// Delete `item`'s files and catalogue entries.
    /// With `unmonitor`, Radarr/Sonarr stop monitoring the title first; if that fails nothing is
    /// deleted.
    pub async fn delete(
        &self,
        actor: &Actor,
        item: ItemId,
        unmonitor: bool,
    ) -> Result<DeletionResult> {
        actor.require_admin()?;
        let _guard = self.lock.lock().await;
        let prepared = self.prepare(item).await?;
        if let Some(reason) = &prepared.plan.blocked {
            return Err(Error::Conflict(reason.clone()));
        }
        let mut unmonitored = false;
        if unmonitor && let (Some(arr), Some(title)) = (&self.arr, self.arr_title(item).await?) {
            unmonitored = arr.unmonitor(title).await.map_err(|e| {
                Error::External(format!(
                    "The download service did not stop monitoring the title, so nothing was \
                     deleted: {}",
                    e.to_string().trim_start_matches("external service: ")
                ))
            })?;
        }
        let Prepared { plan, ids, parent, files, folders, roots } = prepared;
        let (removed, bytes) =
            tokio::task::spawn_blocking(move || remove_files(&files, &folders, &roots))
                .await
                .map_err(Error::internal)??;
        let mut items =
            i64::try_from(maintenance::delete_items(&self.db, &ids).await?).unwrap_or(i64::MAX);
        items +=
            i64::try_from(maintenance::prune_empty_ancestors(&self.db, parent).await?).unwrap_or(0);
        tracing::info!(
            item = plan.item_id.0,
            title = %plan.title,
            files = removed,
            bytes,
            items,
            "deleted media"
        );
        Ok(DeletionResult { items, files: removed, bytes, unmonitored })
    }

    async fn prepare(&self, item: ItemId) -> Result<Prepared> {
        let (title, kind, library, parent) =
            maintenance::item_head(&self.db, item.0).await?.ok_or(Error::NotFound)?;
        let mut plan = DeletionPlan {
            item_id: item,
            title,
            kind: kind.clone(),
            items: 0,
            files: Vec::new(),
            file_count: 0,
            bytes: 0,
            folders: Vec::new(),
            download_service: None,
            blocked: None,
        };
        let empty = |plan: DeletionPlan| Prepared {
            plan,
            ids: Vec::new(),
            parent: None,
            files: Vec::new(),
            folders: Vec::new(),
            roots: Vec::new(),
        };
        if !matches!(kind.as_str(), "movie" | "show" | "season" | "episode" | "extra") {
            plan.blocked = Some("Only films, shows, seasons and episodes can be deleted.".into());
            return Ok(empty(plan));
        }
        let library_id = LibraryId(library);
        if self.libraries.is_dvr(library_id).await? {
            plan.blocked = Some("Recordings are deleted from Live TV.".into());
            return Ok(empty(plan));
        }
        let lib = self.libraries.get(library_id).await?.ok_or(Error::NotFound)?;
        let tree = maintenance::subtree(&self.db, item.0).await?;
        let ids: Vec<i64> = tree.iter().map(|(id, _)| *id).collect();
        plan.items = i64::try_from(ids.len()).unwrap_or(i64::MAX);
        let (parts, sidecars) = maintenance::item_files(&self.db, &ids).await?;
        if parts.iter().any(|p| is_node_path(p)) || lib.paths.iter().any(|p| is_node_path(p)) {
            plan.blocked = Some("The files are on a storage node; delete them there.".into());
            return Ok(empty(plan));
        }
        let others: Vec<String> = maintenance::library_part_paths(&self.db, library_id)
            .await?
            .into_iter()
            .filter(|p| !parts.contains(p))
            .collect();
        let paths = lib.paths.clone();
        let found = tokio::task::spawn_blocking(move || {
            plan_files(kind == "show", &parts, &sidecars, &others, &paths)
        })
        .await
        .map_err(Error::internal)?;
        let (files, folders, roots) = match found {
            Ok(found) => found,
            Err(reason) => {
                plan.blocked = Some(reason);
                return Ok(empty(plan));
            }
        };
        plan.file_count = i64::try_from(files.len()).unwrap_or(i64::MAX);
        plan.bytes = files.iter().map(|(_, size)| i64::try_from(*size).unwrap_or(0)).sum();
        plan.files = files.iter().take(LISTED).map(|(p, _)| p.display().to_string()).collect();
        plan.folders = folders.iter().map(|p| p.display().to_string()).collect();
        Ok(Prepared { plan, ids, parent, files, folders, roots })
    }
}

fn ext_in(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

fn is_media(path: &Path) -> bool {
    ext_in(path, mbl_parser::walk::VIDEO_EXTS) || ext_in(path, mbl_parser::walk::AUDIO_EXTS)
}

/// Size of a file or link (links are removed, not followed); `None` if it is not there.
fn entry_size(path: &Path) -> Option<u64> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    (!meta.is_dir()).then_some(if meta.is_file() { meta.len() } else { 0 })
}

/// Every entry under `dir` without following links: files (and links) and folders. `None` if
/// a folder cannot be read or there are too many entries.
fn walk(dir: &Path) -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
    let mut files = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    let mut i = 0;
    while i < dirs.len() {
        for entry in std::fs::read_dir(&dirs[i]).ok()? {
            let entry = entry.ok()?;
            let kind = entry.file_type().ok()?;
            if kind.is_dir() {
                dirs.push(entry.path());
            } else {
                files.push(entry.path());
            }
            if files.len() + dirs.len() > MAX_FOLDER_ENTRIES {
                return None;
            }
        }
        i += 1;
    }
    Some((files, dirs))
}

/// The deepest folder holding all of `paths`.
fn common_dir(paths: &[&PathBuf]) -> Option<PathBuf> {
    let mut common = paths.first()?.parent()?.to_path_buf();
    for path in &paths[1..] {
        while !path.starts_with(&common) {
            common = common.parent()?.to_path_buf();
        }
    }
    Some(common)
}

/// Files next to a media file that belong to it: `<stem>.nfo`, `<stem>-thumb.jpg` and the like,
/// `<stem>.jpg`, and subtitles named `<stem>.<…>.srt`, unless the name fits another media file
/// in the folder that stays (`Heat.2.en.srt` belongs to `Heat.2.mkv`, not to `Heat.mkv`).
fn own_sidecars(file: &Path, staying: &[String]) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (file.parent(), file.file_stem().and_then(|s| s.to_str())) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if path == file || entry.file_type().map_or(true, |t| t.is_dir()) || is_media(&path) {
            continue;
        }
        let ours = if let Some(rest) = name.strip_prefix(stem) {
            let ext_only = rest.strip_prefix('.').is_some_and(|e| !e.contains('.'));
            let art = rest.strip_prefix('-').is_some_and(|r| {
                r.split_once('.').is_some_and(|(kind, _)| ART_SUFFIXES.contains(&kind))
                    && ext_in(&path, IMAGE_EXTS)
            });
            let subtitle = rest.starts_with('.') && ext_in(&path, SUBTITLE_EXTS);
            (ext_only
                && (ext_in(&path, &["nfo"])
                    || ext_in(&path, IMAGE_EXTS)
                    || ext_in(&path, SUBTITLE_EXTS)))
                || art
                || subtitle
        } else {
            false
        };
        let longer_owner = staying.iter().any(|other| {
            other.len() > stem.len()
                && other.starts_with(stem)
                && (name.starts_with(&format!("{other}."))
                    || name.starts_with(&format!("{other}-")))
        });
        if ours && !longer_owner {
            out.push(path);
        }
    }
    out
}

type Planned = (Vec<(PathBuf, u64)>, Vec<PathBuf>, Vec<PathBuf>);

/// Work out the files and whole folders to remove. `Err` explains why nothing may be removed.
fn plan_files(
    whole_title: bool,
    parts: &[String],
    sidecars: &[String],
    others: &[String],
    roots: &[String],
) -> std::result::Result<Planned, String> {
    let outside = || "A file is outside the library's folders.".to_owned();
    let canonical_roots: Vec<PathBuf> =
        roots.iter().filter_map(|r| dunce::canonicalize(r).ok()).collect();
    let resolve = |raw: &str| match verify_under_library_roots(raw, roots) {
        Ok(path) => Ok(Some(path)),
        Err(Error::NotFound) => Ok(None),
        Err(_) => Err(outside()),
    };

    let mut media = Vec::new();
    for raw in parts {
        if let Some(path) = resolve(raw)? {
            media.push(path);
        }
    }
    let mut files: BTreeSet<PathBuf> = media.iter().cloned().collect();
    for raw in sidecars {
        if let Some(path) = resolve(raw)? {
            files.insert(path);
        }
    }
    let media_set: HashSet<&PathBuf> = media.iter().collect();
    let others_canonical: Vec<PathBuf> = others
        .iter()
        .map(|o| dunce::canonicalize(o).unwrap_or_else(|_| PathBuf::from(o)))
        .collect();

    // Group media files by library folder and the first folder under it.
    let mut groups: Vec<(PathBuf, PathBuf, Vec<&PathBuf>)> = Vec::new();
    for path in &media {
        let Some(root) = canonical_roots.iter().find(|r| path_starts_with(path, r)) else {
            return Err(outside());
        };
        let first = path
            .strip_prefix(root)
            .ok()
            .and_then(|rest| rest.components().next())
            .and_then(|c| match c {
                Component::Normal(n) => Some(root.join(n)),
                _ => None,
            })
            .unwrap_or_else(|| root.clone());
        match groups.iter_mut().find(|(r, f, _)| r == root && *f == first) {
            Some(group) => group.2.push(path),
            None => groups.push((root.clone(), first, vec![path])),
        }
    }

    let mut folders = Vec::new();
    for (root, first, members) in &groups {
        // A show is its folder under the library folder; anything else the folder its files share.
        let dir = if whole_title && first.is_dir() {
            first.clone()
        } else {
            let Some(dir) = common_dir(members) else { continue };
            dir
        };
        let inside = dir != *root && path_starts_with(&dir, root);
        let claimed_elsewhere = || {
            others.iter().zip(&others_canonical).any(|(raw, canon)| {
                path_starts_with(Path::new(raw), &dir) || path_starts_with(canon, &dir)
            })
        };
        let entries = if inside && !claimed_elsewhere() {
            walk(&dir)
                .map(|(entries, _)| entries)
                .filter(|entries| entries.iter().all(|e| !is_media(e) || media_set.contains(e)))
        } else {
            None
        };
        let taken = entries.is_some();
        files.extend(entries.unwrap_or_default());
        if taken {
            folders.push(dir);
        } else {
            for file in members {
                let staying: Vec<String> = file
                    .parent()
                    .and_then(|d| std::fs::read_dir(d).ok())
                    .map(|entries| {
                        entries
                            .flatten()
                            .map(|e| e.path())
                            .filter(|p| is_media(p) && !media_set.contains(p))
                            .filter_map(|p| p.file_stem()?.to_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                files.extend(own_sidecars(file, &staying));
            }
        }
    }

    let sized: Vec<(PathBuf, u64)> =
        files.into_iter().filter_map(|p| entry_size(&p).map(|size| (p, size))).collect();
    Ok((sized, folders, canonical_roots))
}

/// Remove the planned files, then the folders left empty (never a library folder).
fn remove_files(
    files: &[(PathBuf, u64)],
    folders: &[PathBuf],
    roots: &[PathBuf],
) -> Result<(i64, i64)> {
    let mut removed = 0i64;
    let mut bytes = 0i64;
    for (path, size) in files {
        match std::fs::remove_file(path) {
            Ok(()) => {
                removed += 1;
                bytes += i64::try_from(*size).unwrap_or(0);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(Error::Conflict(format!(
                    "Could not delete {}: {e}. {removed} files were deleted before this; the \
                     catalogue is unchanged.",
                    path.display()
                )));
            }
        }
    }
    let is_root = |dir: &Path| roots.iter().any(|r| r == dir);
    // Folders taken whole: their sub-folders, deepest first, then the folder.
    for folder in folders {
        if let Some((_, mut dirs)) = walk(folder) {
            dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
            for dir in dirs {
                if !is_root(&dir) {
                    let _ = std::fs::remove_dir(&dir);
                }
            }
        }
    }
    // Then every folder a file was in, upwards while empty.
    let mut parents: BTreeSet<PathBuf> =
        files.iter().filter_map(|(p, _)| p.parent().map(Path::to_path_buf)).collect();
    parents.extend(folders.iter().filter_map(|f| f.parent().map(Path::to_path_buf)));
    for start in parents {
        let mut dir = Some(start.as_path());
        while let Some(d) = dir {
            if is_root(d)
                || !roots.iter().any(|r| path_starts_with(d, r))
                || std::fs::remove_dir(d).is_err()
            {
                break;
            }
            dir = d.parent();
        }
    }
    Ok((removed, bytes))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn touch(path: &Path, bytes: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![0u8; bytes]).unwrap();
    }

    fn s(p: &Path) -> String {
        p.to_str().unwrap().to_owned()
    }

    #[test]
    fn a_film_in_its_own_folder_goes_whole() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let film = root.join("Heat (1995)/Heat (1995).mkv");
        touch(&film, 100);
        touch(&root.join("Heat (1995)/movie.nfo"), 5);
        touch(&root.join("Heat (1995)/Extras/Interview.mkv"), 10);
        touch(&root.join("Other/Other.mkv"), 10);
        let (files, folders, roots) = plan_files(
            false,
            &[s(&film), s(&root.join("Heat (1995)/Extras/Interview.mkv"))],
            &[],
            &[s(&root.join("Other/Other.mkv"))],
            &[s(&root)],
        )
        .unwrap();
        assert_eq!(folders, vec![root.join("Heat (1995)")]);
        assert_eq!(files.len(), 3);
        assert_eq!(remove_files(&files, &folders, &roots).unwrap(), (3, 115));
        assert!(!root.join("Heat (1995)").exists());
        assert!(root.join("Other/Other.mkv").exists());
        assert!(root.exists());
    }

    #[test]
    fn a_folder_with_other_media_keeps_it_and_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let season = root.join("Show/Season 1");
        let e1 = season.join("Show S01E01.mkv");
        touch(&e1, 50);
        touch(&season.join("Show S01E01.nfo"), 1);
        touch(&season.join("Show S01E01-thumb.jpg"), 2);
        touch(&season.join("Show S01E01.en.srt"), 3);
        touch(&season.join("Show S01E01.notes.txt"), 4);
        touch(&season.join("Show S01E02.mkv"), 50);
        touch(&season.join("Show S01E02.nfo"), 1);
        touch(&season.join("season.nfo"), 1);
        // A file not in the catalogue yet still keeps the folder.
        let (files, folders, roots) = plan_files(false, &[s(&e1)], &[], &[], &[s(&root)]).unwrap();
        assert!(folders.is_empty());
        let names: Vec<_> =
            files.iter().map(|(p, _)| p.file_name().unwrap().to_str().unwrap()).collect();
        assert_eq!(
            names,
            ["Show S01E01-thumb.jpg", "Show S01E01.en.srt", "Show S01E01.mkv", "Show S01E01.nfo"]
        );
        remove_files(&files, &folders, &roots).unwrap();
        assert!(season.join("Show S01E02.mkv").exists());
        assert!(season.join("Show S01E01.notes.txt").exists());
    }

    #[test]
    fn another_titles_sidecars_and_the_library_folder_stay() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let heat = root.join("Heat.mkv");
        touch(&heat, 10);
        touch(&root.join("Heat.nfo"), 1);
        touch(&root.join("Heat.2.mkv"), 10);
        touch(&root.join("Heat.2.en.srt"), 1);
        let (files, folders, roots) =
            plan_files(false, &[s(&heat)], &[], &[s(&root.join("Heat.2.mkv"))], &[s(&root)])
                .unwrap();
        assert!(folders.is_empty());
        assert_eq!(
            files.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(),
            [heat.clone(), root.join("Heat.nfo")]
        );
        remove_files(&files, &folders, &roots).unwrap();
        assert!(root.join("Heat.2.en.srt").exists());
        assert!(root.exists());
    }

    #[test]
    fn the_last_episode_takes_its_empty_season_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let e1 = root.join("Show/Season 2/E01.mkv");
        touch(&e1, 10);
        touch(&root.join("Show/Season 1/E01.mkv"), 10);
        let (files, folders, roots) = plan_files(
            false,
            &[s(&e1)],
            &[],
            &[s(&root.join("Show/Season 1/E01.mkv"))],
            &[s(&root)],
        )
        .unwrap();
        assert_eq!(folders, vec![root.join("Show/Season 2")], "the show has another season");
        remove_files(&files, &folders, &roots).unwrap();
        assert!(!root.join("Show/Season 2").exists());
        assert!(root.join("Show/Season 1/E01.mkv").exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_removed_not_followed_and_outside_files_refuse() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let film = root.join("Film/Film.mkv");
        touch(&film, 10);
        touch(&outside.path().join("keep.txt"), 10);
        std::os::unix::fs::symlink(outside.path(), root.join("Film/linked")).unwrap();
        let (files, folders, roots) =
            plan_files(false, &[s(&film)], &[], &[], &[s(&root)]).unwrap();
        assert_eq!(folders, vec![root.join("Film")]);
        remove_files(&files, &folders, &roots).unwrap();
        assert!(outside.path().join("keep.txt").exists());
        assert!(!root.join("Film").exists());

        let secret = outside.path().join("secret.mkv");
        touch(&secret, 1);
        assert!(plan_files(false, &[s(&secret)], &[], &[], &[s(&root)]).is_err());
    }
}
