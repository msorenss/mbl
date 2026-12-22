//! Plugin runtime for plugin ABI 1 (`mbl_core::plugin_api`).
//!
//! WASM plugins run in-process with Extism. They have no WASI, no file system and no direct
//! network: HTTP goes through [`PluginHttp`] and only to the hosts their manifest lists.
//! External plugins are services the admin runs; MBL calls `POST {base}/v1/call`.
//!
//! [`PluginHost`] keeps the loaded plugins, applies per-call limits, validates answers and
//! pauses a plugin that keeps failing.

mod external;
mod health;
pub mod install;
pub mod repository;
mod wasm;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use mbl_core::plugin_api::{
    Capability, HostHttpRequest, HostHttpResponse, PLUGIN_ABI, PluginError, PluginErrorCode,
    PluginKind, PluginManifestV1, PluginRequest, PluginResponse,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::RwLock;

pub use external::ExternalConfig;
use health::Health;
pub use health::PluginHealth;

/// Largest `.wasm` module MBL loads.
pub const MAX_WASM_BYTES: u64 = 32 * 1024 * 1024;
/// Largest request or answer exchanged with a plugin.
pub const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;

/// HTTP for WASM plugins. The host has already checked the scheme and the first host against
/// the manifest; implementations must check every redirect with `allowed` and refuse private
/// and reserved addresses.
#[async_trait]
pub trait PluginHttp: std::fmt::Debug + Send + Sync {
    async fn request(
        &self,
        request: HostHttpRequest,
        allowed: &[String],
        max_bytes: usize,
    ) -> Result<HostHttpResponse, String>;

    /// Download a repository index or package from any public `https` host (redirects
    /// included), at most `max_bytes`.
    async fn download(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, String>;
}

/// An HTTP implementation that refuses everything; for hosts without network.
#[derive(Debug, Default)]
pub struct NoHttp;

#[async_trait]
impl PluginHttp for NoHttp {
    async fn request(
        &self,
        request: HostHttpRequest,
        _allowed: &[String],
        _max_bytes: usize,
    ) -> Result<HostHttpResponse, String> {
        Err(format!("network access is disabled; request to {} refused", request.url))
    }

    async fn download(&self, url: &str, _max_bytes: usize) -> Result<Vec<u8>, String> {
        Err(format!("network access is disabled; download of {url} refused"))
    }
}

/// Keeps small texts for WASM plugins between calls. The host has already checked the sizes of
/// the key and the value; implementations cap what one plugin holds in all.
#[async_trait]
pub trait PluginStorage: std::fmt::Debug + Send + Sync {
    async fn get(&self, plugin: &str, key: &str) -> Result<Option<String>, String>;
    /// `None` deletes the key.
    async fn set(&self, plugin: &str, key: &str, value: Option<&str>) -> Result<(), String>;
}

/// For hosts without a database: nothing can be saved.
#[derive(Debug, Default)]
pub struct NoStorage;

#[async_trait]
impl PluginStorage for NoStorage {
    async fn get(&self, _plugin: &str, _key: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    async fn set(&self, _plugin: &str, _key: &str, _value: Option<&str>) -> Result<(), String> {
        Err("this host keeps nothing for plugins".into())
    }
}

/// Limits applied to every call.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub timeout: Duration,
    /// WASM linear memory, in 64 KiB pages.
    pub memory_pages: u32,
    /// HTTP requests one call may make.
    pub http_requests_per_call: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self { timeout: Duration::from_secs(10), memory_pages: 1024, http_requests_per_call: 16 }
    }
}

/// How long MBL waits for an external plugin's `online.resolve` answer. An extractor such as
/// yt-dlp solves the site's JavaScript check, may try several clients and checks each stream
/// before it answers: 10 s or more for one YouTube video. It stays below the 45 s MBL allows for
/// preparing an online stream, so a slow extractor still leaves time for the stream itself.
pub const EXTERNAL_RESOLVE_TIMEOUT: Duration = Duration::from_secs(40);

/// The time limit for one call to an external plugin: [`EXTERNAL_RESOLVE_TIMEOUT`] for
/// `online.resolve` (never shorter than the host's limit), the host's limit for everything else.
pub(crate) fn external_timeout(capability: Capability, limits: Limits) -> Duration {
    if capability == Capability::OnlineResolve {
        limits.timeout.max(EXTERNAL_RESOLVE_TIMEOUT)
    } else {
        limits.timeout
    }
}

/// Why a call produced no answer.
#[derive(Debug, Clone, PartialEq)]
pub enum CallError {
    NotInstalled,
    /// The plugin is paused until `until_ms` (Unix ms) after repeated failures or a rate limit.
    Paused {
        until_ms: i64,
        reason: String,
    },
    /// The plugin does not declare the capability, or the call is not part of it.
    Unsupported(String),
    /// The plugin answered with an error.
    Plugin(PluginError),
    /// The call failed: trap, timeout, transport error or an invalid answer.
    Failed(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotInstalled => write!(f, "plugin is not installed"),
            Self::Paused { reason, .. } => write!(f, "plugin is paused: {reason}"),
            Self::Unsupported(why) => write!(f, "unsupported: {why}"),
            Self::Plugin(e) => write!(f, "plugin error ({:?}): {}", e.code, e.message),
            Self::Failed(why) => write!(f, "plugin call failed: {why}"),
        }
    }
}

