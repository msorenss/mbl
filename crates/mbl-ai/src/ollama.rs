//! Scene sentences from a vision model in Ollama (plan W1).
//!
//! Ollama runs vision models (Qwen2.5-VL, Gemma 3, LLaVA…) on NVIDIA, AMD and the processor and
//! handles downloads and memory itself. MBL sends the frame as an image to `/api/chat` and gets
//! the sentence back. It works the same on Windows, Linux PCs, Macs and a Pi without Hailo
//! (slowly).

use std::time::Duration;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::SceneDescriber;

/// Ollama's default address.
pub const DEFAULT_URL: &str = "http://127.0.0.1:11434";
/// A vision model takes seconds per frame, longer the first time it loads.
const DESCRIBE_TIMEOUT: Duration = Duration::from_secs(120);

/// A vision model in Ollama.
#[derive(Debug, Clone)]
pub struct OllamaVision {
    base: String,
    model: String,
    http: reqwest::Client,
}

/// `http://host:11434/` or `http://host:11434/v1` (the assistant's OpenAI-compatible address)
/// → `http://host:11434`.
pub fn native_base(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    url.strip_suffix("/v1").unwrap_or(url).trim_end_matches('/').to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OllamaModelInfo {
    pub name: String,
    pub size_bytes: Option<u64>,
    /// Ollama says the model takes images.
    pub vision: bool,
}

#[derive(Deserialize)]
struct Tags {
    #[serde(default)]
    models: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    name: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    details: Option<TagDetails>,
}

#[derive(Deserialize, Default)]
struct TagDetails {
    #[serde(default)]
    families: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Show {
    #[serde(default)]
    capabilities: Vec<String>,
}

#[derive(Deserialize)]
struct ChatAnswer {
    message: Option<ChatMessage>,
    #[serde(default)]
    done_reason: Option<String>,
}

#[derive(Deserialize, Default)]
struct ChatMessage {
    #[serde(default)]
    content: String,
    #[serde(default)]
    thinking: String,
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
        // Ollama is usually on this computer or the LAN: never through a system proxy.
        .no_proxy()
        .build()
        .unwrap_or_default()
}

/// Names that say "vision" when Ollama is too old to report capabilities.
fn looks_like_vision(name: &str, families: &[String]) -> bool {
    let name = name.to_ascii_lowercase();
    families.iter().any(|f| f == "clip" || f == "mllama")
        || ["-vl", "vl:", "vision", "llava", "gemma3", "minicpm-v", "moondream", "bakllava"]
            .iter()
            .any(|w| name.contains(w))
}

/// The models installed in the Ollama at `url`, vision models first.
pub async fn list_models(url: &str) -> Result<Vec<OllamaModelInfo>, String> {
    let base = native_base(url);
    let http = client();
    let tags: Tags = http
        .get(format!("{base}/api/tags"))
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| format!("Ollama did not answer at {base}: {}", e.without_url()))?
        .error_for_status()
        .map_err(|e| {
            format!("Ollama answered {}", e.status().map(|s| s.to_string()).unwrap_or_default())
        })?
        .json()
        .await
        .map_err(|_| "Ollama's model list could not be read".to_owned())?;
    let mut out = Vec::new();
    for tag in tags.models {
        let families = tag.details.unwrap_or_default().families.unwrap_or_default();
        let show = http
            .post(format!("{base}/api/show"))
            .json(&serde_json::json!({ "model": tag.name }))
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .ok()
            .and_then(|r| r.error_for_status().ok());
        let capabilities = match show {
            Some(resp) => resp.json::<Show>().await.map(|s| s.capabilities).unwrap_or_default(),
            None => Vec::new(),
        };
        let vision = if capabilities.is_empty() {
            looks_like_vision(&tag.name, &families)
        } else {
            capabilities.iter().any(|c| c == "vision")
        };
        out.push(OllamaModelInfo { name: tag.name, size_bytes: tag.size, vision });
    }
    out.sort_by_key(|m| (!m.vision, m.name.clone()));
    Ok(out)
}

impl OllamaVision {
    pub fn new(url: &str, model: &str) -> Self {
        Self { base: native_base(url), model: model.trim().to_owned(), http: client() }
    }

    pub fn model(&self) -> &str {
        &self.model
    }
}

#[async_trait::async_trait]
impl SceneDescriber for OllamaVision {
    fn name(&self) -> String {
        format!("ollama({})", self.model)
    }

    fn uses_gpu(&self) -> bool {
        // Ollama uses the graphics card when it has one; giving way costs nothing on a CPU.
        true
    }

    async fn describe(&self, jpeg: &[u8], prompt: &str, max_tokens: u32) -> Option<String> {
        let image = base64::engine::general_purpose::STANDARD.encode(jpeg);
        let mut body = serde_json::json!({
            "model": self.model,
            "stream": false,
            // Thinking models (Qwen3-VL, Gemma 3n…) otherwise spend every token of a short
            // answer on reasoning and leave the sentence empty.
            "think": false,
            // Keep the model loaded a while, as the NPU keeps its VLM.
            "keep_alive": "15m",
            "options": { "num_predict": max_tokens, "temperature": 0.2 },
            "messages": [{ "role": "user", "content": prompt, "images": [image] }],
        });
        let mut answer = self.chat(&body).await;
        if let Err(ChatError { status: Some(400), message }) = &answer
            && message.to_ascii_lowercase().contains("think")
        {
            // An Ollama that does not know `think` for this model: ask again without it.
            body.as_object_mut().map(|o| o.remove("think"));
            answer = self.chat(&body).await;
        }
        let answer = match answer {
            Ok(a) => a,
            Err(e) => {
                tracing::warn!(
                    target: "mbl::ai",
                    model = %self.model,
                    status = e.status.unwrap_or(0),
                    error = %e.message,
                    "Ollama gave no scene description"
                );
                return None;
            }
        };
        let message = answer.message.unwrap_or_default();
        let text = message.content.trim();
        if text.is_empty() {
            let reason = match (answer.done_reason.as_deref(), message.thinking.is_empty()) {
                (Some("length"), false) => {
                    "the model spent its words thinking; pick an instruct model".to_owned()
                }
                (Some(r), _) => format!("the answer was empty (done_reason {r})"),
                (None, _) => "the answer was empty".to_owned(),
            };
            tracing::warn!(target: "mbl::ai", model = %self.model, error = %reason, "Ollama gave no scene description");
            return None;
        }
        Some(text.to_owned())
    }
}

/// Ollama's runner stops before the model loads and Ollama only says "process has terminated":
/// the reason is in Ollama's own log. A wrong `OLLAMA_KV_CACHE_TYPE` (`q_8` for `q8_0`) is a
/// common one.
fn load_hint(said: &str) -> &'static str {
    if said.contains("process has terminated") {
        " (Ollama could not start the model. The reason is at the end of Ollama's server.log, \
         on Windows %LOCALAPPDATA%\\Ollama\\server.log. Check OLLAMA_KV_CACHE_TYPE: it takes \
         f16, q8_0 or q4_0.)"
    } else {
        ""
    }
}

