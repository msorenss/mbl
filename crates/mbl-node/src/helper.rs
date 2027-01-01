//! Converting video for the server as well: the transcode worker inside the node.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use mbl_worker::{DaemonOptions, LocalNode, Rejected, WorkerConfigFile, run_daemon};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::NodeConfigFile;

/// How long before a worker that failed is started again.
const AGAIN: Duration = Duration::from_secs(60);

/// The FFmpeg that belongs to the node's FFprobe.
pub(crate) fn ffmpeg(tools: &mbl_probe::FfTools) -> PathBuf {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let beside = tools.ffprobe.with_file_name(name);
    if beside.is_file() { beside } else { mbl_worker::find_ffmpeg(None) }
}

/// Runs the worker that the configuration names, if any.
pub(crate) struct Helper {
    config_path: PathBuf,
    ffmpeg: PathBuf,
    running: Option<(String, CancellationToken, JoinHandle<()>)>,
}

impl Helper {
    pub fn new(config_path: &Path, tools: &mbl_probe::FfTools) -> Self {
        Self { config_path: config_path.to_owned(), ffmpeg: ffmpeg(tools), running: None }
    }

    /// Follows the configuration until `stop`.
    pub async fn run(mut self, stop: CancellationToken) {
        let mut seen = None;
        while !stop.is_cancelled() {
            let now = crate::changed(&self.config_path);
            if now != seen {
                // One that cannot be read just now is read again.
                if let Ok(config) = NodeConfigFile::load(&self.config_path) {
                    seen = now;
                    self.follow(config.transcoding.as_ref()).await;
                }
            }
            tokio::select! {
                () = stop.cancelled() => {}
                () = tokio::time::sleep(crate::LOOK) => {}
            }
        }
        self.follow(None).await;
    }

    /// Starts, stops or changes the worker.
    async fn follow(&mut self, wanted: Option<&WorkerConfigFile>) {
        if self.running.as_ref().map(|(token, ..)| token) == wanted.map(|w| &w.auth_token) {
            return;
        }
        if let Some((_, stop, task)) = self.running.take() {
            stop.cancel();
            let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
        }
        if let Some(worker) = wanted.cloned() {
            let stop = CancellationToken::new();
            let token = worker.auth_token.clone();
            let task = tokio::spawn(work(
                self.config_path.clone(),
                self.ffmpeg.clone(),
                worker,
                stop.clone(),
            ));
            self.running = Some((token, stop, task));
        }
    }
}

/// Lets the worker read the node's own films from the disk and not through the server.
fn own_files(config_path: &Path) -> Option<LocalNode> {
    let url = NodeConfigFile::load(config_path).ok()?.base_url;
    let config_path = config_path.to_owned();
    // Read for every film: folders come and go while the worker runs.
    let find = move |address: &str| {
        crate::file_of_address(&NodeConfigFile::load(&config_path).ok()?, address)
    };
    Some(LocalNode { url, find: Arc::new(find) })
}

async fn work(
    config_path: PathBuf,
    ffmpeg: PathBuf,
    worker: WorkerConfigFile,
    stop: CancellationToken,
) {
    while !stop.is_cancelled() {
        let done = match DaemonOptions::detect(ffmpeg.clone()).await {
            Ok(mut options) => {
                options.node = own_files(&config_path);
                run_daemon(worker.clone(), options, stop.clone()).await
            }
            Err(error) => Err(error),
        };
        match done {
            Ok(()) => return,
            Err(error) if error.is::<Rejected>() => {
                info!("this computer was removed as a transcode worker in MBL");
                if let Err(error) = forget(&config_path, &worker) {
                    warn!(error = %format!("{error:#}"), "cannot save the configuration");
                }
                return;
            }
            Err(error) => {
                warn!(error = %format!("{error:#}"), "cannot convert video now; trying again")
            }
        }
        tokio::select! {
            () = stop.cancelled() => return,
            () = tokio::time::sleep(AGAIN) => {}
        }
    }
}

/// Takes the worker out of the configuration, unless another one is there by now.
fn forget(config_path: &Path, worker: &WorkerConfigFile) -> anyhow::Result<()> {
    let mut config = NodeConfigFile::load(config_path)?;
    if config.transcoding.as_ref().is_some_and(|t| t.auth_token == worker.auth_token) {
        config.transcoding = None;
        config.save(config_path)?;
    }
    Ok(())
}