impl std::error::Error for CallError {}

impl From<CallError> for mbl_core::Error {
    fn from(e: CallError) -> Self {
        match e {
            CallError::NotInstalled => Self::NotFound,
            CallError::Plugin(PluginError { code: PluginErrorCode::NotFound, .. }) => {
                Self::NotFound
            }
            CallError::Plugin(PluginError {
                code: PluginErrorCode::InvalidInput, message, ..
            })
            | CallError::Unsupported(message) => Self::Validation(message),
            other => Self::Unavailable(other.to_string()),
        }
    }
}

/// Where a loaded plugin came from.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum PluginSource {
    /// An unpacked package directory.
    Package { dir: PathBuf, sha256: String },
    /// An external service.
    External { base_url: String },
}

/// What the admin view and MCP show about a loaded plugin.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginStatus {
    pub manifest: PluginManifestV1,
    pub source: PluginSource,
    pub health: PluginHealth,
}

enum Runtime {
    Wasm(wasm::WasmPlugin),
    External(external::ExternalPlugin),
}

struct Loaded {
    manifest: PluginManifestV1,
    source: PluginSource,
    runtime: Runtime,
    health: Health,
}

/// The loaded plugins and the policy around calling them.
#[derive(Clone)]
pub struct PluginHost {
    http: Arc<dyn PluginHttp>,
    storage: Arc<dyn PluginStorage>,
    limits: Limits,
    plugins: Arc<RwLock<BTreeMap<String, Arc<Loaded>>>>,
    counter: Arc<AtomicU64>,
}

impl std::fmt::Debug for PluginHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost").field("limits", &self.limits).finish_non_exhaustive()
    }
}

/// Result of [`PluginHost::load_installed`].
#[derive(Debug, Default)]
pub struct LoadReport {
    pub loaded: Vec<String>,
    /// `(directory, reason)` for every package that was skipped.
    pub skipped: Vec<(PathBuf, String)>,
}

