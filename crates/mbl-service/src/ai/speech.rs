//! Speech to text on the server, for talking to the chat instead of typing.
//!
//! Runs Whisper on a Hailo-10H NPU when a Whisper `.hef` is installed, otherwise whisper.cpp when
//! the Hardware page installed it (Windows, or any server without the NPU), so speech never leaves
//! the house. Without either the web app uses the browser's own speech recognition instead and
//! says so. Reading replies aloud happens in the browser or with Piper (`voices`).

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use mbl_core::{Actor, Error, Result};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use utoipa::ToSchema;

/// Largest recording accepted (about a minute of compressed speech).
pub const MAX_AUDIO_BYTES: usize = 4 * 1024 * 1024;
/// Longest speech transcribed.
const MAX_SECONDS: usize = 60;
const DECODE_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpeechStatus {
    /// The server can turn speech into text (Whisper on the NPU, or whisper.cpp).
    pub server_recognition: bool,
    /// Which model, e.g. `Whisper-Base.hef` or `whisper.cpp(ggml-base.bin)`.
    pub engine: Option<String>,
    /// Languages the server can read aloud (Piper voices installed).
    #[serde(default)]
    pub server_voices: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    pub text: String,
    pub engine: String,
}

#[derive(Debug, Clone)]
pub struct SpeechService {
    ffmpeg: PathBuf,
}

impl Default for SpeechService {
    fn default() -> Self {
        Self::new()
    }
}

/// Raw little-endian f32 samples as floats.
fn samples(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

impl SpeechService {
    pub fn new() -> Self {
        Self { ffmpeg: PathBuf::from("ffmpeg") }
    }

    /// Use this FFmpeg to decode recordings.
    pub fn with_ffmpeg(mut self, ffmpeg: PathBuf) -> Self {
        self.ffmpeg = ffmpeg;
        self
    }

    pub async fn status(&self) -> SpeechStatus {
        let engine = tokio::task::spawn_blocking(mbl_ai::recognizer).await.ok().flatten();
        SpeechStatus {
            server_recognition: engine.is_some(),
            engine: engine.map(|e| e.name()),
            server_voices: Vec::new(),
        }
    }

    /// Recording (WebM/Ogg/MP4/WAV from the browser) to 16 kHz mono floats.
    async fn decode(&self, audio: &[u8]) -> Result<Vec<f32>> {
        let mut child = tokio::process::Command::new(&self.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i", "pipe:0"])
            .args([
                "-t",
                &MAX_SECONDS.to_string(),
                "-ac",
                "1",
                "-ar",
                "16000",
                "-f",
                "f32le",
                "pipe:1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| Error::Unavailable(format!("FFmpeg could not start: {e}")))?;
        let mut stdin = child.stdin.take().ok_or_else(|| Error::Internal("no stdin".into()))?;
        let input = audio.to_vec();
        let writer = tokio::spawn(async move {
            let _ = stdin.write_all(&input).await;
        });
        let output = tokio::time::timeout(DECODE_TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| Error::Unavailable("decoding the recording took too long".into()))?
            .map_err(Error::internal)?;
        let _ = writer.await;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr);
            let reason = reason.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
            tracing::warn!(bytes = audio.len(), %reason, "speech recording could not be decoded");
            return Err(Error::Validation("The recording could not be read".into()));
        }
        Ok(samples(&output.stdout))
    }

    /// Speech to text with Whisper on the NPU. `language` is a two-letter code or `None` to let
    /// the model decide.
    pub async fn transcribe(
        &self,
        actor: &Actor,
        audio: &[u8],
        language: Option<&str>,
    ) -> Result<Transcript> {
        if actor.is_managed {
            return Err(Error::Forbidden);
        }
        if audio.is_empty() || audio.len() > MAX_AUDIO_BYTES {
            return Err(Error::Validation("Send a recording of up to about a minute".into()));
        }
        let Some(engine) = tokio::task::spawn_blocking(mbl_ai::recognizer).await.ok().flatten()
        else {
            return Err(Error::Unavailable(
                "speech recognition on the server needs Whisper on a Hailo-10H or whisper.cpp \
                 (Hardware page)"
                    .into(),
            ));
        };
        let name = engine.name();
        let pcm = self.decode(audio).await?;
        // Under a quarter of a second (a tap on the button): nothing was said.
        if pcm.len() < 4_000 {
            tracing::info!(bytes = audio.len(), samples = pcm.len(), "speech recording too short");
            return Ok(Transcript { text: String::new(), engine: name });
        }
        let language = language
            .map(|l| l.trim().to_ascii_lowercase())
            .filter(|l| l.len() == 2 && l.chars().all(|c| c.is_ascii_lowercase()));
        let started = std::time::Instant::now();
        let text = engine
            .transcribe(&pcm, language.as_deref())
            .await
            .ok_or_else(|| Error::Unavailable(format!("{name} could not transcribe this")))?;
        let took_ms = started.elapsed().as_millis() as u64;
        let heard = if text.is_empty() { "(nothing heard)" } else { text.as_str() };
        if name.starts_with("whisper.cpp") {
            tracing::info!(target: "mbl::ai", engine = %name, took_ms, text = %heard, "whisper.cpp recognized speech");
        } else {
            tracing::info!(
                target: "mbl::npu",
                npu_model = %name,
                took_ms,
                npu_text = %heard,
                "NPU recognized speech"
            );
        }
        Ok(Transcript { text, engine: name })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_little_endian_floats() {
        let bytes: Vec<u8> = [0.5f32, -1.0].iter().flat_map(|f| f.to_le_bytes()).collect();
        assert_eq!(samples(&bytes), vec![0.5, -1.0]);
    }
}
