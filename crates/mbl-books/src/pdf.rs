//! PDF: the page count (the largest `/Count` of a `/Pages` node) and `/Title`/`/Author` from
//! the document information. Object streams (PDF 1.5+) are inflated to find them, with a cap.

use std::io::Read;
use std::path::Path;

use crate::{BookError, BookInfo, Result};

/// Files larger than this are only checked for the header.
const MAX_PDF: u64 = 512 * 1024 * 1024;
/// At most this much inflated stream data is searched.
const MAX_INFLATED: usize = 64 * 1024 * 1024;
/// How far before and after `/Type /Pages` its dictionary is looked for.
const DICT_WINDOW: usize = 4096;

pub(crate) fn inspect(path: &Path) -> Result<BookInfo> {
    let size = std::fs::metadata(path)?.len();
    let mut file = std::fs::File::open(path)?;
    let mut head = [0u8; 5];
    file.read_exact(&mut head).map_err(|_| BookError::Unreadable("empty file".into()))?;
    if &head != b"%PDF-" {
        return Err(BookError::Unreadable("not a PDF".into()));
    }
    if size > MAX_PDF {
        return Ok(BookInfo::default());
    }
    let mut bytes = head.to_vec();
    file.read_to_end(&mut bytes)?;
    let mut info = BookInfo { pages: page_count(&bytes), ..BookInfo::default() };
    let mut inflated = Vec::new();
    if info.pages.is_none() || find(&bytes, b"/Title").is_none() {
        inflated = inflate_streams(&bytes);
        if info.pages.is_none() {
            info.pages = page_count(&inflated);
        }
    }
    for source in [&bytes, &inflated] {
        if info.title.is_none() {
            info.title = string_after(source, b"/Title");
        }
        if info.authors.is_empty()
            && let Some(author) = string_after(source, b"/Author")
        {
            info.authors.push(author);
        }
    }
    Ok(info)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The largest `/Count n` that follows a `/Type /Pages` in the same dictionary.
///
/// Each dictionary is looked for within [`DICT_WINDOW`] and never in bytes an earlier one
/// already covered, and the search goes on after it: the file is read in linear time, also
/// when it is full of `/Type /Pages` without `>>`.
fn page_count(bytes: &[u8]) -> Option<u32> {
    let mut best: Option<u32> = None;
    let mut at = 0;
    let mut covered = 0;
    while let Some(pos) = find(&bytes[at..], b"/Pages") {
        let start = at + pos;
        at = start + 6;
        // `/Type /Pages` or `/Type/Pages`, not the `/Pages 3 0 R` reference in the catalog.
        let before = &bytes[start.saturating_sub(12)..start];
        if !before.windows(5).any(|w| w == b"/Type") {
            continue;
        }
        let from = start.saturating_sub(DICT_WINDOW).max(covered);
        let dict_start =
            bytes[from..start].iter().rposition(|b| *b == b'<').map_or(from, |p| from + p);
        let to = (start + DICT_WINDOW).min(bytes.len());
        let dict_end = find(&bytes[start..to], b">>").map_or(to, |e| start + e);
        let dict = &bytes[dict_start..dict_end];
        covered = dict_end;
        at = at.max(dict_end);
        if let Some(c) = find(dict, b"/Count") {
            let digits: String = dict[c + 6..]
                .iter()
                .skip_while(|b| b.is_ascii_whitespace())
                .take_while(|b| b.is_ascii_digit())
                .map(|b| *b as char)
                .collect();
            if let Ok(n) = digits.parse::<u32>() {
                best = Some(best.map_or(n, |b| b.max(n)));
            }
        }
    }
    best.filter(|n| *n > 0)
}

/// Inflates every `/FlateDecode` stream (up to the cap) and joins them.
fn inflate_streams(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while out.len() < MAX_INFLATED {
        let Some(pos) = find(&bytes[at..], b"stream") else { break };
        let start = at + pos;
        at = start + 6;
        if bytes[..start].ends_with(b"end") {
            continue;
        }
        let header = &bytes[start.saturating_sub(300)..start];
        if find(header, b"FlateDecode").is_none() {
            continue;
        }
        let mut data_start = start + 6;
        if bytes.get(data_start) == Some(&b'\r') {
            data_start += 1;
        }
        if bytes.get(data_start) == Some(&b'\n') {
            data_start += 1;
        }
        let Some(end) = find(&bytes[data_start..], b"endstream") else { break };
        let data = &bytes[data_start..data_start + end];
        let mut decoder = flate2::read::ZlibDecoder::new(data);
        let room = (MAX_INFLATED - out.len()) as u64;
        let mut chunk = Vec::new();
        let _ = decoder.by_ref().take(room).read_to_end(&mut chunk);
        out.extend_from_slice(&chunk);
        out.push(b'\n');
        at = data_start + end;
    }
    out
}

/// The PDF string after `key`: `(literal)` or `<hex>`, UTF-16 when it starts with a BOM.
fn string_after(bytes: &[u8], key: &[u8]) -> Option<String> {
    let pos = find(bytes, key)?;
    let rest = &bytes[pos + key.len()..];
    let rest = &rest[rest.iter().position(|b| !b.is_ascii_whitespace())?..];
    let raw: Vec<u8> = match rest.first()? {
        b'(' => {
            let mut out = Vec::new();
            let mut depth = 0;
            let mut i = 1;
            while i < rest.len() && out.len() < 2000 {
                match rest[i] {
                    b'\\' if i + 1 < rest.len() => {
                        i += 1;
                        out.push(match rest[i] {
                            b'n' => b'\n',
                            b'r' => b'\r',
                            b't' => b'\t',
                            c => c,
                        });
                    }
                    b'(' => {
                        depth += 1;
                        out.push(b'(');
                    }
                    b')' if depth == 0 => break,
                    b')' => {
                        depth -= 1;
                        out.push(b')');
                    }
                    c => out.push(c),
                }
                i += 1;
            }
            out
        }
        b'<' => {
            let end = rest.iter().position(|b| *b == b'>')?;
            let mut hex: Vec<u8> =
                rest[1..end].iter().copied().filter(u8::is_ascii_hexdigit).collect();
            // An odd last digit counts as followed by 0 (PDF 32000, 7.3.4.3).
            if hex.len() % 2 == 1 {
                hex.push(b'0');
            }
            hex.chunks(2)
                .filter_map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok())
                .collect()
        }
        _ => return None,
    };
    let text = if raw.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> =
            raw[2..].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
        String::from_utf16_lossy(&units)
    } else {
        raw.iter().map(|b| *b as char).collect()
    };
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn pages_title_and_author() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("a.pdf");
        std::fs::write(
            &plain,
            b"%PDF-1.4\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n2 0 obj << /Type /Pages /Kids [3 0 R] /Count 12 >> endobj\n4 0 obj << /Title (Dune \\(1965\\)) /Author <FEFF004600720061006E006B> >> endobj\n",
        )
        .unwrap();
        let info = inspect(&plain).unwrap();
        assert_eq!(info.pages, Some(12));
        assert_eq!(info.title.as_deref(), Some("Dune (1965)"));
        assert_eq!(info.authors, ["Frank"]);

        // The page tree inside a compressed object stream.
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(b"<< /Type/Pages /Count 7 /Kids [] >>").unwrap();
        let data = z.finish().unwrap();
        let mut pdf =
            b"%PDF-1.7\n5 0 obj << /Type /ObjStm /Filter /FlateDecode >>\nstream\n".to_vec();
        pdf.extend_from_slice(&data);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
        let packed = dir.path().join("b.pdf");
        std::fs::write(&packed, pdf).unwrap();
        assert_eq!(inspect(&packed).unwrap().pages, Some(7));

        std::fs::write(dir.path().join("c.pdf"), b"hello").unwrap();
        assert!(inspect(&dir.path().join("c.pdf")).is_err());
    }
}
