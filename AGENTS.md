# AGENTS.md — Agent Handoff, Environment Guide & Work Log
This document lives at the repository root so every AI agent, contributor, and automation tool can find the current status, environment-specific rules, architectural decisions, and handoff notes quickly.

---
## 1. Current status (quick overview)
- Latest release: `v2.6.0` (2026-12-13; single sign-on with OpenID Connect). Every release has 16 packages + SHA256SUMS on https://github.com/msorenss/mbl/releases, and the signed APT repository on GitHub Pages serves the three newest. The history per release is in [CHANGELOG.md](CHANGELOG.md).
- Open work: [docs/backlog.md](docs/backlog.md) is the one list (sections 1–7, then *Planned for 3.0*). Older plans are in [docs/archive/](docs/archive/README.md).
- Code quality: [docs/audits/2026-12-14-code-quality.md](docs/audits/2026-12-14-code-quality.md) (structure debts and a suggested order); security: [docs/audits/2026-12-10-security-audit.md](docs/audits/2026-12-10-security-audit.md).
- Native clients (Android, Android TV, Wear OS, the Windows app, Quest) live in the separate MBL-Android repository.
- Cast: MBL's own receiver `4D0903C0` is the default; device profiles P1–P4 ([plan](docs/plans/cast-device-profiles.md)); see the Cast pitfalls in §5 before changing anything there.
- AI: built-in assistant, co-watching companion, Piper voices, Whisper and VLMs on the Hailo-10H, or Ollama/ONNX/whisper.cpp without an NPU.
- Documentation is English throughout; the handbook is in `docs/book/src`.
- Completed milestones:
  - M0: Foundations (workspace, CI, configuration, SQLite, synthetic test media)
  - M1: Library Core (scanner, parser, ffprobe, TMDB/NFO metadata, images, FTS5, WebSocket events, OpenAPI)
  - M2: Playback MVP & MCP v0 (direct play, HLS fMP4 transcoding, subtitles, watch state, MCP server with scoped API tokens and audit logging, web MVP)
  - M3: Modern UI v1 (design tokens, four themes + accents, component library, responsive desktop/mobile/TV navigation, command palette, i18n, bundle budget)
  - M4: Hardware Acceleration (`mbl-hwaccel`, platform fingerprinting, FFmpeg probing, self-test in `0003_hw_capabilities.sql`, VAAPI/QSV/NVENC/Pi V4L2/DRM/Windows D3D11/AMF, fallback chains, HDR tone mapping, ABR ladder, HEVC/AV1 remote preference, Hailo-8/10H NPU cooperative `VDevice` sharing, admin hardware UI, MCP hardware tools)
  - M5: Pi 5 excellence + TV client & media intelligence (thermal/voltage protection, platform standards, tmpfs transcoding, optimized pre-transcoded versions with automatic DirectPlay for incompatible clients, trickplay JPEG sprites, intro and credits detection with markers in `PlaybackResponse`, `mbl-tv` 10-foot client with spatial navigation/CEC/gamepad/frequency matching, OS image `pi-gen` and APT repo, Hailo-8/10H NPU multimodal scene search, tagging, and spoiler-free recaps with `hailo-ollama`)
  - M6: Users, sharing, remote access, Windows (per-user library ACLs, managed profiles with parent PIN and age ceilings, time-limited invite links, TOTP 2FA, network classification and trusted proxying, fair WAN bandwidth sharing, `mbl-remote` Tailscale LocalAPI client with spoofing protection, CGNAT diagnostics, admin LAN/tailnet guard, Windows service/tray/WiX MSI packaging, multi-arch Docker and nvidia/vaapi/tailscale-compose, MCP mutation framework with `dry_run`, `confirm`, and elicitation, 15 new MCP tools to 42 admin tools, OAuth 2.1 PKCE and dynamic client registration for MCP)
  - M7: Media breadth (music scanning with `lofty` and MusicBrainz, EBU R128 loudness analysis and progressive audio transcoding, OpenSubsonic `/rest/*` compatibility, photo EXIF and timeline, collections and playlists, metadata field locking, OpenSubtitles download, DLNA UPnP SSDP and ContentDirectory, PlayerRegistry and remote control, webhooks with HMAC-SHA256, Home Assistant MQTT discovery and telemetry, AI Watch Companion co-watching with live dialog cues and reactions, Subtitle Auto-Sync `mbl-subsync`, Scene X-Ray, spoiler-free recaps with strict watch-history filtering, Movie Night Matchmaker swipe sessions, built-in media requests with Radarr/Sonarr bridging and hardlink storage analysis, 20 new MCP tools to 62 total with 100% OpenAPI parity, and a complete WiX MSI installer for Windows)
  - M8: Distributed nodes (transcode workers and remote library storage nodes, worker protocol specification and typed `WorkerJobSpec`, HMAC-signed source range URLs, segment `PUT` uploads to session directories, Wake-on-LAN magic packets, seamless local fallback on worker failure, Windows worker tray with pause-while-gaming GPU protection, admin worker and node dashboard in SolidJS, 5 new MCP tools to 67 admin tools with 100% OpenAPI parity, `mbl-node` federated storage node with delta catalog sync, and Smart Handover for LAN direct play vs WAN relay)
  - M9: Live TV, channels and online streaming plugins (HDHomeRun UDP discovery and lineup sync, M3U and streaming XMLTV parsing with `quick-xml`, 2-axis virtual EPG grid, live playback engine with concurrency limits, DVR scheduling with series rules, margin handling and conflict resolution, 5 new MCP tools to 72 admin tools with 100% OpenAPI parity, plugin architecture for online media with YouTube, Spotify, and WebDrama support, virtual 24/7 channels with zero-CPU playhead calculations, and a full 4-tab Live TV SolidJS UI)
  - M10: Hardening → v1.0.0 (formal STRIDE threat model, hardening for webhooks/DoS/traversal, fuzzing suite with libFuzzer targets and property tests, performance and SLA report in `docs/benchmarks.md`, complete mdBook documentation site in `docs/book/`, migration tools for Plex and Jellyfin history and watch state, full 5-language translations [en, sv, de, fr, es] with WCAG 2.2 AA accessibility, separate release builds for `mbl-worker` and `mbl-node` with systemd services and standalone Windows packages, and MCP eval scenarios and runner with 74 admin tools and 100% parity)

---
## 2. Repository documents
| File | Purpose |
|---|---|
| [`AGENTS.md`](AGENTS.md) | This file. Handoff log, environment-specific rules, and quick status for agents. Update whenever work is completed. |
| [`IMPLEMENTATION.md`](IMPLEMENTATION.md) | Milestone checklist (`M0`–`M11+`) with `[x]`/`[ ]` tracking, acceptance criteria, and the detailed progress log (§9). |
| [`PLAN.md`](PLAN.md) | Full architecture and product plan. |
| [`CHANGELOG.md`](CHANGELOG.md) | User-visible changes per release (`v0.1.0`, `v0.2.0`, `v0.3.0`, `v0.4.0`, ...). |
| [`docs/backlog.md`](docs/backlog.md) | The plan to 2.0: the one list of open features and checks. Remove items when done. |
| [`docs/archive/`](docs/archive/README.md) | Finished plans and old feature lists, kept as history. |
| [`docs/adr/`](docs/adr/) | Architecture Decision Records (for example `0005-tv-ui-stack.md`, `0006-hailo-npu-resource-sharing.md`). |
| [`docs/openapi.json`](docs/openapi.json) | Generated OpenAPI 3.1 schema (verified with `cargo xtask openapi-check`). |
| [`docs/worker-protocol.md`](docs/worker-protocol.md) | Protocol specification for distributed transcode workers and federated storage nodes. |

