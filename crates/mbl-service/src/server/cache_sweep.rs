//! Removing cache files nothing refers to any more: artwork whose image is no longer used,
//! and subtitles, speech maps, trickplay, snapshots and transcoded downloads of media files
//! that are gone from the library.
//!
//! Only names MBL writes itself are touched (anything else is left alone), links are never
//! followed, and files changed in the last hour are kept, so work that is being written while
//! the sweep runs is never removed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Files changed more recently than this are never removed.
pub const MIN_AGE: Duration = Duration::from_secs(3600);

/// What a sweep removed, or would remove in a preview.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CacheSweep {
    pub files: i64,
    pub bytes: i64,
}

/// What the cache may keep.
#[derive(Debug, Default)]
pub struct Keep {
    pub parts: HashSet<i64>,
    pub hashes: HashSet<String>,
    pub downloads: HashSet<String>,
}

/// The part id a cache name starts with (`12_3.vtt`, `12.speech`, `12_60000.jpg`, `12-sd.mp4`).
pub(crate) fn leading_part(name: &str) -> Option<i64> {
    let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
    let rest = &name[digits.len()..];
    if digits.is_empty()
        || !(rest.starts_with('_') || rest.starts_with('.') || rest.starts_with('-'))
    {
        return None;
    }
    digits.parse().ok()
}

fn is_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A regular file (not a link) changed before `cutoff`, with its size.
fn old_file(path: &Path, cutoff: SystemTime) -> Option<u64> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let modified = meta.modified().ok()?;
    (modified < cutoff).then_some(meta.len())
}

fn remove(path: &Path, size: u64, apply: bool, out: &mut CacheSweep) {
    if !apply || std::fs::remove_file(path).is_ok() {
        out.files += 1;
        out.bytes += size as i64;
    }
}

/// The entries of `dir` if it is a real folder (not a link to one).
fn real_dir(dir: &Path) -> Option<std::fs::ReadDir> {
    if !std::fs::symlink_metadata(dir).ok()?.file_type().is_dir() {
        return None;
    }
    std::fs::read_dir(dir).ok()
}

/// Files directly in `dir` that `orphan` picks.
fn sweep_files(
    dir: &Path,
    cutoff: SystemTime,
    apply: bool,
    out: &mut CacheSweep,
    orphan: impl Fn(&str) -> bool,
) {
    let Some(entries) = real_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !orphan(name) {
            continue;
        }
        let path = entry.path();
        if let Some(size) = old_file(&path, cutoff) {
            remove(&path, size, apply, out);
        }
    }
}

