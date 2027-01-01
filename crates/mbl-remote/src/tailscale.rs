//! Tailscale LocalAPI client (M6.6).
//!
//! Connects to `tailscaled` over a Unix domain socket (`/var/run/tailscale/tailscaled.sock` on Linux)
//! or Windows named pipe to inspect:
//! - Local tailnet IPs and MagicDNS FQDN
//! - Backend state (Running, Stopped, NeedsLogin)
//! - Active peers and their direct vs DERP-relayed connection status
//! - Whois user identity mapping for peer IPs

use mbl_core::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;
use utoipa::ToSchema;

pub const DEFAULT_LINUX_SOCKET: &str = "/var/run/tailscale/tailscaled.sock";
pub const DEFAULT_WINDOWS_PIPE: &str =
    r"\\.\pipe\ProtectedPrefix\Administrators\Tailscale\tailscaled";
/// Another socket or pipe, for a `tailscaled` that listens somewhere else.
pub const SOCKET_ENV: &str = "MBL_TAILSCALE_SOCKET";

/// Current status of the Tailscale node on the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleStatus {
    pub backend_state: String,
    pub magic_dns_name: Option<String>,
    pub tailnet_ips: Vec<String>,
    pub peers: Vec<TailscalePeer>,
}

/// How far the Tailscale service on this machine has come, for setting it up from MBL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TailscaleDaemon {
    /// `NoState`, `NeedsLogin`, `NeedsMachineAuth`, `Stopped`, `Starting` or `Running`.
    pub state: String,
    /// Where someone signs this machine in, while it waits for that.
    pub auth_url: Option<String>,
    pub name: Option<String>,
    /// The tailnet lets this machine have HTTPS certificates.
    pub https: bool,
    /// The tailnet gives its machines names, which the certificates need.
    pub magic_dns: bool,
    /// Runs also when nobody is signed in to Windows ("Run unattended").
    pub unattended: bool,
}

/// A peer on the tailnet and whether the connection is direct or relayed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TailscalePeer {
    pub host_name: String,
    pub tailnet_ips: Vec<String>,
    pub os: String,
    pub cur_addr: Option<String>,
    pub relay: Option<String>,
    pub is_direct: bool,
}

/// Resolved identity of a tailnet caller from LocalAPI `whois`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleWhois {
    pub login_name: String,
    pub display_name: String,
    pub node_name: String,
    pub node_ips: Vec<String>,
    pub caps: Vec<String>,
    /// A machine with a tag belongs to no person (`tagged-devices`).
    #[serde(default)]
    pub is_tagged: bool,
}

/// Abstract transport to allow live Unix socket / Named pipe or mock in tests.
#[async_trait::async_trait]
pub trait TailscaleTransport: Send + Sync {
    async fn request(&self, path_and_query: &str) -> Result<String>;

    /// Any method, with optional `If-Match` and JSON body; returns the body and the `Etag`.
    async fn send(
        &self,
        method: &str,
        path_and_query: &str,
        if_match: Option<&str>,
        body: Option<&str>,
    ) -> Result<(String, Option<String>)> {
        if method == "GET" && if_match.is_none() && body.is_none() {
            return Ok((self.request(path_and_query).await?, None));
        }
        Err(Error::Unavailable("this Tailscale connection cannot change settings".into()))
    }
}

/// Tailscale LocalAPI client.
#[derive(Clone)]
pub struct TailscaleClient {
    transport: Arc<dyn TailscaleTransport>,
}

impl std::fmt::Debug for TailscaleClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TailscaleClient").finish()
    }
}

impl TailscaleClient {
    pub fn new(transport: Arc<dyn TailscaleTransport>) -> Self {
        Self { transport }
    }

