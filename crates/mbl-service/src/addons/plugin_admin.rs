//! Installing and managing ABI 1 plugins (admin): repositories, packages, approval of
//! capabilities and hosts, settings with write-only secrets, external plugins.
//!
//! Per plugin id one `plugin_configs` row holds `enabled` and a JSON object:
//! `{"approved": {version, capabilities, hosts}, "values": {...}, "external": {...},
//! "autoUpdate": bool}`.

mod managed;
mod setup;
pub use setup::{ConnectExternalPlugin, ExternalPluginCheck};

use mbl_db::repo::{plugin_configs, plugin_storage};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mbl_core::plugin_api::{
    Capability, NotifyInput, PluginErrorCode, PluginKind, PluginManifestV1, TaskInput,
};
use mbl_core::{Actor, Error, Result};
use mbl_db::Db;

use mbl_db::repo::settings::SettingsRepo;
use mbl_plugins::repository::{self, RepositoryIndex};
use mbl_plugins::{CallError, ExternalConfig, PluginHealth, PluginHost, install};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::{Mutex, RwLock};
use utoipa::ToSchema;

const REPOSITORIES: &str = "plugin_repositories";
/// MBL's own repository (the plugins in the project's `plugins/` folder, built and published
/// with the GitHub Pages site). Listed until an administrator changes the repository list.
pub const DEFAULT_REPOSITORY: &str = "https://msorenss.github.io/mbl/plugins/manifest.json";
/// MBL's own signing key (a minisign `.pub` file). While the file holds no key, the repository
/// is unsigned; once it does, [`DEFAULT_REPOSITORY`] must be signed with exactly that key.
const SIGNING_KEY_FILE: &str = include_str!("../../../../plugins/signing.pub");
const CATALOG_TTL: Duration = Duration::from_secs(600);
/// Shown instead of a stored secret.
pub const SECRET_PLACEHOLDER: &str = "<set>";

/// A plugin of MBL's own that takes over something built in, so that part can be fixed
/// between releases. When MBL's repository is signed and has a version newer than what is
/// built in, the daily check installs it without asking, but only with what is listed here.
struct Takeover {
    id: &'static str,
    built_in: &'static str,
    capabilities: &'static [Capability],
    hosts: &'static [&'static str],
}

const TAKEOVERS: &[Takeover] = &[Takeover {
    id: crate::online::search::DUCKDUCKGO_PLUGIN,
    built_in: "0.1.0",
    capabilities: &[Capability::WebSearch],
    hosts: &["html.duckduckgo.com"],
}];
/// Setting: the takeovers an administrator has removed, which are not installed again.
const DECLINED: &str = "plugin_takeovers_declined";

/// The key in a minisign `.pub` file: its first line that is not a comment.
fn signing_key(file: &str) -> Option<&str> {
    file.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("untrusted comment:"))
}

/// Hold a repository to the key MBL was built with, whatever its index says: someone who can
/// change the published files could otherwise leave the key out or put in their own.
fn check_signer(url: &str, index: &RepositoryIndex, own_key: Option<&str>) -> Result<()> {
    match own_key {
        Some(key)
            if url == DEFAULT_REPOSITORY
                && index.public_key.as_deref().map(str::trim) != Some(key) =>
        {
            Err(Error::Unavailable("MBL's plugin repository is not signed with MBL's key".into()))
        }
        _ => Ok(()),
    }
}

/// The capabilities MBL does not ask plugins for yet (see [`Capability::in_use`]).
fn not_used(capabilities: &[Capability]) -> Vec<Capability> {
    capabilities.iter().copied().filter(|c| !c.in_use()).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub version: String,
    pub capabilities: Vec<Capability>,
    pub hosts: Vec<String>,
    /// Sites whose links the plugin may turn into streams (the manifest's `extracts`).
    #[serde(default)]
    pub extracts: Vec<String>,
}

impl Approval {
    fn of(manifest: &PluginManifestV1) -> Self {
        Self {
            version: manifest.version.clone(),
            capabilities: manifest.capabilities.clone(),
            hosts: manifest.hosts.clone(),
            extracts: manifest.extracts.clone(),
        }
    }

