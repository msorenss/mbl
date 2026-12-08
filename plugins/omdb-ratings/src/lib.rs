//! MBL plugin: ratings from OMDb (omdbapi.com) by IMDb id, for `metadata.ratings`.
//!
//! MBL asks for films and shows it knows the IMDb id of, on its own schedule (daily for new
//! titles, monthly or every 90 days for older ones). Titles without an IMDb id get no ratings.

pub mod parse;

#[cfg(target_arch = "wasm32")]
mod plugin {
    use std::collections::BTreeMap;

    use extism_pdk::*;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};

    #[derive(Serialize)]
    struct HttpRequest<'a> {
        method: &'a str,
        url: String,
        headers: BTreeMap<&'a str, &'a str>,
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
        fn mbl_http_request(request: Json<HttpRequest<'static>>) -> Json<HostAnswer>;
    }

    #[derive(Deserialize)]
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

    fn ratings(settings: &Value, input: &Value) -> Result<Value, (&'static str, String)> {
        let key = settings["apiKey"].as_str().unwrap_or("").trim();
        if key.is_empty() {
            return Err(("invalid_input", "add an OMDb API key in the plugin's settings".into()));
        }
        let Some(imdb) = input["title"]["ids"]["imdb"].as_str().and_then(crate::parse::imdb_id)
        else {
            return Ok(json!({ "ratings": [] }));
        };
        let request = HttpRequest {
            method: "GET",
            url: crate::parse::url(imdb, key),
            headers: BTreeMap::from([("Accept", "application/json")]),
        };
        let answer = unsafe { mbl_http_request(Json(request)) }
            .map_err(|e| ("unavailable", e.to_string()))?
            .0;
        let response = match (answer.ok, answer.error) {
            (Some(r), _) => r,
            (None, e) => {
                let why = e.as_ref().and_then(|e| e["message"].as_str()).unwrap_or("request failed");
                return Err(("unavailable", why.to_owned()));
            }
        };
        match response.status {
            200 => {}
            401 => return Err(("invalid_input", "OMDb refused the API key".into())),
            429 => return Err(("rate_limited", "OMDb's daily limit is used up".into())),
            s => return Err(("unavailable", format!("OMDb answered HTTP {s}"))),
        }
        let body: Value =
            serde_json::from_str(&response.body).map_err(|e| ("unavailable", e.to_string()))?;
        crate::parse::ratings(imdb, &body).map_err(|why| {
            if why.contains("limit") {
                ("rate_limited", why)
            } else {
                ("unavailable", why)
            }
        })
    }

    #[plugin_fn]
    pub fn mbl_call(input: String) -> FnResult<String> {
        let request: Request = match serde_json::from_str(&input) {
            Ok(r) => r,
            Err(e) => return Ok(fail("invalid_input", e.to_string())),
        };
        let answer = match request.call.as_str() {
            "ratings" => ratings(&request.settings, &request.input),
            _ => return Ok(fail("unsupported", "unknown call")),
        };
        Ok(match answer {
            Ok(ok) => json!({ "ok": ok }).to_string(),
            Err((code, message)) => {
                let mut e = json!({"error": {"code": code, "message": message}});
                if code == "rate_limited" {
                    e["error"]["retryAfterMs"] = json!(6 * 3600 * 1000);
                }
                e.to_string()
            }
        })
    }
}
