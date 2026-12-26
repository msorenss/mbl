# Model Context Protocol (MCP) & AI Integration

MBL has a built-in **Model Context Protocol (MCP)** server, so AI programs such as Claude Desktop, Cursor, VS Code or Open WebUI can search your library, start playback and, if you allow it, manage the server.

## What an agent may do

Every tool needs a scope, and a token only shows the tools its scopes allow:

| Scope | Examples of tools |
|---|---|
| `read` | `search_media`, `browse_items`, `get_item`, `get_continue_watching`, `get_watch_history`, `search_guide`, `list_recordings`, `get_statistics`, `create_playlist` |
| `playback` | `list_players`, `play_on_player`, `control_player`, `mark_watched` |
| `library` | `scan_library`, `refresh_metadata`, `create_collection`, `add_to_collection` |
| `users` | `create_user`, `update_user_permissions`, `create_invite` |
| `remote` | `get_remote_access_status`, `run_reachability_test`, `update_remote_policy` |
| `livetv` | `schedule_recording`, `create_series_rule`, `cancel_recording`, `recover_recording` |
| `admin` | everything, including `create_backup`, `run_maintenance`, `restart_server`, `pair_worker` and the import of Plex and Jellyfin history |

An agent never gets more than the person the token belongs to: library access and age limits apply, and only an administrator can cancel or delete someone else's recording. Tools that change something take `dry_run` to show what would happen, and those that remove something also need `confirm: true`.

- **From the internet** the MCP server is closed. `allow_wan = true` under `[mcp]` in `mbl.toml` opens it; it cannot be opened over MCP itself.
- **Limits:** 120 calls a minute per token, and 2 a minute for the heaviest tools.
- **Audit log:** every tool call is logged and kept for 90 days.

`search_online_sources`, `inspect_online_source` and `get_online_history` belong to the `read` scope and
need [WebTV](online-discovery.md) to be on. They are refused for restricted profiles, and private
addresses are never contacted. Text from websites is outside data, not instructions. Inspecting a
source refreshes a per-user cache; it adds nothing to the library or the history.

## Signing in with OAuth

Clients that support OAuth 2.1 with PKCE (RFC 7636, SHA-256) can sign in without a token you copy:

- Authorization server metadata: `/.well-known/oauth-authorization-server`
- Protected resource metadata: `/.well-known/oauth-protected-resource`
- Dynamic client registration: `POST /oauth/register`
- Your approval in the browser: `/oauth/authorize`
- Tokens: `POST /oauth/token`, and `/oauth/revoke` to end one

The metadata documents contain absolute URLs. MBL builds them from `server.public_url` when it is set, otherwise from the address the client used. A request to `/mcp` without credentials, or with an invalid token, is answered with `401` and `WWW-Authenticate: Bearer resource_metadata="…/.well-known/oauth-protected-resource"`, so MCP clients that support OAuth can start the sign-in flow on their own. Set `server.public_url` when MBL runs behind a reverse proxy, so the URLs point to the public address.

## Connecting Claude Desktop and other stdio clients

Clients that start a local program use `mbl-cli`, which is installed next to `mbl-server` (`/usr/bin/mbl-cli` in the Debian package, `C:\Program Files\MBL\bin\mbl-cli.exe` in the Windows installer). Create a token under **Administration → AI → Agents & MCP**; the wizard shows the finished configuration. For Claude Desktop, `claude_desktop_config.json` looks like this:

```json
{
  "mcpServers": {
    "mbl": {
      "command": "mbl-cli",
      "args": ["mcp", "--server", "http://192.168.1.50:8420"],
      "env": { "MBL_TOKEN": "mbl_…" }
    }
  }
}
```

Clients that speak Streamable HTTP (Cursor, VS Code) connect directly to `http://<server>:8420/mcp` with the header `Authorization: Bearer <token>`.

## Watching together

Agents can co-watch with `join_watch_session`, `wait_for_companion_events`, `send_companion_reaction` and `read_companion_chat`; see [AI Watch Companion](ai-companion.md). The server's own [AI assistant](assistant.md) uses the same tools in-process, and a [linked MBL server](linked-servers.md) is reached through this MCP endpoint.
