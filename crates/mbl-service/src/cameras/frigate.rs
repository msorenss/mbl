//! Reads from Frigate: cameras, stills, events and recordings. Nothing here changes anything there.
use axum::body::Bytes;
use mbl_core::{Error, Result};
use reqwest::{StatusCode, Url};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// How long the list of cameras is kept, and how long a failure is.
const CAMERAS_KEPT: Duration = Duration::from_secs(60);
const FAILURE_KEPT: Duration = Duration::from_secs(10);
/// Frigate counts failed sign-ins and shuts the address out for a while after a few.
const REFUSED_KEPT: Duration = Duration::from_secs(60);
const LARGEST_ANSWER: usize = 16 * 1024 * 1024;

/// A name and a password. Printing it, in a log for example, leaves the password out.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Login {
    pub user: String,
    pub password: String,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Connection {
    pub url: Url,
    /// None for Frigate's port without sign-in.
    pub login: Option<Login>,
    /// `rtsp://host:port`, where the cameras' streams are.
    pub streams: Url,
    /// None when the streams are open to everyone who reaches them.
    pub streams_login: Option<Login>,
    pub allow_self_signed: bool,
}

/// A camera as Frigate describes it. The stream names stay on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct KnownCamera {
    pub id: String,
    pub name: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub main: Option<String>,
    pub small: Option<String>,
}

#[derive(Debug, Clone)]
enum SignIn {
    Token(String),
    Refused(Instant),
}

type Cameras = std::result::Result<Arc<Vec<KnownCamera>>, String>;

#[derive(Debug, Clone)]
pub(super) struct Frigate {
    http: reqwest::Client,
    /// For a certificate Frigate made itself, when the administrator allows it.
    http_unverified: reqwest::Client,
    sign_in: Arc<Mutex<Option<(Connection, SignIn)>>>,
    cameras: Arc<Mutex<Option<(Connection, Instant, Cameras)>>>,
}

fn client(unverified: bool) -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(4))
        .read_timeout(Duration::from_secs(15))
        // A redirect could take the sign-in to another machine.
        .redirect(reqwest::redirect::Policy::none())
        .tls_danger_accept_invalid_certs(unverified)
        .build()
        .unwrap_or_default()
}

impl Frigate {
    pub fn new() -> Self {
        Self {
            http: client(false),
            http_unverified: client(true),
            sign_in: Arc::default(),
            cameras: Arc::default(),
        }
    }

    fn client(&self, to: &Connection) -> &reqwest::Client {
        if to.allow_self_signed { &self.http_unverified } else { &self.http }
    }

    /// Forgets the sign-in and the cameras, after the settings changed.
    pub async fn forget(&self) {
        *self.sign_in.lock().await = None;
        *self.cameras.lock().await = None;
    }

