//! Recognising a Spotify song among MBL's own: by title, artist and length, on this server.
//! Nothing is looked up elsewhere.

use std::collections::{BTreeSet, HashMap};

/// Lengths closer than this are the same recording.
const SAME_LENGTH_MS: i64 = 7_000;
/// On an album by "Various Artists" the singer is unknown, so the length must agree.
const SURE_LENGTH_MS: i64 = 3_000;

/// Words that make it another recording.
pub(crate) const VARIANTS: &[&str] = &[
    "live",
    "remix",
    "acoustic",
    "instrumental",
    "karaoke",
    "demo",
    "unplugged",
    "cover",
    "acapella",
    "reprise",
    "sped",
    "slowed",
];
/// Words of an addition that names the same recording ("2011 Remaster", "Radio Edit").
const EDITS: &[&str] = &[
    "remaster",
    "remastered",
    "mono",
    "stereo",
    "version",
    "edit",
    "single",
    "album",
    "radio",
    "original",
    "deluxe",
    "bonus",
    "explicit",
    "official",
    "video",
    "audio",
    "lyrics",
];

/// Lower case without the accents of Latin letters, so "Beyoncé" is "beyonce".
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => out.push('a'),
            'ç' | 'ć' | 'č' => out.push('c'),
            'ď' | 'đ' | 'ð' => out.push('d'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => out.push('e'),
            'ğ' => out.push('g'),
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ı' => out.push('i'),
            'ł' => out.push('l'),
            'ñ' | 'ń' | 'ň' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => out.push('o'),
            'ř' => out.push('r'),
            'ś' | 'š' | 'ş' | 'ș' => out.push('s'),
            'ť' | 'ţ' | 'ț' => out.push('t'),
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            'ß' => out.push_str("ss"),
            '&' => out.push_str(" and "),
            // Combining accents (a letter and its accent as two characters).
            '\u{300}'..='\u{36f}' => {}
            _ => out.push(c),
        }
    }
    out
}

pub(crate) fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// What an addition to a title says about the recording.
enum Addition {
    /// Nothing: a guest, a remaster, a radio edit.
    Same,
    /// Another recording: live, a remix.
    Variant(Vec<String>),
    /// Part of the title.
    Title,
}

fn addition(text: &str) -> Addition {
    let words: Vec<&str> =
        text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let Some(first) = words.first() else { return Addition::Same };
    if ["feat", "ft", "featuring", "with"].contains(first) {
        return Addition::Same;
    }
    let mut variants: Vec<String> =
        words.iter().filter(|w| VARIANTS.contains(w)).map(|w| (*w).to_owned()).collect();
    let edit = words.iter().any(|w| EDITS.contains(w));
    if words.contains(&"mix") && !edit {
        variants.push("remix".into());
    }
    if !variants.is_empty() {
        Addition::Variant(variants)
    } else if edit {
        Addition::Same
    } else {
        Addition::Title
    }
}

/// A title for comparing: its letters without additions, and what kind of recording it is.
pub(crate) fn title_key(title: &str) -> (String, BTreeSet<String>) {
    let folded = fold(title);
    let mut variants = BTreeSet::new();
    let mut keep = |text: &str| match addition(text) {
        Addition::Same => false,
        Addition::Variant(words) => {
            variants.extend(words);
            false
        }
        Addition::Title => true,
    };
    let mut plain = String::new();
    let mut rest = folded.as_str();
    while let Some(start) = rest.find(['(', '[']) {
        let close = if rest.as_bytes()[start] == b'(' { ')' } else { ']' };
        let Some(len) = rest[start..].find(close) else { break };
        plain.push_str(&rest[..start]);
        let inner = &rest[start + 1..start + len];
        if keep(inner) {
            plain.push_str(inner);
        }
        rest = &rest[start + len + 1..];
    }
    plain.push_str(rest);
    let mut parts = plain.split(" - ");
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        if keep(part) {
            text.push_str(part);
        }
    }
    for guest in [" feat. ", " feat ", " ft. ", " ft ", " featuring "] {
        if let Some(at) = text.find(guest) {
            text.truncate(at);
        }
    }
    let key = letters(&text);
    if key.is_empty() { (letters(&folded), BTreeSet::new()) } else { (key, variants) }
}

fn artist_key(name: &str) -> String {
    let folded = fold(name);
    letters(folded.trim().strip_prefix("the ").unwrap_or(&folded))
}

