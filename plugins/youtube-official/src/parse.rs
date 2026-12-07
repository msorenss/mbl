//! Reading YouTube's embedded page data. Pure functions, tested natively.

use serde_json::{Value, json};

/// Broadcasters' own channels, trusted without the verified badge.
pub const OFFICIAL: &[(&str, &str)] = &[
    ("UC5BMQOsAB8hKUyHu9KI6yig", "KBS WORLD TV"),
    ("UChpjIaEgwtDZtmWEkzFulSA", "KBS Drama"),
    ("UCBAEVMr0li9YYF8IwZHfusw", "MBC DRAMA"),
    ("UCiBr0bK06imaMbLc8sAEz0A", "MBCentertainment"),
    ("UCkbJc8jMcTXwhtmN5VMwfXg", "JTBC Drama"),
    ("UCstEtN0pgOmCf02EdXsGChw", "ABS-CBN Entertainment"),
];

/// A video or playlist on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub channel_id: String,
    pub verified: bool,
}

/// Which channels count as official.
#[derive(Debug, Clone, Default)]
pub struct Trust {
    pub verified: bool,
    pub extra: Vec<String>,
}

impl Trust {
    pub fn allows(&self, item: &Item) -> bool {
        OFFICIAL.iter().any(|(id, _)| *id == item.channel_id)
            || self.extra.iter().any(|id| *id == item.channel_id)
            || (self.verified && item.verified)
    }
}

/// The search page for full episodes of `title`.
pub fn search_url(title: &str) -> String {
    let query = format!("\"{title}\" full episode");
    let mut encoded = String::new();
    for b in query.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(b as char)
            }
            b' ' => encoded.push('+'),
            _ => encoded.push_str(&format!("%{b:02X}")),
        }
    }
    format!("https://www.youtube.com/results?search_query={encoded}")
}

/// The `ytInitialData` object embedded in a YouTube page.
pub fn initial_data(html: &str) -> Option<Value> {
    let start = html.find("ytInitialData = ").map(|i| i + "ytInitialData = ".len())?;
    serde_json::Deserializer::from_str(&html[start..]).into_iter::<Value>().next()?.ok()
}

fn walk<'a>(value: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match value {
        Value::Object(map) => {
            if let Some(found) = map.get(key) {
                out.push(found);
            }
            for v in map.values() {
                walk(v, key, out);
            }
        }
        Value::Array(list) => list.iter().for_each(|v| walk(v, key, out)),
        _ => {}
    }
}

fn find_all<'a>(value: &'a Value, key: &str) -> Vec<&'a Value> {
    let mut out = Vec::new();
    walk(value, key, &mut out);
    out
}

fn text(value: &Value) -> Option<String> {
    value["simpleText"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            value["runs"]
                .as_array()
                .map(|runs| runs.iter().filter_map(|r| r["text"].as_str()).collect::<String>())
        })
        .or_else(|| value["content"].as_str().map(str::to_owned))
        .filter(|t| !t.is_empty())
}

/// The first channel id (`UC…`) under `value`.
fn channel(value: &Value) -> Option<String> {
    find_all(value, "browseId")
        .into_iter()
        .filter_map(Value::as_str)
        .find(|id| id.starts_with("UC"))
        .map(str::to_owned)
}

fn verified(value: &Value) -> bool {
    let s = value.to_string();
    s.contains("BADGE_STYLE_TYPE_VERIFIED")
        || s.contains("CHECK_CIRCLE")
        || s.contains("\"Verified\"")
}

fn lockups(data: &Value, kind: &str) -> Vec<Item> {
    find_all(data, "lockupViewModel")
        .into_iter()
        .filter(|l| l["contentType"].as_str() == Some(kind))
        .filter_map(|l| {
            let meta = &l["metadata"]["lockupMetadataViewModel"];
            Some(Item {
                id: l["contentId"].as_str()?.to_owned(),
                title: text(&meta["title"])?,
                channel_id: channel(l).unwrap_or_default(),
                verified: verified(meta),
            })
        })
        .collect()
}

