//! Network classification and trusted proxy client resolution (M6.4).
//!
//! Requests are classified into:
//! - `Lan`: RFC 1918 private IPv4 subnets, IPv6 ULA, loopback, and link-local.
//! - `Tailnet`: Tailscale Carrier-Grade NAT range `100.64.0.0/10` and IPv6 ULA `fd7a:115c:a1e0::/48`.
//! - `Wan`: All other public internet addresses.

use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use utoipa::ToSchema;

/// The network environment from which a request originated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum NetworkClass {
    Lan,
    Tailnet,
    Wan,
}

impl NetworkClass {
    pub fn is_lan(&self) -> bool {
        matches!(self, Self::Lan)
    }

    pub fn is_tailnet(&self) -> bool {
        matches!(self, Self::Tailnet)
    }

    pub fn is_wan(&self) -> bool {
        matches!(self, Self::Wan)
    }

    /// Whether this network is considered locally trusted (e.g. for admin access when admin_lan_only is active).
    pub fn is_trusted(&self) -> bool {
        matches!(self, Self::Lan | Self::Tailnet)
    }
}

static HOME_ADDRESSES: std::sync::RwLock<Vec<IpAddr>> = std::sync::RwLock::new(Vec::new());

/// Record the server's own public addresses (what its public hostname resolves to).
///
/// A LAN client that opens MBL through the public hostname is sent back by the router
/// (NAT hairpin) and arrives from the router's public address, so that exact address is
/// the home network. Only public addresses are kept.
pub fn set_home_addresses(addresses: impl IntoIterator<Item = IpAddr>) {
    let mut kept: Vec<IpAddr> = addresses
        .into_iter()
        .map(unmap)
        .filter(|ip| classify_ip(*ip) == NetworkClass::Wan && !ip.is_unspecified())
        .collect();
    kept.sort();
    kept.dedup();
    *HOME_ADDRESSES.write().unwrap_or_else(std::sync::PoisonError::into_inner) = kept;
}