/// Sweep `cache` (the server's cache folder). With `apply` false nothing is removed and the
/// result says what would be.
pub fn sweep(cache: &Path, keep: &Keep, now: SystemTime, apply: bool) -> CacheSweep {
    let cutoff = now.checked_sub(MIN_AGE).unwrap_or(SystemTime::UNIX_EPOCH);
    let mut out = CacheSweep::default();
    let gone = |name: &str| leading_part(name).is_some_and(|p| !keep.parts.contains(&p));

    sweep_files(&cache.join("subtitles"), cutoff, apply, &mut out, gone);
    sweep_files(&cache.join("snapshots"), cutoff, apply, &mut out, gone);
    let downloads = cache.join("downloads");
    // Compared as paths, so `\` and `/` (Windows) or a trailing difference in form do not count.
    let kept: HashSet<PathBuf> = keep.downloads.iter().map(PathBuf::from).collect();
    sweep_files(&downloads, cutoff, apply, &mut out, |name| {
        name.ends_with(".mp4") && gone(name) && !kept.contains(&downloads.join(name))
    });

    // A song in another key that was being made when the server stopped. Finished ones have a
    // size limit of their own (`karaoke_key`).
    sweep_files(&cache.join(crate::karaoke_key::FOLDER), cutoff, apply, &mut out, |name| {
        name.ends_with(".part")
    });

    // Trickplay: one folder per part, with a folder per revision inside.
    if let Some(entries) = real_dir(&cache.join("trickplay")) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(part) = name.to_str().and_then(|n| n.parse::<i64>().ok()) else { continue };
            if keep.parts.contains(&part) {
                continue;
            }
            let dir = entry.path();
            let Some(revisions) = real_dir(&dir) else { continue };
            for revision in revisions.flatten() {
                let path = revision.path();
                if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_dir()) {
                    sweep_files(&path, cutoff, apply, &mut out, |_| true);
                    if apply {
                        let _ = std::fs::remove_dir(&path);
                    }
                } else if let Some(size) = old_file(&path, cutoff) {
                    remove(&path, size, apply, &mut out);
                }
            }
            if apply {
                let _ = std::fs::remove_dir(&dir);
            }
        }
    }

    // Images: `orig/<hash>` and `<width>/<hash>-q<quality>.jpg`.
    let images = cache.join("images");
    if let Some(entries) = real_dir(&images) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name != "orig" && name.parse::<u32>().is_err() {
                continue;
            }
            let original = name == "orig";
            sweep_files(&entry.path(), cutoff, apply, &mut out, |file| {
                let hash =
                    if original { Some(file) } else { file.split_once("-q").map(|(h, _)| h) };
                hash.is_some_and(|h| is_hash(h) && !keep.hashes.contains(h))
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn write(path: &Path, bytes: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![0u8; bytes]).unwrap();
    }

    #[test]
    fn part_ids_are_read_from_cache_names() {
        assert_eq!(leading_part("12_3.vtt"), Some(12));
        assert_eq!(leading_part("12_3.synced.vtt"), Some(12));
        assert_eq!(leading_part("7.speech"), Some(7));
        assert_eq!(leading_part("5-universal_720p.mp4"), Some(5));
        assert_eq!(leading_part("notes.txt"), None);
        assert_eq!(leading_part("12abc"), None);
    }

    #[test]
    fn only_unreferenced_old_files_go_and_a_preview_removes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let c = dir.path();
        let used = "a".repeat(64);
        let unused = "b".repeat(64);
        let files = [
            ("subtitles/1_2.vtt", true),
            ("subtitles/9_2.vtt", false),
            ("subtitles/9.speech", false),
            ("subtitles/readme.txt", true),
            ("snapshots/9_60000.jpg", false),
            ("snapshots/1_60000.jpg", true),
            ("trickplay/1/r1/sprite-0.jpg", true),
            ("trickplay/9/r1/sprite-0.jpg", false),
            ("trickplay/9/r1/manifest.json", false),
            ("downloads/9-sd.mp4", false),
            ("downloads/1-sd.mp4", true),
            ("karaoke-key/a.part", false),
            ("karaoke-key/a.m4a", true),
        ];
        for (path, _) in files {
            write(&c.join(path), 10);
        }
        write(&c.join(format!("images/orig/{used}")), 100);
        write(&c.join(format!("images/orig/{unused}")), 100);
        write(&c.join(format!("images/480/{used}-q80.jpg")), 20);
        write(&c.join(format!("images/480/{unused}-q80.jpg")), 20);
        write(&c.join("images/other/x"), 5);

        let keep = Keep {
            parts: HashSet::from([1]),
            hashes: HashSet::from([used.clone()]),
            downloads: HashSet::new(),
        };
        let later = SystemTime::now() + Duration::from_secs(7200);

        // Everything is fresh: nothing goes.
        assert_eq!(sweep(c, &keep, SystemTime::now(), true), CacheSweep::default());

        let preview = sweep(c, &keep, later, false);
        assert_eq!(preview, CacheSweep { files: 9, bytes: 7 * 10 + 100 + 20 });
        assert!(c.join("subtitles/9_2.vtt").exists());

        assert_eq!(sweep(c, &keep, later, true), preview);
        for (path, kept) in files {
            assert_eq!(c.join(path).exists(), kept, "{path}");
        }
        assert!(!c.join("trickplay/9").exists());
        assert!(c.join(format!("images/orig/{used}")).exists());
        assert!(!c.join(format!("images/orig/{unused}")).exists());
        assert!(c.join(format!("images/480/{used}-q80.jpg")).exists());
        assert!(!c.join(format!("images/480/{unused}-q80.jpg")).exists());
        assert!(c.join("images/other/x").exists());
    }

    #[test]
    fn a_download_in_the_table_is_kept_even_without_its_part() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("downloads/9-sd.mp4");
        write(&file, 10);
        // The table may write the same file in another form (`/` on Windows, `./`).
        let stored = dir.path().join("downloads").join(".").join("9-sd.mp4");
        let keep = Keep {
            downloads: HashSet::from([stored.to_str().unwrap().to_owned()]),
            ..Keep::default()
        };
        let later = SystemTime::now() + Duration::from_secs(7200);
        assert_eq!(sweep(dir.path(), &keep, later, true), CacheSweep::default());
        assert!(file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(&outside.path().join("9_1.vtt"), 10);
        std::fs::create_dir_all(dir.path().join("subtitles")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("9_1.vtt"),
            dir.path().join("subtitles/9_1.vtt"),
        )
        .unwrap();
        write(&outside.path().join("9/r1/sprite-0.jpg"), 10);
        std::os::unix::fs::symlink(outside.path(), dir.path().join("trickplay")).unwrap();
        let later = SystemTime::now() + Duration::from_secs(7200);
        assert_eq!(sweep(dir.path(), &Keep::default(), later, true), CacheSweep::default());
        assert!(outside.path().join("9_1.vtt").exists());
        assert!(outside.path().join("9/r1/sprite-0.jpg").exists());
    }
}