    /// Construct a client using the host's default platform socket path.
    pub fn from_platform_default() -> Self {
        if let Some(path) = std::env::var_os(SOCKET_ENV).filter(|p| !p.is_empty()) {
            return Self::from_socket_path(path);
        }
        #[cfg(windows)]
        let path = PathBuf::from(DEFAULT_WINDOWS_PIPE);
        #[cfg(not(windows))]
        let path = PathBuf::from(DEFAULT_LINUX_SOCKET);

        Self::from_socket_path(path)
    }

    pub fn from_socket_path(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        Self { transport: Arc::new(LocalSocketTransport { path }) }
    }

    /// Fetch Tailscale daemon status (`/localapi/v0/status`).
    pub async fn get_status(&self) -> Result<TailscaleStatus> {
        let json_str = self.transport.request("/localapi/v0/status").await?;
        parse_tailscale_status(&json_str)
    }

    pub async fn daemon(&self) -> Result<TailscaleDaemon> {
        let v: serde_json::Value =
            serde_json::from_str(&self.transport.request("/localapi/v0/status").await?)
                .map_err(Error::internal)?;
        let (prefs, _) = self.transport.send("GET", "/localapi/v0/prefs", None, None).await?;
        let prefs: serde_json::Value = serde_json::from_str(&prefs).map_err(Error::internal)?;
        Ok(TailscaleDaemon {
            state: text(&v["BackendState"]).unwrap_or_else(|| "NoState".into()),
            // It goes to a browser.
            auth_url: text(&v["AuthURL"]).filter(|url| url.starts_with("https://")),
            name: text(&v["Self"]["DNSName"]).map(|s| s.trim_end_matches('.').to_owned()),
            https: v["CertDomains"].as_array().is_some_and(|d| !d.is_empty()),
            magic_dns: v["CurrentTailnet"]["MagicDNSEnabled"].as_bool() == Some(true),
            unattended: prefs["ForceDaemon"].as_bool() == Some(true),
        })
    }

    /// Lets Tailscale run, also without anyone signed in to Windows, and asks for a sign-in
    /// address when the machine is in no tailnet yet. What it runs with is otherwise kept.
    pub async fn start(&self, unattended: bool) -> Result<()> {
        let mut prefs = serde_json::json!({ "WantRunning": true, "WantRunningSet": true });
        if unattended {
            prefs["ForceDaemon"] = true.into();
            prefs["ForceDaemonSet"] = true.into();
        }
        let before = self.daemon().await?;
        self.transport.send("PATCH", "/localapi/v0/prefs", None, Some(&prefs.to_string())).await?;
        if before.state == "NoState" {
            self.transport.send("POST", "/localapi/v0/start", None, Some("{}")).await?;
        }
        if matches!(before.state.as_str(), "NoState" | "NeedsLogin") {
            self.transport.send("POST", "/localapi/v0/login-interactive", None, Some("")).await?;
        }
        Ok(())
    }

    /// Fetch a Let's Encrypt certificate for this node's MagicDNS name (`/localapi/v0/cert`).
    ///
    /// Returns the private key and certificate chain as PEM text (`type=pair`).
    pub async fn fetch_cert_pair(&self, domain: &str) -> Result<String> {
        if domain.is_empty()
            || !domain.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        {
            return Err(Error::Validation("invalid Tailscale domain name".into()));
        }
        self.transport.request(&format!("/localapi/v0/cert/{domain}?type=pair")).await
    }

    /// Capabilities of this node (`Self.CapMap` keys and `Self.Capabilities`), e.g. whether the
    /// tailnet lets it use HTTPS certificates and Funnel.
    pub async fn self_capabilities(&self) -> Result<Vec<String>> {
        let json_str = self.transport.request("/localapi/v0/status").await?;
        let v: serde_json::Value = serde_json::from_str(&json_str).map_err(Error::internal)?;
        let mut caps: Vec<String> = v["Self"]["CapMap"]
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        if let Some(list) = v["Self"]["Capabilities"].as_array() {
            caps.extend(list.iter().filter_map(|c| c.as_str().map(str::to_string)));
        }
        caps.sort();
        caps.dedup();
        Ok(caps)
    }

