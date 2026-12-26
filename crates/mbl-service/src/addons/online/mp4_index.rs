//! MP4 files with their index (`moov`) after the picture and sound, as many cameras and tools
//! write them. The first megabytes alone say nothing then, so the index is fetched as well.
use super::http::{Fetched, OnlineHttp};

/// Room for the index of a film of several hours.
const MAX_INDEX: usize = 16 * 1024 * 1024;

/// A box's kind, the length of its header and its whole length (0: to the end of the file).
fn box_at(bytes: &[u8]) -> Option<(&[u8], usize, u64)> {
    let size = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
    let kind = bytes.get(4..8)?;
    let (header, size) = match size {
        1 => (16, u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?)),
        size => (8, u64::from(size)),
    };
    (size == 0 || size >= header as u64).then_some((kind, header, size))
}

/// Where the media data starts in `head` and where it ends in the file, when it runs past `head`
/// and no index came before it.
fn data_before_index(head: &[u8]) -> Option<(usize, u64)> {
    let mut at = 0;
    let mut first = true;
    loop {
        let (kind, _, size) = box_at(head.get(at..)?)?;
        if (first && kind != b"ftyp") || kind == b"moov" || size == 0 {
            return None;
        }
        first = false;
        let end = (at as u64).checked_add(size)?;
        if end > head.len() as u64 {
            return (kind == b"mdat").then_some((at, end));
        }
        at = usize::try_from(end).ok()?;
    }
}

/// The whole `moov` box in what follows the media data.
fn index_in(tail: &[u8]) -> Option<&[u8]> {
    let mut at = 0;
    loop {
        let rest = tail.get(at..)?;
        let (kind, _, size) = box_at(rest)?;
        let size = if size == 0 { rest.len() } else { usize::try_from(size).ok()? };
        if kind == b"moov" {
            return rest.get(..size);
        }
        at = at.checked_add(size)?;
    }
}

/// `head` with its media data ended where `head` ends, followed by the index. The index counts
/// from the start of the file, so it still fits what is in `head`.
fn join(head: &[u8], data: usize, index: &[u8]) -> Option<Vec<u8>> {
    let (_, header, _) = box_at(head.get(data..)?)?;
    let size = head.len() - data;
    let mut file = Vec::with_capacity(head.len() + index.len());
    file.extend_from_slice(head);
    if header == 16 {
        file.get_mut(data + 8..data + 16)?.copy_from_slice(&(size as u64).to_be_bytes());
    } else {
        file.get_mut(data..data + 4)?.copy_from_slice(&u32::try_from(size).ok()?.to_be_bytes());
    }
    file.extend_from_slice(index);
    Some(file)
}

/// A sample that can be checked, for a file whose index comes last. `None` for every other file,
/// and when the server does not give parts of files.
pub(super) async fn sample(http: &dyn OnlineHttp, response: &Fetched) -> Option<Vec<u8>> {
    let (data, end) = data_before_index(&response.body)?;
    let last = end.checked_add(MAX_INDEX as u64 - 1)?;
    let range = [("Range", format!("bytes={end}-{last}"))];
    let tail = http.fetch_with(response.url.clone(), MAX_INDEX, &range).await.ok()?;
    if tail.status != 206 {
        return None;
    }
    join(&response.body, data, index_in(&tail.body)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut all = u32::try_from(body.len() + 8).unwrap_or_default().to_be_bytes().to_vec();
        all.extend_from_slice(kind);
        all.extend_from_slice(body);
        all
    }

    #[test]
    fn finds_the_index_after_the_media_data_and_leaves_other_files_alone() {
        let start = boxed(b"ftyp", b"isom");
        let index = boxed(b"moov", b"index");
        let file = [start.clone(), boxed(b"mdat", &[7; 100])].concat();
        let head = &file[..60];
        assert_eq!(data_before_index(head), Some((12, 120)));
        let tail = [boxed(b"free", b"xx"), index.clone()].concat();
        assert_eq!(index_in(&tail), Some(&index[..]));
        let joined = join(head, 12, &index).unwrap_or_default();
        assert_eq!(box_at(&joined[12..]).map(|b| b.2), Some(48));
        assert_eq!(joined[60..], index[..]);

        // The long form of the size, used for files over 4 GB.
        let mut long = [start.clone(), 1u32.to_be_bytes().to_vec(), b"mdat".to_vec()].concat();
        long.extend_from_slice(&5_000_000_000u64.to_be_bytes());
        long.extend_from_slice(&[7; 40]);
        assert_eq!(data_before_index(&long), Some((12, 5_000_000_012)));
        let joined = join(&long, 12, &index).unwrap_or_default();
        assert_eq!(box_at(&joined[12..]).map(|b| b.2), Some(56));

        // The index first, no MP4 at all, a cut index, and sizes that cannot be.
        let first = [start.clone(), index.clone(), boxed(b"mdat", &[7; 100])].concat();
        assert_eq!(data_before_index(&first[..60]), None);
        assert_eq!(data_before_index(b"<html><body>Not a film</body></html>"), None);
        assert_eq!(data_before_index(&file), None);
        assert_eq!(index_in(&index[..10]), None);
        assert_eq!(index_in(&[0, 0, 0, 3, b'f', b'r', b'e', b'e', 0]), None);
    }
}
