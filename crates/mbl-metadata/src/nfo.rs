//! Kodi-style `.nfo` files and local artwork next to media files.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::{Credit, MetadataBundle};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Nfo {
    title: Option<String>,
    originaltitle: Option<String>,
    plot: Option<String>,
    outline: Option<String>,
    tagline: Option<String>,
    year: Option<String>,
    premiered: Option<String>,
    aired: Option<String>,
    rating: Option<String>,
    ratings: Ratings,
    mpaa: Option<String>,
    certification: Option<String>,
    studio: Vec<String>,
    genre: Vec<String>,
    tag: Vec<String>,
    country: Vec<String>,
    set: Option<Set>,
    trailer: Option<String>,
    thumb: Vec<Thumb>,
    fanart: Fanart,
    lockdata: Option<String>,
    season: Option<String>,
    episode: Option<String>,
    tmdbid: Option<String>,
    imdbid: Option<String>,
    imdb_id: Option<String>,
    tvdbid: Option<String>,
    id: Option<String>,
    uniqueid: Vec<UniqueId>,
    actor: Vec<Actor>,
    director: Vec<String>,
    credits: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct UniqueId {
    #[serde(rename = "@type")]
    kind: Option<String>,
    #[serde(rename = "$text")]
    value: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Actor {
    name: Option<String>,
    role: Option<String>,
    thumb: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Ratings {
    rating: Vec<NamedRating>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct NamedRating {
    #[serde(rename = "@name")]
    name: Option<String>,
    #[serde(rename = "@max")]
    max: Option<String>,
    value: Option<String>,
    votes: Option<String>,
}

/// Kodi's `<set><name>…</name><overview>…</overview></set>`, or the older `<set>Name</set>`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Set {
    name: Option<String>,
    overview: Option<String>,
    #[serde(rename = "$text")]
    text: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Thumb {
    #[serde(rename = "@aspect")]
    aspect: Option<String>,
    #[serde(rename = "$text")]
    url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Fanart {
    thumb: Vec<Thumb>,
}

fn clean(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn cleaned(values: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for v in values.into_iter().filter_map(|v| clean(Some(v))) {
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// An NFO age rating: Kodi writes `Rated R`, `US:R` or several countries as
/// `US:R / SE:15`. With several, `country` wins, then `US`, then the first one.
fn pick_certification(raw: &str, country: &str) -> Option<String> {
    let parts: Vec<&str> = raw.split(" / ").map(str::trim).filter(|p| !p.is_empty()).collect();
    let for_country = |c: &str| {
        parts.iter().find(|p| {
            p.split_once(':').is_some_and(|(code, _)| code.trim().eq_ignore_ascii_case(c))
        })
    };
    for_country(country)
        .or_else(|| for_country("US"))
        .or(parts.first())
        .and_then(|p| mbl_core::actor::clean_content_rating(p))
}

/// The source name MBL uses for an NFO `<ratings><rating name="…">`.
fn rating_source(name: &str) -> String {
    match name.to_ascii_lowercase().as_str() {
        "imdb" => "imdb".into(),
        "themoviedb" | "tmdb" => "tmdb".into(),
        "trakt" => "trakt".into(),
        "letterboxd" => "letterboxd".into(),
        "metacritic" => "metacritic".into(),
        "tomatometer" | "tomatometerallcritics" | "rottentomatoes" | "rotten tomatoes" => {
            "rt_critics".into()
        }
        "tomatometerallaudience" | "popcornmeter" => "rt_audience".into(),
        other => {
            let safe: String = other
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .take(32)
                .collect();
            format!("nfo:{}", if safe.is_empty() { "default" } else { &safe })
        }
    }
}

/// A trailer address MBL can open: an `http(s)` page, or Kodi's YouTube plugin form
/// (`plugin://plugin.video.youtube/?action=play_video&videoid=…`) as a YouTube link.
pub fn trailer_link(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.starts_with("plugin://") && raw.contains("youtube") {
        let id = raw
            .split(['?', '&'])
            .find_map(|p| p.strip_prefix("videoid=").or_else(|| p.strip_prefix("video_id=")))?;
        return (id.len() == 11
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .then(|| format!("https://www.youtube.com/watch?v={id}"));
    }
    let url = reqwest::Url::parse(raw).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

/// An NFO that is only a link (Kodi accepts a bare IMDb or TMDB address).
fn link_only(text: &str) -> Option<MetadataBundle> {
    let imdb = text.split(|c: char| !c.is_ascii_alphanumeric()).find(|w| {
        w.len() >= 9
            && w.len() <= 11
            && w.starts_with("tt")
            && w[2..].bytes().all(|b| b.is_ascii_digit())
    });
    let tmdb = text.split("themoviedb.org/").nth(1).and_then(|rest| {
        let digits: String =
            rest.split('/').nth(1)?.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    });
    (imdb.is_some() || tmdb.is_some()).then(|| MetadataBundle {
        imdb_id: imdb.map(str::to_owned),
        tmdb_id: tmdb,
        ..Default::default()
    })
}

/// Parse a movie/tvshow/season/episode NFO with US age ratings first. Returns `None` for an
/// NFO that is neither XML nor an IMDb/TMDB link.
pub fn parse_nfo(xml: &str) -> Option<MetadataBundle> {
    parse_nfo_for(xml, "US")
}

/// [`parse_nfo`] with the age rating for `certification_country` preferred.
pub fn parse_nfo_for(xml: &str, certification_country: &str) -> Option<MetadataBundle> {
    let text = xml.trim_start_matches('\u{feff}');
    match quick_xml::de::from_str::<Nfo>(text) {
        Ok(nfo) => Some(bundle(nfo, certification_country)),
        Err(_) if !text.trim_start().starts_with('<') => link_only(text),
        Err(_) => None,
    }
}

/// The `<episodedetails>` for one episode. A file with several episodes (one video holding
/// episodes 1 and 2) has one block per episode; the block whose `<season>`/`<episode>` match
/// is used, otherwise the first.
pub fn parse_episode_nfo(
    xml: &str,
    season: Option<i64>,
    episode: Option<i64>,
    certification_country: &str,
) -> Option<MetadataBundle> {
    let blocks: Vec<&str> = xml
        .match_indices("<episodedetails")
        .filter_map(|(start, _)| {
            let end = xml[start..].find("</episodedetails>")? + start + "</episodedetails>".len();
            Some(&xml[start..end])
        })
        .collect();
    if blocks.len() <= 1 {
        return parse_nfo_for(xml, certification_country);
    }
    let parsed: Vec<Nfo> = blocks.iter().filter_map(|b| quick_xml::de::from_str(b).ok()).collect();
    let number = |v: &Option<String>| v.as_deref().and_then(|n| n.trim().parse::<i64>().ok());
    let index = parsed
        .iter()
        .position(|n| {
            number(&n.episode) == episode && (season.is_none() || number(&n.season) == season)
        })
        .unwrap_or(0);
    parsed.into_iter().nth(index).map(|n| bundle(n, certification_country))
}

fn bundle(nfo: Nfo, certification_country: &str) -> MetadataBundle {
    let mut tmdb = clean(nfo.tmdbid).and_then(|v| v.parse().ok());
    let mut tvdb = clean(nfo.tvdbid).and_then(|v| v.parse().ok());
    let mut imdb = clean(nfo.imdbid).or(clean(nfo.imdb_id));
    let mut anilist: Option<i64> = None;
    for u in nfo.uniqueid {
        let value = clean(u.value);
        match u.kind.as_deref().map(str::to_ascii_lowercase).as_deref() {
            Some("tmdb") => tmdb = tmdb.or(value.and_then(|v| v.parse().ok())),
            Some("tvdb") => tvdb = tvdb.or(value.and_then(|v| v.parse().ok())),
            Some("imdb") => imdb = imdb.or(value),
            Some("anilist") => anilist = anilist.or(value.and_then(|v| v.parse().ok())),
            _ => {}
        }
    }
    let legacy_id = clean(nfo.id);
    if imdb.is_none() && legacy_id.as_deref().is_some_and(|v| v.starts_with("tt")) {
        imdb = legacy_id;
    }
    let release_date = clean(nfo.premiered).or(clean(nfo.aired));
    let content_rating = clean(nfo.mpaa)
        .into_iter()
        .chain(clean(nfo.certification))
        .find_map(|raw| pick_certification(&raw, certification_country));
    let year = clean(nfo.year)
        .and_then(|y| y.parse().ok())
        .or_else(|| release_date.as_deref().and_then(|d| d.get(..4)?.parse().ok()));

    let mut people: Vec<Credit> = nfo
        .actor
        .into_iter()
        .filter_map(|a| {
            Some(Credit {
                name: clean(a.name)?,
                tmdb_id: None,
                thumb_url: clean(a.thumb),
                role: "actor".into(),
                character: clean(a.role),
            })
        })
        .collect();
    for (names, role) in [(nfo.director, "director"), (nfo.credits, "writer")] {
        people.extend(names.into_iter().filter_map(|n| clean(Some(n))).map(|name| Credit {
            name,
            tmdb_id: None,
            thumb_url: None,
            role: role.into(),
            character: None,
        }));
    }

    let number = |raw: Option<String>| {
        clean(raw).and_then(|v| v.replace(',', ".").parse::<f64>().ok()).filter(|v| v.is_finite())
    };
    let mut ratings = Vec::new();
    for r in nfo.ratings.rating {
        let (Some(name), Some(value)) = (clean(r.name), number(r.value)) else { continue };
        let max = number(r.max).filter(|m| *m > 0.0).unwrap_or(10.0);
        if !(0.0..=max).contains(&value) {
            continue;
        }
        let source = rating_source(&name);
        if ratings.iter().any(|x: &crate::SourceRating| x.source == source) {
            continue;
        }
        let votes = clean(r.votes).and_then(|v| v.replace([',', '.', ' '], "").parse().ok());
        ratings.push(crate::SourceRating { source, value, max, votes, url: None });
    }
    // The single `<rating>` is the NFO's default rating (out of 10).
    let rating = number(nfo.rating)
        .filter(|r| (0.0..=10.0).contains(r))
        .or_else(|| ratings.first().map(|r| r.value * 10.0 / r.max));

    let https = |raw: Option<String>| clean(raw).filter(|u| u.starts_with("https://"));
    let (mut posters, mut logos, mut banners, mut landscapes) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for t in &nfo.thumb {
        let Some(url) = https(t.url.clone()) else { continue };
        match t.aspect.as_deref() {
            None | Some("poster") => posters.push(url),
            Some("clearlogo" | "logo") => logos.push(url),
            Some("banner") => banners.push(url),
            Some("landscape") => landscapes.push(url),
            _ => {}
        }
    }
    let backdrops: Vec<String> =
        nfo.fanart.thumb.into_iter().filter_map(|t| https(t.url)).collect();
    let collection = nfo.set.and_then(|s| {
        let name = clean(s.name).or(clean(s.text))?;
        Some(crate::CollectionRef { name, overview: clean(s.overview), tmdb_id: None })
    });
    let studios = cleaned(nfo.studio);
    let lock = clean(nfo.lockdata).is_some_and(|v| v.eq_ignore_ascii_case("true"));

    let mut out = MetadataBundle {
        title: clean(nfo.title),
        original_title: clean(nfo.originaltitle),
        summary: clean(nfo.plot).or(clean(nfo.outline)),
        tagline: clean(nfo.tagline),
        year,
        release_date,
        rating,
        content_rating,
        studio: studios.first().cloned(),
        studios,
        genres: cleaned(nfo.genre),
        tags: cleaned(nfo.tag),
        countries: cleaned(nfo.country),
        collection,
        trailer: clean(nfo.trailer).and_then(|t| trailer_link(&t)),
        ratings,
        people,
        posters,
        backdrops,
        logos,
        banners,
        landscapes,
        tmdb_id: tmdb,
        tvdb_id: tvdb,
        imdb_id: imdb,
        keywords: Vec::new(),
        status: None,
        original_language: None,
        lock: Vec::new(),
        anilist_id: anilist,
    };
    if lock {
        out.lock = out.set_fields();
    }
    out
}

/// The largest NFO MBL reads.
const MAX_NFO_BYTES: u64 = 1024 * 1024;

/// Reads an NFO file of at most 1 MiB.
pub(crate) fn read_nfo_text(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > MAX_NFO_BYTES {
        tracing::debug!(path = %path.display(), "ignoring an NFO larger than 1 MiB");
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// First existing NFO among the candidates.
pub(crate) fn read_first_nfo(candidates: &[PathBuf], country: &str) -> Option<MetadataBundle> {
    candidates.iter().filter(|p| p.is_file()).find_map(|p| {
        let text = read_nfo_text(p)?;
        let parsed = parse_nfo_for(&text, country);
        if parsed.is_none() {
            tracing::debug!(path = %p.display(), "ignoring unreadable NFO");
        }
        parsed
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalArtwork {
    pub posters: Vec<String>,
    pub backdrops: Vec<String>,
    /// Transparent title logos (`logo.png`, `clearlogo.png`).
    pub logos: Vec<String>,
    pub banners: Vec<String>,
    /// 16:9 images with the title (`landscape.jpg`, `thumb.jpg`).
    pub landscapes: Vec<String>,
}

impl LocalArtwork {
    pub fn is_empty(&self) -> bool {
        self.posters.is_empty()
            && self.backdrops.is_empty()
            && self.logos.is_empty()
            && self.banners.is_empty()
            && self.landscapes.is_empty()
    }
}

const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp"];

/// Existing images `dir/<name>.<ext>` as `file:` URLs, in the order of `names`. An image that
/// is a link pointing outside `dir` is skipped.
fn images_in(dir: &Path, names: &[String]) -> Vec<String> {
    let Ok(root) = dir.canonicalize() else { return Vec::new() };
    names
        .iter()
        .flat_map(|n| IMAGE_EXTS.iter().map(move |e| dir.join(format!("{n}.{e}"))))
        .filter(|p| p.is_file())
        .filter(|p| p.canonicalize().is_ok_and(|c| c.starts_with(&root)))
        .filter_map(|p| p.to_str().map(|s| format!("file:{s}")))
        .collect()
}

/// Local images as `file:` URLs: `poster.jpg`, `folder.jpg`, `<stem>-poster.jpg`, `fanart.jpg`,
/// `logo.png`, `banner.jpg`, `landscape.jpg`, ...
pub fn find_local_artwork(dir: &Path, stem: Option<&str>) -> LocalArtwork {
    let with_stem = |suffixes: &[&str], plain: &[&str]| -> Vec<String> {
        let mut names: Vec<String> = stem
            .into_iter()
            .flat_map(|s| suffixes.iter().map(move |x| format!("{s}-{x}")))
            .collect();
        names.extend(plain.iter().map(|p| (*p).to_owned()));
        names
    };
    LocalArtwork {
        posters: images_in(dir, &with_stem(&["poster"], &["poster", "folder", "cover"])),
        backdrops: images_in(dir, &with_stem(&["fanart"], &["fanart", "backdrop", "background"])),
        logos: images_in(dir, &with_stem(&["clearlogo", "logo"], &["clearlogo", "logo"])),
        banners: images_in(dir, &with_stem(&["banner"], &["banner"])),
        landscapes: images_in(dir, &with_stem(&["landscape"], &["landscape", "thumb"])),
    }
}

/// Whether a folder name is a season folder (`Season 1`, `Specials`, `S01`, `Staffel 2`, ...).
pub(crate) fn is_season_folder(name: &str) -> bool {
    let lower = name.to_lowercase();
    ["season", "specials", "staffel", "saison", "temporada", "säsong", "sæson", "sesong"]
        .iter()
        .any(|w| lower.starts_with(w))
        || (lower.len() <= 4
            && lower.starts_with('s')
            && lower.len() > 1
            && lower[1..].bytes().all(|b| b.is_ascii_digit()))
}

/// A season's posters: `seasonNN-poster.*` (`season-specials-poster.*` for season 0) in the show
/// folder, `poster.*`/`folder.*` in the season's own folder, then `season-all-poster.*`.
pub fn find_season_posters(show_dir: &Path, season_dir: Option<&Path>, number: i64) -> Vec<String> {
    let own = if number == 0 {
        vec!["season-specials-poster".to_string(), "season00-poster".into()]
    } else {
        vec![format!("season{number:02}-poster"), format!("season{number}-poster")]
    };
    let mut posters = images_in(show_dir, &own);
    if let Some(dir) = season_dir {
        posters.extend(images_in(dir, &["poster".into(), "folder".into(), "cover".into()]));
    }
    posters.extend(images_in(show_dir, &["season-all-poster".into()]));
    posters
}

/// An episode's still: `<stem>-thumb.*`, then an image with the video's own name.
pub fn find_episode_thumbs(file: &Path) -> Vec<String> {
    let (Some(dir), Some(stem)) = (file.parent(), file.file_stem().and_then(|s| s.to_str())) else {
        return Vec::new();
    };
    images_in(dir, &[format!("{stem}-thumb"), stem.to_string()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_movie_nfo() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<movie>
  <title>Heat</title>
  <originaltitle>Heat</originaltitle>
  <year>1995</year>
  <plot>A group of professional bank robbers...</plot>
  <tagline>A Los Angeles crime saga</tagline>
  <rating>8.3</rating>
  <genre>Crime</genre>
  <genre>Thriller</genre>
  <studio>Warner Bros.</studio>
  <uniqueid type="tmdb" default="true">949</uniqueid>
  <uniqueid type="imdb">tt0113277</uniqueid>
  <director>Michael Mann</director>
  <actor><name>Al Pacino</name><role>Vincent Hanna</role><thumb>http://x/al.jpg</thumb></actor>
  <actor><name>Robert De Niro</name><role>Neil McCauley</role></actor>
</movie>"#;
        let b = parse_nfo(xml).unwrap();
        assert_eq!(b.title.as_deref(), Some("Heat"));
        assert_eq!(b.year, Some(1995));
        assert_eq!(b.tmdb_id, Some(949));
        assert_eq!(b.imdb_id.as_deref(), Some("tt0113277"));
        assert_eq!(b.genres, ["Crime", "Thriller"]);
        assert_eq!(b.rating, Some(8.3));
        assert_eq!(b.studio.as_deref(), Some("Warner Bros."));
        assert_eq!(b.people.len(), 3);
        assert_eq!(b.people[0].character.as_deref(), Some("Vincent Hanna"));
        assert_eq!(b.people[2].role, "director");
    }

    #[test]
    fn parses_tvshow_and_legacy_ids() {
        let xml = "<tvshow><title>Breaking Bad</title><premiered>2008-01-20</premiered>\
                   <tvdbid>81189</tvdbid><id>tt0903747</id></tvshow>";
        let b = parse_nfo(xml).unwrap();
        assert_eq!(b.year, Some(2008));
        assert_eq!(b.tvdb_id, Some(81189));
        assert_eq!(b.imdb_id.as_deref(), Some("tt0903747"));
    }

    #[test]
    fn reads_nfo_age_ratings() {
        let one = parse_nfo("<movie><title>Heat</title><mpaa>Rated R</mpaa></movie>").unwrap();
        assert_eq!(one.content_rating.as_deref(), Some("R"));
        let many = "<movie><mpaa>SE:15 / US:R / DE:16</mpaa></movie>";
        assert_eq!(parse_nfo(many).unwrap().content_rating.as_deref(), Some("R"));
        assert_eq!(parse_nfo_for(many, "SE").unwrap().content_rating.as_deref(), Some("15"));
        assert_eq!(parse_nfo_for(many, "FR").unwrap().content_rating.as_deref(), Some("R"));
        let cert = "<tvshow><certification>TV-MA</certification></tvshow>";
        assert_eq!(parse_nfo(cert).unwrap().content_rating.as_deref(), Some("TV-MA"));
        let empty = "<movie><mpaa></mpaa></movie>";
        assert_eq!(parse_nfo(empty).unwrap().content_rating, None);
    }

    #[test]
    fn link_only_nfos_give_their_id() {
        let imdb = parse_nfo("https://www.imdb.com/title/tt0113277/\n").unwrap();
        assert_eq!(imdb.imdb_id.as_deref(), Some("tt0113277"));
        let tmdb = parse_nfo("https://www.themoviedb.org/movie/949-heat").unwrap();
        assert_eq!(tmdb.tmdb_id, Some(949));
        assert!(parse_nfo("just some notes").is_none());
        assert!(parse_nfo("<movie><title>broken").is_none());
    }

    #[test]
    fn reads_kodi_and_jellyfin_fields() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<movie>
  <title>Heat</title>
  <ratings>
    <rating name="imdb" max="10" default="true"><value>8.3</value><votes>712,345</votes></rating>
    <rating name="themoviedb" max="10"><value>7.9</value><votes>6500</votes></rating>
    <rating name="tomatometerallcritics" max="100"><value>83</value></rating>
    <rating name="weird name!" max="5"><value>4.5</value></rating>
    <rating name="broken" max="10"><value>12</value></rating>
  </ratings>
  <studio>Warner Bros.</studio>
  <studio>Regency Enterprises</studio>
  <studio>Warner Bros.</studio>
  <country>United States of America</country>
  <tag>heist</tag><tag>los angeles</tag>
  <set><name>Michael Mann Collection</name><overview>Crime films</overview></set>
  <trailer>plugin://plugin.video.youtube/?action=play_video&amp;videoid=0xbBLiYCIo8</trailer>
  <thumb aspect="poster">https://image.example.org/heat-poster.jpg</thumb>
  <thumb aspect="clearlogo">https://image.example.org/heat-logo.png</thumb>
  <thumb aspect="poster">http://insecure.example.org/p.jpg</thumb>
  <fanart><thumb>https://image.example.org/heat-fanart.jpg</thumb></fanart>
  <lockdata>true</lockdata>
</movie>"#;
        let b = parse_nfo(xml).unwrap();
        let sources: Vec<&str> = b.ratings.iter().map(|r| r.source.as_str()).collect();
        assert_eq!(sources, ["imdb", "tmdb", "rt_critics", "nfo:weirdname"]);
        assert_eq!(b.ratings[0].votes, Some(712_345));
        assert_eq!(b.ratings[2].max, 100.0);
        assert_eq!(b.rating, Some(8.3), "the first (default) rating out of 10");
        assert_eq!(b.studios, ["Warner Bros.", "Regency Enterprises"]);
        assert_eq!(b.studio.as_deref(), Some("Warner Bros."));
        assert_eq!(b.countries, ["United States of America"]);
        assert_eq!(b.tags, ["heist", "los angeles"]);
        let set = b.collection.unwrap();
        assert_eq!(
            (set.name.as_str(), set.overview.as_deref()),
            ("Michael Mann Collection", Some("Crime films"))
        );
        assert_eq!(b.trailer.as_deref(), Some("https://www.youtube.com/watch?v=0xbBLiYCIo8"));
        assert_eq!(b.posters, ["https://image.example.org/heat-poster.jpg"]);
        assert_eq!(b.backdrops, ["https://image.example.org/heat-fanart.jpg"]);
        assert!(b.lock.contains(&"title".to_string()) && b.lock.contains(&"tags".to_string()));
        assert!(!b.lock.contains(&"summary".to_string()), "only fields the NFO sets");

        let old_set = parse_nfo("<movie><set>Heat Collection</set></movie>").unwrap();
        assert_eq!(old_set.collection.unwrap().name, "Heat Collection");
        assert!(parse_nfo("<movie><title>X</title></movie>").unwrap().lock.is_empty());
    }

    #[test]
    fn entities_are_not_expanded() {
        let xml = r#"<?xml version="1.0"?>
<!DOCTYPE movie [<!ENTITY big "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA">]>
<movie><title>&big;&big;</title></movie>"#;
        let title = parse_nfo(xml).and_then(|b| b.title);
        assert!(title.as_deref().is_none_or(|t| !t.contains("AAAA")), "{title:?}");
    }

    #[test]
    fn multi_episode_files_pick_their_episode() {
        let xml = "<?xml version=\"1.0\"?>\n\
            <episodedetails><title>Pilot</title><season>1</season><episode>1</episode></episodedetails>\n\
            <episodedetails><title>Cat's in the Bag</title><season>1</season><episode>2</episode>\
            <aired>2008-01-27</aired></episodedetails>";
        let second = parse_episode_nfo(xml, Some(1), Some(2), "US").unwrap();
        assert_eq!(second.title.as_deref(), Some("Cat's in the Bag"));
        assert_eq!(second.release_date.as_deref(), Some("2008-01-27"));
        let first = parse_episode_nfo(xml, Some(1), Some(9), "US").unwrap();
        assert_eq!(first.title.as_deref(), Some("Pilot"));
        let single = "<episodedetails><title>Only</title></episodedetails>";
        assert_eq!(
            parse_episode_nfo(single, Some(1), Some(1), "US").unwrap().title.as_deref(),
            Some("Only")
        );
    }

    #[test]
    fn finds_local_artwork() {
        let dir = tempfile::tempdir().unwrap();
        for f in ["poster.jpg", "Heat (1995)-fanart.png", "folder.jpg", "notes.txt"] {
            std::fs::write(dir.path().join(f), b"x").unwrap();
        }
        let art = find_local_artwork(dir.path(), Some("Heat (1995)"));
        assert_eq!(art.posters.len(), 2);
        assert!(art.posters[0].ends_with("poster.jpg"));
        assert_eq!(art.backdrops.len(), 1);
        assert!(art.backdrops[0].starts_with("file:"));
    }

    #[test]
    fn finds_logos_season_posters_and_episode_thumbs() {
        let dir = tempfile::tempdir().unwrap();
        let show = dir.path().join("Show");
        let season = show.join("Season 1");
        std::fs::create_dir_all(&season).unwrap();
        for f in [
            "clearlogo.png",
            "banner.jpg",
            "landscape.jpg",
            "season01-poster.jpg",
            "season-specials-poster.png",
            "season-all-poster.jpg",
        ] {
            std::fs::write(show.join(f), b"x").unwrap();
        }
        for f in ["poster.jpg", "Show S01E01-thumb.jpg", "Show S01E02.jpg"] {
            std::fs::write(season.join(f), b"x").unwrap();
        }
        let art = find_local_artwork(&show, None);
        assert_eq!((art.logos.len(), art.banners.len(), art.landscapes.len()), (1, 1, 1));
        let s1 = find_season_posters(&show, Some(&season), 1);
        assert!(s1[0].ends_with("season01-poster.jpg"));
        let own = std::path::Path::new(s1[1].trim_start_matches("file:"));
        assert!(own.ends_with(std::path::Path::new("Season 1").join("poster.jpg")), "{own:?}");
        assert!(s1[2].ends_with("season-all-poster.jpg"));
        let specials = find_season_posters(&show, None, 0);
        assert!(specials[0].ends_with("season-specials-poster.png"));
        assert_eq!(find_season_posters(&show, None, 3).len(), 1, "only season-all");
        assert!(find_episode_thumbs(&season.join("Show S01E01.mkv"))[0].ends_with("-thumb.jpg"));
        assert!(find_episode_thumbs(&season.join("Show S01E02.mkv"))[0].ends_with("S01E02.jpg"));
        assert!(find_episode_thumbs(&season.join("Show S01E03.mkv")).is_empty());
        assert!(
            is_season_folder("Season 1") && is_season_folder("S02") && is_season_folder("Specials")
        );
        assert!(!is_season_folder("Show") && !is_season_folder("Stranger Things"));
    }

    #[cfg(unix)]
    #[test]
    fn linked_images_outside_the_folder_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("secret.jpg");
        std::fs::write(&outside, b"x").unwrap();
        let film = dir.path().join("Film");
        std::fs::create_dir(&film).unwrap();
        std::os::unix::fs::symlink(&outside, film.join("poster.jpg")).unwrap();
        assert!(find_local_artwork(&film, None).posters.is_empty());
    }
}