    /// The Serve/Funnel configuration (`/localapi/v0/serve-config`) and its ETag.
    pub async fn serve_config(&self) -> Result<(serde_json::Value, Option<String>)> {
        let (body, etag) =
            self.transport.send("GET", "/localapi/v0/serve-config", None, None).await?;
        let value = if body.trim().is_empty() || body.trim() == "null" {
            serde_json::json!({})
        } else {
            serde_json::from_str(&body).map_err(Error::internal)?
        };
        Ok((value, etag))
    }

    /// Replaces the Serve/Funnel configuration; `etag` guards against a change in between.
    pub async fn set_serve_config(
        &self,
        config: &serde_json::Value,
        etag: Option<&str>,
    ) -> Result<()> {
        let body = serde_json::to_string(config).map_err(Error::internal)?;
        self.transport.send("POST", "/localapi/v0/serve-config", etag, Some(&body)).await?;
        Ok(())
    }

    /// Look up the identity of a peer IP address (`/localapi/v0/whois?addr=...`).
    pub async fn whois(&self, peer_addr: &str) -> Result<TailscaleWhois> {
        let query = format!("/localapi/v0/whois?addr={peer_addr}");
        let json_str = self.transport.request(&query).await?;
        parse_tailscale_whois(&json_str)
    }
}

/// Real Unix domain socket transport.
struct LocalSocketTransport {
    path: PathBuf,
}

/// Upper bound for one LocalAPI exchange.
fn request_timeout(path_and_query: &str) -> std::time::Duration {
    // Issuing a certificate can take about a minute; everything else is answered at once.
    let slow = path_and_query.starts_with("/localapi/v0/cert/");
    std::time::Duration::from_secs(if slow { 120 } else { 10 })
}
/// LocalAPI responses are small; refuse to buffer anything unreasonable.
const MAX_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;

fn local_api_request(
    method: &str,
    path_and_query: &str,
    if_match: Option<&str>,
    body: Option<&str>,
) -> String {
    let mut head = format!(
        "{method} {path_and_query} HTTP/1.1\r\nHost: local-tailscaled.sock\r\nSec-Tailscale: localapi\r\nConnection: close\r\n"
    );
    if let Some(tag) = if_match.filter(|t| !t.contains(['\r', '\n'])) {
        head.push_str(&format!("If-Match: {tag}\r\n"));
    }
    if let Some(body) = body {
        head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ));
    } else {
        head.push_str("\r\n");
    }
    head
}

async fn exchange<S>(
    mut stream: S,
    method: &str,
    path_and_query: &str,
    if_match: Option<&str>,
    body: Option<&str>,
) -> Result<(String, Option<String>)>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    stream
        .write_all(local_api_request(method, path_and_query, if_match, body).as_bytes())
        .await
        .map_err(|e| Error::Unavailable(format!("Tailscale request failed: {e}")))?;
    let mut response = Vec::new();
    match stream.take(MAX_RESPONSE_BYTES).read_to_end(&mut response).await {
        Ok(_) => {}
        // How a Windows named pipe says that the other side is done (109 and 233). An answer that
        // was cut off is found by its length.
        Err(e) if !response.is_empty() && matches!(e.raw_os_error(), Some(109 | 233)) => {}
        Err(e) => return Err(Error::Unavailable(format!("Tailscale response failed: {e}"))),
    }
    let etag = header_value(&response, "etag");
    Ok((parse_http_response(&response)?, etag))
}

/// A header of a raw HTTP response, if present.
fn header_value(raw: &[u8], name: &str) -> Option<String> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    head.split("\r\n").skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim().to_string())
    })
}

