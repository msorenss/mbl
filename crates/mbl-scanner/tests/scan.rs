#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use camino::Utf8PathBuf;
use mbl_core::events::EventBus;
use mbl_core::{LibraryId, LibraryKind, MediaKind, time::now_ms};
use mbl_db::repo::libraries::LibrariesRepo;
use mbl_db::repo::media;
use mbl_db::{Db, DbOptions};
use mbl_probe::FfTools;
use mbl_scanner::Scanner;
use tokio_util::sync::CancellationToken;

fn media_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-media/out")
}

/// DB + scanner, or `None` when FFmpeg or the generated test library is missing.
async fn setup() -> Option<(Db, Scanner, tempfile::TempDir)> {
    if !media_root().join("manifest.json").exists() {
        eprintln!("skipping: run `cargo xtask gen-media --quick` first");
        return None;
    }
    let tools = FfTools::locate("", "").await.ok()?;
    let dir = tempfile::tempdir().unwrap();
    let db_path = Utf8PathBuf::from_path_buf(dir.path().join("mbl.db")).unwrap();
    let db = Db::connect(&db_path, &DbOptions::default()).await.unwrap();
    let scanner = Scanner::new(db.clone(), Some(tools), EventBus::default(), None, 4);
    Some((db, scanner, dir))
}

async fn library(db: &Db, kind: LibraryKind, root: &Path) -> LibraryId {
    let root = dunce_like(root);
    LibrariesRepo::new(db.clone()).insert("Test", kind, &[root], now_ms()).await.unwrap()
}

fn dunce_like(p: &Path) -> String {
    std::fs::canonicalize(p).unwrap().to_str().unwrap().to_owned()
}

async fn count(db: &Db, lib: LibraryId, kind: MediaKind) -> i64 {
    media::count_items(db, lib, kind).await.unwrap()
}

fn manifest_count(kind: &str, prefix: &str) -> i64 {
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(media_root().join("manifest.json")).unwrap())
            .unwrap();
    manifest["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["kind"] == kind && f["path"].as_str().unwrap().starts_with(prefix))
        .count() as i64
}

#[tokio::test]
async fn scans_generated_library_and_rescans_without_probing() {
    let Some((db, scanner, _dir)) = setup().await else { return };
    let cancel = CancellationToken::new();

    let movies = library(&db, LibraryKind::Movie, &media_root().join("Movies")).await;
    let stats = scanner.scan(movies, &cancel, |_| {}).await.unwrap();
    assert_eq!(stats.failed, 0, "{stats:?}");
    assert_eq!(count(&db, movies, MediaKind::Movie).await, manifest_count("movie", "Movies/"));

    let tv = library(&db, LibraryKind::Show, &media_root().join("TV")).await;
    let stats = scanner.scan(tv, &cancel, |_| {}).await.unwrap();
    assert_eq!(stats.failed, 0, "{stats:?}");
    assert_eq!(count(&db, tv, MediaKind::Show).await, 2);
    assert_eq!(count(&db, tv, MediaKind::Season).await, 2);
    // S01E01, S01E02, S01E03-E04 (two episodes, one file) and the interlaced S01E01.
    assert_eq!(count(&db, tv, MediaKind::Episode).await, 5);
    let shared: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM item_versions iv JOIN media_items i ON i.id = iv.item_id
         WHERE i.library_id = ? GROUP BY iv.version_id ORDER BY COUNT(*) DESC LIMIT 1",
    )
    .bind(tv)
    .fetch_one(&db.read)
    .await
    .unwrap();
    assert_eq!(shared, 2, "multi-episode file shares one version");

    let music = library(&db, LibraryKind::Music, &media_root().join("Music")).await;
    let stats = scanner.scan(music, &cancel, |_| {}).await.unwrap();
    assert_eq!(stats.failed, 0, "{stats:?}");
    assert_eq!(count(&db, music, MediaKind::Artist).await, 1);
    assert_eq!(count(&db, music, MediaKind::Album).await, 1);
    assert_eq!(count(&db, music, MediaKind::Track).await, 3);

    // Streams were stored.
    let streams: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM streams").fetch_one(&db.read).await.unwrap();
    assert!(streams > 20);

    let again = scanner.scan(movies, &cancel, |_| {}).await.unwrap();
    assert_eq!((again.probed, again.added, again.missing), (0, 0, 0), "{again:?}");
    assert_eq!(again.unchanged, again.files_seen);
}

