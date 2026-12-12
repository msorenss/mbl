//! Books are not media files: their details come from `mbl-books`, carried through the scan in
//! a [`MediaInfo`] so books are stored and moved like any other file.

use mbl_books::BookInfo;
use mbl_core::{Error, Result};
use mbl_parser::walk::FoundFile;
use mbl_probe::MediaInfo;

/// Tag holding the book's details as JSON.
pub const BOOK_TAG: &str = "mbl.book";

pub async fn probe(file: &FoundFile) -> Result<MediaInfo> {
    let path = std::path::PathBuf::from(&file.path);
    let info = tokio::task::spawn_blocking(move || mbl_books::inspect(&path))
        .await
        .map_err(Error::internal)?
        .map_err(|e| Error::Validation(e.to_string()))?;
    let mut tags = std::collections::BTreeMap::new();
    tags.insert(BOOK_TAG.to_owned(), serde_json::to_string(&info).map_err(Error::internal)?);
    Ok(MediaInfo {
        container: info.format.map(|f| f.as_str()).unwrap_or("book").to_owned(),
        duration_ms: 0,
        bitrate: None,
        size: u64::try_from(file.size).unwrap_or(0),
        streams: Vec::new(),
        chapters: Vec::new(),
        tags,
    })
}

pub fn info(media: &MediaInfo) -> BookInfo {
    media.tags.get(BOOK_TAG).and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default()
}
