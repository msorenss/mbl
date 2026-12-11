# Security audit, 2026-12-10 (v2.3.0)

Read-only review of the server (`crates/`), the web app (`web/src`) and the plugins, at
`96eb2b4` (v2.3.0). Areas: who can reach each REST route, sign-in and sessions,
authorization on media and the Jellyfin layer, SQL, processes, file paths, outbound
requests (SSRF), HTML injection in the web app, secrets in responses, dependencies.
Nothing was changed during the review.

**Status:** all five findings are fixed on `claude/bugfix-2.3.1` (see the CHANGELOG's
Security section). Finding 1 was fixed by reading `X-Forwarded-For` from the right and adding
`[server] trusted_proxies`; loopback stays trusted, since a local proxy appends the real
address and that is the one now used.

## Findings

### 1. High (with a reverse proxy): the client's network can be faked or is misread

`ClientNetwork` (`crates/mbl-api/src/extract.rs`) calls
`mbl_remote::resolve_client_ip(peer, X-Forwarded-For, &[])`
(`crates/mbl-remote/src/network.rs:173`). The list of trusted proxies is always empty,
and a loopback peer is always trusted:

- **Proxy on the same host (Caddy, nginx, Traefik on the host, Tailscale Serve/Funnel):**
  the leftmost address in `X-Forwarded-For` wins. Proxies append the real address on the
  right, so a client on the internet that sends `X-Forwarded-For: 192.168.1.10` is
  classified as LAN.
- **Proxy in a container (e.g. Traefik on a Docker bridge, peer `172.18.0.1`):** the
  header is ignored and the peer is a private address, so every internet client is LAN.

What depends on it: the admin LAN/tailnet guard (`AdminUser`), the rule that admins
signing in from the internet need TOTP (`login_explained(.., net.is_wan())`, also in the
Jellyfin sign-in), WAN bandwidth limits and the network shown in statistics.

Direct exposure without a proxy is not affected (the header is ignored for non-loopback
peers). Fix: a `trusted_proxies` setting (addresses/CIDRs, empty by default); trust the
header only from those peers and take the rightmost address that is not a trusted proxy;
stop trusting loopback by default, or document that a local proxy must be listed.

### 2. Medium: worker and storage-node pairing codes can be guessed

`POST /api/v1/workers/pair` and the node pairing route are public and take a 6-digit code
(`W-000000`…, valid 15 minutes) with no attempt limit (`WorkerService::pair_worker`,
`m8::consume_worker_pairing_code`). While an admin has a code open, 10⁶ guesses pair an
attacker's worker or node. A worker receives transcode jobs with signed source URLs (reads
media) and uploads the segments viewers are served; a node adds libraries. The code is
also read and deleted in two statements, so two requests can use one code.

Fix: the login limiter (or a dedicated one) per IP on both routes, a code of at least
8 random characters, and `DELETE … RETURNING` to consume it atomically.

### 3. Medium (mitigated by the packaged service): Hailo bridge built in `/tmp`

`ensure_infer_bridge_loaded` (`crates/mbl-hailo/src/runtime.rs:951`) loads
`/tmp/mbl_hailo_infer_bridge_v6.so` with `dlopen` if it exists, and otherwise writes the
C++ source to a fixed `/tmp` path and compiles it there. Another local account can place
its own `.so` (code runs as the MBL user) or a symlink at the `.cpp` path (MBL overwrites
the target). `mbl.service` has `PrivateTmp=true`, which closes this for the deb install;
it stays open when MBL runs otherwise (development, Docker without a private `/tmp`,
manual starts).

Fix: build into a directory owned by MBL (e.g. `<data>/cache/hailo/`, mode 0700), write
with `create_new`, and check owner and mode before loading.

### 4. Low: the TMDB key is sent back to admins

`GET /api/v1/system/settings` and the PATCH response include `tmdbApiKey`
(`crates/mbl-api/src/routes/system.rs:375`, `:628`). Every other key (OpenSubtitles, SMTP,
MDBList, Trakt, the assistant) is write-only. Fix: return only whether it is set.

### 5. Low: anyone can make MBL call GitHub's API

`GET /api/v1/system/update?force=true` needs no sign-in and skips the 15-minute cache, so
repeated calls use up GitHub's unauthenticated limit (60 an hour per address) and the
update check stops working. Fix: honour `force` only for admins.

## Checked and found sound

- Passwords: Argon2id; sessions and API tokens 32 random bytes, stored as hashes; session
  cookie `HttpOnly; SameSite=Lax`, `Secure` over HTTPS; login limiter on the web and
  Jellyfin sign-in; first-run setup is atomic.
- Media access: `StreamService::resolve_part` checks library access, age rating and the
  library roots for every stream, including the Jellyfin layer's `MediaSourceId` and
  direct downloads; `/api/v1/stats` limits members to their own plays.
- SQL: values are bound; the dynamic parts (`ORDER BY`, statistics filters) come from
  enums or constants.
- Processes: no shell; FFmpeg gets arguments, recordings use a protocol whitelist.
- Paths: worker uploads accept only `init.mp4`, `ffmpeg.m3u8`, `<n>.m4s` in known
  renditions; subtitle file names use a checked language code; deletion verifies library
  roots.
- Outbound requests: online sources and plugins go through the public-address check;
  addresses that admins enter (Arr, Ollama, webhooks, linked servers) are admin-only.
- Web app: no `innerHTML`/`eval`; external links are checked for `https`/`http`
  (`safeRatingUrl`, `webUrl`) or come from the server's public-address check.
- Dependencies: `cargo deny` clean (lettre 0.11.26; zvariant notices ignored with reason).

Not covered: fuzzing, a running penetration test, the Android/Windows clients, the
WASM plugin sandbox beyond its limits, and denial of service in general.
