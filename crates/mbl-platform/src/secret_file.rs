//! Files that hold keys.

use std::io::Result;
use std::path::Path;

/// Writes a file that only this account (and the computer's administrators) can read. It replaces
/// an earlier one as a whole. Written by root, it belongs to the owner of its folder, so that a
/// service running as another account can still read it.
pub fn write(path: &Path, contents: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    // A leftover may be open to others.
    let _ = std::fs::remove_file(&tmp);
    create(&tmp)?;
    let written = std::fs::write(&tmp, contents).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(unix)]
fn create(path: &Path) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, chown};
    let file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let folder = std::fs::metadata(folder)?;
    if file.metadata()?.uid() == 0 && folder.uid() != 0 {
        chown(path, Some(folder.uid()), Some(folder.gid()))?;
    }
    Ok(())
}

#[cfg(windows)]
fn create(path: &Path) -> Result<()> {
    std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    crate::limited::only_this_account(path)
}

#[cfg(not(any(unix, windows)))]
fn create(path: &Path) -> Result<()> {
    std::fs::OpenOptions::new().write(true).create_new(true).open(path).map(drop)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    #[test]
    fn replaces_the_file_and_shuts_others_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("node.json");
        std::fs::write(&path, "old").unwrap();
        super::write(&path, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        #[cfg(windows)]
        {
            let list = std::process::Command::new("icacls").arg(&path).output().unwrap();
            let list = String::from_utf8_lossy(&list.stdout).into_owned();
            assert_eq!(list.matches(":(F)").count(), 3, "{list}");
            assert!(!list.contains("(I)"), "{list}");
        }
    }
}
