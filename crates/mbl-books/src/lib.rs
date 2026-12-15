//! Reading books and comics without any outside program: EPUB (title, authors, series,
//! cover, chapters), CBZ comics (`ComicInfo.xml`, pages in natural order) and PDF (page count,
//! title and author when they can be read).
//!
//! Every function here is blocking; call it off the async executor. Archives are read with
//! limits: entries are looked up by their exact name in the archive's own list, and no entry
//! larger than [`MAX_ENTRY`] is read.

mod epub;
mod pdf;
mod xml;

use std::cmp::Ordering;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub use epub::{EpubBook, SpineItem, epub_book};

/// Book files a book library picks up.
pub const BOOK_EXTS: &[&str] = &["epub", "pdf", "cbz"];
/// The largest archive entry that is read into memory.
pub const MAX_ENTRY: u64 = 32 * 1024 * 1024;
/// At most this many entries in an archive.
const MAX_ENTRIES: usize = 20_000;
const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "avif"];

#[derive(Debug)]
pub enum BookError {
    Io(std::io::Error),
    /// Not a book this crate can read, or a damaged one.
    Unreadable(String),
    /// An archive entry that does not exist or is too large.
    Entry(String),
}

impl std::fmt::Display for BookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "could not read the file: {e}"),
            Self::Unreadable(m) => write!(f, "not a readable book: {m}"),
            Self::Entry(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for BookError {}

impl From<std::io::Error> for BookError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<zip::result::ZipError> for BookError {
    fn from(e: zip::result::ZipError) -> Self {
        Self::Unreadable(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, BookError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum BookFormat {
    Epub,
    Pdf,
    Cbz,
}

impl BookFormat {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "epub" => Some(Self::Epub),
            "pdf" => Some(Self::Pdf),
            "cbz" => Some(Self::Cbz),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Epub => "epub",
            Self::Pdf => "pdf",
            Self::Cbz => "cbz",
        }
    }
}

/// A chapter in a book's table of contents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TocEntry {
    pub title: String,
    /// The spine position it starts in (EPUB) or its page, counted from 0.
    pub index: u32,
}

/// What a book says about itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BookInfo {
    pub format: Option<BookFormat>,
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub series: Option<String>,
    pub number: Option<f64>,
    pub language: Option<String>,
    pub description: Option<String>,
    pub publisher: Option<String>,
    pub year: Option<i32>,
    pub genres: Vec<String>,
    /// Pages (PDF, comics) or spine documents (EPUB).
    pub pages: Option<u32>,
    /// The cover's entry in the archive (EPUB, CBZ).
    pub cover: Option<String>,
    pub toc: Vec<TocEntry>,
}

/// Reads a book's metadata.
pub fn inspect(path: &Path) -> Result<BookInfo> {
    let format = BookFormat::from_path(path)
        .ok_or_else(|| BookError::Unreadable("unknown book format".into()))?;
    let mut info = match format {
        BookFormat::Epub => epub::inspect(path)?,
        BookFormat::Cbz => comic_info(path)?,
        BookFormat::Pdf => pdf::inspect(path)?,
    };
    info.format = Some(format);
    Ok(info)
}

pub(crate) fn open_archive(path: &Path) -> Result<zip::ZipArchive<File>> {
    let archive = zip::ZipArchive::new(File::open(path)?)?;
    if archive.len() > MAX_ENTRIES {
        return Err(BookError::Unreadable("too many entries in the archive".into()));
    }
    Ok(archive)
}

/// Reads one entry by its exact name, at most `max` bytes.
pub fn read_entry(path: &Path, name: &str, max: u64) -> Result<Vec<u8>> {
    let mut archive = open_archive(path)?;
    read_from(&mut archive, name, max)
}

pub(crate) fn read_from(
    archive: &mut zip::ZipArchive<File>,
    name: &str,
    max: u64,
) -> Result<Vec<u8>> {
    let mut entry =
        archive.by_name(name).map_err(|_| BookError::Entry(format!("no entry named {name}")))?;
    if entry.is_dir() || entry.size() > max.min(MAX_ENTRY) {
        return Err(BookError::Entry(format!("{name} is too large or not a file")));
    }
    let mut out = Vec::with_capacity(entry.size() as usize);
    entry.by_ref().take(max.min(MAX_ENTRY) + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max.min(MAX_ENTRY) {
        return Err(BookError::Entry(format!("{name} is larger than it says")));
    }
    Ok(out)
}

/// The names of every file entry in an archive.
pub(crate) fn entry_names(archive: &zip::ZipArchive<File>) -> Vec<String> {
    archive
        .file_names()
        .filter_map(|n| n.ok())
        .filter(|n| !n.ends_with('/'))
        .map(|n| n.into_owned())
        .collect()
}

fn is_image(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| IMAGE_EXTS.iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

/// Content type for an image or EPUB resource by its name.
pub fn content_type(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "css" => "text/css; charset=utf-8",
        "xhtml" | "xht" => "application/xhtml+xml; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// Compares names as people do: "page2" before "page10".
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let da = a.iter().take_while(|c| c.is_ascii_digit()).count();
                let db = b.iter().take_while(|c| c.is_ascii_digit()).count();
                let (na, nb) = (&a[..da], &b[..db]);
                let trim = |n: &[u8]| {
                    let zeros = n.iter().take_while(|c| **c == b'0').count();
                    n[zeros..].to_vec()
                };
                let (ta, tb) = (trim(na), trim(nb));
                let order = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(&tb));
                if order != Ordering::Equal {
                    return order;
                }
                a = &a[da..];
                b = &b[db..];
            }
            (Some(x), Some(y)) => {
                let order = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                a = &a[1..];
                b = &b[1..];
            }
        }
    }
}