/// The names in "A & B feat. C", the whole name first.
pub(crate) fn artist_names(name: &str) -> Vec<String> {
    let folded = fold(name);
    let mut names = vec![artist_key(name)];
    let mut parts = vec![folded];
    for split in [
        ",",
        ";",
        "/",
        " and ",
        " feat. ",
        " feat ",
        " ft. ",
        " featuring ",
        " with ",
        " x ",
        " + ",
        " vs. ",
        " vs ",
    ] {
        parts = parts.iter().flat_map(|p| p.split(split)).map(str::to_owned).collect();
    }
    if parts.len() > 1 {
        names.extend(parts.iter().map(|p| artist_key(p)));
    }
    names.retain(|n| !n.is_empty());
    names
}

pub(crate) fn is_various(names: &[String]) -> bool {
    names.first().is_some_and(|n| n == "variousartists" || n == "various" || n == "va")
}

/// The song to look for.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wanted<'a> {
    pub title: &'a str,
    pub artists: &'a [String],
    pub duration_ms: Option<i64>,
}

struct Entry<T> {
    variants: BTreeSet<String>,
    artists: Vec<String>,
    duration_ms: Option<i64>,
    /// Lower is better among equally good matches.
    rank: u8,
    value: T,
}

/// MBL's songs by title.
pub(super) struct Shelf<T> {
    by_title: HashMap<String, Vec<Entry<T>>>,
}

impl<T> Default for Shelf<T> {
    fn default() -> Self {
        Self { by_title: HashMap::new() }
    }
}

impl<T> Shelf<T> {
    pub(super) fn add(
        &mut self,
        title: &str,
        artist: Option<&str>,
        duration_ms: Option<i64>,
        rank: u8,
        value: T,
    ) {
        let (key, variants) = title_key(title);
        let artists = artist.map(artist_names).unwrap_or_default();
        self.by_title.entry(key).or_default().push(Entry {
            variants,
            artists,
            duration_ms,
            rank,
            value,
        });
    }

    /// The best match, and whether it is the same recording as far as can be told.
    pub(super) fn find(&self, wanted: Wanted<'_>) -> Option<(&T, bool)> {
        let (key, variants) = title_key(wanted.title);
        let mut names: Vec<String> = wanted.artists.iter().map(|a| artist_key(a)).collect();
        names.push(names.concat());
        names.retain(|n| !n.is_empty());
        let apart = |e: &Entry<T>| {
            Some((e.duration_ms.filter(|d| *d > 0)? - wanted.duration_ms.filter(|d| *d > 0)?).abs())
        };
        self.by_title
            .get(&key)?
            .iter()
            .filter(|e| {
                if is_various(&e.artists) {
                    apart(e).is_some_and(|ms| ms <= SURE_LENGTH_MS)
                } else {
                    e.artists.iter().any(|a| names.contains(a))
                }
            })
            .map(|e| {
                let same = e.variants == variants && apart(e).is_none_or(|ms| ms <= SAME_LENGTH_MS);
                (e, same)
            })
            .min_by_key(|(e, same)| {
                (!same, e.variants != variants, e.rank, apart(e).unwrap_or(SAME_LENGTH_MS))
            })
            .map(|(e, same)| (&e.value, same))
    }
}

/// Whether two songs, each `(artist, title)`, are the same one in the same kind of recording.
pub(crate) fn same_song(a: (&str, &str), b: (&str, &str)) -> bool {
    let names = artist_names(b.0);
    title_key(a.1) == title_key(b.1) && artist_names(a.0).iter().any(|n| names.contains(n))
}

/// The artist and title to search another site for: without guests, and the title without
/// additions such as "(2011 Remaster)".
pub(crate) fn search_words(artist: &str, title: &str) -> (String, String) {
    let mut plain = String::new();
    let mut rest = title;
    while let Some(start) = rest.find(['(', '[']) {
        let close = if rest.as_bytes()[start] == b'(' { ')' } else { ']' };
        let Some(len) = rest[start..].find(close) else { break };
        plain.push_str(&rest[..start]);
        rest = &rest[start + len + 1..];
    }
    plain.push_str(rest);
    if plain.trim().is_empty() {
        plain = title.to_owned();
    }
    if let Some((head, tail)) = plain.rsplit_once(" - ")
        && !matches!(addition(&fold(tail)), Addition::Title)
    {
        plain = head.to_owned();
    }
    let tidy = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    (tidy(without_guests(artist)), tidy(without_guests(&plain)))
}

