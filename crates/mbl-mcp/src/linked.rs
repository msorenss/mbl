//! Calls another MBL's MCP tools for linked servers (`mbl_service::linked_servers`).

use mbl_core::{Error, Result};
use mbl_service::linked_servers::LinkedServerClient;
use serde_json::Value;

use crate::transport::McpClient;

/// Opens an MCP session per call: links are used now and then, and a fresh session never
/// carries state from an earlier one.
#[derive(Debug, Default, Clone, Copy)]
pub struct McpLinkedClient;

#[async_trait::async_trait]
impl LinkedServerClient for McpLinkedClient {
    async fn call(&self, url: &str, token: &str, tool: &str, args: Value) -> Result<Value> {
        let mut client = McpClient::connect_http(url, Some(token.to_owned()))?;
        client.initialize().await.map_err(|e| match e {
            Error::Unauthorized => refused(),
            Error::External(reason) if reason.contains("error sending request") => {
                Error::Unavailable(format!(
                    "no server answers at {url}; check the address, and that it is on"
                ))
            }
            e => Error::Unavailable(format!(
                "could not reach MBL at {url}: {}",
                short(&e.to_string())
            )),
        })?;
        let result = client.call_tool(tool, args).await.map_err(|e| {
            match e {
                Error::Unauthorized => return refused(),
                Error::Forbidden => {
                    return Error::External(
                        "its token may not do this; make one there with the scopes read and playback"
                            .into(),
                    );
                }
                _ => {}
            }
            // "validation: JSON-RPC error -32603: service unavailable (retry later): …" → the
            // other server's own reason.
            let text = e.to_string();
            let reason = text.rsplit(": ").next().unwrap_or(&text);
            Error::Unavailable(short(reason))
        })?;
        if result.is_error {
            let text: Vec<&str> = result.content.iter().map(|c| c.text.as_str()).collect();
            return Err(Error::External(short(&text.join(" "))));
        }
        Ok(result.structured_content.unwrap_or(Value::Null))
    }
}

fn refused() -> Error {
    Error::External("the token is not valid there (any more); make a new one on that server".into())
}

fn short(text: &str) -> String {
    text.chars().take(300).collect()
}