fn copy_movie(dest_root: &Path, rel: &str) -> PathBuf {
    let src = media_root().join("Movies/Big Test (2020)/Big Test (2020).mp4");
    let dest = dest_root.join(rel);
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::copy(src, &dest).unwrap();
    dest
}

#[tokio::test]
async fn rename_keeps_item_and_missing_files_are_flagged() {
    let Some((db, scanner, dir)) = setup().await else { return };
    let cancel = CancellationToken::new();
    let root = dir.path().join("lib");
    let original = copy_movie(&root, "Big Test (2020)/Big Test (2020).mp4");
    let lib = library(&db, LibraryKind::Movie, &root).await;

    let first = scanner.scan(lib, &cancel, |_| {}).await.unwrap();
    assert_eq!((first.added, first.new_items), (1, 1));
    let parts = media::parts_for_library(&db, lib).await.unwrap();
    let part_id = parts[0].id;

    let renamed = root.join("Big Test (2020)/Big Test (2020) - copy.mp4");
    std::fs::rename(&original, &renamed).unwrap();
    let second = scanner.scan(lib, &cancel, |_| {}).await.unwrap();
    assert_eq!((second.moved, second.probed, second.missing), (1, 0, 0), "{second:?}");
    let parts = media::parts_for_library(&db, lib).await.unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].id, part_id, "part (and its item) survives a rename");
    assert!(parts[0].path.ends_with("Big Test (2020) - copy.mp4"));

    // Delete one of two files: it is flagged missing, not deleted.
    copy_movie(&root, "Other (2021)/Other (2021).mp4");
    scanner.scan(lib, &cancel, |_| {}).await.unwrap();
    std::fs::remove_file(&renamed).unwrap();
    let third = scanner.scan(lib, &cancel, |_| {}).await.unwrap();
    assert_eq!(third.missing, 1, "{third:?}");
    let parts = media::parts_for_library(&db, lib).await.unwrap();
    assert_eq!(parts.iter().filter(|p| p.missing_since.is_some()).count(), 1);

    // Restore it: missing flag is cleared.
    copy_movie(&root, "Big Test (2020)/Big Test (2020) - copy.mp4");
    let fourth = scanner.scan(lib, &cancel, |_| {}).await.unwrap();
    assert_eq!(fourth.moved + fourth.unchanged + fourth.changed, 2, "{fourth:?}");
    let parts = media::parts_for_library(&db, lib).await.unwrap();
    assert!(parts.iter().all(|p| p.missing_since.is_none()), "{parts:?}");
}

#[tokio::test]
async fn unavailable_root_marks_nothing_missing() {
    let Some((db, scanner, dir)) = setup().await else { return };
    let cancel = CancellationToken::new();
    let root = dir.path().join("usb");
    copy_movie(&root, "Big Test (2020)/Big Test (2020).mp4");
    let lib = library(&db, LibraryKind::Movie, &root).await;
    scanner.scan(lib, &cancel, |_| {}).await.unwrap();

    // Simulate an unmounted drive: the mount point exists but is empty.
    std::fs::remove_dir_all(root.join("Big Test (2020)")).unwrap();
    let stats = scanner.scan(lib, &cancel, |_| {}).await.unwrap();
    assert_eq!(stats.unavailable_roots.len(), 1);
    assert_eq!(stats.missing, 0);
    let parts = media::parts_for_library(&db, lib).await.unwrap();
    assert!(parts[0].missing_since.is_none());
}

#[tokio::test]
async fn multi_part_movie_is_one_version() {
    let Some((db, scanner, dir)) = setup().await else { return };
    let cancel = CancellationToken::new();
    let root = dir.path().join("lib");
    copy_movie(&root, "Kill Bill (2003)/Kill Bill (2003) - cd1.mp4");
    copy_movie(&root, "Kill Bill (2003)/Kill Bill (2003) - cd2.mp4");
    let lib = library(&db, LibraryKind::Movie, &root).await;
    let stats = scanner.scan(lib, &cancel, |_| {}).await.unwrap();
    assert_eq!(stats.added, 2, "{stats:?}");
    assert_eq!(count(&db, lib, MediaKind::Movie).await, 1);
    let versions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_versions")
        .fetch_one(&db.read)
        .await
        .unwrap();
    assert_eq!(versions, 1);
}