/// Split a raw HTTP/1.1 response into its body, decoding chunked transfer encoding and turning
/// any non-2xx status into an error that carries tailscaled's own explanation.
pub(crate) fn parse_http_response(raw: &[u8]) -> Result<String> {
    let malformed = || Error::Unavailable("Tailscale returned a malformed response".into());
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(malformed)?;
    let head = std::str::from_utf8(&raw[..split]).map_err(|_| malformed())?;
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(malformed)?;
    let chunked = lines.any(|line| {
        line.split_once(':').is_some_and(|(name, value)| {
            name.trim().eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().contains("chunked")
        })
    });
    let body = &raw[split + 4..];
    let length = header_value(raw, "content-length").and_then(|v| v.parse::<usize>().ok());
    if !chunked && length.is_some_and(|length| body.len() < length) {
        return Err(malformed());
    }
    let body = if chunked { dechunk_bytes(body).ok_or_else(malformed)? } else { body.to_vec() };
    let body = String::from_utf8(body).map_err(|_| malformed())?;
    if status == 404 {
        return Err(Error::NotFound);
    }
    if !(200..300).contains(&status) {
        let detail: String = body.trim().chars().take(300).collect();
        return Err(Error::Unavailable(format!("Tailscale returned HTTP {status}: {detail}")));
    }
    Ok(body)
}

fn dechunk_bytes(mut rest: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = rest.windows(2).position(|w| w == b"\r\n")?;
        let size_line = std::str::from_utf8(&rest[..line_end]).ok()?;
        let size = usize::from_str_radix(size_line.split(';').next()?.trim(), 16).ok()?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        if rest.len() < size {
            return None;
        }
        out.extend_from_slice(&rest[..size]);
        rest = rest[size..].strip_prefix(b"\r\n")?;
    }
}

#[async_trait::async_trait]
impl TailscaleTransport for LocalSocketTransport {
    async fn request(&self, path_and_query: &str) -> Result<String> {
        Ok(self.send("GET", path_and_query, None, None).await?.0)
    }

    async fn send(
        &self,
        method: &str,
        path_and_query: &str,
        if_match: Option<&str>,
        body: Option<&str>,
    ) -> Result<(String, Option<String>)> {
        #[cfg(unix)]
        {
            if !self.path.exists() {
                return Err(Error::Unavailable(format!(
                    "Tailscale socket not found at {}",
                    self.path.display()
                )));
            }
            let path = self.path.clone();
            let exchange = async move {
                let stream = tokio::net::UnixStream::connect(&path).await.map_err(|e| {
                    Error::Unavailable(format!("failed to connect to tailscaled: {e}"))
                })?;
                exchange(stream, method, path_and_query, if_match, body).await
            };
            tokio::time::timeout(request_timeout(path_and_query), exchange)
                .await
                .map_err(|_| Error::Unavailable("Tailscale did not respond in time".into()))?
        }

        #[cfg(windows)]
        {
            use tokio::net::windows::named_pipe::ClientOptions;
            /// Every instance of the pipe is taken just now.
            const ERROR_PIPE_BUSY: i32 = 231;

            let exchange = async {
                let stream = loop {
                    match ClientOptions::new().open(&self.path) {
                        Ok(stream) => break stream,
                        Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                        }
                        Err(e) => {
                            return Err(Error::Unavailable(format!(
                                "failed to connect to Tailscale named pipe: {e}"
                            )));
                        }
                    }
                };
                exchange(stream, method, path_and_query, if_match, body).await
            };
            tokio::time::timeout(request_timeout(path_and_query), exchange)
                .await
                .map_err(|_| Error::Unavailable("Tailscale did not respond in time".into()))?
        }

        #[cfg(not(any(unix, windows)))]
        {
            let _ = (method, path_and_query, if_match, body);
            Err(Error::Unavailable(
                "Tailscale LocalAPI transport is unsupported on this platform".into(),
            ))
        }
    }
}

