//! MCP System tools: `get_server_info`, `get_health`, `get_logs`.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use camino::Utf8PathBuf;
use mbl_auth::tokens::Scope;
use mbl_platform::PlatformProfile;
use mbl_service::Services;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::audit::is_sensitive_key;
use crate::caller::Caller;
use crate::server::{
    CallToolResult, JsonRpcError, RegisteredTool, ToolAnnotations, ToolDefinition,
};

pub fn definitions() -> Vec<RegisteredTool> {
    vec![
        RegisteredTool {
            scope: Scope::Read,
            definition: ToolDefinition {
                name: "get_server_info".into(),
                description: "Get MBL server version, OS, architecture, and platform profile."
                    .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }),
                annotations: Some(ToolAnnotations {
                    title: Some("Get Server Info".into()),
                    read_only_hint: Some(true),
                    destructive_hint: Some(false),
                    idempotent_hint: Some(true),
                    open_world_hint: Some(false),
                }),
            },
        },
        RegisteredTool {
            scope: Scope::Read,
            definition: ToolDefinition {
                name: "get_health".into(),
                description: "Get server health, runtime resource stats, and active playback session count.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }),
                annotations: Some(ToolAnnotations {
                    title: Some("Get Server Health".into()),
                    read_only_hint: Some(true),
                    destructive_hint: Some(false),
                    idempotent_hint: Some(true),
                    open_world_hint: Some(false),
                }),
            },
        },
        RegisteredTool {
            scope: Scope::Read,
            definition: ToolDefinition {
                name: "get_logs".into(),
                description: "Get the most recent server log lines, oldest first, with optional filtering by level, timestamp, or content. Secrets and passwords are automatically redacted.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "level": { "type": "string", "description": "Lowest log level to return: 'error', 'warn' (also errors), 'info', 'debug' or 'trace'" },
                        "since": { "type": "integer", "description": "Filter log events occurring on or after this timestamp in milliseconds" },
                        "contains": { "type": "string", "description": "Case-insensitive substring filter for log message" },
                        "limit": { "type": "integer", "description": "Maximum number of lines to return (default 100, max 500)" }
                    },
                    "additionalProperties": false
                }),
                annotations: Some(ToolAnnotations {
                    title: Some("Get Logs".into()),
                    read_only_hint: Some(true),
                    destructive_hint: Some(false),
                    idempotent_hint: Some(true),
                    open_world_hint: Some(false),
                }),
            },
        },
    ]
}

pub async fn execute(
    tool_name: &str,
    args: &Value,
    caller: &Caller,
    services: &Services,
    logs_dir: Option<&Utf8PathBuf>,
) -> Result<CallToolResult, JsonRpcError> {
    match tool_name {
        "get_server_info" => {
            let profile: PlatformProfile = mbl_platform::system::detect_profile();
            let npu_profile = services.hw.fingerprint().npu_profile;
            let info = json!({
                "name": "MBL",
                "version": env!("CARGO_PKG_VERSION"),
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "platformProfile": profile,
                "npuProfile": npu_profile,
            });
            Ok(CallToolResult::structured(
                &info,
                format!(
                    "MBL {} on {}/{} ({:?}, NPU: {:?})",
                    env!("CARGO_PKG_VERSION"),
                    std::env::consts::OS,
                    std::env::consts::ARCH,
                    profile,
                    npu_profile
                ),
            ))
        }
        "get_health" => {
            let active = services.playback.list_active(&caller.actor).len();
            let health = services.intelligence.system_health(active);
            Ok(CallToolResult::structured(
                &health,
                format!(
                    "Server health: {}, {active} active session(s), temp={:?} °C, idle_paused={}",
                    health.status, health.thermal.temperature_c, health.thermal.idle_jobs_paused
                ),
            ))
        }
        "get_logs" => {
            let level = match args.get("level").and_then(Value::as_str) {
                Some(name) => Some(level_rank(name).ok_or_else(|| {
                    JsonRpcError::invalid_params(format!("unknown log level: {name}"))
                })?),
                None => None,
            };
            let filter = LogFilter {
                level,
                since_ms: args.get("since").and_then(Value::as_i64),
                contains: args
                    .get("contains")
                    .and_then(Value::as_str)
                    .map(|s| s.to_ascii_lowercase()),
            };
            let limit =
                args.get("limit").and_then(Value::as_u64).unwrap_or(100).clamp(1, 500) as usize;

            let lines = logs_dir
                .map(|dir| read_log_lines(dir.as_std_path(), &filter, limit))
                .unwrap_or_default();

            let summary = format!("Found {} log line(s)", lines.len());
            Ok(CallToolResult::structured(
                &json!({
                    "lines": lines,
                    "count": lines.len(),
                }),
                summary,
            ))
        }
        _ => Err(JsonRpcError::invalid_params(format!("unknown system tool: {tool_name}"))),
    }
}

