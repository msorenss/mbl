//! Installing packages on disk: safe unpacking, staging, the `active` marker, rollback and
//! removal. Layout: `<root>/<id>/<version>/` and `<root>/<id>/active`.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use mbl_core::plugin_api::{PluginManifestV1, parse_version};

/// Largest package (`.zip`) accepted.
pub const MAX_PACKAGE_BYTES: usize = 40 * 1024 * 1024;
const MAX_ENTRIES: usize = 64;
const MAX_UNPACKED_BYTES: u64 = 40 * 1024 * 1024;
const MAX_RATIO: u64 = 100;

/// The version named in `<plugin dir>/active`, when it is a valid version with a folder.
pub fn active_version(plugin_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(plugin_dir.join("active")).ok()?;
    let version = text.trim().to_string();
    (valid_version_name(&version) && plugin_dir.join(&version).is_dir()).then_some(version)
}

/// Installed version folders of one plugin, newest first.
pub fn versions(plugin_dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(plugin_dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .filter(|name| valid_version_name(name))
                .collect()
        })
        .unwrap_or_default();
    found.sort_by_key(|v| std::cmp::Reverse(parse_version(v)));
    found
}

/// A version string that is also a safe folder name.
fn valid_version_name(version: &str) -> bool {
    parse_version(version).is_some()
        && version.len() <= 64
        && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

/// Unpack a package into `<root>/<id>/<version>/` without activating it, replacing an
/// earlier unpacked copy of the same version unless it is the active one. Returns the
/// manifest. The caller test-loads the folder before calling [`activate`].
pub fn stage(root: &Path, package: &[u8]) -> Result<(PluginManifestV1, PathBuf), String> {
    if package.len() > MAX_PACKAGE_BYTES {
        return Err("the package is larger than 40 MiB".into());
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(package))
        .map_err(|e| format!("the package is not a valid zip: {e}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(format!("the package has more than {MAX_ENTRIES} files"));
    }
    // Check every entry before writing anything.
    let mut total = 0u64;
    let mut names = Vec::new();
    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|e| e.to_string())?;
        let raw_name =
            file.name().map_err(|_| "a file name is not valid UTF-8".to_string())?.to_string();
        if file.is_dir() {
            continue;
        }
        if file.is_symlink() || !file.is_file() {
            return Err(format!("{raw_name} is not a plain file"));
        }
        if file.encrypted() {
            return Err(format!("{raw_name} is encrypted"));
        }
        let name = safe_name(&raw_name)?;
        total = total.saturating_add(file.size());
        if total > MAX_UNPACKED_BYTES {
            return Err("the package unpacks to more than 40 MiB".into());
        }
        if file.size() > 4096 && file.size() / file.compressed_size().max(1) > MAX_RATIO {
            return Err(format!("{raw_name} is compressed suspiciously well"));
        }
        names.push((i, name));
    }
    let manifest_index = names
        .iter()
        .find(|(_, name)| name == Path::new("mbl-plugin.toml"))
        .map(|(i, _)| *i)
        .ok_or("the package has no mbl-plugin.toml at its root")?;
    let manifest_text = read_entry(&mut archive, manifest_index, 64 * 1024)?;
    let manifest_text =
        String::from_utf8(manifest_text).map_err(|_| "mbl-plugin.toml is not UTF-8".to_string())?;
    let manifest = PluginManifestV1::from_toml(&manifest_text).map_err(|e| e.to_string())?;
    if !valid_version_name(&manifest.version) {
        return Err("the version cannot be used as a folder name".into());
    }

    let plugin_dir = root.join(&manifest.id);
    let target = plugin_dir.join(&manifest.version);
    if active_version(&plugin_dir).as_deref() == Some(manifest.version.as_str()) {
        return Err(format!("version {} is already installed and active", manifest.version));
    }
    let partial = plugin_dir.join(format!("{}.partial", manifest.version));
    remove_dir_if_present(&partial)?;
    std::fs::create_dir_all(&partial).map_err(|e| e.to_string())?;
    let mut unpack = || -> Result<(), String> {
        for (i, name) in &names {
            let bytes = read_entry(&mut archive, *i, MAX_UNPACKED_BYTES)?;
            let path = partial.join(name);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .and_then(|mut f| std::io::Write::write_all(&mut f, &bytes))
                .map_err(|e| format!("{}: {e}", name.display()))?;
        }
        Ok(())
    };
    if let Err(why) = unpack() {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(why);
    }
    remove_dir_if_present(&target)?;
    std::fs::rename(&partial, &target).map_err(|e| e.to_string())?;
    Ok((manifest, target))
}

/// Make `version` the active one (atomic replace of `active`) and keep only it and the
/// previously active version.
pub fn activate(root: &Path, id: &str, version: &str) -> Result<(), String> {
    let plugin_dir = root.join(id);
    if !valid_version_name(version) || !plugin_dir.join(version).is_dir() {
        return Err(format!("version {version} is not installed"));
    }
    let previous = active_version(&plugin_dir);
    let temp = plugin_dir.join("active.tmp");
    std::fs::write(&temp, format!("{version}\n")).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, plugin_dir.join("active")).map_err(|e| e.to_string())?;
    // Keep the new active version, the one it replaced (for rollback) and newer staged ones.
    let active = parse_version(version);
    for old in versions(&plugin_dir) {
        let newer = parse_version(&old) > active;
        if old != version && Some(&old) != previous.as_ref() && !newer {
            let _ = std::fs::remove_dir_all(plugin_dir.join(old));
        }
    }
    Ok(())
}

