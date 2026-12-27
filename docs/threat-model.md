# MBL Media Server — Threat Model & Security Architecture

This document defines the formal threat model, trust boundaries, asset classifications, and STRIDE risk mitigations for MBL.

---

## 1. System Overview & Trust Zones

MBL operates in a hybrid home/remote deployment model, interacting with web browsers, 10-foot TV clients, distributed hardware transcode workers, federated storage nodes, AI agents over MCP, and cloud metadata providers.

```mermaid
flowchart TB
    subgraph Untrusted_WAN [Untrusted Internet / WAN]
        RemoteClients[Remote Web / Mobile Clients]
        Attacker[Malicious Actors / Internet Probers]
    end

    subgraph Trusted_Network [Protected Network / Home LAN & Tailnet]
        LocalClients[Local TV / Browser Clients]
        WorkerNodes[Transcode Workers (GPU PCs)]
        StorageNodes[Federated Storage Nodes (NAS)]
        HAPlatform[Home Assistant / MQTT Broker]
    end

    subgraph MBL_Host [MBL Server Host Environment]
        ReverseProxy[Reverse Proxy / TLS Terminator]
        MBLCore[MBL Server Process (Tokio)]
        SQLite[(SQLite DB, stored secrets encrypted)]
        MediaStorage[Local Media Disks / Mounts]
        HailoNPU[Hailo-8 / Hailo-10H NPU (/dev/hailo0, /dev/h1x-0)]
    end

    subgraph AI_Ecosystem [AI Agents & MCP Ecosystem]
        ClaudeAgent[Claude / Hermes / Local LLMs]
        MCPServer[MBL MCP Server (/mcp, Streamable HTTP)]
    end

    RemoteClients -->|HTTPS / Tailnet| ReverseProxy
    Attacker -.->|Port Scanning / SSRF / Probing| ReverseProxy
    LocalClients -->|LAN HTTP/WS| MBLCore
    ReverseProxy --> MBLCore
    WorkerNodes <-->|Worker Token / HMAC Signed URLs| MBLCore
    StorageNodes <-->|Delta Sync / Smart Handover| MBLCore
    HAPlatform <-->|MQTT (TLS / User Auth)| MBLCore
    ClaudeAgent <-->|OAuth 2.1 PKCE / Scoped Token| MCPServer
    MCPServer --> MBLCore
    MBLCore --> SQLite
    MBLCore --> MediaStorage
    MBLCore --> HailoNPU
```

### Trust Zone Boundaries:
1. **Zone 0 (Host / Process):** MBL server process execution environment, filesystem data directory (`/var/lib/mbl` or `%ProgramData%\MBL\data`), and SQLite database files.
2. **Zone 1 (Trusted Local Network / Tailnet):** Authenticated LAN clients, Tailscale CGNAT IP addresses (`100.64.0.0/10`), registered transcode workers, and storage nodes.
3. **Zone 2 (Untrusted Internet / WAN):** External incoming connections through port-forwarding, reverse proxies, or public networks.
4. **Zone 3 (AI / MCP Boundary):** AI assistants and autonomous coding agents connecting via Model Context Protocol (Streamable HTTP or stdio).

---

## 2. Asset Classification & Sensitivity