/// Why `/api/chat` gave no answer: Ollama's own words when it sent any.
#[derive(Debug)]
struct ChatError {
    status: Option<u16>,
    message: String,
}

impl OllamaVision {
    async fn chat(&self, body: &serde_json::Value) -> Result<ChatAnswer, ChatError> {
        let base = &self.base;
        let resp = self
            .http
            .post(format!("{base}/api/chat"))
            .json(body)
            .timeout(DESCRIBE_TIMEOUT)
            .send()
            .await
            .map_err(|e| ChatError {
                status: None,
                message: format!("Ollama did not answer at {base}: {}", e.without_url()),
            })?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(|e| ChatError {
            status: Some(status.as_u16()),
            message: format!("the answer broke off: {}", e.without_url()),
        })?;
        if !status.is_success() {
            // Ollama explains itself in `{"error": "..."}`: a missing model, too little memory,
            // a model that does not take images, an Ollama too old for the model.
            let said = serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .and_then(|v| v["error"].as_str().map(str::to_owned))
                .unwrap_or_else(|| String::from_utf8_lossy(&bytes).chars().take(200).collect());
            return Err(ChatError {
                status: Some(status.as_u16()),
                message: format!("Ollama answered {status}: {}{}", said.trim(), load_hint(&said)),
            });
        }
        serde_json::from_slice(&bytes).map_err(|e| ChatError {
            status: Some(status.as_u16()),
            message: format!("Ollama's answer could not be read: {e}"),
        })
    }
}