/// The addresses currently treated as the home network's public side.
pub fn home_addresses() -> Vec<IpAddr> {
    HOME_ADDRESSES.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

fn unmap(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

/// Classify a client: like [`classify_ip`], but the server's own public address counts as LAN.
/// Host part of a configured public URL (`https://host:port/path` → `host`).
pub fn url_host(url: &str) -> Option<String> {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next()?
    } else {
        authority.rsplit_once(':').map_or(authority, |(host, port)| {
            if port.bytes().all(|b| b.is_ascii_digit()) { host } else { authority }
        })
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

pub fn classify_client(ip: IpAddr) -> NetworkClass {
    let ip = unmap(ip);
    let class = classify_ip(ip);
    if class == NetworkClass::Wan
        && HOME_ADDRESSES.read().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&ip)
    {
        return NetworkClass::Lan;
    }
    class
}

/// Classify an IP address into LAN, Tailnet, or WAN.
pub fn classify_ip(ip: IpAddr) -> NetworkClass {
    match ip {
        IpAddr::V4(v4) => classify_ipv4(v4),
        IpAddr::V6(v6) => classify_ipv6(v6),
    }
}

fn classify_ipv4(ip: Ipv4Addr) -> NetworkClass {
    let octets = ip.octets();

    // Loopback 127.0.0.0/8
    if ip.is_loopback() {
        return NetworkClass::Lan;
    }

    // Link-local 169.254.0.0/16
    if ip.is_link_local() {
        return NetworkClass::Lan;
    }

    // RFC 1918 Private ranges:
    // 10.0.0.0/8
    if octets[0] == 10 {
        return NetworkClass::Lan;
    }
    // 172.16.0.0/12
    if octets[0] == 172 && (16..=31).contains(&octets[1]) {
        return NetworkClass::Lan;
    }
    // 192.168.0.0/16
    if octets[0] == 192 && octets[1] == 168 {
        return NetworkClass::Lan;
    }

    // Tailscale IPv4 CGNAT range: 100.64.0.0/10 (100.64.0.0 to 100.127.255.255)
    if octets[0] == 100 && (64..=127).contains(&octets[1]) {
        return NetworkClass::Tailnet;
    }

    NetworkClass::Wan
}

fn classify_ipv6(ip: Ipv6Addr) -> NetworkClass {
    let octets = ip.octets();

    // Loopback ::1
    if ip.is_loopback() {
        return NetworkClass::Lan;
    }

    // Link-local fe80::/10 (first byte 0xfe, top 2 bits of second byte are 10 -> 0x80..0xbf)
    if (octets[0] == 0xfe) && ((octets[1] & 0xc0) == 0x80) {
        return NetworkClass::Lan;
    }

    // Tailscale IPv6 prefix: fd7a:115c:a1e0::/48
    if octets[0] == 0xfd
        && octets[1] == 0x7a
        && octets[2] == 0x11
        && octets[3] == 0x5c
        && octets[4] == 0xa1
        && octets[5] == 0xe0
    {
        return NetworkClass::Tailnet;
    }

    // IPv6 Unique Local Address fc00::/7 (fc00.. to fdff..)
    if (octets[0] & 0xfe) == 0xfc {
        return NetworkClass::Lan;
    }

    NetworkClass::Wan
}

/// Proxies whose `X-Forwarded-For` is believed, besides loopback (`[server] trusted_proxies`
/// in `mbl.toml`): addresses or networks such as `172.18.0.0/16` for a proxy in Docker.
static TRUSTED_PROXIES: std::sync::RwLock<Vec<(IpAddr, u8)>> = std::sync::RwLock::new(Vec::new());

/// Parse `addr` or `addr/prefix`.
pub fn parse_proxy_network(text: &str) -> Option<(IpAddr, u8)> {
    let (addr, prefix) = match text.trim().split_once('/') {
        Some((a, p)) => (a.trim().parse::<IpAddr>().ok()?, Some(p.trim().parse::<u8>().ok()?)),
        None => (text.trim().parse::<IpAddr>().ok()?, None),
    };
    let max = if addr.is_ipv4() { 32 } else { 128 };
    let prefix = prefix.unwrap_or(max);
    (prefix <= max).then_some((unmap(addr), prefix))
}

/// Set the configured trusted proxies; returns the entries that could not be read.
pub fn set_trusted_proxies(entries: &[String]) -> Vec<String> {
    let mut nets = Vec::new();
    let mut bad = Vec::new();
    for e in entries {
        match parse_proxy_network(e) {
            Some(n) => nets.push(n),
            None => bad.push(e.clone()),
        }
    }
    *TRUSTED_PROXIES.write().unwrap_or_else(std::sync::PoisonError::into_inner) = nets;
    bad
}

fn in_network(ip: IpAddr, (net, prefix): (IpAddr, u8)) -> bool {
    match (unmap(ip), net) {
        (IpAddr::V4(a), IpAddr::V4(n)) => {
            let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
            u32::from(a) & mask == u32::from(n) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(n)) => {
            let mask = u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0);
            u128::from(a) & mask == u128::from(n) & mask
        }
        _ => false,
    }
}

fn is_trusted_proxy(ip: IpAddr, extra: &[IpAddr]) -> bool {
    let ip = unmap(ip);
    ip.is_loopback()
        || extra.iter().any(|t| unmap(*t) == ip)
        || TRUSTED_PROXIES
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|n| in_network(ip, *n))
}

/// The client's address. `X-Forwarded-For` is read only when the direct peer is a trusted
/// proxy (loopback, `trusted_proxies`, or `extra`), and then from the right: proxies append
/// the address they saw, so the rightmost address that is not itself a trusted proxy is the
/// client. Addresses further left were written by the client and are ignored.
pub fn resolve_client_ip(
    peer_addr: SocketAddr,
    forwarded_for: Option<&str>,
    extra: &[IpAddr],
) -> IpAddr {
    let peer_ip = peer_addr.ip();
    if !is_trusted_proxy(peer_ip, extra) {
        return peer_ip;
    }
    let Some(header) = forwarded_for else {
        return peer_ip;
    };
    let hops: Vec<IpAddr> =
        header.split(',').filter_map(|part| part.trim().parse::<IpAddr>().ok()).collect();
    for ip in hops.iter().rev() {
        if !is_trusted_proxy(*ip, extra) {
            return *ip;
        }
    }
    hops.first().copied().unwrap_or(peer_ip)
}

/// The network class of a request. Like `classify_client(resolve_client_ip(..))`, except that
/// a request carrying `X-Forwarded-For` from a peer that is not a trusted proxy counts as WAN:
/// such a peer is a reverse proxy MBL was not told about (for example Traefik on a Docker
/// bridge), and its own private address says nothing about where the client is. The admin is
/// told once an hour per proxy to list it in `[server] trusted_proxies`.
pub fn classify_request(peer: SocketAddr, forwarded_for: Option<&str>) -> NetworkClass {
    let peer_ip = unmap(peer.ip());
    let forwarded = forwarded_for.is_some_and(|h| h.split(',').any(|p| !p.trim().is_empty()));
    if forwarded && !is_trusted_proxy(peer_ip, &[]) {
        let class = classify_ip(peer_ip);
        if class != NetworkClass::Wan {
            if untrusted_proxy_warning_due(peer_ip) {
                tracing::warn!(
                    proxy = %peer_ip,
                    "a request came through a reverse proxy that is not in [server] trusted_proxies; \
                     it is treated as coming from the internet. Add the proxy's address to \
                     trusted_proxies in mbl.toml if it is yours"
                );
            }
            return NetworkClass::Wan;
        }
        return class;
    }
    classify_client(resolve_client_ip(peer, forwarded_for, &[]))
}