/// Go writes a missing string as `""`.
fn text(value: &serde_json::Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

fn parse_tailscale_status(json_str: &str) -> Result<TailscaleStatus> {
    let v: serde_json::Value = serde_json::from_str(json_str).map_err(mbl_core::Error::internal)?;

    let backend_state = v["BackendState"].as_str().unwrap_or("Unknown").to_string();
    let magic_dns_name = text(&v["Self"]["DNSName"]).map(|s| s.trim_end_matches('.').to_owned());
    let mut tailnet_ips = Vec::new();
    if let Some(arr) = v["Self"]["TailscaleIPs"].as_array() {
        for ip in arr {
            if let Some(s) = ip.as_str() {
                tailnet_ips.push(s.to_string());
            }
        }
    }

    let mut peers = Vec::new();
    if let Some(peer_map) = v["Peer"].as_object() {
        for (_k, peer_val) in peer_map {
            let host_name = peer_val["HostName"].as_str().unwrap_or("unknown").to_string();
            let os = peer_val["OS"].as_str().unwrap_or("unknown").to_string();
            // `Relay` is the peer's home relay, also while the connection is direct.
            let cur_addr = text(&peer_val["CurAddr"]);
            let relay = text(&peer_val["Relay"]);
            let is_direct = cur_addr.is_some();

            let mut ips = Vec::new();
            if let Some(arr) = peer_val["TailscaleIPs"].as_array() {
                for ip in arr {
                    if let Some(s) = ip.as_str() {
                        ips.push(s.to_string());
                    }
                }
            }

            peers.push(TailscalePeer {
                host_name,
                tailnet_ips: ips,
                os,
                cur_addr,
                relay,
                is_direct,
            });
        }
    }

    Ok(TailscaleStatus { backend_state, magic_dns_name, tailnet_ips, peers })
}

fn parse_tailscale_whois(json_str: &str) -> Result<TailscaleWhois> {
    let v: serde_json::Value = serde_json::from_str(json_str).map_err(mbl_core::Error::internal)?;

    // Never the display name instead: people choose that themselves.
    let login_name = text(&v["UserProfile"]["LoginName"]).ok_or(Error::NotFound)?;
    let display_name = text(&v["UserProfile"]["DisplayName"]).unwrap_or_else(|| login_name.clone());
    let node_name = text(&v["Node"]["ComputedName"])
        .or_else(|| text(&v["Node"]["Name"]).map(|n| n.split('.').next().unwrap_or(&n).to_owned()))
        .unwrap_or_else(|| "unknown".into());

    // Prefixes, `100.64.0.2/32`.
    let node_ips = v["Node"]["Addresses"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a.as_str())
        .map(|a| a.split('/').next().unwrap_or(a).to_owned())
        .collect();
    let is_tagged = v["Node"]["Tags"].as_array().is_some_and(|t| !t.is_empty())
        || login_name == "tagged-devices";

    let mut caps = Vec::new();
    if let Some(arr) = v["CapMap"].as_object() {
        for k in arr.keys() {
            caps.push(k.clone());
        }
    }

    Ok(TailscaleWhois { login_name, display_name, node_name, node_ips, caps, is_tagged })
}

// -----------------------------------------------------------------------------
// Mock transport for tests
// -----------------------------------------------------------------------------

#[derive(Default)]
pub struct MockTailscaleTransport {
    pub status_response: RwLock<Option<String>>,
    pub whois_response: RwLock<Option<String>>,
    /// The Serve configuration `serve-config` answers with (`{}` when unset).
    pub serve_config: RwLock<Option<String>>,
    /// What `status` answers after someone asked for a sign-in address.
    pub status_after_login: RwLock<Option<String>>,
    /// Every other change asked for: method, path and body.
    pub changes: RwLock<Vec<(String, String, String)>>,
    /// Every Serve configuration posted, with the `If-Match` it carried.
    pub posted_serve_configs: RwLock<Vec<(Option<String>, String)>>,
}

#[async_trait::async_trait]
impl TailscaleTransport for MockTailscaleTransport {
    async fn request(&self, path_and_query: &str) -> Result<String> {
        if path_and_query.starts_with("/localapi/v0/status") {
            let res = self.status_response.read().await;
            res.clone().ok_or_else(|| Error::NotFound)
        } else if path_and_query.starts_with("/localapi/v0/whois") {
            let res = self.whois_response.read().await;
            res.clone().ok_or_else(|| Error::NotFound)
        } else {
            Err(Error::NotFound)
        }
    }

    async fn send(
        &self,
        method: &str,
        path_and_query: &str,
        if_match: Option<&str>,
        body: Option<&str>,
    ) -> Result<(String, Option<String>)> {
        match (method, path_and_query) {
            ("GET", "/localapi/v0/serve-config") => {
                let config = self.serve_config.read().await.clone().unwrap_or_else(|| "{}".into());
                Ok((config, Some("\"etag-1\"".into())))
            }
            ("POST", "/localapi/v0/serve-config") => {
                let body = body.unwrap_or_default().to_string();
                self.posted_serve_configs
                    .write()
                    .await
                    .push((if_match.map(str::to_string), body.clone()));
                *self.serve_config.write().await = Some(body);
                Ok((String::new(), None))
            }
            ("GET", "/localapi/v0/prefs") => Ok((r#"{"ForceDaemon":false}"#.into(), None)),
            ("GET", path) => Ok((self.request(path).await?, None)),
            ("PATCH", "/localapi/v0/prefs")
            | ("POST", "/localapi/v0/start" | "/localapi/v0/login-interactive") => {
                let change =
                    (method.into(), path_and_query.into(), body.unwrap_or_default().into());
                self.changes.write().await.push(change);
                if path_and_query.ends_with("login-interactive")
                    && let Some(next) = self.status_after_login.write().await.take()
                {
                    *self.status_response.write().await = Some(next);
                }
                Ok((String::new(), None))
            }
            _ => Err(Error::NotFound),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_responses_are_decoded_and_errors_keep_their_reason() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(parse_http_response(plain).unwrap(), "{}");

        let pem = "-----BEGIN CERTIFICATE-----\nBBBB\n-----END CERTIFICATE-----\n";
        let (first, second) = pem.split_at(10);
        let chunked = format!(
            "HTTP/1.1 200 OK\r\ntransfer-encoding: Chunked\r\n\r\n{:x}\r\n{first}\r\n{:x};ext=1\r\n{second}\r\n0\r\n\r\n",
            first.len(),
            second.len()
        );
        assert_eq!(parse_http_response(chunked.as_bytes()).unwrap(), pem);

        let denied = b"HTTP/1.1 500 Internal Server Error\r\n\r\nyour Tailscale account does not support getting TLS certs";
        let error = parse_http_response(denied).unwrap_err().to_string();
        assert!(error.contains("500") && error.contains("does not support"), "{error}");

        for broken in [
            &b"garbage"[..],
            b"HTTP/1.1 abc OK\r\n\r\nbody",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nbody",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nff\r\nshort",
            b"HTTP/1.1 200 OK\r\n\r\n\xff\xfe",
        ] {
            assert!(parse_http_response(broken).is_err());
        }
    }

    #[tokio::test]
    async fn test_parse_tailscale_status_and_whois() {
        let mock = Arc::new(MockTailscaleTransport::default());

        let status_json = r#"{
            "BackendState": "Running",
            "Self": {
                "DNSName": "mbl-server.tailnet.ts.net.",
                "TailscaleIPs": ["100.64.0.1", "fd7a:115c:a1e0::1"]
            },
            "Peer": {
                "peer-1": {
                    "HostName": "livingroom-tv",
                    "TailscaleIPs": ["100.64.0.2"],
                    "OS": "android",
                    "CurAddr": "192.168.1.150:41641",
                    "Relay": "fra"
                },
                "peer-2": {
                    "HostName": "phone-remote",
                    "TailscaleIPs": ["100.64.0.3"],
                    "OS": "iOS",
                    "CurAddr": "",
                    "Relay": "fra"
                }
            }
        }"#;

        let whois_json = r#"{
            "UserProfile": {
                "LoginName": "marcus@example.com",
                "DisplayName": "Marcus S"
            },
            "Node": {
                "ComputedName": "livingroom-tv",
                "Addresses": ["100.64.0.2/32", "fd7a:115c:a1e0::2/128"]
            },
            "CapMap": {
                "mbl/admin": []
            }
        }"#;

        *mock.status_response.write().await = Some(status_json.to_string());
        *mock.whois_response.write().await = Some(whois_json.to_string());

        let client = TailscaleClient::new(mock);

        let status = client.get_status().await.unwrap();
        assert_eq!(status.backend_state, "Running");
        assert_eq!(status.magic_dns_name, Some("mbl-server.tailnet.ts.net".into()));
        assert_eq!(status.tailnet_ips, vec!["100.64.0.1", "fd7a:115c:a1e0::1"]);
        assert_eq!(status.peers.len(), 2);

        let tv = status.peers.iter().find(|p| p.host_name == "livingroom-tv").unwrap();
        assert!(tv.is_direct);
        assert_eq!(tv.relay.as_deref(), Some("fra"));

        let phone = status.peers.iter().find(|p| p.host_name == "phone-remote").unwrap();
        assert!(!phone.is_direct);
        assert_eq!(phone.relay, Some("fra".into()));

        let whois = client.whois("100.64.0.2").await.unwrap();
        assert_eq!(whois.login_name, "marcus@example.com");
        assert_eq!(whois.display_name, "Marcus S");
        assert_eq!(whois.node_name, "livingroom-tv");
        assert_eq!(whois.node_ips, vec!["100.64.0.2", "fd7a:115c:a1e0::2"]);
        assert!(!whois.is_tagged);
        assert!(whois.caps.contains(&"mbl/admin".into()));
    }

    /// A daemon that answers one request per connection, as Go's HTTP server does.
    #[cfg(windows)]
    #[tokio::test]
    async fn talks_to_a_named_pipe() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::windows::named_pipe::ServerOptions;

        let name = format!(r"\\.\pipe\mbl-tailscale-test-{}", std::process::id());
        let mut server = ServerOptions::new().first_pipe_instance(true).create(&name).unwrap();
        let next = name.clone();
        let daemon = tokio::spawn(async move {
            let mut seen = Vec::new();
            for answer in [
                "HTTP/1.1 200 OK\r\nEtag: \"abc\"\r\nContent-Length: 2\r\n\r\n{}",
                "HTTP/1.1 412 Precondition Failed\r\nContent-Length: 13\r\n\r\netag mismatch",
            ] {
                server.connect().await.unwrap();
                let mut buf = vec![0; 4096];
                let n = server.read(&mut buf).await.unwrap();
                seen.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                server.write_all(answer.as_bytes()).await.unwrap();
                server.flush().await.unwrap();
                // Closes this connection once the next one can be made.
                server = ServerOptions::new().create(&next).unwrap();
            }
            seen
        });
        let client = TailscaleClient::from_socket_path(&name);
        let (config, etag) = client.serve_config().await.unwrap();
        assert_eq!((config, etag.as_deref()), (serde_json::json!({}), Some("\"abc\"")));
        let refused = client.set_serve_config(&serde_json::json!({}), etag.as_deref()).await;
        assert!(refused.unwrap_err().to_string().contains("412"));
        let seen = daemon.await.unwrap();
        assert!(seen[0].starts_with("GET /localapi/v0/serve-config HTTP/1.1\r\n"));
        assert!(seen[1].contains("If-Match: \"abc\"\r\n"));
        let gone = TailscaleClient::from_socket_path(&name).get_status().await;
        assert!(gone.unwrap_err().to_string().contains("named pipe"));
    }
}