impl PluginHost {
    pub fn new(http: Arc<dyn PluginHttp>, limits: Limits) -> Self {
        Self {
            http,
            storage: Arc::new(NoStorage),
            limits,
            plugins: Arc::new(RwLock::new(BTreeMap::new())),
            counter: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn with_storage(mut self, storage: Arc<dyn PluginStorage>) -> Self {
        self.storage = storage;
        self
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Load every active package under `root`. Layout: `<root>/<id>/<version>/mbl-plugin.toml`
    /// with `<root>/<id>/active` holding the version to load. `accept` decides per manifest
    /// (approval, enabled); broken or refused packages are skipped and reported and never stop
    /// the others.
    pub async fn load_installed(
        &self,
        root: &Path,
        accept: &(dyn Fn(&PluginManifestV1) -> Result<(), String> + Sync),
    ) -> LoadReport {
        let mut report = LoadReport::default();
        let Ok(entries) = std::fs::read_dir(root) else {
            return report;
        };
        let mut dirs: Vec<PathBuf> =
            entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for dir in dirs {
            let Some(active) = install::active_version(&dir) else {
                report.skipped.push((dir, "no valid active version".into()));
                continue;
            };
            let package = dir.join(&active);
            let expected = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let outcome = self.prepare_package(&package).and_then(|loaded| {
                if loaded.manifest.id != expected {
                    return Err(format!(
                        "manifest id '{}' is not '{expected}'",
                        loaded.manifest.id
                    ));
                }
                accept(&loaded.manifest)?;
                Ok(loaded)
            });
            match outcome {
                Ok(loaded) => {
                    self.plugins.write().await.insert(expected.clone(), Arc::new(loaded));
                    report.loaded.push(expected);
                }
                Err(why) => report.skipped.push((package, why)),
            }
        }
        report
    }

    /// Load (or replace) the WASM plugin in an unpacked package directory. Returns its id.
    pub async fn load_package(&self, dir: &Path) -> Result<String, String> {
        let loaded = self.prepare_package(dir)?;
        let id = loaded.manifest.id.clone();
        self.plugins.write().await.insert(id.clone(), Arc::new(loaded));
        tracing::info!(target: "mbl::plugins", plugin = %id, "plugin loaded");
        Ok(id)
    }

    /// Check that a package directory loads (manifest, entry, compile and link) without
    /// registering it.
    pub fn check_package(&self, dir: &Path) -> Result<(), String> {
        self.prepare_package(dir).map(|_| ())
    }

    /// Read, check and compile a package without registering it.
    fn prepare_package(&self, dir: &Path) -> Result<Loaded, String> {
        let manifest = read_package_manifest(dir)?;
        if manifest.kind != PluginKind::Wasm {
            return Err("external plugins are configured with a URL, not installed".into());
        }
        if !manifest.supports_mbl(env!("CARGO_PKG_VERSION")) {
            return Err(format!(
                "needs MBL {} or newer",
                manifest.min_mbl.as_deref().unwrap_or("?")
            ));
        }
        let entry = manifest.entry.clone().unwrap_or_default();
        let wasm_path = dir.join(&entry);
        // `entry` is validated relative and without `..`, but the package may contain links.
        let canonical_dir = std::fs::canonicalize(dir).map_err(|e| e.to_string())?;
        let canonical_wasm =
            std::fs::canonicalize(&wasm_path).map_err(|_| format!("{entry} is missing"))?;
        if !canonical_wasm.starts_with(&canonical_dir) {
            return Err(format!("{entry} points outside the package"));
        }
        let bytes = read_limited(&canonical_wasm, MAX_WASM_BYTES)?;
        let sha256 = hex(&<sha2::Sha256 as sha2::Digest>::digest(&bytes));
        let plugin = wasm::WasmPlugin::new(
            bytes,
            &manifest,
            self.http.clone(),
            self.storage.clone(),
            self.limits,
        )?;
        Ok(Loaded {
            source: PluginSource::Package { dir: canonical_dir, sha256 },
            manifest,
            runtime: Runtime::Wasm(plugin),
            health: Health::default(),
        })
    }

    /// Register (or replace) an external plugin.
    pub async fn add_external(
        &self,
        manifest: PluginManifestV1,
        config: ExternalConfig,
    ) -> Result<(), String> {
        manifest.validate().map_err(|e| e.to_string())?;
        if manifest.kind != PluginKind::External {
            return Err("not an external plugin".into());
        }
        let plugin = external::ExternalPlugin::new(config.clone(), self.limits)?;
        let id = manifest.id.clone();
        let loaded = Loaded {
            source: PluginSource::External { base_url: config.base_url },
            manifest,
            runtime: Runtime::External(plugin),
            health: Health::default(),
        };
        self.plugins.write().await.insert(id, Arc::new(loaded));
        Ok(())
    }

    pub async fn unload(&self, id: &str) -> bool {
        self.plugins.write().await.remove(id).is_some()
    }

    pub async fn status(&self) -> Vec<PluginStatus> {
        let plugins = self.plugins.read().await;
        plugins
            .values()
            .map(|p| PluginStatus {
                manifest: p.manifest.clone(),
                source: p.source.clone(),
                health: p.health.snapshot(),
            })
            .collect()
    }

    /// Ids of loaded plugins with `capability`, in id order. Paused plugins are included;
    /// a call to them returns [`CallError::Paused`].
    pub async fn with_capability(&self, capability: Capability) -> Vec<String> {
        let plugins = self.plugins.read().await;
        plugins
            .values()
            .filter(|p| p.manifest.capabilities.contains(&capability))
            .map(|p| p.manifest.id.clone())
            .collect()
    }

    /// Loaded plugins whose `online.resolve` turns pages on `host` into streams (their
    /// manifest's `extracts`), sorted by id.
    pub async fn extractors_for(&self, host: &str) -> Vec<String> {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let plugins = self.plugins.read().await;
        let mut ids: Vec<String> = plugins
            .values()
            .filter(|p| {
                p.manifest.capabilities.contains(&Capability::OnlineResolve)
                    && p.manifest.extracts_host(&host)
            })
            .map(|p| p.manifest.id.clone())
            .collect();
        ids.sort();
        ids
    }

    /// Call a plugin and decode its `ok` value as `O`.
    pub async fn call_as<I: Serialize, O: DeserializeOwned>(
        &self,
        id: &str,
        capability: Capability,
        call: &str,
        settings: serde_json::Value,
        input: &I,
    ) -> Result<O, CallError> {
        let input = serde_json::to_value(input).map_err(|e| CallError::Failed(e.to_string()))?;
        let value = self.call(id, capability, call, settings, input).await?;
        serde_json::from_value(value)
            .map_err(|e| CallError::Failed(format!("answer does not match the schema: {e}")))
    }

    /// Call a plugin and return its `ok` value.
    pub async fn call(
        &self,
        id: &str,
        capability: Capability,
        call: &str,
        settings: serde_json::Value,
        input: serde_json::Value,
    ) -> Result<serde_json::Value, CallError> {
        let plugin = self.plugins.read().await.get(id).cloned().ok_or(CallError::NotInstalled)?;
        if !plugin.manifest.capabilities.contains(&capability) {
            return Err(CallError::Unsupported(format!(
                "{id} does not declare {}",
                capability.as_str()
            )));
        }
        if !capability.calls().contains(&call) {
            return Err(CallError::Unsupported(format!(
                "{} has no call '{call}'",
                capability.as_str()
            )));
        }
        plugin.health.check()?;
        let request_id = format!(
            "{:x}-{:x}",
            mbl_core::time::now_ms(),
            self.counter.fetch_add(1, Ordering::Relaxed)
        );
        let request = PluginRequest {
            abi: PLUGIN_ABI,
            capability,
            call: call.to_string(),
            request_id: request_id.clone(),
            settings,
            input,
        };
        let body = serde_json::to_vec(&request).map_err(|e| CallError::Failed(e.to_string()))?;
        if body.len() > MAX_MESSAGE_BYTES {
            return Err(CallError::Failed("request is larger than 4 MiB".into()));
        }
        let started = std::time::Instant::now();
        let raw = match &plugin.runtime {
            Runtime::Wasm(w) => w.call(body).await,
            Runtime::External(e) => e.call(body, external_timeout(capability, self.limits)).await,
        };
        let outcome = raw.and_then(|bytes| decode_response(&bytes));
        let took_ms = started.elapsed().as_millis() as u64;
        match &outcome {
            Ok(_) => plugin.health.success(),
            Err(CallError::Plugin(e)) => plugin.health.plugin_error(e),
            Err(CallError::Failed(why)) => plugin.health.failure(why),
            Err(_) => {}
        }
        match &outcome {
            Ok(_) => tracing::debug!(
                target: "mbl::plugins", plugin = %id, capability = capability.as_str(),
                call, request_id, took_ms, "plugin call"
            ),
            Err(e) => tracing::warn!(
                target: "mbl::plugins", plugin = %id, capability = capability.as_str(),
                call, request_id, took_ms, error = %e, "plugin call failed"
            ),
        }
        outcome
    }
}

/// Decode a plugin answer: exactly one of `ok` and `error`, within the size limit.
fn decode_response(bytes: &[u8]) -> Result<serde_json::Value, CallError> {
    if bytes.len() > MAX_MESSAGE_BYTES {
        return Err(CallError::Failed("answer is larger than 4 MiB".into()));
    }
    let response: PluginResponse = serde_json::from_slice(bytes)
        .map_err(|e| CallError::Failed(format!("answer is not a plugin response: {e}")))?;
    match (response.ok, response.error) {
        (Some(ok), None) => Ok(ok),
        (None, Some(mut error)) => {
            error.message = error.message.chars().take(500).collect();
            Err(CallError::Plugin(error))
        }
        _ => Err(CallError::Failed("answer must have exactly one of ok and error".into())),
    }
}

/// Read and validate `mbl-plugin.toml` in a package directory.
pub fn read_package_manifest(dir: &Path) -> Result<PluginManifestV1, String> {
    let text = read_limited(
        &dir.join("mbl-plugin.toml"),
        mbl_core::plugin_api::MAX_MANIFEST_BYTES as u64,
    )?;
    let text = String::from_utf8(text).map_err(|_| "mbl-plugin.toml is not UTF-8".to_string())?;
    PluginManifestV1::from_toml(&text).map_err(|e| e.to_string())
}

fn read_limited(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|_| format!("{} is missing", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    if meta.len() > max {
        return Err(format!("{} is larger than {max} bytes", path.display()));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
