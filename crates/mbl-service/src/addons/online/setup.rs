//! Setup checks for the WebTV setup guide (admins): does SearXNG answer, and how well.

use std::time::{Duration, Instant};

use mbl_core::{Actor, Error, Result};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::{OnlineService, search};

/// What a test search through SearXNG showed.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearxngCheck {
    /// The address tested (the SearXNG MBL runs, the saved one, or SearXNG's usual local address).
    pub address: String,
    /// SearXNG answered with results.
    pub ok: bool,
    pub results: usize,
    pub elapsed_ms: u64,
    /// Search engines SearXNG gave up on, with its reason ("timeout", "access denied"…).
    pub slow_engines: Vec<String>,
    /// What is wrong, in plain words, when it did not work well.
    pub problem: Option<String>,
}

#[derive(Deserialize, Default)]
struct Answer {
    #[serde(default)]
    results: Vec<serde_json::Value>,
    #[serde(default)]
    unresponsive_engines: Vec<Vec<serde_json::Value>>,
}

/// How long the check waits for SearXNG (its own engine timeouts should be shorter).
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);

/// The first video on YouTube, 19 seconds long and there since 2005.
const YOUTUBE_TEST: &str = "https://www.youtube.com/watch?v=jNQXAC9IVRw";

/// What playing a known YouTube video showed.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeCheck {
    /// MBL got the video's address and could read the start of its picture and sound.
    pub ok: bool,
    pub elapsed_ms: u64,
    /// Why it did not play, in plain words.
    pub problem: Option<String>,
}

impl OnlineService {
    /// Starts a known, short YouTube video the way WebTV does, and stops it again.
    pub async fn check_youtube(&self, auth: &crate::Authenticated) -> Result<YoutubeCheck> {
        auth.actor.require_admin()?;
        let started = Instant::now();
        let played = self.start_online(auth, YOUTUBE_TEST).await;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let problem = match played {
            Ok(playback) => {
                self.stop_online(auth, &playback.id).await?;
                None
            }
            Err(error) => {
                tracing::info!(target: "mbl::online", %error, "the YouTube test video did not play");
                Some(match error {
                    Error::Unavailable(why) | Error::Validation(why) => why,
                    Error::RateLimited { .. } => {
                        "MBL is busy with other videos. Try again in a moment.".into()
                    }
                    other => other.to_string(),
                })
            }
        };
        Ok(YoutubeCheck { ok: problem.is_none(), elapsed_ms, problem })
    }

    /// Searches once through SearXNG at `url` (or MBL's own, the saved address, the local default)
    /// and says what works and what does not.
    pub async fn check_searxng(&self, actor: &Actor, url: Option<&str>) -> Result<SearxngCheck> {
        actor.require_admin()?;
        let url = url.map(str::trim).filter(|u| !u.is_empty());
        let own = if url.is_none() { self.searxng.address() } else { None };
        let address = match url.or(own.as_deref()) {
            Some(u) => u.to_owned(),
            None => {
                let config = self.plugins.get_config("webdrama").await?;
                config
                    .settings
                    .get("searxngUrl")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                    .unwrap_or(search::LOCAL_SEARXNG)
                    .to_owned()
            }
        };
        let provider = search::searxng(&address)?;
        // The address of MBL's own ends with its token, which nobody needs to see.
        let address = match &own {
            Some(_) => provider.url.origin().ascii_serialization(),
            None => address,
        };
        let mut target = provider.url.clone();
        target
            .query_pairs_mut()
            .append_pair("q", "big buck bunny")
            .append_pair("format", "json")
            .append_pair("categories", "general,videos");
        let started = Instant::now();
        let fetched = if provider.local {
            fetch_local(target).await
        } else {
            match tokio::time::timeout(
                CHECK_TIMEOUT,
                self.http.fetch(target, 2 * 1024 * 1024, false),
            )
            .await
            {
                Ok(Ok(res)) => Ok((res.status, res.body)),
                Ok(Err(e)) => Err(format!("{address} did not answer: {e}.")),
                Err(_) => Err(timed_out(&address)),
            }
        };
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let mut check = SearxngCheck {
            address: address.clone(),
            ok: false,
            results: 0,
            elapsed_ms,
            slow_engines: Vec::new(),
            problem: None,
        };
        let (status, body) = match fetched {
            Ok(answer) => answer,
            Err(problem) => {
                check.problem = Some(problem);
                return Ok(check);
            }
        };
        if status != 200 {
            check.problem = Some(status_problem(status));
            return Ok(check);
        }
        let Ok(answer) = serde_json::from_slice::<Answer>(&body) else {
            check.problem = Some(format!(
                "Something answers at {address}, but not like SearXNG. Check the address."
            ));
            return Ok(check);
        };
        check.results = answer.results.len();
        check.slow_engines = answer.unresponsive_engines.iter().map(|e| engine(e)).collect();
        check.ok = check.results > 0;
        check.problem = answer_problem(check.results, &check.slow_engines, elapsed_ms);
        if own.is_some() && !check.ok {
            check.problem = Some(
                "SearXNG runs, but its search engines gave nothing. Check that the server can \
                 reach the internet, and try again in a few minutes."
                    .into(),
            );
        }
        Ok(check)
    }
}

