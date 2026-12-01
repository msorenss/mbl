//! Provider configuration and relevance signals; ranking is never playback approval.
use super::*;

pub(crate) fn validate_settings(settings: &serde_json::Value) -> Result<()> {
    providers(settings).map(|_| ())
}

/// Where SearXNG listens when it was started from `packaging/searxng`.
pub(super) const LOCAL_SEARXNG: &str = "http://127.0.0.1:8888";

/// A search endpoint. `local` endpoints were set by an admin on this machine or network; they
/// are fetched without the public-address rule but never follow redirects.
#[derive(Debug, Clone)]
pub(super) struct Provider {
    pub name: &'static str,
    pub url: Url,
    pub local: bool,
    /// The Brave Search API key (sent as `X-Subscription-Token`).
    pub key: Option<String>,
}

/// DuckDuckGo's plain HTML results page (no JavaScript), read the way SearXNG reads it.
pub(super) const DUCKDUCKGO_URL: &str = "https://html.duckduckgo.com/html/";

/// Brave's web search endpoint.
pub(super) const BRAVE_URL: &str = "https://api.search.brave.com/res/v1/web/search";

fn brave(settings: &serde_json::Value) -> Result<Option<Provider>> {
    let key = settings.get("braveApiKey").and_then(serde_json::Value::as_str).unwrap_or("").trim();
    if key.is_empty() {
        return Ok(None);
    }
    if key.len() > 200 || !key.chars().all(|c| c.is_ascii_graphic()) {
        return Err(Error::Validation("The Brave Search API key is not valid".into()));
    }
    Ok(Some(Provider {
        name: "Brave Search",
        url: Url::parse(BRAVE_URL).map_err(Error::internal)?,
        local: false,
        key: Some(key.to_owned()),
    }))
}

/// The providers to try, in order. `auto` (the default) prefers a SearXNG instance (the
/// configured one, otherwise one on this machine), then Brave Search when a key is set, then
/// DuckDuckGo, then Mwmbl.
pub(super) fn providers(settings: &serde_json::Value) -> Result<Vec<Provider>> {
    let mwmbl = Provider {
        name: "Mwmbl",
        url: Url::parse(SEARCH_URL).map_err(Error::internal)?,
        local: false,
        key: None,
    };
    let brave = brave(settings)?;
    let duckduckgo = Provider {
        name: "DuckDuckGo",
        url: Url::parse(DUCKDUCKGO_URL).map_err(Error::internal)?,
        local: false,
        key: None,
    };
    let raw = settings.get("searxngUrl").and_then(serde_json::Value::as_str).unwrap_or("").trim();
    match settings.get("searchProvider").and_then(serde_json::Value::as_str).unwrap_or("auto") {
        "mwmbl" => Ok(vec![mwmbl]),
        "duckduckgo" => Ok(vec![duckduckgo]),
        "searxng" => Ok(vec![searxng(raw)?]),
        "brave" => Ok(vec![
            brave.ok_or_else(|| Error::Validation("Brave Search needs an API key".into()))?,
        ]),
        "auto" => {
            let first = if raw.is_empty() { searxng(LOCAL_SEARXNG)? } else { searxng(raw)? };
            Ok([Some(first), brave, Some(duckduckgo), Some(mwmbl)].into_iter().flatten().collect())
        }
        _ => Err(Error::Validation("Unknown online search provider".into())),
    }
}

/// A SearXNG base URL: public HTTPS, or HTTP(S) on this machine or a private network.
pub(super) fn searxng(raw: &str) -> Result<Provider> {
    let invalid = || {
        Error::Validation(
            "SearXNG needs a public HTTPS URL, or an address on this machine or your network, \
             without credentials, query or fragment"
                .into(),
        )
    };
    let mut url = Url::parse(raw).map_err(|_| invalid())?;
    if url.query().is_some()
        || raw.contains('#')
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(url.scheme(), "http" | "https")
    {
        return Err(invalid());
    }
    // Names and addresses on this machine or network first: `.lan` would pass as public.
    let local = local_host(&url);
    if !local && !public_url(raw).is_ok_and(|public| public.scheme() == "https") {
        return Err(invalid());
    }
    let path = format!("{}/search", url.path().trim_end_matches('/'));
    url.set_path(&path);
    Ok(Provider { name: "SearXNG", url, local, key: None })
}

