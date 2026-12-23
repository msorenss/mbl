//! WASM plugins on Extism: no WASI, memory and time limits, and the host
//! functions (`mbl_http_request`, `mbl_storage_get`, `mbl_storage_set`, `mbl_log`) in the `extism:host/user` namespace.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use extism::{CurrentPlugin, Function, Manifest, PTR, PluginBuilder, UserData, Val, Wasm};
use mbl_core::plugin_api::{
    HostHttpRequest, HostLog, HostStorageRequest, HostStorageValue, PluginError, PluginErrorCode,
    PluginManifestV1, PluginResponse, host_allowed,
};

use crate::{CallError, Limits, MAX_MESSAGE_BYTES, PluginHttp, PluginStorage};

/// The function every plugin exports.
pub(crate) const ENTRY: &str = "mbl_call";
const MAX_LOGS_PER_CALL: u32 = 100;
const MAX_REQUEST_BODY: usize = 1024 * 1024;
const MAX_STORED_KEY: usize = 200;
const MAX_STORED_VALUE: usize = 256 * 1024;

struct HostCtx {
    plugin_id: String,
    hosts: Vec<String>,
    http: Arc<dyn PluginHttp>,
    storage: Arc<dyn PluginStorage>,
    runtime: tokio::runtime::Handle,
    limits: Limits,
    http_left: AtomicU32,
    logs_left: AtomicU32,
}

pub(crate) struct WasmPlugin {
    bytes: Arc<Vec<u8>>,
    ctx: Arc<HostCtx>,
    limits: Limits,
    /// Kept between calls; dropped (and rebuilt on the next call) after a failure, so a
    /// trapped or timed-out instance is never reused.
    instance: Arc<Mutex<Option<extism::Plugin>>>,
}

impl WasmPlugin {
    pub(crate) fn new(
        bytes: Vec<u8>,
        manifest: &PluginManifestV1,
        http: Arc<dyn PluginHttp>,
        storage: Arc<dyn PluginStorage>,
        limits: Limits,
    ) -> Result<Self, String> {
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| "plugins need a Tokio runtime".to_string())?;
        let ctx = Arc::new(HostCtx {
            plugin_id: manifest.id.clone(),
            hosts: manifest.hosts.clone(),
            http,
            storage,
            runtime,
            limits,
            http_left: AtomicU32::new(0),
            logs_left: AtomicU32::new(0),
        });
        let bytes = Arc::new(bytes);
        // Compile and link once now, so a broken module fails at load and not at first use.
        let plugin = build(&bytes, &ctx, limits)?;
        if !plugin.function_exists(ENTRY) {
            return Err(format!("the module does not export {ENTRY}"));
        }
        Ok(Self { bytes, ctx, limits, instance: Arc::new(Mutex::new(Some(plugin))) })
    }

    pub(crate) async fn call(&self, body: Vec<u8>) -> Result<Vec<u8>, CallError> {
        let bytes = self.bytes.clone();
        let ctx = self.ctx.clone();
        let limits = self.limits;
        let instance = self.instance.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = instance.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.is_none() {
                *guard = Some(build(&bytes, &ctx, limits).map_err(CallError::Failed)?);
            }
            ctx.http_left.store(limits.http_requests_per_call, Ordering::SeqCst);
            ctx.logs_left.store(MAX_LOGS_PER_CALL, Ordering::SeqCst);
            let Some(plugin) = guard.as_mut() else {
                return Err(CallError::Failed("plugin instance is missing".into()));
            };
            match plugin.call::<&[u8], Vec<u8>>(ENTRY, &body) {
                Ok(out) => Ok(out),
                Err(e) => {
                    *guard = None;
                    Err(CallError::Failed(describe(&e, limits)))
                }
            }
        })
        .await
        .map_err(|_| CallError::Failed("the plugin call panicked".into()))?
    }
}

fn describe(error: &extism::Error, limits: Limits) -> String {
    let text = format!("{error:#}");
    let lower = text.to_ascii_lowercase();
    if lower.contains("timeout") || lower.contains("timed out") || lower.contains("interrupt") {
        format!("timed out after {} s", limits.timeout.as_secs_f32())
    } else if lower == "oom" || lower.ends_with(": oom") {
        format!("ran out of memory (limit {} MiB)", u64::from(limits.memory_pages) * 64 / 1024)
    } else if lower.contains("fuel") {
        "used its instruction budget".into()
    } else {
        text.chars().take(500).collect()
    }
}

