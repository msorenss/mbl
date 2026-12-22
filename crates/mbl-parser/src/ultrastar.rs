//! Finding a track's UltraStar karaoke file and reading its header.
//!
//! An UltraStar `.txt` belongs to an audio file when it has the same name (`Song.mp3` +
//! `Song.txt`), or when it sits in the same folder and its `#MP3:` (or `#AUDIO:`) names the
//! file, as in song packs laid out `Artist - Title/song.txt` + `audio.mp3`. The notes are
//! parsed by `mbl-service`; the scanner only needs the header, to name tracks whose audio
//! file has no tags.

use std::path::{Path, PathBuf};

/// Larger `.txt` files are not UltraStar files.
pub const MAX_FILE_BYTES: u64 = 512 * 1024;
/// At most this many `.txt` files in a folder are looked at.
const MAX_CANDIDATES: usize = 32;

/// The header lines of an UltraStar file that describe the song.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UltraStarHeader {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub language: Option<String>,
    /// The audio file it is made for (`#AUDIO`, else `#MP3`).
    pub audio: Option<String>,
    /// The game or pack the song comes from (`#EDITION`, e.g. "SingStar 80s").
    pub edition: Option<String>,
    /// Who made the file (`#CREATOR`).
    pub creator: Option<String>,
}

/// Text from bytes: UTF-8 (with or without a BOM), otherwise Windows-1252, which older
/// UltraStar files use.
pub fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
        Err(_) => bytes.iter().map(|&b| cp1252(b)).collect(),
    }
}

fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    if (0x80..0xa0).contains(&b) { HIGH[usize::from(b - 0x80)] } else { char::from(b) }
}

/// The header of an UltraStar file; `None` when the text has no `#BPM` (not UltraStar).
pub fn header(text: &str) -> Option<UltraStarHeader> {
    let mut head = UltraStarHeader::default();
    let mut bpm = false;
    let mut mp3 = None;
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix('#') else {
            // The header ends where the notes start.
            if !line.is_empty() {
                break;
            }
            continue;
        };
        let Some((key, value)) = rest.split_once(':') else { continue };
        let value = value.trim();
        let text = (!value.is_empty()).then(|| value.chars().take(200).collect::<String>());
        match key.trim().to_ascii_uppercase().as_str() {
            "BPM" => bpm = !value.is_empty(),
            "TITLE" => head.title = text,
            "ARTIST" => head.artist = text,
            "ALBUM" => head.album = text,
            "GENRE" => head.genre = text,
            "LANGUAGE" => head.language = text,
            "YEAR" => head.year = value.get(..4).and_then(|y| y.parse().ok()),
            "AUDIO" => head.audio = text,
            "EDITION" => head.edition = text,
            "CREATOR" => head.creator = text,
            "MP3" => mp3 = text,
            _ => {}
        }
    }
    head.audio = head.audio.or(mp3);
    bpm.then_some(head)
}

/// The UltraStar file for `audio` and its text, if there is one. Reads the folder (at most
/// 32 `.txt` files of at most 512 KiB), so callers in async code run it on a blocking thread.
pub fn find_file(audio: &Path) -> Option<(PathBuf, String)> {
    let own = audio.with_extension("txt");
    if let Some(text) = read(&own)
        && header(&text).is_some()
    {
        return Some((own, text));
    }
    let name = audio.file_name()?.to_str()?;
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(audio.parent()?)
        .ok()?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| *p != own && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")))
        .take(MAX_CANDIDATES)
        .collect();
    candidates.sort();
    let files: Vec<(PathBuf, String, String)> = candidates
        .into_iter()
        .filter_map(|path| {
            let text = read(&path)?;
            let named = header(&text)?.audio?;
            Some((path, text, named))
        })
        .collect();
    // The file it names; else one naming the same song in another format (packs often hold
    // `audio.mp3` and `audio.ogg` with one `.txt` for both).
    let stem = |n: &str| Path::new(n).file_stem().map(|s| s.to_ascii_lowercase());
    let index = files
        .iter()
        .position(|(_, _, named)| named.eq_ignore_ascii_case(name))
        .or_else(|| files.iter().position(|(_, _, named)| stem(named) == stem(name)))?;
    files.into_iter().nth(index).map(|(path, text, _)| (path, text))
}

/// The header of `audio`'s UltraStar file, if it has one.
pub fn header_for(audio: &Path) -> Option<UltraStarHeader> {
    find_file(audio).and_then(|(_, text)| header(&text))
}

fn read(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    std::fs::read(path).ok().map(|bytes| decode(&bytes))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const SONG: &str = "#TITLE:Made Up\n#ARTIST:Nobody\n#YEAR:2019-05\n#GENRE:Pop\n#MP3:audio.mp3\n#BPM:240,5\n#GAP:1000\n: 0 4 60 La\nE\n";

    #[test]
    fn reads_the_header_and_stops_at_the_notes() {
        let head = header(SONG).unwrap();
        assert_eq!(head.title.as_deref(), Some("Made Up"));
        assert_eq!(head.artist.as_deref(), Some("Nobody"));
        assert_eq!(head.year, Some(2019));
        assert_eq!(head.genre.as_deref(), Some("Pop"));
        assert_eq!(head.audio.as_deref(), Some("audio.mp3"));
        assert!(header("#TITLE:No tempo\n: 0 4 60 La\n").is_none());
        assert!(header("Just some notes about a song").is_none());
        // #AUDIO (newer files) wins over #MP3.
        let both = header("#MP3:old.mp3\n#AUDIO:new.ogg\n#BPM:300\n").unwrap();
        assert_eq!(both.audio.as_deref(), Some("new.ogg"));
    }

    #[test]
    fn finds_the_file_by_name_or_by_the_audio_it_names() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Nobody - Made Up");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("license.txt"), "Licensed under CC BY").unwrap();
        std::fs::write(folder.join("song.txt"), SONG).unwrap();
        std::fs::write(
            folder.join("instrumental.txt"),
            SONG.replace("audio.mp3", "instrumental.ogg").replace("Made Up", "Made Up (Kar)"),
        )
        .unwrap();
        let audio = header_for(&folder.join("audio.mp3")).unwrap();
        assert_eq!(audio.title.as_deref(), Some("Made Up"));
        let instrumental = header_for(&folder.join("instrumental.ogg")).unwrap();
        assert_eq!(instrumental.title.as_deref(), Some("Made Up (Kar)"));
        assert!(header_for(&folder.join("other.mp3")).is_none());
        // The same song in another format shares the file.
        let ogg = header_for(&folder.join("audio.ogg")).unwrap();
        assert_eq!(ogg.title.as_deref(), Some("Made Up"));
        // Same name next to the track, in Windows-1252.
        std::fs::write(dir.path().join("Låt.txt"), b"#TITLE:L\xe5t\n#BPM:200\n").unwrap();
        let own = header_for(&dir.path().join("Låt.flac")).unwrap();
        assert_eq!(own.title.as_deref(), Some("Låt"));
    }
}
