//! The file MBL's own files travel in between servers: a ZIP with `manifest.json` first and the
//! files as `files/<number>.<ending>`. It only knows about files and their description; what a
//! kind means, and which song or film it belongs to, is decided by the callers.
//!
//! What is read comes from somewhere else and is trusted in nothing: names, numbers, sizes and
//! checksums are checked before a file is handed on, and no name from the archive becomes a path.

use std::collections::HashSet;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use aws_lc_rs::digest::{Context, SHA256};
use mbl_core::{Error, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Bumped when an older MBL could not read the file.
pub const FORMAT: u32 = 1;
const MANIFEST: &str = "manifest.json";
const MAX_MANIFEST: u64 = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 200_000;
const MB: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    Karaoke,
    Lyrics,
    Stems,
    Subtitles,
    Recordings,
}

impl FileKind {
    /// The largest single file taken.
    pub const fn max_size(self) -> u64 {
        match self {
            Self::Karaoke | Self::Lyrics => 4 * MB,
            Self::Subtitles => 32 * MB,
            Self::Recordings => crate::karaoke_recordings::MAX_UPLOAD as u64,
            Self::Stems => 256 * MB,
        }
    }

    /// Endings that may be in the archive for this kind.
    const fn endings(self) -> &'static [&'static str] {
        match self {
            Self::Karaoke => &["txt", "json"],
            Self::Lyrics => &["json"],
            Self::Subtitles => &["srt"],
            Self::Recordings => &["webm", "ogg", "m4a"],
            Self::Stems => &["m4a", "json"],
        }
    }

    const fn is_text(self) -> bool {
        matches!(self, Self::Karaoke | Self::Lyrics | Self::Subtitles)
    }
}

/// One file in the archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub kind: FileKind,
    /// The `ref` of the song or film it belongs to.
    pub media: u32,
    pub file: String,
    pub size: u64,
    /// Hexadecimal.
    pub sha256: String,
    /// What else the kind needs.
    #[serde(default)]
    pub info: serde_json::Value,
}

/// A song or film; `key` is what finds it on another server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Media<K> {
    #[serde(rename = "ref")]
    pub reference: u32,
    #[serde(flatten)]
    pub key: K,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest<K> {
    pub format: u32,
    pub mbl: String,
    /// Unix time in ms.
    pub created_at: i64,
    pub media: Vec<Media<K>>,
    pub entries: Vec<Entry>,
}

/// Where a file's content is taken from.
#[derive(Debug, Clone)]
pub enum Source {
    File(PathBuf),
    Bytes(Vec<u8>),
    /// What the function makes of the file, when it is put in the archive.
    Read(fn(&Path) -> std::io::Result<Vec<u8>>, PathBuf),
}

impl Source {
    fn open(&self) -> std::io::Result<Box<dyn Read + '_>> {
        Ok(match self {
            Self::File(path) => Box::new(BufReader::new(File::open(path)?)),
            Self::Bytes(bytes) => Box::new(bytes.as_slice()),
            Self::Read(read, path) => Box::new(std::io::Cursor::new(read(path)?)),
        })
    }
}

/// A file to put in the archive.
#[derive(Debug, Clone)]
pub struct NewEntry {
    pub kind: FileKind,
    pub media: u32,
    pub ending: &'static str,
    pub source: Source,
    pub info: serde_json::Value,
}

fn bad(what: impl std::fmt::Display) -> Error {
    Error::Validation(format!("this is not a file MBL can import: {what}"))
}

/// Copies at most `limit` bytes; returns the size and the checksum. More than that is an error.
fn copy(from: &mut dyn Read, to: &mut dyn Write, limit: u64) -> Result<(u64, String)> {
    let mut sum = Context::new(&SHA256);
    let mut size = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = from.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > limit {
            return Err(bad("a file in it is too large"));
        }
        sum.update(&buffer[..n]);
        to.write_all(&buffer[..n])?;
    }
    let hex = sum.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
    Ok((size, hex))
}