| Asset | Sensitivity | Impact if Compromised | Protection Mechanism |
|---|---|---|---|
| **User Password Hashes** | High | Unauthorized account access | Argon2id with random salts (m=19456 KiB, t=2, p=1) |
| **Parental PINs** | High | Bypass of kids content rating restrictions | Argon2id hashing; 5 tries at once per profile, then 10 an hour |
| **TOTP Secrets** | High | 2FA bypass for WAN admin access | Encrypted in the database with AES-256-GCM, bound to the account; the key is in `secret.key` beside the database and in no backup |
| **Other stored secrets** (TLS private keys, the DuckDNS token, passwords, keys and tokens of mail, Trakt, Spotify, Frigate, USDB, OpenSubtitles, sign-in providers, friends' servers, nodes, webhooks and plugins) | High | Use of those services; reading HTTPS traffic | Encrypted like the TOTP secrets, bound to their place in the database |
| **API & Worker Tokens** | High | Unauthorized API / MCP execution | SHA-256 token hashing; plaintext shown once upon minting |
| **Media Files on Disk** | Medium | Data theft or unauthorized file deletion | Strict canonical root path-traversal validation, sandboxing |
| **Database Records (WAL)** | High | Corruption, loss of metadata/watch state | Atomic transactions, foreign key cascades, automatic backups |
| **MCP Tool Capabilities** | High | Unauthorized administrative server mutations | Scoped permissions (`read`, `library`, `admin`), `dry_run` & `confirm` flags |

---

## 3. STRIDE Threat Analysis & Mitigations

### 3.1 Spoofing (Identity & Origin)
* **Tailscale Identity Spoofing:**
  - *Threat:* Malicious WAN client sets `Tailscale-User-Login` or similar headers to bypass authentication.
  - *Mitigation:* Strict loopback check. Header-based Tailscale authentication is rejected unless the request comes from a loopback address, where Tailscale Serve connects from, and requests through Tailscale Funnel are always refused. Without the headers the peer address is looked up with Tailscale's LocalAPI.
* **X-Forwarded-For IP Spoofing:**
  - *Threat:* Remote attacker spoofing `X-Forwarded-For: 192.168.1.5` to get past `admin_lan_only`.
  - *Mitigation:* The rightmost untrusted IP is used unless the immediate peer IP matches configured `trusted_proxies`.
* **Worker & Node Impersonation:**
  - *Threat:* Rogue device on LAN joining as a GPU transcode worker.
  - *Mitigation:* One-time pairing codes (`W-XXXX-XXXX`, 40 random bits) that expire after 15 minutes. A paired worker or node gets a random token of its own, stored as a SHA-256 hash. There is no mutual TLS: the connection is as protected as the address the worker was given (`http://` or `https://`), so workers belong on the home network or a tailnet.

### 3.2 Tampering
* **Media Stream URL Tampering:**
  - *Threat:* Manipulating part IDs or parameters to stream arbitrary host files.
  - *Mitigation:* Signed HMAC-SHA256 source tokens (`WorkerSourceTokenClaims`) bound to one worker and one `part_id`, valid for 12 hours so that a long film can be converted. Links for players are bound to an account and a `part_id` and last 6 hours. The signing key is made anew at every start and never stored.
* **Database Injection (SQLi):**
  - *Threat:* Injecting malicious SQL in search queries or metadata fields.
  - *Mitigation:* Values are always bound as parameters through `sqlx`. Some statements are put together from parts (filters, sorting), but only from fixed text in the code. FTS5 search queries use structured MATCH parameters.

### 3.3 Repudiation
* **Admin & MCP Audit Logging:**
  - *Threat:* Malicious or runaway AI agent performing deletions without traceability.
  - *Mitigation:* Comprehensive `mcp_audit` log recording timestamp, actor, token ID, client name, tool name, sanitized arguments, execution outcome, and duration. 90-day retention with automatic pruning.
* **Webhook Signatures:**
  - *Threat:* Forged webhook requests triggering unintended smart home actions.
  - *Mitigation:* HMAC-SHA256 signature of the request body in the `X-MBL-Signature` header, when the webhook has a secret.

### 3.4 Information Disclosure
* **Path Traversal outside Library Roots:**
  - *Threat:* Exploiting `/api/v1/stream/direct/{partId}`, `/api/v1/images/*`, or `/api/v1/system/browse` to read `/etc/shadow` or `C:\Windows`.
  - *Mitigation:* Component-wise canonicalization check (`verify_under_library_roots` in `mbl-service`). Every resolved file path must start with a registered library root path. Directory browsing (`/system/browse`) requires admin credentials and normalizes symlinks.
* **Timing Attacks:**
  - *Threat:* Side-channel timing analysis on API tokens or password verification.
  - *Mitigation:* Signatures are compared in constant time (`constant_time_eq` in `mbl-auth`), passwords and PINs through Argon2id. Tokens are looked up by their SHA-256 hash.
* **Existence Leakage via 404 vs 403:**
  - *Threat:* Unprivileged user probing item IDs to discover titles in restricted adult or personal libraries.
  - *Mitigation:* REST API returns `404 Not Found` (rather than `403 Forbidden`) whenever an item exists but is outside the caller's permitted library ACL.

### 3.5 Denial of Service (DoS)
* **XML Entity Expansion & Quadratic Blowup (Billion Laughs):**
  - *Threat:* Malicious XMLTV or NFO files exhausting server memory.
  - *Mitigation:* `quick-xml` streaming parser without external DTD/entity expansion. Hard limits on payload size (50 MB for XMLTV, 1 MB for NFO).
* **Transcode Resource Exhaustion:**
  - *Threat:* Multiple concurrent 4K transcodes overwhelming Pi 5 CPU or GPU RAM.
  - *Mitigation:* Max concurrency caps (`max_sessions`), ahead-throttling that pauses FFmpeg (SIGSTOP/SIGCONT, suspended threads on Windows), automatic 60-second inactivity timeouts killing orphaned FFmpeg processes, and disk quota enforcement.
* **Brute-Force & API Rate Limiting:**
  - *Threat:* Credential stuffing against `/api/v1/auth/login` or flooding MCP endpoints.
  - *Mitigation:* Rate limiter (5 sign-in attempts a minute per address and per username, successful ones included, with `Retry-After`; MCP token rate limiting at 120 calls/min and expensive operations capped at 2/min).

### 3.6 Elevation of Privilege
* **MCP Scope Escalation:**
  - *Threat:* Token minted with `read` scope attempting to call `scan_library`, `delete_user`, or `create_webhook`.
  - *Mitigation:* Two-tier authorization check: (1) Caller scope verification in MCP layer (`caller.require(Scope::Library)`), and (2) Actor authorization check in the underlying service layer.
* **Parental Control PIN Bypass:**
  - *Threat:* Child profile attempting to remove rating ceilings or switch to admin profile.
  - *Mitigation:* Switching ends the current session, so going back to a full account takes its password, or its PIN when an administrator has set one. Administrators always use the password. PINs are checked on the server before a session is made.

### 3.7 What is not protected
* **The data folder.** Whoever can read all of it has the database and `secret.key`, and so every stored secret. On Linux the files belong to the `mbl` account; on Windows the folder is closed to ordinary accounts. Encrypt the disk if the computer may be stolen.
* **Backups.** They hold password hashes, what people have watched, and the stored secrets in encrypted form (backups made by 3.3.0 and older: as plain text). Addresses with a key in them, such as a webhook's or a channel list's, and what plugins store themselves are plain text. Keep backups as safe as the server.
* **Plain HTTP at home.** Without HTTPS, passwords and sessions can be read by others on the same network.

---

## 4. Security Verification Checklist

- [x] Path traversal integration tests in test suites (`tests/stream.rs`, unit tests in `mbl-service`).
- [x] `Origin` is checked on `/mcp`, on WebSockets and on every change made with the session cookie.
- [x] Constant-time comparison of signatures and credentials.
- [x] Zero network calls to third-party telemetry or cloud services without explicit user configuration.
- [x] The security tests run in CI with the others.
