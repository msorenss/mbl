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
}

#[derive(Deserialize)]
struct ChatMessage {
    #[serde(default)]
    content: String,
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
        let body = serde_json::json!({
            "model": self.model,
            "stream": false,
            // Keep the model loaded a while, as the NPU keeps its VLM.
            "keep_alive": "15m",
            "options": { "num_predict": max_tokens, "temperature": 0.2 },
            "messages": [{ "role": "user", "content": prompt, "images": [image] }],
        });
        let answer = self
            .http
            .post(format!("{}/api/chat", self.base))
            .json(&body)
            .timeout(DESCRIBE_TIMEOUT)
            .send()
            .await;
        let resp = match answer.and_then(reqwest::Response::error_for_status) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(target: "mbl::ai", model = %self.model, error = %e.without_url(), "Ollama gave no scene description");
                return None;
            }
        };
        let text = resp.json::<ChatAnswer>().await.ok()?.message?.content;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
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