---
## 3. Critical environment and machine rules
1. Hardware on the development machine:
  - The machine is a **Raspberry Pi 5 (ARM64, Linux)** with a **Hailo-10H NPU** (`/dev/hailo0`) where other co-tenants such as Frigate in Docker may run concurrently.
  - The Hailo PCIe driver `hailo1x_pci` (device `/dev/h1x-0`) is registered in DKMS since 2026-12-05, so it is rebuilt on kernel updates. If `/dev/h1x-0` is missing after a kernel update (the Hailo tests then fail), check `dkms status`; the user's step-by-step guide is `~/HAILO_DRIVER_FIX_GUIDE.txt` (sudo steps go in a terminal tab).
2. Limited disk space on `/` (`~15–18 GB` free):
  - Full debug symbols for all test binaries in `target/` can fill the SD card (`No space left on device`).
  - Always use the following flags when running `cargo nextest` or `cargo test`:
    ```bash
    CARGO_INCREMENTAL=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0 XDG_RUNTIME_DIR=/tmp CI=1 NO_PROXY=127.0.0.1,localhost no_proxy=127.0.0.1,localhost cargo nextest run --workspace --no-tests=pass
    ```
  - This keeps `target/` around ~1.5 GB instead of >18 GB. If disk space becomes tight, run `cargo clean`.
3. Test workflow (avoid long recompiles after every step):
  - Because the full test suite takes time on the Pi 5, implement the full milestone or a coherent group of tasks, keep the code compiling with fast `cargo clippy`, and run the full verification pass once the milestone is ready.
4. Environment variables for frontend and tests:
  - Always set `XDG_RUNTIME_DIR=/tmp` for `just web-check` and `pnpm` commands:
    ```bash
    XDG_RUNTIME_DIR=/tmp just web-check
    ```
  - Set `NO_PROXY=127.0.0.1,localhost no_proxy=127.0.0.1,localhost` around integration tests so local HTTP/MCP calls are not captured by a system proxy.
5. OpenAPI and design tokens:
  - If you change or add REST endpoints in `crates/mbl-api`:
    1. Register the path and schemas in `crates/mbl-api/src/openapi.rs`.
    2. Regenerate `docs/openapi.json`: `cargo run -p mbl-server -- openapi > docs/openapi.json`
    3. Regenerate the TypeScript types: `XDG_RUNTIME_DIR=/tmp pnpm -C web gen:api`
    4. Verify with `cargo xtask openapi-check`.
6. MCP parity and snapshots (`crates/mbl-mcp`):
  - Every new capability should either be exposed as an MCP tool under `crates/mbl-mcp/src/tools/` or documented in `crates/mbl-mcp/EXCLUSIONS.toml`.
  - When MCP tools are added, the counts in `crates/mbl-mcp/tests/tools_list.rs` and `crates/mbl-server/tests/mcp.rs`, plus snapshots in `crates/mbl-mcp/tests/snapshots/`, must be updated.

---
## 4. Release checklist at milestone completion
When a milestone is complete and the relevant checks are green:

1. Update the task checkboxes `[x]` and add a summary entry in `IMPLEMENTATION.md` (§9 Progress Log).
2. Commit the milestone implementation with `git commit -s -m "feat(...): M<N> ..."`.
3. Prepare the release commit (`release: v0.<X>.0`):
  - `Cargo.toml` (`[workspace.package] version = "0.<X>.0"`)
  - `CHANGELOG.md` (new section `## [0.<X>.0] - YYYY-MM-DD`)
  - `README.md` (update `## Status`)
  - `packaging/windows/README.txt` (update version number)
  - `.github/workflows/release.yml` (update fallback tag)
  - `docs/openapi.json` (update the `"version": "0.<X>.0"` entry)
  - Run `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 cargo xtask openapi-check` (this also updates `Cargo.lock`).
4. Commit with `git commit -s -m "release: v0.<X>.0"` and tag it with `git tag v0.<X>.0`.
5. Update the session and handoff log below.

---
## 5. Known pitfalls (read before changing these areas)
Collected from the handoff log; the full history is in [docs/archive/agents-log-2026.md](docs/archive/agents-log-2026.md).

