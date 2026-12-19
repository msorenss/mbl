//! Music libraries: album covers from folder pictures or the picture inside the file, artist
//! pictures from the artist's folder, and genres from tags on tracks, albums and artists.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use camino::Utf8PathBuf;
use mbl_core::events::EventBus;
use mbl_core::{LibraryKind, time::now_ms};
use mbl_db::repo::libraries::LibrariesRepo;
use mbl_db::{Db, DbOptions};
use mbl_probe::FfTools;
use mbl_scanner::Scanner;
use tokio_util::sync::CancellationToken;

/// One second of tone with tags, and (for `.mp3`/`.flac`) a 64×48 picture inside when `cover`.
async fn track(tools: &FfTools, out: &Path, tags: &[(&str, &str)], cover: bool) {
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    let mut cmd = tokio::process::Command::new(&tools.ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "sine=duration=1"]);
    if cover {
        cmd.args(["-f", "lavfi", "-i", "color=c=red:s=64x48:d=1"]);
        cmd.args(["-map", "0:a", "-map", "1:v", "-frames:v", "1", "-c:v", "mjpeg"]);
        cmd.args(["-disposition:v", "attached_pic"]);
        if out.extension().is_some_and(|e| e == "mp3") {
            cmd.args(["-id3v2_version", "3"]);
        }
    }
    for (key, value) in tags {
        cmd.args(["-metadata", &format!("{key}={value}")]);
    }
    let status = cmd.arg(out).status().await.unwrap();
    assert!(status.success(), "ffmpeg failed for {}", out.display());
}

/// A small real PNG.
fn png(path: &Path) {
    let img = image::RgbImage::from_pixel(8, 8, image::Rgb([0, 128, 255]));
    img.save(path).unwrap();
}

async fn item(db: &Db, kind: &str, title: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM media_items WHERE kind = ? AND title = ?")
        .bind(kind)
        .bind(title)
        .fetch_one(&db.read)
        .await
        .unwrap()
}

async fn poster(db: &Db, item: i64) -> Option<String> {
    sqlx::query_scalar("SELECT source_url FROM artwork WHERE item_id = ? AND kind = 'poster'")
        .bind(item)
        .fetch_optional(&db.read)
        .await
        .unwrap()
}

async fn genres(db: &Db, item: i64) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id
         WHERE it.item_id = ? AND t.kind = 'genre' ORDER BY t.name",
    )
    .bind(item)
    .fetch_all(&db.read)
    .await
    .unwrap()
}

