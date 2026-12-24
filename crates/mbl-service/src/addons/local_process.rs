//! A Python program MBL has downloaded and runs itself: the yt-dlp plugin's, and SearXNG.
//!
//! It answers on `127.0.0.1` only, on a free port, to a token made for each start. It gets none
//! of MBL's environment, and ends when MBL does: it holds the other end of its standard input.
//!
//! MBL's Windows service is LocalSystem, which may do anything. There the program is started
//! through `mbl-server run-limited`, with LocalService's rights and shut out of
//! MBL's other programs' folders (`mbl_platform::limited`). When
//! that fails the program does not start: it never runs as LocalSystem instead.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mbl_core::{Error, Result};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, ChildStdin, Command};

/// A slow memory card and a busy computer: the first start reads all of Python and the program.
pub(crate) const START_TIMEOUT: Duration = Duration::from_secs(90);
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

/// What to start, and how it tells that it runs.
pub(crate) struct Launch<'a> {
    /// Its name in MBL's log.
    pub(crate) name: &'static str,
    pub(crate) python: &'a Path,
    /// Files written to `<base>/app` first; the first one is the program.
    pub(crate) files: &'a [(&'static str, &'static str)],
    /// The line it prints when it listens, up to the port.
    pub(crate) announces: &'static str,
}

#[derive(Debug)]
pub(crate) struct Process {
    child: Child,
    /// Held for as long as the program is to run. Not left in `child`: waiting for a child
    /// closes its input.
    input: Option<ChildStdin>,
    pub(crate) url: String,
    pub(crate) token: String,
    /// Reaches the program, never through a proxy.
    pub(crate) http: reqwest::Client,
    tmp: PathBuf,
    /// The last lines it wrote about errors, for when it stops.
    said: Arc<Mutex<Vec<String>>>,
}

/// Temporary files of the running programs, emptied while none runs.
pub(crate) fn temporary(base: &Path) -> PathBuf {
    base.join("tmp")
}

/// No console window on a Windows server's desktop.
pub(crate) fn no_window(command: &mut Command) {
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    #[cfg(not(windows))]
    let _ = command;
}

/// The command that starts Python: with fewer rights than MBL's where MBL has all of them.
async fn python_command(python: &Path, base: &Path, tmp: &Path) -> Result<Command> {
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
        let program = base.file_name().unwrap_or_default();
        command.args([SUBCOMMAND, "--program"]).arg(program).arg("--").arg(python);
        return Ok(command);
    }
    let _ = (base, tmp);
    Ok(Command::new(python))
}

impl Process {
    /// Starts the program and waits until it listens. `env` gets the start's token and
    /// temporary folder. The caller asks the program itself whether it works.
    pub(crate) async fn start(
        launch: Launch<'_>,
        base: &Path,
        env: impl FnOnce(&str, &Path) -> Vec<(&'static str, OsString)>,
    ) -> Result<Self> {
        let app = base.join("app");
        let mut random = [0u8; 32];
        getrandom::fill(&mut random).map_err(Error::internal)?;
        let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
        // A folder of its own: during an update the old program still runs.
        let tmp = temporary(base).join(&token[..8]);
        for dir in [&app, &tmp] {
            tokio::fs::create_dir_all(dir).await.map_err(Error::internal)?;
        }
        for (name, text) in launch.files {
            tokio::fs::write(app.join(name), text).await.map_err(Error::internal)?;
        }
        let script = app.join(launch.files.first().map_or("", |(name, _)| name));
        let (name, announces) = (launch.name, launch.announces);

        let mut command = python_command(launch.python, base, &tmp).await?;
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
            .envs(env(&token, &tmp))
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
                tracing::debug!(target: "mbl::programs", program = name, %line, "said");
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
                let port = line.strip_prefix(announces);
                if let Some(port) = port.and_then(|p| p.trim().parse::<u16>().ok()) {
                    if let Some(tx) = port_tx.take() {
                        let _ = tx.send(port);
                    }
                } else {
                    tracing::info!(target: "mbl::programs", program = name, %line, "said");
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
            Ok(Ok(port)) => {
                process.url = format!("http://127.0.0.1:{port}");
                // What it said on the way up does not explain a later stop.
                if let Ok(mut said) = process.said.lock() {
                    said.clear();
                }
            }
            Ok(Err(_)) => return Err(Error::Unavailable(process.why("The program stopped"))),
            Err(_) => return Err(Error::Unavailable("The program did not start in time".into())),
        }
        Ok(process)
    }

    pub(crate) fn why(&self, what: &str) -> String {
        match self.said.lock().ok().and_then(|said| said.last().cloned()) {
            Some(line) => format!("{what}: {line}"),
            None => what.to_owned(),
        }
    }

    /// Waits until the program stops, or no longer answers; says which.
    pub(crate) async fn ended(&mut self) -> String {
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
    pub(crate) async fn stop(mut self) {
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