/// Writes an archive to `to`. Files that cannot be read, or are larger than their kind allows,
/// are left out; how many is returned. Blocking.
pub fn write<K: Serialize>(
    to: &Path,
    mbl: &str,
    created_at: i64,
    media: Vec<Media<K>>,
    files: &[NewEntry],
) -> Result<usize> {
    let mut entries = Vec::with_capacity(files.len());
    let mut sources = Vec::with_capacity(files.len());
    for file in files {
        // The manifest comes first and has the checksums, so each file is read twice.
        let read = file
            .source
            .open()
            .map_err(Error::from)
            .and_then(|mut from| copy(&mut from, &mut std::io::sink(), file.kind.max_size()));
        let Ok((size, sha256)) = read else { continue };
        entries.push(Entry {
            kind: file.kind,
            media: file.media,
            file: format!("files/{}.{}", entries.len() + 1, file.ending),
            size,
            sha256,
            info: file.info.clone(),
        });
        sources.push(&file.source);
    }
    if entries.len() > MAX_ENTRIES {
        return Err(Error::Validation(format!("at most {MAX_ENTRIES} files fit in one export")));
    }
    let left_out = files.len() - entries.len();
    let manifest = Manifest { format: FORMAT, mbl: mbl.to_owned(), created_at, media, entries };

    let mut zip = ZipWriter::new(BufWriter::new(File::create(to)?));
    let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let plain = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file(MANIFEST, packed).map_err(internal)?;
    let text = serde_json::to_vec(&manifest).map_err(internal)?;
    if text.len() as u64 > MAX_MANIFEST {
        return Err(Error::Validation("too many files for one export".into()));
    }
    zip.write_all(&text)?;
    for (entry, source) in manifest.entries.iter().zip(sources) {
        zip.start_file(&entry.file, if entry.kind.is_text() { packed } else { plain })
            .map_err(internal)?;
        let (size, sum) = copy(&mut source.open()?, &mut zip, entry.kind.max_size())?;
        if size != entry.size || sum != entry.sha256 {
            return Err(Error::Conflict("a file changed during the export; try again".into()));
        }
    }
    zip.finish().map_err(internal)?.flush()?;
    Ok(left_out)
}

fn internal(error: impl std::fmt::Display) -> Error {
    Error::Unavailable(format!("the export could not be written: {error}"))
}

/// An archive somebody sent, with its manifest checked.
pub struct Archive<K> {
    zip: ZipArchive<BufReader<File>>,
    pub manifest: Manifest<K>,
}

impl<K> std::fmt::Debug for Archive<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Archive").field("entries", &self.manifest.entries.len()).finish()
    }
}

#[derive(Deserialize)]
struct Head {
    format: u32,
}

impl<K: DeserializeOwned> Archive<K> {
    /// Opens an archive and checks its manifest. Blocking.
    pub fn open(path: &Path) -> Result<Self> {
        let mut zip = ZipArchive::new(BufReader::new(File::open(path)?))
            .map_err(|_| bad("it is not a ZIP file"))?;
        let mut text = Vec::new();
        {
            let file = zip.by_name(MANIFEST).map_err(|_| bad("it has no manifest"))?;
            file.take(MAX_MANIFEST + 1)
                .read_to_end(&mut text)
                .map_err(|_| bad("its manifest is damaged"))?;
        }
        if text.len() as u64 > MAX_MANIFEST {
            return Err(bad("its manifest is too large"));
        }
        // The format is looked at alone first: a newer one may differ in everything else.
        let head: Head =
            serde_json::from_slice(&text).map_err(|_| bad("its manifest is damaged"))?;
        if head.format != FORMAT {
            return Err(Error::Validation(
                "the file was made by another version of MBL; update the older server first".into(),
            ));
        }
        let manifest: Manifest<K> =
            serde_json::from_slice(&text).map_err(|_| bad("its manifest is damaged"))?;
        check(&manifest)?;
        Ok(Self { zip, manifest })
    }

    /// Unpacks one entry to `to`, a path the caller chose. What was written is removed when the
    /// content is not what the manifest says. Blocking.
    pub fn extract(&mut self, entry: &Entry, to: &Path) -> Result<()> {
        let mut file = self.zip.by_name(&entry.file).map_err(|_| bad("a file is missing"))?;
        let done = File::create(to).map_err(Error::from).and_then(|mut out| {
            let (size, sum) = copy(&mut file, &mut out, entry.size)?;
            if size == entry.size && sum == entry.sha256 {
                Ok(())
            } else {
                Err(bad("a file in it is damaged"))
            }
        });
        if done.is_err() {
            let _ = std::fs::remove_file(to);
        }
        done
    }
}

fn check<K>(manifest: &Manifest<K>) -> Result<()> {
    if manifest.entries.len() > MAX_ENTRIES || manifest.media.len() > MAX_ENTRIES {
        return Err(bad("it has too many files"));
    }
    let media: HashSet<u32> = manifest.media.iter().map(|m| m.reference).collect();
    if media.len() != manifest.media.len() {
        return Err(bad("two titles have the same number"));
    }
    let mut names = HashSet::new();
    for entry in &manifest.entries {
        if !media.contains(&entry.media) {
            return Err(bad("a file belongs to no title"));
        }
        if !name_is_ours(entry) || !names.insert(entry.file.as_str()) {
            return Err(bad("a file has a wrong name"));
        }
        if entry.size > entry.kind.max_size() {
            return Err(bad("a file in it is too large"));
        }
    }
    Ok(())
}