/// The newest installed version older than the active one: the rollback target. Newer staged
/// versions (waiting for approval) are never rollback targets.
pub fn previous_version(root: &Path, id: &str) -> Option<String> {
    let plugin_dir = root.join(id);
    let active = parse_version(&active_version(&plugin_dir)?)?;
    versions(&plugin_dir).into_iter().find(|v| parse_version(v).is_some_and(|p| p < active))
}

/// Remove a plugin's folder completely.
pub fn remove(root: &Path, id: &str) -> Result<(), String> {
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return Err("invalid plugin id".into());
    }
    remove_dir_if_present(&root.join(id))
}

fn remove_dir_if_present(dir: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

fn safe_name(raw: &str) -> Result<PathBuf, String> {
    let refuse = || Err(format!("{raw} has an unsafe path"));
    if raw.is_empty() || raw.len() > 200 || raw.contains('\\') || raw.contains(':') {
        return refuse();
    }
    let path = Path::new(raw);
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(p) => clean.push(p),
            _ => return refuse(),
        }
    }
    if clean.as_os_str().is_empty() || clean.components().count() > 4 {
        return refuse();
    }
    Ok(clean)
}

fn read_entry<R: std::io::Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    index: usize,
    max: u64,
) -> Result<Vec<u8>, String> {
    let file = archive.by_index(index).map_err(|e| e.to_string())?;
    let name = file.name().map(|n| n.to_string()).unwrap_or_default();
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).map_err(|e| format!("{name}: {e}"))?;
    if bytes.len() as u64 > max {
        return Err(format!("{name} is too large"));
    }
    Ok(bytes)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    pub(crate) fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, bytes) in files {
                zip.start_file(*name, options).unwrap();
                zip.write_all(bytes).unwrap();
            }
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    pub(crate) fn manifest(version: &str) -> String {
        format!(
            "id = \"se.example.pkg\"\nname = \"Pkg\"\nversion = \"{version}\"\nabi = 1\nkind = \"wasm\"\nentry = \"p.wasm\"\ncapabilities = [\"task\"]\n"
        )
    }

    #[test]
    fn stage_activate_and_roll_back() {
        let root = tempfile::tempdir().unwrap();
        let v1 = zip_of(&[("mbl-plugin.toml", manifest("1.0.0").as_bytes()), ("p.wasm", b"x")]);
        let (m, dir) = stage(root.path(), &v1).unwrap();
        assert_eq!(m.version, "1.0.0");
        assert!(dir.join("p.wasm").is_file());
        let plugin = root.path().join("se.example.pkg");
        assert_eq!(active_version(&plugin), None, "staging does not activate");
        activate(root.path(), "se.example.pkg", "1.0.0").unwrap();
        assert_eq!(active_version(&plugin).as_deref(), Some("1.0.0"));
        // Re-staging the active version is refused.
        assert!(stage(root.path(), &v1).unwrap_err().contains("already installed"));

        for v in ["1.1.0", "1.2.0"] {
            let pkg = zip_of(&[("mbl-plugin.toml", manifest(v).as_bytes()), ("p.wasm", b"y")]);
            stage(root.path(), &pkg).unwrap();
            activate(root.path(), "se.example.pkg", v).unwrap();
        }
        // Only the active and the previous version are kept.
        assert_eq!(versions(&plugin), vec!["1.2.0".to_string(), "1.1.0".to_string()]);
        assert_eq!(previous_version(root.path(), "se.example.pkg").as_deref(), Some("1.1.0"));
        activate(root.path(), "se.example.pkg", "1.1.0").unwrap();
        assert_eq!(active_version(&plugin).as_deref(), Some("1.1.0"));
        assert!(activate(root.path(), "se.example.pkg", "9.9.9").is_err());
        remove(root.path(), "se.example.pkg").unwrap();
        assert!(!plugin.exists());
    }

    #[test]
    fn unsafe_packages_are_refused_without_writing() {
        let root = tempfile::tempdir().unwrap();
        let m = manifest("1.0.0");
        for (files, why) in [
            (vec![("p.wasm", &b"x"[..])], "no mbl-plugin.toml"),
            (vec![("mbl-plugin.toml", m.as_bytes()), ("../evil", b"x")], "unsafe path"),
            (vec![("mbl-plugin.toml", m.as_bytes()), ("/abs", b"x")], "unsafe path"),
            (vec![("mbl-plugin.toml", m.as_bytes()), ("c:\\x", b"x")], "unsafe path"),
            (vec![("mbl-plugin.toml", b"id = 1")], "invalid plugin manifest"),
        ] {
            let err = stage(root.path(), &zip_of(&files)).unwrap_err();
            assert!(err.contains(why), "{err} should mention {why}");
        }
        let bomb = vec![0u8; 2 * 1024 * 1024];
        let err =
            stage(root.path(), &zip_of(&[("mbl-plugin.toml", m.as_bytes()), ("p.wasm", &bomb)]))
                .unwrap_err();
        assert!(err.contains("suspiciously"), "{err}");
        let many: Vec<(String, Vec<u8>)> = (0..65).map(|i| (format!("f{i}"), vec![1u8])).collect();
        let refs: Vec<(&str, &[u8])> =
            many.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        assert!(stage(root.path(), &zip_of(&refs)).unwrap_err().contains("more than 64"));
        assert!(stage(root.path(), b"not a zip").unwrap_err().contains("not a valid zip"));
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0, "nothing written");
    }
}
