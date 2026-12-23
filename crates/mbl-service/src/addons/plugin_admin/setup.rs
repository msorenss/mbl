//! The WebTV setup guide's plugin steps (admins): add an extractor service by its address and
//! token alone (MBL reads the manifest from the service), and check that it answers.

use std::time::Duration;

use mbl_core::{Actor, Error, Result};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use mbl_core::plugin_api::PluginManifestV1;

use super::{AddExternalPlugin, InstalledPlugin, PluginAdminService};

/// The yt-dlp extractor as this MBL knows it. An old one in a container the admin runs is only
/// told about; one that MBL runs itself is always this version.
pub(super) const YTDLP_MANIFEST: &str =
    include_str!("../../../../../plugins/ytdlp-extractor/mbl-plugin.toml");

/// An external plugin service to add: its address and the token it was started with.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConnectExternalPlugin {
    pub base_url: String,
    pub token: String,
}

/// Whether an external plugin's service answers, and takes MBL's token.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExternalPluginCheck {
    pub address: String,
    pub reachable: bool,
    pub token_accepted: bool,
    /// What is wrong, in plain words.
    pub problem: Option<String>,
    /// The version the service says it is.
    pub version: Option<String>,
    /// The newest version this MBL knows, for a plugin of MBL's own.
    pub latest_version: Option<String>,
    /// The service is older than `latest_version`: its container is to be updated.
    pub update_available: bool,
    /// The service had been updated, and MBL took over its new version and settings.
    pub manifest_changed: bool,
}

/// The newest version MBL knows of its own external plugins.
fn latest_version(id: &str) -> Option<String> {
    let known = PluginManifestV1::from_toml(YTDLP_MANIFEST).ok()?;
    (known.id == id).then_some(known.version)
}

fn is_older(version: &str, latest: &str) -> bool {
    let key = |v: &str| -> Vec<u64> { v.split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    key(version) < key(latest)
}

const MAX_MANIFEST_BYTES: usize = 64 * 1024;

fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .connect_timeout(Duration::from_secs(3))
        .user_agent("MBL setup check")
        .build()
        .map_err(Error::internal)
}

/// `http(s)://host[:port]` without a path, query or credentials.
fn base(raw: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| invalid(raw))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
    {
        return Err(invalid(raw));
    }
    Ok(url)
}

fn invalid(raw: &str) -> Error {
    Error::Validation(format!(
        "\"{}\" is not a service address like http://127.0.0.1:8790",
        raw.trim()
    ))
}

fn not_running(address: &str) -> String {
    format!(
        "Nothing answers at {address}. Is the container running? Start it with \
         \"docker compose up -d\" in its folder, then check with \"docker ps\"."
    )
}

fn join(url: &reqwest::Url, path: &str) -> Result<reqwest::Url> {
    let mut url = url.clone();
    url.set_path(&format!("{}{path}", url.path().trim_end_matches('/')));
    Ok(url)
}

impl PluginAdminService {
    /// Adds the external plugin at `base_url`: its manifest comes from the service itself.
    pub async fn connect_external(
        &self,
        actor: &Actor,
        request: ConnectExternalPlugin,
    ) -> Result<InstalledPlugin> {
        actor.require_admin()?;
        let token = request.token.trim().to_owned();
        if token.len() < 16 {
            return Err(Error::Validation(
                "The token is too short: use the one in the service's .env file".into(),
            ));
        }
        let url = base(&request.base_url)?;
        let address = url.as_str().trim_end_matches('/').to_owned();
        let manifest = fetch_manifest(&url).await?;
        let added = self
            .add_external(actor, AddExternalPlugin { manifest, base_url: address.clone(), token })
            .await?;
        let check = check(&address, &self.token_of(&added.manifest.id).await?).await;
        if let Some(problem) = check.problem {
            return Err(Error::External(format!("Added, but: {problem}")));
        }
        Ok(added)
    }

    /// Checks that an added external plugin's service answers and takes its token.
    pub async fn check_external(&self, actor: &Actor, id: &str) -> Result<ExternalPluginCheck> {
        actor.require_admin()?;
        let (enabled, mut stored) = self.stored(id).await?.ok_or(Error::NotFound)?;
        if stored.managed {
            let running = self.host().status().await.iter().any(|s| s.manifest.id == id);
            return Ok(ExternalPluginCheck {
                address: String::new(),
                reachable: running,
                token_accepted: running,
                problem: (!running).then(|| "The YouTube program is not running.".into()),
                version: latest_version(id),
                latest_version: latest_version(id),
                update_available: false,
                manifest_changed: false,
            });
        }
        let mut external = stored.external.take().ok_or_else(|| {
            Error::Validation("This plugin is not a service MBL calls (kind = \"external\")".into())
        })?;
        let mut out = check(&external.base_url, &external.token).await;
        if !out.token_accepted {
            return Ok(out);
        }
        // An older service may not tell its manifest: then its version stays unknown.
        let Ok(text) = fetch_manifest(&base(&external.base_url)?).await else { return Ok(out) };
        let Ok(manifest) = PluginManifestV1::from_toml(&text) else { return Ok(out) };
        if manifest.id != id {
            return Ok(out);
        }
        out.latest_version = latest_version(id);
        out.update_available =
            out.latest_version.as_deref().is_some_and(|latest| is_older(&manifest.version, latest));
        out.version = Some(manifest.version.clone());
        if text == external.manifest {
            return Ok(out);
        }
        if !stored.approved.as_ref().is_some_and(|approved| approved.covers(&manifest)) {
            out.problem = Some(
                "The service was updated and asks for more than you approved. Add the plugin \
                 again to approve it."
                    .into(),
            );
            return Ok(out);
        }
        // What was approved stays as it is: the new manifest asks for no more.
        external.manifest = text;
        if enabled {
            self.register_external(&external).await.map_err(Error::Validation)?;
        }
        stored.external = Some(external);
        self.save(id, &manifest.name, enabled, &stored).await?;
        out.manifest_changed = true;
        Ok(out)
    }

