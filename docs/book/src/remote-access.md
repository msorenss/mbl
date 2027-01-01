# Remote Access, Tailscale & Network Security

The easiest way to reach MBL away from home is **Tailscale**, a private network between your own devices: no port has to be opened on the router, and strangers cannot reach the server at all. [Tailscale Funnel](#tailscale-funnel) or a [certificate and a forwarded port](tls-certificates.md) also work, for people who do not have Tailscale.

## Tailscale

Set it up under **Administration → Network & remote access → Remote access → Tailscale**:

1. **Install it** on the computer that runs MBL: a download on Windows, one line to paste on Raspberry Pi and Linux. The line also lets MBL change Tailscale's settings. If Tailscale already runs there in a container, such as Docker, stop that one first (`sudo docker update --restart=no <name> && sudo docker stop <name>`): two cannot run at the same time. The server then gets a new Tailscale address.
2. **Connect:** press **Connect**, scan the code with your phone and approve the server in your Tailscale account. MBL never sees your password.
3. **Open MBL on your phone:** install Tailscale there, sign in with the same account and open the address that the page shows.

The page notices each step by itself, and says when something is left, such as HTTPS certificates.

When Tailscale runs on the server, MBL talks to it through its local socket (Linux) or named pipe (Windows):

1. **Address:** MBL reads the server's Tailscale address and name, and shows them under **Administration → Network & remote access → Remote access**.
2. **Certificate:** it can fetch a trusted certificate for that name, see [HTTPS](tls-certificates.md#mode-2-tailscale-https-tsnet).
3. **Sign-in (off by default):** with **Enable Tailscale identity sign-in**, the login page shows **Continue as … with Tailscale** to people on the tailnet, also through `tailscale serve`. MBL asks the local Tailscale service who has their address, so the identity cannot be made up. They get the MBL account whose username is their Tailscale sign-in name (often an email address), or a new ordinary account the first time. That includes people you have shared the machine with. Machines with a tag belong to nobody and cannot sign in this way.

On Windows, Tailscale stops when nobody is signed in to Windows, although MBL keeps running. **Keep Tailscale running** on the page changes that; it is the same as **Run unattended** in the Tailscale icon's **Preferences**.

If `tailscaled` listens on a socket of its own, set the environment variable `MBL_TAILSCALE_SOCKET` to its path for the MBL service.

### TVs

A TV at home needs no Tailscale: it is on the same network as the server. Give the app the server's ordinary address there, not the Tailscale one, which a device without Tailscale cannot open.

- **Your own TV somewhere else:** install Tailscale on it from Google Play, sign in by scanning the code with your phone, and give the MBL app the server's Tailscale address.
- **A TV where you cannot install it:** use [Tailscale Funnel](#tailscale-funnel).
- **Chromecast** fetches the film itself, so it cannot use a Tailscale address either. Cast at home with MBL open at its ordinary address.

## Where a request comes from

MBL sorts every request into one of three networks:

| Network | Addresses |
|---|---|
| Home (LAN) | This computer, `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, link-local addresses and private IPv6 addresses |
| Tailscale | `100.64.0.0/10` and `fd7a:115c:a1e0::/48` |
| Internet (WAN) | Everything else |

### Behind a reverse proxy

MBL reads `X-Forwarded-For` only from a proxy it trusts, and then takes the address the proxy
added (the rightmost one), never one the client wrote. A proxy on the same machine (Caddy,
nginx, Traefik on the host, `tailscale serve`) is trusted without setup. A proxy in a container
or on another machine must be listed. Until it is, every request it forwards (one that carries
`X-Forwarded-For`) counts as coming from the internet, so admin pages are closed through it and
admins need two-step sign-in, and the server log says once an hour which proxy address to add:

```toml
[server]
trusted_proxies = ["172.18.0.0/16"]   # e.g. the Docker network Traefik runs in
public_url = "https://mbl.example.com"
```

Set `public_url` too, so links in QR codes and emails use the public name.

### Administration from the internet

**Restrict administration to LAN and tailnet** is on from the start: everything that needs an administrator is then refused from the internet. If you turn it off, administrators can work from outside, but only accounts with [two-factor authentication](users.md#signing-in) can sign in as an administrator from there.

The [MCP server](mcp-ai-agents.md) is closed to the internet in the same way, with a setting of its own.

## Network diagnostics

**Administration → Network & remote access → Remote access → Run diagnostics** checks, in order:

| Check | What it does |
|---|---|
| Public address | Asks `api.ipify.org` which address the internet sees. This is the only outside service the diagnostic contacts, and only when an administrator runs it. |
| Router | Asks the router for its WAN address over UPnP (IGD `GetExternalIPAddress`). A WAN address in `100.64.0.0/10`, or one that differs from the public address, means CGNAT or double NAT: port forwarding on your router cannot work. If UPnP is off, compare the WAN address on the router's admin page yourself. |
| DNS | Resolves the certificate host names and the host in `server.public_url`, and compares them with the public address. A mismatch usually means the dynamic DNS client has not updated. |
| HTTPS port | Connects to the public address on the HTTPS port. From inside the home network this needs NAT loopback on the router; if it fails, test from mobile data before concluding that the forward is missing. |
| Port 80 | For Let's Encrypt certificates: renewal needs external port 80 forwarded to the server (port 8081, or through a reverse proxy). |
| Certificate | HTTPS on, certificate present and days left. A local-CA certificate works but must be installed on every device outside the home. |
| Tailscale | Whether Tailscale runs and the tailnet name of the server. |

The result says *Reachable from the internet* only when the HTTPS port actually answered on the public address. The same report is available to AI agents through the MCP tool `run_reachability_test`.

## Tailscale Funnel

Funnel makes MBL reachable from the internet at the machine's Tailscale address
(`https://<machine>.<tailnet>.ts.net`) with a real certificate, without a port forward or a
public IP. It works behind CGNAT. Traffic goes through Tailscale's relays, which limit bandwidth,
so it suits friends, phones and [friend accounts](friends.md) better than 4K films.

Turn it on under **Administration → Network & remote access → Remote access → Tailscale Funnel**. MBL adds one
entry to the machine's Tailscale Serve configuration (HTTPS port 443, or 8443/10000 if 443 is
taken by something else) that sends `/` to MBL, and removes only that entry when you turn it
off. The card says what is missing when it cannot:

- **MagicDNS** and **HTTPS certificates** must be on for the tailnet (admin console → DNS).
- The tailnet's access controls must give the machine the `funnel` attribute (`nodeAttrs`).
- On Linux MBL runs as the user `mbl`, which may not change Tailscale's settings until you run
  `sudo tailscale set --operator=mbl` once. On Windows the MBL service runs with the needed
  rights.

A new address can take up to 10 minutes before it works everywhere, and the very first visit is slow while Tailscale gets the certificate.

Requests through Funnel always count as **WAN**, whatever address they seem to come from: admin
pages stay closed to them, Tailscale sign-in is refused, and the WAN upload limit applies.

## Sharing the upload bandwidth

**WAN upload limit** on the same page is the most MBL sends to the internet in total, in Mbit/s (20 from the start, 0 for no limit). All streams to the internet share it.

When someone outside starts playing, MBL divides the limit by the number of streams to the internet and uses that, or at most 8 Mbit/s, as the highest quality for the new stream. Streams that are already running keep the quality they started with.

## HTTPS

For certificates, from MBL itself, Tailscale, Let's Encrypt or your own, see [HTTPS, TLS & Certificate Management](tls-certificates.md).
