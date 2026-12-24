//! The programs YouTube needs (Python, yt-dlp and Deno): which versions, where they come from,
//! and putting them in MBL's data folder.
//!
//! The list is `plugins/ytdlp-extractor/programs.json`, compiled into MBL. The same file is
//! published, signed, with MBL's plugins, so a newer yt-dlp does not have to wait for a new MBL.

use std::path::{Path, PathBuf};

use mbl_core::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::addons::local_programs::{self, PYTHON_LEAVE_OUT, Program, Unpack, install_part};

const BUILT_IN: &str = include_str!("../../../../../plugins/ytdlp-extractor/programs.json");
/// The list's own format; a newer one is for a newer MBL.
const FORMAT: u32 = 1;
pub(super) const MAX_LIST_BYTES: usize = 64 * 1024;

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
            if let Some(why) = program.problem() {
                return Err(bad(why));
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
            .filter_map(|(name, program)| Some(Part { name, file: program.file()? }))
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
            let unpack = match part.name {
                "python" => Unpack::Tar(PYTHON_LEAVE_OUT),
                "deno" => Unpack::Zip,
                name => Unpack::Copy(name),
            };
            let files = [(part.name, part.file)];
            install_part(&part.dir(base), &files, unpack, http, &|n| progress(before + n)).await?;
            before += part.file.size;
        }
        self.installed(base).ok_or_else(|| {
            Error::External("The download does not have the programs MBL expects".into())
        })
    }

    /// Removes the parts of other versions.
    pub(super) async fn remove_others(&self, base: &Path) {
        let keep: Vec<PathBuf> = self.parts().map(|p| p.dir(base)).collect();
        local_programs::remove_others(base, &["yt-dlp-", "python-", "deno-"], &keep).await;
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
    file: &'a local_programs::Download,
}

impl Part<'_> {
    /// Named by its checksum, so an update fetches only what changed.
    fn dir(&self, base: &Path) -> PathBuf {
        base.join(format!("{}-{}", self.name, &self.file.sha256[..12]))
    }
}

#[cfg(all(test, target_os = "linux"))]
impl Programs {
    /// A list whose files are on a test server: `(contents, address)` for yt-dlp, Python, Deno.
    pub(super) fn for_test(revision: u64, files: [(&[u8], String); 3]) -> Self {
        use std::collections::BTreeMap;

        use sha2::Digest;

        use crate::addons::local_programs::Download;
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