#[tokio::test]
async fn scans_external_sidecar_subtitles() {
    let Some((db, scanner, dir)) = setup().await else { return };
    let cancel = CancellationToken::new();
    let root = dir.path().join("lib");
    let movie = copy_movie(&root, "Movie (2020)/Movie.mp4");
    let movie_dir = movie.parent().unwrap();
    std::fs::write(
        movie_dir.join("Movie.en.srt"),
        b"1\n00:00:01,000 --> 00:00:02,000\nEnglish subtitle\n",
    )
    .unwrap();
    std::fs::write(
        movie_dir.join("Movie.en.forced.srt"),
        b"1\n00:00:01,000 --> 00:00:02,000\nForced subtitle\n",
    )
    .unwrap();
    std::fs::write(
        movie_dir.join("Movie.eng.sdh.srt"),
        b"1\n00:00:01,000 --> 00:00:02,000\n[SDH subtitle]\n",
    )
    .unwrap();

    let lib = library(&db, LibraryKind::Movie, &root).await;
    let stats = scanner.scan(lib, &cancel, |_| {}).await.unwrap();
    assert_eq!(stats.added, 1, "{stats:?}");

    let parts = media::parts_for_library(&db, lib).await.unwrap();
    assert_eq!(parts.len(), 1);
    let rows: Vec<_> = media::streams_for_part(&db, parts[0].id)
        .await
        .unwrap()
        .into_iter()
        .filter(|s| s.external_path.is_some())
        .collect();

    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!(rows[0].codec, "srt");
    assert_eq!(rows[0].language.as_deref(), Some("en"));
    assert!(rows[0].is_forced);
    assert!(rows[0].external_path.as_deref().unwrap().ends_with("Movie.en.forced.srt"));

    assert_eq!(rows[1].codec, "srt");
    assert_eq!(rows[1].language.as_deref(), Some("en"));
    assert!(!rows[1].is_forced);
    assert!(rows[1].external_path.as_deref().unwrap().ends_with("Movie.en.srt"));

    assert_eq!(rows[2].codec, "srt");
    assert_eq!(rows[2].language.as_deref(), Some("eng"));
    assert_eq!(rows[2].title.as_deref(), Some("SDH"));
    assert!(!rows[2].is_forced);
    assert!(rows[2].external_path.as_deref().unwrap().ends_with("Movie.eng.sdh.srt"));
}

#[tokio::test]
async fn importing_video_queues_idle_previews_without_requeueing_unchanged_files() {
    let tools = FfTools::locate("", "").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("movies");
    std::fs::create_dir_all(&root).unwrap();
    assert!(
        tokio::process::Command::new(&tools.ffmpeg)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=red:s=64x36:r=1:d=2",
                "-c:v",
                "mpeg4"
            ])
            .arg(root.join("Preview (2020).mkv"))
            .status()
            .await
            .unwrap()
            .success()
    );
    let db = Db::connect(
        &Utf8PathBuf::from_path_buf(dir.path().join("mbl.db")).unwrap(),
        &DbOptions::default(),
    )
    .await
    .unwrap();
    let runner = mbl_jobs::JobRunner::new(
        db.clone(),
        EventBus::default(),
        mbl_jobs::RunnerConfig::default(),
    );
    let queue = runner.queue();
    let scanner =
        Scanner::new(db.clone(), Some(tools), EventBus::default(), Some(queue.clone()), 1);
    let id = library(&db, LibraryKind::Movie, &root).await;
    let stats = scanner.scan(id, &CancellationToken::new(), |_| {}).await.unwrap();
    assert_eq!(stats.failed, 0);
    let previews: Vec<_> = queue
        .list_recent(10)
        .await
        .unwrap()
        .into_iter()
        .filter(|job| job.kind == mbl_jobs::kinds::MEDIA_TRICKPLAY)
        .collect();
    assert_eq!(previews.len(), 1);
    assert_eq!(previews[0].priority, mbl_jobs::Priority::Idle as i64);
    let parts = media::video_part_ids_for_library(&db, id).await.unwrap();
    assert_eq!(parts.len(), 1);
    scanner.scan(id, &CancellationToken::new(), |_| {}).await.unwrap();
    assert_eq!(
        queue
            .list_recent(10)
            .await
            .unwrap()
            .into_iter()
            .filter(|job| job.kind == mbl_jobs::kinds::MEDIA_TRICKPLAY)
            .count(),
        1
    );
}

