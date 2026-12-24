//! The yt-dlp plugin's program (`plugins/ytdlp-extractor/server.py`) as a process of MBL's own.
//!
//! It answers on `127.0.0.1` only, on a free port, to a token made for each start. It gets none
//! of MBL's environment, and ends when MBL does: it holds the other end of its standard input.
//!
//! MBL's Windows service is LocalSystem, which may do anything. There the program is started
//! through `mbl-server run-limited`, with LocalService's rights (`mbl_platform::limited`). When
//! that fails the program does not start: it never runs as LocalSystem instead.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mbl_core::{Error, Result};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, ChildStdin, Command};

use super::programs::Paths;

const SERVER: &str = include_str!("../../../../../plugins/ytdlp-extractor/server.py");
/// The plugin's manifest, which the program also gives out itself.
pub(super) const MANIFEST: &str =
    include_str!("../../../../../plugins/ytdlp-extractor/mbl-plugin.toml");

/// A slow memory card and a busy computer: the first start reads all of Python and yt-dlp.
const START_TIMEOUT: Duration = Duration::from_secs(90);
const HEALTH_EVERY: Duration = Duration::from_secs(60);
const HEALTH_FAILURES: u32 = 3;
/// Passed on when MBL has them: what a program needs to run on Windows, and how this network
/// reaches the internet.
const PASSED_ON: &[&str] = &[
    "SystemRoot",
    "windir",
    "ComSpec",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

#[derive(Debug)]
pub(super) struct Process {
    child: Child,
    /// Held for as long as the program is to run. Not left in `child`: waiting for a child
    /// closes its input.
    input: Option<ChildStdin>,
    pub(super) url: String,
    pub(super) token: String,
    http: reqwest::Client,
    tmp: PathBuf,
    /// The last lines it wrote about errors, for when it stops.
    said: Arc<Mutex<Vec<String>>>,
}

/// Temporary files of the running programs, emptied while none runs.
pub(super) fn temporary(base: &Path) -> PathBuf {
    base.join("tmp")
}

/// No console window on a Windows server's desktop.
pub(super) fn no_window(command: &mut Command) {
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    #[cfg(not(windows))]
    let _ = command;
}

/// The command that starts Python: with fewer rights than MBL's where MBL has all of them.
async fn python(paths: &Paths, base: &Path, tmp: &Path) -> Result<Command> {
    #[cfg(windows)]
    if mbl_platform::limited::is_local_system() {
        use mbl_platform::limited::{SUBCOMMAND, confine};
        let (folder, writable) = (base.to_owned(), tmp.to_owned());
        tokio::task::spawn_blocking(move || confine(&folder, &writable))
            .await
            .map_err(Error::internal)?
            .map_err(|e| {
                Error::Unavailable(format!("The program's rights could not be limited: {e}"))
            })?;
        let mut command = Command::new(std::env::current_exe().map_err(Error::internal)?);
        command.args([SUBCOMMAND, "--"]).arg(&paths.python);
        return Ok(command);
    }
    let _ = (base, tmp);
    Ok(Command::new(&paths.python))
}

impl Process {
    /// Starts the program and waits until it, yt-dlp and Deno have shown that they work.
    pub(super) async fn start(paths: &Paths, base: &Path, cookies: &Path) -> Result<Self> {
        let app = base.join("app");
        let mut random = [0u8; 32];
        getrandom::fill(&mut random).map_err(Error::internal)?;
        let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
        // A folder of its own: during an update the old program still runs.
        let tmp = temporary(base).join(&token[..8]);
        for dir in [&app, &tmp] {
            tokio::fs::create_dir_all(dir).await.map_err(Error::internal)?;
        }
        let script = app.join("server.py");
        tokio::fs::write(&script, SERVER).await.map_err(Error::internal)?;
        tokio::fs::write(app.join("mbl-plugin.toml"), MANIFEST).await.map_err(Error::internal)?;

        let mut command = python(paths, base, &tmp).await?;
        // -I: no modules from the current folder, the user's folder or PYTHON* variables.
        command.args(["-I", "-B", "-u", "-X", "utf8"]).arg(&script).env_clear();
        for name in PASSED_ON {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        for name in ["HOME", "USERPROFILE", "TMPDIR", "TEMP", "TMP"] {
            command.env(name, &tmp);
        }
        command
            .env("PATH", &paths.deno_dir)
            .env("DENO_DIR", tmp.join("deno"))
            .env("DENO_NO_UPDATE_CHECK", "1")
            .env("YTDLP_PATH", &paths.yt_dlp)
            .env("COOKIES_FILE", cookies)
            .env("MBL_PLUGIN_TOKEN", &token)
            .env("BIND", "127.0.0.1")
            .env("PORT", "0")
            .env("STOP_WITH_STDIN", "1")
            .current_dir(&tmp)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        no_window(&mut command);
        let mut child = command
            .spawn()
            .map_err(|e| Error::Unavailable(format!("Python could not start: {e}")))?;

        let said = Arc::new(Mutex::new(Vec::new()));
        if let Some(err) = child.stderr.take() {
            let said = said.clone();
            tokio::spawn(read_lines(err, move |line| {
                tracing::debug!(target: "mbl::youtube", %line, "yt-dlp plugin");
                // Not the lines about each request it answered.
                if !line.contains(" HTTP/1.")
                    && let Ok(mut said) = said.lock()
                {
                    if said.len() >= 5 {
                        said.remove(0);
                    }
                    said.push(line.chars().take(300).collect());
                }
            }));
        }
        let (port_tx, port_rx) = tokio::sync::oneshot::channel();
        if let Some(out) = child.stdout.take() {
            let mut port_tx = Some(port_tx);
            tokio::spawn(read_lines(out, move |line| {
                let port = line.strip_prefix("mbl-ytdlp listening on 127.0.0.1:");
                if let Some(port) = port.and_then(|p| p.trim().parse::<u16>().ok()) {
                    if let Some(tx) = port_tx.take() {
                        let _ = tx.send(port);
                    }
                } else {
                    tracing::info!(target: "mbl::youtube", %line, "yt-dlp plugin");
                }
            }));
        }
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(Error::internal)?;
        let input = child.stdin.take();
        let mut process = Self { child, input, url: String::new(), token, http, tmp, said };
        match tokio::time::timeout(START_TIMEOUT, port_rx).await {
            Ok(Ok(port)) => process.url = format!("http://127.0.0.1:{port}"),
            Ok(Err(_)) => return Err(Error::Unavailable(process.why("The program stopped"))),
            Err(_) => return Err(Error::Unavailable("The program did not start in time".into())),
        }
        process.self_check().await?;
        Ok(process)
    }

    /// The program's own check that yt-dlp and Deno start.
    async fn self_check(&self) -> Result<()> {
        let answer = self
            .http
            .post(format!("{}/v1/call", self.url))
            .bearer_auth(&self.token)
            .timeout(START_TIMEOUT)
            .json(&serde_json::json!({ "abi": 1, "capability": "setup.check" }))
            .send()
            .await
            .map_err(|_| Error::Unavailable(self.why("The program did not answer")))?
            .json::<serde_json::Value>()
            .await
            .map_err(|_| Error::Unavailable("The program's answer could not be read".into()))?;
        match answer["error"]["message"].as_str() {
            Some(problem) => Err(Error::Unavailable(problem.chars().take(300).collect())),
            None if answer["ok"].is_object() => Ok(()),
            None => Err(Error::Unavailable("The program's answer could not be read".into())),
        }
    }

    fn why(&self, what: &str) -> String {
        match self.said.lock().ok().and_then(|said| said.last().cloned()) {
            Some(line) => format!("{what}: {line}"),
            None => what.to_owned(),
        }
    }

    /// Waits until the program stops, or no longer answers; says which.
    pub(super) async fn ended(&mut self) -> String {
        let mut failures = 0;
        loop {
            tokio::select! {
                status = self.child.wait() => {
                    let status = status.map(|s| s.to_string()).unwrap_or_default();
                    return self.why(&format!("The program stopped ({status})"));
                }
                () = tokio::time::sleep(HEALTH_EVERY) => {}
            }
            let healthy = self
                .http
                .get(format!("{}/healthz", self.url))
                .timeout(Duration::from_secs(10))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success());
            failures = if healthy { 0 } else { failures + 1 };
            if failures >= HEALTH_FAILURES {
                return "The program no longer answered".into();
            }
        }
    }

    /// Ends the program: its input is closed, and it is killed if that is not enough.
    pub(super) async fn stop(mut self) {
        drop(self.input.take());
        if tokio::time::timeout(Duration::from_secs(3), self.child.wait()).await.is_err() {
            let _ = self.child.kill().await;
        }
        let _ = tokio::fs::remove_dir_all(&self.tmp).await;
    }
}

async fn read_lines(from: impl AsyncRead + Unpin, mut each: impl FnMut(&str)) {
    let mut reader = BufReader::new(from);
    let mut line = Vec::new();
    // Bytes, not `lines()`: one line that is not UTF-8 must not end the reading, or the program
    // would stop when the pipe is full.
    while matches!(reader.read_until(b'\n', &mut line).await, Ok(n) if n > 0) {
        let text = String::from_utf8_lossy(&line);
        let text = text.trim();
        if !text.is_empty() {
            each(text);
        }
        line.clear();
    }
}