/// A local SearXNG, with errors told apart: nothing listening, or too slow.
async fn fetch_local(url: reqwest::Url) -> std::result::Result<(u16, Vec<u8>), String> {
    let address = format!("{}://{}", url.scheme(), url.authority());
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(CHECK_TIMEOUT)
        .connect_timeout(Duration::from_secs(3))
        .user_agent("MBL setup check")
        .build()
        .map_err(|e| e.to_string())?;
    let response =
        client.get(url).header(reqwest::header::ACCEPT, "application/json").send().await.map_err(
            |e| {
                if e.is_timeout() {
                    timed_out(&address)
                } else {
                    format!(
                        "Nothing answers at {address}. Is SearXNG running? Start it with \
                     \"docker compose up -d\" in its folder, and check the port."
                    )
                }
            },
        )?;
    let status = response.status().as_u16();
    let body = response.bytes().await.map_err(|_| timed_out(&address))?;
    if body.len() > 2 * 1024 * 1024 {
        return Err("SearXNG's answer was too large.".into());
    }
    Ok((status, body.to_vec()))
}

fn timed_out(address: &str) -> String {
    format!(
        "{address} took longer than {} seconds. Give SearXNG's engines shorter timeouts \
         (outgoing: request_timeout in settings.yml) and check the container's DNS.",
        CHECK_TIMEOUT.as_secs()
    )
}

fn status_problem(status: u16) -> String {
    match status {
        403 => "SearXNG refused to answer in JSON. Add \"json\" under search: formats: in \
                settings.yml and restart it."
            .into(),
        429 => "SearXNG's bot limiter refused MBL. Set server: limiter: false in settings.yml \
                (it only listens on this machine) and restart it."
            .into(),
        _ => format!("SearXNG answered HTTP {status}. Its log tells why: docker logs mbl-searxng."),
    }
}

/// `["google", "timeout"]` → "google (timeout)".
fn engine(raw: &[serde_json::Value]) -> String {
    let text = |v: Option<&serde_json::Value>| {
        v.and_then(serde_json::Value::as_str).unwrap_or_default().to_owned()
    };
    let name = text(raw.first());
    let why = text(raw.get(1));
    if why.is_empty() { name } else { format!("{name} ({why})") }
}

fn answer_problem(results: usize, slow: &[String], elapsed_ms: u64) -> Option<String> {
    let timeouts = slow.iter().any(|e| e.contains("timeout"));
    if results == 0 && timeouts {
        Some(
            "SearXNG answers, but its search engines timed out. Often the container's DNS is \
             slow: give it dns: [8.8.8.8, 1.1.1.1] in docker-compose.yml, and \
             outgoing: request_timeout: 5.0 in settings.yml."
                .into(),
        )
    } else if results == 0 {
        Some(
            "SearXNG answers, but found nothing. Check that some engines are enabled in \
             settings.yml, and that the server can reach the internet."
                .into(),
        )
    } else if elapsed_ms > 8000 {
        Some(
            "It works, but slowly: MBL waits 8 seconds at most. Shorter engine timeouts \
             (outgoing: request_timeout: 5.0) help."
                .into(),
        )
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn engines_and_problems_read_plainly() {
        let raw: Vec<serde_json::Value> = serde_json::from_str(r#"["google","timeout"]"#).unwrap();
        assert_eq!(engine(&raw), "google (timeout)");
        let slow = vec!["google (timeout)".to_owned()];
        assert!(answer_problem(0, &slow, 6000).unwrap().contains("DNS"));
        assert!(answer_problem(0, &[], 300).unwrap().contains("found nothing"));
        assert!(answer_problem(12, &slow, 9000).unwrap().contains("slowly"));
        assert_eq!(answer_problem(12, &slow, 900), None);
        assert!(status_problem(403).contains("json"));
    }
}
