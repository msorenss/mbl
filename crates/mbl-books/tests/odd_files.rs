//! Book files are untrusted: damaged, hostile or just odd ones must give an error or partial
//! information, never a panic, a hang or an entry outside the archive.

#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::path::{Path, PathBuf};

use mbl_books::{BookError, comic_pages, epub_book, inspect, read_entry, resolve_href};

fn zip(dir: &Path, name: &str, entries: &[(&str, &[u8])]) -> PathBuf {
    let path = dir.join(name);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (entry, data) in entries {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file(*entry, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
    path
}

const CONTAINER: &[u8] =
    br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#;

fn opf(manifest: &str, spine: &str) -> String {
    format!(
        r#"<package><metadata><title>T</title><meta name="cover" content="cov"/></metadata>
        <manifest>{manifest}</manifest><spine>{spine}</spine></package>"#
    )
}

#[test]
fn epubs_without_their_parts_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    // No container.
    let path = zip(dir.path(), "a.epub", &[("mimetype", b"application/epub+zip")]);
    assert!(matches!(inspect(&path), Err(BookError::Entry(_))));
    // A container that names no package document.
    let path = zip(dir.path(), "b.epub", &[("META-INF/container.xml", b"<container/>")]);
    assert!(matches!(inspect(&path), Err(BookError::Unreadable(_))));
    // A package document that is not there.
    let path = zip(dir.path(), "c.epub", &[("META-INF/container.xml", CONTAINER)]);
    assert!(matches!(inspect(&path), Err(BookError::Entry(_))));
    // Nothing to read.
    let empty = opf(r#"<item id="c1" href="one.xhtml" media-type="application/xhtml+xml"/>"#, "");
    let path = zip(
        dir.path(),
        "d.epub",
        &[("META-INF/container.xml", CONTAINER), ("OEBPS/content.opf", empty.as_bytes())],
    );
    assert!(matches!(inspect(&path), Err(BookError::Unreadable(_))));
    assert!(epub_book(&path).is_err());
}

#[test]
fn manifest_entries_that_leave_the_archive_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let package = opf(
        r#"<item id="c1" href="../../../etc/passwd" media-type="application/xhtml+xml"/>
           <item id="c2" href="/etc/hosts" media-type="application/xhtml+xml"/>
           <item id="c3" href="text/ok.xhtml" media-type="application/xhtml+xml"/>
           <item id="cov" href="../../cover.jpg" media-type="image/jpeg"/>"#,
        r#"<itemref idref="c1"/><itemref idref="c2"/><itemref idref="c3"/>"#,
    );
    let path = zip(
        dir.path(),
        "book.epub",
        &[("META-INF/container.xml", CONTAINER), ("OEBPS/content.opf", package.as_bytes())],
    );
    let book = epub_book(&path).unwrap();
    let hrefs: Vec<_> = book.spine.iter().map(|s| s.href.as_str()).collect();
    assert_eq!(hrefs, ["OEBPS/text/ok.xhtml"]);
    assert_eq!(inspect(&path).unwrap().cover, None);
}

#[test]
fn hrefs_with_odd_percent_signs_do_not_panic() {
    assert_eq!(resolve_href("OEBPS", "%aé.xhtml").as_deref(), Some("OEBPS/%aé.xhtml"));
    assert_eq!(resolve_href("OEBPS", "a%").as_deref(), Some("OEBPS/a%"));
    assert_eq!(resolve_href("OEBPS", "a%4").as_deref(), Some("OEBPS/a%4"));
    assert_eq!(resolve_href("OEBPS", "%é%41").as_deref(), Some("OEBPS/%éA"));
    assert_eq!(resolve_href("OEBPS", "%2e%2e/%2e%2e/x"), None);
}

#[test]
fn deeply_nested_or_huge_xml_is_cut_off_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let deep = format!(
        "{}{}",
        "<a>".repeat(200_000),
        r#"<item id="c1" href="one.xhtml" media-type="application/xhtml+xml"/>"#
    );
    let package = opf(&deep, r#"<itemref idref="c1"/>"#);
    let path = zip(
        dir.path(),
        "deep.epub",
        &[("META-INF/container.xml", CONTAINER), ("OEBPS/content.opf", package.as_bytes())],
    );
    // The parser stops at its depth limit; the result is an error, not a stack overflow.
    assert!(inspect(&path).is_err());

    let wide = opf(&"<x/>".repeat(100_000), "");
    let path = zip(
        dir.path(),
        "wide.epub",
        &[("META-INF/container.xml", CONTAINER), ("OEBPS/content.opf", wide.as_bytes())],
    );
    assert!(inspect(&path).is_err());
}

#[test]
fn entries_that_inflate_past_the_limit_are_not_read() {
    let dir = tempfile::tempdir().unwrap();
    // 2 MiB of zeros compresses to a few KiB; ComicInfo.xml is read only up to 1 MiB.
    let zeros = vec![0u8; 2 * 1024 * 1024];
    let path = zip(
        dir.path(),
        "bomb.cbz",
        &[("01.jpg", b"x"), ("ComicInfo.xml", &zeros), ("big.bin", &zeros)],
    );
    let info = inspect(&path).unwrap();
    assert_eq!((info.pages, info.title), (Some(1), None));
    assert!(matches!(read_entry(&path, "big.bin", 1024), Err(BookError::Entry(_))));
    assert_eq!(read_entry(&path, "big.bin", 4 * 1024 * 1024).unwrap().len(), zeros.len());
}

#[test]
fn damaged_archives_and_empty_comics_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let garbage = dir.path().join("garbage.cbz");
    std::fs::write(&garbage, b"PK\x03\x04 this is not a zip").unwrap();
    assert!(inspect(&garbage).is_err());
    assert!(comic_pages(&garbage).is_err());

    let good = zip(dir.path(), "cut.cbz", &[("01.jpg", &[7u8; 4096])]);
    let bytes = std::fs::read(&good).unwrap();
    let cut = dir.path().join("cut2.cbz");
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    assert!(inspect(&cut).is_err());

    let hidden = zip(
        dir.path(),
        "hidden.cbz",
        &[(".cover.jpg", b"x"), ("__MACOSX/01.jpg", b"x"), ("notes.txt", b"x")],
    );
    assert!(matches!(inspect(&hidden), Err(BookError::Unreadable(_))));
    assert!(inspect(&dir.path().join("missing.cbz")).is_err());
}