/// The part before "feat. Someone".
fn without_guests(text: &str) -> &str {
    let at = text.match_indices(' ').map(|(at, _)| at).find(|at| {
        let word = text[at + 1..].split(' ').next().unwrap_or_default().to_lowercase();
        ["feat", "feat.", "ft", "ft.", "featuring"].contains(&word.as_str())
    });
    at.map_or(text, |at| &text[..at])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(shelf: &Shelf<i32>, title: &str, artists: &[&str], secs: i64) -> Option<(i32, bool)> {
        let artists: Vec<String> = artists.iter().map(|a| (*a).to_owned()).collect();
        shelf
            .find(Wanted { title, artists: &artists, duration_ms: Some(secs * 1000) })
            .map(|(v, same)| (*v, same))
    }

    #[test]
    fn additions_accents_and_guests_do_not_hide_a_song() {
        let mut shelf = Shelf::default();
        shelf.add("Blue Door", Some("Béla Nobody"), Some(200_000), 0, 1);
        shelf.add("Rain & Sun (feat. Someone)", Some("The Nobodies"), Some(180_000), 0, 2);
        assert_eq!(
            find(&shelf, "Blue Door - 2011 Remaster", &["Bela Nobody"], 202),
            Some((1, true))
        );
        assert_eq!(find(&shelf, "Rain and Sun", &["Nobodies", "Someone"], 181), Some((2, true)));
        assert_eq!(find(&shelf, "Blue Door", &["Somebody Else"], 200), None);
        assert_eq!(find(&shelf, "Blue", &["Bela Nobody"], 200), None);
    }

    #[test]
    fn a_live_recording_is_another_version_and_the_studio_one_wins() {
        let mut shelf = Shelf::default();
        shelf.add("Blue Door (Live in Lund)", Some("Nobody"), Some(200_000), 0, 1);
        assert_eq!(find(&shelf, "Blue Door", &["Nobody"], 200), Some((1, false)));
        shelf.add("Blue Door", Some("Nobody"), Some(260_000), 0, 2);
        assert_eq!(find(&shelf, "Blue Door", &["Nobody"], 200), Some((2, false)));
        shelf.add("Blue Door", Some("Nobody"), Some(203_000), 0, 3);
        assert_eq!(find(&shelf, "Blue Door", &["Nobody"], 200), Some((3, true)));
        assert_eq!(find(&shelf, "Blue Door - Live", &["Nobody"], 201), Some((1, true)));
    }

    #[test]
    fn collections_need_the_same_length_and_bands_with_and_are_found() {
        let mut shelf = Shelf::default();
        shelf.add("Blue Door", Some("Various Artists"), Some(200_000), 0, 1);
        assert_eq!(find(&shelf, "Blue Door", &["Nobody"], 201), Some((1, true)));
        assert_eq!(find(&shelf, "Blue Door", &["Nobody"], 215), None);
        shelf.add("Two", Some("Salt & Sand"), None, 0, 2);
        assert_eq!(find(&shelf, "Two", &["Salt & Sand"], 100), Some((2, true)));
        assert_eq!(find(&shelf, "Two", &["Sand"], 100), Some((2, true)));
    }

    #[test]
    fn songs_from_two_lists_are_the_same_or_not() {
        let same = |a, b| same_song(a, b);
        assert!(same(("Béla Nobody", "Blue Door"), ("Bela Nobody", "Blue Door (2011 Remaster)")));
        assert!(same(("Nobody feat. Someone", "Blue Door"), ("Nobody", "Blue Door")));
        assert!(!same(("Nobody", "Blue Door (Live)"), ("Nobody", "Blue Door")));
        assert!(!same(("Nobody", "Blue Door"), ("Various Artists", "Blue Door")));
        assert!(!same(("Nobody", "Blue Doors"), ("Nobody", "Blue Door")));
        assert!(!same(("", "Blue Door"), ("", "Blue Door")));
    }

    #[test]
    fn a_search_leaves_out_guests_and_additions() {
        let words = |a, t| search_words(a, t);
        assert_eq!(
            words("Béla Ft. Someone", "Blue  Door (feat. X) - 2011 Remaster"),
            ("Béla".into(), "Blue Door".into())
        );
        assert_eq!(words("Nobody", "Blue - Door"), ("Nobody".into(), "Blue - Door".into()));
        assert_eq!(words("Nobody", "(Untitled)"), ("Nobody".into(), "(Untitled)".into()));
        assert_eq!(words("Nobody", "Å Ft Ö"), ("Nobody".into(), "Å".into()));
    }

    #[test]
    fn a_title_that_is_only_an_addition_keeps_its_letters() {
        assert_eq!(title_key("(Live)").0, "live");
        assert_eq!(title_key("Live").0, "live");
        assert_eq!(title_key("Stay (Awake)").0, "stayawake");
        assert_eq!(title_key("春よ来い").0, "春よ来い");
        assert!(title_key("Blue Door (Club Mix)").1.contains("remix"));
        assert!(title_key("Blue Door - Original Mix").1.is_empty());
    }
}
