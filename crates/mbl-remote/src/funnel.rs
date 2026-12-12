//! Tailscale Funnel: makes MBL reachable from the internet at `https://<node>.ts.net` without
//! opening a port, through Tailscale's relays. MBL only edits its own entry in the node's
//! Serve configuration (an HTTPS port whose `/` goes to MBL) and leaves the rest as it is.

use mbl_core::{Error, Result};
use serde_json::{Map, Value, json};

/// The ports Funnel accepts, in the order MBL tries them.
pub const FUNNEL_PORTS: [u16; 3] = [443, 8443, 10000];

/// Capability names a node needs from its tailnet's policy.
pub const CAP_FUNNEL: &str = "https://tailscale.com/cap/funnel";
pub const CAP_HTTPS: &str = "https";

/// Where Funnel sends traffic for MBL.
pub fn proxy_target(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

fn is_ours(web: &Value, target: &str) -> bool {
    let Some(handlers) = web["Handlers"].as_object() else { return false };
    handlers.len() == 1 && handlers.get("/").and_then(|h| h["Proxy"].as_str()) == Some(target)
}

/// The port on which Funnel sends this node's traffic to MBL, if it is on.
pub fn mbl_funnel_port(config: &Value, host: &str, target: &str) -> Option<u16> {
    FUNNEL_PORTS.into_iter().find(|port| {
        let key = format!("{host}:{port}");
        is_ours(&config["Web"][&key], target) && config["AllowFunnel"][&key].as_bool() == Some(true)
    })
}

fn object<'a>(config: &'a mut Value, key: &str) -> &'a mut Map<String, Value> {
    if !config[key].is_object() {
        config[key] = json!({});
    }
    config[key].as_object_mut().unwrap_or_else(|| unreachable!("just made an object"))
}

/// Turns Funnel on for MBL on the first free Funnel port; returns the new config and port.
pub fn with_funnel(mut config: Value, host: &str, target: &str) -> Result<(Value, u16)> {
    if !config.is_object() {
        config = json!({});
    }
    if let Some(port) = mbl_funnel_port(&config, host, target) {
        return Ok((config, port));
    }
    let port = FUNNEL_PORTS
        .into_iter()
        .find(|port| {
            let key = format!("{host}:{port}");
            let tcp = &config["TCP"][port.to_string()];
            let web = &config["Web"][&key];
            (tcp.is_null() || tcp["HTTPS"].as_bool() == Some(true))
                && (web.is_null() || is_ours(web, target))
        })
        .ok_or_else(|| {
            Error::Conflict(
                "Tailscale Serve already uses ports 443, 8443 and 10000 on this machine".into(),
            )
        })?;
    let key = format!("{host}:{port}");
    object(&mut config, "TCP").insert(port.to_string(), json!({ "HTTPS": true }));
    object(&mut config, "Web")
        .insert(key.clone(), json!({ "Handlers": { "/": { "Proxy": target } } }));
    object(&mut config, "AllowFunnel").insert(key, json!(true));
    Ok((config, port))
}

/// Turns Funnel off for MBL, leaving everything else in the Serve configuration.
pub fn without_funnel(mut config: Value, host: &str, target: &str) -> Value {
    if !config.is_object() {
        return json!({});
    }
    for port in FUNNEL_PORTS {
        let key = format!("{host}:{port}");
        if !is_ours(&config["Web"][&key], target) {
            continue;
        }
        for (table, entry) in
            [("Web", key.clone()), ("AllowFunnel", key.clone()), ("TCP", port.to_string())]
        {
            if let Some(map) = config[table].as_object_mut() {
                map.remove(&entry);
            }
        }
    }
    if let Some(map) = config.as_object_mut() {
        map.retain(|_, v| !(v.is_object() && v.as_object().is_some_and(Map::is_empty)));
    }
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "pi.tail1.ts.net";

    #[test]
    fn funnel_is_added_on_a_free_port_and_removed_again() {
        let target = proxy_target(8420);
        let (config, port) = with_funnel(json!({}), HOST, &target).unwrap();
        assert_eq!(port, 443);
        assert_eq!(config["TCP"]["443"]["HTTPS"], true);
        assert_eq!(config["Web"]["pi.tail1.ts.net:443"]["Handlers"]["/"]["Proxy"], target);
        assert_eq!(config["AllowFunnel"]["pi.tail1.ts.net:443"], true);
        assert_eq!(mbl_funnel_port(&config, HOST, &target), Some(443));
        // Turning it on again changes nothing.
        let (again, _) = with_funnel(config.clone(), HOST, &target).unwrap();
        assert_eq!(again, config);
        assert_eq!(without_funnel(config, HOST, &target), json!({}));
    }

    #[test]
    fn other_serve_entries_are_kept_and_skipped() {
        let target = proxy_target(8420);
        let existing = json!({
            "TCP": { "443": { "HTTPS": true }, "22": { "TCPForward": "127.0.0.1:22" } },
            "Web": { "pi.tail1.ts.net:443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:8123" } } } },
        });
        let (config, port) = with_funnel(existing.clone(), HOST, &target).unwrap();
        assert_eq!(port, 8443);
        assert_eq!(config["Web"]["pi.tail1.ts.net:443"], existing["Web"]["pi.tail1.ts.net:443"]);
        assert_eq!(config["TCP"]["22"], existing["TCP"]["22"]);
        assert!(config["AllowFunnel"]["pi.tail1.ts.net:443"].is_null());
        assert_eq!(without_funnel(config, HOST, &target), existing);
        // A tailnet-only Serve entry for MBL (no Funnel) is not "on".
        let tailnet_only = json!({
            "Web": { "pi.tail1.ts.net:443": { "Handlers": { "/": { "Proxy": target } } } },
        });
        assert_eq!(mbl_funnel_port(&tailnet_only, HOST, &target), None);
    }

    #[test]
    fn all_ports_taken_is_a_conflict() {
        let mut config = json!({ "TCP": {} });
        for port in FUNNEL_PORTS {
            config["TCP"][port.to_string()] = json!({ "TCPForward": "127.0.0.1:9" });
        }
        assert!(with_funnel(config, HOST, &proxy_target(8420)).is_err());
    }
}
