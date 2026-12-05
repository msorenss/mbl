//! DNS-SD advertisement (`_mbl._tcp.local.`) so LAN clients can discover the server.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use mbl_db::Db;
use mbl_db::repo::settings::SettingsRepo;
use mbl_remote::{NetworkClass, classify_ip};
use mdns_sd::{IfKind, ServiceDaemon, ServiceInfo};
use tokio_util::sync::CancellationToken;

pub const SERVICE_TYPE: &str = "_mbl._tcp.local.";

/// How often the network interfaces are checked for changes (DHCP, Wi-Fi on/off).
const RECHECK: Duration = Duration::from_secs(60);

/// Advertise the HTTP listener until `stop` is cancelled. Failures are logged, never fatal.
///
/// The service is announced on one address per LAN subnet. A machine on the same network by
/// cable and Wi-Fi would otherwise answer for its own name from two interfaces, see the other
/// answer as a name conflict and rename itself (`mbl-xxxx-2.local`, "MBL … (2)"), which leaves
/// clients with two names that keep changing. Container, VPN and virtual adapters are skipped
/// so clients are not handed an address they cannot reach.
pub async fn run(db: Db, bind: String, port: u16, stop: CancellationToken) {
    if is_loopback_bind(&bind) {
        tracing::debug!(%bind, "mDNS advertisement skipped for loopback bind");
        return;
    }
    let server_id = match mbl_service::server_id::ensure_server_id(&db).await {
        Ok(id) => id,
        Err(error) => {
            tracing::warn!(%error, "mDNS advertisement skipped: no server id");
            return;
        }
    };
    let repo = SettingsRepo::new(db);
    let https_port = match repo.get("tls_enabled").await {
        Ok(Some(v)) if v == "true" => repo.get("tls_port").await.ok().flatten(),
        _ => None,
    };
    let bind_ip: Option<Ipv4Addr> = bind.parse().ok().filter(|ip: &Ipv4Addr| !ip.is_unspecified());

    let mut current: Option<(ServiceDaemon, String)> = None;
    let mut addrs: Vec<Ipv4Addr> = Vec::new();
    loop {
        let found = advertised_addrs(bind_ip);
        if found != addrs {
            if let Some((daemon, fullname)) = current.take() {
                shutdown(daemon, fullname).await;
            }
            addrs = found;
            if addrs.is_empty() {
                tracing::warn!("mDNS advertisement paused: no LAN interface found");
            } else {
                let id = server_id.clone();
                let https = https_port.clone();
                let list = addrs.clone();
                match tokio::task::spawn_blocking(move || {
                    register(&id, port, https.as_deref(), &list)
                })
                .await
                {
                    Ok(Ok((daemon, fullname))) => {
                        let shown: Vec<String> = addrs.iter().map(ToString::to_string).collect();
                        tracing::info!(
                            service = %fullname,
                            addresses = %shown.join(","),
                            "advertising via mDNS"
                        );
                        current = Some((daemon, fullname));
                    }
                    Ok(Err(error)) => tracing::warn!(%error, "mDNS advertisement unavailable"),
                    Err(_) => {}
                }
            }
        }
        tokio::select! {
            () = stop.cancelled() => break,
            () = tokio::time::sleep(RECHECK) => {}
        }
    }
    if let Some((daemon, fullname)) = current {
        shutdown(daemon, fullname).await;
    }
}

async fn shutdown(daemon: ServiceDaemon, fullname: String) {
    let _ = tokio::task::spawn_blocking(move || {
        if let Ok(rx) = daemon.unregister(&fullname) {
            let _ = rx.recv_timeout(Duration::from_secs(1));
        }
        if let Ok(rx) = daemon.shutdown() {
            let _ = rx.recv_timeout(Duration::from_secs(1));
        }
    })
    .await;
}

fn register(
    server_id: &str,
    port: u16,
    https_port: Option<&str>,
    addrs: &[Ipv4Addr],
) -> Result<(ServiceDaemon, String), mdns_sd::Error> {
    let daemon = ServiceDaemon::new()?;
    // Only the chosen interfaces: no loopback, IPv6, containers or a second link to the LAN.
    daemon.disable_interface(IfKind::All)?;
    daemon.enable_interface(
        addrs.iter().map(|ip| IfKind::Addr(IpAddr::V4(*ip))).collect::<Vec<_>>(),
    )?;
    let short = &server_id[..server_id.len().min(8)];
    let instance = format!("MBL {} ({short})", host_label());
    let host = format!("mbl-{short}.local.");
    let mut props = vec![
        ("id", server_id.to_string()),
        ("version", env!("CARGO_PKG_VERSION").to_string()),
        ("path", "/".to_string()),
    ];
    if let Some(p) = https_port {
        props.push(("https_port", p.to_string()));
    }
    let ips: Vec<String> = addrs.iter().map(ToString::to_string).collect();
    let info = ServiceInfo::new(SERVICE_TYPE, &instance, &host, ips.join(","), port, &props[..])?;
    let fullname = info.get_fullname().to_string();
    daemon.register(info)?;
    Ok((daemon, fullname))
}

