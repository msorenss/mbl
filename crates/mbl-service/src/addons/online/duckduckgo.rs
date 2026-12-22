//! Reads DuckDuckGo's plain HTML results page (no JavaScript), the way SearXNG does.
//!
//! Shared: `plugins/duckduckgo` builds this same file, so a fix here is published as a new
//! plugin version without an MBL release. Only `std` may be used.

/// The page's address, without the `q` parameter.
pub const SEARCH_URL: &str = "https://html.duckduckgo.com/html/";
const MAX_RESULTS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub url: String,
    pub title: String,
    pub snippet: String,
}

/// DuckDuckGo answers a suspected robot with a challenge page, usually as HTTP 202.
pub fn asks_for_bot_check(status: u16, html: &str) -> bool {
    status != 200 || html.contains("anomaly.js")
}

/// Each `result__a` link (its real address is in the `uddg` parameter of DuckDuckGo's
/// redirect) with the following `result__snippet`. Ads (`y.js` links) are skipped.
pub fn parse(html: &str) -> Vec<Found> {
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
        let snippet = rest[..next]
            .find("class=\"result__snippet\"")
            .and_then(|i| {
                let s = &rest[i..next];
                let open = s.find('>')? + 1;
                let close = s[open..].find("</a>").map_or(s.len(), |c| open + c);
                Some(clean_html(&s[open..close]))
            })
            .unwrap_or_default();
        if let Some(url) = attribute(tag, "href").and_then(|h| result_address(&h)) {
            hits.push(Found { url, title, snippet });
        }
        rest = &rest[next.min(rest.len())..];
        if hits.len() >= MAX_RESULTS {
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
    let after = absolute.strip_prefix("https://").or_else(|| absolute.strip_prefix("http://"))?;
    let (host, path) = after.split_at(after.find(['/', '?', '#']).unwrap_or(after.len()));
    if !host.eq_ignore_ascii_case("duckduckgo.com") {
        return (!host.is_empty()).then_some(absolute);
    }
    // Everything else on duckduckgo.com is an ad (`/y.js`) or one of its own pages.
    let query = path.strip_prefix("/l/?")?;
    let value = query.split('&').find_map(|pair| pair.strip_prefix("uddg="))?;
    percent_decode(value)
}

fn percent_decode(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.bytes();
    while let Some(b) = rest.next() {
        bytes.push(match b {
            b'+' => b' ',
            b'%' => {
                let mut digit = || char::from(rest.next()?).to_digit(16);
                u8::try_from(digit()? * 16 + digit()?).ok()?
            }
            b => b,
        });
    }
    String::from_utf8(bytes).ok()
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

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<div class="result results_links results_links_deep web-result">
<h2 class="result__title"><a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DIBZ4DpUSfFI&amp;rut=abc">Full Episode 4 | Crazy For You - YouTube</a></h2>
<a class="result__snippet" href="//duckduckgo.com/l/?uddg=x">ABS-CBN presents <b>Crazy For You</b> &amp; more</a>
</div>
<div class="result result--ad"><a rel="nofollow" class="result__a" href="//duckduckgo.com/y.js?ad_domain=shop.example">Buy now</a></div>
<div class="result"><h2><a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Farchive.org%2Fdetails%2FCrazyForYou_898&amp;rut=def">Crazy For You : Free Download &#x27;n Streaming</a></h2></div>"#;

    #[test]
    fn results_are_read_without_ads() {
        let hits = parse(PAGE);
        let urls: Vec<_> = hits.iter().map(|h| h.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://www.youtube.com/watch?v=IBZ4DpUSfFI",
                "https://archive.org/details/CrazyForYou_898"
            ]
        );
        assert_eq!(hits[0].title, "Full Episode 4 | Crazy For You - YouTube");
        assert_eq!(hits[0].snippet, "ABS-CBN presents Crazy For You & more");
        assert_eq!(hits[1].title, "Crazy For You : Free Download 'n Streaming");
        assert_eq!(hits[1].snippet, "", "a snippet is not borrowed from another result");
    }

    #[test]
    fn odd_addresses_are_left_out() {
        for bad in [
            "javascript:alert(1)",
            "//duckduckgo.com/l/?rut=x",
            "//duckduckgo.com/l/?uddg=%zz",
            "//duckduckgo.com/l/?uddg=%",
            "//duckduckgo.com/about",
            "https://",
        ] {
            assert_eq!(result_address(bad), None, "{bad}");
        }
        assert_eq!(
            result_address("https://example.com/a").as_deref(),
            Some("https://example.com/a")
        );
        assert!(asks_for_bot_check(202, "") && asks_for_bot_check(200, "x anomaly.js"));
        assert!(!asks_for_bot_check(200, PAGE));
    }
}