/// Loopback, private or link-local addresses, `localhost` and `.local`/`.lan` names.
fn local_host(url: &Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase();
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => {
            host == "localhost"
                || [".localhost", ".local", ".lan", ".home.arpa"].iter().any(|s| host.ends_with(s))
        }
    }
}

pub(super) fn normalized(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\'' | '’'))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn matches(source: &OnlineSource, query: &str) -> bool {
    let haystack =
        normalized(&format!("{} {}", source.title, source.series_title.as_deref().unwrap_or("")));
    let query = normalized(query);
    !query.is_empty()
        && query
            .split_whitespace()
            .all(|token| haystack.split_whitespace().any(|word| word == token))
}

pub(super) fn rank(source: &OnlineSource, query: &str) -> i32 {
    let text = normalized(&format!(
        "{} {} {}",
        source.title,
        source.url,
        source.summary.as_deref().unwrap_or("")
    ));
    let mut score = if matches(source, query) { 100 } else { 0 };
    score += match source.availability {
        Availability::MediaDetected => 40,
        Availability::Restricted | Availability::Unavailable => -30,
        _ => 0,
    };
    if matches!(source.kind.as_str(), "series" | "season" | "episode" | "movie") {
        score += 20;
    }
    for word in ["watch", "stream", "streaming", "episode", "episodes", "video"] {
        if text.split_whitespace().any(|w| w == word) {
            score += 3;
        }
    }
    for word in ["recap", "review", "reviews", "news", "rumors", "judges", "instagram"] {
        if text.split_whitespace().any(|w| w == word) {
            score -= 8;
        }
    }
    score
}

/// Words in a page title or address that suggest it lists or plays episodes.
const EPISODE_SIGNALS: &[&str] = &[
    "episode",
    "episodes",
    "ep",
    "season",
    "watch",
    "stream",
    "streaming",
    "full",
    "folge",
    "avsnitt",
    "aflevering",
    "episodio",
    "épisode",
    "playlist",
    "series",
];

/// A search hit worth reading for episodes: an episode/series page, or a title or address
/// with viewing words. Theatre listings and news that merely share the name are skipped.
pub(super) fn looks_like_episodes(source: &OnlineSource) -> bool {
    if matches!(source.kind.as_str(), "series" | "season" | "episode") {
        return true;
    }
    let text = normalized(&format!("{} {}", source.title, source.url));
    let words: Vec<&str> = text.split_whitespace().collect();
    words.iter().any(|w| EPISODE_SIGNALS.contains(w))
        || source.title.contains('화')
        || source.title.contains('회')
        || words.iter().any(|w| season_episode(w).is_some())
}

/// `s01e03` → (1, 3).
fn season_episode(word: &str) -> Option<(u32, u32)> {
    let rest = word.strip_prefix('s')?;
    let (s, e) = rest.split_once('e')?;
    Some((s.parse().ok()?, e.parse().ok().filter(|e| *e > 0)?))
}

/// The episode a hit's title names: "Full Episode 3 | Show", "Show EP.12", "Show S02E05",
/// "Show 3화", "Folge 4". Returns (season if named, episode).
pub(super) fn episode_in_title(title: &str) -> Option<(Option<u32>, u32)> {
    let text = normalized(title);
    let words: Vec<&str> = text.split_whitespace().collect();
    if let Some(found) = words.iter().find_map(|w| season_episode(w)) {
        return Some((Some(found.0), found.1));
    }
    for (i, word) in words.iter().enumerate() {
        let number = |w: &&str| w.parse::<u32>().ok().filter(|n| (1..=2000).contains(n));
        if matches!(
            *word,
            "episode" | "ep" | "folge" | "avsnitt" | "aflevering" | "episodio" | "épisode" | "e"
        ) && let Some(n) = words.get(i + 1).and_then(number)
        {
            // "episode 1 2" (two episodes in one video) is not one episode.
            if words.get(i + 2).and_then(number).is_some() {
                return None;
            }
            return Some((None, n));
        }
        if let Some(n) = word
            .strip_prefix("ep")
            .and_then(|d| d.parse::<u32>().ok())
            .filter(|n| (1..=2000).contains(n))
        {
            return Some((None, n));
        }
    }
    // Korean "7화" / "7회".
    words.iter().find_map(|w| {
        w.strip_suffix('화')
            .or_else(|| w.strip_suffix('회'))
            .and_then(|d| d.parse::<u32>().ok())
            .filter(|n| (1..=2000).contains(n))
            .map(|n| (None, n))
    })
}