    async fn token(&self, to: &Connection, stale: Option<&str>) -> Result<Option<String>> {
        let Some(Login { user, password }) = &to.login else { return Ok(None) };
        // Held while signing in, so that many pictures at once sign in only once.
        let mut kept = self.sign_in.lock().await;
        if let Some((connection, state)) = kept.as_ref()
            && connection == to
        {
            match state {
                SignIn::Token(token) if stale != Some(token) => return Ok(Some(token.clone())),
                SignIn::Refused(at) if at.elapsed() < REFUSED_KEPT => return Err(refused()),
                _ => {}
            }
        }
        let answer = self
            .client(to)
            .post(address(to, &["api", "login"])?)
            .json(&json!({ "user": user, "password": password }))
            .send()
            .await
            .map_err(unreachable)?;
        let status = answer.status();
        if status == StatusCode::TOO_MANY_REQUESTS
            || status == StatusCode::UNAUTHORIZED
            || status == StatusCode::FORBIDDEN
            || status == StatusCode::BAD_REQUEST
        {
            *kept = Some((to.clone(), SignIn::Refused(Instant::now())));
            return Err(refused());
        }
        if !status.is_success() {
            return Err(Error::External(format!("Frigate answered {status} when signing in")));
        }
        // The cookie's name can be changed in Frigate; its value is always a JSON Web Token.
        let token = answer
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|cookie| cookie.to_str().ok()?.split(';').next()?.split_once('='))
            .map(|(_, value)| value.trim().trim_matches('"').to_owned())
            .find(|value| value.split('.').count() == 3 && value.len() > 20)
            .ok_or_else(|| Error::External("Frigate's sign-in gave no token".into()))?;
        *kept = Some((to.clone(), SignIn::Token(token.clone())));
        Ok(Some(token))
    }

    /// Fetches one address, signing in when needed.
    pub async fn get(
        &self,
        to: &Connection,
        path: &[&str],
        query: &[(&str, String)],
    ) -> Result<reqwest::Response> {
        let mut token = self.token(to, None).await?;
        for last in [false, true] {
            let mut request = self.client(to).get(address(to, path)?).query(query);
            if let Some(token) = &token {
                request = request.bearer_auth(token);
            }
            let answer = request.send().await.map_err(unreachable)?;
            match answer.status() {
                status if status.is_success() => return Ok(answer),
                StatusCode::UNAUTHORIZED if !last && token.is_some() => {
                    // The token ran out, or Frigate was started again.
                    token = self.token(to, token.as_deref()).await?;
                }
                StatusCode::UNAUTHORIZED if to.login.is_none() => {
                    return Err(Error::External(
                        "Frigate asks for a user name and a password".into(),
                    ));
                }
                StatusCode::UNAUTHORIZED => return Err(refused()),
                StatusCode::FORBIDDEN => {
                    return Err(Error::External(
                        "MBL's account in Frigate may not see this".into(),
                    ));
                }
                StatusCode::NOT_FOUND => return Err(Error::NotFound),
                status => return Err(Error::External(format!("Frigate answered {status}"))),
            }
        }
        Err(refused())
    }

    pub async fn bytes(
        &self,
        to: &Connection,
        path: &[&str],
        query: &[(&str, String)],
    ) -> Result<Bytes> {
        let mut answer = self.get(to, path, query).await?;
        let mut bytes = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(unreachable)? {
            if bytes.len() + chunk.len() > LARGEST_ANSWER {
                return Err(Error::External("Frigate's answer was too large".into()));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes.into())
    }

    pub async fn json(
        &self,
        to: &Connection,
        path: &[&str],
        query: &[(&str, String)],
    ) -> Result<Value> {
        serde_json::from_slice(&self.bytes(to, path, query).await?)
            .map_err(|_| Error::External("This address does not answer like Frigate".into()))
    }

    pub async fn version(&self, to: &Connection) -> Result<String> {
        let bytes = self.bytes(to, &["api", "version"], &[]).await?;
        let text = String::from_utf8_lossy(&bytes).trim().trim_matches('"').to_owned();
        let plausible = text.starts_with(|c: char| c.is_ascii_digit())
            && text.len() < 40
            && text.chars().all(|c| c.is_ascii_alphanumeric() || ".-_+".contains(c));
        plausible
            .then_some(text)
            .ok_or_else(|| Error::External("This address does not answer like Frigate".into()))
    }

    /// The cameras that are turned on. Kept for a minute, a failure for some seconds.
    pub async fn cameras(&self, to: &Connection) -> Result<Arc<Vec<KnownCamera>>> {
        let mut kept = self.cameras.lock().await;
        if let Some((connection, at, cameras)) = kept.as_ref()
            && connection == to
            && at.elapsed() < if cameras.is_ok() { CAMERAS_KEPT } else { FAILURE_KEPT }
        {
            return cameras.clone().map_err(Error::External);
        }
        let read = self.json(to, &["api", "config"], &[]).await.map(|c| Arc::new(cameras_of(&c)));
        let result = match read {
            Ok(cameras) => Ok(cameras),
            Err(Error::External(message)) => Err(message),
            Err(_) => Err("This address does not answer like Frigate".to_owned()),
        };
        *kept = Some((to.clone(), Instant::now(), result.clone()));
        result.map_err(Error::External)
    }
}

fn refused() -> Error {
    Error::External("Frigate did not accept the user name and the password".into())
}

fn unreachable(error: reqwest::Error) -> Error {
    // Without the address: people who may only watch see this too.
    tracing::debug!(error = %error.without_url(), "Frigate did not answer");
    Error::External("Frigate does not answer".into())
}