**Cast (Chromecast, Nest Hub) — took weeks to get right; change carefully and test on a real receiver.**
- Physical results are per device: *Bedroom TV* is a Chromecast with Google TV, *Bedroom display* a Nest Hub. Passing on one does not verify the other. The checkpoints are in [docs/audits/cast-runbook.md](docs/audits/cast-runbook.md); the receiver and its probes in [docs/cast-receiver.md](docs/cast-receiver.md).
- An HLS playlist without `#EXT-X-ENDLIST` is treated as *live* by the receiver's player, which jumps to the live edge and stalls after a segment. Cast gets a VOD playlist, or FFmpeg's real EVENT timeline only for copied video (`hls_generated_timeline`).
- Copied video splits only on the source's keyframes: segments can be 7–9 s. The announced `#EXT-X-TARGETDURATION` and `EXTINF` must match the real fragments, or the receiver stalls. Guessed six-second grids broke Cast.
- MBL's HLS is fragmented MP4: `MediaInfo` must set `hlsSegmentFormat`/`hlsVideoSegmentFormat` to FMP4 (the SDK's default is TS). Set `streamType` BUFFERED and the real `duration`.
- Sidecar subtitle tracks in `mediaInfo.tracks` stalled HLS on the Default Media Receiver: send at most 8, and only when a subtitle is chosen. Subtitle style goes as `textTrackStyle`.
- Segments and playlists need `Content-Length` and `Accept-Ranges`, CORS for the receiver's origin, and a `?token=` in segment URLs (receivers cannot send headers).
- `startMs` must be an integer (the sender once sent `303693.649` and the server refused). Small start offsets (< 2 s) are clamped to 0.
- The receiver must reach the media URL: a loopback or HTTPS-with-own-CA address fails. Use a LAN address or `server.public_url`; HTTPS LAN IPs are rewritten to HTTP for the receiver.
- Copied video and re-encoded audio must start together on resume (`-noaccurate_seek` before `-ss`), and the audio must follow the profile's channel limit (stereo for Chromecast).
- On the Pi (no GPU encoder) Cast encodes at most 720p; two Cast levels need GPU headroom and two free encode slots.
- LOAD can be accepted while the receiver stays idle: wait for the right loaded media before closing the local session, and end the attempt after 30 s without it.
- Every Cast step is recorded in `castDiagnostics` (memory only, redacted; *Copy Cast log* in the player's statistics). Add a record when you add a failure path; never swallow an error there.

**Build and environment**
- Never edit files under `crates/mbl-db/migrations/`: a changed checksum stops existing databases from starting (a bulk `sed` once hit migration 0025).
- `pkill -f <pattern>` kills the shell running it; stop test servers by PID.
- Debug symbols fill the SD card: always use the flags in §3 item 2; `cargo clean` when `/` gets tight.
- Building in a tmpfs `target/` crashed the Pi (RAM); build on disk.
- The SD card stalls under Frigate's recordings (seconds-long settings reads): transcoding goes to `/run/mbl/transcode`, settings are cached in `Db`.
- A new route needs a unique `operation_id`: the generated TypeScript types merge equal names (OIDC's `start` broke the player's types).
- Test files with helper functions need `#![allow(clippy::unwrap_used)]`; clippy only allows `unwrap` inside `#[test]` functions.

**Code structure**
- Routes (`mbl-api`) and MCP tools (`mbl-mcp`) call `Services` only, never `mbl_db` repositories or SQL: access rules (libraries, age limits, admin) live in the service, so a new route cannot forget them. Taking `mbl_db` types as DTOs is fine. What is left: settings-only admin routes (`routes/tls.rs`, `routes/system.rs`) and the job queue reads in MCP.
- `mbl-service` is grouped in folders (`accounts`, `catalog`, `streaming`, `integrations`, `ai`, `tv`, `addons`, `server`); `lib.rs` re-exports every module at its flat path (`mbl_service::trakt`), so new code may use either.
- MCP tools: one function per tool; `execute` only dispatches. Read required arguments with `tools::required_str`/`required_i64`.

**Hailo NPU**
- HailoRT 5.x has no multi-process service; every process is a client of `hailort_server` on the board and each connection takes DMA channels. MBL releases sessions when idle so Frigate keeps working; never hold them.
- A locked-up board (`HAILO_TIMEOUT` even for `fw-control identify`) needs a reboot; the hardware tests fail until then.
- Upgrading HailoRT waits for the Frigate image; Qwen3-VL 4B does not fit next to Frigate.

**Logging**
- Fields logged as `%value` reach `Visit::record_debug`, not `record_str`; the web log only keeps allowed fields from both.

## 6. Session and handoff log
> Entries before release 2.0.0 are in [docs/archive/agents-log-2026.md](docs/archive/agents-log-2026.md).

### 2026-12-14 — Audit steps 4–7 (branch `claude/audit-refactor`, not pushed)
- The user asked to follow the audit's suggested order through step 7, one commit per part, and no release until the audit is done. Details and what is left: the *Done* section of `docs/audits/2026-12-14-code-quality.md`.
- `playback.rs`: `HlsRequest` and pure HLS-plan helpers (`hls_plan_tests`). MCP: one function per tool. `Player.tsx`: statistics, Up next, still-watching, sleep guard, TV tracks in `components/player/`. `mbl-service` in folders with re-exports at the old paths. `JellyfinService` and other reads moved behind services (rule under *Code structure*). Web `Stack`/`Row`/`Field` in `components/ui/Layout.tsx`.
- `just web-check` needs `pnpm`, which is not installed here; run the four package scripts with `npx` from `web/` instead.
- Blocking file I/O (finding 6), the user's next choice: `session.rs` and six `mbl-service` paths moved to `spawn_blocking`/`tokio::fs`; `crates/mbl-transcode/clippy.toml` forbids `std::fs` there (it repeats the root file's settings, since clippy reads only the nearest file).
- Finding 3 next: `LiveTv.tsx` is a shell plus `pages/livetv/` (one file per tab); `Player.tsx` lost watch-together, night audio and the hls.js setup to `components/player/`. Session, `onMount` and Cast stay in `Player.tsx` until that code next changes (needs a Cast test on the TV).
- Left in the audit after this: the long functions `scan_folders`, `subsonic_handler` and `PlaybackService::start` (2); tests for `mbl-books` parsers and a nightly fuzz job (12); the smaller notes (casts, `mbl-plugin-api` crate, dead code). Optional: orphaned translations in `i18n-extract` (10). Then the release.

### 2026-12-14 — `mbl-db` repositories by subject instead of milestone
- From the code-quality audit (finding 1). `repo/m5`–`m10` are gone; their 207 items moved unchanged into 25 modules named after what they store: `access`, `invites`, `oauth`, `remote_policy` (was m6); `collections`, `playlists`, `field_locks`, `tracks`, `photos`, `webhooks`, `media_requests`, `matchmaker`, `subsonic` (m7); `markers`, `trickplay`, `optimization`, `quick_connect`, `scene_embeddings` (m5); `workers`, `nodes` (m8); `livetv`, `recordings`, `virtual_channels`, `plugin_configs` (m9); `history_import` (m10). Each has a one-line `//!` saying which tables it owns.
- Only paths changed: the 53 calling files were rewritten by script, no SQL or behaviour changed (all these queries are runtime queries, so `.sqlx` is unaffected). `actor_for_user` is now `repo::access::actor_for_user`.
- Next from the audit: split `mbl-service` into folders by subject, then the long functions in `players.rs` and `playback.rs`.
> Agent instruction: add a new section at the top of this log when a task or milestone is completed. Describe what was done, which files/crates changed, any pitfalls solved, and what the next agent should take on next.

