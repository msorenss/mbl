use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::extract::{MatchedPath, Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use serde::Serialize;
use utoipa::ToSchema;

const CAPACITY: usize = 1_000;
/// NPU events are kept apart too, so a busy player cannot push them out of the list.
const NPU_CAPACITY: usize = 300;

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServerLogEntry {
    pub timestamp_ms: i64,
    pub level: String,
    pub target: String,
    pub message: String,
    pub details: BTreeMap<String, String>,
}

/// A bounded snapshot of recent operational events for the admin UI.
#[derive(Debug, Clone, Default)]
pub struct RecentLogs {
    all: Arc<Mutex<VecDeque<ServerLogEntry>>>,
    npu: Arc<Mutex<VecDeque<ServerLogEntry>>>,
}

/// Events about the NPU and the AI engines that stand in for it (Ollama, ONNX Runtime,
/// whisper.cpp): what their models saw, said and heard, and when they loaded or failed.
pub fn is_npu_event(target: &str) -> bool {
    target == "mbl::npu" || target == "mbl::ai" || target.starts_with("mbl_hailo")
}

fn push(list: &Mutex<VecDeque<ServerLogEntry>>, capacity: usize, entry: ServerLogEntry) {
    let mut entries = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if entries.len() == capacity {
        entries.pop_front();
    }
    entries.push_back(entry);
}

fn newest_first(list: &Mutex<VecDeque<ServerLogEntry>>) -> Vec<ServerLogEntry> {
    list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().rev().cloned().collect()
}

impl RecentLogs {
    pub fn record(&self, entry: ServerLogEntry) {
        if is_npu_event(&entry.target) {
            push(&self.npu, NPU_CAPACITY, entry.clone());
        }
        push(&self.all, CAPACITY, entry);
    }

    pub(crate) fn snapshot(&self) -> Vec<ServerLogEntry> {
        newest_first(&self.all)
    }

    /// The latest NPU events, newest first.
    pub fn npu_snapshot(&self) -> Vec<ServerLogEntry> {
        newest_first(&self.npu)
    }
}

/// Record failures and meaningful actions using route templates, never request URIs.
pub(crate) async fn log_http(
    State(state): State<crate::AppState>,
    req: Request,
    next: Next,
) -> Response {
    let route = req.extensions().get::<MatchedPath>().cloned();
    let method = match *req.method() {
        Method::GET => "GET",
        Method::HEAD => "HEAD",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::PATCH => "PATCH",
        Method::DELETE => "DELETE",
        _ => "OTHER",
    };
    let started = Instant::now();
    let response = next.run(req).await;
    let status = response.status();
    if let Some(route) = route {
        let path = route.as_str();
        let action = matches!(method, "POST" | "PUT" | "PATCH" | "DELETE")
            && !["/progress", "/heartbeat", "/{file}"].iter().any(|suffix| path.ends_with(suffix));
        if path.starts_with("/api/")
            && path != "/api/v1/system/logs"
            && (action || status.is_client_error() || status.is_server_error())
        {
            let level = if status.is_server_error() {
                "error"
            } else if status.is_client_error() {
                "warn"
            } else {
                "info"
            };
            let mut details = BTreeMap::from([(
                "elapsed_ms".to_owned(),
                started.elapsed().as_millis().to_string(),
            )]);
            if let Some(crate::error::FailureReason(reason)) = response.extensions().get()
                && !reason.contains("://")
            {
                details.insert("reason".to_owned(), reason.chars().take(300).collect());
            }
            state.recent_logs.record(ServerLogEntry {
                timestamp_ms: mbl_core::time::now_ms(),
                level: level.to_owned(),
                target: "mbl_api::http".to_owned(),
                message: format!("{method} {path} → {}", status.as_u16()),
                details,
            });
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(target: &str, n: usize) -> ServerLogEntry {
        ServerLogEntry {
            timestamp_ms: n as i64,
            level: "info".into(),
            target: target.into(),
            message: format!("event {n}"),
            details: BTreeMap::new(),
        }
    }

    #[test]
    fn npu_events_survive_a_flood_of_other_events() {
        let logs = RecentLogs::default();
        logs.record(entry("mbl::npu", 0));
        logs.record(entry("mbl_hailo::runtime", 1));
        logs.record(entry("mbl::ai", 2));
        for n in 3..(CAPACITY + 50) {
            logs.record(entry("mbl_api::http", n));
        }
        let npu = logs.npu_snapshot();
        assert_eq!(npu.len(), 3);
        assert_eq!(npu[0].message, "event 2");
        assert!(logs.snapshot().iter().all(|e| e.target == "mbl_api::http"));
        assert_eq!(logs.snapshot().len(), CAPACITY);
    }
}