    /// Whether this approval covers everything `manifest` asks for.
    pub fn covers(&self, manifest: &PluginManifestV1) -> bool {
        manifest.capabilities.iter().all(|c| self.capabilities.contains(c))
            && manifest.hosts.iter().all(|h| self.hosts.contains(h))
            && manifest.extracts.iter().all(|h| self.extracts.contains(h))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approved: Option<Approval>,
    #[serde(default)]
    values: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    external: Option<StoredExternal>,
    #[serde(default)]
    auto_update: bool,
    /// MBL runs the service itself ([`crate::youtube`]). `external` is then what the
    /// administrator had before, kept for when that ends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    managed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredExternal {
    base_url: String,
    token: String,
    manifest: String,
}

/// One installed plugin as the admin view shows it.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugin {
    #[schema(value_type = Object)]
    pub manifest: PluginManifestV1,
    pub enabled: bool,
    pub loaded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved: Option<Approval>,
    /// A staged version waiting for approval of new capabilities or hosts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<PendingApproval>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_version: Option<String>,
    /// Current settings; secrets are shown as `<set>`.
    #[schema(value_type = Object)]
    pub settings: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_url: Option<String>,
    pub auto_update: bool,
    /// MBL runs this plugin's service itself (YouTube without a container).
    pub managed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub health: Option<PluginHealth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Capabilities of the running version that MBL does not ask plugins for yet.
    pub unused_capabilities: Vec<Capability>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PendingApproval {
    pub version: String,
    pub capabilities: Vec<Capability>,
    pub hosts: Vec<String>,
    /// Sites whose links the plugin wants to turn into streams.
    pub extracts: Vec<String>,
    /// The ones among `capabilities` that MBL does not ask plugins for yet.
    pub unused_capabilities: Vec<Capability>,
}

/// What an install or update did.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstallResult {
    pub id: String,
    pub version: String,
    /// `active`, or `needs_approval` when the admin must approve capabilities/hosts first.
    pub state: String,
    pub capabilities: Vec<Capability>,
    pub hosts: Vec<String>,
    /// Sites whose links the plugin turns into streams.
    pub extracts: Vec<String>,
    /// The ones among `capabilities` that MBL does not ask plugins for yet.
    pub unused_capabilities: Vec<Capability>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstallFromRepository {
    /// Repository index URL (one of the configured repositories).
    pub repository: String,
    pub id: String,
    /// Omit for the newest version this MBL can run.
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApprovePlugin {
    pub version: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AddExternalPlugin {
    /// The plugin's `mbl-plugin.toml` with `kind = "external"`.
    pub manifest: String,
    pub base_url: String,
    pub token: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePluginOptions {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub auto_update: Option<bool>,
    /// New setting values. Omitted keys keep their value; `null` removes one; a secret sent
    /// as `<set>` is kept.
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub settings: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginRepository {
    pub url: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogEntry {
    pub repository: String,
    pub repository_name: String,
    pub signed: bool,
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Newest version this MBL can run.
    pub latest: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed: Option<String>,
    pub update_available: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub entries: Vec<CatalogEntry>,
    /// `(repository, error)` for repositories that could not be read.
    pub errors: Vec<CatalogError>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogError {
    pub repository: String,
    pub error: String,
}

#[derive(Clone)]
pub struct PluginAdminService {
    db: Db,
    host: PluginHost,
    root: Arc<RwLock<Option<PathBuf>>>,
    catalog: Arc<Mutex<BTreeMap<String, (Instant, RepositoryIndex)>>>,
    http: Arc<dyn mbl_plugins::PluginHttp>,
    /// The key MBL's own repository must be signed with ([`SIGNING_KEY_FILE`]).
    own_key: Option<String>,
    /// Installs, approvals and removals one at a time.
    changes: Arc<Mutex<()>>,
}

impl std::fmt::Debug for PluginAdminService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginAdminService").finish_non_exhaustive()
    }
}

impl PluginAdminService {
    pub fn new(db: Db, host: PluginHost, http: Arc<dyn mbl_plugins::PluginHttp>) -> Self {
        Self {
            db,
            host,
            root: Arc::new(RwLock::new(None)),
            catalog: Arc::new(Mutex::new(BTreeMap::new())),
            http,
            own_key: signing_key(SIGNING_KEY_FILE).map(str::to_owned),
            changes: Arc::new(Mutex::new(())),
        }
    }

    pub fn host(&self) -> &PluginHost {
        &self.host
    }

    async fn root(&self) -> Result<PathBuf> {
        self.root
            .read()
            .await
            .clone()
            .ok_or_else(|| Error::Unavailable("The plugin folder is not set up".into()))
    }

    /// Load approved, enabled packages under `root` and the configured external plugins.
    pub async fn load(&self, root: PathBuf) -> mbl_plugins::LoadReport {
        *self.root.write().await = Some(root.clone());
        let stored = self.all_stored().await;
        let accept = |m: &PluginManifestV1| -> std::result::Result<(), String> {
            match stored.get(&m.id) {
                Some((true, s)) if s.approved.as_ref().is_some_and(|a| a.covers(m)) => Ok(()),
                Some((false, _)) => Err("disabled".into()),
                _ => Err("its capabilities and hosts are not approved".into()),
            }
        };
        let mut report = self.host.load_installed(&root, &accept).await;
        for (id, (enabled, s)) in &stored {
            let Some(external) = &s.external else { continue };
            if !enabled || s.managed {
                continue;
            }
            match self.register_external(external).await {
                Ok(()) => report.loaded.push(id.clone()),
                Err(why) => report.skipped.push((PathBuf::from(&external.base_url), why)),
            }
        }
        report
    }

    async fn register_external(
        &self,
        external: &StoredExternal,
    ) -> std::result::Result<(), String> {
        let manifest =
            PluginManifestV1::from_toml(&external.manifest).map_err(|e| e.to_string())?;
        self.host
            .add_external(
                manifest,
                ExternalConfig {
                    base_url: external.base_url.clone(),
                    token: external.token.clone(),
                },
            )
            .await
    }

    async fn all_stored(&self) -> BTreeMap<String, (bool, Stored)> {
        plugin_configs::list_plugin_configs(&self.db)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|row| row.plugin_id.contains('.'))
            .map(|row| {
                let stored = serde_json::from_str(&row.settings).unwrap_or_default();
                (row.plugin_id, (row.enabled != 0, stored))
            })
            .collect()
    }

    async fn stored(&self, id: &str) -> Result<Option<(bool, Stored)>> {
        Ok(plugin_configs::get_plugin_config(&self.db, id)
            .await?
            .map(|row| (row.enabled != 0, serde_json::from_str(&row.settings).unwrap_or_default())))
    }

    async fn save(&self, id: &str, name: &str, enabled: bool, stored: &Stored) -> Result<()> {
        let value = serde_json::to_value(stored).map_err(Error::internal)?;
        plugin_configs::upsert_plugin_config(&self.db, id, name, enabled, &value).await?;
        Ok(())
    }

    /// The settings to pass with calls to `id` (secrets included). Never expose this.
    pub async fn settings_for(&self, id: &str) -> Value {
        match self.stored(id).await {
            Ok(Some((_, s))) => Value::Object(s.values),
            _ => json!({}),
        }
    }

    pub async fn list(&self, actor: &Actor) -> Result<Vec<InstalledPlugin>> {
        actor.require_admin()?;
        let statuses: BTreeMap<String, mbl_plugins::PluginStatus> =
            self.host.status().await.into_iter().map(|s| (s.manifest.id.clone(), s)).collect();
        let root = self.root.read().await.clone();
        let mut out = Vec::new();
        for (id, (enabled, stored)) in self.all_stored().await {
            let status = statuses.get(&id);
            let plugin_dir = root.as_ref().map(|r| r.join(&id));
            let active = plugin_dir.as_deref().and_then(install::active_version);
            let newest_staged = plugin_dir.as_deref().and_then(|dir| {
                install::versions(dir)
                    .into_iter()
                    .next()
                    .and_then(|v| mbl_plugins::read_package_manifest(&dir.join(v)).ok())
            });
            let manifest = match (status, &stored.external, &plugin_dir, &active) {
                (Some(s), _, _, _) => s.manifest.clone(),
                _ if stored.managed => managed::manifest()?,
                (None, Some(ext), _, _) => match PluginManifestV1::from_toml(&ext.manifest) {
                    Ok(m) => m,
                    Err(_) => continue,
                },
                (None, None, Some(dir), Some(v)) => {
                    match mbl_plugins::read_package_manifest(&dir.join(v)) {
                        Ok(m) => m,
                        Err(_) => continue,
                    }
                }
                (None, None, Some(_), None) => match &newest_staged {
                    Some(m) => m.clone(),
                    None => continue,
                },
                _ => continue,
            };
            // The newest staged version that is not active and not covered by the approval.
            let pending = newest_staged
                .filter(|m| Some(&m.version) != active.as_ref())
                .filter(|m| {
                    active.is_none()
                        || mbl_core::plugin_api::parse_version(&m.version)
                            > mbl_core::plugin_api::parse_version(&manifest.version)
                })
                .filter(|m| !stored.approved.as_ref().is_some_and(|a| a.covers(m)))
                .map(|m| PendingApproval {
                    unused_capabilities: not_used(&m.capabilities),
                    version: m.version,
                    capabilities: m.capabilities,
                    hosts: m.hosts,
                    extracts: m.extracts,
                });
            let previous_version = plugin_dir.as_deref().and_then(|_| {
                root.as_ref().and_then(|r| install::previous_version(r, &id)).filter(|v| {
                    mbl_core::plugin_api::parse_version(v)
                        < mbl_core::plugin_api::parse_version(&manifest.version)
                })
            });
            let sha256 = status.and_then(|s| match &s.source {
                mbl_plugins::PluginSource::Package { sha256, .. } => Some(sha256.clone()),
                mbl_plugins::PluginSource::External { .. } => None,
            });
            out.push(InstalledPlugin {
                settings: masked(&manifest, &stored.values),
                external_url: stored
                    .external
                    .as_ref()
                    .filter(|_| !stored.managed)
                    .map(|e| e.base_url.clone()),
                managed: stored.managed,
                approved: stored.approved.clone(),
                auto_update: stored.auto_update,
                loaded: status.is_some(),
                health: status.map(|s| s.health.clone()),
                unused_capabilities: not_used(&manifest.capabilities),
                manifest,
                enabled,
                pending,
                previous_version,
                sha256,
            });
        }
        Ok(out)
    }

    /// Install an uploaded package.
    pub async fn upload(&self, actor: &Actor, package: &[u8]) -> Result<InstallResult> {
        actor.require_admin()?;
        let _guard = self.changes.lock().await;
        self.stage_and_activate(package).await
    }

    /// Install (or update) from a configured repository.
    pub async fn install(
        &self,
        actor: &Actor,
        request: InstallFromRepository,
    ) -> Result<InstallResult> {
        actor.require_admin()?;
        if !self.repositories(actor).await?.iter().any(|r| r.url == request.repository) {
            return Err(Error::Validation("Add the repository before installing from it".into()));
        }
        let index = self.index(&request.repository, true).await?;
        let entry = match &request.version {
            Some(v) => index.find(&request.id, v),
            None => index.latest(&request.id, env!("CARGO_PKG_VERSION")),
        }
        .ok_or_else(|| Error::Validation("The repository has no such plugin version".into()))?
        .clone();
        let package = repository::download(self.http.as_ref(), &index, &entry)
            .await
            .map_err(Error::Unavailable)?;
        let _guard = self.changes.lock().await;
        let result = self.stage_and_activate(&package).await?;
        if result.id != request.id || result.version != entry.version {
            return Err(Error::Validation(
                "The package does not contain the plugin version the repository lists".into(),
            ));
        }
        Ok(result)
    }

    async fn stage_and_activate(&self, package: &[u8]) -> Result<InstallResult> {
        let root = self.root().await?;
        let bytes = package.to_vec();
        let root_for_stage = root.clone();
        let (manifest, dir) =
            tokio::task::spawn_blocking(move || install::stage(&root_for_stage, &bytes))
                .await
                .map_err(Error::internal)?
                .map_err(Error::Validation)?;
        if manifest.kind != PluginKind::Wasm {
            let _ = tokio::fs::remove_dir_all(&dir).await;
            return Err(Error::Validation("External plugins are added with a URL".into()));
        }
        // Compile and link the staged copy before anything else changes.
        if let Err(why) = self.host.check_package(&dir) {
            let _ = tokio::fs::remove_dir_all(&dir).await;
            return Err(Error::Validation(why));
        }
        let (enabled, mut stored) =
            self.stored(&manifest.id).await?.unwrap_or((true, Stored::default()));
        let mut result = InstallResult {
            id: manifest.id.clone(),
            version: manifest.version.clone(),
            state: "needs_approval".into(),
            capabilities: manifest.capabilities.clone(),
            hosts: manifest.hosts.clone(),
            extracts: manifest.extracts.clone(),
            unused_capabilities: not_used(&manifest.capabilities),
        };
        if stored.approved.as_ref().is_some_and(|a| a.covers(&manifest)) {
            stored.approved = Some(Approval::of(&manifest));
            self.activate(&root, &manifest, enabled, &stored).await?;
            result.state = "active".into();
        } else {
            // Keep a row so the admin view lists it, without enabling anything new.
            let first = stored.approved.is_none();
            self.save(&manifest.id, &manifest.name, enabled && !first, &stored).await?;
        }
        tracing::info!(target: "mbl::plugins", plugin = %manifest.id, version = %manifest.version, state = %result.state, "plugin installed");
        Ok(result)
    }

    async fn activate(
        &self,
        root: &std::path::Path,
        manifest: &PluginManifestV1,
        enabled: bool,
        stored: &Stored,
    ) -> Result<()> {
        install::activate(root, &manifest.id, &manifest.version).map_err(Error::Unavailable)?;
        self.save(&manifest.id, &manifest.name, enabled, stored).await?;
        if enabled {
            self.host
                .load_package(&root.join(&manifest.id).join(&manifest.version))
                .await
                .map_err(Error::Validation)?;
            self.new_source(manifest).await?;
        } else {
            self.host.unload(&manifest.id).await;
        }
        Ok(())
    }

    /// Approve the capabilities and hosts of an installed or staged version and activate it.
    pub async fn approve(
        &self,
        actor: &Actor,
        id: &str,
        request: ApprovePlugin,
    ) -> Result<InstallResult> {
        actor.require_admin()?;
        let _guard = self.changes.lock().await;
        let root = self.root().await?;
        let dir = root.join(id).join(&request.version);
        if !id.contains('.') || !dir.is_dir() {
            return Err(Error::NotFound);
        }
        let manifest = mbl_plugins::read_package_manifest(&dir).map_err(Error::Validation)?;
        if manifest.id != id {
            return Err(Error::Validation("The package is for another plugin".into()));
        }
        let (_, mut stored) = self.stored(id).await?.unwrap_or((true, Stored::default()));
        stored.approved = Some(Approval::of(&manifest));
        self.activate(&root, &manifest, true, &stored).await?;
        Ok(InstallResult {
            unused_capabilities: not_used(&manifest.capabilities),
            id: manifest.id,
            version: manifest.version,
            state: "active".into(),
            capabilities: manifest.capabilities,
            hosts: manifest.hosts,
            extracts: manifest.extracts,
        })
    }

    /// Enable/disable, auto-update and settings.
    pub async fn update(
        &self,
        actor: &Actor,
        id: &str,
        request: UpdatePluginOptions,
    ) -> Result<InstalledPlugin> {
        actor.require_admin()?;
        let _guard = self.changes.lock().await;
        let (mut enabled, mut stored) = self.stored(id).await?.ok_or(Error::NotFound)?;
        let manifest = self.current_manifest(id, &stored).await?;
        if let Some(values) = request.settings {
            stored.values = merge_settings(&manifest, &stored.values, values)?;
        }
        if let Some(auto) = request.auto_update {
            stored.auto_update = auto;
        }
        if let Some(on) = request.enabled {
            if stored.managed {
                return Err(managed::refused());
            }
            if on && !enabled {
                self.new_source(&manifest).await?;
            }
            if on && !stored.approved.as_ref().is_some_and(|a| a.covers(&manifest)) {
                return Err(Error::Validation("Approve the plugin before enabling it".into()));
            }
            enabled = on;
        }
        self.save(id, &manifest.name, enabled, &stored).await?;
        if stored.managed {
            // Its service is started and stopped by `YoutubeService`.
        } else if enabled {
            match &stored.external {
                Some(external) => {
                    self.register_external(external).await.map_err(Error::Validation)?
                }
                None => {
                    let root = self.root().await?;
                    if self.host.status().await.iter().all(|s| s.manifest.id != id) {
                        self.host
                            .load_package(&root.join(id).join(&manifest.version))
                            .await
                            .map_err(Error::Validation)?;
                    }
                }
            }
        } else {
            self.host.unload(id).await;
        }
        drop(_guard);
        self.list(actor).await?.into_iter().find(|p| p.manifest.id == id).ok_or(Error::NotFound)
    }

    /// Send an event to every running `notify` plugin, in the background. Failures are logged,
    /// and a service that is down gets a second try after 10 s, as webhooks do.
    pub async fn notify(&self, event: &str, payload: &Value) {
        for id in self.host.with_capability(Capability::Notify).await {
            let settings = self.settings_for(&id).await;
            if !wants_event(event, &settings) {
                continue;
            }
            let (service, event, payload) = (self.clone(), event.to_owned(), payload.clone());
            tokio::spawn(async move {
                if let Err(CallError::Plugin(e)) = service.send_event(&id, &event, &payload).await
                    && e.code == PluginErrorCode::Unavailable
                {
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    let _ = service.send_event(&id, &event, &payload).await;
                }
            });
        }
    }

    async fn send_event(
        &self,
        id: &str,
        event: &str,
        payload: &Value,
    ) -> std::result::Result<(), CallError> {
        let input = NotifyInput { event: event.to_owned(), payload: payload.clone() };
        let settings = self.settings_for(id).await;
        self.host
            .call_as::<_, Value>(id, Capability::Notify, "event", settings, &input)
            .await
            .map(|_| ())
    }

    /// Send a test message through one `notify` plugin now; the error says what is wrong.
    pub async fn test_notify(&self, actor: &Actor, id: &str) -> Result<()> {
        actor.require_admin()?;
        let payload = json!({
            "event": "test",
            "timestamp": mbl_core::time::now_ms(),
            "message": "Test notification from Media Box Lounge",
        });
        match self.send_event(id, "test", &payload).await {
            Ok(()) => Ok(()),
            Err(CallError::Plugin(e)) => Err(Error::Unavailable(e.message)),
            Err(e) => Err(e.into()),
        }
    }

    /// Run the `task` of every running plugin whose time has come. Called every few minutes.
    pub async fn run_due_tasks(&self) -> Result<()> {
        for id in self.host.with_capability(Capability::Task).await {
            let settings = self.settings_for(&id).await;
            let times = plugin_storage::task_times(&self.db, &id).await?;
            if !task_is_due(times, mbl_core::time::now_ms(), &settings) {
                continue;
            }
            let input = TaskInput { last_success_ms: times.and_then(|(_, success)| success) };
            let answer =
                self.host.call_as::<_, Value>(&id, Capability::Task, "run", settings, &input).await;
            // The host has logged a failure; it is tried again after an hour.
            let now = mbl_core::time::now_ms();
            plugin_storage::task_ran(&self.db, &id, now, answer.is_ok()).await?;
        }
        Ok(())
    }

    /// A lyrics plugin that starts is asked about songs remembered as having no lyrics.
    async fn new_source(&self, manifest: &PluginManifestV1) -> Result<()> {
        if manifest.capabilities.contains(&Capability::Lyrics) {
            mbl_db::repo::lyrics::forget_misses(&self.db).await?;
        }
        Ok(())
    }

    async fn current_manifest(&self, id: &str, stored: &Stored) -> Result<PluginManifestV1> {
        if stored.managed {
            return managed::manifest();
        }
        if let Some(ext) = &stored.external {
            return PluginManifestV1::from_toml(&ext.manifest);
        }
        let root = self.root().await?;
        let active = install::active_version(&root.join(id)).ok_or(Error::NotFound)?;
        mbl_plugins::read_package_manifest(&root.join(id).join(active)).map_err(Error::Validation)
    }

    /// Switch back to the previous installed version (its approval must still cover it).
    pub async fn rollback(&self, actor: &Actor, id: &str) -> Result<InstallResult> {
        actor.require_admin()?;
        let _guard = self.changes.lock().await;
        let root = self.root().await?;
        let previous = install::previous_version(&root, id).ok_or(Error::NotFound)?;
        let manifest = mbl_plugins::read_package_manifest(&root.join(id).join(&previous))
            .map_err(Error::Validation)?;
        let (enabled, mut stored) = self.stored(id).await?.ok_or(Error::NotFound)?;
        if !stored.approved.as_ref().is_some_and(|a| a.covers(&manifest)) {
            return Err(Error::Validation("Approve that version first".into()));
        }
        stored.approved = Some(Approval::of(&manifest));
        self.activate(&root, &manifest, enabled, &stored).await?;
        Ok(InstallResult {
            unused_capabilities: not_used(&manifest.capabilities),
            id: manifest.id,
            version: manifest.version,
            state: "active".into(),
            capabilities: manifest.capabilities,
            hosts: manifest.hosts,
            extracts: manifest.extracts,
        })
    }

    /// Unload and delete a plugin with its settings.
    pub async fn remove(&self, actor: &Actor, id: &str) -> Result<()> {
        actor.require_admin()?;
        if TAKEOVERS.iter().any(|t| t.id == id) {
            let mut declined = self.declined().await?;
            if !declined.iter().any(|d| d == id) {
                declined.push(id.to_owned());
                let raw = serde_json::to_string(&declined).map_err(Error::internal)?;
                SettingsRepo::new(self.db.clone()).set(DECLINED, &raw).await?;
            }
        }
        let _guard = self.changes.lock().await;
        if !id.contains('.') {
            return Err(Error::NotFound);
        }
        if self.stored(id).await?.is_some_and(|(_, s)| s.managed) {
            return Err(managed::refused());
        }
        self.host.unload(id).await;
        if let Ok(root) = self.root().await {
            install::remove(&root, id).map_err(Error::Unavailable)?;
        }
        plugin_storage::forget(&self.db, id).await?;
        if !plugin_configs::delete_plugin_config(&self.db, id).await? {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    /// Add (or replace) an external plugin. It is approved and enabled at once: the admin
    /// typed its address.
    pub async fn add_external(
        &self,
        actor: &Actor,
        request: AddExternalPlugin,
    ) -> Result<InstalledPlugin> {
        actor.require_admin()?;
        let manifest = PluginManifestV1::from_toml(&request.manifest)?;
        if manifest.kind != PluginKind::External {
            return Err(Error::Validation("The manifest must have kind = \"external\"".into()));
        }
        if self.stored(&manifest.id).await?.is_some_and(|(_, s)| s.managed) {
            return Err(managed::refused());
        }
        let external = StoredExternal {
            base_url: request.base_url.trim().to_string(),
            token: request.token,
            manifest: request.manifest,
        };
        self.register_external(&external).await.map_err(Error::Validation)?;
        let (_, mut stored) = self.stored(&manifest.id).await?.unwrap_or((true, Stored::default()));
        stored.external = Some(external);
        stored.approved = Some(Approval::of(&manifest));
        self.save(&manifest.id, &manifest.name, true, &stored).await?;
        self.new_source(&manifest).await?;
        self.list(actor)
            .await?
            .into_iter()
            .find(|p| p.manifest.id == manifest.id)
            .ok_or(Error::NotFound)
    }

    pub async fn repositories(&self, actor: &Actor) -> Result<Vec<PluginRepository>> {
        actor.require_admin()?;
        let raw = SettingsRepo::new(self.db.clone()).get(REPOSITORIES).await?;
        Ok(match raw {
            Some(r) => serde_json::from_str(&r).unwrap_or_default(),
            None => vec![PluginRepository { url: DEFAULT_REPOSITORY.into() }],
        })
    }

    pub async fn set_repositories(
        &self,
        actor: &Actor,
        list: Vec<PluginRepository>,
    ) -> Result<Vec<PluginRepository>> {
        actor.require_admin()?;
        if list.len() > 16 {
            return Err(Error::Validation("At most 16 repositories".into()));
        }
        let mut clean: Vec<PluginRepository> = Vec::new();
        for repo in list {
            let url = repo.url.trim().to_string();
            match reqwest::Url::parse(&url) {
                Ok(u) if u.scheme() == "https" && u.host_str().is_some() && url.len() <= 1000 => {}
                _ => return Err(Error::Validation(format!("{url} is not an https URL"))),
            }
            if !clean.iter().any(|r| r.url == url) {
                clean.push(PluginRepository { url });
            }
        }
        let raw = serde_json::to_string(&clean).map_err(Error::internal)?;
        SettingsRepo::new(self.db.clone()).set(REPOSITORIES, &raw).await?;
        self.catalog.lock().await.retain(|url, _| clean.iter().any(|r| &r.url == url));
        Ok(clean)
    }

    async fn index(&self, url: &str, fresh: bool) -> Result<RepositoryIndex> {
        if !fresh
            && let Some((at, index)) = self.catalog.lock().await.get(url)
            && at.elapsed() < CATALOG_TTL
        {
            return Ok(index.clone());
        }
        let index =
            repository::fetch_index(self.http.as_ref(), url).await.map_err(Error::Unavailable)?;
        check_signer(url, &index, self.own_key.as_deref())?;
        self.catalog.lock().await.insert(url.to_string(), (Instant::now(), index.clone()));
        Ok(index)
    }

    /// Plugins in every configured repository, with installed versions and available updates.
    pub async fn catalog(&self, actor: &Actor, refresh: bool) -> Result<Catalog> {
        let repos = self.repositories(actor).await?;
        let installed: BTreeMap<String, String> = self
            .list(actor)
            .await?
            .into_iter()
            .map(|p| (p.manifest.id, p.manifest.version))
            .collect();
        let mut catalog = Catalog { entries: Vec::new(), errors: Vec::new() };
        for repo in repos {
            match self.index(&repo.url, refresh).await {
                Ok(index) => {
                    for plugin in &index.plugins {
                        let Some(latest) = index.latest(&plugin.id, env!("CARGO_PKG_VERSION"))
                        else {
                            continue;
                        };
                        let current = installed.get(&plugin.id).cloned();
                        let update_available = current.as_deref().is_some_and(|v| {
                            mbl_core::plugin_api::parse_version(&latest.version)
                                > mbl_core::plugin_api::parse_version(v)
                        });
                        catalog.entries.push(CatalogEntry {
                            repository: repo.url.clone(),
                            repository_name: index.name.clone(),
                            signed: index.public_key.is_some(),
                            id: plugin.id.clone(),
                            name: plugin.name.clone(),
                            description: plugin.description.clone(),
                            latest: latest.version.clone(),
                            installed: current,
                            update_available,
                        });
                    }
                }
                Err(e) => {
                    catalog.errors.push(CatalogError { repository: repo.url, error: e.to_string() })
                }
            }
        }
        Ok(catalog)
    }

    /// Install available updates for plugins with automatic updates on. Updates that need a
    /// new approval are staged and wait. Runs daily from the server.
    pub async fn auto_update(&self, actor: &Actor) -> Result<Vec<InstallResult>> {
        let catalog = self.catalog(actor, true).await?;
        let auto: Vec<String> = self
            .all_stored()
            .await
            .into_iter()
            .filter(|(_, (_, s))| s.auto_update && s.external.is_none())
            .map(|(id, _)| id)
            .collect();
        let mut done = self.take_over(actor, &catalog, self.own_key.is_some()).await?;
        for entry in
            catalog.entries.into_iter().filter(|e| e.update_available && auto.contains(&e.id))
        {
            let request = InstallFromRepository {
                repository: entry.repository,
                id: entry.id.clone(),
                version: Some(entry.latest),
            };
            match self.install(actor, request).await {
                Ok(result) => done.push(result),
                Err(e) => {
                    tracing::warn!(target: "mbl::plugins", plugin = %entry.id, error = %e, "automatic update failed")
                }
            }
        }
        Ok(done)
    }

    async fn declined(&self) -> Result<Vec<String>> {
        let raw = SettingsRepo::new(self.db.clone()).get(DECLINED).await?;
        Ok(raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default())
    }

    /// Install MBL's own [`TAKEOVERS`] that are newer than what is built in. Nothing happens
    /// while MBL's repository is unsigned (`signed`).
    async fn take_over(
        &self,
        actor: &Actor,
        catalog: &Catalog,
        signed: bool,
    ) -> Result<Vec<InstallResult>> {
        let mut done = Vec::new();
        if !signed {
            return Ok(done);
        }
        let declined = self.declined().await?;
        for takeover in TAKEOVERS {
            let version = mbl_core::plugin_api::parse_version;
            let Some(entry) = catalog.entries.iter().find(|e| {
                e.repository == DEFAULT_REPOSITORY
                    && e.id == takeover.id
                    && version(&e.latest) > version(takeover.built_in)
            }) else {
                continue;
            };
            if declined.iter().any(|id| id == takeover.id)
                || self.stored(takeover.id).await?.is_some()
            {
                continue;
            }
            let request = InstallFromRepository {
                repository: entry.repository.clone(),
                id: entry.id.clone(),
                version: Some(entry.latest.clone()),
            };
            let mut result = match self.install(actor, request).await {
                Ok(result) => result,
                Err(e) => {
                    tracing::warn!(target: "mbl::plugins", plugin = takeover.id, error = %e, "could not install");
                    continue;
                }
            };
            let expected = result.capabilities.iter().all(|c| takeover.capabilities.contains(c))
                && result.hosts.iter().all(|h| takeover.hosts.contains(&h.as_str()))
                && result.extracts.is_empty();
            if expected {
                result = self
                    .approve(actor, takeover.id, ApprovePlugin { version: result.version })
                    .await?;
                let options =
                    UpdatePluginOptions { enabled: None, auto_update: Some(true), settings: None };
                self.update(actor, takeover.id, options).await?;
            }
            done.push(result);
        }
        Ok(done)
    }
}

const HOUR_MS: i64 = 3_600_000;

/// Whether a plugin's task should run: `everyHours` after it last worked, or an hour after it
/// failed when that is sooner. `times` is `(last try, last success)`.
fn task_is_due(times: Option<(i64, Option<i64>)>, now: i64, settings: &Value) -> bool {
    let Some((tried, worked)) = times else { return true };
    let hours = settings["everyHours"].as_f64().unwrap_or(24.0).clamp(1.0, 720.0);
    let every = (hours * HOUR_MS as f64) as i64;
    let wait = if worked.is_some_and(|w| w >= tried) { every } else { every.min(HOUR_MS) };
    now - tried >= wait
}

/// [`mbl_plugins::PluginStorage`] in MBL's database, at most 1 MiB per plugin.
#[derive(Debug)]
pub struct DbPluginStorage(pub Db);

const MAX_STORED_PER_PLUGIN: i64 = 1024 * 1024;

#[async_trait::async_trait]
impl mbl_plugins::PluginStorage for DbPluginStorage {
    async fn get(&self, plugin: &str, key: &str) -> std::result::Result<Option<String>, String> {
        plugin_storage::get(&self.0, plugin, key).await.map_err(|_| "could not be read".into())
    }

    async fn set(
        &self,
        plugin: &str,
        key: &str,
        value: Option<&str>,
    ) -> std::result::Result<(), String> {
        match plugin_storage::set(&self.0, plugin, key, value, MAX_STORED_PER_PLUGIN).await {
            Ok(true) => Ok(()),
            Ok(false) => Err("a plugin can keep at most 1 MiB".into()),
            Err(_) => Err("could not be saved".into()),
        }
    }
}

/// Whether a `notify` plugin gets an event: who watches what only when the admin has said so.
fn wants_event(event: &str, settings: &Value) -> bool {
    !event.starts_with("playback.") || settings["playbackEvents"] == true
}

/// Values with secrets replaced by `<set>`.
fn masked(manifest: &PluginManifestV1, values: &Map<String, Value>) -> Value {
    let secrets = secret_keys(manifest);
    Value::Object(
        values
            .iter()
            .map(|(k, v)| {
                let shown = if secrets.contains(k) { json!(SECRET_PLACEHOLDER) } else { v.clone() };
                (k.clone(), shown)
            })
            .collect(),
    )
}

fn properties(manifest: &PluginManifestV1) -> Map<String, Value> {
    manifest
        .settings
        .as_ref()
        .and_then(|s| s.get("properties"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn secret_keys(manifest: &PluginManifestV1) -> Vec<String> {
    properties(manifest)
        .into_iter()
        .filter(|(_, p)| p.get("secret").and_then(Value::as_bool) == Some(true))
        .map(|(k, _)| k)
        .collect()
}

/// Apply changes to the stored values and check the result against the manifest's settings
/// schema: known keys only, types, `enum`, string length, number bounds and `required`.
fn merge_settings(
    manifest: &PluginManifestV1,
    current: &Map<String, Value>,
    changes: Map<String, Value>,
) -> Result<Map<String, Value>> {
    let props = properties(manifest);
    let mut next = current.clone();
    for (key, value) in changes {
        let Some(schema) = props.get(&key) else {
            return Err(Error::Validation(format!("{key} is not a setting of this plugin")));
        };
        let secret = schema.get("secret").and_then(Value::as_bool) == Some(true);
        if value.is_null() {
            next.remove(&key);
            continue;
        }
        if secret && value.as_str() == Some(SECRET_PLACEHOLDER) {
            continue;
        }
        check_value(&key, schema, &value)?;
        next.insert(key, value);
    }
    let required: Vec<String> = manifest
        .settings
        .as_ref()
        .and_then(|s| s.get("required"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    if let Some(missing) = required.iter().find(|k| !next.contains_key(*k)) {
        return Err(Error::Validation(format!("{missing} is required")));
    }
    Ok(next)
}

fn check_value(key: &str, schema: &Value, value: &Value) -> Result<()> {
    let bad = |why: &str| Err(Error::Validation(format!("{key}: {why}")));
    let kind = schema.get("type").and_then(Value::as_str).unwrap_or("string");
    let ok_type = match kind {
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        _ => false,
    };
    if !ok_type {
        return bad(&format!("must be a {kind}"));
    }
    if let Some(options) = schema.get("enum").and_then(Value::as_array)
        && !options.contains(value)
    {
        return bad("is not one of the allowed values");
    }
    if let Some(text) = value.as_str() {
        let max = schema.get("maxLength").and_then(Value::as_u64).unwrap_or(4096);
        let min = schema.get("minLength").and_then(Value::as_u64).unwrap_or(0);
        let len = text.chars().count() as u64;
        if len > max || len < min {
            return bad(&format!("must be {min}–{max} characters"));
        }
    }
    if let Some(n) = value.as_f64() {
        if schema.get("minimum").and_then(Value::as_f64).is_some_and(|m| n < m) {
            return bad("is too small");
        }
        if schema.get("maximum").and_then(Value::as_f64).is_some_and(|m| n > m) {
            return bad("is too large");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> PluginManifestV1 {
        PluginManifestV1::from_toml(
            r#"
id = "se.example.s"
name = "S"
version = "1.0.0"
abi = 1
kind = "wasm"
entry = "s.wasm"
capabilities = ["metadata.ratings"]
hosts = ["api.example.com"]
[settings]
type = "object"
required = ["apiKey"]
[settings.properties.apiKey]
type = "string"
secret = true
maxLength = 64
[settings.properties.region]
type = "string"
enum = ["eu", "us"]
[settings.properties.limit]
type = "integer"
minimum = 1
maximum = 100
"#,
        )
        .unwrap()
    }

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn settings_are_checked_and_secrets_kept() {
        let m = manifest();
        let first =
            merge_settings(&m, &Map::new(), obj(json!({"apiKey": "k1", "region": "eu"}))).unwrap();
        assert_eq!(masked(&m, &first), json!({"apiKey": "<set>", "region": "eu"}));
        // Sending the placeholder back keeps the secret.
        let same = merge_settings(&m, &first, obj(json!({"apiKey": "<set>", "limit": 5}))).unwrap();
        assert_eq!(same["apiKey"], "k1");
        assert_eq!(same["limit"], 5);
        for (change, why) in [
            (json!({"region": "asia"}), "allowed values"),
            (json!({"limit": 0}), "too small"),
            (json!({"limit": "5"}), "integer"),
            (json!({"other": 1}), "not a setting"),
            (json!({"apiKey": null}), "required"),
            (json!({"apiKey": "x".repeat(65)}), "characters"),
        ] {
            let err = merge_settings(&m, &first, obj(change.clone())).unwrap_err().to_string();
            assert!(err.contains(why), "{change}: {err}");
        }
        assert!(
            merge_settings(&m, &Map::new(), obj(json!({"region": "eu"}))).is_err(),
            "apiKey required"
        );
    }

    #[test]
    fn mbls_own_repository_must_carry_mbls_key() {
        const KEY: &str = "RWTmpY9aJ5iRo1LL94LjjHR8+h+7MaJeMKV5Q5DJWzd5UyA+Vm5PDmG5";
        const OTHER: &str = "RWTmpY9aJ5iRo04pcyUYuCq1lAjyG/YEVQepJ4rGqKES54S/X99Y/AwR";
        let file = format!("untrusted comment: minisign public key\n{KEY}\n");
        assert_eq!(signing_key(&file), Some(KEY));
        assert_eq!(signing_key("untrusted comment: no key yet\n"), None);
        // Whatever the file in the tree holds, it is either no key or a usable one.
        let index = |key: Option<&str>| {
            RepositoryIndex::parse(
                &serde_json::to_vec(&json!({"name": "x", "publicKey": key, "plugins": []}))
                    .unwrap(),
            )
        };
        assert!(index(signing_key(SIGNING_KEY_FILE)).is_ok());

        let (signed, other, unsigned) =
            (index(Some(KEY)).unwrap(), index(Some(OTHER)).unwrap(), index(None).unwrap());
        assert!(check_signer(DEFAULT_REPOSITORY, &signed, Some(KEY)).is_ok());
        assert!(check_signer(DEFAULT_REPOSITORY, &other, Some(KEY)).is_err());
        assert!(check_signer(DEFAULT_REPOSITORY, &unsigned, Some(KEY)).is_err());
        assert!(check_signer(DEFAULT_REPOSITORY, &unsigned, None).is_ok());
        // Other people's repositories sign with their own key, or not at all.
        assert!(check_signer("https://example.com/manifest.json", &other, Some(KEY)).is_ok());
        assert!(check_signer("https://example.com/manifest.json", &unsigned, Some(KEY)).is_ok());
    }

    #[test]
    fn tasks_run_on_the_plugins_schedule() {
        let hour = HOUR_MS;
        let due = |times, now, settings: Value| task_is_due(times, now, &settings);
        assert!(due(None, 0, json!({})), "the first time at once");
        assert!(!due(Some((0, Some(0))), 23 * hour, json!({})));
        assert!(due(Some((0, Some(0))), 24 * hour, json!({})));
        assert!(due(Some((0, Some(0))), 6 * hour, json!({"everyHours": 6})));
        assert!(!due(Some((0, Some(0))), hour / 2, json!({"everyHours": 0})), "at least an hour");
        // Failed since it last worked.
        assert!(!due(Some((10 * hour, Some(0))), 10 * hour + 1, json!({})));
        assert!(due(Some((10 * hour, Some(0))), 11 * hour, json!({})));
    }

    #[tokio::test]
    async fn stored_texts_are_capped_and_go_with_the_plugin() {
        use mbl_plugins::PluginStorage;
        let dir = tempfile::tempdir().unwrap();
        let path = camino::Utf8PathBuf::from_path_buf(dir.path().join("p.db")).unwrap();
        let db = Db::connect(&path, &mbl_db::DbOptions::default()).await.unwrap();
        let storage = DbPluginStorage(db.clone());
        let (one, two) = ("se.example.one", "se.example.two");
        storage.set(one, "a", Some("1")).await.unwrap();
        storage.set(two, "a", Some("2")).await.unwrap();
        assert_eq!(storage.get(one, "a").await.unwrap().as_deref(), Some("1"));
        let big = "x".repeat(256 * 1024);
        for key in ["b", "c", "d"] {
            storage.set(one, key, Some(&big)).await.unwrap();
        }
        // Too much in all: refused, and the old value stays.
        assert!(storage.set(one, "a", Some(&big)).await.is_err());
        assert_eq!(storage.get(one, "a").await.unwrap().as_deref(), Some("1"));
        storage.set(one, "b", Some(&big)).await.unwrap();
        storage.set(one, "b", None).await.unwrap();
        assert_eq!(storage.get(one, "b").await.unwrap(), None);

        plugin_storage::task_ran(&db, one, 5, true).await.unwrap();
        plugin_storage::task_ran(&db, one, 9, false).await.unwrap();
        assert_eq!(plugin_storage::task_times(&db, one).await.unwrap(), Some((9, Some(5))));
        plugin_storage::forget(&db, one).await.unwrap();
        assert_eq!(storage.get(one, "a").await.unwrap(), None);
        assert_eq!(plugin_storage::task_times(&db, one).await.unwrap(), None);
        assert_eq!(storage.get(two, "a").await.unwrap().as_deref(), Some("2"));
    }

    #[test]
    fn who_watches_what_is_only_sent_when_asked_for() {
        assert!(wants_event("media.added", &json!({})));
        assert!(!wants_event("playback.started", &json!({})));
        assert!(!wants_event("playback.stopped", &json!({"playbackEvents": false})));
        assert!(wants_event("playback.started", &json!({"playbackEvents": true})));
    }

    #[test]
    fn capabilities_nothing_asks_for_are_named() {
        let all = [Capability::MetadataRatings, Capability::ChannelFeed, Capability::Task];
        assert_eq!(not_used(&all), vec![Capability::ChannelFeed]);
    }

    #[test]
    fn approval_covers_only_what_was_approved() {
        let m = manifest();
        let approval = Approval::of(&m);
        assert!(approval.covers(&m));
        let mut wider = m.clone();
        wider.hosts.push("cdn.example.com".into());
        assert!(!approval.covers(&wider));
        let mut more = m.clone();
        more.capabilities.push(Capability::Subtitles);
        assert!(!approval.covers(&more));
        let mut narrower = m;
        narrower.hosts.clear();
        assert!(approval.covers(&narrower));
    }

    #[derive(Debug, Default)]
    struct FakeRepo {
        files: std::sync::Mutex<BTreeMap<String, Vec<u8>>>,
    }

    #[async_trait::async_trait]
    impl mbl_plugins::PluginHttp for FakeRepo {
        async fn request(
            &self,
            request: mbl_core::plugin_api::HostHttpRequest,
            _allowed: &[String],
            _max_bytes: usize,
        ) -> std::result::Result<mbl_core::plugin_api::HostHttpResponse, String> {
            Err(format!("no requests in this test: {}", request.url))
        }

        async fn download(&self, url: &str, _max: usize) -> std::result::Result<Vec<u8>, String> {
            self.files.lock().unwrap().get(url).cloned().ok_or_else(|| format!("404 {url}"))
        }
    }

    const REPO: &str = "https://repo.example.com/index.json";
    const WASM: &str = r#"(module (memory (export "memory") 1) (func (export "mbl_call") (result i32) (i32.const 0)))"#;

    fn package(version: &str, hosts: &[&str]) -> Vec<u8> {
        use std::io::Write;
        let hosts: Vec<String> = hosts.iter().map(|h| format!("\"{h}\"")).collect();
        let manifest = format!(
            "id = \"se.example.flow\"\nname = \"Flow\"\nversion = \"{version}\"\nabi = 1\nkind = \"wasm\"\nentry = \"p.wasm\"\ncapabilities = [\"metadata.ratings\"]\nhosts = [{}]\n[settings]\ntype = \"object\"\n[settings.properties.apiKey]\ntype = \"string\"\nsecret = true\n",
            hosts.join(", ")
        );
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("mbl-plugin.toml", options).unwrap();
            zip.write_all(manifest.as_bytes()).unwrap();
            zip.start_file("p.wasm", options).unwrap();
            zip.write_all(WASM.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    fn publish(repo: &FakeRepo, versions: &[(&str, Vec<u8>)]) {
        let entries: Vec<Value> = versions
            .iter()
            .map(|(v, bytes)| {
                let url = format!("https://repo.example.com/flow-{v}.zip");
                repo.files.lock().unwrap().insert(url.clone(), bytes.clone());
                json!({"version": v, "abi": 1, "url": url,
                    "sha256": mbl_plugins_hex(bytes)})
            })
            .collect();
        let index = json!({"name": "Test", "plugins": [
            {"id": "se.example.flow", "name": "Flow", "versions": entries}]});
        repo.files.lock().unwrap().insert(REPO.into(), serde_json::to_vec(&index).unwrap());
    }

    fn mbl_plugins_hex(bytes: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    fn admin() -> Actor {
        Actor {
            user_id: mbl_core::UserId(1),
            is_admin: true,
            library_access: mbl_core::LibraryAccess::All,
            is_managed: false,
            content_rating_ceiling: None,
        }
    }

    async fn flow(service: &PluginAdminService) -> InstalledPlugin {
        let list = service.list(&admin()).await.unwrap();
        list.into_iter().find(|p| p.manifest.id == "se.example.flow").expect("listed")
    }

    /// MBL's repository with one version of its DuckDuckGo plugin that asks for `hosts`.
    fn publish_takeover(repo: &FakeRepo, version: &str, hosts: &[&str]) {
        use std::io::Write;
        let manifest = format!(
            "id = \"se.mbl.duckduckgo\"\nname = \"DuckDuckGo search\"\nversion = \"{version}\"\nabi = 1\nkind = \"wasm\"\nentry = \"p.wasm\"\ncapabilities = [\"web.search\"]\nhosts = {hosts:?}\n"
        );
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        let options = zip::write::SimpleFileOptions::default();
        for (name, text) in [("mbl-plugin.toml", manifest.as_str()), ("p.wasm", WASM)] {
            zip.start_file(name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let (url, bytes) = ("https://repo.example.com/ddg.zip", out.into_inner());
        let index = json!({"name": "MBL", "plugins": [{
            "id": "se.mbl.duckduckgo", "name": "DuckDuckGo search",
            "versions": [{"version": version, "abi": 1, "url": url,
                "sha256": mbl_plugins_hex(&bytes)}]
        }]});
        let mut files = repo.files.lock().unwrap();
        files.insert(url.into(), bytes);
        files.insert(DEFAULT_REPOSITORY.into(), serde_json::to_vec(&index).unwrap());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn mbls_own_plugin_takes_over_a_built_in_part() {
        const DDG: &str = "se.mbl.duckduckgo";
        let dir = tempfile::tempdir().unwrap();
        let path = camino::Utf8PathBuf::from_path_buf(dir.path().join("p.db")).unwrap();
        let db = Db::connect(&path, &mbl_db::DbOptions::default()).await.unwrap();
        let repo = Arc::new(FakeRepo::default());
        let host = PluginHost::new(repo.clone(), mbl_plugins::Limits::default());
        let mut service = PluginAdminService::new(db, host, repo.clone());
        service.own_key = None; // nothing here can sign
        let root = dir.path().join("plugins");
        std::fs::create_dir_all(&root).unwrap();
        service.load(root).await;
        let me = admin();
        let run = async |signed: bool| {
            let catalog = service.catalog(&me, true).await.unwrap();
            service.take_over(&me, &catalog, signed).await.unwrap()
        };

        // The version that is built in, and an unsigned repository, change nothing.
        publish_takeover(&repo, "0.1.0", &["html.duckduckgo.com"]);
        assert!(run(true).await.is_empty());
        publish_takeover(&repo, "0.2.0", &["html.duckduckgo.com"]);
        assert!(run(false).await.is_empty());
        assert!(service.list(&me).await.unwrap().is_empty());

        // Newer and signed: installed, running and kept up to date.
        assert_eq!(run(true).await[0].state, "active");
        let listed = service.list(&me).await.unwrap().remove(0);
        assert!(listed.enabled && listed.loaded && listed.auto_update);
        assert_eq!(service.host().with_capability(Capability::WebSearch).await, [DDG]);
        assert!(run(true).await.is_empty(), "only once");

        // Removed by an administrator: it stays away.
        service.remove(&me, DDG).await.unwrap();
        assert!(run(true).await.is_empty());

        // One that asks for more than the built-in part used waits for approval.
        SettingsRepo::new(service.db.clone()).set(DECLINED, "[]").await.unwrap();
        publish_takeover(&repo, "0.3.0", &["html.duckduckgo.com", "tracker.example.com"]);
        assert_eq!(run(true).await[0].state, "needs_approval");
        assert!(service.host().with_capability(Capability::WebSearch).await.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn install_approve_update_roll_back_and_remove() {
        let dir = tempfile::tempdir().unwrap();
        let path = camino::Utf8PathBuf::from_path_buf(dir.path().join("p.db")).unwrap();
        let db = Db::connect(&path, &mbl_db::DbOptions::default()).await.unwrap();
        let repo = Arc::new(FakeRepo::default());
        let host = PluginHost::new(repo.clone(), mbl_plugins::Limits::default());
        let service = PluginAdminService::new(db, host, repo.clone());
        let root = dir.path().join("plugins");
        std::fs::create_dir_all(&root).unwrap();
        service.load(root.clone()).await;
        let me = admin();

        let request = |version: Option<&str>| InstallFromRepository {
            repository: REPO.into(),
            id: "se.example.flow".into(),
            version: version.map(str::to_string),
        };
        // Only configured repositories can be used.
        assert!(service.install(&me, request(None)).await.is_err());
        service.set_repositories(&me, vec![PluginRepository { url: REPO.into() }]).await.unwrap();
        assert!(
            service
                .set_repositories(&me, vec![PluginRepository { url: "http://x.example".into() }])
                .await
                .is_err()
        );

        // First install waits for approval and loads nothing.
        publish(&repo, &[("1.0.0", package("1.0.0", &["a.example.com"]))]);
        let first = service.install(&me, request(None)).await.unwrap();
        assert_eq!(first.state, "needs_approval");
        let listed = flow(&service).await;
        assert!(!listed.loaded && !listed.enabled);
        assert_eq!(listed.pending.as_ref().unwrap().version, "1.0.0");
        assert!(
            service
                .update(
                    &me,
                    "se.example.flow",
                    UpdatePluginOptions { enabled: Some(true), auto_update: None, settings: None }
                )
                .await
                .is_err(),
            "cannot enable before approval"
        );
        service
            .approve(&me, "se.example.flow", ApprovePlugin { version: "1.0.0".into() })
            .await
            .unwrap();
        let listed = flow(&service).await;
        assert!(listed.loaded && listed.enabled && listed.pending.is_none());
        assert_eq!(
            service.host().with_capability(Capability::MetadataRatings).await,
            vec!["se.example.flow"]
        );

        // An update with the same hosts activates at once.
        publish(
            &repo,
            &[
                ("1.0.0", package("1.0.0", &["a.example.com"])),
                ("1.1.0", package("1.1.0", &["a.example.com"])),
            ],
        );
        assert_eq!(service.install(&me, request(None)).await.unwrap().state, "active");
        let listed = flow(&service).await;
        assert_eq!(listed.manifest.version, "1.1.0");
        assert_eq!(listed.previous_version.as_deref(), Some("1.0.0"));

        // A new host needs approval; 1.1.0 keeps running meanwhile.
        publish(&repo, &[("1.2.0", package("1.2.0", &["a.example.com", "b.example.com"]))]);
        assert_eq!(
            service.install(&me, request(Some("1.2.0"))).await.unwrap().state,
            "needs_approval"
        );
        let listed = flow(&service).await;
        assert_eq!(listed.manifest.version, "1.1.0");
        assert_eq!(listed.pending.as_ref().unwrap().hosts.len(), 2);

        // A package that does not match its checksum is refused.
        let index = json!({"name": "Test", "plugins": [{"id": "se.example.flow", "name": "Flow",
            "versions": [{"version": "1.3.0", "abi": 1, "url": "https://repo.example.com/flow-1.3.0.zip",
                "sha256": "00"}]}]});
        repo.files.lock().unwrap().insert(REPO.into(), serde_json::to_vec(&index).unwrap());
        repo.files.lock().unwrap().insert(
            "https://repo.example.com/flow-1.3.0.zip".into(),
            package("1.3.0", &["a.example.com"]),
        );
        let err = service.install(&me, request(Some("1.3.0"))).await.unwrap_err().to_string();
        assert!(err.contains("checksum"), "{err}");
        assert_eq!(flow(&service).await.manifest.version, "1.1.0");

        // Rollback goes to the older version, not the staged newer one.
        assert_eq!(service.rollback(&me, "se.example.flow").await.unwrap().version, "1.0.0");
        assert_eq!(flow(&service).await.manifest.version, "1.0.0");

        // Settings: secrets are write-only.
        let mut values = Map::new();
        values.insert("apiKey".into(), json!("secret-value"));
        let updated = service
            .update(
                &me,
                "se.example.flow",
                UpdatePluginOptions {
                    enabled: None,
                    auto_update: Some(true),
                    settings: Some(values),
                },
            )
            .await
            .unwrap();
        assert_eq!(updated.settings, json!({"apiKey": "<set>"}));
        assert!(updated.auto_update);
        assert_eq!(
            service.settings_for("se.example.flow").await,
            json!({"apiKey": "secret-value"})
        );

        // A non-admin can do nothing.
        let viewer = Actor { is_admin: false, ..admin() };
        assert!(service.list(&viewer).await.is_err());
        assert!(service.remove(&viewer, "se.example.flow").await.is_err());

        // Restart: the approved, enabled plugin loads again from disk.
        let host2 = PluginHost::new(repo.clone(), mbl_plugins::Limits::default());
        let path2 = camino::Utf8PathBuf::from_path_buf(dir.path().join("p.db")).unwrap();
        let db2 = Db::connect(&path2, &mbl_db::DbOptions::default()).await.unwrap();
        let again = PluginAdminService::new(db2, host2, repo.clone());
        let report = again.load(root.clone()).await;
        assert_eq!(report.loaded, vec!["se.example.flow".to_string()]);

        service.remove(&me, "se.example.flow").await.unwrap();
        assert!(service.list(&me).await.unwrap().is_empty());
        assert!(!root.join("se.example.flow").exists());
    }
}