/// An IPv4 address on a network interface.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    name: String,
    ip: Ipv4Addr,
    netmask: Ipv4Addr,
}

fn advertised_addrs(bind: Option<Ipv4Addr>) -> Vec<Ipv4Addr> {
    let Ok(addrs) = if_addrs::get_if_addrs() else { return Vec::new() };
    let candidates = addrs
        .into_iter()
        .filter(|a| !a.is_loopback())
        .filter_map(|a| match a.addr {
            if_addrs::IfAddr::V4(v4) => {
                Some(Candidate { name: a.name, ip: v4.ip, netmask: v4.netmask })
            }
            if_addrs::IfAddr::V6(_) => None,
        })
        .collect();
    pick_addrs(candidates, bind)
}

/// LAN addresses to advertise: wired before wireless, then one address per subnet.
fn pick_addrs(mut candidates: Vec<Candidate>, bind: Option<Ipv4Addr>) -> Vec<Ipv4Addr> {
    candidates.retain(|c| {
        !is_virtual(&c.name)
            && classify_ip(IpAddr::V4(c.ip)) == NetworkClass::Lan
            && !c.ip.is_loopback()
            && !c.ip.is_link_local()
            && bind.is_none_or(|b| b == c.ip)
    });
    candidates.sort_by(|a, b| {
        (is_wireless(&a.name), &a.name, a.ip).cmp(&(is_wireless(&b.name), &b.name, b.ip))
    });
    let mut subnets: Vec<(u32, u32)> = Vec::new();
    let mut picked = Vec::new();
    for c in candidates {
        let mask = u32::from(c.netmask);
        let subnet = (u32::from(c.ip) & mask, mask);
        if subnets.contains(&subnet) {
            continue;
        }
        subnets.push(subnet);
        picked.push(c.ip);
    }
    picked
}

/// Container bridges, VPNs and virtual machine adapters (Linux and Windows names).
fn is_virtual(name: &str) -> bool {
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

fn is_wireless(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("wl")
        || lower.contains("wi-fi")
        || lower.contains("wifi")
        || lower.contains("wireless")
}

fn is_loopback_bind(bind: &str) -> bool {
    bind.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()) || bind == "localhost"
}

fn host_label() -> String {
    let raw = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_default();
    let label: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ' ')
        .take(40)
        .collect();
    if label.is_empty() { "server".into() } else { label }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_binds_are_not_advertised() {
        assert!(is_loopback_bind("127.0.0.1"));
        assert!(is_loopback_bind("::1"));
        assert!(is_loopback_bind("localhost"));
        assert!(!is_loopback_bind("0.0.0.0"));
        assert!(!is_loopback_bind("192.168.1.10"));
    }

    fn cand(name: &str, ip: [u8; 4], mask: [u8; 4]) -> Candidate {
        Candidate { name: name.into(), ip: Ipv4Addr::from(ip), netmask: Ipv4Addr::from(mask) }
    }

    #[test]
    fn one_address_per_subnet_wired_first() {
        let m = [255, 255, 255, 0];
        let picked = pick_addrs(
            vec![
                cand("wlan0", [192, 168, 68, 141], m),
                cand("wlan0", [192, 168, 68, 134], m),
                cand("eth0", [192, 168, 68, 147], m),
                cand("br-cbd8996361c5", [172, 20, 0, 1], [255, 255, 0, 0]),
                cand("docker0", [172, 17, 0, 1], [255, 255, 0, 0]),
                cand("tailscale0", [100, 64, 1, 2], [255, 255, 255, 255]),
            ],
            None,
        );
        assert_eq!(picked, vec![Ipv4Addr::new(192, 168, 68, 147)]);
    }

    #[test]
    fn windows_virtual_adapters_are_skipped() {
        let m = [255, 255, 255, 0];
        let picked = pick_addrs(
            vec![
                cand("vEthernet (WSL (Hyper-V firewall))", [172, 25, 96, 1], [255, 255, 240, 0]),
                cand("vEthernet (Default Switch)", [172, 30, 0, 1], [255, 255, 240, 0]),
                cand("VirtualBox Host-Only Network", [192, 168, 56, 1], m),
                cand("Wi-Fi", [192, 168, 1, 20], m),
                cand("Ethernet", [192, 168, 1, 10], m),
                cand("Ethernet 2", [10, 0, 0, 5], m),
            ],
            None,
        );
        assert_eq!(picked, vec![Ipv4Addr::new(192, 168, 1, 10), Ipv4Addr::new(10, 0, 0, 5)]);
    }

    #[test]
    fn a_specific_bind_address_is_the_only_one() {
        let m = [255, 255, 255, 0];
        let picked = pick_addrs(
            vec![cand("eth0", [192, 168, 1, 10], m), cand("wlan0", [192, 168, 1, 20], m)],
            Some(Ipv4Addr::new(192, 168, 1, 20)),
        );
        assert_eq!(picked, vec![Ipv4Addr::new(192, 168, 1, 20)]);
    }
}