/// A vision model MBL offers to pull into Ollama, with what it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisionModelEntry {
    /// Ollama's name, with the tag (`qwen3-vl:4b-instruct`).
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// What `ollama pull` downloads (from ollama.com/library, December 2026).
    pub download_bytes: u64,
    /// Graphics memory while describing a frame: the weights, the image encoder and a
    /// 4096-token context. An estimate; Ollama reports the real figure once it is loaded.
    pub vram_bytes: u64,
}

const GB: u64 = 1_000_000_000;

/// Vision models for scene sentences, smallest first. Instruct tags, because thinking tags spend
/// seconds reasoning before a one-line description.
pub const VISION_CATALOG: &[VisionModelEntry] = &[
    VisionModelEntry {
        name: "qwen3-vl:2b-instruct",
        title: "Qwen3-VL 2B",
        description: "Smallest and fastest. Plain sentences; misses details.",
        download_bytes: 1_900_000_000,
        vram_bytes: 3_500_000_000,
    },
    VisionModelEntry {
        name: "qwen3-vl:4b-instruct",
        title: "Qwen3-VL 4B",
        description: "Good sentences at a low cost. The choice for 6–8 GB cards.",
        download_bytes: 3_300_000_000,
        vram_bytes: 5_000_000_000,
    },
    VisionModelEntry {
        name: "gemma3:4b",
        title: "Gemma 3 4B",
        description: "Google's small model; good at many languages.",
        download_bytes: 3_400_000_000,
        vram_bytes: 5_500_000_000,
    },
    VisionModelEntry {
        name: "qwen2.5vl:7b",
        title: "Qwen2.5-VL 7B",
        description: "The older Qwen, well tested with MBL's prompts.",
        download_bytes: 6_000_000_000,
        vram_bytes: 8_000_000_000,
    },
    VisionModelEntry {
        name: "qwen3-vl:8b-instruct",
        title: "Qwen3-VL 8B",
        description: "Detailed, accurate sentences. Wants a 10–12 GB card.",
        download_bytes: 6_200_000_000,
        vram_bytes: 8_200_000_000,
    },
    VisionModelEntry {
        name: "gemma3:12b",
        title: "Gemma 3 12B",
        description: "Rich descriptions for 12–16 GB cards.",
        download_bytes: 8_200_000_000,
        vram_bytes: 11_000_000_000,
    },
    VisionModelEntry {
        name: "qwen3-vl:30b-a3b-instruct",
        title: "Qwen3-VL 30B-A3B",
        description: "Large but quick (only 3B active per word). For 24 GB cards.",
        download_bytes: 20 * GB,
        vram_bytes: 22 * GB,
    },
];

pub fn vision_entry(name: &str) -> Option<&'static VisionModelEntry> {
    VISION_CATALOG.iter().find(|e| e.name == name.trim())
}

/// Will a model run well on a card with `vram` bytes?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum VramFit {
    /// Fits with room for the desktop and transcoding.
    Fits,
    /// Fits only just: transcoding or other programs may push part of it onto the processor.
    Tight,
    /// Ollama runs part of it on the processor: a sentence takes many seconds.
    TooBig,
    /// No graphics memory known here (Ollama on another computer, or no card found).
    Unknown,
}

/// Room left for the desktop, the transcoder's sessions and Ollama's own buffers.
const VRAM_HEADROOM: u64 = 1_000_000_000;

