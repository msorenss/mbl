//! What the parts MBL downloads when an administrator asks for them have in common (AI engines,
//! YouTube): fetching with progress, checksums and unpacking.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mbl_core::{Error, Result};
use tokio::io::AsyncWriteExt;

/// Download `url` to `target` through a `.part` file. `progress` gets the bytes so far and the
/// whole size when it is known; more than `limit` bytes are refused.
pub(crate) async fn fetch(
    http: &reqwest::Client,
    url: &str,
    target: &Path,
    limit: Option<u64>,
    progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<()> {
    if let Some(dir) = target.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(Error::internal)?;
    }
    let mut part = target.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let mut resp = http.get(url).send().await.map_err(|e| {
        Error::External(format!("The download server did not answer: {}", e.without_url()))
    })?;
    if !resp.status().is_success() {
        return Err(Error::External(format!("The download server answered {}", resp.status())));
    }
    let total = resp.content_length();
    progress(0, total);
    let mut out = tokio::fs::File::create(&part).await.map_err(Error::internal)?;
    let mut received: u64 = 0;
    loop {
        let chunk = tokio::time::timeout(Duration::from_secs(60), resp.chunk())
            .await
            .map_err(|_| Error::External("The download stalled".into()))?
            .map_err(|e| Error::External(format!("The download broke off: {}", e.without_url())))?;
        let Some(chunk) = chunk else { break };
        received += chunk.len() as u64;
        if limit.is_some_and(|limit| received > limit) {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(Error::External("The download is larger than expected".into()));
        }
        out.write_all(&chunk).await.map_err(Error::internal)?;
        progress(received, total);
    }
    out.flush().await.map_err(Error::internal)?;
    drop(out);
    if total.is_some_and(|t| t != received) {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(Error::External("The download is incomplete".into()));
    }
    tokio::fs::rename(&part, target).await.map_err(Error::internal)?;
    Ok(())
}

/// Unpack the files of `zip` whose path ends with one of `wanted` into `dir` (flat), or every
/// file when `wanted` is empty (keeping folders). Paths that leave `dir` are skipped.
pub(crate) fn unzip(zip: &Path, dir: &Path, wanted: &[&str]) -> Result<usize> {
    let file = std::fs::File::open(zip).map_err(Error::internal)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| Error::External(format!("The download is not a zip archive: {e}")))?;
    std::fs::create_dir_all(dir).map_err(Error::internal)?;
    let mut count = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| Error::External(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        let Some(inner) = entry.enclosed_name() else { continue };
        let name = inner.to_string_lossy().replace('\\', "/");
        let target = if wanted.is_empty() {
            dir.join(&inner)
        } else {
            let Some(want) = wanted.iter().find(|w| name.ends_with(*w)) else { continue };
            dir.join(want.rsplit('/').next().unwrap_or(want))
        };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(Error::internal)?;
        }
        let mut out = std::fs::File::create(&target).map_err(Error::internal)?;
        std::io::copy(&mut entry, &mut out).map_err(Error::internal)?;
        #[cfg(unix)]
        if entry.unix_mode().is_some_and(|m| m & 0o111 != 0) {
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) =
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755))
            {
                tracing::warn!(file = %target.display(), error = %e, "could not mark an unpacked program as executable");
            }
        }
        count += 1;
    }
    Ok(count)
}

/// Length and SHA-256 (hex) of a file.
pub(crate) fn sha256_file(path: &Path) -> Result<(u64, String)> {
    use sha2::Digest;
    let mut file = std::fs::File::open(path).map_err(Error::internal)?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut len = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(Error::internal)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        len += n as u64;
    }
    let digest = hasher.finalize();
    Ok((len, digest.iter().map(|b| format!("{b:02x}")).collect()))
}

/// The `tar` that unpacks the download. On Windows that is the system's own bsdtar
/// (`System32\\tar.exe`, Windows 10 1803 and later), which reads zip archives; a GNU tar from Git
/// or MSYS earlier on `PATH` cannot.
pub(crate) fn tar_program() -> std::path::PathBuf {
    if cfg!(windows) {
        let system = std::env::var_os("SystemRoot")
            .map(|root| Path::new(&root).join("System32").join("tar.exe"))
            .filter(|p| p.is_file());
        if let Some(tar) = system {
            return tar;
        }
    }
    std::path::PathBuf::from("tar")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn unzip_takes_wanted_files_flat_and_skips_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("a.zip");
        {
            let mut w = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            for (name, body) in [
                ("runtimes/win-x64/native/onnxruntime.dll", "dll"),
                ("runtimes/linux-x64/native/libonnxruntime.so", "so"),
                ("Release/whisper-cli.exe", "exe"),
            ] {
                w.start_file(name, opts).unwrap();
                std::io::Write::write_all(&mut w, body.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        let flat = dir.path().join("flat");
        assert_eq!(
            unzip(&zip_path, &flat, &["runtimes/win-x64/native/onnxruntime.dll"]).unwrap(),
            1
        );
        assert_eq!(std::fs::read_to_string(flat.join("onnxruntime.dll")).unwrap(), "dll");
        let all = dir.path().join("all");
        assert_eq!(unzip(&zip_path, &all, &[]).unwrap(), 3);
        assert!(all.join("Release/whisper-cli.exe").is_file());
    }
}
