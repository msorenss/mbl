//! What SearXNG needs (Python, SearXNG and its Python packages): which versions, where they
//! come from, and putting them in MBL's data folder.
//!
//! The list is `plugins/searxng/programs.json`, compiled into MBL. The same file is published,
//! signed, with MBL's plugins: search engines change, and SearXNG with them, more often than MBL.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mbl_core::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::addons::local_programs::{
    self, Download, PYTHON_LEAVE_OUT, Program, Unpack, install_part,
};

const BUILT_IN: &str = include_str!("../../../../../plugins/searxng/programs.json");
/// The list's own format; a newer one is for a newer MBL.
const FORMAT: u32 = 1;
pub(super) const MAX_LIST_BYTES: usize = 256 * 1024;
/// Parts of SearXNG's archive that are not the program. One has a link Windows cannot make.
const SEARXNG_LEAVE_OUT: &[&str] =
    &["*/client", "*/container", "*/docs", "*/searxng_extra", "*/tests", "*/utils"];
const PREFIXES: &[&str] = &["python-", "searxng-", "packages-"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Programs {
    format: u32,
    /// Counts up with every change; a list with a lower one is never taken over a newer.
    pub(super) revision: u64,
    pub(super) searxng: Program,
    pub(super) python: Program,
    /// SearXNG's Python packages, as wheels.
    packages: BTreeMap<String, Program>,
}

/// Where the installed programs are.
#[derive(Debug, Clone)]
pub(super) struct Paths {
    pub(super) python: PathBuf,
    pub(super) searxng: PathBuf,
    pub(super) packages: PathBuf,
}

struct Part<'a> {
    dir: PathBuf,
    files: Vec<(&'a str, &'a Download)>,
    unpack: Unpack,
}

impl Part<'_> {
    fn size(&self) -> u64 {
        self.files.iter().map(|(_, file)| file.size).sum()
    }
}

impl Programs {
    pub(super) fn built_in() -> Result<Self> {
        Self::parse(BUILT_IN.as_bytes())
    }

    /// A list that can be used by this MBL.
    pub(super) fn parse(bytes: &[u8]) -> Result<Self> {
        let bad = |why: &str| Error::External(format!("The list of SearXNG's programs {why}"));
        let list: Self = serde_json::from_slice(bytes).map_err(|_| bad("cannot be read"))?;
        if list.format != FORMAT {
            return Err(bad("is made for another version of MBL"));
        }
        for program in [&list.searxng, &list.python].into_iter().chain(list.packages.values()) {
            if let Some(why) = program.problem() {
                return Err(bad(why));
            }
        }
        Ok(list)
    }

    /// The folders, named by their checksums so an update fetches only what changed; `None`
    /// when something has no file for this computer.
    fn parts(&self, base: &Path) -> Option<[Part<'_>; 3]> {
        use sha2::Digest;
        let dir = |name: &str, sha256: &str| base.join(format!("{name}-{}", &sha256[..12]));
        let (python, searxng) = (self.python.file()?, self.searxng.file()?);
        let packages: Vec<_> = self
            .packages
            .iter()
            .map(|(name, program)| Some((name.as_str(), program.file()?)))
            .collect::<Option<_>>()?;
        let mut all = sha2::Sha256::new();
        for (_, file) in &packages {
            all.update(file.sha256.as_bytes());
        }
        let all: String = all.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Some([
            Part {
                dir: dir("python", &python.sha256),
                files: vec![("Python", python)],
                unpack: Unpack::Tar(PYTHON_LEAVE_OUT),
            },
            Part {
                dir: dir("searxng", &searxng.sha256),
                files: vec![("SearXNG", searxng)],
                unpack: Unpack::Tar(SEARXNG_LEAVE_OUT),
            },
            Part { dir: dir("packages", &all), files: packages, unpack: Unpack::Zip },
        ])
    }

    /// What has to be fetched for `base` to have these programs, in bytes.
    pub(super) fn missing_bytes(&self, base: &Path) -> u64 {
        let parts = self.parts(base).into_iter().flatten();
        parts.filter(|p| !p.dir.is_dir()).map(|p| p.size()).sum()
    }

    /// Where the programs are, when all of them are in `base`.
    pub(super) fn installed(&self, base: &Path) -> Option<Paths> {
        let [python, searxng, packages] = self.parts(base)?.map(|p| p.dir);
        let python = if cfg!(windows) {
            python.join("python.exe")
        } else {
            python.join("bin").join("python3")
        };
        let whole = python.is_file()
            && searxng.join("searx").join("webapp.py").is_file()
            && packages.is_dir();
        whole.then_some(Paths { python, searxng, packages })
    }

    /// Fetches what is missing. `progress` gets the bytes so far, of
    /// [`Self::missing_bytes`]. A part's folder exists only when it is complete.
    pub(super) async fn install(
        &self,
        base: &Path,
        http: &reqwest::Client,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<Paths> {
        let parts = self.parts(base).ok_or_else(|| {
            Error::Validation("MBL has no SearXNG for this kind of computer".into())
        })?;
        let mut before = 0;
        for part in parts.iter().filter(|p| !p.dir.is_dir()) {
            install_part(&part.dir, &part.files, part.unpack, http, &|n| progress(before + n))
                .await?;
            before += part.size();
        }
        self.installed(base).ok_or_else(|| {
            Error::External("The download does not have the programs MBL expects".into())
        })
    }

    /// Removes the parts of other versions.
    pub(super) async fn remove_others(&self, base: &Path) {
        let Some(parts) = self.parts(base) else { return };
        local_programs::remove_others(base, PREFIXES, &parts.map(|p| p.dir)).await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_built_in_list_has_every_supported_platform() {
        let list = Programs::built_in().unwrap();
        for (name, program) in [("python", &list.python)]
            .into_iter()
            .chain(list.packages.iter().map(|(n, p)| (n.as_str(), p)))
        {
            for platform in
                ["aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"]
            {
                let there =
                    program.files.contains_key("any") || program.files.contains_key(platform);
                assert!(there, "{name} for {platform}");
            }
        }
        assert!(list.searxng.files.contains_key("any"));
        assert!(!BUILT_IN.contains("http://"));
        assert!(BUILT_IN.len() < MAX_LIST_BYTES);
    }

    #[test]
    fn lists_for_another_mbl_or_without_checksums_are_refused() {
        assert!(
            Programs::parse(BUILT_IN.replace("\"format\": 1", "\"format\": 2").as_bytes()).is_err()
        );
        let sha = Programs::built_in().unwrap().packages["flask"].files["any"].sha256.clone();
        assert!(Programs::parse(BUILT_IN.replace(&sha, "../../x").as_bytes()).is_err());
        assert!(Programs::parse(b"<html>").is_err());
    }

    #[test]
    fn a_changed_package_gets_a_folder_of_its_own_and_the_rest_stay() {
        let list = Programs::built_in().unwrap();
        let mut newer = list.clone();
        let file = newer.packages.get_mut("flask").unwrap().files.get_mut("any").unwrap();
        file.sha256 = "a".repeat(64);
        let dirs = |l: &Programs| l.parts(Path::new("x")).map(|parts| parts.map(|p| p.dir));
        if let (Some(old), Some(new)) = (dirs(&list), dirs(&newer)) {
            assert_eq!(old[..2], new[..2]);
            assert_ne!(old[2], new[2]);
        }
    }
}
