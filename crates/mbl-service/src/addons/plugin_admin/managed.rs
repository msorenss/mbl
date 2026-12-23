//! The plugin whose service MBL runs itself: YouTube without a container ([`crate::youtube`]).
//! It is the same plugin as the container's, so its settings and approval are shared.

use mbl_core::plugin_api::PluginManifestV1;
use mbl_core::{Error, Result};
use mbl_plugins::ExternalConfig;

use super::setup::YTDLP_MANIFEST;
use super::{Approval, DEFAULT_REPOSITORY, PluginAdminService};

pub(super) fn manifest() -> Result<PluginManifestV1> {
    PluginManifestV1::from_toml(YTDLP_MANIFEST)
}

pub(super) fn refused() -> Error {
    Error::Validation(
        "MBL runs the YouTube plugin itself. Turn it off under YouTube on this page first.".into(),
    )
}

impl PluginAdminService {
    /// Uses the service MBL started at `base_url`, in place of the administrator's container if
    /// there is one. Its address and token are new at every start, so they are not saved.
    pub(crate) async fn use_managed(&self, base_url: &str, token: &str) -> Result<()> {
        let _guard = self.changes.lock().await;
        let manifest = manifest()?;
        let (enabled, mut stored) = self.stored(&manifest.id).await?.unwrap_or_default();
        let approval = Approval::of(&manifest);
        if !enabled || !stored.managed || stored.approved.as_ref() != Some(&approval) {
            stored.managed = true;
            stored.approved = Some(approval);
            self.save(&manifest.id, &manifest.name, true, &stored).await?;
        }
        let config = ExternalConfig { base_url: base_url.to_owned(), token: token.to_owned() };
        self.host.add_external(manifest, config).await.map_err(Error::Validation)
    }

    /// MBL's own service stopped: nothing is asked of it until [`Self::use_managed`].
    pub(crate) async fn managed_stopped(&self) -> Result<()> {
        self.host.unload(&manifest()?.id).await;
        Ok(())
    }

    /// MBL no longer runs the service. The administrator's container is used again when there
    /// is one; else the plugin is off and keeps its settings.
    pub(crate) async fn end_managed(&self) -> Result<()> {
        let _guard = self.changes.lock().await;
        let manifest = manifest()?;
        self.host.unload(&manifest.id).await;
        let Some((_, mut stored)) = self.stored(&manifest.id).await? else { return Ok(()) };
        if !stored.managed {
            return Ok(());
        }
        stored.managed = false;
        let external = stored.external.clone();
        self.save(&manifest.id, &manifest.name, external.is_some(), &stored).await?;
        if let Some(external) = external {
            self.register_external(&external).await.map_err(Error::Validation)?;
        }
        Ok(())
    }

    /// Whether the administrator has a container for this plugin.
    pub(crate) async fn has_container(&self) -> Result<bool> {
        let stored = self.stored(&manifest()?.id).await?;
        Ok(stored.is_some_and(|(_, s)| s.external.is_some()))
    }

    /// The last failure the plugin told since it started, when its latest calls failed.
    pub(crate) async fn managed_failure(&self) -> Option<String> {
        let id = manifest().ok()?.id;
        let status = self.host.status().await.into_iter().find(|s| s.manifest.id == id)?;
        (status.health.consecutive_failures > 0).then_some(status.health.last_error).flatten()
    }

    /// A file next to MBL's plugin repository, when it carries a signature by MBL's own key.
    pub(crate) async fn signed_file(&self, name: &str, max: usize) -> Result<Vec<u8>> {
        let key = self.own_key.as_deref().ok_or_else(|| {
            Error::Unavailable("This MBL has no key to check updates with".into())
        })?;
        let url = format!("{}{name}", DEFAULT_REPOSITORY.trim_end_matches("manifest.json"));
        let signature_url = format!("{url}.minisig");
        let (bytes, signature) = tokio::try_join!(
            self.http.download(&url, max),
            self.http.download(&signature_url, 4096)
        )
        .map_err(Error::External)?;
        let signature = String::from_utf8_lossy(&signature);
        mbl_plugins::repository::verify_signature(key, &bytes, &signature)
            .map_err(Error::External)?;
        Ok(bytes)
    }

    /// For tests: nothing is fetched from MBL's published repository.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn without_key(mut self) -> Self {
        self.own_key = None;
        self
    }
}
