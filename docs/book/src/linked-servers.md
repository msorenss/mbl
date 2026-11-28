# Linked MBL servers

Several MBL servers (for example a Raspberry Pi and a Windows PC) can be
linked, so one server's web app can see and control the other's players.

## Linking a server

1. On the other server, create a token under **Administration → AI Agents**
   with the scopes **read** and **playback**.
2. On this server, open **Server settings → Other MBL servers**, enter the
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
- The user menu has **Open <name>**, which opens the linked server's web app.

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
`GET /api/v1/linked-servers/{id}/players/{player}/comments`.
