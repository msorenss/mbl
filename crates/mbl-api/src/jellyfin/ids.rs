//! Jellyfin ids are GUIDs; MBL's are integers. An MBL id is packed into a GUID as
//! `6d626c` ("mbl") + a kind byte + four zero bytes + the id as 8 big-endian bytes, written
//! as 32 lower-case hex digits (Jellyfin's `N` format). Dashed and upper-case input is
//! accepted.

use mbl_core::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdKind {
    Item = 1,
    Library = 2,
    User = 3,
    Person = 4,
    Genre = 5,
    /// A media file (Jellyfin's media source).
    Part = 6,
    /// An MBL collection (Jellyfin's `BoxSet`).
    Collection = 7,
    Playlist = 8,
    /// A virtual view: 1 = collections, 2 = playlists.
    View = 9,
}

const MARK: [u8; 3] = *b"mbl";

pub fn encode(kind: IdKind, id: i64) -> String {
    let mut bytes = [0u8; 16];
    bytes[..3].copy_from_slice(&MARK);
    bytes[3] = kind as u8;
    bytes[8..].copy_from_slice(&id.to_be_bytes());
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The kind and id packed in a GUID, or `None` when it is not one of MBL's.
pub fn decode(guid: &str) -> Option<(IdKind, i64)> {
    let hex: String = guid.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    if bytes[..3] != MARK || bytes[4..8] != [0, 0, 0, 0] {
        return None;
    }
    let kind = match bytes[3] {
        1 => IdKind::Item,
        2 => IdKind::Library,
        3 => IdKind::User,
        4 => IdKind::Person,
        5 => IdKind::Genre,
        6 => IdKind::Part,
        7 => IdKind::Collection,
        8 => IdKind::Playlist,
        9 => IdKind::View,
        _ => return None,
    };
    let id = i64::from_be_bytes(bytes[8..].try_into().ok()?);
    (id > 0).then_some((kind, id))
}

/// An id that must be of `kind`; anything else is "not found".
pub fn expect(guid: &str, kind: IdKind) -> Result<i64> {
    match decode(guid) {
        Some((k, id)) if k == kind => Ok(id),
        _ => Err(Error::NotFound),
    }
}

/// Jellyfin's ticks are 100 ns.
pub fn ticks(ms: i64) -> i64 {
    ms.saturating_mul(10_000)
}

pub fn ms(ticks: i64) -> i64 {
    ticks / 10_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_foreign_guids_are_refused() {
        let guid = encode(IdKind::Item, 4242);
        assert_eq!(guid.len(), 32);
        assert!(guid.starts_with("6d626c01"));
        assert_eq!(decode(&guid), Some((IdKind::Item, 4242)));
        let dashed = format!(
            "{}-{}-{}-{}-{}",
            &guid[..8],
            &guid[8..12],
            &guid[12..16],
            &guid[16..20],
            &guid[20..]
        )
        .to_uppercase();
        assert_eq!(decode(&dashed), Some((IdKind::Item, 4242)));
        assert_eq!(expect(&guid, IdKind::Library).ok(), None);
        assert_eq!(decode("0123456789abcdef0123456789abcdef"), None);
        assert_eq!(decode("6d626c01000000000000000000000000"), None);
        assert_eq!(decode("nonsense"), None);
        assert_eq!(ticks(1_500), 15_000_000);
        assert_eq!(ms(15_000_000), 1_500);
    }
}
