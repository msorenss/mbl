use std::collections::BTreeMap;
use std::fmt::Debug;

use camino::Utf8Path;
use mbl_api::logs::{RecentLogs, ServerLogEntry};
use tracing::field::{Field, Visit};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer, Registry, fmt};

use crate::config::LogConfig;

/// Install the global subscriber: stdout plus a daily-rotated file in `logs_dir`.
/// Keep the returned guard alive for the lifetime of the process.
pub fn init(cfg: &LogConfig, logs_dir: &Utf8Path) -> anyhow::Result<(WorkerGuard, RecentLogs)> {
    std::fs::create_dir_all(logs_dir)?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("mbl")
        .filename_suffix("log")
        .max_log_files(14)
        .build(logs_dir)?;
    let (file_writer, guard) = tracing_appender::non_blocking(appender);

    let filter = EnvFilter::try_new(&cfg.level)
        .map_err(|e| anyhow::anyhow!("invalid log.level {:?}: {e}", cfg.level))?;

    let layers: Vec<Box<dyn Layer<Registry> + Send + Sync>> = if cfg.json {
        vec![fmt::layer().json().boxed(), fmt::layer().json().with_writer(file_writer).boxed()]
    } else {
        vec![fmt::layer().boxed(), fmt::layer().with_ansi(false).with_writer(file_writer).boxed()]
    };

    let recent = RecentLogs::default();
    tracing_subscriber::registry()
        .with(layers)
        .with(WebLogLayer(recent.clone()))
        .with(filter)
        .try_init()?;
    Ok((guard, recent))
}

struct WebLogLayer(RecentLogs);

/// MBL's own events: its crates (`mbl_…`) and named targets such as `mbl::npu`.
fn keep_target(target: &str) -> bool {
    target.starts_with("mbl_") || target.starts_with("mbl::")
}

impl<S: tracing::Subscriber> Layer<S> for WebLogLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let metadata = event.metadata();
        if !keep_target(metadata.target()) {
            return;
        }

        let mut fields =
            WebLogFields { ai: metadata.target() == "mbl::ai", ..WebLogFields::default() };
        event.record(&mut fields);
        if let Some(message) = fields.message {
            self.0.record(ServerLogEntry {
                timestamp_ms: mbl_core::time::now_ms(),
                level: metadata.level().as_str().to_ascii_lowercase(),
                target: metadata.target().to_owned(),
                message,
                details: fields.details,
            });
        }
    }
}

#[derive(Default)]
struct WebLogFields {
    /// An AI engine's event (Ollama, ONNX Runtime, whisper.cpp): its model, what it said and
    /// why it failed are kept too, so an administrator can see what went wrong.
    ai: bool,
    message: Option<String>,
    details: BTreeMap<String, String>,
}

/// Text fields kept from `mbl::ai` events, shortened and without control characters.
const AI_TEXT_FIELDS: &[&str] = &["engine", "model", "component", "text", "error", "reason"];

impl WebLogFields {
    fn number(&mut self, field: &Field, value: impl ToString) {
        if matches!(
            field.name(),
            "item_id"
                | "part_id"
                | "library_id"
                | "start_ms"
                | "status"
                | "elapsed_ms"
                | "attempt"
                | "segment_number"
                | "variant_count"
                | "variant_index"
                | "took_ms"
                | "position_ms"
                | "retry_minutes"
                // How well a karaoke file made with AI fits its singing.
                | "covered"
                | "on_start"
                | "used"
                | "one_tone"
                | "fit"
        ) {
            self.details.insert(field.name().to_owned(), value.to_string());
        }
    }
}