fn build(bytes: &[u8], ctx: &Arc<HostCtx>, limits: Limits) -> Result<extism::Plugin, String> {
    let manifest = Manifest::new([Wasm::data(bytes.to_vec())])
        .with_memory_max(limits.memory_pages)
        .with_timeout(limits.timeout);
    let http = Function::new(
        "mbl_http_request",
        [PTR],
        [PTR],
        UserData::new(ctx.clone()),
        host_http_request,
    );
    let log = Function::new("mbl_log", [PTR], [], UserData::new(ctx.clone()), host_log);
    let get = Function::new(
        "mbl_storage_get",
        [PTR],
        [PTR],
        UserData::new(ctx.clone()),
        |plugin, inputs, outputs, data| host_storage(plugin, inputs, outputs, data, storage_get),
    );
    let set = Function::new(
        "mbl_storage_set",
        [PTR],
        [PTR],
        UserData::new(ctx.clone()),
        |plugin, inputs, outputs, data| host_storage(plugin, inputs, outputs, data, storage_set),
    );
    PluginBuilder::new(manifest)
        .with_wasi(false)
        .with_cache_disabled()
        .with_functions([http, get, set, log])
        .build()
        .map_err(|e| {
            format!(
                "the module could not be loaded: {}",
                format!("{e:#}").chars().take(500).collect::<String>()
            )
        })
}

fn context(data: &UserData<Arc<HostCtx>>) -> Result<Arc<HostCtx>, extism::Error> {
    let shared = data.get()?;
    let ctx = shared.lock().map_err(|_| extism::Error::msg("host context lock poisoned"))?;
    Ok(ctx.clone())
}

fn host_http_request(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    data: UserData<Arc<HostCtx>>,
) -> Result<(), extism::Error> {
    let ctx = context(&data)?;
    let raw: Vec<u8> = plugin.memory_get_val::<&[u8]>(&inputs[0])?.to_vec();
    let answer = http_request(&ctx, &raw);
    if let Err((_, message)) = &answer {
        tracing::debug!(target: "mbl::plugins", plugin = %ctx.plugin_id, %message, "plugin HTTP refused");
    }
    respond(plugin, outputs, answer)
}

type HostError = (PluginErrorCode, String);

/// Hands a host function's answer to the plugin as `{"ok": …}` or `{"error": …}`.
fn respond<T: serde::Serialize>(
    plugin: &mut CurrentPlugin,
    outputs: &mut [Val],
    answer: Result<T, HostError>,
) -> Result<(), extism::Error> {
    let answer = match answer {
        Ok(value) => PluginResponse { ok: Some(serde_json::to_value(value)?), error: None },
        Err((code, message)) => PluginResponse {
            ok: None,
            error: Some(PluginError { code, message, retry_after_ms: None, reason: None }),
        },
    };
    let handle = plugin.memory_new(serde_json::to_vec(&answer)?)?;
    outputs[0] = plugin.memory_to_val(handle);
    Ok(())
}

type StorageCall = fn(&HostCtx, HostStorageRequest) -> Result<serde_json::Value, HostError>;

fn host_storage(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    data: UserData<Arc<HostCtx>>,
    call: StorageCall,
) -> Result<(), extism::Error> {
    let ctx = context(&data)?;
    let raw: Vec<u8> = plugin.memory_get_val::<&[u8]>(&inputs[0])?.to_vec();
    let answer = storage_request(&raw).and_then(|request| call(&ctx, request));
    respond(plugin, outputs, answer)
}

fn storage_request(raw: &[u8]) -> Result<HostStorageRequest, HostError> {
    let invalid = |why: String| (PluginErrorCode::InvalidInput, why);
    // JSON may write one byte as six (`\u0000`).
    if raw.len() > MAX_STORED_VALUE * 6 + 4096 {
        return Err(invalid("the request is too large".into()));
    }
    let request: HostStorageRequest =
        serde_json::from_slice(raw).map_err(|e| invalid(format!("invalid request: {e}")))?;
    if request.key.is_empty() || request.key.len() > MAX_STORED_KEY {
        return Err(invalid(format!("a key has 1–{MAX_STORED_KEY} bytes")));
    }
    if request.value.as_ref().is_some_and(|v| v.len() > MAX_STORED_VALUE) {
        return Err(invalid(format!("a value has at most {} KiB", MAX_STORED_VALUE / 1024)));
    }
    Ok(request)
}

