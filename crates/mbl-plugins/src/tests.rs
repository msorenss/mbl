//! Runtime tests with hand-written WAT plugins that use Extism's kernel directly, so no
//! wasm32 toolchain is needed to run them.

use std::sync::Mutex;
use std::time::Duration;

use super::*;
use mbl_core::plugin_api::{RatingsOutput, StreamFormat};

/// Records requests and answers with a fixed body.
#[derive(Debug, Default)]
struct FakeHttp {
    seen: Mutex<Vec<(HostHttpRequest, Vec<String>)>>,
}

#[async_trait]
impl PluginHttp for FakeHttp {
    async fn download(&self, url: &str, _max_bytes: usize) -> Result<Vec<u8>, String> {
        Err(format!("no downloads in this test: {url}"))
    }

    async fn request(
        &self,
        request: HostHttpRequest,
        allowed: &[String],
        _max_bytes: usize,
    ) -> Result<HostHttpResponse, String> {
        let url = request.url.clone();
        self.seen.lock().unwrap().push((request, allowed.to_vec()));
        Ok(HostHttpResponse {
            status: 200,
            headers: BTreeMap::from([("content-type".into(), "application/json".into())]),
            body: "{\"imdbRating\":\"8.1\"}".into(),
            url,
        })
    }
}

/// A module with the kernel imports, a `$put` helper (copy plugin memory into an Extism block)
/// and an `$out` helper (output a data string). `body` is the body of `mbl_call`; `data` are
/// `(offset, bytes)` pairs placed in memory.
fn wat(body: &str, data: &[(u32, &str)]) -> String {
    let segments: String = data
        .iter()
        .map(|(offset, text)| {
            let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
            format!("(data (i32.const {offset}) \"{escaped}\")\n")
        })
        .collect();
    format!(
        r#"(module
  (import "extism:host/env" "alloc" (func $alloc (param i64) (result i64)))
  (import "extism:host/env" "length" (func $length (param i64) (result i64)))
  (import "extism:host/env" "store_u8" (func $store_u8 (param i64 i32)))
  (import "extism:host/env" "input_length" (func $input_length (result i64)))
  (import "extism:host/env" "input_load_u8" (func $input_load_u8 (param i64) (result i32)))
  (import "extism:host/env" "output_set" (func $output_set (param i64 i64)))
  (import "extism:host/user" "mbl_http_request" (func $http (param i64) (result i64)))
  (import "extism:host/user" "mbl_storage_get" (func $get (param i64) (result i64)))
  (import "extism:host/user" "mbl_storage_set" (func $set (param i64) (result i64)))
  (import "extism:host/user" "mbl_log" (func $log (param i64)))
  (memory (export "memory") 1)
  {segments}
  (func $put (param $ptr i32) (param $len i32) (result i64) (local $off i64) (local $i i32)
    (local.set $off (call $alloc (i64.extend_i32_u (local.get $len))))
    (block $done (loop $next
      (br_if $done (i32.ge_u (local.get $i) (local.get $len)))
      (call $store_u8
        (i64.add (local.get $off) (i64.extend_i32_u (local.get $i)))
        (i32.load8_u (i32.add (local.get $ptr) (local.get $i))))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br $next)))
    (local.get $off))
  (func $out (param $ptr i32) (param $len i32)
    (call $output_set (call $put (local.get $ptr) (local.get $len))
      (i64.extend_i32_u (local.get $len))))
  (func (export "mbl_call") (result i32)
    {body}
    (i32.const 0)))"#
    )
}

const MANIFEST: &str = r#"
id = "se.example.test"
name = "Test"
version = "1.0.0"
abi = 1
kind = "wasm"
entry = "plugin.wasm"
capabilities = ["metadata.ratings", "online.resolve"]
hosts = ["api.example.com"]
"#;

