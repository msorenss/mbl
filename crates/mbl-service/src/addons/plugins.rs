//! The online sources built into MBL (WebDrama) with their on/off switch and settings.
//! Installable plugins are in `plugin_admin`.

use mbl_db::repo::plugin_configs;
use std::collections::HashMap;
use std::sync::Arc;

use mbl_core::ids::PluginId;
use mbl_core::plugins::{PluginCapability, PluginConfig, PluginManifest};
use mbl_core::{Error, Result};
use mbl_db::Db;

/// Built-in plugin settings that hold secrets; the API never returns their values.
const SECRET_SETTINGS: &[&str] = &["braveApiKey"];
/// What the API shows instead of a stored secret.
pub const SECRET_MASK: &str = "<set>";

#[derive(Debug, Clone)]
pub struct PluginService {
    db: Arc<Db>,
    manifests: Arc<HashMap<String, PluginManifest>>,
}

impl PluginService {
    pub fn new(db: Arc<Db>) -> Self {
        let mut manifests = HashMap::new();

        manifests.insert(
            "webdrama".to_string(),
            PluginManifest {
                id: "webdrama".into(),
                name: "WebDrama".into(),
                version: "1.1.0".into(),
                description:
                    "Internet title discovery, structured series metadata and checked direct-media previews. Some sites require their own player."
                        .into(),
                author: "MBL Community".into(),
                icon_url: None,
                capabilities: vec![PluginCapability::MediaScraper],
                enabled: false,
            },
        );

        Self { db, manifests: Arc::new(manifests) }
    }

    pub fn list_manifests(&self) -> Vec<PluginManifest> {
        let mut list: Vec<PluginManifest> = self.manifests.values().cloned().collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }

    pub async fn list_plugins(&self) -> Result<Vec<PluginManifest>> {
        let configs = plugin_configs::list_plugin_configs(&self.db).await.unwrap_or_default();
        let config_map: HashMap<String, bool> =
            configs.into_iter().map(|c| (c.plugin_id, c.enabled != 0)).collect();

        let mut list: Vec<PluginManifest> = self
            .manifests
            .values()
            .map(|m| {
                let mut manifest = m.clone();
                if let Some(&enabled) = config_map.get(&m.id) {
                    manifest.enabled = enabled;
                }
                manifest
            })
            .collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(list)
    }

    pub fn get_manifest(&self, id: &str) -> Result<PluginManifest> {
        self.manifests.get(id).cloned().ok_or(Error::NotFound)
    }

    pub async fn get_config(&self, plugin_id: &str) -> Result<PluginConfig> {
        let manifest = self.get_manifest(plugin_id)?;
        let row = plugin_configs::get_plugin_config(&self.db, plugin_id).await?;

        if let Some(r) = row {
            let settings = serde_json::from_str(&r.settings).unwrap_or_default();
            Ok(PluginConfig {
                id: PluginId(r.id),
                plugin_id: r.plugin_id,
                name: manifest.name,
                enabled: r.enabled != 0,
                settings,
                created_at: r.created_at,
                updated_at: r.updated_at,
            })
        } else {
            let now = mbl_core::time::now_ms();
            Ok(PluginConfig {
                id: PluginId(1),
                plugin_id: plugin_id.to_string(),
                name: manifest.name,
                enabled: false,
                settings: serde_json::Value::Object(serde_json::Map::new()),
                created_at: now,
                updated_at: now,
            })
        }
    }

    /// The configuration as the API shows it: secret settings (API keys) are replaced with
    /// `"<set>"`. Anyone signed in may read plugin configurations.
    pub async fn public_config(&self, plugin_id: &str) -> Result<PluginConfig> {
        let mut config = self.get_config(plugin_id).await?;
        if let Some(map) = config.settings.as_object_mut() {
            for key in SECRET_SETTINGS {
                if map.get(*key).and_then(serde_json::Value::as_str).is_some_and(|v| !v.is_empty())
                {
                    map.insert((*key).into(), serde_json::Value::String(SECRET_MASK.into()));
                }
            }
        }
        Ok(config)
    }

    pub async fn update_config(
        &self,
        plugin_id: &str,
        enabled: bool,
        mut settings: serde_json::Value,
    ) -> Result<PluginConfig> {
        let manifest = self.get_manifest(plugin_id)?;
        // `"<set>"` (what `public_config` shows) keeps the stored secret.
        let stored = self.get_config(plugin_id).await?.settings;
        if let Some(map) = settings.as_object_mut() {
            for key in SECRET_SETTINGS {
                if map.get(*key).and_then(serde_json::Value::as_str) == Some(SECRET_MASK) {
                    match stored.get(*key) {
                        Some(old) => map.insert((*key).into(), old.clone()),
                        None => map.remove(*key),
                    };
                }
            }
        }
        if plugin_id == "webdrama" {
            crate::online::search::validate_settings(&settings)?;
        }
        plugin_configs::upsert_plugin_config(
            &self.db,
            plugin_id,
            &manifest.name,
            enabled,
            &settings,
        )
        .await?;
        self.get_config(plugin_id).await
    }
}