fn storage_get(ctx: &HostCtx, request: HostStorageRequest) -> Result<serde_json::Value, HostError> {
    let value = ctx
        .runtime
        .block_on(ctx.storage.get(&ctx.plugin_id, &request.key))
        .map_err(|why| (PluginErrorCode::Unavailable, why))?;
    Ok(serde_json::to_value(HostStorageValue { value }).unwrap_or_default())
}

fn storage_set(ctx: &HostCtx, request: HostStorageRequest) -> Result<serde_json::Value, HostError> {
    ctx.runtime
        .block_on(ctx.storage.set(&ctx.plugin_id, &request.key, request.value.as_deref()))
        .map_err(|why| (PluginErrorCode::InvalidInput, why))?;
    Ok(serde_json::json!({}))
}

fn http_request(
    ctx: &HostCtx,
    raw: &[u8],
) -> Result<mbl_core::plugin_api::HostHttpResponse, HostError> {
    let invalid = |why: &str| (PluginErrorCode::InvalidInput, why.to_string());
    if raw.len() > MAX_REQUEST_BODY + 64 * 1024 {
        return Err(invalid("the request is too large"));
    }
    let mut request: HostHttpRequest =
        serde_json::from_slice(raw).map_err(|e| invalid(&format!("invalid request: {e}")))?;
    request.method = request.method.to_ascii_uppercase();
    if !matches!(request.method.as_str(), "GET" | "HEAD" | "POST") {
        return Err(invalid("only GET, HEAD and POST are allowed"));
    }
    if request.body.as_ref().is_some_and(|b| b.len() > MAX_REQUEST_BODY) {
        return Err(invalid("the request body is larger than 1 MiB"));
    }
    let url = reqwest::Url::parse(&request.url).map_err(|_| invalid("invalid URL"))?;
    if url.scheme() != "https" {
        return Err(invalid("only https URLs are allowed"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("URLs must not contain credentials"));
    }
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    if !host_allowed(&ctx.hosts, &host) {
        return Err(invalid(&format!("{host} is not in the plugin's hosts")));
    }
    request.headers.retain(|name, _| {
        let name = name.to_ascii_lowercase();
        !matches!(
            name.as_str(),
            "host" | "content-length" | "connection" | "transfer-encoding" | "upgrade" | "te"
        ) && !name.starts_with("proxy-")
    });
    if !take_one(&ctx.http_left) {
        return Err((PluginErrorCode::InvalidInput, "too many HTTP requests in one call".into()));
    }
    let timeout = ctx.limits.timeout;
    let fetch = ctx.http.request(request, &ctx.hosts, MAX_MESSAGE_BYTES);
    match ctx.runtime.block_on(tokio::time::timeout(timeout, fetch)) {
        Ok(Ok(response)) => Ok(response),
        Ok(Err(why)) => Err((PluginErrorCode::Unavailable, why)),
        Err(_) => Err((PluginErrorCode::Unavailable, "the request timed out".into())),
    }
}

fn host_log(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    _outputs: &mut [Val],
    data: UserData<Arc<HostCtx>>,
) -> Result<(), extism::Error> {
    let ctx = context(&data)?;
    let raw: Vec<u8> = plugin.memory_get_val::<&[u8]>(&inputs[0])?.to_vec();
    if !take_one(&ctx.logs_left) {
        return Ok(());
    }
    let Ok(log) = serde_json::from_slice::<HostLog>(&raw) else {
        return Ok(());
    };
    let message: String = log.message.chars().filter(|c| !c.is_control()).take(1000).collect();
    let id = ctx.plugin_id.as_str();
    match log.level.as_str() {
        "error" => tracing::error!(target: "mbl::plugins", plugin = id, "{message}"),
        "warn" => tracing::warn!(target: "mbl::plugins", plugin = id, "{message}"),
        "info" => tracing::info!(target: "mbl::plugins", plugin = id, "{message}"),
        _ => tracing::debug!(target: "mbl::plugins", plugin = id, "{message}"),
    }
    Ok(())
}

/// Take one unit from a per-call budget; false when it is used up.
fn take_one(budget: &AtomicU32) -> bool {
    let mut current = budget.load(Ordering::SeqCst);
    while current > 0 {
        match budget.compare_exchange(current, current - 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return true,
            Err(actual) => current = actual,
        }
    }
    false
}