pub fn vram_fit(need: u64, vram: Option<u64>) -> VramFit {
    match vram {
        None | Some(0) => VramFit::Unknown,
        Some(have) if need + VRAM_HEADROOM <= have => VramFit::Fits,
        Some(have) if need <= have => VramFit::Tight,
        Some(_) => VramFit::TooBig,
    }
}

/// Is `url` this computer, so this computer's graphics card is the one Ollama uses?
pub fn is_local(url: &str) -> bool {
    reqwest::Url::parse(&native_base(url))
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .is_some_and(|h| {
            matches!(h.as_str(), "127.0.0.1" | "localhost" | "[::1]" | "::1" | "0.0.0.0")
        })
}

/// Is `url` this computer, also when it is written as this computer's name or one of its own
/// network addresses (`http://my-pc:11434`, `http://192.168.1.20:11434`)? Ollama on the same
/// computer then uses this computer's graphics card.
pub async fn is_this_computer(url: &str) -> bool {
    if is_local(url) {
        return true;
    }
    let Some(parsed) = reqwest::Url::parse(&native_base(url)).ok() else { return false };
    let Some(host) = parsed.host_str().map(|h| h.trim_matches(['[', ']']).to_owned()) else {
        return false;
    };
    let named =
        ["COMPUTERNAME", "HOSTNAME"].iter().filter_map(|v| std::env::var(v).ok()).any(|n| {
            let n = n.trim();
            !n.is_empty()
                && (host.eq_ignore_ascii_case(n)
                    || host.split('.').next().is_some_and(|first| first.eq_ignore_ascii_case(n)))
        });
    if named {
        return true;
    }
    let port = parsed.port_or_known_default().unwrap_or(11434);
    let Ok(Ok(addrs)) = tokio::time::timeout(
        Duration::from_secs(2),
        tokio::net::lookup_host((host.as_str(), port)),
    )
    .await
    else {
        return false;
    };
    addrs.into_iter().any(|a| is_own_address(a.ip()))
}

/// An address of this computer: loopback, or one a socket can be bound to here.
fn is_own_address(ip: std::net::IpAddr) -> bool {
    ip.is_loopback()
        || ip.is_unspecified()
        || std::net::UdpSocket::bind(std::net::SocketAddr::new(ip, 0)).is_ok()
}

/// A model Ollama has loaded now (`/api/ps`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LoadedModel {
    pub name: String,
    /// Memory in use in all.
    pub size_bytes: u64,
    /// Of that, on the graphics card; the rest runs on the processor.
    pub vram_bytes: u64,
}

#[derive(Deserialize)]
struct Ps {
    #[serde(default)]
    models: Vec<PsModel>,
}

#[derive(Deserialize)]
struct PsModel {
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    size_vram: u64,
}

/// The models Ollama has in memory now, with how much of each is on the graphics card.
pub async fn loaded_models(url: &str) -> Result<Vec<LoadedModel>, String> {
    let base = native_base(url);
    let ps: Ps = client()
        .get(format!("{base}/api/ps"))
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("Ollama did not answer at {base}: {}", e.without_url()))?
        .json()
        .await
        .map_err(|_| "Ollama's list of loaded models could not be read".to_owned())?;
    Ok(ps
        .models
        .into_iter()
        .map(|m| LoadedModel { name: m.name, size_bytes: m.size, vram_bytes: m.size_vram })
        .collect())
}

/// Adds up `ollama pull`'s progress lines, which come one layer at a time.
#[derive(Debug, Default)]
pub struct PullProgress {
    layers: Vec<(String, u64, u64)>,
    pub status: String,
}

impl PullProgress {
    /// Take one line; an `error` line ends the pull.
    pub fn line(&mut self, line: &str) -> Result<(), String> {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else { return Ok(()) };
        if let Some(e) = v["error"].as_str() {
            return Err(e.to_owned());
        }
        if let Some(s) = v["status"].as_str() {
            self.status = s.chars().take(80).collect();
        }
        if let (Some(digest), Some(total)) = (v["digest"].as_str(), v["total"].as_u64()) {
            let done = v["completed"].as_u64().unwrap_or(0).min(total);
            match self.layers.iter_mut().find(|l| l.0 == digest) {
                Some(l) => {
                    l.1 = total;
                    l.2 = l.2.max(done);
                }
                None => self.layers.push((digest.to_owned(), total, done)),
            }
        }
        Ok(())
    }