#[derive(Default)]
struct LogFilter {
    /// Rank of the lowest level to keep, see [`level_rank`].
    level: Option<u8>,
    since_ms: Option<i64>,
    /// In lower case.
    contains: Option<String>,
}

/// How serious a level is: a higher number is more serious.
fn level_rank(name: &str) -> Option<u8> {
    match name.to_ascii_lowercase().as_str() {
        "trace" => Some(0),
        "debug" => Some(1),
        "info" => Some(2),
        "warn" | "warning" => Some(3),
        "error" => Some(4),
        _ => None,
    }
}

/// When a log line was written (Unix milliseconds) and the rank of its level, from the text
/// format (`<time>  INFO target: message`) or the JSON one. `None` for a line that continues
/// the one before it.
fn log_line_head(line: &str) -> Option<(i64, u8)> {
    let at = |text: &str| {
        let time = OffsetDateTime::parse(text, &Rfc3339).ok()?;
        i64::try_from(time.unix_timestamp_nanos() / 1_000_000).ok()
    };
    if line.starts_with('{') {
        let entry: Value = serde_json::from_str(line).ok()?;
        return Some((at(entry["timestamp"].as_str()?)?, level_rank(entry["level"].as_str()?)?));
    }
    let mut words = line.split_whitespace();
    Some((at(words.next()?)?, level_rank(words.next()?)?))
}

/// The newest `limit` lines that pass the filter, in the order they were written.
fn read_log_lines(dir: &Path, filter: &LogFilter, limit: usize) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .filter_map(std::result::Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "log"))
        .collect();
    files.sort();

    // One file per day: from the newest back until there are enough lines.
    let mut found: VecDeque<String> = VecDeque::new();
    for file_path in files.iter().rev() {
        let room = limit - found.len();
        if room == 0 {
            break;
        }
        let Ok(file) = File::open(file_path) else {
            continue;
        };
        let mut newest: VecDeque<String> = VecDeque::new();
        let mut reached_start = false;
        let mut head = None;
        for line in BufReader::new(file).lines().map_while(std::result::Result::ok) {
            head = log_line_head(&line).or(head);
            if let Some(since) = filter.since_ms
                && head.is_none_or(|(at, _)| at < since)
            {
                reached_start = true;
                continue;
            }
            if let Some(lowest) = filter.level
                && head.is_none_or(|(_, level)| level < lowest)
            {
                continue;
            }
            if let Some(needle) = &filter.contains
                && !line.to_ascii_lowercase().contains(needle)
            {
                continue;
            }
            if newest.len() == room {
                newest.pop_front();
            }
            newest.push_back(line);
        }
        newest.append(&mut found);
        found = newest;
        if reached_start {
            break;
        }
    }
    found.iter().map(|line| redact_log_line(&hosts_only(line))).collect()
}

/// Web addresses cut to their host. Logs written before MBL 3.1.1 hold whole addresses, with
/// the household's IP address and signatures in them.
fn hosts_only(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | ')' | '>' | ','))
            .unwrap_or(after.len());
        let (address, next) = after.split_at(end);
        let host = &address[..address.find(['/', '?', '#']).unwrap_or(address.len())];
        out.push_str(host.rsplit('@').next().unwrap_or(host));
        if host.len() < address.len() {
            out.push_str("/…");
        }
        rest = next;
    }
    out.push_str(rest);
    out
}

