//! Sign-in with a Tailscale identity (M6.7, PLAN §13.4).
//!
//! The local `tailscaled` is asked who has the address a request comes from (`whois`). The
//! `Tailscale-User-*` headers that `tailscale serve` adds are never read: another proxy on the
//! same machine passes them on from whoever wrote them, and `whois` gives the same answer from
//! the address that Serve puts in `X-Forwarded-For`.

use mbl_core::{Error, Result};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

use crate::network::{NetworkClass, classify_ip};
use crate::tailscale::TailscaleClient;

/// Authenticated identity derived from Tailscale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailscaleAuthIdentity {
    pub login_name: String,
    pub display_name: String,
    pub node_name: Option<String>,
}

/// The person at a tailnet address. `None` for other addresses and for machines with a tag,
/// which belong to nobody: they would all share one account.
pub async fn resolve_tailnet_peer_identity(
    client: &TailscaleClient,
    peer_ip: IpAddr,
) -> Result<Option<TailscaleAuthIdentity>> {
    if classify_ip(peer_ip) != NetworkClass::Tailnet {
        return Ok(None);
    }
    let whois = match client.whois(&peer_ip.to_string()).await {
        Ok(whois) => whois,
        Err(Error::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    if whois.is_tagged {
        return Ok(None);
    }
    Ok(Some(TailscaleAuthIdentity {
        login_name: whois.login_name,
        display_name: whois.display_name,
        node_name: Some(whois.node_name),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tailscale::MockTailscaleTransport;
    use std::sync::Arc;

    #[tokio::test]
    async fn a_person_is_known_by_their_address_and_a_tagged_machine_is_nobody() {
        let mock = Arc::new(MockTailscaleTransport::default());
        let whois = r#"{
            "UserProfile": { "LoginName": "charlie@example.com", "DisplayName": "Charlie C" },
            "Node": {
                "Name": "charlie-laptop.tail1.ts.net.",
                "ComputedName": "charlie-laptop",
                "Addresses": ["100.64.0.10/32"]
            }
        }"#;
        *mock.whois_response.write().await = Some(whois.into());
        let client = TailscaleClient::new(mock.clone());
        let tailnet: IpAddr = "100.64.0.10".parse().unwrap();
        assert_eq!(
            resolve_tailnet_peer_identity(&client, tailnet).await.unwrap(),
            Some(TailscaleAuthIdentity {
                login_name: "charlie@example.com".into(),
                display_name: "Charlie C".into(),
                node_name: Some("charlie-laptop".into()),
            })
        );
        let lan: IpAddr = "192.168.1.10".parse().unwrap();
        assert_eq!(resolve_tailnet_peer_identity(&client, lan).await.unwrap(), None);

        let tagged = r#"{
            "UserProfile": { "LoginName": "tagged-devices", "DisplayName": "Tagged Devices" },
            "Node": { "Name": "nas.tail1.ts.net.", "Tags": ["tag:server"] }
        }"#;
        *mock.whois_response.write().await = Some(tagged.into());
        assert_eq!(resolve_tailnet_peer_identity(&client, tailnet).await.unwrap(), None);
    }
}
