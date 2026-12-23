//! Plugin repositories: a `manifest.json` index listing versions with a SHA-256 checksum and,
//! when the repository has a public key, a minisign signature per package.

use serde::{Deserialize, Serialize};

use crate::PluginHttp;

/// Largest repository index accepted.
pub const MAX_INDEX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryIndex {
    pub name: String,
    /// Minisign public key (base64, the second line of a `.pub` file). When set, every version
    /// must carry a valid signature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key: Option<String>,
    pub plugins: Vec<RepositoryPlugin>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryPlugin {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub versions: Vec<RepositoryVersion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryVersion {
    pub version: String,
    pub abi: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_mbl: Option<String>,
    /// `https` address of the `.zip`.
    pub url: String,
    /// Hex SHA-256 of the `.zip`.
    pub sha256: String,
    /// The full text of the minisign `.minisig` file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog: Option<String>,
}

impl RepositoryIndex {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_INDEX_BYTES {
            return Err("the repository index is larger than 1 MiB".into());
        }
        let index: Self = serde_json::from_slice(bytes)
            .map_err(|e| format!("the repository index is not valid: {e}"))?;
        if let Some(key) = &index.public_key {
            minisign_verify::PublicKey::from_base64(key.trim())
                .map_err(|_| "the repository's public key is not a minisign key".to_string())?;
        }
        Ok(index)
    }

    /// The newest version of `id` this MBL can run.
    pub fn latest(&self, id: &str, mbl_version: &str) -> Option<&RepositoryVersion> {
        self.plugins
            .iter()
            .find(|p| p.id == id)?
            .versions
            .iter()
            .filter(|v| v.abi == mbl_core::plugin_api::PLUGIN_ABI)
            .filter(|v| mbl_core::plugin_api::parse_version(&v.version).is_some())
            .filter(|v| match v.min_mbl.as_deref().map(mbl_core::plugin_api::parse_version) {
                Some(Some(min)) => mbl_core::plugin_api::parse_version(mbl_version) >= Some(min),
                Some(None) => false,
                None => true,
            })
            .max_by_key(|v| mbl_core::plugin_api::parse_version(&v.version))
    }

    pub fn find(&self, id: &str, version: &str) -> Option<&RepositoryVersion> {
        self.plugins.iter().find(|p| p.id == id)?.versions.iter().find(|v| v.version == version)
    }
}

/// Check a downloaded package against the index entry: checksum always, signature when the
/// repository has a key.
pub fn verify(
    index: &RepositoryIndex,
    entry: &RepositoryVersion,
    package: &[u8],
) -> Result<(), String> {
    let sum = crate::hex(&<sha2::Sha256 as sha2::Digest>::digest(package));
    if !sum.eq_ignore_ascii_case(entry.sha256.trim()) {
        return Err("the package does not match its SHA-256 checksum".into());
    }
    if let Some(key) = &index.public_key {
        let text = entry.signature.as_deref().ok_or("the package is not signed")?;
        verify_signature(key, package, text)?;
    }
    Ok(())
}

/// Check `bytes` against a minisign signature (the text of its `.minisig` file).
pub fn verify_signature(key: &str, bytes: &[u8], signature: &str) -> Result<(), String> {
    let key = minisign_verify::PublicKey::from_base64(key.trim())
        .map_err(|_| "the repository's public key is not a minisign key".to_string())?;
    let signature = minisign_verify::Signature::decode(signature)
        .map_err(|_| "the package signature cannot be read".to_string())?;
    key.verify(bytes, &signature, false)
        .map_err(|_| "the package signature is not valid for this repository".to_string())
}

/// Fetch and parse a repository index.
pub async fn fetch_index(http: &dyn PluginHttp, url: &str) -> Result<RepositoryIndex, String> {
    https_only(url)?;
    let bytes = http.download(url, MAX_INDEX_BYTES).await?;
    RepositoryIndex::parse(&bytes)
}

/// Download and verify one package version.
pub async fn download(
    http: &dyn PluginHttp,
    index: &RepositoryIndex,
    entry: &RepositoryVersion,
) -> Result<Vec<u8>, String> {
    https_only(&entry.url)?;
    let bytes = http.download(&entry.url, crate::install::MAX_PACKAGE_BYTES).await?;
    verify(index, entry, &bytes)?;
    Ok(bytes)
}

fn https_only(url: &str) -> Result<(), String> {
    match reqwest::Url::parse(url) {
        Ok(u) if u.scheme() == "https" && u.host_str().is_some() => Ok(()),
        _ => Err(format!("{url} is not an https URL")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(public_key: Option<&str>) -> RepositoryIndex {
        RepositoryIndex {
            name: "test".into(),
            public_key: public_key.map(str::to_string),
            plugins: vec![RepositoryPlugin {
                id: "se.example.pkg".into(),
                name: "Pkg".into(),
                description: None,
                versions: vec![
                    version("1.0.0", None),
                    version("1.2.0", None),
                    version("2.0.0", Some("99.0.0")),
                ],
            }],
        }
    }

    fn version(v: &str, min: Option<&str>) -> RepositoryVersion {
        RepositoryVersion {
            version: v.into(),
            abi: 1,
            min_mbl: min.map(str::to_string),
            url: format!("https://example.com/{v}.zip"),
            sha256: String::new(),
            signature: None,
            changelog: None,
        }
    }

    #[test]
    fn latest_skips_versions_this_mbl_cannot_run() {
        let idx = index(None);
        assert_eq!(idx.latest("se.example.pkg", "1.5.0").unwrap().version, "1.2.0");
        assert_eq!(idx.latest("se.example.pkg", "99.0.0").unwrap().version, "2.0.0");
        assert!(idx.latest("se.example.none", "1.5.0").is_none());
    }

    #[test]
    fn checksums_are_required() {
        let idx = index(None);
        let mut entry = version("1.0.0", None);
        entry.sha256 = crate::hex(&<sha2::Sha256 as sha2::Digest>::digest(b"package"));
        assert!(verify(&idx, &entry, b"package").is_ok());
        assert!(verify(&idx, &entry, b"tampered").unwrap_err().contains("SHA-256"));
    }

    /// A throwaway minisign key pair made for these tests, and a signature over `b"package"`.
    const TEST_KEY: &str = "RWTmpY9aJ5iRo1LL94LjjHR8+h+7MaJeMKV5Q5DJWzd5UyA+Vm5PDmG5";
    const OTHER_KEY: &str = "RWTmpY9aJ5iRo04pcyUYuCq1lAjyG/YEVQepJ4rGqKES54S/X99Y/AwR";
    const SIGNATURE: &str = "untrusted comment: signature from MBL test key\nRUTmpY9aJ5iRo0UaFsu2+N0Wt6WvJUUjhaczq2hVmnoxqvUwWK2cjgoZv1YJ/rCTDW2FKzU3ZRrx2OybkB+VIyW1U15kVoMEWwE=\ntrusted comment: timestamp:1796000000\tfile:pkg.zip\nJ2dD2JZ8yW/CUw70/31jKiRSAmh2x5GF8rVACs7N4EacQTT7qvmayKo1yuqmUBLwb6XkBgaN6fV38nD5RgaxBQ==\n";

    #[test]
    fn a_keyed_repository_requires_a_valid_signature() {
        let mut entry = version("1.0.0", None);
        entry.sha256 = crate::hex(&<sha2::Sha256 as sha2::Digest>::digest(b"package"));
        let idx = index(Some(TEST_KEY));
        assert!(verify(&idx, &entry, b"package").unwrap_err().contains("not signed"));
        entry.signature = Some("garbage".into());
        assert!(verify(&idx, &entry, b"package").unwrap_err().contains("cannot be read"));
        entry.signature = Some(SIGNATURE.into());
        verify(&idx, &entry, b"package").unwrap();
        // The same signature under another key is refused.
        assert!(
            verify(&index(Some(OTHER_KEY)), &entry, b"package").unwrap_err().contains("not valid")
        );
        // Other content with a matching checksum entry but the old signature is refused.
        entry.sha256 = crate::hex(&<sha2::Sha256 as sha2::Digest>::digest(b"tampered"));
        assert!(verify(&idx, &entry, b"tampered").unwrap_err().contains("not valid"));
        assert!(
            RepositoryIndex::parse(br#"{"name":"x","publicKey":"nope","plugins":[]}"#)
                .unwrap_err()
                .contains("minisign key")
        );
    }

    /// A folder made by `plugins/build-repository.py`:
    /// `MBL_PLUGIN_REPO=<folder> cargo nextest run … --run-ignored only a_built_repository`
    #[test]
    #[ignore = "needs a built and signed plugin repository"]
    fn a_built_repository_is_signed_with_mbls_key() {
        let folder = std::path::PathBuf::from(std::env::var("MBL_PLUGIN_REPO").unwrap());
        let idx =
            RepositoryIndex::parse(&std::fs::read(folder.join("manifest.json")).unwrap()).unwrap();
        let own = include_str!("../../../plugins/signing.pub").lines().last().unwrap();
        assert_eq!(idx.public_key.as_deref(), Some(own));
        for entry in idx.plugins.iter().flat_map(|p| &p.versions) {
            let name = entry.url.rsplit('/').next().unwrap();
            let mut package = std::fs::read(folder.join(name)).unwrap();
            verify(&idx, entry, &package).unwrap();
            package.push(0);
            assert!(verify(&idx, entry, &package).is_err());
        }
    }
}