#[test]
fn odd_pdfs_give_what_they_have() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    // Unterminated strings and dictionaries.
    let info = inspect(&write("a.pdf", b"%PDF-1.4 /Type /Pages /Count 3 /Title (no end")).unwrap();
    assert_eq!((info.pages, info.title.as_deref()), (Some(3), Some("no end")));
    let info = inspect(&write("b.pdf", b"%PDF-1.4 /Title <4142")).unwrap();
    assert_eq!(info.title, None);
    let info = inspect(&write("c.pdf", b"%PDF-1.4 /Title <414>")).unwrap();
    assert_eq!(info.title.as_deref(), Some("A@"));
    let info = inspect(&write("d.pdf", b"%PDF-1.4 /Type/Pages /Count")).unwrap();
    assert_eq!(info.pages, None);
    // A broken compressed stream.
    let info =
        inspect(&write("e.pdf", b"%PDF-1.5 /Filter /FlateDecode >>\nstream\nnot zlib\nendstream"))
            .unwrap();
    assert_eq!(info.pages, None);
    assert!(inspect(&write("f.pdf", b"%PD")).is_err());
}

#[test]
fn a_pdf_full_of_page_trees_without_an_end_is_read_in_linear_time() {
    // Each `/Type /Pages` used to search to the start and the end of the file for its
    // dictionary: 200,000 of them in 3 MB took minutes.
    let dir = tempfile::tempdir().unwrap();
    let mut pdf = b"%PDF-1.4\n".to_vec();
    for _ in 0..200_000 {
        pdf.extend_from_slice(b"/Type /Pages ");
    }
    pdf.extend_from_slice(b"<< /Type /Pages /Count 9 >>");
    let path = dir.path().join("many.pdf");
    std::fs::write(&path, &pdf).unwrap();
    let started = std::time::Instant::now();
    assert_eq!(inspect(&path).unwrap().pages, Some(9));
    assert!(started.elapsed().as_secs() < 30, "took {:?}", started.elapsed());
}