/// Once an hour per proxy address, so a busy proxy does not flood the log.
fn untrusted_proxy_warning_due(proxy: IpAddr) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    static LAST: OnceLock<Mutex<HashMap<IpAddr, Instant>>> = OnceLock::new();
    let mut last = LAST
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = Instant::now();
    if last.get(&proxy).is_some_and(|at| now.duration_since(*at) < Duration::from_secs(3600)) {
        return false;
    }
    if last.len() >= 256 {
        last.clear();
    }
    last.insert(proxy, now);
    true
}

/// Whether a network interface belongs to a container, VM, VPN or similar rather than the
/// machine's own home-network connection (by its name: `docker0`, `br-…`, `veth…`,
/// `vEthernet (WSL)`, `tailscale0` and so on).
pub fn is_virtual_interface(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let prefixes = [
        "docker",
        "br-",
        "veth",
        "virbr",
        "tailscale",
        "tun",
        "tap",
        "wg",
        "zt",
        "cni",
        "flannel",
        "lxc",
        "lxd",
        "podman",
        "vmnet",
        "vboxnet",
    ];
    let contains = [
        "vethernet",
        "virtualbox",
        "vmware",
        "hyper-v",
        "wsl",
        "tailscale",
        "zerotier",
        "wireguard",
        "openvpn",
        "loopback",
        "bluetooth",
    ];
    prefixes.iter().any(|p| lower.starts_with(p)) || contains.iter().any(|p| lower.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_network_classification() {
        // LAN IPv4
        assert_eq!(classify_ip("127.0.0.1".parse().unwrap()), NetworkClass::Lan);
        assert_eq!(classify_ip("10.0.0.15".parse().unwrap()), NetworkClass::Lan);
        assert_eq!(classify_ip("172.20.5.1".parse().unwrap()), NetworkClass::Lan);
        assert_eq!(classify_ip("192.168.1.50".parse().unwrap()), NetworkClass::Lan);
        assert_eq!(classify_ip("169.254.1.1".parse().unwrap()), NetworkClass::Lan);

        // LAN IPv6
        assert_eq!(classify_ip("::1".parse().unwrap()), NetworkClass::Lan);
        assert_eq!(classify_ip("fe80::1ff:fe23:4567:890a".parse().unwrap()), NetworkClass::Lan);
        assert_eq!(classify_ip("fd00::1".parse().unwrap()), NetworkClass::Lan);

        // Tailnet
        assert_eq!(classify_ip("100.64.0.1".parse().unwrap()), NetworkClass::Tailnet);
        assert_eq!(classify_ip("100.100.50.25".parse().unwrap()), NetworkClass::Tailnet);
        assert_eq!(classify_ip("100.127.255.254".parse().unwrap()), NetworkClass::Tailnet);
        assert_eq!(classify_ip("fd7a:115c:a1e0::1".parse().unwrap()), NetworkClass::Tailnet);
        assert_eq!(classify_ip("fd7a:115c:a1e0:ab12::34".parse().unwrap()), NetworkClass::Tailnet);

        // WAN
        assert_eq!(classify_ip("8.8.8.8".parse().unwrap()), NetworkClass::Wan);
        assert_eq!(classify_ip("1.1.1.1".parse().unwrap()), NetworkClass::Wan);
        assert_eq!(classify_ip("100.128.0.1".parse().unwrap()), NetworkClass::Wan); // Beyond /10
        assert_eq!(classify_ip("2606:4700:4700::1111".parse().unwrap()), NetworkClass::Wan);
    }

    #[test]
    fn own_public_address_counts_as_lan() {
        let home: IpAddr = "203.0.113.7".parse().unwrap();
        assert_eq!(classify_client(home), NetworkClass::Wan);
        set_home_addresses([home, "192.168.1.5".parse().unwrap(), "100.64.0.9".parse().unwrap()]);
        assert_eq!(home_addresses(), vec![home]);
        assert_eq!(classify_client(home), NetworkClass::Lan);
        assert_eq!(classify_client("::ffff:203.0.113.7".parse().unwrap()), NetworkClass::Lan);
        assert_eq!(classify_client("203.0.113.8".parse().unwrap()), NetworkClass::Wan);
        assert_eq!(classify_client("100.64.0.9".parse().unwrap()), NetworkClass::Tailnet);
        set_home_addresses([]);
        assert_eq!(classify_client(home), NetworkClass::Wan);
    }

    #[test]
    fn test_proxy_trust_resolution() {
        let untrusted_peer: SocketAddr = "192.168.1.100:54321".parse().unwrap();
        let loopback_peer: SocketAddr = "127.0.0.1:8080".parse().unwrap();
        let trusted_proxy: SocketAddr = "10.0.0.2:8080".parse().unwrap();
        let trusted_list = vec!["10.0.0.2".parse().unwrap()];

        // Untrusted peer attempting to spoof X-Forwarded-For
        let ip1 = resolve_client_ip(untrusted_peer, Some("1.2.3.4"), &trusted_list);
        assert_eq!(ip1, "192.168.1.100".parse::<IpAddr>().unwrap());

        // Loopback peer forwarding valid client
        let ip2 = resolve_client_ip(loopback_peer, Some("100.64.5.10, 127.0.0.1"), &trusted_list);
        assert_eq!(ip2, "100.64.5.10".parse::<IpAddr>().unwrap());

        // Configured trusted proxy forwarding WAN client
        let ip3 = resolve_client_ip(trusted_proxy, Some("8.8.8.8"), &trusted_list);
        assert_eq!(ip3, "8.8.8.8".parse::<IpAddr>().unwrap());

        // A client behind a local proxy cannot pretend to be on the home network: the proxy
        // appends the address it saw, and that one counts.
        let ip4 = resolve_client_ip(loopback_peer, Some("192.168.1.10, 203.0.113.9"), &[]);
        assert_eq!(ip4, "203.0.113.9".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn forwarded_requests_from_unknown_proxies_count_as_internet() {
        let docker_proxy: SocketAddr = "172.18.0.1:40000".parse().unwrap();
        // Traefik on a Docker bridge that MBL was not told about: whatever it forwards is WAN,
        // not the bridge's private address, and not the LAN address a client wrote itself.
        assert_eq!(classify_request(docker_proxy, Some("203.0.113.9")), NetworkClass::Wan);
        assert_eq!(classify_request(docker_proxy, Some("192.168.1.10")), NetworkClass::Wan);
        // The same peer without the header is an ordinary LAN client.
        assert_eq!(classify_request(docker_proxy, None), NetworkClass::Lan);
        assert_eq!(classify_request(docker_proxy, Some("  ")), NetworkClass::Lan);
        // A WAN peer stays WAN; a local proxy is trusted and read from the right.
        let wan: SocketAddr = "198.51.100.4:1".parse().unwrap();
        assert_eq!(classify_request(wan, Some("192.168.1.10")), NetworkClass::Wan);
        let local: SocketAddr = "127.0.0.1:1".parse().unwrap();
        assert_eq!(classify_request(local, Some("192.168.1.10")), NetworkClass::Lan);
        assert_eq!(classify_request(local, Some("192.168.1.10, 203.0.113.9")), NetworkClass::Wan);
    }

    #[test]
    fn a_listed_proxy_passes_on_the_client_network() {
        // Own test for the global list, kept apart from the other tests' addresses.
        let bad = set_trusted_proxies(&["172.30.0.0/16".into(), "nonsense".into()]);
        assert_eq!(bad, vec!["nonsense".to_string()]);
        let listed: SocketAddr = "172.30.0.5:40000".parse().unwrap();
        assert_eq!(classify_request(listed, Some("192.168.1.10")), NetworkClass::Lan);
        assert_eq!(classify_request(listed, Some("203.0.113.9")), NetworkClass::Wan);
        set_trusted_proxies(&[]);
        assert_eq!(classify_request(listed, Some("192.168.1.10")), NetworkClass::Wan);
    }

    #[test]
    fn configured_proxy_networks() {
        assert_eq!(parse_proxy_network("172.18.0.0/16"), Some(("172.18.0.0".parse().unwrap(), 16)));
        assert_eq!(parse_proxy_network("10.0.0.2"), Some(("10.0.0.2".parse().unwrap(), 32)));
        assert_eq!(parse_proxy_network("10.0.0.0/33"), None);
        assert_eq!(parse_proxy_network("proxy"), None);
        assert!(in_network("172.18.3.4".parse().unwrap(), ("172.18.0.0".parse().unwrap(), 16)));
        assert!(!in_network("172.19.0.1".parse().unwrap(), ("172.18.0.0".parse().unwrap(), 16)));
        assert!(in_network("fd00::5".parse().unwrap(), ("fd00::".parse().unwrap(), 8)));
        assert!(in_network("1.2.3.4".parse().unwrap(), ("0.0.0.0".parse().unwrap(), 0)));
    }
}
