//! Which MBL server the tray icon talks to.

use std::path::{Path, PathBuf};

/// The port MBL listens on when `mbl.toml` does not say otherwise.
pub const DEFAULT_PORT: u16 = 8420;

/// Where MBL keeps its configuration on this system.
pub fn default_config_file() -> PathBuf {
    if cfg!(windows) {
        let base = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_owned());
        PathBuf::from(base).join("MBL").join("mbl.toml")
    } else {
        PathBuf::from("/etc/mbl/mbl.toml")
    }
}

/// The server's base address, without a trailing slash.
///
/// An address given on the command line wins; otherwise the server on this computer, on the
/// port (and bind address, when it is a single address) from `mbl.toml`.
pub fn base_url(url: Option<&str>, config: Option<&Path>) -> Result<String, String> {
    if let Some(url) = url {
        return clean_url(url);
    }
    let path = config.map(Path::to_path_buf).unwrap_or_else(default_config_file);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    Ok(local_url_from_config(&text))
}

/// `http://<host>:<port>` for the server described by an `mbl.toml` (an unreadable or empty
/// file means the defaults).
pub fn local_url_from_config(text: &str) -> String {
    let server = text.parse::<toml::Table>().ok().and_then(|t| t.get("server").cloned());
    let port = server
        .as_ref()
        .and_then(|s| s.get("port"))
        .and_then(toml::Value::as_integer)
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p != 0)
        .unwrap_or(DEFAULT_PORT);
    let bind = server.as_ref().and_then(|s| s.get("bind")).and_then(toml::Value::as_str);
    let host = match bind.map(str::trim) {
        Some(b) if !is_wildcard(b) => match b.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V6(v6)) => format!("[{v6}]"),
            Ok(v4) => v4.to_string(),
            Err(_) => "127.0.0.1".to_owned(),
        },
        _ => "127.0.0.1".to_owned(),
    };
    format!("http://{host}:{port}")
}

fn is_wildcard(bind: &str) -> bool {
    matches!(bind, "" | "0.0.0.0" | "::" | "[::]" | "localhost" | "127.0.0.1" | "::1")
}

/// Accepts only `http://` and `https://` addresses and drops a trailing slash, so nothing else
/// (a file or another program) is ever handed to the system's opener.
pub fn clean_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
        .ok_or_else(|| format!("The address must start with http:// or https://: {url}"))?;
    if rest.is_empty() || rest.starts_with('/') || url.chars().any(char::is_whitespace) {
        return Err(format!("Not a server address: {url}"));
    }
    Ok(url.trim_end_matches('/').to_owned())
}

/// The base address with a page path such as `/admin`.
pub fn page(base: &str, path: &str) -> String {
    let path = path.trim();
    if path.is_empty() || path == "/" {
        return format!("{base}/");
    }
    if path.starts_with('/') { format!("{base}{path}") } else { format!("{base}/{path}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_port_and_a_single_bind_address_come_from_the_config() {
        assert_eq!(local_url_from_config(""), "http://127.0.0.1:8420");
        assert_eq!(local_url_from_config("not toml ["), "http://127.0.0.1:8420");
        assert_eq!(local_url_from_config("[server]\nport = 9000\n"), "http://127.0.0.1:9000");
        assert_eq!(
            local_url_from_config("[server]\nbind = \"0.0.0.0\"\nport = 8421\n"),
            "http://127.0.0.1:8421"
        );
        assert_eq!(
            local_url_from_config("[server]\nbind = \"192.168.1.5\"\n"),
            "http://192.168.1.5:8420"
        );
        assert_eq!(
            local_url_from_config("[server]\nbind = \"fd00::5\"\n"),
            "http://[fd00::5]:8420"
        );
        assert_eq!(local_url_from_config("[server]\nport = 70000\n"), "http://127.0.0.1:8420");
    }

    #[test]
    fn only_web_addresses_are_accepted() {
        assert_eq!(clean_url(" http://mbl.local:8420/ ").unwrap(), "http://mbl.local:8420");
        assert_eq!(clean_url("HTTPS://example.org").unwrap(), "HTTPS://example.org");
        assert!(clean_url("file:///etc/passwd").is_err());
        assert!(clean_url("calc.exe").is_err());
        assert!(clean_url("http://").is_err());
        assert!(clean_url("http:///x").is_err());
        assert!(clean_url("http://a b").is_err());
    }

    #[test]
    fn pages_join_the_base() {
        assert_eq!(page("http://h:1", "/"), "http://h:1/");
        assert_eq!(page("http://h:1", ""), "http://h:1/");
        assert_eq!(page("http://h:1", "/admin"), "http://h:1/admin");
        assert_eq!(page("http://h:1", "admin/settings"), "http://h:1/admin/settings");
    }
}
