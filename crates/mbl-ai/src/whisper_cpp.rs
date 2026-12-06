//! Speech to text with whisper.cpp (plan W3).
//!
//! whisper.cpp is one small program (`whisper-cli`) with a Vulkan build for NVIDIA, AMD and Intel
//! cards and a fast processor path. MBL writes the recording as a 16 kHz WAV file, runs the
//! program with a `ggml` model and reads the text from its output. Nothing leaves the server.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use crate::SpeechRecognizer;

/// A minute of speech takes a few seconds on a card and well under a minute on a processor.
const TIMEOUT: Duration = Duration::from_secs(120);

/// whisper.cpp's program, run once per recording.
#[derive(Debug, Clone)]
pub struct WhisperCpp {
    program: PathBuf,
    model: PathBuf,
    gpu: bool,
}

/// The program's file name on this platform.
pub fn program_name() -> &'static str {
    if cfg!(windows) { "whisper-cli.exe" } else { "whisper-cli" }
}

/// `whisper-cli` somewhere under `dir` (release archives put it in a sub-folder), or on `PATH`.
pub fn find_program(dir: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: usize) -> Option<PathBuf> {
        let entries = std::fs::read_dir(dir).ok()?;
        let mut sub = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                sub.push(path);
            } else if path.file_name().and_then(|n| n.to_str()) == Some(program_name()) {
                return Some(path);
            }
        }
        if depth == 0 {
            return None;
        }
        sub.into_iter().find_map(|d| walk(&d, depth - 1))
    }
    walk(dir, 3).or_else(|| {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path).map(|d| d.join(program_name())).find(|p| p.is_file())
    })
}

/// 16 kHz mono floats as a 16-bit PCM WAV file.
pub fn wav_16k(pcm: &[f32]) -> Vec<u8> {
    let data_len = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&16_000u32.to_le_bytes());
    out.extend_from_slice(&32_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in pcm {
        let v = (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// whisper.cpp's text output without timestamps, blank lines and `[BLANK_AUDIO]`-style notes.
pub fn clean_output(stdout: &str) -> String {
    stdout
        .lines()
        .map(|l| {
            // `[00:00:00.000 --> 00:00:02.000]   text` when timestamps are on.
            let l = l.trim();
            match l.strip_prefix('[').and_then(|r| r.split_once(']')) {
                Some((stamp, rest)) if stamp.contains("-->") => rest.trim(),
                _ => l,
            }
        })
        .filter(|l| !l.is_empty())
        .filter(|l| {
            !(l.starts_with('[') && l.ends_with(']')) && !(l.starts_with('(') && l.ends_with(')'))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl WhisperCpp {
    /// `gpu` is false when the program was built for the processor only.
    pub fn new(program: PathBuf, model: PathBuf, gpu: bool) -> Self {
        Self { program, model, gpu }
    }

    fn threads() -> usize {
        std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8)
    }
}

#[async_trait::async_trait]
impl SpeechRecognizer for WhisperCpp {
    fn name(&self) -> String {
        let model = self.model.file_name().and_then(|n| n.to_str()).unwrap_or("ggml");
        format!("whisper.cpp({model})")
    }

    fn uses_gpu(&self) -> bool {
        self.gpu
    }

    async fn transcribe(&self, pcm_16k: &[f32], language: Option<&str>) -> Option<String> {
        let wav = tempfile::Builder::new().prefix("mbl-speech-").suffix(".wav").tempfile().ok()?;
        tokio::fs::write(wav.path(), wav_16k(pcm_16k)).await.ok()?;
        let mut command = tokio::process::Command::new(&self.program);
        command
            .arg("-m")
            .arg(&self.model)
            .arg("-f")
            .arg(wav.path())
            .args(["-l", language.unwrap_or("auto"), "-nt", "-np"])
            .args(["-t", &Self::threads().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(dir) = self.program.parent() {
            // The Windows build keeps its DLLs (ggml, Vulkan backend) next to the program.
            command.current_dir(dir);
        }
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashes on the server.
        let child = match command.spawn() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(target: "mbl::ai", error = %e, "whisper.cpp could not start");
                return None;
            }
        };
        let output = tokio::time::timeout(TIMEOUT, child.wait_with_output()).await.ok()?.ok()?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr);
            let reason = reason.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
            tracing::warn!(target: "mbl::ai", %reason, "whisper.cpp failed");
            return None;
        }
        Some(clean_output(&String::from_utf8_lossy(&output.stdout)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_and_samples() {
        let wav = wav_16k(&[0.0, 1.0, -1.0]);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(wav.len(), 44 + 6);
        assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), 16_000);
        assert_eq!(i16::from_le_bytes([wav[46], wav[47]]), i16::MAX);
    }

    #[test]
    fn output_is_plain_text() {
        let out = "\n [00:00:00.000 --> 00:00:02.000]   Hej, vad heter filmen?\n[BLANK_AUDIO]\n (music)\n Spela nästa.\n";
        assert_eq!(clean_output(out), "Hej, vad heter filmen? Spela nästa.");
    }

    /// A stand-in program that prints what whisper.cpp prints.
    #[cfg(unix)]
    #[tokio::test]
    async fn runs_the_program_with_the_model_and_language() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("bin").join(program_name());
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(
            &program,
            "#!/bin/sh\n# args: -m model -f wav -l lang ...\n[ \"$1\" = -m ] || exit 3\n[ -s \"$4\" ] || exit 4\necho \" Language $6.\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_program(dir.path()).as_deref(), Some(program.as_path()));
        let engine = WhisperCpp::new(program, dir.path().join("ggml-base.bin"), false);
        let text = engine.transcribe(&vec![0.0; 16_000], Some("sv")).await;
        assert_eq!(text.as_deref(), Some("Language sv."));
        assert_eq!(engine.name(), "whisper.cpp(ggml-base.bin)");
    }
}
