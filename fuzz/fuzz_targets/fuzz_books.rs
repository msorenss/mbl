#![no_main]
//! Book files are untrusted: any bytes, read as an EPUB, a comic (CBZ) or a PDF, must give an
//! error or what they have, never a panic or a hang.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((kind, bytes)) = data.split_first() else { return };
    let ext = ["epub", "cbz", "pdf"][usize::from(*kind) % 3];
    let path = std::env::temp_dir().join(format!("mbl-fuzz-books-{}.{ext}", std::process::id()));
    if std::fs::write(&path, bytes).is_err() {
        return;
    }
    let _ = mbl_books::inspect(&path);
    if ext == "epub" {
        let _ = mbl_books::epub_book(&path);
    }
    if ext == "cbz" {
        let _ = mbl_books::comic_pages(&path);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        let _ = mbl_books::resolve_href("OEBPS/text", s);
    }
});
