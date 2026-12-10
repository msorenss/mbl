//! Jellyfin's server discovery (UDP 7359): Jellyfin's apps broadcast "who is
//! JellyfinServer?" and list the servers that answer. MBL answers only while the
//! Jellyfin-compatible API is on, and only to senders on the local network.

use std::net::{IpAddr, SocketAddr};

use mbl_db::Db;
use mbl_db::repo::settings::SettingsRepo;
use serde_json::json;
use tokio::net::UdpSocket;
use tokio_util::sync::CancellationToken;

const PORT: u16 = 7359;

/// Whether a datagram is Jellyfin's discovery question.
pub fn is_question(packet: &[u8]) -> bool {
    std::str::from_utf8(packet)
        .is_ok_and(|s| s.trim().eq_ignore_ascii_case("who is jellyfinserver?"))
}

/// The address the sender can reach this server on: the local address a packet to it
/// would leave from.
async fn local_ip_towards(peer: SocketAddr) -> Option<IpAddr> {
    let probe = UdpSocket::bind(if peer.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).await.ok()?;
    probe.connect(peer).await.ok()?;
    Some(probe.local_addr().ok()?.ip())
}

pub async fn run(db: Db, bind: String, http_port: u16, stop: CancellationToken) {
    let ip: IpAddr = bind.parse().unwrap_or(IpAddr::from([0, 0, 0, 0]));
    if ip.is_loopback() || bind == "localhost" {
        return;
    }
    let socket = match UdpSocket::bind(SocketAddr::new(ip, PORT)).await {
        Ok(s) => s,
        Err(error) => {
            tracing::debug!(%error, "Jellyfin discovery not available (UDP 7359)");
            return;
        }
    };
    let _ = socket.set_broadcast(true);
    let server_id = mbl_service::server_id::ensure_server_id(&db).await.unwrap_or_default();
    let name = std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_else(|| "MBL".into());
    let mut buf = [0u8; 512];
    loop {
        let (len, peer) = tokio::select! {
            () = stop.cancelled() => return,
            r = socket.recv_from(&mut buf) => match r {
                Ok(r) => r,
                Err(_) => continue,
            },
        };
        if !is_question(&buf[..len]) || !mbl_remote::classify_ip(peer.ip()).is_lan() {
            continue;
        }
        let on = SettingsRepo::new(db.clone())
            .get(mbl_api::jellyfin::ENABLED_KEY)
            .await
            .ok()
            .flatten()
            .is_some_and(|v| v == "true");
        if !on {
            continue;
        }
        let Some(local) = local_ip_towards(peer).await else { continue };
        let host = match local {
            IpAddr::V6(v6) => format!("[{v6}]"),
            IpAddr::V4(v4) => v4.to_string(),
        };
        let answer = json!({
            "Address": format!("http://{host}:{http_port}"),
            "Id": server_id,
            "Name": format!("{name} (MBL)"),
            "EndpointAddress": null
        });
        let _ = socket.send_to(answer.to_string().as_bytes(), peer).await;
    }
}

#[cfg(test)]
mod tests {
    use super::is_question;

    #[test]
    fn only_the_discovery_question_is_answered() {
        assert!(is_question(b"who is JellyfinServer?"));
        assert!(is_question(b"Who is JellyfinServer?\n"));
        assert!(!is_question(b"who is EmbyServer?"));
        assert!(!is_question(&[0xff, 0xfe]));
    }
}
