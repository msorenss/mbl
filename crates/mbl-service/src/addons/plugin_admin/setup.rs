//! The WebTV setup guide's plugin steps (admins): add an extractor service by its address and
//! token alone (MBL reads the manifest from the service), and check that it answers.

use std::time::Duration;

use mbl_core::{Actor, Error, Result};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::{AddExternalPlugin, InstalledPlugin, PluginAdminService};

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
        let response = client()?
            .get(join(&url, "/v1/manifest")?)
            .send()
            .await
            .map_err(|_| Error::External(not_running(&address)))?;
        if !response.status().is_success() {
            return Err(Error::External(format!(
                "{address} answered HTTP {} instead of a plugin manifest. Is it MBL's extractor?",
                response.status().as_u16()
            )));
        }
        let body = response.bytes().await.map_err(|_| Error::External(not_running(&address)))?;
        if body.len() > MAX_MANIFEST_BYTES {
            return Err(Error::External(format!("{address} sent a manifest that is too large.")));
        }
        let manifest = String::from_utf8(body.to_vec()).map_err(|_| {
            Error::External(format!("{address} sent something that is not a plugin manifest."))
        })?;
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
        let (_, stored) = self.stored(id).await?.ok_or(Error::NotFound)?;
        let external = stored.external.ok_or_else(|| {
            Error::Validation("This plugin is not a service MBL calls (kind = \"external\")".into())
        })?;
        Ok(check(&external.base_url, &external.token).await)
    }

    async fn token_of(&self, id: &str) -> Result<String> {
        let (_, stored) = self.stored(id).await?.ok_or(Error::NotFound)?;
        Ok(stored.external.map(|e| e.token).unwrap_or_default())
    }
}

/// `/healthz`, then a call with the token: a 401 means the token differs from the service's.
async fn check(address: &str, token: &str) -> ExternalPluginCheck {
    let mut out = ExternalPluginCheck {
        address: address.to_owned(),
        reachable: false,
        token_accepted: false,
        problem: None,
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

    #[tokio::test]
    async fn a_missing_service_is_told_plainly() {
        let check = check("http://127.0.0.1:9", "x").await;
        assert!(!check.reachable);
        assert!(check.problem.unwrap().contains("docker compose up -d"));
    }
}