    pub fn received(&self) -> u64 {
        self.layers.iter().map(|l| l.2).sum()
    }

    pub fn total(&self) -> Option<u64> {
        let t: u64 = self.layers.iter().map(|l| l.1).sum();
        (t > 0).then_some(t)
    }

    pub fn succeeded(&self) -> bool {
        self.status == "success"
    }
}

/// `ollama pull model`, calling `progress` as it goes. No overall time limit (models are
/// gigabytes), but a pause of two minutes ends it.
pub async fn pull(
    url: &str,
    model: &str,
    mut progress: impl FnMut(&PullProgress) + Send,
) -> Result<(), String> {
    let base = native_base(url);
    let mut resp = client()
        .post(format!("{base}/api/pull"))
        .json(&serde_json::json!({ "model": model, "stream": true }))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("Ollama did not answer at {base}: {}", e.without_url()))?;
    let mut state = PullProgress::default();
    let mut pending = String::new();
    loop {
        let chunk = tokio::time::timeout(Duration::from_secs(120), resp.chunk())
            .await
            .map_err(|_| "The download stalled".to_owned())?
            .map_err(|e| format!("The download broke off: {}", e.without_url()))?;
        let Some(chunk) = chunk else { break };
        pending.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(end) = pending.find('\n') {
            let line: String = pending.drain(..=end).collect();
            state.line(&line)?;
            progress(&state);
        }
    }
    if !pending.trim().is_empty() {
        state.line(&pending)?;
        progress(&state);
    }
    if state.succeeded() {
        Ok(())
    } else {
        Err("Ollama stopped before the model was complete".into())
    }
}