/// A comic's pages: its image entries in natural order (folders and hidden files skipped).
pub fn comic_pages(path: &Path) -> Result<Vec<String>> {
    let archive = open_archive(path)?;
    Ok(pages_of(&archive))
}

fn pages_of(archive: &zip::ZipArchive<File>) -> Vec<String> {
    let mut pages: Vec<String> = entry_names(archive)
        .into_iter()
        .filter(|n| is_image(n))
        .filter(|n| !n.split('/').any(|part| part.starts_with('.') || part == "__MACOSX"))
        .collect();
    pages.sort_by(|a, b| natural_cmp(a, b));
    pages
}

fn comic_info(path: &Path) -> Result<BookInfo> {
    let mut archive = open_archive(path)?;
    let pages = pages_of(&archive);
    if pages.is_empty() {
        return Err(BookError::Unreadable("the comic has no pages".into()));
    }
    let mut info = BookInfo {
        pages: u32::try_from(pages.len()).ok(),
        cover: pages.first().cloned(),
        ..BookInfo::default()
    };
    let name = entry_names(&archive)
        .into_iter()
        .find(|n| n.rsplit('/').next().is_some_and(|f| f.eq_ignore_ascii_case("ComicInfo.xml")));
    if let Some(name) = name
        && let Ok(bytes) = read_from(&mut archive, &name, 1024 * 1024)
    {
        let text = String::from_utf8_lossy(&bytes);
        let fields = xml::simple_fields(&text);
        let get = |k: &str| {
            fields.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone())
        };
        info.title = get("Title");
        info.series = get("Series");
        info.number = get("Number").and_then(|n| n.trim().parse().ok());
        info.description = get("Summary");
        info.publisher = get("Publisher");
        info.language = get("LanguageISO");
        info.year = get("Year").and_then(|y| y.trim().parse().ok());
        info.genres = get("Genre").map(|g| split_list(&g)).unwrap_or_default();
        for role in ["Writer", "Penciller", "Artist"] {
            for person in get(role).map(|p| split_list(&p)).unwrap_or_default() {
                if !info.authors.contains(&person) {
                    info.authors.push(person);
                }
            }
        }
    }
    Ok(info)
}

fn split_list(value: &str) -> Vec<String> {
    value.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// Joins `href` (relative, as written in an EPUB document) onto the folder `base` and returns
/// the archive entry name, or `None` when it leaves the archive or is not relative.
pub fn resolve_href(base: &str, href: &str) -> Option<String> {
    let href = href.split(['#', '?']).next()?;
    if href.is_empty() || href.contains("://") || href.starts_with('/') || href.contains('\\') {
        return None;
    }
    let href = percent_decode(href);
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in href.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    let joined = parts.join("/");
    (!joined.is_empty()).then_some(joined)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // Hex digits are read as bytes: slicing the string could cut a character in two.
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).and_then(|b| (*b as char).to_digit(16)),
                bytes.get(i + 2).and_then(|b| (*b as char).to_digit(16)),
            )
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    pub(crate) fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        for (name, data) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn names_sort_as_people_read_them() {
        let mut names = vec!["p10.jpg", "p2.jpg", "P1.jpg", "p02b.jpg", "cover.jpg"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, ["cover.jpg", "P1.jpg", "p2.jpg", "p02b.jpg", "p10.jpg"]);
    }

    #[test]
    fn hrefs_stay_inside_the_archive() {
        assert_eq!(
            resolve_href("OEBPS", "text/ch1.xhtml#a").as_deref(),
            Some("OEBPS/text/ch1.xhtml")
        );
        assert_eq!(
            resolve_href("OEBPS/text", "../img/a%20b.jpg").as_deref(),
            Some("OEBPS/img/a b.jpg")
        );
        assert_eq!(resolve_href("", "../etc/passwd"), None);
        assert_eq!(resolve_href("OEBPS", "/abs"), None);
        assert_eq!(resolve_href("OEBPS", "https://example.org/x.css"), None);
    }

    #[test]
    fn comics_list_pages_and_read_comic_info() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Saga 01.cbz");
        let info = br#"<?xml version="1.0"?><ComicInfo><Title>Chapter One</Title><Series>Saga</Series>
            <Number>1</Number><Writer>Brian K. Vaughan</Writer><Penciller>Fiona Staples</Penciller>
            <Summary>A &amp; B</Summary><Year>2012</Year><Genre>Sci-Fi, Fantasy</Genre></ComicInfo>"#;
        write_zip(
            &path,
            &[
                ("pages/10.jpg", b"x"),
                ("pages/2.jpg", b"x"),
                ("__MACOSX/pages/._2.jpg", b"x"),
                ("ComicInfo.xml", info),
            ],
        );
        let book = inspect(&path).unwrap();
        assert_eq!(book.format, Some(BookFormat::Cbz));
        assert_eq!(book.title.as_deref(), Some("Chapter One"));
        assert_eq!(book.series.as_deref(), Some("Saga"));
        assert_eq!(book.number, Some(1.0));
        assert_eq!(book.authors, ["Brian K. Vaughan", "Fiona Staples"]);
        assert_eq!(book.description.as_deref(), Some("A & B"));
        assert_eq!((book.year, book.pages), (Some(2012), Some(2)));
        assert_eq!(book.genres, ["Sci-Fi", "Fantasy"]);
        assert_eq!(comic_pages(&path).unwrap(), ["pages/2.jpg", "pages/10.jpg"]);
        assert_eq!(read_entry(&path, "pages/2.jpg", 10).unwrap(), b"x");
        assert!(read_entry(&path, "pages/3.jpg", 10).is_err());
        assert!(read_entry(&path, "ComicInfo.xml", 10).is_err());
    }
}