fn copy_episode(dest_root: &Path, src: &str, rel: &str) {
    let dest = dest_root.join(rel);
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::copy(media_root().join("TV/Test Show (2019)/Season 01").join(src), dest).unwrap();
}

#[tokio::test]
async fn one_show_across_folders_and_after_metadata_renamed_it() {
    let Some((db, scanner, dir)) = setup().await else { return };
    let cancel = CancellationToken::new();
    let root = dir.path().join("tv");
    // The same series in two folders, spelled differently, one with Sonarr's quality suffix.
    copy_episode(
        &root,
        "Test Show - S01E01 - Pilot.mkv",
        "Test Show (2019)/Season 01/Test Show - S01E01 - Pilot.mkv",
    );
    copy_episode(
        &root,
        "Test Show - S01E02 - Second.mkv",
        "Other Disk/Test.Show/Test Show - S01E02 - Second WEBDL-1080p.mkv",
    );
    let tv = library(&db, LibraryKind::Show, &root).await;
    let stats = scanner.scan(tv, &cancel, |_| {}).await.unwrap();
    assert_eq!(stats.failed, 0, "{stats:?}");
    assert_eq!(count(&db, tv, MediaKind::Show).await, 1);
    assert_eq!(count(&db, tv, MediaKind::Season).await, 1);
    assert_eq!(count(&db, tv, MediaKind::Episode).await, 2);
    let titles: Vec<String> = sqlx::query_scalar(
        "SELECT title FROM media_items WHERE library_id = ? AND kind = 'episode' ORDER BY idx",
    )
    .bind(tv)
    .fetch_all(&db.read)
    .await
    .unwrap();
    assert_eq!(titles, ["Pilot", "Second"], "no quality suffix in titles");

    // Metadata renames the show and gives it a year and a TMDB id; a new file still joins it.
    sqlx::query(
        "UPDATE media_items SET title = 'Test Show: The Series', year = 2019, tmdb_id = 42
         WHERE library_id = ? AND kind = 'show'",
    )
    .bind(tv)
    .execute(&db.write)
    .await
    .unwrap();
    copy_episode(
        &root,
        "Test Show - S01E03-E04 - Double.mkv",
        "Test Show/Season 01/Test Show - S01E03-E04 - Double.mkv",
    );
    scanner.scan(tv, &cancel, |_| {}).await.unwrap();
    assert_eq!(count(&db, tv, MediaKind::Show).await, 1);
    assert_eq!(count(&db, tv, MediaKind::Season).await, 1);
    assert_eq!(count(&db, tv, MediaKind::Episode).await, 4);
}

#[tokio::test]
async fn shows_with_the_same_tmdb_id_are_merged_keeping_episode_ids() {
    let Some((db, scanner, dir)) = setup().await else { return };
    let cancel = CancellationToken::new();
    let root = dir.path().join("tv");
    copy_episode(
        &root,
        "Test Show - S01E01 - Pilot.mkv",
        "A/Show One/Season 01/Show One - S01E01 - Pilot.mkv",
    );
    copy_episode(
        &root,
        "Test Show - S01E02 - Second.mkv",
        "B/Totally Different/Season 01/Totally Different - S01E02 - Second.mkv",
    );
    let tv = library(&db, LibraryKind::Show, &root).await;
    scanner.scan(tv, &cancel, |_| {}).await.unwrap();
    assert_eq!(count(&db, tv, MediaKind::Show).await, 2);
    let second: i64 = sqlx::query_scalar(
        "SELECT id FROM media_items WHERE library_id = ? AND kind = 'episode' AND idx = 2",
    )
    .bind(tv)
    .fetch_one(&db.read)
    .await
    .unwrap();
    // Metadata finds both are the same series.
    sqlx::query("UPDATE media_items SET tmdb_id = 7 WHERE library_id = ? AND kind = 'show'")
        .bind(tv)
        .execute(&db.write)
        .await
        .unwrap();
    assert_eq!(media::merge_duplicate_shows(&db, tv).await.unwrap(), 1);
    assert_eq!(count(&db, tv, MediaKind::Show).await, 1);
    assert_eq!(count(&db, tv, MediaKind::Season).await, 1);
    assert_eq!(count(&db, tv, MediaKind::Episode).await, 2);
    let still: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_items WHERE id = ?")
        .bind(second)
        .fetch_one(&db.read)
        .await
        .unwrap();
    assert_eq!(still, 1, "the moved episode keeps its id (and its history)");
}