fn package(dir: &Path, module: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("mbl-plugin.toml"), MANIFEST).unwrap();
    // wasmtime accepts the text format directly.
    std::fs::write(dir.join("plugin.wasm"), module).unwrap();
}

async fn host_with(module: &str, limits: Limits) -> (PluginHost, Arc<FakeHttp>, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let http = Arc::new(FakeHttp::default());
    let host = PluginHost::new(http.clone(), limits);
    package(tmp.path(), module);
    let id = host.load_package(tmp.path()).await.expect("plugin loads");
    assert_eq!(id, "se.example.test");
    (host, http, tmp)
}

fn limits() -> Limits {
    Limits { timeout: Duration::from_secs(2), memory_pages: 64, http_requests_per_call: 2 }
}

const RATINGS: &str = r#"{"ok":{"ratings":[{"source":"imdb","value":8.1,"max":10,"votes":42}]}}"#;

async fn ratings(host: &PluginHost) -> Result<serde_json::Value, CallError> {
    host.call(
        "se.example.test",
        Capability::MetadataRatings,
        "ratings",
        serde_json::json!({}),
        serde_json::json!({"title": {"kind": "movie", "ids": {"imdb": "tt1"}}}),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_answers_and_is_decoded() {
    let module = wat(
        &format!("(call $out (i32.const 1024) (i32.const {}))", RATINGS.len()),
        &[(1024, RATINGS)],
    );
    let (host, _, _tmp) = host_with(&module, limits()).await;
    let out: RatingsOutput = host
        .call_as(
            "se.example.test",
            Capability::MetadataRatings,
            "ratings",
            serde_json::json!({}),
            &serde_json::json!({"title": {"kind": "movie", "ids": {}}}),
        )
        .await
        .unwrap();
    assert_eq!(out.ratings[0].votes, Some(42));
    let status = host.status().await;
    assert_eq!(status[0].health.calls, 1);
    assert!(
        matches!(&status[0].source, PluginSource::Package { sha256, .. } if sha256.len() == 64)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_request_reaches_the_plugin() {
    // Echo the request back; it is not a valid response, so use the raw runtime.
    let module = wat(
        r#"(local $len i64) (local $off i64) (local $i i64)
        (local.set $len (call $input_length))
        (local.set $off (call $alloc (local.get $len)))
        (block $done (loop $next
          (br_if $done (i64.ge_u (local.get $i) (local.get $len)))
          (call $store_u8 (i64.add (local.get $off) (local.get $i))
            (call $input_load_u8 (local.get $i)))
          (local.set $i (i64.add (local.get $i) (i64.const 1)))
          (br $next)))
        (call $output_set (local.get $off) (local.get $len))"#,
        &[],
    );
    let (host, _, _tmp) = host_with(&module, limits()).await;
    let err = ratings(&host).await.unwrap_err();
    assert!(matches!(err, CallError::Failed(ref why) if why.contains("exactly one")), "{err:?}");
    let plugin = host.plugins.read().await.get("se.example.test").cloned().unwrap();
    let Runtime::Wasm(wasm) = &plugin.runtime else { panic!("wasm") };
    let raw = wasm.call(br#"{"abi":1,"call":"ratings"}"#.to_vec()).await.unwrap();
    assert_eq!(raw, br#"{"abi":1,"call":"ratings"}"#);
}

#[tokio::test(flavor = "multi_thread")]
async fn capability_and_call_are_checked_before_calling() {
    let module = wat(
        &format!("(call $out (i32.const 1024) (i32.const {}))", RATINGS.len()),
        &[(1024, RATINGS)],
    );
    let (host, _, _tmp) = host_with(&module, limits()).await;
    let missing = host
        .call(
            "se.example.test",
            Capability::Subtitles,
            "search",
            serde_json::json!({}),
            serde_json::json!({}),
        )
        .await;
    assert!(matches!(missing, Err(CallError::Unsupported(_))));
    let wrong_call = host
        .call(
            "se.example.test",
            Capability::MetadataRatings,
            "get",
            serde_json::json!({}),
            serde_json::json!({}),
        )
        .await;
    assert!(matches!(wrong_call, Err(CallError::Unsupported(_))));
    let unknown = host
        .call(
            "se.example.none",
            Capability::MetadataRatings,
            "ratings",
            serde_json::json!({}),
            serde_json::json!({}),
        )
        .await;
    assert_eq!(unknown, Err(CallError::NotInstalled));
}

fn http_module(request: &str) -> String {
    wat(
        &format!(
            r#"(local $r i64)
            (local.set $r (call $http (call $put (i32.const 1024) (i32.const {}))))
            (call $output_set (local.get $r) (call $length (local.get $r)))"#,
            request.len()
        ),
        &[(1024, request)],
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn http_goes_to_allowed_hosts_only() {
    // The host function's own answer is a plugin response, so the plugin can pass it through.
    let allowed = r#"{"method":"get","url":"https://api.example.com/x?i=tt1","headers":{"Accept":"application/json","Host":"evil"}}"#;
    let (host, http, _tmp) = host_with(&http_module(allowed), limits()).await;
    let ok = ratings(&host).await.unwrap();
    assert_eq!(ok["status"], 200);
    assert_eq!(ok["body"], "{\"imdbRating\":\"8.1\"}");
    {
        let seen = http.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].0.method, "GET");
        assert!(!seen[0].0.headers.contains_key("Host"), "Host is stripped");
        assert_eq!(seen[0].1, vec!["api.example.com".to_string()]);
    }

    for (request, why) in [
        (r#"{"method":"GET","url":"https://evil.example.org/"}"#, "not in the plugin's hosts"),
        (r#"{"method":"GET","url":"http://api.example.com/"}"#, "only https"),
        (r#"{"method":"DELETE","url":"https://api.example.com/"}"#, "only GET, HEAD and POST"),
        (r#"{"method":"GET","url":"https://u:p@api.example.com/"}"#, "credentials"),
    ] {
        let (host, http, _tmp) = host_with(&http_module(request), limits()).await;
        match ratings(&host).await {
            Err(CallError::Plugin(e)) => {
                assert_eq!(e.code, PluginErrorCode::InvalidInput);
                assert!(e.message.contains(why), "{} should mention {why}", e.message);
            }
            other => panic!("{request}: {other:?}"),
        }
        assert!(http.seen.lock().unwrap().is_empty(), "{request} must not reach the network");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn http_requests_per_call_are_limited() {
    let request = r#"{"method":"GET","url":"https://api.example.com/"}"#;
    let module = wat(
        &format!(
            r#"(local $r i64)
            (drop (call $http (call $put (i32.const 1024) (i32.const {len}))))
            (drop (call $http (call $put (i32.const 1024) (i32.const {len}))))
            (local.set $r (call $http (call $put (i32.const 1024) (i32.const {len}))))
            (call $output_set (local.get $r) (call $length (local.get $r)))"#,
            len = request.len()
        ),
        &[(1024, request)],
    );
    let (host, http, _tmp) = host_with(&module, limits()).await;
    match ratings(&host).await {
        Err(CallError::Plugin(e)) => {
            assert_eq!(e.code, PluginErrorCode::InvalidInput);
            assert!(e.message.contains("too many HTTP requests"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(http.seen.lock().unwrap().len(), 2);
    // The budget is per call.
    let _ = ratings(&host).await;
    assert_eq!(http.seen.lock().unwrap().len(), 4);
}

/// Keeps texts per plugin in memory.
#[derive(Debug, Default)]
struct FakeStorage(Mutex<BTreeMap<(String, String), String>>);

#[async_trait]
impl PluginStorage for FakeStorage {
    async fn get(&self, plugin: &str, key: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().unwrap().get(&(plugin.into(), key.into())).cloned())
    }

    async fn set(&self, plugin: &str, key: &str, value: Option<&str>) -> Result<(), String> {
        let at = (plugin.to_owned(), key.to_owned());
        match value {
            Some(v) => self.0.lock().unwrap().insert(at, v.into()),
            None => self.0.lock().unwrap().remove(&at),
        };
        Ok(())
    }
}

/// Calls one storage function with `request` and answers with what the host said.
async fn stored(
    storage: &Arc<FakeStorage>,
    function: &str,
    request: &str,
) -> Result<serde_json::Value, CallError> {
    let module = wat(
        &format!(
            r#"(local $r i64)
            (local.set $r (call ${function} (call $put (i32.const 1024) (i32.const {}))))
            (call $output_set (local.get $r) (call $length (local.get $r)))"#,
            request.len()
        ),
        &[(1024, request)],
    );
    let tmp = tempfile::tempdir().unwrap();
    package(tmp.path(), &module);
    let host = PluginHost::new(Arc::new(NoHttp), limits()).with_storage(storage.clone());
    host.load_package(tmp.path()).await.unwrap();
    ratings(&host).await
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_keep_small_texts_of_their_own() {
    let storage = Arc::new(FakeStorage::default());
    let nothing = serde_json::json!({ "value": null });
    assert_eq!(stored(&storage, "get", r#"{"key":"session"}"#).await.unwrap(), nothing);
    stored(&storage, "set", r#"{"key":"session","value":"abc"}"#).await.unwrap();
    let saved = stored(&storage, "get", r#"{"key":"session"}"#).await.unwrap();
    assert_eq!(saved, serde_json::json!({ "value": "abc" }));
    let owner = storage.0.lock().unwrap().keys().next().unwrap().0.clone();
    assert_eq!(owner, "se.example.test", "saved under the plugin's own id");
    stored(&storage, "set", r#"{"key":"session"}"#).await.unwrap();
    assert_eq!(stored(&storage, "get", r#"{"key":"session"}"#).await.unwrap(), nothing);

    let long = format!(r#"{{"key":"{}","value":"x"}}"#, "k".repeat(201));
    for bad in [r#"{"key":"","value":"x"}"#, "nonsense", &long] {
        match stored(&storage, "set", bad).await {
            Err(CallError::Plugin(e)) => assert_eq!(e.code, PluginErrorCode::InvalidInput),
            other => panic!("{bad}: {other:?}"),
        }
    }
    assert!(storage.0.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runaway_plugin_is_stopped_and_rebuilt() {
    let module = wat("(loop $forever (br $forever))", &[]);
    let limits = Limits { timeout: Duration::from_millis(300), ..limits() };
    let (host, _, _tmp) = host_with(&module, limits).await;
    let started = std::time::Instant::now();
    let err = ratings(&host).await.unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(5), "took {:?}", started.elapsed());
    assert!(matches!(err, CallError::Failed(ref why) if why.contains("timed out")), "{err:?}");
    // The instance is rebuilt for the next call, which also times out rather than erroring.
    let again = ratings(&host).await.unwrap_err();
    assert!(matches!(again, CallError::Failed(ref why) if why.contains("timed out")), "{again:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn memory_cannot_grow_past_the_limit() {
    let grew = r#"{"ok":{"grew":true}}"#;
    let refused = r#"{"ok":{"grew":false}}"#;
    let module = wat(
        &format!(
            r#"(if (i32.eq (memory.grow (i32.const 100)) (i32.const -1))
              (then (call $out (i32.const 2048) (i32.const {})))
              (else (call $out (i32.const 1024) (i32.const {}))))"#,
            refused.len(),
            grew.len()
        ),
        &[(1024, grew), (2048, refused)],
    );
    // 64 pages (4 MiB) allowed: growing by 100 pages stops the call.
    let (host, _, _tmp) = host_with(&module, limits()).await;
    let err = ratings(&host).await.unwrap_err();
    assert!(matches!(err, CallError::Failed(ref why) if why.contains("out of memory")), "{err:?}");
    // With a higher limit the same growth succeeds, so the failure above is the limit.
    let (host, _, _tmp) = host_with(&module, Limits { memory_pages: 1024, ..limits() }).await;
    assert_eq!(ratings(&host).await.unwrap(), serde_json::json!({"grew": true}));
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_failures_pause_the_plugin() {
    let module = wat("(unreachable)", &[]);
    let (host, _, _tmp) = host_with(&module, limits()).await;
    for _ in 0..5 {
        assert!(matches!(ratings(&host).await, Err(CallError::Failed(_))));
    }
    match ratings(&host).await {
        Err(CallError::Paused { until_ms, .. }) => assert!(until_ms > mbl_core::time::now_ms()),
        other => panic!("{other:?}"),
    }
    let health = &host.status().await[0].health;
    assert_eq!(health.failures, 5);
    assert!(health.paused_until_ms.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn error_answers_are_classified() {
    let not_found = r#"{"error":{"code":"not_found","message":"no such title"}}"#;
    let module = wat(
        &format!("(call $out (i32.const 1024) (i32.const {}))", not_found.len()),
        &[(1024, not_found)],
    );
    let (host, _, _tmp) = host_with(&module, limits()).await;
    for _ in 0..6 {
        assert!(matches!(ratings(&host).await, Err(CallError::Plugin(_))));
    }
    // not_found is a normal answer and never pauses.
    assert_eq!(host.status().await[0].health.failures, 0);
    let err: mbl_core::Error = ratings(&host).await.unwrap_err().into();
    assert!(matches!(err, mbl_core::Error::NotFound));

    let limited = r#"{"error":{"code":"rate_limited","message":"quota","retryAfterMs":60000}}"#;
    let module = wat(
        &format!("(call $out (i32.const 1024) (i32.const {}))", limited.len()),
        &[(1024, limited)],
    );
    let (host, _, _tmp) = host_with(&module, limits()).await;
    assert!(matches!(ratings(&host).await, Err(CallError::Plugin(_))));
    assert!(matches!(ratings(&host).await, Err(CallError::Paused { .. })));

    let both = r#"{"ok":{},"error":{"code":"internal","message":"x"}}"#;
    let module =
        wat(&format!("(call $out (i32.const 1024) (i32.const {}))", both.len()), &[(1024, both)]);
    let (host, _, _tmp) = host_with(&module, limits()).await;
    assert!(
        matches!(ratings(&host).await, Err(CallError::Failed(ref w)) if w.contains("exactly one"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn broken_packages_are_refused_at_load() {
    let host = PluginHost::new(Arc::new(NoHttp), limits());
    let tmp = tempfile::tempdir().unwrap();
    // No mbl_call export.
    package(tmp.path(), "(module (memory (export \"memory\") 1))");
    assert!(host.load_package(tmp.path()).await.unwrap_err().contains("mbl_call"));
    // An import MBL does not provide (for example WASI).
    package(
        tmp.path(),
        r#"(module (import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))
           (func (export "mbl_call") (result i32) (i32.const 0)))"#,
    );
    assert!(host.load_package(tmp.path()).await.unwrap_err().contains("could not be loaded"));
    // Not WebAssembly at all.
    package(tmp.path(), "not wasm");
    assert!(host.load_package(tmp.path()).await.is_err());
    // Entry missing.
    std::fs::remove_file(tmp.path().join("plugin.wasm")).unwrap();
    assert!(host.load_package(tmp.path()).await.unwrap_err().contains("missing"));
    assert!(host.status().await.is_empty());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_entry_linking_outside_the_package_is_refused() {
    let host = PluginHost::new(Arc::new(NoHttp), limits());
    let tmp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("x.wasm"), "(module)").unwrap();
    std::fs::write(tmp.path().join("mbl-plugin.toml"), MANIFEST).unwrap();
    std::os::unix::fs::symlink(outside.path().join("x.wasm"), tmp.path().join("plugin.wasm"))
        .unwrap();
    assert!(host.load_package(tmp.path()).await.unwrap_err().contains("outside"));
}

#[tokio::test(flavor = "multi_thread")]
async fn installed_packages_load_by_active_version() {
    let root = tempfile::tempdir().unwrap();
    let module = wat(
        &format!("(call $out (i32.const 1024) (i32.const {}))", RATINGS.len()),
        &[(1024, RATINGS)],
    );
    let good = root.path().join("se.example.test");
    package(&good.join("1.0.0"), &module);
    package(&good.join("0.9.0"), "broken");
    std::fs::write(good.join("active"), "1.0.0\n").unwrap();
    // Wrong folder name for the manifest id.
    let wrong = root.path().join("se.example.other");
    package(&wrong.join("1.0.0"), &module);
    std::fs::write(wrong.join("active"), "1.0.0").unwrap();
    // No active marker.
    package(&root.path().join("se.example.idle").join("1.0.0"), &module);

    let host = PluginHost::new(Arc::new(NoHttp), limits());
    let report = host.load_installed(root.path(), &|_| Ok(())).await;
    assert_eq!(report.loaded, vec!["se.example.test".to_string()]);
    assert_eq!(report.skipped.len(), 2, "{:?}", report.skipped);
    assert_eq!(host.with_capability(Capability::MetadataRatings).await, vec!["se.example.test"]);
    assert!(host.with_capability(Capability::Subtitles).await.is_empty());
    assert!(ratings(&host).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn external_plugins_are_called_with_the_token() {
    use axum::{Json, Router, http::HeaderMap, routing::post};

    let app = Router::new().route(
        "/base/v1/call",
        post(|headers: HeaderMap, Json(request): Json<PluginRequest>| async move {
            let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
            if auth != "Bearer secret-token" {
                return (axum::http::StatusCode::UNAUTHORIZED, Json(serde_json::json!({})));
            }
            let answer = serde_json::json!({"ok": {
                "streams": [{"url": "https://cdn.example.com/a.m3u8", "format": "hls"}],
                "echo": request.call,
            }});
            (axum::http::StatusCode::OK, Json(answer))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let manifest = PluginManifestV1::from_toml(
        r#"
id = "se.example.remote"
name = "Remote"
version = "1.0.0"
abi = 1
kind = "external"
capabilities = ["online.resolve"]
"#,
    )
    .unwrap();
    let host = PluginHost::new(Arc::new(NoHttp), limits());
    let config = |token: &str| ExternalConfig {
        base_url: format!("http://{addr}/base/"),
        token: token.into(),
    };
    host.add_external(manifest.clone(), config("secret-token")).await.unwrap();
    let out: mbl_core::plugin_api::OnlineResolveOutput = host
        .call_as(
            "se.example.remote",
            Capability::OnlineResolve,
            "resolve",
            serde_json::json!({}),
            &serde_json::json!({"url": "https://example.com/show"}),
        )
        .await
        .unwrap();
    assert_eq!(out.streams[0].format, StreamFormat::Hls);

    host.add_external(manifest.clone(), config("wrong")).await.unwrap();
    let err = host
        .call(
            "se.example.remote",
            Capability::OnlineResolve,
            "resolve",
            serde_json::json!({}),
            serde_json::json!({}),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, CallError::Failed(ref w) if w.contains("401")), "{err:?}");

    let bad = ExternalConfig { base_url: "ftp://x".into(), token: "t".into() };
    assert!(host.add_external(manifest.clone(), bad).await.is_err());
    let empty = ExternalConfig { base_url: format!("http://{addr}"), token: " ".into() };
    assert!(host.add_external(manifest, empty).await.is_err());
}

#[test]
fn extractors_get_longer_than_other_calls() {
    let short = Limits { timeout: Duration::from_secs(10), ..limits() };
    assert_eq!(external_timeout(Capability::OnlineResolve, short), EXTERNAL_RESOLVE_TIMEOUT);
    assert_eq!(external_timeout(Capability::MetadataRatings, short), Duration::from_secs(10));
    let long = Limits { timeout: Duration::from_secs(60), ..limits() };
    assert_eq!(external_timeout(Capability::OnlineResolve, long), Duration::from_secs(60));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_extractor_is_waited_for_but_other_calls_time_out() {
    use axum::{Json, Router, routing::post};

    // Answers after 600 ms, longer than the host's 300 ms limit.
    let app = Router::new().route(
        "/v1/call",
        post(|Json(request): Json<PluginRequest>| async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            let answer = if request.call == "resolve" {
                serde_json::json!({"ok": {"streams": [
                    {"url": "https://cdn.example.com/a.mp4", "format": "mp4"}
                ]}})
            } else {
                serde_json::json!({"ok": {"ratings": []}})
            };
            Json(answer)
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let manifest = PluginManifestV1::from_toml(
        r#"
id = "se.example.slow"
name = "Slow"
version = "1.0.0"
abi = 1
kind = "external"
capabilities = ["online.resolve", "metadata.ratings"]
"#,
    )
    .unwrap();
    let host = PluginHost::new(
        Arc::new(NoHttp),
        Limits { timeout: Duration::from_millis(300), ..limits() },
    );
    let config = ExternalConfig { base_url: format!("http://{addr}"), token: "t".into() };
    host.add_external(manifest, config).await.unwrap();

    let out: mbl_core::plugin_api::OnlineResolveOutput = host
        .call_as(
            "se.example.slow",
            Capability::OnlineResolve,
            "resolve",
            serde_json::json!({}),
            &serde_json::json!({"url": "https://www.youtube.com/watch?v=abcdefghijk"}),
        )
        .await
        .unwrap();
    assert_eq!(out.streams.len(), 1);

    let err = host
        .call(
            "se.example.slow",
            Capability::MetadataRatings,
            "ratings",
            serde_json::json!({}),
            serde_json::json!({}),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, CallError::Failed(ref w) if w.contains("timed out")), "{err:?}");
}

/// The real Discord/Telegram plugin, unpacked, with a `min_mbl` this version has:
/// `MBL_CHAT_PLUGIN=<folder> cargo nextest run … --run-ignored only the_chat_plugin`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the built chat plugin"]
async fn the_chat_plugin_posts_to_both_services() {
    let folder = PathBuf::from(std::env::var("MBL_CHAT_PLUGIN").unwrap());
    let http = Arc::new(FakeHttp::default());
    let host = PluginHost::new(http.clone(), limits());
    let id = host.load_package(&folder).await.unwrap();
    let send = async |settings: serde_json::Value| {
        let input = serde_json::json!({"event": "media.added", "payload": {"library": "Films", "count": 2}});
        host.call(&id, Capability::Notify, "event", settings, input).await
    };
    assert!(matches!(send(serde_json::json!({})).await,
        Err(CallError::Plugin(e)) if e.code == PluginErrorCode::NotConfigured));
    let settings = serde_json::json!({
        "discordWebhook": "https://discord.com/api/webhooks/1/abc",
        "telegramToken": "12:ab", "telegramChat": "-100"
    });
    send(settings).await.unwrap();
    let seen = http.seen.lock().unwrap();
    let urls: Vec<&str> = seen.iter().map(|(r, _)| r.url.as_str()).collect();
    assert_eq!(
        urls,
        ["https://discord.com/api/webhooks/1/abc", "https://api.telegram.org/bot12:ab/sendMessage"]
    );
    assert!(seen[1].0.body.as_deref().unwrap().contains("2 new titles in Films"));
}
