//! The server's own absolute base URL as seen by a client, for OAuth metadata and challenges.

use axum::http::{Extensions, HeaderMap, HeaderValue, Request, header};

/// Marks a request that arrived on the server's own HTTPS listener. The listener adds it as a
/// request extension; the plain HTTP listener never does.
#[derive(Debug, Clone, Copy)]
pub struct SecureTransport;

/// Absolute base URL (`scheme://host[:port]`, no trailing slash) for links handed to clients.
///
/// A configured public URL wins. Otherwise the request's `Host` header is used with `https` when
/// the request came in on the built-in HTTPS listener. Client headers such as
/// `X-Forwarded-Proto` are not trusted. `None` when no usable host is known.
pub fn request_base_url(
    headers: &HeaderMap,
    extensions: &Extensions,
    public_url: &str,
) -> Option<String> {
    let public_url = public_url.trim().trim_end_matches('/');
    if public_url.starts_with("http://") || public_url.starts_with("https://") {
        return Some(public_url.to_owned());
    }
    let host = headers.get(header::HOST)?.to_str().ok()?.trim();
    let valid = !host.is_empty()
        && host.len() <= 255
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'));
    if !valid {
        return None;
    }
    let scheme = if extensions.get::<SecureTransport>().is_some() { "https" } else { "http" };
    Some(format!("{scheme}://{host}"))
}

/// HTTP/2 requests carry their address in `:authority`, which hyper puts in the URI, not in
/// a `Host` header. Everything that builds links or checks origins reads `Host`, so copy the
/// authority there when the header is missing.
pub fn host_from_authority<B>(mut req: Request<B>) -> Request<B> {
    if !req.headers().contains_key(header::HOST)
        && let Some(value) =
            req.uri().authority().and_then(|a| HeaderValue::from_str(a.as_str()).ok())
    {
        req.headers_mut().insert(header::HOST, value);
    }
    req
}

/// The host and port of a base URL when its host is this machine's own loopback name, which a
/// phone scanning a QR code or opening an email cannot reach: `(scheme, port)`.
pub fn loopback_base(base: &str) -> Option<(&str, Option<u16>)> {
    let (scheme, rest) = base.split_once("://")?;
    let authority = rest.split('/').next().unwrap_or(rest);
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(':') && p.chars().all(|c| c.is_ascii_digit()) => {
            (h, p.parse().ok())
        }
        _ => (authority, None),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let loopback = host.eq_ignore_ascii_case("localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    loopback.then_some((scheme, port))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn prefers_public_url_then_host() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("192.168.1.5:8420"));
        let mut ext = Extensions::new();
        assert_eq!(
            request_base_url(&headers, &ext, "").as_deref(),
            Some("http://192.168.1.5:8420")
        );
        ext.insert(SecureTransport);
        assert_eq!(
            request_base_url(&headers, &ext, "").as_deref(),
            Some("https://192.168.1.5:8420")
        );
        assert_eq!(
            request_base_url(&headers, &ext, "https://mbl.example.com/").as_deref(),
            Some("https://mbl.example.com")
        );
        headers.insert(header::HOST, HeaderValue::from_static("evil.com/\"x"));
        assert_eq!(request_base_url(&headers, &ext, ""), None);
    }

    #[test]
    fn http2_authority_becomes_the_host() {
        let req = Request::builder()
            .uri("https://mbl1.duckdns.org:8443/api/v1/auth/quick-connect/qr")
            .body(())
            .unwrap();
        let req = host_from_authority(req);
        assert_eq!(req.headers()[header::HOST], "mbl1.duckdns.org:8443");
        // An HTTP/1.1 Host header is left as it is.
        let req = Request::builder().uri("/x").header(header::HOST, "a.lan").body(()).unwrap();
        assert_eq!(host_from_authority(req).headers()[header::HOST], "a.lan");
    }

    #[test]
    fn loopback_bases_are_recognised() {
        assert_eq!(loopback_base("http://localhost:8420"), Some(("http", Some(8420))));
        assert_eq!(loopback_base("https://127.0.0.1:8443"), Some(("https", Some(8443))));
        assert_eq!(loopback_base("http://[::1]:8420"), Some(("http", Some(8420))));
        assert_eq!(loopback_base("http://localhost"), Some(("http", None)));
        assert_eq!(loopback_base("https://mbl1.duckdns.org:8443"), None);
        assert_eq!(loopback_base("http://192.168.1.5:8420"), None);
    }
}
