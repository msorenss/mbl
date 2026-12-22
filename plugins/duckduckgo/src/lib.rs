//! MBL plugin: web search through DuckDuckGo's plain HTML results page (`web.search`).

/// The same file MBL builds in; see the README.
#[path = "../../../crates/mbl-service/src/addons/online/duckduckgo.rs"]
pub mod page;

/// `text` as a query parameter's value.
pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(b));
            }
            b' ' => out.push('+'),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(target_arch = "wasm32")]
mod plugin {
    use extism_pdk::*;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};

    use crate::page;

    #[derive(Serialize)]
    struct HttpRequest {
        method: &'static str,
        url: String,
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

    #[host_fn("extism:host/user")]
    extern "ExtismHost" {
        fn mbl_http_request(request: Json<HttpRequest>) -> Json<HostAnswer>;
    }

    #[derive(Deserialize)]
    struct Request {
        call: String,
        #[serde(default)]
        input: Input,
    }

    #[derive(Deserialize, Default)]
    struct Input {
        #[serde(default)]
        query: String,
        #[serde(default)]
        limit: usize,
    }

    fn fail(code: &str, message: impl Into<String>) -> String {
        json!({"error": {"code": code, "message": message.into()}}).to_string()
    }

    #[plugin_fn]
    pub fn mbl_call(input: String) -> FnResult<String> {
        let request: Request = match serde_json::from_str(&input) {
            Ok(r) => r,
            Err(e) => return Ok(fail("invalid_input", e.to_string())),
        };
        if request.call != "search" {
            return Ok(fail("unsupported", "unknown call"));
        }
        Ok(search(&request.input))
    }

    fn search(input: &Input) -> String {
        if input.query.trim().is_empty() {
            return fail("invalid_input", "a query is needed");
        }
        let url = format!("{}?q={}", page::SEARCH_URL, crate::percent_encode(&input.query));
        let answer = match unsafe { mbl_http_request(Json(HttpRequest { method: "GET", url })) } {
            Ok(Json(answer)) => answer,
            Err(e) => return fail("internal", e.to_string()),
        };
        let Some(response) = answer.ok else {
            let why = answer.error.and_then(|e| e["message"].as_str().map(str::to_owned));
            return fail("unavailable", why.unwrap_or_else(|| "request failed".into()));
        };
        if page::asks_for_bot_check(response.status, &response.body) {
            return fail("unavailable", "DuckDuckGo asked for a bot check; try again later");
        }
        let hits: Vec<Value> = page::parse(&response.body)
            .into_iter()
            .take(input.limit.clamp(1, 40))
            .map(|f| json!({"url": f.url, "title": f.title, "summary": f.snippet}))
            .collect();
        json!({"ok": {"hits": hits}}).to_string()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn queries_are_encoded() {
        assert_eq!(super::percent_encode("\"Räv\" 1+1"), "%22R%C3%A4v%22+1%2B1");
    }
}
