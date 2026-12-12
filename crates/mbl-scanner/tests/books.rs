//! Book and audiobook libraries: e-books and comics are read without FFmpeg, audiobooks become
//! one item per book with its parts in order, and covers come from the files.
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::path::Path;

use camino::Utf8PathBuf;
use mbl_core::events::EventBus;
use mbl_core::{LibraryKind, MediaKind, time::now_ms};
use mbl_db::repo::libraries::LibrariesRepo;
use mbl_db::{Db, DbOptions};
use mbl_probe::FfTools;
use mbl_scanner::Scanner;
use tokio_util::sync::CancellationToken;

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, data) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

const OPF: &str = r##"<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:title>The Left Hand of Darkness</dc:title>
  <dc:creator>Ursula K. Le Guin</dc:creator>
  <dc:date>1969</dc:date>
  <meta name="calibre:series" content="Hainish Cycle"/>
  <meta name="calibre:series_index" content="4"/>
  <meta name="cover" content="cov"/>
</metadata>
<manifest>
  <item id="c1" href="one.xhtml" media-type="application/xhtml+xml"/>
  <item id="cov" href="cover.png" media-type="image/png"/>
</manifest>
<spine><itemref idref="c1"/></spine>
</package>"##;

async fn tags(db: &Db, item: i64, kind: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id
         WHERE it.item_id = ? AND t.kind = ? ORDER BY t.name",
    )
    .bind(item)
    .bind(kind)
    .fetch_all(&db.read)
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

#[tokio::test]
async fn books_comics_and_audiobooks_are_scanned_with_their_people_and_covers() {
    let Ok(tools) = FfTools::locate("", "").await else {
        eprintln!("skipping: FFmpeg is not installed");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let db_path = Utf8PathBuf::from_path_buf(dir.path().join("mbl.db")).unwrap();
    let db = Db::connect(&db_path, &DbOptions::default()).await.unwrap();
    let scanner = Scanner::new(db.clone(), Some(tools.clone()), EventBus::default(), None, 2);
    let cancel = CancellationToken::new();

    // Books: an EPUB with a cover inside, a comic with ComicInfo.xml.
    let books_root = dir.path().join("Books");
    std::fs::create_dir_all(&books_root).unwrap();
    let container = br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#;
    write_zip(
        &books_root.join("left-hand.epub"),
        &[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", container),
            ("OEBPS/content.opf", OPF.as_bytes()),
            ("OEBPS/one.xhtml", b"<html><body><p>Hi</p></body></html>"),
            ("OEBPS/cover.png", b"png"),
        ],
    );
    let comic_info = br#"<ComicInfo><Series>Saga</Series><Number>1</Number><Title>Chapter One</Title><Writer>Brian K. Vaughan</Writer><Year>2012</Year></ComicInfo>"#;
    write_zip(
        &books_root.join("Saga 001.cbz"),
        &[("ComicInfo.xml", comic_info), ("p2.jpg", b"b"), ("p1.jpg", b"a"), ("p10.jpg", b"c")],
    );
    let root = std::fs::canonicalize(&books_root).unwrap().to_str().unwrap().to_owned();
    let books = LibrariesRepo::new(db.clone())
        .insert("Books", LibraryKind::Book, std::slice::from_ref(&root), now_ms())
        .await
        .unwrap();
    let stats = scanner.scan(books, &cancel, |_| {}).await.unwrap();
    assert_eq!(stats.failed, 0, "{stats:?}");
    let found: Vec<(i64, String, Option<i64>, Option<i32>)> = sqlx::query_as(
        "SELECT id, title, idx, year FROM media_items WHERE library_id = ? AND kind = 'book'
         ORDER BY title",
    )
    .bind(books.0)
    .fetch_all(&db.read)
    .await
    .unwrap();
    assert_eq!(found.len(), 2, "{found:?}");
    let (comic, epub) = (&found[0], &found[1]);
    assert_eq!((comic.1.as_str(), comic.2, comic.3), ("Chapter One", Some(1), Some(2012)));
    assert_eq!(
        (epub.1.as_str(), epub.2, epub.3),
        ("The Left Hand of Darkness", Some(4), Some(1969))
    );
    assert_eq!(tags(&db, epub.0, "author").await, ["Ursula K. Le Guin"]);
    assert_eq!(tags(&db, epub.0, "series").await, ["Hainish Cycle"]);
    assert_eq!(tags(&db, comic.0, "author").await, ["Brian K. Vaughan"]);
    assert_eq!(
        poster(&db, epub.0).await,
        Some(format!(
            "zip:{}\tOEBPS/cover.png",
            std::path::Path::new(&root).join("left-hand.epub").display()
        ))
    );
    assert_eq!(
        poster(&db, comic.0).await,
        Some(format!("zip:{}\tp1.jpg", std::path::Path::new(&root).join("Saga 001.cbz").display()))
    );
    // A rescan finds nothing new.
    let again = scanner.scan(books, &cancel, |_| {}).await.unwrap();
    assert_eq!((again.failed, again.new_items), (0, 0), "{again:?}");

    // An audiobook as a folder of tagged parts under its author, with a cover picture.
    let book_dir = dir.path().join("Audiobooks/Frank Herbert/Dune");
    std::fs::create_dir_all(&book_dir).unwrap();
    for (n, title) in [(2, "The Desert"), (1, "Book One")] {
        let out = book_dir.join(format!("{n:02} - part.mp3"));
        let status = tokio::process::Command::new(&tools.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("sine=frequency=440:duration=1")
            .args(["-metadata", &format!("title={title}"), "-metadata", "album=Dune"])
            .args(["-metadata", "narrator=Scott Brick", "-metadata", &format!("track={n}")])
            .arg(&out)
            .status()
            .await
            .unwrap();
        assert!(status.success());
    }
    std::fs::write(book_dir.join("cover.jpg"), b"jpg").unwrap();
    let audio_root = std::fs::canonicalize(dir.path().join("Audiobooks")).unwrap();
    let audio = LibrariesRepo::new(db.clone())
        .insert(
            "Audiobooks",
            LibraryKind::Audiobook,
            &[audio_root.to_str().unwrap().to_owned()],
            now_ms(),
        )
        .await
        .unwrap();
    let stats = scanner.scan(audio, &cancel, |_| {}).await.unwrap();
    assert_eq!(stats.failed, 0, "{stats:?}");
    let book: (i64, String) =
        sqlx::query_as("SELECT id, title FROM media_items WHERE library_id = ? AND kind = ?")
            .bind(audio.0)
            .bind(MediaKind::Audiobook)
            .fetch_one(&db.read)
            .await
            .unwrap();
    assert_eq!(book.1, "Dune");
    let parts: Vec<String> = sqlx::query_scalar(
        "SELECT title FROM media_items WHERE parent_id = ? AND kind = 'track'
         ORDER BY COALESCE(parent_idx, 0), COALESCE(idx, 0), sort_title",
    )
    .bind(book.0)
    .fetch_all(&db.read)
    .await
    .unwrap();
    assert_eq!(parts, ["Book One", "The Desert"]);
    // No artist tag: the author is the folder above the book.
    assert_eq!(tags(&db, book.0, "author").await, ["Frank Herbert"]);
    assert_eq!(tags(&db, book.0, "narrator").await, ["Scott Brick"]);
    let cover = poster(&db, book.0).await.unwrap();
    assert!(
        cover.starts_with("file:")
            && cover
                .ends_with(&std::path::Path::new("Dune").join("cover.jpg").display().to_string()),
        "{cover}"
    );
}