/// `ollama rm model`.
pub async fn delete(url: &str, model: &str) -> Result<(), String> {
    let base = native_base(url);
    let resp = client()
        .delete(format!("{base}/api/delete"))
        .json(&serde_json::json!({ "model": model }))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("Ollama did not answer at {base}: {}", e.without_url()))?;
    if resp.status().is_success() || resp.status() == reqwest::StatusCode::NOT_FOUND {
        Ok(())
    } else {
        Err(format!("Ollama answered {}", resp.status()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_vision_names() {
        assert_eq!(native_base("http://127.0.0.1:11434/v1/"), "http://127.0.0.1:11434");
        assert_eq!(native_base(" http://pc:11434 "), "http://pc:11434");
        assert!(looks_like_vision("qwen2.5vl:7b", &[]));
        assert!(looks_like_vision("qwen3-vl:4b", &[]));
        assert!(looks_like_vision("gemma3:4b", &[]));
        assert!(looks_like_vision("x", &["clip".into()]));
        assert!(!looks_like_vision("llama3.2:3b", &["llama".into()]));
    }

    #[test]
    fn a_runner_that_will_not_start_points_to_the_log() {
        assert!(
            load_hint("llama-server process has terminated: exit status 1")
                .contains("OLLAMA_KV_CACHE_TYPE")
        );
        assert_eq!(load_hint("model 'x' not found"), "");
    }

    #[test]
    fn vram_fit_and_catalog() {
        assert_eq!(vram_fit(5 * GB, Some(8 * GB)), VramFit::Fits);
        assert_eq!(vram_fit(8 * GB / 10 * 9, Some(8 * GB)), VramFit::Tight);
        assert_eq!(vram_fit(11 * GB, Some(8 * GB)), VramFit::TooBig);
        assert_eq!(vram_fit(1, None), VramFit::Unknown);
        assert!(VISION_CATALOG.windows(2).all(|w| w[0].vram_bytes <= w[1].vram_bytes));
        assert!(VISION_CATALOG.iter().all(|e| e.vram_bytes > e.download_bytes));
        assert!(VISION_CATALOG.iter().all(|e| looks_like_vision(e.name, &[])));
        assert_eq!(vision_entry(" gemma3:4b").map(|e| e.title), Some("Gemma 3 4B"));
        assert!(is_local("http://127.0.0.1:11434") && is_local("http://localhost:11434/v1"));
        assert!(!is_local("http://gpu-box:11434"));
    }

    #[tokio::test]
    async fn own_names_and_addresses_are_this_computer() {
        assert!(is_this_computer("http://127.0.0.1:11434").await);
        assert!(is_this_computer("http://127.0.0.2:11434").await);
        assert!(!is_this_computer("http://192.0.2.1:11434").await);
        assert!(!is_this_computer("not a url").await);
        // Bind to this computer's own outward address, if it has one, to find it.
        let own = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| s.connect("192.0.2.1:9").map(|()| s))
            .and_then(|s| s.local_addr())
            .map(|a| a.ip());
        if let Ok(ip) = own
            && !ip.is_unspecified()
        {
            assert!(is_this_computer(&format!("http://{ip}:11434")).await, "{ip}");
        }
    }

    #[test]
    fn pull_progress_adds_up_layers() {
        let mut p = PullProgress::default();
        for line in [
            r#"{"status":"pulling manifest"}"#,
            r#"{"status":"pulling a","digest":"sha256:a","total":1000,"completed":500}"#,
            r#"{"status":"pulling b","digest":"sha256:b","total":100}"#,
            r#"{"status":"pulling a","digest":"sha256:a","total":1000,"completed":1000}"#,
            "not json",
        ] {
            p.line(line).unwrap();
        }
        assert_eq!((p.received(), p.total()), (1000, Some(1100)));
        assert!(!p.succeeded());
        p.line(r#"{"status":"success"}"#).unwrap();
        assert!(p.succeeded());
        assert_eq!(
            p.line(r#"{"error":"pull model manifest: file does not exist"}"#).unwrap_err(),
            "pull model manifest: file does not exist"
        );
    }

    /// A tiny Ollama on localhost: the frame arrives as an image and the answer comes back.
    #[tokio::test]
    async fn describes_a_frame_and_lists_models() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 1 << 16];
                    let mut got = Vec::new();
                    loop {
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        got.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&got);
                        if let Some(end) = text.find("\r\n\r\n") {
                            let len = text[..end]
                                .lines()
                                .find_map(|l| {
                                    l.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                                })
                                .unwrap_or(0);
                            if got.len() >= end + 4 + len {
                                break;
                            }
                        }
                    }
                    let text = String::from_utf8_lossy(&got).to_string();
                    let body = if text.starts_with("GET /api/tags") {
                        r#"{"models":[{"name":"llama3.2:3b","size":2000},{"name":"qwen2.5vl:7b","size":6000}]}"#.to_owned()
                    } else if text.starts_with("POST /api/show") {
                        if text.contains("qwen") {
                            r#"{"capabilities":["completion","vision"]}"#
                        } else {
                            r#"{"capabilities":["completion"]}"#
                        }
                        .to_owned()
                    } else if text.starts_with("POST /api/chat") {
                        assert!(
                            text.contains("\"images\":[\"/9j/"),
                            "the frame goes as base64 JPEG"
                        );
                        assert!(text.contains("\"num_predict\":60"));
                        r#"{"message":{"role":"assistant","content":" A man walks in the snow. "}}"#
                            .to_owned()
                    } else {
                        "{}".to_owned()
                    };
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(reply.as_bytes()).await;
                });
            }
        });
        let url = format!("http://{addr}/v1");
        let models = list_models(&url).await.unwrap();
        assert_eq!(models[0].name, "qwen2.5vl:7b");
        assert!(models[0].vision && !models[1].vision);
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];
        let engine = OllamaVision::new(&url, "qwen2.5vl:7b");
        assert_eq!(
            engine.describe(&jpeg, "Describe", 60).await.as_deref(),
            Some("A man walks in the snow.")
        );
        assert_eq!(engine.name(), "ollama(qwen2.5vl:7b)");
    }
}
