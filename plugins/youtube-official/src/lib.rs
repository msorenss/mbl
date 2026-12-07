//! MBL plugin: full episodes on broadcasters' official YouTube channels.
//!
//! `online.search` searches YouTube for "<title> full episode" and returns the search page
//! itself plus playlists from trusted channels. `online.resolve` reads a search page, playlist
//! or video page and lists the episodes it holds. Only videos from trusted channels count:
//! a built-in list of broadcasters, the admin's extra channel IDs and (by default) channels
//! YouTube marks as verified. MBL cannot play YouTube itself, so every episode carries the
//! restriction "Plays on YouTube" and opens there.
//!
//! Pages are read from the `ytInitialData` JSON YouTube embeds in its HTML; no JavaScript runs.

pub mod parse;

#[cfg(target_arch = "wasm32")]
mod plugin {
    use std::collections::BTreeMap;

    use extism_pdk::*;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};

    use crate::parse::{self, Trust};

    #[derive(Serialize)]
    struct HttpRequest<'a> {
        method: &'a str,
        url: String,
        headers: BTreeMap<&'a str, &'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        body: Option<String>,
    }

    #[derive(Deserialize)]
    struct HttpResponse {
        status: u16,
        body: String,
    }

    #[derive(Deserialize)]
    struct HostAnswer {
        ok: Option<HttpResponse>,
        error: Option<Value>,
    }

    #[derive(Serialize)]
    struct Log<'a> {
        level: &'a str,
        message: String,
    }

    #[host_fn("extism:host/user")]
    extern "ExtismHost" {
        fn mbl_http_request(request: Json<HttpRequest<'static>>) -> Json<HostAnswer>;
        fn mbl_log(entry: Json<Log<'static>>);
    }

    fn log(level: &'static str, message: String) {
        let _ = unsafe { mbl_log(Json(Log { level, message })) };
    }

    /// The page's data, or a logged reason it has none.
    fn page_data(url: &str, html: &str) -> Result<Value, (&'static str, String)> {
        parse::initial_data(html).ok_or_else(|| {
            let start: String = html.chars().take(120).filter(|c| !c.is_control()).collect();
            log(
                "warn",
                format!(
                    "no ytInitialData on {url}: {} bytes, marker {}, starts {start:?}",
                    html.len(),
                    html.contains("ytInitialData = ")
                ),
            );
            ("unavailable", "no data on the page".to_owned())
        })
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Request {
        call: String,
        #[serde(default)]
        settings: Value,
        #[serde(default)]
        input: Value,
    }

    fn fail(code: &str, message: impl Into<String>) -> String {
        json!({"error": {"code": code, "message": message.into()}}).to_string()
    }

    /// Pages of a long playlist read after the first (about 100 videos each).
    const MORE_PAGES: usize = 15;

    fn fetch(url: String) -> Result<String, String> {
        request("GET", url, None)
    }

    fn request(method: &'static str, url: String, body: Option<String>) -> Result<String, String> {
        // SOCS=CAI is YouTube's "reject all" consent answer, so EU visitors get the page and
        // not the consent form, with nothing personalised.
        let mut headers = BTreeMap::from([
            ("Accept-Language", "en"),
            ("Cookie", "SOCS=CAI"),
            (
                "User-Agent",
                "Mozilla/5.0 (X11; Linux aarch64) AppleWebKit/537.36 Chrome/131 Safari/537.36",
            ),
        ]);
        if body.is_some() {
            headers.insert("Content-Type", "application/json");
        }
        let answer =
            unsafe { mbl_http_request(Json(HttpRequest { method, url, headers, body })) }
            .map_err(|e| e.to_string())?
            .0;
        match (answer.ok, answer.error) {
            (Some(r), _) if r.status == 200 => Ok(r.body),
            (Some(r), _) => Err(format!("YouTube answered HTTP {}", r.status)),
            (None, Some(e)) => Err(e["message"].as_str().unwrap_or("request failed").to_owned()),
            (None, None) => Err("request failed".into()),
        }
    }

    fn trust(settings: &Value) -> Trust {
        Trust {
            verified: settings["verifiedChannels"].as_bool().unwrap_or(true),
            extra: settings["channels"]
                .as_str()
                .unwrap_or("")
                .split(',')
                .map(|c| c.trim().to_owned())
                .filter(|c| c.starts_with("UC") && c.len() == 24)
                .collect(),
        }
    }

    #[plugin_fn]
    pub fn mbl_call(input: String) -> FnResult<String> {
        let request: Request = match serde_json::from_str(&input) {
            Ok(r) => r,
            Err(e) => return Ok(fail("invalid_input", e.to_string())),
        };
        let trust = trust(&request.settings);
        let answer = match request.call.as_str() {
            "search" => search(&request.input, &trust),
            "resolve" => resolve(&request.input, &trust),
            _ => return Ok(fail("unsupported", "unknown call")),
        };
        Ok(match answer {
            Ok(ok) => json!({ "ok": ok }).to_string(),
            Err((code, message)) => fail(code, message),
        })
    }

    type Answer = Result<Value, (&'static str, String)>;

    fn names(input: &Value) -> Vec<String> {
        let title = &input["title"];
        let mut names: Vec<String> = [&title["title"], &title["originalTitle"]]
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        names.extend(
            input["alternativeTitles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned)),
        );
        if let Some(q) = input["query"].as_str() {
            names.push(q.to_owned());
        }
        names.retain(|n| !n.trim().is_empty());
        names.dedup();
        names
    }

    fn search(input: &Value, trust: &Trust) -> Answer {
        let names = names(input);
        let Some(title) = names.first() else {
            return Err(("invalid_input", "a title or query is needed".into()));
        };
        let limit = input["limit"].as_u64().unwrap_or(4).clamp(1, 10) as usize;
        let url = parse::search_url(title);
        let html = fetch(url.clone()).map_err(|e| ("unavailable", e))?;
        let data = page_data(&url, &html)?;
        let mut hits = Vec::new();
        let videos = parse::videos(&data);
        if videos.iter().any(|v| trust.allows(v) && parse::names_match(&v.title, &names)) {
            hits.push(json!({"url": url, "title": format!("{title} on YouTube")}));
        }
        for list in parse::playlists(&data) {
            if hits.len() >= limit {
                break;
            }
            if trust.allows(&list) && parse::names_match(&list.title, &names) {
                hits.push(json!({
                    "url": format!("https://www.youtube.com/playlist?list={}", list.id),
                    "title": list.title,
                }));
            }
        }
        if hits.is_empty() {
            return Err(("not_found", "no official episodes found".into()));
        }
        Ok(json!({ "hits": hits }))
    }

    /// Videos on a long playlist's further pages, read with YouTube's `browse` continuation the
    /// way its own page does. Stops quietly at an error: the first page still counts.
    fn more_playlist_videos(html: &str, data: &Value, first: &[parse::Item]) -> Vec<parse::Item> {
        let (version, key) = parse::innertube(html);
        let version = version.unwrap_or_else(|| "2.20261201.00.00".to_owned());
        let url = match key {
            Some(key) => format!("https://www.youtube.com/youtubei/v1/browse?prettyPrint=false&key={key}"),
            None => "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false".to_owned(),
        };
        let mut seen: std::collections::HashSet<String> =
            first.iter().map(|v| v.id.clone()).collect();
        let mut out = Vec::new();
        let mut token = parse::continuation_token(data);
        for page in 0..MORE_PAGES {
            let Some(t) = token.take() else { break };
            let answer = match request("POST", url.clone(), Some(parse::continuation_body(&t, &version))) {
                Ok(body) => body,
                Err(e) => {
                    log("warn", format!("playlist page {} could not be read: {e}", page + 2));
                    break;
                }
            };
            let Ok(next) = serde_json::from_str::<Value>(&answer) else {
                log("warn", format!("playlist page {} was not JSON", page + 2));
                break;
            };
            let found: Vec<parse::Item> =
                parse::videos(&next).into_iter().filter(|v| seen.insert(v.id.clone())).collect();
            if found.is_empty() {
                break;
            }
            out.extend(found);
            token = parse::continuation_token(&next);
        }
        out
    }

    fn resolve(input: &Value, trust: &Trust) -> Answer {
        let url = input["url"].as_str().unwrap_or("");
        if !url.starts_with("https://www.youtube.com/") {
            return Err(("invalid_input", "not a YouTube page".into()));
        }
        let wanted = &input["wanted"];
        let names: Vec<String> = [&wanted["title"], &wanted["originalTitle"]]
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let season = wanted["season"].as_u64().map(|s| s as u32);
        let html = fetch(url.to_owned()).map_err(|e| ("unavailable", e))?;
        let data = page_data(url, &html)?;
        let playlist = url.contains("/playlist?");
        let mut videos = if url.contains("/watch?") {
            parse::current_video(&data).into_iter().collect()
        } else {
            parse::videos(&data)
        };
        if playlist {
            videos.extend(more_playlist_videos(&html, &data, &videos));
        }
        // A playlist found by `search` belongs to a trusted channel; its videos are that
        // channel's own uploads.
        let owner = playlist.then(|| parse::playlist_owner(&data)).flatten();
        let episodes = parse::episodes(&videos, &names, season, |v| {
            trust.allows(v) || owner.as_deref().is_some_and(|o| o == v.channel_id)
        });
        Ok(json!({
            "episodes": episodes,
            "restriction": "Plays on YouTube",
        }))
    }
}