/// An address under Frigate's, each part escaped.
fn address(to: &Connection, path: &[&str]) -> Result<Url> {
    let mut url = to.url.clone();
    url.path_segments_mut()
        .map_err(|()| Error::Validation("The address must start with http:// or https://".into()))?
        .pop_if_empty()
        .extend(path);
    Ok(url)
}

/// The cameras in Frigate's configuration, in the order its own page shows them.
fn cameras_of(config: &Value) -> Vec<KnownCamera> {
    let restreamed = config["go2rtc"]["streams"].as_object();
    let has = |name: &str| restreamed.is_some_and(|streams| streams.contains_key(name));
    let mut cameras: Vec<(i64, KnownCamera)> = config["cameras"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, camera)| camera["enabled"].as_bool() != Some(false))
        .map(|(id, camera)| {
            // 0.16 and later name several streams, earlier versions one.
            let mut streams: Vec<(String, String)> = camera["live"]["streams"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(label, name)| Some((label.clone(), name.as_str()?.to_owned())))
                .collect();
            if let Some(name) = camera["live"]["stream_name"].as_str() {
                streams.push((String::new(), name.to_owned()));
            }
            streams.retain(|(_, name)| has(name));
            let is_small = |(label, name): &&(String, String)| {
                [label, name].iter().any(|text| {
                    text.to_lowercase()
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|word| matches!(word, "sub" | "low" | "small" | "sd"))
                })
            };
            let small = streams.iter().find(is_small).map(|(_, name)| name.clone());
            let main = streams
                .iter()
                .find(|(_, name)| name == id)
                .or_else(|| streams.iter().find(|stream| !is_small(stream)))
                .or(streams.first())
                .map(|(_, name)| name.clone());
            let size = |field: &str| {
                camera["detect"][field]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n > 0)
            };
            let name = camera["friendly_name"]
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map_or_else(|| id.replace('_', " "), str::to_owned);
            (
                camera["ui"]["order"].as_i64().unwrap_or(0),
                KnownCamera {
                    small: small.filter(|name| Some(name) != main.as_ref()),
                    main,
                    id: id.clone(),
                    name,
                    width: size("width"),
                    height: size("height"),
                },
            )
        })
        .collect();
    cameras.sort_by_key(|(order, _)| *order);
    cameras.into_iter().map(|(_, camera)| camera).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn cameras_come_with_the_streams_that_exist() {
        let cameras = cameras_of(&json!({
            "go2rtc": { "streams": { "Yard": [], "Yard_sub": [], "old": [] } },
            "cameras": {
                "Yard": { "enabled": true, "friendly_name": "The yard", "ui": { "order": 2 },
                    "detect": { "width": 640, "height": 360 },
                    "live": { "streams": { "Main": "Yard", "Sub": "Yard_sub" } } },
                "front_door": { "live": { "stream_name": "old" }, "ui": { "order": 1 } },
                // Frigate fills in the camera's own name even when nothing sends that stream.
                "garage": { "live": { "streams": { "garage": "garage" } }, "ui": { "order": 3 } },
                "off": { "enabled": false }
            }
        }));
        assert_eq!(
            cameras.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["front door", "The yard", "garage"]
        );
        assert_eq!(cameras[0].main.as_deref(), Some("old"));
        assert_eq!(cameras[1].main.as_deref(), Some("Yard"));
        assert_eq!(cameras[1].small.as_deref(), Some("Yard_sub"));
        assert_eq!((cameras[1].width, cameras[1].height), (Some(640), Some(360)));
        assert_eq!((&cameras[2].main, &cameras[2].small), (&None, &None));
    }

    #[test]
    fn a_login_is_printed_without_what_is_in_it() {
        let login = Login { user: "viewer".into(), password: "secret".into() };
        assert_eq!(format!("{login:?}"), "Login { .. }");
    }

    #[test]
    fn addresses_keep_what_is_before_the_path_and_escape_names() {
        let to = Connection {
            url: "http://home/frigate/".parse().unwrap(),
            login: None,
            streams: "rtsp://home:8554".parse().unwrap(),
            streams_login: None,
            allow_self_signed: false,
        };
        assert_eq!(
            address(&to, &["api", "a/../b", "latest.jpg"]).unwrap().as_str(),
            "http://home/frigate/api/a%2F..%2Fb/latest.jpg"
        );
    }
}