#[tokio::test]
async fn trailers_are_extras_of_their_movie() {
    let Some((db, scanner, dir)) = setup().await else { return };
    let cancel = CancellationToken::new();
    let root = dir.path().join("lib");
    copy_movie(&root, "Heat (1995)/Heat (1995).mp4");
    copy_movie(&root, "Heat (1995)/Heat (1995)-trailer.mp4");
    copy_movie(&root, "Heat (1995)/Trailers/Teaser.mp4");
    copy_movie(&root, "Shared/Alpha (2001).mp4");
    copy_movie(&root, "Shared/Beta (2002).mp4");
    copy_movie(&root, "Shared/Alpha (2001)-trailer.mp4");
    // Two movies in the folder: a bare `trailer.mp4` belongs to neither.
    copy_movie(&root, "Shared/trailer.mp4");
    let lib = library(&db, LibraryKind::Movie, &root).await;
    scanner.scan(lib, &cancel, |_| {}).await.unwrap();
    assert_eq!(count(&db, lib, MediaKind::Movie).await, 3);

    let extras: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT m.title, e.title, e.extra_kind FROM media_items e
         JOIN media_items m ON m.id = e.parent_id WHERE e.kind = 'extra' ORDER BY m.title, e.title",
    )
    .fetch_all(&db.read)
    .await
    .unwrap();
    let extras: Vec<(&str, &str, &str)> =
        extras.iter().map(|(m, e, k)| (m.as_str(), e.as_str(), k.as_str())).collect();
    assert_eq!(
        extras,
        [
            ("Alpha", "Alpha (2001)-trailer", "trailer"),
            ("Heat", "Heat (1995)-trailer", "trailer"),
            ("Heat", "Teaser", "trailer"),
        ]
    );

    // Extras are known files now: only the trailer without a movie is probed again.
    let again = scanner.scan(lib, &cancel, |_| {}).await.unwrap();
    assert_eq!(again.probed, 1, "{again:?}");
}

fn copy_song(dest_root: &Path, rel: &str) {
    let dest = dest_root.join(rel);
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::copy(
        media_root().join("Music/Test Artist/Test Album (2020)/02 - Second Song.mp3"),
        dest,
    )
    .unwrap();
}

#[tokio::test]
async fn theme_songs_and_backdrop_videos_belong_to_films_and_series() {
    let Some((db, scanner, dir)) = setup().await else { return };
    let cancel = CancellationToken::new();
    let films = dir.path().join("films");
    copy_movie(&films, "Heat (1995)/Heat (1995).mp4");
    copy_song(&films, "Heat (1995)/theme.mp3");
    copy_movie(&films, "Heat (1995)/backdrops/loop.mp4");
    // Other audio in a film library is still ignored.
    copy_song(&films, "Heat (1995)/soundtrack.mp3");
    let lib = library(&db, LibraryKind::Movie, &films).await;
    scanner.scan(lib, &cancel, |_| {}).await.unwrap();

    let tv = dir.path().join("tv");
    copy_episode(
        &tv,
        "Test Show - S01E01 - Pilot.mkv",
        "Test Show (2019)/Season 01/Test Show - S01E01 - Pilot.mkv",
    );
    copy_song(&tv, "Test Show (2019)/theme-music/Opening.mp3");
    copy_movie(&tv, "Test Show (2019)/backdrops/Waves.mp4");
    let shows = library(&db, LibraryKind::Show, &tv).await;
    let stats = scanner.scan(shows, &cancel, |_| {}).await.unwrap();
    assert_eq!(stats.failed, 0, "{stats:?}");
    assert_eq!(count(&db, shows, MediaKind::Show).await, 1);

    let extras: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT m.kind, m.title, e.title, e.extra_kind FROM media_items e
         JOIN media_items m ON m.id = e.parent_id WHERE e.kind = 'extra'
         ORDER BY m.kind, e.extra_kind, e.title",
    )
    .fetch_all(&db.read)
    .await
    .unwrap();
    let extras: Vec<(&str, &str, &str)> =
        extras.iter().map(|(k, _, e, x)| (k.as_str(), e.as_str(), x.as_str())).collect();
    assert_eq!(
        extras,
        [
            ("movie", "loop", "backdrop"),
            ("movie", "theme", "theme"),
            ("show", "Waves", "backdrop"),
            ("show", "Opening", "theme"),
        ]
    );
}
