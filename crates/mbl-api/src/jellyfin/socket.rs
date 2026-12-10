//! Jellyfin's `/socket` WebSocket. Clients reconnect over and over without it. MBL sends
//! no remote-control messages here; it asks for keep-alives and answers them.

use std::time::Duration;

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::get;
use serde_json::{Value, json};

use super::auth::JfUser;
use crate::AppState;

/// Seconds between keep-alives the client is asked for.
const KEEP_ALIVE_SECS: u64 = 60;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/socket", get(socket))
}

async fn socket(_auth: JfUser, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(run)
}

fn message(kind: &str, data: Value) -> Message {
    let id = format!("{:032x}", rand_id());
    Message::Text(json!({ "MessageType": kind, "MessageId": id, "Data": data }).to_string().into())
}

/// A message id: unique within this server run, which is all clients need.
fn rand_id() -> u128 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let started = mbl_core::time::now_ms().unsigned_abs();
    (u128::from(started) << 64)
        | u128::from(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

async fn run(mut socket: WebSocket) {
    if socket.send(message("ForceKeepAlive", json!(KEEP_ALIVE_SECS))).await.is_err() {
        return;
    }
    // A client that stays silent for two intervals is gone.
    let silence = Duration::from_secs(KEEP_ALIVE_SECS * 2);
    loop {
        let next = tokio::time::timeout(silence, socket.recv()).await;
        let Ok(Some(Ok(msg))) = next else { return };
        match msg {
            Message::Text(text) => {
                let kind = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| v.get("MessageType").and_then(Value::as_str).map(str::to_owned));
                if kind.as_deref() == Some("KeepAlive")
                    && socket.send(message("KeepAlive", Value::Null)).await.is_err()
                {
                    return;
                }
            }
            Message::Close(_) => return,
            _ => {}
        }
    }
}
