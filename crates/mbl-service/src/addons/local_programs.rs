//! Programs MBL downloads and runs itself (YouTube's and SearXNG's): files at fixed versions,
//! checked against their SHA-256 before they are unpacked into folders of their own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mbl_core::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::installer;

/// No program is anywhere near this large.
const MAX_PROGRAM_BYTES: u64 = 200 * 1024 * 1024;
/// Parts of the Python archive nothing here uses.
pub(crate) const PYTHON_LEAVE_OUT: &[&str] = &[
    "*/share",
    "*/include",
    "*/tcl",
    "*/tcl9*",
    "*/tk9*",
    "*/idlelib",
    "*/ensurepip",
    "*/site-packages",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Program {
    pub(crate) version: String,
    /// By platform, or `any`.
    pub(crate) files: BTreeMap<String, Download>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Download {
    pub(crate) url: String,
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

impl Program {
    /// The file for this computer.
    pub(crate) fn file(&self) -> Option<&Download> {
        self.files.get("any").or_else(|| platform().and_then(|p| self.files.get(p)))
    }

    /// What is wrong with the files' checksums, sizes or addresses.
    pub(crate) fn problem(&self) -> Option<&'static str> {
        for file in self.files.values() {
            let hex = file.sha256.len() == 64
                && file.sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            if !hex || file.size == 0 || file.size > MAX_PROGRAM_BYTES {
                return Some("has a file without a valid checksum or size");
            }
            #[cfg(not(test))]
            if !file.url.starts_with("https://") {
                return Some("has an address that is not https");
            }
        }
        None
    }
}

/// The platform's name in the list, or `None` where MBL cannot run the programs.
pub(crate) fn platform() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_env = "gnu", target_arch = "aarch64")) {
        Some("aarch64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc")
    } else {
        None
    }
}

/// How a file becomes a part's folder.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Unpack {
    /// A `.tar.gz`, without its outer folder and these patterns.
    Tar(&'static [&'static str]),
    Zip,
    /// Kept as it is, under this name.
    Copy(&'static str),
}

/// Fetches `files` (each with its name for messages) and unpacks all of them into `dir`, which
/// exists only when it is complete. `progress` gets the bytes so far.
pub(crate) async fn install_part(
    dir: &Path,
    files: &[(&str, &Download)],
    unpack: Unpack,
    http: &reqwest::Client,
    progress: &(dyn Fn(u64) + Send + Sync),
) -> Result<()> {
    let archive = dir.with_extension("download");
    let unpacked = dir.with_extension("new");
    let done = async {
        let _ = tokio::fs::remove_dir_all(&unpacked).await;
        tokio::fs::create_dir_all(&unpacked).await.map_err(Error::internal)?;
        let mut before = 0;
        for (name, file) in files {
            installer::fetch(http, &file.url, &archive, Some(file.size), &|n, _| {
                progress(before + n);
            })
            .await?;
            before += file.size;
            let fetched = archive.clone();
            let (len, digest) =
                tokio::task::spawn_blocking(move || installer::sha256_file(&fetched))
                    .await
                    .map_err(Error::internal)??;
            if len != file.size || digest != file.sha256 {
                return Err(Error::External(format!(
                    "{name} is not the expected file (size or checksum differs)"
                )));
            }
            match unpack {
                Unpack::Tar(leave_out) => untar(&archive, &unpacked, leave_out).await?,
                Unpack::Zip => {
                    let (from, to) = (archive.clone(), unpacked.clone());
                    tokio::task::spawn_blocking(move || installer::unzip(&from, &to, &[]))
                        .await
                        .map_err(Error::internal)??;
                }
                Unpack::Copy(name) => {
                    tokio::fs::copy(&archive, unpacked.join(name))
                        .await
                        .map_err(Error::internal)?;
                }
            }
        }
        tokio::fs::rename(&unpacked, dir).await.map_err(Error::internal)
    }
    .await;
    let _ = tokio::fs::remove_file(&archive).await;
    if done.is_err() {
        let _ = tokio::fs::remove_dir_all(&unpacked).await;
    }
    done
}

/// Removes what begins with one of `prefixes` in `base` and is not in `keep`.
pub(crate) async fn remove_others(base: &Path, prefixes: &[&str], keep: &[PathBuf]) {
    let Ok(mut entries) = tokio::fs::read_dir(base).await else { return };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !prefixes.iter().any(|p| name.starts_with(p)) || keep.contains(&path) {
            continue;
        }
        let removed = if path.is_dir() {
            tokio::fs::remove_dir_all(&path).await
        } else {
            tokio::fs::remove_file(&path).await
        };
        if let Err(error) = removed {
            tracing::warn!(target: "mbl::programs", %error, file = %path.display(), "could not remove an old program");
        }
    }
}

/// Unpacks a `.tar.gz` without its outer folder and without the parts that match `leave_out`.
async fn untar(archive: &Path, to: &Path, leave_out: &[&str]) -> Result<()> {
    let mut command = tokio::process::Command::new(installer::tar_program());
    command.arg("-xzf").arg(archive).arg("-C").arg(to).arg("--strip-components=1");
    for part in leave_out {
        command.arg(format!("--exclude={part}"));
    }
    super::local_process::no_window(&mut command);
    let out = command
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| Error::Unavailable(format!("Could not unpack the download: {e}")))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        tracing::warn!(target: "mbl::programs", said = %said.chars().take(500).collect::<String>(), "tar failed");
        return Err(Error::External("The download could not be unpacked".into()));
    }
    Ok(())
}
