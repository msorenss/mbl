//! The yt-dlp plugin's program (`plugins/ytdlp-extractor/server.py`) as a process of MBL's own
//! (`local_process`).

use std::path::Path;

use mbl_core::{Error, Result};

use super::programs::Paths;
use crate::addons::local_process::{Launch, Process, START_TIMEOUT};

const SERVER: &str = include_str!("../../../../../plugins/ytdlp-extractor/server.py");
/// The plugin's manifest, which the program also gives out itself.
pub(super) const MANIFEST: &str =
    include_str!("../../../../../plugins/ytdlp-extractor/mbl-plugin.toml");

/// Starts the program and waits until it, yt-dlp and Deno have shown that they work.
pub(super) async fn start(paths: &Paths, base: &Path, cookies: &Path) -> Result<Process> {
    let launch = Launch {
        name: "yt-dlp plugin",
        python: &paths.python,
        files: &[("server.py", SERVER), ("mbl-plugin.toml", MANIFEST)],
        announces: "mbl-ytdlp listening on 127.0.0.1:",
    };
    let process = Process::start(launch, base, |token, tmp| {
        vec![
            ("PATH", paths.deno_dir.clone().into()),
            ("DENO_DIR", tmp.join("deno").into()),
            ("DENO_NO_UPDATE_CHECK", "1".into()),
            ("YTDLP_PATH", paths.yt_dlp.clone().into()),
            ("COOKIES_FILE", cookies.into()),
            ("MBL_PLUGIN_TOKEN", token.into()),
            ("BIND", "127.0.0.1".into()),
            ("PORT", "0".into()),
            ("STOP_WITH_STDIN", "1".into()),
        ]
    })
    .await?;
    self_check(&process).await?;
    Ok(process)
}

/// The program's own check that yt-dlp and Deno start.
async fn self_check(process: &Process) -> Result<()> {
    let answer = process
        .http
        .post(format!("{}/v1/call", process.url))
        .bearer_auth(&process.token)
        .timeout(START_TIMEOUT)
        .json(&serde_json::json!({ "abi": 1, "capability": "setup.check" }))
        .send()
        .await
        .map_err(|_| Error::Unavailable(process.why("The program did not answer")))?
        .json::<serde_json::Value>()
        .await
        .map_err(|_| Error::Unavailable("The program's answer could not be read".into()))?;
    match answer["error"]["message"].as_str() {
        Some(problem) => Err(Error::Unavailable(problem.chars().take(300).collect())),
        None if answer["ok"].is_object() => Ok(()),
        None => Err(Error::Unavailable("The program's answer could not be read".into())),
    }
}
