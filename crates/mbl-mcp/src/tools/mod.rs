//! MCP Tool definitions and execution dispatch.

pub mod curation;
pub mod hw;
pub mod import;
pub mod jobs;
pub mod libraries;
pub mod livetv;
pub mod media;
pub mod online;
pub mod playback;
pub mod players;
pub mod plugins;
pub mod remote;
pub mod settings;
pub mod system;
pub mod users;
pub mod watch;
pub mod workers;

use camino::Utf8PathBuf;
use mbl_db::Db;
use mbl_jobs::JobQueue;
use mbl_service::Services;
use serde_json::Value;

use crate::caller::Caller;
use crate::server::{CallToolResult, JsonRpcError, RegisteredTool};

/// Collect all registered tools and their scopes.
pub fn all_tools() -> Vec<RegisteredTool> {
    let mut tools = Vec::new();
    tools.extend(system::definitions());
    tools.extend(libraries::definitions());
    tools.extend(media::definitions());
    tools.extend(online::definitions());
    tools.extend(watch::definitions());
    tools.extend(playback::definitions());
    tools.extend(jobs::definitions());
    tools.extend(hw::definitions());
    tools.extend(users::definitions());
    tools.extend(remote::definitions());
    tools.extend(settings::definitions());
    tools.extend(curation::definitions());
    tools.extend(players::definitions());
    tools.extend(workers::definitions());
    tools.extend(livetv::definitions());
    tools.extend(import::definitions());
    tools.extend(plugins::definitions());
    tools
}

/// Execute a registered tool by name with provided arguments and context.
pub async fn execute_tool(
    tool_name: &str,
    args: &Value,
    caller: &Caller,
    db: &Db,
    services: &Services,
    logs_dir: Option<&Utf8PathBuf>,
    jobs: Option<&JobQueue>,
) -> Result<CallToolResult, JsonRpcError> {
    match tool_name {
        "get_online_history"
        | "search_online_sources"
        | "inspect_online_source"
        | "find_online_series"
        | "get_online_season" => online::execute(tool_name, args, caller, services).await,
        "get_server_info" | "get_health" | "get_logs" => {
            system::execute(tool_name, args, caller, services, logs_dir).await
        }
        "list_libraries" | "get_scan_status" | "scan_library" | "refresh_metadata" => {
            libraries::execute(tool_name, args, caller, db, services, jobs).await
        }
        "search_media" | "browse_items" | "get_item" | "get_children" | "get_hubs"
        | "find_by_person" => media::execute(tool_name, args, caller, services).await,
        "get_continue_watching"
        | "get_watch_history"
        | "get_statistics"
        | "mark_watched"
        | "mark_unwatched" => watch::execute(tool_name, args, caller, db, services).await,
        "list_sessions" | "explain_session" | "preview_playback" => {
            playback::execute(tool_name, args, caller, services).await
        }
        "list_jobs" | "get_job" => jobs::execute(tool_name, args, caller, db).await,
        "get_hw_report"
        | "get_transcode_capacity"
        | "run_hw_selftest"
        | "create_optimized_versions"
        | "search_scenes"
        | "get_spoiler_free_recap" => hw::execute(tool_name, args, caller, services).await,
        "list_users"
        | "create_user"
        | "update_user_permissions"
        | "create_invite"
        | "revoke_sessions"
        | "delete_user" => users::execute(tool_name, args, caller, db, services).await,
        "get_remote_access_status"
        | "run_reachability_test"
        | "get_bandwidth_usage"
        | "update_remote_policy" => remote::execute(tool_name, args, caller, services).await,
        "list_installed_plugins" | "plugin_catalog" | "install_plugin" | "remove_plugin" => {
            plugins::execute(tool_name, args, caller, services).await
        }
        "get_settings" | "update_settings" | "create_backup" | "list_backups"
        | "run_maintenance" | "restart_server" => {
            settings::execute(tool_name, args, caller, db, services).await
        }
        "list_collections"
        | "create_collection"
        | "add_to_collection"
        | "create_smart_collection"
        | "list_playlists"
        | "create_playlist"
        | "add_to_playlist"
        | "list_webhooks"
        | "create_webhook"
        | "create_media_request"
        | "list_media_requests" => curation::execute(tool_name, args, caller, services).await,
        "list_players"
        | "play_on_player"
        | "control_player"
        | "set_player_tracks"
        | "stop_session"
        | "start_cast_stream"
        | "report_cast_progress"
        | "stop_cast_stream"
        | "join_watch_session"
        | "send_companion_reaction"
        | "sync_playback"
        | "explain_scene"
        | "get_companion_frame"
        | "read_companion_chat"
        | "wait_for_companion_events" => players::execute(tool_name, args, caller, services).await,
        "list_workers" | "wake_worker" | "pair_worker" | "revoke_worker" | "list_remote_nodes" => {
            workers::execute(tool_name, args, caller, services).await
        }
        "search_guide" | "list_recordings" | "schedule_recording" | "create_series_rule"
        | "cancel_recording" | "recover_recording" => {
            livetv::execute(tool_name, args, caller, services).await
        }
        "import_plex_history" | "import_jellyfin_history" => {
            import::execute(tool_name, args, caller, services).await
        }
        _ => Err(JsonRpcError::invalid_params(format!("unknown tool: {tool_name}"))),
    }
}

/// A required string argument; missing or not a string gives `missing <key>`.
pub(crate) fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, JsonRpcError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| JsonRpcError::invalid_params(format!("missing {key}")))
}

/// A required integer argument; missing or not an integer gives `missing <key>`.
pub(crate) fn required_i64(args: &Value, key: &str) -> Result<i64, JsonRpcError> {
    args.get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| JsonRpcError::invalid_params(format!("missing {key}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn required_arguments_name_what_is_missing() {
        let args = json!({ "player_id": "tv", "item_id": 7, "text": 3 });
        assert_eq!(required_str(&args, "player_id").unwrap(), "tv");
        assert_eq!(required_i64(&args, "item_id").unwrap(), 7);
        for error in [
            required_str(&args, "session_id").unwrap_err(),
            required_str(&args, "text").unwrap_err(),
            required_i64(&args, "player_id").unwrap_err(),
        ] {
            assert!(error.message.starts_with("missing "), "{}", error.message);
        }
    }
}