/// Sites about shows rather than with them: their episode pages are reviews and cast lists.
const INFO_HOSTS: &[&str] = &[
    "imdb.com",
    "themoviedb.org",
    "mydramalist.com",
    "wikipedia.org",
    "asianwiki.com",
    "rottentomatoes.com",
    "moviefone.com",
    "tvmaze.com",
    "thetvdb.com",
    "fandom.com",
    "soompi.com",
    "allkpop.com",
    "reddit.com",
    "namu.wiki",
    "tvguide.com",
    "justwatch.com",
];

/// Whether `url` is on a site about shows (see [`INFO_HOSTS`]).
pub(super) fn info_site(url: &str) -> bool {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|h| INFO_HOSTS.iter().any(|d| h == *d || h.ends_with(&format!(".{d}"))))
}

/// Results from DuckDuckGo's HTML page: each `result__a` link (its real address is in the
/// `uddg` parameter of DuckDuckGo's redirect) with the following `result__snippet`. Ads
/// (`y.js` links) are skipped.
pub(super) fn parse_duckduckgo(html: &str) -> Vec<super::Hit> {
    let mut hits = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find("class=\"result__a\"") {
        rest = &rest[at..];
        let tag_end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..tag_end];
        let body_end = rest[tag_end..].find("</a>").map_or(rest.len(), |i| tag_end + i);
        let title = clean_html(rest.get(tag_end + 1..body_end).unwrap_or(""));
        // The snippet belongs to this result when it comes before the next result.
        let next = rest[1..].find("class=\"result__a\"").map_or(rest.len(), |i| i + 1);
        let content = rest[..next]
            .find("class=\"result__snippet\"")
            .and_then(|i| {
                let s = &rest[i..next];
                let open = s.find('>')? + 1;
                let close = s[open..].find("</a>").map_or(s.len(), |c| open + c);
                Some(clean_html(&s[open..close]))
            })
            .unwrap_or_default();
        if let Some(url) = attribute(tag, "href").and_then(|h| result_address(&h)) {
            hits.push(super::Hit { url, title, content });
        }
        rest = &rest[next.min(rest.len())..];
        if hits.len() >= 40 {
            break;
        }
    }
    hits
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let start = tag.find(&format!("{name}=\""))? + name.len() + 2;
    let end = tag[start..].find('"')? + start;
    Some(decode_entities(&tag[start..end]))
}

/// The page a DuckDuckGo result link points to.
fn result_address(href: &str) -> Option<String> {
    let absolute = if href.starts_with("//") { format!("https:{href}") } else { href.to_owned() };
    let url = Url::parse(&absolute).ok()?;
    match url.host_str() {
        Some("duckduckgo.com") if url.path() == "/l/" => {
            url.query_pairs().find(|(k, _)| k == "uddg").map(|(_, v)| v.into_owned())
        }
        Some("duckduckgo.com") => None, // ads (`/y.js`) and DuckDuckGo's own pages
        _ => matches!(url.scheme(), "http" | "https").then_some(absolute),
    }
}

/// Text without tags and the common HTML entities.
fn clean_html(fragment: &str) -> String {
    let mut text = String::with_capacity(fragment.len());
    let mut in_tag = false;
    for c in fragment.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => text.push(c),
            _ => {}
        }
    }
    decode_entities(text.split_whitespace().collect::<Vec<_>>().join(" ").as_str())
}

fn decode_entities(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}