/// Videos on a search, playlist or channel page, in page order, without duplicates.
pub fn videos(data: &Value) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for key in ["videoRenderer", "playlistVideoRenderer"] {
        for v in find_all(data, key) {
            let (Some(id), Some(title)) = (v["videoId"].as_str(), text(&v["title"])) else {
                continue;
            };
            let owner =
                if v["ownerText"].is_null() { &v["shortBylineText"] } else { &v["ownerText"] };
            items.push(Item {
                id: id.to_owned(),
                title,
                channel_id: channel(owner).unwrap_or_default(),
                verified: verified(&v["ownerBadges"]),
            });
        }
    }
    items.extend(lockups(data, "LOCKUP_CONTENT_TYPE_VIDEO"));
    let mut seen = std::collections::HashSet::new();
    items.retain(|i| seen.insert(i.id.clone()));
    items
}

/// Playlists on a search page.
pub fn playlists(data: &Value) -> Vec<Item> {
    lockups(data, "LOCKUP_CONTENT_TYPE_PLAYLIST")
}

/// The channel that owns a playlist page: the channel most of its videos come from.
pub fn playlist_owner(data: &Value) -> Option<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for v in videos(data) {
        match counts.iter_mut().find(|(c, _)| *c == v.channel_id) {
            Some((_, n)) => *n += 1,
            None => counts.push((v.channel_id, 1)),
        }
    }
    counts.into_iter().filter(|(c, _)| !c.is_empty()).max_by_key(|(_, n)| *n).map(|(c, _)| c)
}

/// The token for the next page of a long playlist (YouTube shows about 100 videos per page),
/// from the page data or a `browse` continuation answer.
pub fn continuation_token(data: &Value) -> Option<String> {
    find_all(data, "continuationItemRenderer")
        .into_iter()
        .find_map(|c| {
            find_all(c, "continuationCommand")
                .into_iter()
                .find_map(|cmd| cmd["token"].as_str())
                .map(str::to_owned)
        })
        .or_else(|| {
            find_all(data, "nextContinuationData")
                .into_iter()
                .find_map(|n| n["continuation"].as_str().map(str::to_owned))
        })
}

/// The page's InnerTube client version and API key (`ytcfg`), for continuation requests.
pub fn innertube(html: &str) -> (Option<String>, Option<String>) {
    let quoted = |key: &str| {
        let marker = format!("\"{key}\":\"");
        let start = html.find(&marker)? + marker.len();
        let end = html[start..].find('"')?;
        let value = &html[start..start + end];
        value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            .then(|| value.to_owned())
    };
    (quoted("INNERTUBE_CLIENT_VERSION"), quoted("INNERTUBE_API_KEY"))
}

/// The body of a `youtubei/v1/browse` request for the next page.
pub fn continuation_body(token: &str, client_version: &str) -> String {
    json!({
        "context": {"client": {"clientName": "WEB", "clientVersion": client_version, "hl": "en"}},
        "continuation": token,
    })
    .to_string()
}

/// The video a watch page shows.
pub fn current_video(data: &Value) -> Option<Item> {
    let primary = find_all(data, "videoPrimaryInfoRenderer").into_iter().next()?;
    let owner = find_all(data, "videoOwnerRenderer").into_iter().next()?;
    let id = find_all(data, "currentVideoEndpoint")
        .into_iter()
        .find_map(|e| e["watchEndpoint"]["videoId"].as_str())
        .or_else(|| find_all(data, "videoId").into_iter().find_map(Value::as_str))?;
    Some(Item {
        id: id.to_owned(),
        title: text(&primary["title"])?,
        channel_id: channel(owner).unwrap_or_default(),
        verified: verified(&owner["badges"]),
    })
}

/// Lowercase words of letters and digits.
pub fn words(value: &str) -> Vec<String> {
    value
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\'' | '’'))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// Whether every word of one of `names` is in `title`.
pub fn names_match(title: &str, names: &[String]) -> bool {
    let have = words(title);
    names.iter().any(|name| {
        let want = words(name);
        !want.is_empty() && want.iter().all(|w| have.contains(w))
    })
}

fn number(word: &str) -> Option<u32> {
    word.parse::<u32>().ok().filter(|n| (1..=2000).contains(n))
}