### 2026-12-12 — Release v2.5.0: friend accounts, Tailscale Funnel, Wear controls
- The user: "vänkonton och Tailscale funnel … och wear kontroller? För 2.5.0", one commit per feature, plus the sign-in fix `71d02b5` (empty red alert on Sign in a device; password form visible under the QR code). Branch `claude/release-2.5`.
- Friends (`8a5510c`): migration 0044 (`friends` on the sharing server, `friend_servers` on the friend's own), `mbl-db::repo::friends`, `mbl-service::friends::FriendService`, routes `/api/v1/friends/*` (accept is rate-limited like sign-in; sign-in/redeem/leave are token- or code-bound). Server A makes a local user from an ordinary invite (random unknown password) and hands server B a token once; **Open** trades it for a 2-minute one-time code, the browser redeems it at `/friend-sign-in#code` and gets a session cookie. Web: friend link in Invites, `FriendsAdmin` (Users), `FriendServers` (Account → Servers), `FriendPages`. Handbook `friends.md`. Test `tests/friends.rs` with two real servers.
- Funnel (`87b9a85`): `mbl-remote::funnel` (pure add/remove of MBL's Serve entry on 443, else 8443/10000; other entries kept), `TailscaleClient::serve_config`/`set_serve_config` (ETag + `If-Match`)/`self_capabilities`; `RemoteService::funnel_status`/`set_funnel`; `GET/PUT /api/v1/system/funnel` (MCP exclusion). The header `Tailscale-Funnel-Request` forces WAN in `ClientNetwork` and MCP and refuses Tailscale sign-in. Web `TailscaleFunnel.tsx` on Network → Remote access. On Linux the LocalAPI needs `sudo tailscale set --operator=mbl`. Not tried against a real tailnet.
- Wear (MBL-Android `8317775`, branch `claude/wear-seek`, worktree `/home/marcus/MBL-Android-wear`): `VideoSessionService` keeps previous/next for the platform session and `SkipsAsSeeks` (ForwardingPlayer) turns them into 5 s / 15 s seeks, with changed commands forwarded to listeners. Not compiled here (no JDK); CI builds it.
- Verified: workspace nextest 879/879 (1 skipped), web 477, Clippy, OpenAPI, MCP parity, i18n coverage.

### 2026-12-12 — Release v2.4.1
- The user: CI and release for the Home Assistant fix too ("2.4.1 kanske"). `f0659f2` (HA players as MQTT devices; unlisted proxies count as WAN) was only on `claude/bugfix-2.3.1`; cherry-picked onto `claude/release-2.4.1` from main (AGENTS/uiPhrases conflicts: both kept), CHANGELOG notes moved from 2.3.1 into a new 2.4.1 section. After CI is green and the PR is merged, the tag `v2.4.1` is pushed on the merge commit.

### 2026-12-12 — Release v2.4.0
- `release: v2.4.0` on `claude/syncplay-media` (PR #19) at the user's request ("Kör pr tack. Och när den är färdig ci och release"): watch together, audiobooks, books and comics, music radio/mixes/crossfade, automatic quality. After CI is green and the PR is merged, the tag `v2.4.0` is pushed on the merge commit; then check the release workflow (16 packages + SHA256SUMS) and the APT repository on Pages. The Home Assistant MQTT fix `f0659f2` (branch `claude/bugfix-2.3.1`) is still not on main.

### 2026-12-12 — 3.0 items 2 and 3: watch together, audiobooks, books and comics, music radio; automatic quality
- The user: "1 och 2 kan vi börja bygga" (synced group watching; more media types), later also "go through automatic quality, also on Cast" and "Wear OS media controls on the list" (backlog §3.0 has it). Branch `claude/syncplay-media` (worktree `.claude/worktrees/syncplay-media`). Plan and status: [docs/plans/watch-together-and-media-types.md](docs/plans/watch-together-and-media-types.md).
- Watch together: `mbl-service::syncplay` (groups in memory, ≤ 64 groups/16 members/500 titles, state waiting/paused/playing with a position at server time, ready/buffering waits 8/15 s, members not ready become lagging, start at now + 500 ms, title check per member through `ItemService::get`), `app.rs` ticks it every 500 ms. Routes `/api/v1/syncplay/groups…` + WebSocket `…/socket?memberId=` (bearer in `Sec-WebSocket-Protocol`). Web `utils/syncPlay.ts` (clock sync by the lowest-RTT ping, `driftAction`: > 1 s seek, 0.12–1 s rate 1.05/0.95), Player group controller, `WatchTogetherBar`, `WatchTogetherButton`, `/together`.
- Books: new crate `mbl-books` (EPUB OPF/NCX/nav over quick-xml 0.42, which is `str`-based; CBZ + ComicInfo; PDF `/Count` incl. object streams; `resolve_href` keeps paths inside the archive). Scanner: `book.rs` turns `mbl_books::inspect` into a `MediaInfo` (tag `mbl.book`), `write_book`/`write_audiobook` (authors/narrators/series as tags, cover via `zip:<archive><TAB><entry>` or `file:`); book/audiobook libraries queue `artwork.fetch` instead of TMDB matching. `mbl-images` reads `zip:` sources. Migration 0042 `reading_progress`, `mbl-db::repo::books`, `mbl-service::books`, routes `/api/v1/books/…` (EPUB resources with `script-src 'none'`), `ItemDetail.authors/narrators/series`, `next-episode` for audiobooks (`audiobook_parts_in_order`). Web `BookDetail`, `pages/Reader.tsx`, `ContinueReadingRow`, speed per book (`PlayRequest.speedKey`).
- Automatic quality: `web/src/utils/autoQuality.ts` (`StallWatch`, `lowerCap`); the Player steps down after 3 stalls in 90 s or one ≥ 8 s when hls.js has no lower level, also from the Cast receiver's buffering; `PlaybackResponse.streamBitrate`. Server: `lower_rendition` gives 1080p GPU encodes a 1280 px level at 45 %.
- Tests: `mbl-books` unit tests, `mbl-scanner/tests/books.rs` (real FFmpeg for the audiobook parts), `mbl-server/tests/books.rs`, `mbl-server/tests/syncplay.rs`, `autoQuality.test.ts`, `syncPlay.test.ts`; web check 468 tests, 109.28 KB. Not tried: watch together on real devices, real book/audiobook libraries, the step-down on a real slow network or Chromecast. Committed as `8ed3c57`.
- Music (the user: "commit first, then the music part"): `mbl-analysis::sonic` (own FFT; tempo, energy, dynamics, brightness, roll-off, flatness, pulse, key, chroma; `distance`), migration 0043 `track_features`, `mbl-db::repo::sonic`, `mbl-service::music` (radio from a track/album/artist with `pick` = chance + variety + a distance cut-off; mixes for-you/discover/upbeat/calm; `MusicAnalysisJobHandler`, kind `music.analysis`, queued after music scans and by `POST /api/v1/music/analysis`), routes `/api/v1/music/…`, Jellyfin Instant Mix uses the radio. Web: `utils/crossfade.ts` (the ending track continues in a detached `Audio` copy that fades out; the next track fades in through `takeFadeIn`; not within one album, not for HLS), **Radio** button, `MusicMixesRow`, `PlayRequest.albumId`. Example `cargo run -p mbl-analysis --example sonic -- files…`. Tests `sonic::tests`, `music::tests`, `mbl-server/tests/music.rs` (FFmpeg-made loud and quiet tracks), `crossfade.test.ts`. Not tried: a real music library, crossfade by ear in a browser.
### 2026-12-13 — Release v2.6.0
- `release: v2.6.0` on `claude/release-2.6` at the user's request, after PR #22 (OIDC single sign-on) was merged as `f134d95` with green CI. After CI is green and the release PR is merged, the tag `v2.6.0` is pushed on the merge commit; then check the release workflow (16 packages + SHA256SUMS) and the APT repository on Pages.

### 2026-12-13 — Single sign-on with OpenID Connect (after 2.5.0, uncommitted to main)
- The user asked for SSO/OIDC with very detailed setup documentation. Branch `claude/oidc` from `c02a3bd`.
- Migration 0045 `oidc_identities` (provider, issuer, subject → user; unique per provider+subject). `mbl-db::repo::oidc`.
- `mbl-service::oidc`: providers in setting `oidc_providers` (≤ 8, secret returned as `<set>`); Authorization Code + PKCE S256, state cookie `mbl_oidc` (path `/api/v1/auth/oidc`, 10 min, Lax), nonce; discovery cached 1 h (issuer https, http only on the home network; must equal discovery's issuer); token exchange `client_secret_basic` unless only `post` is offered; `oidc::jwt` verifies ID tokens with aws-lc-rs (RS/PS/ES256/384/EdDSA, HS256 only with a secret, never `none`), iss/aud/azp/exp/iat (120 s)/nonce, JWKS refetched once a minute for an unknown `kid`; userinfo merged when `sub` matches. Accounts: allowed groups → link mode → existing link → verified email (option) → new account (option; username claim, random password, libraries) → `no_account`. Admin groups set `is_admin` at every SSO sign-in, never demoting the last admin. Invitations: `StartOidcRequest.invite` (checked unused/unexpired at start, kept in the pending sign-in); an unlinked identity then gets an account through `invites::register_with_invite` (libraries, ceiling, consumed atomically; never admin there), error key `invite` if used up meanwhile; failures redirect to `/invite/<code>?sso_error=`; web `SsoButtons invite` → "Join with …" on `Invite.tsx`. Test `an_invitation_makes_the_account_when_new_accounts_are_off`. Callback 303s to `/sso#code=` (one-time, 60 s, redeemed by `POST /api/v1/auth/oidc/redeem`, sets the session cookie) or `?sso_error=<key>`. No MBL TOTP for SSO sign-ins.
- REST: `GET /api/v1/auth/oidc/providers`, `POST …/{id}/start`, `GET …/callback`, `POST …/redeem`, `GET/DELETE /api/v1/users/me/oidc[/{id}]`, `GET/PUT /api/v1/system/oidc`, `POST …/test` (all MCP exclusions; unique operation ids — `start` collided with playback's in the TS types).
- Web: `SsoButtons` on the login page, `/sso` (`SsoDone`), `SsoAccount` (Account → security), `SsoSettings` (Server settings → Users & sign-in, presets per provider). 36 phrases + 5 patterns × 22 languages; brand names in `KEEP_ENGLISH`.
- Handbook `docs/book/src/sso.md`: per-provider steps (Authentik, Authelia YAML, Keycloak mappers/realm roles, Pocket ID, Kanidm CLI, Google, Entra with group object IDs), `public_url` behind a TLS proxy (MBL does not trust `X-Forwarded-Proto`, so the redirect URI would be `http`), security notes, troubleshooting per error key and log line (target `mbl::oidc`).
- Tests: `oidc::jwt` (3), `oidc` (3), `mbl-server/tests/oidc.rs` (fake IdP signing real ES256 tokens: sign-in, link, email link, new account, groups, admin groups, errors), `Sso.test.tsx` (3). Not tried against a real provider.

### 2026-12-11 — Home Assistant players as native MQTT entities (bugfix 2.3.1)
- Found while checking the HA players: MBL published `homeassistant/media_player/…/config`, but Home Assistant's MQTT integration has no `media_player` platform (only the HACS add-on `bkbilly/mqtt_media_player` reads that topic, with another schema), so no player ever appeared. The user chose native entities (option 2 of 3) over the add-on.
- `mbl-remote::mqtt`: `build_player_device_discovery` (device discovery `homeassistant/device/<prefix>_<id>/config`, `cmps` with sensors state/now_playing/position/duration/progress and, per `PlayerControls`, buttons play/pause/stop/next/previous and numbers volume/seek; availability = `<prefix>/status` + `<prefix>/player/<id>/availability`, mode all), `PlayerAttributes`, `player_topics`, `topic_safe_id` (only `[A-Za-z0-9_-]`, ≤ 96). Commands gained `PLAY_PAUSE`, `NEXT`, `PREVIOUS`, `PLAY_ITEM <id> [s]` (and JSON forms). `MediaPlayerDiscovery`, `PlayerStatePayload`, `SUPPORT_*`, `playback_event_topic` removed.
- `mbl-server::mqtt`: no longer mirrors playback sessions into `PlayerRegistry` (they appeared as extra players on Remote and in MCP). Registered players (`PlayerRegistry::snapshot`: owner, live connection) get all controls when connected, none otherwise; sessions not covered by a registered player of the same user and item become `session_<id>` with Stop only (`PlaybackService::stop` as the owner via `access::actor_for_user`). Titles from `ItemService::get` (episode → `Show – S3E2 – Title`), cached ≤ 512 and cleared every 10 min. State/attributes sent on change or every 30 s; gone players: `idle` + availability `offline`, removed (empty retained config) after 10 min; the legacy `media_player` config is cleared once per player. `ItemService::adjacent_episode` for next/previous; `PLAY_ITEM` checks the owner can see the title.
- Tried end to end with a throwaway `eclipse-mosquitto` container on 127.0.0.1:18830 and a throwaway server (scratchpad data, a library on `~/Downloads/1`), both removed: discovery with/without a connection, attributes with the episode title, every command arriving on the player's WebSocket (PLAY_PAUSE paused a playing player, NEXT → S3E3, PREVIOUS → S3E1, PLAY_ITEM with start), unknown/refused commands logged, a Findroid-like session with Stop only stopping it, availability `offline` afterwards. Not tried: a real Home Assistant reading the device discovery, the 10-minute removal. Handbook `home-assistant.md` (new).

### 2026-12-11 — Requests through an unlisted reverse proxy count as WAN (bugfix 2.3.1)
- Left over from the security audit's finding 1: a proxy in Docker or on another machine that is not in `[server] trusted_proxies` made every forwarded client look like the proxy's private address, i.e. LAN. `mbl_remote::classify_request(peer, X-Forwarded-For)` now returns WAN when the header is present and the peer is a non-WAN, untrusted address, and logs a warning once an hour per proxy address (map capped at 256). A WAN peer stays WAN; no header → unchanged. Used by `ClientNetwork` (REST) and the MCP transport. `RemoteClientIp`/`extract_client_ip` (log addresses) are unchanged.
- Trade-off: a LAN device that itself sends `X-Forwarded-For` through an unlisted proxy (e.g. a Home Assistant proxy add-on on another machine) is now WAN until the proxy is listed.
- Tests: `network::tests::forwarded_requests_from_unknown_proxies_count_as_internet`, `a_listed_proxy_passes_on_the_client_network`; handbook `remote-access.md` and the CHANGELOG Security entry updated.

### 2026-12-10 — Player failure details in the diagnostic log (bugfix 2.3.1, uncommitted)
- From the user's log: a Windows HLS playback (item 979, transcode) stopped at 38:17 with the video element's `onError` ("The media could not be played…") while the server had served every segment with 200; the log held no error code, so decode vs. bad segment could not be told apart.
- `web/src/utils/playbackErrors.ts`: `mediaErrorDetails` (MediaError code/name/message, position, buffered ahead, ready/network state), `hlsErrorDetails` (type, details, fatal, fragment sn/start, HTTP status, source buffer, reason), `cleanErrorText` (URLs and `/api/v1/…` paths removed, ≤ 200 chars), `createHlsErrorThrottle` (each non-fatal kind once per 10 s, fatal always). `Player.tsx` logs hls.js errors under target `hls` and adds the media error and the last hls.js error to the `playback` failure entry. `browserLogs` details now take strings and booleans too.
- `CompanionReactions` stops polling when the reactions endpoint answers 404/410 (the session ended after a failure or stop).
- Tests: `playbackErrors.test.ts`, a 404 case in `CompanionReactions.test.tsx`; `just web-check` 462/462, initial JS 108.88 KB gzip. Not seen in a browser: the next real failure will show which it was.

### 2026-12-11 — Release v2.3.1
- `release: v2.3.1` on `claude/release-2.3.1` at the user's request, after PR #17 (security audit fixes, QR over HTTPS, QSV, FFmpeg download fallback in CI, and `c43689a` playback error logging from another session) was merged as `ffce947` with green CI. `f0659f2` (Home Assistant MQTT devices, unlisted proxies as WAN) was on the bugfix branch but not merged, so it is not in 2.3.1. After the release PR is merged, tag `v2.3.1` on the merge commit; then check the release workflow (16 packages + SHA256SUMS) and the APT repository.

### 2026-12-10 — Bug fixes after 2.3.0 (security audit, QR over HTTPS, QSV)
- Branch `claude/bugfix-2.3.1`, uncommitted to main. Security audit report `docs/audits/2026-12-10-security-audit.md`; all five findings fixed.
- `mbl-remote::resolve_client_ip` reads `X-Forwarded-For` only from trusted proxies (loopback or `[server] trusted_proxies`, addresses/CIDRs, set at start via `set_trusted_proxies`) and from the right; REST `RemoteClientIp` and MCP `extract_client_ip` use it too (MCP no longer reads `X-Real-IP`).
- QR sign-in pointed at localhost over HTTPS: HTTP/2 has no `Host`, so `request_base_url` fell back. A `map_request` layer in `app.rs` (`http_base::host_from_authority`) copies the URI authority into `Host`; `routes::system::reachable_base` swaps a loopback base for the first LAN address (QR, reset email). Test `health.rs::links_use_the_http2_authority_when_there_is_no_host_header`.
- Pairing codes `W-XXXX-XXXX`/`N-…` (`workers::new_pairing_code`, case-insensitive), consumed with `DELETE … RETURNING`, pair routes limited through `login_limiter` (key `\0pairing`).
- Hailo bridge in `<temp>/mbl-hailo-<uid>` (0700, owner checked, .so chmod 0700 before load). TMDB key no longer returned (web keeps it when the field is empty). `?force=true` on the update check only for admins (`Option<AuthUser>` via a new `OptionalFromRequestParts`). Self-test skips QSV when adapters were found and none is Intel.
- Verified: workspace nextest 842/842 (1 skipped), web 462, Clippy, OpenAPI, MCP parity. Not tried: the fixes on the installed server (QR from a phone over HTTPS), a proxy in Docker, the Windows self-test.

### 2026-12-10 — Release v2.3.0
- `release: v2.3.0` on `claude/release-2.3` at the user's request, after PR #15 (Jellyfin API J1–J4, theme songs, episode orders, AniList, statistics, lettre 0.11.26) was merged as `630cf19` with green CI. After CI is green and the release PR is merged, the tag `v2.3.0` is pushed on the merge commit; then check the release workflow (16 packages + SHA256SUMS) and the APT repository on Pages.

### 2026-12-10 — 3.0 items 5 and 6: theme songs, episode orders, AniList, statistics
- The user asked for 3.0 item 5 (AniDB/AniList, alternative episode orders, theme songs) and item 6 (a Tautulli-like statistics page). Plan and status: [docs/plans/metadata-and-statistics-3.0.md](docs/plans/metadata-and-statistics-3.0.md). Same branch `claude/jellyfin-api`; migrations 0040 (statistics columns in `watch_history`) and 0041 (`episode_order`, `anilist_id`).
- Themes: parser kinds `theme`/`backdrop`, series own extras, `ExtraLink.partId`; web `ThemeMedia.tsx` (buttons, per browser). Episode orders: TMDB episode groups, `mbl-metadata::episode_order`, matcher maps files to aired episodes; `GET/PUT /api/v1/items/{id}/episode-order` (MCP exclusion), web `EpisodeOrderPicker.tsx` in the metadata editor. AniList: `mbl-metadata::anilist`, library setting `animeMetadata`, rating source `anilist`, test URL setting `anilist_base_url`. AniDB not used (registered client, strict bans).
- Statistics: `repo::stats`, `StatsService`, `GET /api/v1/stats`, MCP `get_statistics` (read; 39/44/93 tools), web `/stats` (`pages/Statistics.tsx`, menu icon `stats`). Device from the User-Agent or the Jellyfin header; `played_ms` from progress gaps (≤ 30 s each); Jellyfin direct plays recorded on Stopped; imports excluded.
- Tests: `matching.rs` (DVD order, AniList with a fake GraphQL server), `scan.rs` theme/backdrop test, `tests/statistics.rs`, unit tests for orders/AniList/devices, `Statistics.test.ts`. Not tried: real TMDB episode groups, the real AniList, the pages in a browser against real plays.

### 2026-12-10 — Jellyfin API J3 and J4 (client code)
- The user: commit J1/J2 (`f1f3e29`), then J3 and J4. Same branch `claude/jellyfin-api`, details in the plan's status section.
- J3: `jellyfin/music.rs`, `lists.rs`, `socket.rs`; photos through `ImageService::photo_file` (resizes the photo file, in-memory hash cache by path/size/mtime). Id kinds 7 collection, 8 playlist, 9 view (1 collections, 2 playlists). `/socket` is also matched in lower case (`jellyfin_path`).
- J4: read Findroid, Streamyfin and Swiftfin's code with `gh api` (scratchpad only, nothing checked in) and added `jellyfin/extra.rs` for their viewer calls (media segments from markers/chapters, suggestions, user data, download, Quick Connect approval, empty Live TV/sessions/studios/upcoming, bitrate test …). Findroid always streams the file itself.
- Tests: `tests/jellyfin.rs::jellyfin_apps_get_music_photos_lists_and_a_socket` (artists, albums by `ArtistIds`, synced lyrics, instant mix, audio stream URL, photo resized, collection and playlist views, playlist create/add/remove, a guest cannot read the admin's playlist or change a collection, segments, suggestions, user data, download, Live TV empty, socket keep-alive and no socket without a token). Not tried: any real Jellyfin app.

### 2026-12-10 — 3.0 begins: Jellyfin-compatible API, J1 and J2 (uncommitted at the time of writing)
- The user moved the remaining 2.x [build] items to the end of the 3.0 list in `docs/backlog.md` and asked for 3.0 item 1. Plan: [docs/plans/jellyfin-api.md](docs/plans/jellyfin-api.md) (phases J1–J4, status section). Branch `claude/jellyfin-api`.
- `mbl-api::jellyfin` (`Jellyfin::handle`, reached from `mbl-server::web::fallback` before the SPA): Jellyfin paths start with a capital letter (or `/jellyfin/`) and are lowercased before routing; off unless setting `jellyfin_api_enabled`. Ids pack MBL ids into GUIDs (`6d626c` + kind byte: item 1, library 2, user 3, person 4, genre 5, part 6). Tokens are MBL sessions from `MediaBrowser … Token=`, `X-Emby-Token`, `api_key` etc. `AuthenticateByName` uses the login limiter and `login_explained`; 2FA accounts use Quick Connect (`QuickConnect/Connect` reads with `approved_by_secret` and does not consume; `AuthenticateWithQuickConnect` consumes).
- `mbl-db::repo::jellyfin`: one SELECT for every item list (artwork, parent/grandparent, watch state, favourites, child and unplayed counts; unplayed counts only episodes with a file), `JfQuery`/`Scope`/`JfSort`, ACL through `ItemFilter::push_acl` + `push_available_series`. Migration 0039 `favorites`.
- Playback (`playback.rs`): `PlaybackInfo` maps the app's `DirectPlayProfiles` to an overlay on `android-exoplayer` (no codec conditions read), runs `PlaybackService::preview`; direct play → `DirectStreamUrl` `/Videos/{id}/stream.{ext}`, else `PlaybackService::start` and `TranscodingUrl` `/Videos/{id}/hls/{session}/master.m3u8` (wraps MBL's HLS routes). Containers from ffprobe (`matroska,webm`) are reported as `mkv`/`mp4`. Subtitles as WebVTT. `Sessions/Playing*` go to MBL progress/stop when `PlaySessionId` is an MBL session, else `WatchService::record_progress`.
- `mbl-server::jellyfin_discovery`: UDP 7359, LAN senders only, setting checked per packet; off when bound to loopback.
- Web: `JellyfinSettings.tsx` in Server settings → Integrations (7 phrases × 22 languages). Handbook `jellyfin-apps.md`.
- Tests: `tests/jellyfin.rs` (off → 404, sign-in, views, paging, seasons/episodes hiding fileless episodes, search, favourites, played, resume, latest, a restricted user sees nothing, Quick Connect once, logout, PlaybackInfo direct + Range), unit tests (paths, params, ids, header, dto, profile mapping, discovery). Tried on a throwaway server with real MKV files (direct and HLS, subtitle, progress → resume) and the setting in the browser. Not tried: a real Jellyfin app (J4), discovery from another machine.

### 2026-12-10 — Release v2.2.1
- `release: v2.2.1` on `claude/people-photos-720p` (PR #14) at the user's request: cast photos, smaller downloads, the Quick Connect cookie fix. After CI is green and the PR is merged, the tag `v2.2.1` is pushed on the merge commit; then check the release workflow (16 packages + SHA256SUMS) and the APT repository on Pages.

### 2026-12-09 — Cast photos through MBL, smaller offline downloads (after 2.2.0)
- From the MBL-Android thread: actor pictures need a server proxy, and a 720p download was 3 GB. Branch `claude/people-photos-720p`.
- Downloads: `mbl-analysis::optimize` now uses `-crf` (720p 23, 1080p 22) with `-maxrate`/`-bufsize 2×` = `video_ceiling_bps(source)`: profile cap (720p 2.5 Mbit/s, 1080p 5 Mbit/s) but never above the source's average minus audio (≥ 300 kbit/s); audio 128/160 kbit/s; scale bounds both width and height. `average_bps(size, duration)`, `max_size_bytes`. `DownloadDto.estimatedBytes` (until ready; original = file size). Cache file `{part}-{profile}-r2.mp4` so old fixed-bitrate files are not reused. Measured on the Pi (Dark Matter S02E09, 60 s from 10:00): old 30.4 MB/42 s, new 7.8 MB/32 s, SSIM 0.934 vs 0.932.
- Cast photos: migration 0038 (`people.photo_hash`, `photo_source`), `repo::people`, `ImageService::person_photo` (library ACL via the person's credits; only `https://image.tmdb.org/t/p/<size>/<file>`, fetched as `h632`; re-fetched when `thumb_url` changes), route `GET /api/v1/people/{id}/photo?w=&q=` (default 185 px, same ETag/cache headers as images; MCP exclusion). `Credit.id`, `Credit.photo`. Cache sweep keeps `people.photo_hash`. Web: `utils/personPhoto.ts`, X-Ray and the title page's cast use it. `.sqlx` regenerated for the credit query.
- A photo TMDB does not have (or cannot be fetched) answers 404, not 503; it is tried again on the next request.
- Found while checking in the browser: Quick Connect sign-in (`POST /api/v1/auth/quick-connect/poll`, used by the web's QR sign-in) returned only the token, so that browser had no `mbl_session` cookie and every `<img>` (posters, photos) got 401. The poll now sets the cookie (`auth::session_cookie_for`); test in `m5.rs`.
- Tests: optimize unit tests, `photo_tests`, `tests/images.rs::cast_photos_are_served_by_mbl_to_people_who_can_see_the_title`, `android.rs` estimate, X-Ray web test; workspace nextest 818/818, web 452. Seen in the browser on a copy of the test server's data (port 18431, scratchpad, with seeded people): the title page shows the photo, a person whose TMDB photo is missing shows none. Not tried: a real TMDB photo fetch (no person with a real TMDB path on the test server), the Android app against it.

### 2026-12-09 — Release v2.2.0
- `release: v2.2.0` on `claude/assistant-images` (PR #13) at the user's request, after PR #12 (tray icon) was merged and main merged into the branch (CHANGELOG/AGENTS conflicts: both kept). After CI is green and the PR is merged, the tag `v2.2.0` is pushed on the merge commit; then check the release workflow (16 packages + SHA256SUMS, now with `mbl-tray`) and the APT repository on Pages.

### 2026-12-09 — Pictures in the assistant chat (in 2.2.0)
- The user's wish ("feat/assistant-images"), as specified in MBL-Android `docs/plans/tv-mode-and-assistant.md` (branch `android/assistant-tv-mode`). Branch `claude/assistant-images`.
- `mbl-service::assistant`: `ChatImage {mediaType, data}`, `checked_images` (≤ 4, type jpeg/jpg/png/webp/gif, base64 standard, 1 byte–4 MiB decoded, magic bytes must match the claimed type; re-encoded before use), `AssistantStatus.images` (available and provider ≠ `command`). `begin_chat(.., images)` refuses pictures for agent programs and puts them on the last user turn only (`Message.images`); nothing is stored.
- Route `POST /api/v1/assistant/chat` has `DefaultBodyLimit::max(24 MiB)` (axum's default is 2 MB); 413/422 documented.
- Web: `utils/assistantImages.ts` (`toChatPicture`: canvas → JPEG 0.85, ≤ 1568 px, transparent on white), `AssistantChat` image button + paste (only when `status.images`), previews with remove, a picture alone asks "What is in this picture?", sent previews shown in the log (page only). Icon `photo`; 6 phrases + 2 patterns × 22 languages.
- Tests: `image_tests` (unit), `tests/assistant.rs::pictures_go_to_the_model_with_their_message_only` (fake OpenAI-compatible model sees the data URL; not repeated in the next turn; not stored; 3 MB passes the body limit; mismatch/svg/bad base64/5 pictures → 422), agent-program test (status `images: false`, 422), web tests. Not tried with a real vision model or in a real browser.

### 2026-12-09 — Tray icon and start menu entry (`mbl-tray`, in 2.2.0)
- The user asked for a tray icon on Linux and Windows plus a start menu item. There was none before (the M6/M8 lines about a Windows tray describe nothing in the code); the MSI only had "MBL Media Server (Console)" and the Linux packages no `.desktop` file.
- New crate `mbl-tray` (binary, no lib): `target.rs` (address from `--url`/`MBL_TRAY_URL` or `http://127.0.0.1:<port>` from `[server]` in `mbl.toml`, a single bind address used as the host; `clean_url` takes only http(s), so nothing else reaches the opener), `status.rs` (plain-TCP `GET /api/v1/system/info`, 3 s timeouts, 64 KiB cap, needs status 200 and `name: "MBL"`; https addresses are not checked), `icon.rs` (`web/public/icon-192.png` resized with `image`, grey and faded when down), `open.rs` (`xdg-open` / `ShellExecuteW`), `linux.rs` (ksni 0.3.8 StatusNotifierItem, tokio current-thread, check every 10 s, retries spawning for 90 s while the panel starts, one instance per session through `flock` on `$XDG_RUNTIME_DIR/mbl-tray.lock`), `windows.rs` (plain Win32: hidden top-level window so `TaskbarCreated` re-adds the icon after Explorer restarts, `Shell_NotifyIconW`, `TrackPopupMenu`, icon from a 32-bit `CreateBitmap` + `CreateIconIndirect`, a checker thread posting `WM_APP+2`, single instance through the `Local\MBL.Tray` mutex). `windows_subsystem = "windows"`. ksni is Unlicense, now allowed in `deny.toml`.
- Packaging: the `mbl` deb ships `/usr/bin/mbl-tray`, `usr/share/applications/mbl.desktop` (actions Administration / tray icon), `etc/xdg/autostart/mbl-tray.desktop` (a conffile) and the icon in hicolor (svg + 192 png). MSI: `mbl-tray.exe` in the core feature, Start Menu **MBL** (`--open`) and **MBL tray icon** (new component), feature `TrayStartupFeature` (HKLM `Run` value), the exit page checkbox runs it through `WixShellExec` (build-msi.ps1 now links `WixUtilExtension`), `packaging/windows/mbl.ico` as shortcut and Apps & features icon. Release workflow builds and packs `mbl-tray` everywhere and checks the deb contains it and both desktop files.
- Tried on the Pi (labwc + wf-panel-pi, which runs `/etc/xdg/autostart` through `lxsession-xdg-autostart`): the item registers with the StatusNotifierWatcher, tooltip "Server running · 2.1.0", the menu over dbusmenu has the five entries, a second copy exits, and against a closed port the tooltip says "Server not answering". Windows: clippy for `x86_64-pc-windows-gnu` is clean, but no MinGW here to link, so the exe and the MSI were not run (CI's release job builds them).

### 2026-12-08 — Release v2.1.0
- `release: v2.1.0` on `claude/gui-polish` (PR #11) at the user's request after trying the test package `.dev/test-gui/mbl_2.0.0-1+gui1_arm64.deb` on the Pi (the 2.0.0 deb repacked with the new `mbl-server`; `install.sh` there needs a `SHA256SUMS` next to the deb). After CI is green and the PR is merged, the tag `v2.1.0` is pushed; then check the release workflow (16 packages + SHA256SUMS) and the APT repository on Pages.

### 2026-12-08 — Settings in groups and admin pages by subject (in 2.1.0)
- The user asked to group menus and settings sensibly without losing any function, then to give the admin section a clear structure ("Admin structure first"; shared building blocks and a type scale come next).
- `components/SettingsSections.tsx`: a page split into groups (menu left, chips under 900 px), group in `?section=` via `replaceState`. Used by Server settings (General, Libraries & metadata, Users & sign-in, Integrations), Account (Sign-in & security, Email & notices, Ratings & history, Servers, Delete account) and the new admin pages.
- New admin pages: `admin/Overview.tsx` (`/admin`: server, uptime, playing, temperature, libraries, alerts, last 5 warnings/errors without client 4xx, cards from `utils/adminAreas.ts`), `admin/Ai.tsx` (`/admin/ai`: assistant, `AiAgents embedded`, engines with Hailo sections only when `hardwareSections(report).hailo`, voices), `admin/Network.tsx` (`/admin/network`: `RemoteAccess embedded`, TLS, linked servers, DLNA + Cast receiver), `admin/HardwareAdmin.tsx` (`/admin/hardware`: `Hardware embedded` without the AI cards, `Workers embedded`), `admin/LiveTvAdmin.tsx` (`/admin/livetv` = `LiveTv admin`: tuners & sources with `ChannelEditor`, virtual channels). `LiveTv` without `admin` has TV guide, Channels, Recordings. `/admin/remote`, `/admin/ai-agents`, `/admin/workers` redirect with `<Navigate>`.
- Plugins page tab **Online sources** (`?tab=sources`): `components/BuiltInSources.tsx` (old `/api/v1/plugins` WebDrama/demos) + `OnlineProviderSettings` (was in WebTV for admins). Fixed: toggling a built-in source sent `settings: {}` and wiped WebDrama's search settings; it now reads and sends back the stored settings (checked against the test server).
- Arr settings and storage check moved from Requests to Server settings → Integrations; Cast diagnostics to the Logs page. Icon `dashboard` added. 55 + 39 phrases × 22 languages. Handbook paths and CHANGELOG updated.
- Polish (same branch): `components/ui/PageHeader`, `EmptyState` (also loading), `StatusPill` (neutral/ok/accent/warn/danger); CSS `.mbl-page-head`, `.mbl-empty`, `.mbl-card-grid`, `.mbl-card-foot`, `.mbl-code`, `.mbl-section-title`, `.mbl-stack`, `.mbl-table` (one card per row under 640 px, `data-label` on cells), `input.mbl-switch` (a native checkbox drawn as a switch; no `role="switch"`, Biome wants `aria-checked` then). All `h1` in `.mbl-shell-main` share `--font-size-2xl`. Sentence case in labels and the English values of `i18n/index.ts`/`extraPhrases.ts` (phrase lookup is case-insensitive, so translations still match); decorative emoji removed. Workers & nodes and Users rebuilt on the blocks.
- Polish, part 2: every admin table on `.mbl-table` (converted with a script: `data-label` from the header, first cell `.mbl-table-title`, right-aligned last cell `.mbl-table-actions`); the Create user and Connect an AI agent modals now use `Dialog`; `.mbl-settings-body` and `.mbl-stack` need `grid-template-columns: minmax(0, 1fr)` or a wide table pushes the page sideways. New token `color.accent.<name>.on` (→ `--accent-on`, Slint `accent-<name>-on`): dark `#0c0e14` except indigo (white), used by `Button`, `Chip`, `SegmentedControl` and every inline accent background. `text-muted` raised to AA (dark `#7c8ca2`, OLED `#82828b`, light `#5a697f`). Hub title `Recently added in {}` (server). A scripted a11y sweep over 20 pages found only two unlabelled search fields (fixed).
- Plan for the Android apps: [docs/plans/android-design-system.md](docs/plans/android-design-system.md) (tokens → `MblTokens.kt`, Compose mapping, phone/tablet/TV layout, strings and icons from the web). D0 is in the backlog.
- Player **Stats for nerds** (user's wish: fps, bitrate and more): shown frame rate from `getVideoPlaybackQuality` sampled every second while open, decoded/dropped frames with %, the hls.js level (resolution, bitrate, `frameRate`/`FRAME-RATE`, codecs), `bandwidthEstimate` and the last fragment's speed (`FRAG_LOADED`), the source file from the item's `Version` (`sourceFileStats`), and `TranscodeDiagnostics.videoOutput`/`audioOutput` from `VideoOp::describe`/`AudioOp::describe` (hidden when an older server omits them). Source fps is not stored by the scanner (no column in `streams`), so it is not shown. Seen in the browser on the test server: 1920×960 · 10.8 Mbit/s, network estimate, source h264/eac3 6 ch.
- Seen in the browser pane against the 2.0.0 test server (desktop and 375 px): every new page, the redirects, the Hailo engines on the Pi, Integrations with Radarr/Sonarr/Lidarr/storage check. `LiveTv.integration.test.tsx` updated (tab names; admin/viewer split).

### 2026-12-08 — Release v2.0.0
- `release: v2.0.0` on branch `claude/release-2.0` (PR) at the user's request. After CI is green and the PR is merged, the tag `v2.0.0` is pushed; then check the release workflow (16 packages + SHA256SUMS), the APT repository and the plugin repository on Pages.