#[tokio::test]
async fn music_gets_covers_artist_pictures_and_genres_from_its_files() {
    let Ok(tools) = FfTools::locate("", "").await else {
        eprintln!("skipping: FFmpeg is not installed");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let db_path = Utf8PathBuf::from_path_buf(dir.path().join("mbl.db")).unwrap();
    let db = Db::connect(&db_path, &DbOptions::default()).await.unwrap();
    let scanner = Scanner::new(db.clone(), Some(tools.clone()), EventBus::default(), None, 2);
    let cancel = CancellationToken::new();
    let root = dir.path().join("Music");

    // Artist/Album with the cover only inside the files; a picture in the artist's folder.
    let one = root.join("Neon Practice/Night Shift");
    for (n, title) in [(1, "Refactor My Heart"), (2, "Merge Conflict")] {
        let tags = [
            ("title", title),
            ("artist", "Neon Practice"),
            ("album", "Night Shift"),
            ("track", &n.to_string()),
            ("genre", "Electronic; Synthwave"),
        ];
        track(&tools, &one.join(format!("{n:02}.mp3")), &tags, true).await;
    }
    png(&root.join("Neon Practice/folder.png"));
    // A second album by the same artist: FLAC with a folder cover and another genre.
    let two = root.join("Neon Practice/Daylight");
    let tags = [
        ("title", "Sunrise"),
        ("artist", "Neon Practice"),
        ("album", "Daylight"),
        ("genre", "Ambient"),
    ];
    track(&tools, &two.join("01.flac"), &tags, true).await;
    png(&two.join("Cover.PNG"));
    // A flat album straight under the root: the root's folder picture is not the artist's.
    let tags =
        [("title", "Loose"), ("artist", "Somebody"), ("album", "Loose Ends"), ("genre", "17")];
    track(&tools, &root.join("Loose Ends/01.mp3"), &tags, false).await;
    png(&root.join("folder.png"));

    let root_str = std::fs::canonicalize(&root).unwrap().to_str().unwrap().to_owned();
    let library = LibrariesRepo::new(db.clone())
        .insert("Music", LibraryKind::Music, std::slice::from_ref(&root_str), now_ms())
        .await
        .unwrap();
    let stats = scanner.scan(library, &cancel, |_| {}).await.unwrap();
    assert_eq!(stats.failed, 0, "{stats:?}");
    let root = Path::new(&root_str);

    let night = item(&db, "album", "Night Shift").await;
    let first = root.join("Neon Practice/Night Shift/01.mp3");
    assert_eq!(
        poster(&db, night).await,
        Some(mbl_images::embedded_source(first.to_str().unwrap()))
    );
    let daylight = item(&db, "album", "Daylight").await;
    assert_eq!(
        poster(&db, daylight).await,
        Some(format!("file:{}", root.join("Neon Practice/Daylight/Cover.PNG").display())),
        "a folder picture wins over the one inside the file"
    );
    let artist = item(&db, "artist", "Neon Practice").await;
    assert_eq!(
        poster(&db, artist).await,
        Some(format!("file:{}", root.join("Neon Practice/folder.png").display()))
    );
    assert_eq!(poster(&db, item(&db, "album", "Loose Ends").await).await, None);
    assert_eq!(poster(&db, item(&db, "artist", "Somebody").await).await, None);

    assert_eq!(
        genres(&db, item(&db, "track", "Merge Conflict").await).await,
        ["Electronic", "Synthwave"]
    );
    assert_eq!(genres(&db, night).await, ["Electronic", "Synthwave"]);
    assert_eq!(genres(&db, daylight).await, ["Ambient"]);
    assert_eq!(genres(&db, artist).await, ["Ambient", "Electronic", "Synthwave"]);
    // FFmpeg turns ID3v1 genre numbers into names.
    assert_eq!(genres(&db, item(&db, "track", "Loose").await).await, ["Rock"]);

    // The picture inside the file can be read and stored.
    let store = mbl_images::ImageStore::new(&dir.path().join("cache")).unwrap();
    let got = store.ingest(&mbl_images::embedded_source(first.to_str().unwrap())).await.unwrap();
    assert_eq!((got.width, got.height), (64, 48));
    let flac = root.join("Neon Practice/Daylight/01.flac");
    let got = store.ingest(&mbl_images::embedded_source(flac.to_str().unwrap())).await.unwrap();
    assert_eq!((got.width, got.height), (64, 48));
    let none = root.join("Loose Ends/01.mp3");
    assert!(store.ingest(&mbl_images::embedded_source(none.to_str().unwrap())).await.is_err());

    // A rescan keeps everything as it was.
    let again = scanner.scan(library, &cancel, |_| {}).await.unwrap();
    assert_eq!((again.failed, again.new_items), (0, 0), "{again:?}");
    assert_eq!(genres(&db, artist).await, ["Ambient", "Electronic", "Synthwave"]);

    // A library scanned before pictures and genres were read gets them on its next scan,
    // even though no file changed.
    sqlx::query("DELETE FROM artwork").execute(&db.write).await.unwrap();
    sqlx::query("DELETE FROM item_tags").execute(&db.write).await.unwrap();
    let again = scanner.scan(library, &cancel, |_| {}).await.unwrap();
    assert_eq!((again.failed, again.new_items), (0, 0), "{again:?}");
    assert_eq!(
        poster(&db, night).await,
        Some(mbl_images::embedded_source(first.to_str().unwrap()))
    );
    assert!(poster(&db, daylight).await.unwrap().ends_with("Cover.PNG"));
    assert!(poster(&db, artist).await.unwrap().ends_with("folder.png"));
    assert_eq!(poster(&db, item(&db, "artist", "Somebody").await).await, None);
    assert_eq!(genres(&db, artist).await, ["Ambient", "Electronic", "Synthwave"]);
    assert_eq!(
        genres(&db, item(&db, "track", "Merge Conflict").await).await,
        ["Electronic", "Synthwave"]
    );
}
