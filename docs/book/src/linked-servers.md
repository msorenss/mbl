# Linked MBL servers

Several MBL servers (for example a Raspberry Pi and a Windows PC) can be
linked, so one server's web app can see and control the other's players.

## Linking a server

1. On the other server, create a token under **Administration → AI → Agents & MCP**
   with the scopes **read** and **playback**.
2. On this server, open **Administration → Network & remote access → Linked servers**, enter the
   other server's address, a name and the token, and save. The token is stored
   on the server and never shown again.
3. Choose whether the link is shared with other users; by default only
   administrators can use it.

## Using it

- **Remote control** lists the other server's players next to your own: pause,
  seek, volume and stop, and **Play** a title from its library there (search
  its library from the same page).
- While you control one of its players, the companion's comments about what it
  plays pop up on your remote, as for local players.
- The user menu has **Open &lt;name&gt;**, which opens the linked server's web app.
- **Home** shows **Continue watching on &lt;name&gt;** for each linked server: what
  you started there. A card opens the title on that server; **Cast** (when a
  Chromecast is around) sends it to the Chromecast through this browser. The
  Chromecast then plays from the other server, which keeps your place there.

### Your own account on a linked server

Home reads the other server with **your** account there, not the link's. On the
other server, open **Account → Servers → Linked MBL servers** and press **Make a token**
(it can read and start playback, nothing else). On this server, paste it under
**Account → Servers → Linked MBL servers** next to that server's name. Administrators
without their own token see what the link's token sees.

## How it works

Calls go to the other server's MCP endpoint (`/mcp`) with the saved token, one
MCP session per call with a 10 second limit. Its own permissions, network rules
(LAN/Tailscale/WAN for the token) and MCP audit log therefore apply; this server
cannot do more there than the token allows.

API: `GET/POST /api/v1/system/linked-servers`,
`DELETE /api/v1/system/linked-servers/{id}`, `GET /api/v1/linked-servers`,
`GET /api/v1/linked-servers/{id}/search`,
`POST /api/v1/linked-servers/{id}/players/{player}/command`,
`POST /api/v1/linked-servers/{id}/players/{player}/play`,
`GET /api/v1/linked-servers/{id}/players/{player}/comments`,
`GET /api/v1/linked-servers/mine`, `GET /api/v1/linked-servers/continue-watching`,
`PUT/DELETE /api/v1/linked-servers/{id}/my-token`,
`POST /api/v1/linked-servers/{id}/cast` and `POST /api/v1/linked-servers/{id}/cast/{session}`
(progress, or `stop`). On the other server these use the MCP tools
`get_continue_watching`, `start_cast_stream`, `report_cast_progress` and `stop_cast_stream`.