/// The (season, episode) a video title names: "Full Episode 3 | Show", "Show EP.12",
/// "Show S02E05", "쇼 3화", "Show Season 2 Episode 4". Two episodes in one video
/// ("ep.01,02") or trailers, teasers and highlights give `None`.
pub fn episode_in_title(title: &str) -> Option<(Option<u32>, u32)> {
    let w = words(title);
    if w.iter().any(|x| {
        matches!(
            x.as_str(),
            "trailer"
                | "teaser"
                | "highlight"
                | "highlights"
                | "preview"
                | "clip"
                | "clips"
                | "reaction"
                | "recap"
                | "behind"
                | "making"
                | "shorts"
                | "예고"
                | "하이라이트"
        )
    }) {
        return None;
    }
    let season = w
        .iter()
        .enumerate()
        .find_map(|(i, x)| if x == "season" { w.get(i + 1).and_then(|n| number(n)) } else { None });
    for (i, x) in w.iter().enumerate() {
        if let Some(rest) = x.strip_prefix('s')
            && let Some((s, e)) = rest.split_once('e')
            && let (Some(s), Some(e)) = (number(s), number(e))
        {
            return Some((Some(s), e));
        }
        let next = || w.get(i + 1).and_then(|n| number(n));
        if matches!(x.as_str(), "episode" | "ep" | "e")
            && let Some(n) = next()
        {
            if w.get(i + 2).and_then(|n| number(n)).is_some() {
                return None;
            }
            return Some((season, n));
        }
        if let Some(n) = x.strip_prefix("ep").and_then(number) {
            return Some((season, n));
        }
        for suffix in ['화', '회'] {
            if let Some(n) = x.strip_suffix(suffix).and_then(number) {
                return Some((season, n));
            }
        }
    }
    None
}

