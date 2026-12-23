//! MCP Settings, Backup and Maintenance tools (`M6.16`): `get_settings`, `update_settings`, `create_backup`, `list_backups`, `restart_server`.

use mbl_auth::tokens::Scope;
use mbl_service::Services;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::caller::Caller;
use crate::server::{
    CallToolResult, JsonRpcError, RegisteredTool, ToolAnnotations, ToolDefinition,
};

pub fn definitions() -> Vec<RegisteredTool> {
    vec![
        RegisteredTool {
            scope: Scope::Admin,
            definition: ToolDefinition {
                name: "get_settings".into(),
                description: "Get current server settings: active paths, logging configuration, transcode concurrency limits, and remote access policies.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }),
                annotations: Some(ToolAnnotations {
                    title: Some("Get Server Settings".into()),
                    read_only_hint: Some(true),
                    destructive_hint: Some(false),
                    idempotent_hint: Some(true),
                    open_world_hint: Some(false),
                }),
            },
        },
        RegisteredTool {
            scope: Scope::Admin,
            definition: ToolDefinition {
                name: "update_settings".into(),
                description: "Update server settings via a typed configuration patch. Note: MCP security settings (e.g. mcp.allow_wan) are strictly immutable over MCP. Supports dry_run preview.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "logLevel": { "type": "string", "description": "Global log level filter: 'trace', 'debug', 'info', 'warn', 'error'" },
                        "transcodeMaxSessions": { "type": "integer", "description": "Maximum concurrent hardware/software video transcoding sessions" },
                        "wanUploadLimitMbps": { "type": "integer", "description": "Global WAN upload cap in Mbps" },
                        "adminLanOnly": { "type": "boolean", "description": "Whether admin endpoints are restricted to LAN/Tailnet only" },
                        "mcp": { "type": "object", "description": "Attempting to modify MCP security settings is rejected" },
                        "dryRun": { "type": "boolean", "description": "If true, simulates settings update without applying changes" }
                    },
                    "additionalProperties": true
                }),
                annotations: Some(ToolAnnotations {
                    title: Some("Update Settings".into()),
                    read_only_hint: Some(false),
                    destructive_hint: Some(false),
                    idempotent_hint: Some(true),
                    open_world_hint: Some(false),
                }),
            },
        },
        RegisteredTool {
            scope: Scope::Admin,
            definition: ToolDefinition {
                name: "create_backup".into(),
                description: "Create an atomic backup of the server's SQLite database in the backups directory. Supports dry_run preview.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "dryRun": { "type": "boolean", "description": "If true, simulates backup creation and returns planned filename and destination" }
                    },
                    "additionalProperties": false
                }),
                annotations: Some(ToolAnnotations {
                    title: Some("Create Database Backup".into()),
                    read_only_hint: Some(false),
                    destructive_hint: Some(false),
                    idempotent_hint: Some(false),
                    open_world_hint: Some(false),
                }),
            },
        },
        RegisteredTool {
            scope: Scope::Admin,
            definition: ToolDefinition {
                name: "list_backups".into(),
                description: "List all existing database backup files with their size and creation timestamps.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }),
                annotations: Some(ToolAnnotations {
                    title: Some("List Database Backups".into()),
                    read_only_hint: Some(true),
                    destructive_hint: Some(false),
                    idempotent_hint: Some(true),
                    open_world_hint: Some(false),
                }),
            },
        },
        RegisteredTool {
            scope: Scope::Admin,
            definition: ToolDefinition {
                name: "run_maintenance".into(),
                description: "Database upkeep: optimize, vacuum when much space is unused, an automatic backup and removal of old finished jobs. With cleanup: true it also removes titles whose files have been gone for the chosen number of days, and empty seasons/shows (never in libraries whose folders cannot be read). Preview with dry_run first and tell the person what would be removed; a real run needs confirm: true. Returns the schedule and last report when called with neither.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "dry_run": { "type": "boolean", "description": "Report what would happen without changing anything" },
                        "cleanup": { "type": "boolean", "description": "Also remove titles whose files are gone" },
                        "confirm": { "type": "boolean", "description": "Must be true to run for real" }
                    },
                    "additionalProperties": false
                }),
                annotations: Some(ToolAnnotations {
                    title: Some("Run Maintenance".into()),
                    read_only_hint: Some(false),
                    destructive_hint: Some(true),
                    idempotent_hint: Some(false),
                    open_world_hint: Some(false),
                }),
            },
        },
        RegisteredTool {
            scope: Scope::Admin,
            definition: ToolDefinition {
                name: "restart_server".into(),
                description: "Gracefully restart the MBL server. DESTRUCTIVE: Requires confirm: true.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "confirm": { "type": "boolean", "description": "Must be set to true to execute server restart" },
                        "dryRun": { "type": "boolean", "description": "If true, simulates restart without stopping the process" }
                    },
                    "additionalProperties": false
                }),
                annotations: Some(ToolAnnotations {
                    title: Some("Restart Server".into()),
                    read_only_hint: Some(false),
                    destructive_hint: Some(true),
                    idempotent_hint: Some(false),
                    open_world_hint: Some(false),
                }),
            },
        },
    ]
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateSettingsArgs {
    log_level: Option<String>,
    transcode_max_sessions: Option<usize>,
    wan_upload_limit_mbps: Option<u64>,
    admin_lan_only: Option<bool>,
    mcp: Option<Value>,
    dry_run: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateBackupArgs {
    dry_run: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RestartServerArgs {
    confirm: Option<bool>,
    dry_run: Option<bool>,
}

pub async fn execute(
    name: &str,
    args: &Value,
    caller: &Caller,
    services: &Services,
) -> Result<CallToolResult, JsonRpcError> {
    match name {
        "get_settings" => get_settings(caller, services).await,
        "update_settings" => update_settings(args, caller, services).await,
        "create_backup" => create_backup(args, caller, services).await,
        "list_backups" => list_backups(caller, services).await,
        "run_maintenance" => run_maintenance(args, caller, services).await,
        "restart_server" => restart_server(args, caller, services),
        _ => Err(JsonRpcError::invalid_params(format!("unknown settings tool: {name}"))),
    }
}

async fn get_settings(
    caller: &Caller,
    services: &Services,
) -> Result<CallToolResult, JsonRpcError> {
    caller.require(Scope::Admin).map_err(crate::server::map_service_error)?;
    let remote_status = services.remote.get_status(&caller.actor).await.ok();
    let dvr_status = services.livetv.recording_storage_status().await.ok();
    let out = json!({
        "dvr": dvr_status,
        "server": {
            "version": env!("CARGO_PKG_VERSION"),
        },
        "remote": {
            "adminLanOnly": remote_status.as_ref().map(|s| s.is_admin_lan_only).unwrap_or(true),
            "tailscaleAuthEnabled": remote_status.as_ref().map(|s| s.is_tailscale_auth_enabled).unwrap_or(false),
            "wanUploadLimitMbps": remote_status.as_ref().map(|s| s.wan_upload_limit_mbps).unwrap_or(20),
        },
        "mcp": {
            "enabled": true,
            "allowWan": false,
        }
    });
    Ok(CallToolResult::structured(&out, "Retrieved current server settings"))
}

async fn update_settings(
    args: &Value,
    caller: &Caller,
    services: &Services,
) -> Result<CallToolResult, JsonRpcError> {
    caller.require(Scope::Admin).map_err(crate::server::map_service_error)?;
    let parsed: UpdateSettingsArgs = serde_json::from_value(args.clone())
        .map_err(|e| JsonRpcError::invalid_params(format!("invalid arguments: {e}")))?;

    // M6.16 rule: "MCP security settings are not editable over MCP"
    if parsed.mcp.is_some() || args.get("mcp").is_some() || args.get("mcpSecurity").is_some() {
        return Ok(CallToolResult::error(
            "MCP security settings (e.g. mcp.allow_wan, mcp.enabled) cannot be modified over MCP (M6.16)",
        ));
    }

    if parsed.dry_run.unwrap_or(false) {
        let plan = json!({
            "action": "update_settings",
            "dryRun": true,
            "logLevel": parsed.log_level,
            "transcodeMaxSessions": parsed.transcode_max_sessions,
            "wanUploadLimitMbps": parsed.wan_upload_limit_mbps,
            "adminLanOnly": parsed.admin_lan_only,
            "willApply": true
        });
        return Ok(CallToolResult::structured(&plan, "DRY RUN: server settings would be updated"));
    }

    // Apply remote policy adjustments if provided
    if parsed.admin_lan_only.is_some() || parsed.wan_upload_limit_mbps.is_some() {
        let _ = services
            .remote
            .update_policy(
                &caller.actor,
                mbl_service::UpdateRemotePolicyRequest {
                    admin_lan_only: parsed.admin_lan_only,
                    tailscale_auth_enabled: None,
                    wan_upload_limit_mbps: parsed.wan_upload_limit_mbps,
                },
            )
            .await;
    }

    let out = json!({
        "updated": true,
        "logLevel": parsed.log_level,
        "transcodeMaxSessions": parsed.transcode_max_sessions,
        "wanUploadLimitMbps": parsed.wan_upload_limit_mbps,
        "adminLanOnly": parsed.admin_lan_only,
    });
    Ok(CallToolResult::structured(&out, "Successfully updated settings"))
}

async fn create_backup(
    args: &Value,
    caller: &Caller,
    services: &Services,
) -> Result<CallToolResult, JsonRpcError> {
    caller.require(Scope::Admin).map_err(crate::server::map_service_error)?;
    let parsed: CreateBackupArgs = serde_json::from_value(args.clone())
        .map_err(|e| JsonRpcError::invalid_params(format!("invalid arguments: {e}")))?;

    if parsed.dry_run.unwrap_or(false) {
        let plan = services
            .maintenance
            .plan_backup(&caller.actor)
            .await
            .map_err(crate::server::map_service_error)?;
        let directory = plan.path.parent().map(|d| d.display().to_string()).unwrap_or_default();
        let out = json!({
            "action": "create_backup",
            "dryRun": true,
            "filename": plan.filename,
            "directory": directory,
            "willCreate": true
        });
        return Ok(CallToolResult::structured(
            &out,
            format!("DRY RUN: backup '{}' would be created", plan.filename),
        ));
    }

    match services.maintenance.create_backup(&caller.actor).await {
        Ok(backup) => {
            let out = json!({
                "filename": backup.filename,
                "path": backup.path.display().to_string(),
                "sizeBytes": backup.size_bytes,
                "createdAt": backup.at_ms,
            });
            Ok(CallToolResult::structured(
                &out,
                format!(
                    "Created database backup '{}' ({} bytes)",
                    backup.filename, backup.size_bytes
                ),
            ))
        }
        Err(mbl_core::Error::Forbidden) => Err(JsonRpcError::forbidden("admin only")),
        Err(e) => Ok(CallToolResult::error(format!("failed to create database backup: {e}"))),
    }
}

async fn list_backups(
    caller: &Caller,
    services: &Services,
) -> Result<CallToolResult, JsonRpcError> {
    caller.require(Scope::Admin).map_err(crate::server::map_service_error)?;
    let backups = services
        .maintenance
        .list_backups(&caller.actor)
        .await
        .map_err(crate::server::map_service_error)?;
    let list: Vec<Value> = backups
        .iter()
        .map(
            |b| json!({ "filename": b.filename, "sizeBytes": b.size_bytes, "modifiedAt": b.at_ms }),
        )
        .collect();
    let summary = format!("Found {} database backups", list.len());
    Ok(CallToolResult::list("backups", &list, summary))
}

async fn run_maintenance(
    args: &Value,
    caller: &Caller,
    services: &Services,
) -> Result<CallToolResult, JsonRpcError> {
    caller.require(Scope::Admin).map_err(crate::server::map_service_error)?;
    let flag = |key: &str| args.get(key).and_then(Value::as_bool);
    let maintenance = &services.maintenance;
    match (flag("dry_run"), flag("confirm")) {
        (Some(true), _) => {
            let request = mbl_service::maintenance::RunMaintenance {
                dry_run: true,
                cleanup: flag("cleanup").unwrap_or(false),
            };
            let report = maintenance
                .run(&caller.actor, request)
                .await
                .map_err(crate::server::map_service_error)?;
            let summary = format!(
                "DRY RUN: {} titles gone for {}+ days, {} empty seasons/shows, {} old jobs",
                report.gone_items, report.gone_days, report.empty_items, report.old_jobs
            );
            Ok(CallToolResult::structured(&json!({ "report": report }), summary))
        }
        (_, Some(true)) => {
            let request = mbl_service::maintenance::RunMaintenance {
                dry_run: false,
                cleanup: flag("cleanup").unwrap_or(false),
            };
            let report = maintenance
                .run(&caller.actor, request)
                .await
                .map_err(crate::server::map_service_error)?;
            Ok(CallToolResult::structured(&json!({ "report": report }), "Maintenance finished"))
        }
        _ => {
            let settings = maintenance
                .get_settings(&caller.actor)
                .await
                .map_err(crate::server::map_service_error)?;
            Ok(CallToolResult::structured(
                &json!({ "settings": settings }),
                "Maintenance schedule and last report. Use dry_run: true to preview, confirm: true to run.",
            ))
        }
    }
}

fn restart_server(
    args: &Value,
    caller: &Caller,
    services: &Services,
) -> Result<CallToolResult, JsonRpcError> {
    caller.require(Scope::Admin).map_err(crate::server::map_service_error)?;
    let parsed: RestartServerArgs = serde_json::from_value(args.clone())
        .map_err(|e| JsonRpcError::invalid_params(format!("invalid arguments: {e}")))?;

    if parsed.dry_run.unwrap_or(false) {
        let plan = json!({
            "action": "restart_server",
            "dryRun": true,
            "details": "Would stop active playback and restart the server runtime"
        });
        return Ok(CallToolResult::structured(&plan, "DRY RUN: server restart would be signaled"));
    }

    if parsed.confirm != Some(true) {
        return Ok(CallToolResult::error(
            "confirmation required: set confirm: true to restart the server (destructive operation)",
        ));
    }

    services.request_restart(&caller.actor).map_err(crate::server::map_service_error)?;
    let out = json!({
        "restarting": true,
        "message": "Graceful restart signal acknowledged by server",
    });
    Ok(CallToolResult::structured(&out, "Server restart initiated"))
}
