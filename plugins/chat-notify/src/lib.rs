//! MBL plugin: events as messages to Discord and Telegram (`notify`).

pub mod message;

#[cfg(target_arch = "wasm32")]
mod plugin {
    use std::collections::BTreeMap;

    use extism_pdk::*;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};

    use crate::message;

    #[derive(Serialize)]
    struct HttpRequest {
        method: &'static str,
        url: String,
        headers: BTreeMap<&'static str, &'static str>,
        body: String,
    }

    #[derive(Deserialize)]
    struct HttpResponse {
        status: u16,
    }

    #[derive(Deserialize)]
    struct HostAnswer {
        ok: Option<HttpResponse>,
        error: Option<Value>,
    }

    #[derive(Serialize)]
    struct Log {
        level: &'static str,
        message: String,
    }

    #[host_fn("extism:host/user")]
    extern "ExtismHost" {
        fn mbl_http_request(request: Json<HttpRequest>) -> Json<HostAnswer>;
        fn mbl_log(entry: Json<Log>);
    }

    #[derive(Deserialize)]
    struct Request {
        call: String,
        #[serde(default)]
        settings: Value,
        #[serde(default)]
        input: Value,
    }

    type Failure = (&'static str, String);

    fn fail((code, message): Failure) -> String {
        json!({"error": {"code": code, "message": message}}).to_string()
    }

    /// Errors name the service and never the address, which holds the secret.
    fn post(service: &str, url: String, body: Value) -> Result<(), Failure> {
        let request = HttpRequest {
            method: "POST",
            url,
            headers: BTreeMap::from([("Content-Type", "application/json")]),
            body: body.to_string(),
        };
        let answer = match unsafe { mbl_http_request(Json(request)) } {
            Ok(Json(answer)) => answer,
            Err(_) => return Err(("internal", format!("{service} could not be asked"))),
        };
        match (answer.ok.map(|r| r.status), answer.error) {
            (Some(200..=299), _) => Ok(()),
            (Some(429), _) => Err(("rate_limited", format!("{service} asks for a pause"))),
            (Some(status @ (400..=499)), _) => {
                Err(("not_configured", format!("{service} refused the settings (HTTP {status})")))
            }
            (Some(status), _) => Err(("unavailable", format!("{service} answered HTTP {status}"))),
            (None, _) => Err(("unavailable", format!("{service} did not answer"))),
        }
    }

    #[plugin_fn]
    pub fn mbl_call(input: String) -> FnResult<String> {
        let request: Request = match serde_json::from_str(&input) {
            Ok(r) => r,
            Err(e) => return Ok(fail(("invalid_input", e.to_string()))),
        };
        if request.call != "event" {
            return Ok(fail(("unsupported", "unknown call".into())));
        }
        let event = request.input["event"].as_str().unwrap_or("");
        let Some(text) = message::text(event, &request.input["payload"]) else {
            return Ok(json!({"ok": {}}).to_string());
        };
        Ok(match send(&request.settings, &text) {
            Ok(()) => json!({"ok": {}}).to_string(),
            Err(failure) => fail(failure),
        })
    }

    /// One service that works is enough: failing the call would make MBL send again to both.
    fn send(settings: &Value, text: &str) -> Result<(), Failure> {
        let targets = message::targets(settings, text).map_err(|e| ("not_configured", e))?;
        let mut sent = false;
        let mut failure = None;
        for target in targets {
            match post(target.service, target.url, target.body) {
                Ok(()) => sent = true,
                Err(e) => {
                    let _ = unsafe { mbl_log(Json(Log { level: "warn", message: e.1.clone() })) };
                    failure = Some(e);
                }
            }
        }
        match failure {
            Some(e) if !sent => Err(e),
            _ => Ok(()),
        }
    }
}