    async fn token_of(&self, id: &str) -> Result<String> {
        let (_, stored) = self.stored(id).await?.ok_or(Error::NotFound)?;
        Ok(stored.external.map(|e| e.token).unwrap_or_default())
    }
}

/// The service's own `mbl-plugin.toml`.
async fn fetch_manifest(url: &reqwest::Url) -> Result<String> {
    let address = url.as_str().trim_end_matches('/');
    let response = client()?
        .get(join(url, "/v1/manifest")?)
        .send()
        .await
        .map_err(|_| Error::External(not_running(address)))?;
    if !response.status().is_success() {
        return Err(Error::External(format!(
            "{address} answered HTTP {} instead of a plugin manifest. Is it MBL's extractor?",
            response.status().as_u16()
        )));
    }
    let body = response.bytes().await.map_err(|_| Error::External(not_running(address)))?;
    if body.len() > MAX_MANIFEST_BYTES {
        return Err(Error::External(format!("{address} sent a manifest that is too large.")));
    }
    String::from_utf8(body.to_vec()).map_err(|_| {
        Error::External(format!("{address} sent something that is not a plugin manifest."))
    })
}

/// `/healthz`, then a call with the token: a 401 means the token differs from the service's.
async fn check(address: &str, token: &str) -> ExternalPluginCheck {
    let mut out = ExternalPluginCheck {
        address: address.to_owned(),
        reachable: false,
        token_accepted: false,
        problem: None,
        version: None,
        latest_version: None,
        update_available: false,
        manifest_changed: false,
    };
    let (Ok(client), Ok(url)) = (client(), base(address)) else {
        out.problem = Some(format!("{address} is not a valid address."));
        return out;
    };
    let health = match join(&url, "/healthz") {
        Ok(u) => client.get(u).send().await,
        Err(_) => {
            out.problem = Some(format!("{address} is not a valid address."));
            return out;
        }
    };
    if health.is_err() {
        out.problem = Some(not_running(address));
        return out;
    }
    out.reachable = true;
    let call = match join(&url, "/v1/call") {
        Ok(u) => {
            client
                .post(u)
                .bearer_auth(token)
                .json(&serde_json::json!({ "abi": 1, "capability": "setup.check" }))
                .send()
                .await
        }
        Err(_) => {
            out.problem = Some(format!("{address} is not a valid address."));
            return out;
        }
    };
    match call {
        Ok(res) if res.status().as_u16() == 401 => {
            out.problem = Some(
                "The service refused MBL's token. The token in the service's .env file and the \
                 one in MBL must be the same: add the plugin again with the .env token, or \
                 restart the container after changing .env."
                    .into(),
            );
        }
        Ok(_) => out.token_accepted = true,
        Err(_) => out.problem = Some(not_running(address)),
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_plain_service_addresses_are_taken() {
        assert!(base("http://127.0.0.1:8790").is_ok());
        assert!(base(" https://ytdlp.lan/ ").is_ok());
        assert!(base("ftp://x").is_err());
        assert!(base("http://a:b@x").is_err());
        assert!(base("http://x/?q=1").is_err());
        assert_eq!(
            join(&base("http://127.0.0.1:8790/").unwrap(), "/v1/manifest").unwrap().as_str(),
            "http://127.0.0.1:8790/v1/manifest"
        );
    }

    #[test]
    fn an_old_extractor_is_noticed() {
        let latest = latest_version("se.mbl.ytdlp").unwrap();
        assert!(is_older("0.4.0", &latest));
        assert!(!is_older(&latest, &latest));
        assert!(is_older("0.9.0", "0.10.0"));
        assert!(!is_older("1.0.0", "0.10.0"));
        assert_eq!(latest_version("com.example.other"), None);
    }

    #[tokio::test]
    async fn a_missing_service_is_told_plainly() {
        let check = check("http://127.0.0.1:9", "x").await;
        assert!(!check.reachable);
        assert!(check.problem.unwrap().contains("docker compose up -d"));
    }
}