/// `files/<number>.<ending of the kind>` and nothing else.
fn name_is_ours(entry: &Entry) -> bool {
    entry.file.strip_prefix("files/").and_then(|name| name.split_once('.')).is_some_and(
        |(number, ending)| {
            (1..=9).contains(&number.len())
                && number.bytes().all(|b| b.is_ascii_digit())
                && entry.kind.endings().contains(&ending)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct Key {
        title: String,
    }

    fn media() -> Vec<Media<Key>> {
        vec![Media { reference: 1, key: Key { title: "Så skimrande".into() } }]
    }

    fn entry(kind: FileKind, ending: &'static str, bytes: &[u8]) -> NewEntry {
        NewEntry { kind, media: 1, ending, source: Source::Bytes(bytes.into()), info: json!({}) }
    }

    /// An archive with this manifest and one file with this content.
    fn forged(dir: &Path, manifest: &serde_json::Value, name: &str, content: &[u8]) -> PathBuf {
        let path = dir.join("forged.zip");
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        zip.start_file(MANIFEST, SimpleFileOptions::default()).unwrap();
        zip.write_all(&serde_json::to_vec(manifest).unwrap()).unwrap();
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content).unwrap();
        zip.finish().unwrap();
        path
    }

    fn manifest(entry: serde_json::Value) -> serde_json::Value {
        json!({ "format": FORMAT, "mbl": "x", "createdAt": 0,
                "media": [{ "ref": 1, "title": "T" }], "entries": [entry] })
    }

    #[test]
    fn what_is_written_is_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("sound.m4a");
        std::fs::write(&sound, vec![7u8; 200_000]).unwrap();
        let path = dir.path().join("a.zip");
        let mut files = vec![
            entry(FileKind::Karaoke, "txt", b"#TITLE:T"),
            NewEntry { source: Source::File(sound), ..entry(FileKind::Stems, "m4a", b"") },
            // Gone since it was listed: left out, and the numbers have no gap.
            NewEntry {
                source: Source::File(dir.path().join("gone.vtt")),
                ..entry(FileKind::Subtitles, "vtt", b"")
            },
        ];
        files.push(entry(FileKind::Lyrics, "json", b"{}"));
        assert_eq!(write(&path, "3.6.0", 5, media(), &files).unwrap(), 1);

        let mut archive = Archive::<Key>::open(&path).unwrap();
        assert_eq!(archive.manifest.media, media());
        let entries = archive.manifest.entries.clone();
        let names: Vec<&str> = entries.iter().map(|e| e.file.as_str()).collect();
        assert_eq!(names, ["files/1.txt", "files/2.m4a", "files/3.json"]);
        let out = dir.path().join("out");
        archive.extract(&entries[1], &out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), vec![7u8; 200_000]);
    }

    #[test]
    fn names_that_are_not_ours_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "../1.txt",
            "files/../../1.txt",
            "files/a.txt",
            "files/1.exe",
            "files/1.txt.exe",
            "files/.txt",
            "C:\\1.txt",
            "/etc/1.txt",
        ] {
            let m = manifest(json!({ "kind": "karaoke", "media": 1, "file": name, "size": 1,
                                     "sha256": "" }));
            let path = forged(dir.path(), &m, "files/1.txt", b"x");
            assert!(Archive::<Key>::open(&path).is_err(), "{name}");
        }
    }

    #[test]
    fn damaged_and_swollen_files_are_refused_and_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        // The size is a lie: unpacking stops there, whatever the ZIP holds.
        for (size, content) in [(3u64, vec![0u8; 5_000_000]), (3, b"abd".to_vec())] {
            let m = manifest(json!({ "kind": "karaoke", "media": 1, "file": "files/1.txt",
                "size": size,
                "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" }));
            let path = forged(dir.path(), &m, "files/1.txt", &content);
            let mut archive = Archive::<Key>::open(&path).unwrap();
            let entry = archive.manifest.entries[0].clone();
            assert!(archive.extract(&entry, &out).is_err());
            assert!(!out.exists());
        }
        // Larger than its kind may be, a title that is not there, and the same name twice.
        let ok = json!({ "kind": "karaoke", "media": 1, "file": "files/1.txt", "size": 1,
                         "sha256": "" });
        let mut large = ok.clone();
        large["size"] = json!(FileKind::Karaoke.max_size() + 1);
        let mut lost = ok.clone();
        lost["media"] = json!(2);
        let mut twice = manifest(ok.clone());
        twice["entries"] = json!([ok, ok]);
        for m in [manifest(large), manifest(lost), twice] {
            let path = forged(dir.path(), &m, "files/1.txt", b"x");
            assert!(Archive::<Key>::open(&path).is_err());
        }
    }

    #[test]
    fn other_files_and_formats_are_refused_with_a_reason() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        std::fs::write(&path, b"not a zip").unwrap();
        assert!(Archive::<Key>::open(&path).unwrap_err().to_string().contains("ZIP"));
        let newer = json!({ "format": FORMAT + 1, "something": "else" });
        let path = forged(dir.path(), &newer, "x", b"");
        assert!(Archive::<Key>::open(&path).unwrap_err().to_string().contains("version"));
    }
}