fn redact_log_line(line: &str) -> String {
    // If line is JSON format, try parsing and redacting values with sensitive keys
    if let Ok(mut v) = serde_json::from_str::<Value>(line) {
        redact_json_value(&mut v);
        return serde_json::to_string(&v).unwrap_or_else(|_| line.to_owned());
    }

    // Otherwise, perform basic redaction for token/secret/password substrings
    let mut redacted = line.to_owned();
    for word in ["token=", "password=", "secret=", "key="] {
        if let Some(idx) = redacted.to_ascii_lowercase().find(word) {
            let val_start = idx + word.len();
            let val_end = redacted[val_start..]
                .find(|c: char| c.is_whitespace() || c == '&' || c == ',' || c == '"')
                .map(|off| val_start + off)
                .unwrap_or(redacted.len());
            if val_end > val_start {
                redacted.replace_range(val_start..val_end, "[REDACTED]");
            }
        }
    }
    redacted
}

fn redact_json_value(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, val) in map.iter_mut() {
                if is_sensitive_key(k) {
                    *val = Value::String("[REDACTED]".into());
                } else {
                    redact_json_value(val);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                redact_json_value(item);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn addresses_in_older_logs_are_cut_to_their_host() {
        assert_eq!(
            hosts_only(
                "failed url=https://r1.example.com/videoplayback?ip=203.0.113.7&sig=abc error=x"
            ),
            "failed url=https://r1.example.com/… error=x"
        );
        assert_eq!(
            hosts_only(r#"{"a":"http://me:pw@nas.local:8096","b":"rtsp://cam/1"}"#),
            r#"{"a":"http://nas.local:8096","b":"rtsp://cam/…"}"#
        );
        assert_eq!(hosts_only("no address: 12:30"), "no address: 12:30");
    }

    const YESTERDAY: &str = "\
2026-12-24T23:59:58.000000Z  INFO mbl_server: one
2026-12-24T23:59:59.000000Z ERROR mbl_server: two
";
    const TODAY: &str = "\
2026-12-25T09:07:09.000000Z  INFO mbl_jobs::runner: job failed, will retry error=busy
2026-12-25T09:07:10.500000Z  WARN mbl_jobs::runner: job failed permanently
  a second line of the warning
2026-12-25T09:07:11.000000Z  INFO mbl_server: ready token=abc
";

    fn read(filter: &LogFilter, limit: usize) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mbl.2026-12-24.log"), YESTERDAY).unwrap();
        std::fs::write(dir.path().join("mbl.2026-12-25.log"), TODAY).unwrap();
        read_log_lines(dir.path(), filter, limit)
    }

    #[test]
    fn the_newest_lines_come_in_the_order_they_were_written() {
        let all = read(&LogFilter::default(), 100);
        assert_eq!(all.len(), 6);
        assert!(all[0].ends_with("one"));
        assert!(all[5].ends_with("ready token=[REDACTED]"));
        assert_eq!(read(&LogFilter::default(), 5), all[1..]);
        assert_eq!(read(&LogFilter::default(), 1), all[5..]);
    }

    #[test]
    fn a_level_is_the_lines_own_and_not_a_word_in_its_text() {
        let errors = read(&LogFilter { level: level_rank("error"), ..LogFilter::default() }, 100);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].ends_with("two"));

        let warnings = read(&LogFilter { level: level_rank("WARN"), ..LogFilter::default() }, 100);
        assert_eq!(warnings.len(), 3);
        assert!(warnings[2].contains("a second line"));
    }

    #[test]
    fn nothing_from_before_the_given_time_is_returned() {
        // 2026-12-25T09:07:10.500Z
        let since_ms = Some(1_798_189_630_500);
        let lines = read(&LogFilter { since_ms, ..LogFilter::default() }, 100);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].ends_with("failed permanently"));

        let contains = Some("ready".to_owned());
        let lines = read(&LogFilter { since_ms, contains, ..LogFilter::default() }, 100);
        assert_eq!(lines.len(), 1);
    }

    #[test]
    fn json_logs_are_read_the_same_way() {
        let line = r#"{"timestamp":"2026-12-25T09:07:10.500000Z","level":"WARN","fields":{"message":"error"}}"#;
        assert_eq!(log_line_head(line), Some((1_798_189_630_500, 3)));
        assert_eq!(log_line_head("  a second line of the warning"), None);
    }
}