impl Visit for WebLogFields {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        // First-party event messages are short descriptions. Untrusted input goes in separate
        // fields, which are excluded unless explicitly allowed here.
        // `%value` fields (Display) arrive here too, so the allowed string fields are checked the
        // same way as in `record_str`.
        if matches!(
            field.name(),
            "message" | "stream_asset" | "service" | "failure" | "npu_model" | "npu_text"
        ) || (self.ai && AI_TEXT_FIELDS.contains(&field.name()))
        {
            let text = format!("{value:?}");
            self.record_str(field, &text);
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = Some(value.chars().filter(|c| !c.is_control()).take(512).collect());
        } else if (field.name() == "stream_asset"
            && matches!(value, "playlist" | "init" | "segment"))
            || (field.name() == "service" && matches!(value, "Radarr" | "Sonarr" | "Lidarr"))
            || (field.name() == "failure"
                && value.len() <= 32
                && value.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
            // Which kind of job: a name from the program, never what it worked on.
            || (field.name() == "kind"
                && value.len() <= 40
                && value.bytes().all(|b| b.is_ascii_lowercase() || b"._-".contains(&b)))
            || (field.name() == "npu_model"
                && value.len() <= 64
                && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
        {
            self.details.insert(field.name().to_owned(), value.to_owned());
        } else if matches!(field.name(), "npu_text" | "service_answer")
            || (self.ai && AI_TEXT_FIELDS.contains(&field.name()))
        {
            // What an NPU model said (a scene description, detected objects, heard speech), so
            // an administrator can follow what it does; or what another service answered a job.
            // Shortened and without control characters.
            let text: String =
                value.chars().map(|c| if c.is_control() { ' ' } else { c }).take(300).collect();
            self.details.insert(field.name().to_owned(), text);
        }
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        if matches!(field.name(), "enabled" | "was_loaded" | "good" | "in_place") {
            self.details.insert(field.name().to_owned(), value.to_string());
        }
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.number(field, format!("{value:.2}"));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.number(field, value);
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.number(field, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn npu_events_reach_the_web_log() {
        assert!(keep_target("mbl::npu"));
        assert!(keep_target("mbl_hailo::runtime"));
        assert!(!keep_target("hyper::proto"));
        assert!(!keep_target("mblx"));
    }

    #[test]
    fn npu_text_and_model_logged_as_display_values_are_kept() {
        let recent = RecentLogs::default();
        let subscriber = tracing_subscriber::registry().with(WebLogLayer(recent.clone()));
        let text = String::from("Two people talk\nin a kitchen.");
        let model = "Qwen3-VL-2B-Instruct.hef";
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                target: "mbl::npu",
                npu_model = %model,
                position_ms = 2_780_000u64,
                took_ms = 14_400u64,
                npu_text = %text,
                secret = %"not kept",
                "NPU described the scene"
            );
        });
        let entries = recent.npu_snapshot();
        assert_eq!(entries.len(), 1);
        let details = &entries[0].details;
        assert_eq!(details.get("npu_model").map(String::as_str), Some(model));
        assert_eq!(
            details.get("npu_text").map(String::as_str),
            Some("Two people talk in a kitchen.")
        );
        assert_eq!(details.get("took_ms").map(String::as_str), Some("14400"));
        assert!(!details.contains_key("secret"));
        assert_eq!(entries[0].message, "NPU described the scene");
    }

    #[test]
    fn why_a_job_or_a_karaoke_file_failed_is_kept_without_what_it_was_about() {
        let mut seen = Vec::new();
        for (name, value) in
            [("kind", "library.scan"), ("kind", "C:/Films"), ("failure", "not_found")]
        {
            let recent = RecentLogs::default();
            let subscriber = tracing_subscriber::registry().with(WebLogLayer(recent.clone()));
            tracing::subscriber::with_default(subscriber, || {
                tracing::info!(target: "mbl::npu", song = "a title", covered = 0.914_f32,
                    fit = Some(2.5_f32), good = false, "karaoke file made");
                if name == "kind" {
                    tracing::info!(target: "mbl::npu", kind = value, error = "secret", "job");
                } else {
                    tracing::info!(target: "mbl::npu", failure = value,
                        service_answer = Some("TMDB returned 500"), "job");
                }
            });
            seen.extend(recent.npu_snapshot().into_iter().map(|entry| entry.details));
        }
        let has =
            |key: &str, value: &str| seen.iter().any(|d| d.get(key).is_some_and(|v| v == value));
        assert!(has("covered", "0.91") && has("fit", "2.50") && has("good", "false"));
        assert!(has("kind", "library.scan") && has("failure", "not_found"));
        assert!(has("service_answer", "TMDB returned 500"));
        assert!(!has("kind", "C:/Films"));
        assert!(seen.iter().all(|d| !d.contains_key("song") && !d.contains_key("error")));
    }

    #[test]
    fn ai_engine_errors_reach_the_ai_log() {
        let recent = RecentLogs::default();
        let subscriber = tracing_subscriber::registry().with(WebLogLayer(recent.clone()));
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(
                target: "mbl::ai",
                model = %"qwen3-vl:4b-instruct",
                status = 500u64,
                error = %"model requires more system memory\n(7.1 GiB)",
                secret = %"not kept",
                "Ollama gave no scene description"
            );
            tracing::warn!(target: "mbl_api::x", error = %"not an AI event", "other");
        });
        let entries = recent.npu_snapshot();
        assert_eq!(entries.len(), 1);
        let details = &entries[0].details;
        assert_eq!(details.get("model").map(String::as_str), Some("qwen3-vl:4b-instruct"));
        assert_eq!(
            details.get("error").map(String::as_str),
            Some("model requires more system memory (7.1 GiB)")
        );
        assert_eq!(details.get("status").map(String::as_str), Some("500"));
        assert!(!details.contains_key("secret"));
    }
}
