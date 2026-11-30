//! Failure counting and pausing per plugin.

use std::sync::Mutex;

use mbl_core::plugin_api::{PluginError, PluginErrorCode};
use serde::Serialize;

use crate::CallError;

/// Consecutive failures before a plugin is paused.
const FAILURES_BEFORE_PAUSE: u32 = 5;
const FIRST_PAUSE_MS: i64 = 60_000;
const MAX_PAUSE_MS: i64 = 60 * 60_000;
const MAX_RATE_LIMIT_PAUSE_MS: i64 = 24 * 60 * 60_000;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginHealth {
    pub calls: u64,
    pub failures: u64,
    pub consecutive_failures: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused_until_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error_at_ms: Option<i64>,
}

#[derive(Debug, Default)]
pub(crate) struct Health(Mutex<PluginHealth>);

impl Health {
    fn lock(&self) -> std::sync::MutexGuard<'_, PluginHealth> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn snapshot(&self) -> PluginHealth {
        let mut h = self.lock().clone();
        if h.paused_until_ms.is_some_and(|until| until <= mbl_core::time::now_ms()) {
            h.paused_until_ms = None;
        }
        h
    }

    pub(crate) fn check(&self) -> Result<(), CallError> {
        let h = self.lock();
        match h.paused_until_ms {
            Some(until) if until > mbl_core::time::now_ms() => Err(CallError::Paused {
                until_ms: until,
                reason: h.last_error.clone().unwrap_or_else(|| "repeated failures".into()),
            }),
            _ => Ok(()),
        }
    }

    pub(crate) fn success(&self) {
        let mut h = self.lock();
        h.calls += 1;
        h.consecutive_failures = 0;
        h.paused_until_ms = None;
    }

    /// An error answer. Only service failures count towards pausing; a rate limit pauses for
    /// the time the plugin asked for.
    pub(crate) fn plugin_error(&self, error: &PluginError) {
        match error.code {
            PluginErrorCode::NotFound
            | PluginErrorCode::InvalidInput
            | PluginErrorCode::Unsupported => self.success(),
            PluginErrorCode::RateLimited => {
                let mut h = self.lock();
                h.calls += 1;
                let wait = error
                    .retry_after_ms
                    .map(|ms| i64::try_from(ms).unwrap_or(i64::MAX))
                    .unwrap_or(FIRST_PAUSE_MS)
                    .clamp(1_000, MAX_RATE_LIMIT_PAUSE_MS);
                let now = mbl_core::time::now_ms();
                h.paused_until_ms = Some(now + wait);
                h.last_error = Some(format!("rate limited: {}", error.message));
                h.last_error_at_ms = Some(now);
            }
            PluginErrorCode::NotConfigured
            | PluginErrorCode::Unavailable
            | PluginErrorCode::Internal => self.failure(&error.message),
        }
    }

    pub(crate) fn failure(&self, why: &str) {
        let mut h = self.lock();
        let now = mbl_core::time::now_ms();
        h.calls += 1;
        h.failures += 1;
        h.consecutive_failures = h.consecutive_failures.saturating_add(1);
        h.last_error = Some(why.chars().take(500).collect());
        h.last_error_at_ms = Some(now);
        if h.consecutive_failures >= FAILURES_BEFORE_PAUSE {
            let doublings = (h.consecutive_failures - FAILURES_BEFORE_PAUSE).min(10);
            let wait = (FIRST_PAUSE_MS << doublings).min(MAX_PAUSE_MS);
            h.paused_until_ms = Some(now + wait);
        }
    }
}
