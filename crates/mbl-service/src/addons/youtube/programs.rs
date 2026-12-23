//! The programs YouTube needs (Python, yt-dlp and Deno): which versions, where they come from,
//! and putting them in MBL's data folder.
//!
//! The list is `plugins/ytdlp-extractor/programs.json`, compiled into MBL. The same file is
//! published, signed, with MBL's plugins, so a newer yt-dlp does not have to wait for a new MBL.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mbl_core::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::installer;

const BUILT_IN: &str = include_str!("../../../../../plugins/ytdlp-extractor/programs.json");
/// The list's own format; a newer one is for a newer MBL.
const FORMAT: u32 = 1;
pub(super) const MAX_LIST_BYTES: usize = 64 * 1024;
/// No program is anywhere near this large.
const MAX_PROGRAM_BYTES: u64 = 200 * 1024 * 1024;
/// Parts of the Python archive nothing here uses.
const NOT_NEEDED: &[&str] = &[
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
#[serde(rename_all = "camelCase")]
pub(super) struct Programs {
    format: u32,
    /// Counts up with every change; a list with a lower one is never taken over a newer.
    pub(super) revision: u64,
    pub(super) yt_dlp: Program,
    pub(super) python: Program,
    pub(super) deno: Program,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Program {
    pub(super) version: String,
    /// By platform, or `any`.
    files: BTreeMap<String, Download>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Download {
    url: String,
    size: u64,
    sha256: String,
}

/// The platform's name in the list, or `None` where MBL cannot run the programs.
pub(super) fn platform() -> Option<&'static str> {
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

impl Programs {
    pub(super) fn built_in() -> Result<Self> {
        Self::parse(BUILT_IN.as_bytes())
    }

    /// A list that can be used on this computer.
    pub(super) fn parse(bytes: &[u8]) -> Result<Self> {
        let bad = |why: &str| Error::External(format!("The list of YouTube programs {why}"));
        let list: Self = serde_json::from_slice(bytes).map_err(|_| bad("cannot be read"))?;
        if list.format != FORMAT {
            return Err(bad("is made for another version of MBL"));
        }
        for program in [&list.yt_dlp, &list.python, &list.deno] {
            for file in program.files.values() {
                let hex = file.sha256.len() == 64
                    && file.sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
                if !hex || file.size == 0 || file.size > MAX_PROGRAM_BYTES {
                    return Err(bad("has a file without a valid checksum or size"));
                }
                #[cfg(not(test))]
                if !file.url.starts_with("https://") {
                    return Err(bad("has an address that is not https"));
                }
            }
        }
        Ok(list)
    }

    /// What has to be fetched for `base` to have these programs, in bytes.
    pub(super) fn missing_bytes(&self, base: &Path) -> u64 {
        self.parts().filter(|p| !p.dir(base).is_dir()).map(|p| p.file.size).sum()
    }

    fn parts(&self) -> impl Iterator<Item = Part<'_>> {
        [("yt-dlp", &self.yt_dlp), ("python", &self.python), ("deno", &self.deno)]
            .into_iter()
            .filter_map(|(name, program)| {
                let file = program
                    .files
                    .get("any")
                    .or_else(|| platform().and_then(|p| program.files.get(p)))?;
                Some(Part { name, file })
            })
    }

    /// Where the programs are, when all of them are in `base`.
    pub(super) fn installed(&self, base: &Path) -> Option<Paths> {
        let dir = |name: &str| self.parts().find(|p| p.name == name).map(|p| p.dir(base));
        let python = dir("python")?;
        let paths = Paths {
            python: if cfg!(windows) {
                python.join("python.exe")
            } else {
                python.join("bin").join("python3")
            },
            yt_dlp: dir("yt-dlp")?.join("yt-dlp"),
            deno_dir: dir("deno")?,
        };
        let deno = paths.deno_dir.join(if cfg!(windows) { "deno.exe" } else { "deno" });
        (paths.python.is_file() && paths.yt_dlp.is_file() && deno.is_file()).then_some(paths)
    }

    /// Fetches what is missing. `progress` gets the bytes so far, of
    /// [`Self::missing_bytes`]. A part's folder exists only when it is complete.
    pub(super) async fn install(
        &self,
        base: &Path,
        http: &reqwest::Client,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<Paths> {
        if self.parts().count() != 3 {
            return Err(Error::Validation(
                "MBL has no YouTube programs for this kind of computer".into(),
            ));
        }
        let mut before = 0;
        for part in self.parts() {
            if part.dir(base).is_dir() {
                continue;
            }
            part.fetch(base, http, &|bytes| progress(before + bytes)).await?;
            before += part.file.size;
        }
        self.installed(base).ok_or_else(|| {
            Error::External("The download does not have the programs MBL expects".into())
        })
    }

    /// Removes the parts of other versions.
    pub(super) async fn remove_others(&self, base: &Path) {
        let keep: Vec<PathBuf> = self.parts().map(|p| p.dir(base)).collect();
        let Ok(mut entries) = tokio::fs::read_dir(base).await else { return };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let ours = ["yt-dlp-", "python-", "deno-"].iter().any(|p| name.starts_with(p));
            if ours && !keep.contains(&path) {
                let removed = if path.is_dir() {
                    tokio::fs::remove_dir_all(&path).await
                } else {
                    tokio::fs::remove_file(&path).await
                };
                if let Err(error) = removed {
                    tracing::warn!(target: "mbl::youtube", %error, file = %path.display(), "could not remove an old YouTube program");
                }
            }
        }
    }
}

/// Where the installed programs are.
#[derive(Debug, Clone)]
pub(super) struct Paths {
    pub(super) python: PathBuf,
    pub(super) yt_dlp: PathBuf,
    pub(super) deno_dir: PathBuf,
}

struct Part<'a> {
    name: &'static str,
    file: &'a Download,
}

impl Part<'_> {
    /// Named by its checksum, so an update fetches only what changed.
    fn dir(&self, base: &Path) -> PathBuf {
        base.join(format!("{}-{}", self.name, &self.file.sha256[..12]))
    }

    async fn fetch(
        &self,
        base: &Path,
        http: &reqwest::Client,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<()> {
        let dir = self.dir(base);
        let archive = dir.with_extension("download");
        let unpacked = dir.with_extension("new");
        let done = async {
            installer::fetch(http, &self.file.url, &archive, Some(self.file.size), &|n, _| {
                progress(n)
            })
            .await?;
            let file = archive.clone();
            let (len, digest) = tokio::task::spawn_blocking(move || installer::sha256_file(&file))
                .await
                .map_err(Error::internal)??;
            if len != self.file.size || digest != self.file.sha256 {
                return Err(Error::External(format!(
                    "{} is not the expected file (size or checksum differs)",
                    self.name
                )));
            }
            let _ = tokio::fs::remove_dir_all(&unpacked).await;
            tokio::fs::create_dir_all(&unpacked).await.map_err(Error::internal)?;
            match self.name {
                "python" => untar(&archive, &unpacked).await?,
                "deno" => {
                    let (from, to) = (archive.clone(), unpacked.clone());
                    tokio::task::spawn_blocking(move || installer::unzip(&from, &to, &[]))
                        .await
                        .map_err(Error::internal)??;
                }
                _ => {
                    tokio::fs::copy(&archive, unpacked.join(self.name))
                        .await
                        .map_err(Error::internal)?;
                }
            }
            tokio::fs::rename(&unpacked, &dir).await.map_err(Error::internal)
        }
        .await;
        let _ = tokio::fs::remove_file(&archive).await;
        if done.is_err() {
            let _ = tokio::fs::remove_dir_all(&unpacked).await;
        }
        done
    }
}

/// Unpacks a `.tar.gz` without its outer folder and without [`NOT_NEEDED`].
async fn untar(archive: &Path, to: &Path) -> Result<()> {
    let mut command = tokio::process::Command::new(installer::tar_program());
    command.arg("-xzf").arg(archive).arg("-C").arg(to).arg("--strip-components=1");
    for part in NOT_NEEDED {
        command.arg(format!("--exclude={part}"));
    }
    super::process::no_window(&mut command);
    let out = command
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| Error::Unavailable(format!("Could not unpack Python: {e}")))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        tracing::warn!(target: "mbl::youtube", said = %said.chars().take(500).collect::<String>(), "tar failed");
        return Err(Error::External("Python could not be unpacked".into()));
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
impl Programs {
    /// A list whose files are on a test server: `(contents, address)` for yt-dlp, Python, Deno.
    pub(super) fn for_test(revision: u64, files: [(&[u8], String); 3]) -> Self {
        use sha2::Digest;
        let [yt_dlp, python, deno] = files.map(|(bytes, url)| Program {
            version: format!("1.{revision}"),
            files: BTreeMap::from([(
                "any".to_owned(),
                Download {
                    url,
                    size: bytes.len() as u64,
                    sha256: sha2::Sha256::digest(bytes)
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect(),
                },
            )]),
        });
        Self { format: FORMAT, revision, yt_dlp, python, deno }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_built_in_list_has_every_supported_platform() {
        let list = Programs::built_in().unwrap();
        for program in [&list.python, &list.deno] {
            for platform in
                ["aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"]
            {
                assert!(program.files.contains_key(platform), "{platform}");
            }
        }
        assert!(list.yt_dlp.files.contains_key("any"));
        assert!(!BUILT_IN.contains("http://"));
    }

    #[test]
    fn lists_for_another_mbl_or_without_checksums_are_refused() {
        let with = |from: &str, to: &str| {
            assert!(BUILT_IN.contains(from));
            Programs::parse(BUILT_IN.replace(from, to).as_bytes())
        };
        assert!(with("\"format\": 1", "\"format\": 2").is_err());
        assert!(with("64dc23fc", "../../xx").is_err());
        assert!(with("\"size\": 3080686", "\"size\": 0").is_err());
        assert!(Programs::parse(b"<html>").is_err());
    }
}
