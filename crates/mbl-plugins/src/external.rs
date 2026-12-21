//! External plugins: a service the admin runs, called with `POST {base}/v1/call`.

use reqwest::header;

use crate::{CallError, Limits, MAX_MESSAGE_BYTES};

/// Where an external plugin lives. The address can be on the LAN: the admin chose it.
#[derive(Debug, Clone)]
pub struct ExternalConfig {
    /// `http(s)://host[:port][/path]`, without a trailing `/v1/call`.
    pub base_url: String,
    /// Sent as `Authorization: Bearer <token>`.
    pub token: String,
}

pub(crate) struct ExternalPlugin {
    url: reqwest::Url,
    token: String,
    client: reqwest::Client,
}

impl ExternalPlugin {
    pub(crate) fn new(config: ExternalConfig, limits: Limits) -> Result<Self, String> {
        let mut url = reqwest::Url::parse(config.base_url.trim())
            .map_err(|_| "the external plugin needs an http(s) URL".to_string())?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(
                "the external plugin needs an http(s) URL without credentials, query or fragment"
                    .into(),
            );
        }
        if config.token.trim().is_empty() || config.token.len() > 4096 {
            return Err("the external plugin needs a token".into());
        }
        let path = format!("{}/v1/call", url.path().trim_end_matches('/'));
        url.set_path(&path);
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(limits.timeout)
            .connect_timeout(limits.timeout.min(std::time::Duration::from_secs(5)))
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION"), " plugin-host"))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { url, token: config.token, client })
    }

    /// Sends one call; `timeout` covers the whole answer and replaces the client's limit.
    pub(crate) async fn call(
        &self,
        body: Vec<u8>,
        timeout: std::time::Duration,
    ) -> Result<Vec<u8>, CallError> {
        let mut response = self
            .client
            .post(self.url.clone())
            .timeout(timeout)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", self.token))
            .body(body)
            .send()
            .await
            .map_err(|e| {
                CallError::Failed(if e.is_timeout() {
                    "the external plugin timed out".into()
                } else {
                    "the external plugin did not respond".into()
                })
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(CallError::Failed(format!("the external plugin answered HTTP {status}")));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| CallError::Failed("the external plugin's answer was cut off".into()))?
        {
            if body.len() + chunk.len() > MAX_MESSAGE_BYTES {
                return Err(CallError::Failed("answer is larger than 4 MiB".into()));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}