/// Episodes of `season` among `videos` whose titles name the show and whose channel `trusted`
/// accepts. The first video wins for each number, original language before dubbed. Titles
/// without a season count as season 1.
pub fn episodes(
    videos: &[Item],
    names: &[String],
    season: Option<u32>,
    trusted: impl Fn(&Item) -> bool,
) -> Vec<Value> {
    let mut out: Vec<(u32, Value)> = Vec::new();
    // The original language before dubbed versions.
    let dubbed = |v: &&Item| words(&v.title).iter().any(|w| w == "dubbed" || w == "dub");
    let ordered = videos.iter().filter(|v| !dubbed(v)).chain(videos.iter().filter(|v| dubbed(v)));
    for v in ordered {
        if !trusted(v) || (!names.is_empty() && !names_match(&v.title, names)) {
            continue;
        }
        let Some((found_season, number)) = episode_in_title(&v.title) else { continue };
        let found_season = found_season.unwrap_or(1);
        if season.is_some_and(|s| s != found_season) || out.iter().any(|(n, _)| *n == number) {
            continue;
        }
        out.push((
            number,
            json!({
                "url": format!("https://www.youtube.com/watch?v={}", v.id),
                "season": found_season,
                "episode": number,
                "title": v.title,
            }),
        ));
    }
    out.sort_by_key(|(n, _)| *n);
    out.into_iter().map(|(_, v)| v).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, title: &str, channel: &str, verified: bool) -> Item {
        Item { id: id.into(), title: title.into(), channel_id: channel.into(), verified }
    }

    #[test]
    fn titles_name_episodes() {
        assert_eq!(episode_in_title("Full Episode 3 | Crazy For You"), Some((None, 3)));
        assert_eq!(episode_in_title("Singles Inferno S02E05"), Some((Some(2), 5)));
        assert_eq!(episode_in_title("[ENG] Show EP.12 | KBS"), Some((None, 12)));
        assert_eq!(episode_in_title("Show Season 2 Episode 4"), Some((Some(2), 4)));
        assert_eq!(episode_in_title("솔로지옥 7화"), Some((None, 7)));
        assert_eq!(episode_in_title("[I'm crazy, for you!] ep.01,02 Kim"), None);
        assert_eq!(episode_in_title("Show Episode 1 Teaser"), None);
        assert_eq!(episode_in_title("Lana Del Rey - Crazy For You"), None);
    }

    #[test]
    fn only_trusted_channels_and_matching_titles_count() {
        let trust = Trust { verified: false, extra: vec!["UCextra0000000000000000x".into()] };
        let videos = vec![
            item("a", "Full Episode 1 | Crazy For You", "UCstEtN0pgOmCf02EdXsGChw", false),
            item("b", "Full Episode 2 | Crazy For You", "UCpirate", true),
            item("c", "Full Episode 2 | Crazy For You", "UCextra0000000000000000x", false),
            item(
                "d",
                "Full Episode 1 | Crazy For You English Dubbed",
                "UCstEtN0pgOmCf02EdXsGChw",
                false,
            ),
            item(
                "f",
                "Full Episode 3 | Crazy For You English Dubbed",
                "UCstEtN0pgOmCf02EdXsGChw",
                false,
            ),
            item("e", "Full Episode 5 | Other Show", "UCstEtN0pgOmCf02EdXsGChw", false),
        ];
        let names = vec!["Crazy for You".to_string()];
        let found = episodes(&videos, &names, Some(1), |v| trust.allows(v));
        let urls: Vec<_> = found.iter().map(|e| e["url"].as_str().unwrap()).collect();
        assert_eq!(
            urls,
            [
                "https://www.youtube.com/watch?v=a",
                "https://www.youtube.com/watch?v=c",
                "https://www.youtube.com/watch?v=f"
            ]
        );
        let verified = Trust { verified: true, extra: vec![] };
        assert!(verified.allows(&videos[1]));
        assert!(episodes(&videos, &names, Some(2), |v| trust.allows(v)).is_empty());
    }

    #[test]
    fn long_playlists_continue_on_further_pages() {
        let page = json!({"contents": {"playlistVideoListRenderer": {"contents": [
            {"playlistVideoRenderer": {"videoId": "a1", "title": {"runs": [{"text": "Ep 1"}]}}},
            {"continuationItemRenderer": {"continuationEndpoint": {
                "continuationCommand": {"token": "TOKEN-2", "request": "CONTINUATION_REQUEST_TYPE_BROWSE"}}}}
        ]}}});
        assert_eq!(continuation_token(&page).as_deref(), Some("TOKEN-2"));
        let answer = json!({"onResponseReceivedActions": [{"appendContinuationItemsAction": {
            "continuationItems": [
                {"playlistVideoRenderer": {"videoId": "a101", "title": {"runs": [{"text": "Ep 101"}]}}}
            ]}}]});
        assert_eq!(continuation_token(&answer), None);
        assert_eq!(videos(&answer)[0].id, "a101");
        let html = r#"ytcfg.set({"INNERTUBE_API_KEY":"AIzaSyX-1_y","INNERTUBE_CLIENT_VERSION":"2.20261201.00.00"});"#;
        assert_eq!(
            innertube(html),
            (Some("2.20261201.00.00".to_owned()), Some("AIzaSyX-1_y".to_owned()))
        );
        assert_eq!(innertube(r#""INNERTUBE_API_KEY":"bad key\"""#).1, None);
        let body: Value = serde_json::from_str(&continuation_body("T", "2.1")).unwrap();
        assert_eq!(body["continuation"], "T");
        assert_eq!(body["context"]["client"]["clientName"], "WEB");
    }

    #[test]
    fn reads_search_page_data() {
        let html = r#"<script>var ytInitialData = {"contents":[
          {"videoRenderer":{"videoId":"gJErXoDixAk","title":{"runs":[{"text":"Full Episode 1 | Crazy For You"}]},
            "ownerText":{"runs":[{"text":"ABS-CBN","navigationEndpoint":{"browseEndpoint":{"browseId":"UCstEtN0pgOmCf02EdXsGChw"}}}]},
            "ownerBadges":[{"metadataBadgeRenderer":{"style":"BADGE_STYLE_TYPE_VERIFIED"}}]}},
          {"lockupViewModel":{"contentId":"PLx","contentType":"LOCKUP_CONTENT_TYPE_PLAYLIST",
            "metadata":{"lockupMetadataViewModel":{"title":{"content":"Crazy For You | Full Episodes"},
              "metadataRows":[{"browseId":"UCstEtN0pgOmCf02EdXsGChw","accessibility":"Verified"}]}}}}
        ]};</script><script>other()</script>"#;
        let data = initial_data(html).unwrap();
        let v = videos(&data);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].channel_id, "UCstEtN0pgOmCf02EdXsGChw");
        assert!(v[0].verified);
        let p = playlists(&data);
        assert_eq!(p[0].id, "PLx");
        assert!(p[0].verified);
        assert!(search_url("Crazy for You").ends_with("%22Crazy+for+You%22+full+episode"));
    }
}
