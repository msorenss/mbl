//! HTTP for WASM plugins: public HTTPS only, the plugin's `hosts` on every hop, validated and
//! pinned DNS answers, bounded bodies. Shares the public-address rules with online discovery.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

use async_trait::async_trait;
use mbl_core::plugin_api::{HostHttpRequest, HostHttpResponse, host_allowed};
use reqwest::{Method, Url, header};

use crate::online::{public_ip, public_url};

/// [`mbl_plugins::PluginHttp`] on the public internet.
#[derive(Debug, Default)]
pub struct PublicPluginHttp;

#[async_trait]
impl mbl_plugins::PluginHttp for PublicPluginHttp {
    async fn request(
        &self,
        request: HostHttpRequest,
        allowed: &[String],
        max_bytes: usize,
    ) -> Result<HostHttpResponse, String> {
        let method = match request.method.as_str() {
            "GET" => Method::GET,
            "HEAD" => Method::HEAD,
            "POST" => Method::POST,
            _ => return Err("only GET, HEAD and POST are allowed".into()),
        };
        let mut url = checked(&request.url, allowed)?;
        let mut method = method;
        let mut body = request.body;
        for hop in 0..=3 {
            let host = url.host_str().unwrap_or("").to_string();
            let addresses = public_addresses(&host).await?;
            let client = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .referer(false)
                .timeout(Duration::from_secs(10))
                .connect_timeout(Duration::from_secs(4))
                .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION"), " plugin"))
                .resolve_to_addrs(&host, &addresses)
                .build()
                .map_err(|e| e.to_string())?;
            let mut builder = client.request(method.clone(), url.clone());
            for (name, value) in &request.headers {
                builder = builder.header(name.as_str(), value.as_str());
            }
            if let Some(text) = &body {
                builder = builder.body(text.clone());
            }
            let mut response =
                builder.send().await.map_err(|_| format!("{host} did not respond"))?;
            if response.status().is_redirection() {
                if hop == 3 {
                    return Err("too many redirects".into());
                }
                let location = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or("redirect without a destination")?;
                let next = url.join(location).map_err(|_| "invalid redirect".to_string())?;
                url = checked(next.as_str(), allowed)?;
                // 303 (and 301/302 for POST, as browsers do) continue as GET without a body.
                if response.status().as_u16() == 303
                    || (method == Method::POST && matches!(response.status().as_u16(), 301 | 302))
                {
                    method = Method::GET;
                    body = None;
                }
                continue;
            }
            let status = response.status().as_u16();
            let headers: BTreeMap<String, String> = response
                .headers()
                .iter()
                .filter(|(name, _)| name.as_str() != "set-cookie")
                .filter_map(|(name, value)| {
                    value.to_str().ok().map(|v| (name.as_str().to_string(), v.to_string()))
                })
                .collect();
            let mut bytes = Vec::new();
            while let Some(chunk) =
                response.chunk().await.map_err(|_| "the transfer failed".to_string())?
            {
                if bytes.len() + chunk.len() > max_bytes {
                    return Err(format!("the response is larger than {max_bytes} bytes"));
                }
                bytes.extend_from_slice(&chunk);
            }
            return Ok(HostHttpResponse {
                status,
                headers,
                body: String::from_utf8_lossy(&bytes).into_owned(),
                url: url.to_string(),
            });
        }
        Err("too many redirects".into())
    }

    async fn download(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        public_download(url, max_bytes).await
    }
}

/// Resolve `host` and require every answer to be a public address.
async fn public_addresses(host: &str) -> Result<Vec<SocketAddr>, String> {
    let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host, 443))
        .await
        .map_err(|_| format!("{host} could not be resolved"))?
        .take(17)
        .collect();
    if addresses.is_empty() || addresses.len() > 16 || addresses.iter().any(|a| !public_ip(a.ip()))
    {
        return Err(format!("{host} resolves to a private or reserved address"));
    }
    Ok(addresses)
}

/// GET a public `https` URL (any public host, redirects re-checked), at most `max_bytes`.
pub(crate) async fn public_download(raw: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut url = public_url(raw).map_err(|e| e.to_string())?;
    for hop in 0..=5 {
        if url.scheme() != "https" {
            return Err("only https URLs are allowed".into());
        }
        let host = url.host_str().unwrap_or("").to_string();
        let addresses = public_addresses(&host).await?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .timeout(Duration::from_secs(60))
            .connect_timeout(Duration::from_secs(5))
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION"), " plugin-install"))
            .resolve_to_addrs(&host, &addresses)
            .build()
            .map_err(|e| e.to_string())?;
        let mut response =
            client.get(url.clone()).send().await.map_err(|_| format!("{host} did not respond"))?;
        if response.status().is_redirection() {
            if hop == 5 {
                return Err("too many redirects".into());
            }
            let location = response
                .headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or("redirect without a destination")?;
            let next = url.join(location).map_err(|_| "invalid redirect".to_string())?;
            url = public_url(next.as_str()).map_err(|e| e.to_string())?;
            continue;
        }
        if !response.status().is_success() {
            return Err(format!("{host} answered HTTP {}", response.status()));
        }
        if response.content_length().is_some_and(|n| n > max_bytes as u64) {
            return Err(format!("the file is larger than {max_bytes} bytes"));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) =
            response.chunk().await.map_err(|_| "the transfer failed".to_string())?
        {
            if bytes.len() + chunk.len() > max_bytes {
                return Err(format!("the file is larger than {max_bytes} bytes"));
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok(bytes);
    }
    Err("too many redirects".into())
}

/// A public `https` URL on the default port whose host the plugin declared.
fn checked(raw: &str, allowed: &[String]) -> Result<Url, String> {
    let url = public_url(raw).map_err(|e| e.to_string())?;
    if url.scheme() != "https" {
        return Err("only https URLs are allowed".into());
    }
    let host = url.host_str().unwrap_or("");
    if !host_allowed(allowed, host) {
        return Err(format!("{host} is not in the plugin's hosts"));
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mbl_plugins::PluginHttp;

    fn get(url: &str) -> HostHttpRequest {
        HostHttpRequest {
            method: "GET".into(),
            url: url.into(),
            headers: BTreeMap::new(),
            body: None,
        }
    }

    #[tokio::test]
    async fn private_and_undeclared_destinations_are_refused_before_any_request() {
        let hosts = vec!["api.example.com".to_string()];
        for (url, why) in [
            ("https://127.0.0.1/", "Private"),
            ("https://localhost/", "public internet hostname"),
            ("https://evil.example.org/", "not in the plugin's hosts"),
            ("http://api.example.com/", "only https"),
            ("https://api.example.com:8443/", "custom ports"),
        ] {
            let err = PublicPluginHttp.request(get(url), &hosts, 1024).await.unwrap_err();
            assert!(err.contains(why), "{url}: {err}");
        }
        let err = PublicPluginHttp
            .request(
                HostHttpRequest { method: "PUT".into(), ..get("https://api.example.com/") },
                &hosts,
                1024,
            )
            .await
            .unwrap_err();
        assert!(err.contains("GET, HEAD and POST"));
    }
}
