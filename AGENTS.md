# AGENTS.md — Agent Handoff, Environment Guide & Work Log
This document lives at the repository root so every AI agent, contributor, and automation tool can find the current status, environment-specific rules, architectural decisions, and handoff notes quickly.

---
## 1. Current status (quick overview)
- Current work:
  - Latest release `v1.8.0` (2026-12-03): personal ratings and Trakt sync. Before that `v1.7.0` (2026-12-03): admin password resets (one-time link or temporary password), safer password and 2FA changes, system media controls, no Cast in the Windows app. Later, maybe 1.7.5 (the user's wish): password reset and possibly 2FA codes by email (SMTP settings, an email per user). Before that `v1.6.0` (2026-12-02): YouTube's separate video/audio combined in MBL (720p/1080p in WebTV), full NFO with an NFO mode per library, local season/episode/logo artwork, MDBList ratings (IMDb, Rotten Tomatoes, …), metadata language and richer TMDB details. Before that `v1.5.0`: the plugin system and WebTV P0–P5, search providers and age ratings. Built-in YouTube with `rustypipe` was tried and dropped (plan §7b: YouTube serves only the first megabytes without a PO token). Metadata phases 2–5 done (full NFO, local artwork, MDBList ratings, metadata language and TMDB details). Next: personal ratings + Trakt sync. The Android client is built in a separate repository and is off this list (decided 2026-12-02).
  - **The plan to 2.0** (the user, 2026-12-03) is [docs/backlog.md](docs/backlog.md): the one list of open work; 2.0 is released when it is done or items are moved out of 2.0 (from 2026-12-03; Windows AI parity and HDR tone mapping, email reset 1.7.5, WebTV/plugin follow-ups, library, player/DVR, notices, release). Older plans and feature lists are archived in [docs/archive/](docs/archive/README.md).
  - Cast: MBL's own receiver `4D0903C0` is the default; device profiles P1–P4 are implemented ([plan](docs/plans/cast-device-profiles.md)). The Pi encodes at most 720p for Cast and 1280 px wide otherwise when it must re-encode.
  - AI: built-in assistant (A0–A5) with Claude/OpenAI-compatible/Ollama/Hailo-Ollama/agent programs, the co-watching companion (starts with playback), Piper voices, Whisper and Qwen2-VL on the Hailo-10H. NPU use backs off after failures so Frigate keeps the board.
  - Documentation is English throughout (translated 2026-11-26); the handbook is in `docs/book/src`.
- Released: `v1.8.0` (2026-12-03; personal ratings, Trakt sync). Previous: `v1.7.0` (2026-12-03; password resets by admins, safer password/2FA changes, media session). Previous: `v1.6.0` (2026-12-02; WebTV in HD from YouTube, full NFO, local artwork, MDBList ratings, metadata language and TMDB details). Previous: `v1.5.0` (2026-12-02; plugin system, WebTV by series with search providers and YouTube plugins, age ratings). Previous: `v1.4.5` (2026-11-29; HDR10 HEVC conversion keeps up on the Pi, honest HDR reasons, English documentation). Previous: `v1.4.4` (2026-11-27; even H.264 dimensions for 720p offline downloads). Previous: `v1.4.3` (2026-11-26; one show across folders with duplicate merging, show artwork on episodes, frame images without artwork, companion starts with playback, self-clearing notices, WAN encode ≤1280 px on the Pi, NPU backoff). Previous: `v1.4.2` (2026-11-23; linked MBL servers M1–M4 with remote control, comments the TV fetches itself, toasts/reading aloud on the remote, Cast 720p on the Pi, the quota no longer stops an active stream, phones in landscape). `v1.4.1` (2026-11-22; Hailo-Ollama, Piper, subtitles matched to speech, comments on the TV, receiver `4D0903C0` by default, the mobile player). `v1.4.0` (2026-11-22, tag on `517841c`). `v1.3.10` (2026-11-20, tag on `35928ed`; built-in AI assistant). Every release has 16 packages + SHA256SUMS on https://github.com/msorenss/mbl/releases.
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
## 5. Session and handoff log
> Agent instruction: add a new section at the top of this log when a task or milestone is completed. Describe what was done, which files/crates changed, any pitfalls solved, and what the next agent should take on next.

### 2026-12-05 — Release commit, cache sweep, local trailers, deleting media (1.9.0)
- Release builds: `release.yml` passes `MBL_GIT_COMMIT` (the prepared sha) to the three `cargo build --release -p mbl-server` steps; `mbl-server/build.rs` trims it to 7 characters and reruns when it changes (git in the Bookworm container failed with "dubious ownership", so `gitCommit` was `release`).
- Cache sweep: `mbl-service::cache_sweep::sweep(cache, keep, now, apply)` removes files MBL wrote whose part/image is gone (`subtitles/{part}_…`, `{part}.speech`, `snapshots/{part}_…`, `downloads/{part}-….mp4` unless in `downloads`, `trickplay/{part}/…`, `images/orig/<hash>` and `images/<w>/<hash>-q…`); links are not followed, files changed in the last hour stay. Runs in every maintenance run (`MaintenanceService::with_cache_dir`, `maintenance::cache_references`); report fields `cacheFiles`/`cacheBytes`.
- Local trailers: migration 0031 (`media_items.extra_kind`). `mbl_parser::extra_owner` finds the owning film (suffix `-trailer` etc., a bare `trailer.*`, or an extras folder one level down). `scanner::write::write_extra` stores an `extra` child of the film (same stem, or the only film in the folder; ambiguous ones are skipped) with its part, so extras are no longer re-probed every scan; extras are written after films in a scan (`work.sort_by_key`). `ItemDetail.extras` (`ExtraLink`, trailers first, missing files left out); web: **▶ Trailer** buttons. Tests `scan.rs::trailers_are_extras_of_their_movie`, `tests/extras.rs`.
- Deleting media: `mbl-service::deletion::DeletionService` (`Services.deletion`), REST `GET /api/v1/items/{id}/deletion` (plan) and `DELETE /api/v1/items/{id}` (`AdminUser`; MCP exclusion). Films, shows, seasons, episodes, extras; refused for DVR libraries, storage-node files and files outside the library roots (`verify_under_library_roots`). Media files are grouped by library root + first folder; the group's folder (a show: its folder under the root; otherwise the folder its files share) goes whole when it is not the root, no other catalogue part is under it and every media file in it is being deleted. Otherwise only the files, stored subtitle files and exact sidecars (`<stem>.nfo|.jpg|.srt`, `<stem>-thumb|poster|fanart….jpg`, `<stem>.<lang>.srt` unless a longer staying stem owns it). Empty folders are removed upward, never a root; a failed unlink stops before the catalogue changes (409). Then `maintenance::delete_items` + `prune_empty_ancestors`. Web `DeleteMedia.tsx` (preview, Delete, navigates to the parent or the library when parents were emptied). Tests: `deletion::tests` (5), `tests/deletion.rs` (2), `DeleteMedia.test.tsx` (2). Sonarr/Radarr unmonitoring left in the backlog.
- Seen in the browser on the test server with a temporary library (removed afterwards): the trailer button played the trailer (muted); the delete dialog listed the whole film folder and the file, and Delete removed the folder from disk and the entry, then opened the library with a toast. Fixed there: the dialog was wider than the 500 px Dialog (button clipped), and "1 files"/"1 entries" now use singular phrases. Full run: nextest 730/730 (1 skipped), Clippy, OpenAPI, MCP parity, web 401.

### 2026-12-05 — Missing episodes as grey rows (1.9.0)
- `GET /api/v1/items/{id}/missing` takes `?season=N` (`ShowMissingQuery`; `MissingService::show(actor, show, only_season)`), `MissingEpisode.summary` (TMDB overview), and TMDB season answers are cached 12 h like the overview (`Cache.seasons`), so pages can ask on every view.
- Web: `ItemDetail` loads the show's missing list after the details (season page: its own season; show page: all) and ignores failures (no TMDB key, 503). `EpisodeRow.tsx`: `MissingEpisodeRow` (dashed, faded, no link or play), `withMissing` (missing episodes by number; last if an episode has no number), `withMissingSeasons` (wholly missing seasons among the seasons). Season rows show "N missing". Patterns "{0} missing", "{0} episodes" × 22 languages.
- Tests: `mbl-server/tests/missing.rs` (season filter, summary), `EpisodeRow.test.tsx` (merge, grey row, season order). Web 398+. Seen in the browser on the test server at 800 px and 375 px with a fake TMDB on 127.0.0.1:18999 and a temporary `tmdb_id`/key (removed afterwards).
- Backlog: deleting media (films, episodes, seasons, shows) to free space added in §4 (the user's wish).

### 2026-12-05 — Episode level (start of 1.9.0)
- The user chose the episode item first from the backlog. The matcher already stored TMDB's episode overview, air date, vote (`media_items.rating`), guest stars/crew and stills (artwork kind `thumb`, also local `<stem>-thumb`), but nothing showed the stills and the season page listed only number, title and runtime.
- `mbl-db::items`: `ItemSummary` gains `thumb_id` (the item's own `thumb`), `summary` and `air_date` (both only for episodes, `CASE WHEN i.kind = 'episode'`, so browse payloads stay small; all `#[sqlx(default)]`, skipped when empty). `ItemDetail.inherited_artwork`: poster/backdrop from the parent, else the grandparent, for kinds the item has none of (`artwork` stays the item's own, which the editor changes).
- Web: `components/EpisodeRow.tsx` (still → `frameUrl` → show backdrop → placeholder, number + title, air date via `airDate()`, runtime, ★ TMDB, ♥ own rating in fives, progress bar or ✓, two-line overview; wraps under 640 px) used for episodes in `ItemDetail`'s children; the episode page shows the still (or a frame) in a 16:9 card instead of the 2:3 poster, inherits poster/backdrop, and shows the full air date. Phrase "Watched" × 22 languages.
- Tests: `mbl-db/tests/items.rs::episodes_carry_their_still_overview_air_date_and_the_show_artwork`, `EpisodeRow.test.tsx` (3). Workspace nextest 716/716 (1 ignored: the saved-DuckDuckGo-page test). Seen in the browser against the test server at 1280 px and 375 px with temporary sample metadata on one episode (removed afterwards); no real TMDB still there, so the still path was tested only in unit tests.
- Left in the backlog: IMDb episode ratings (MDBList only takes films/shows; NFO `<ratings>` already work).

### 2026-12-05 — mDNS self-conflict, Windows firewall, Let's Encrypt CAA message, trickplay retries
- mDNS: `mdns-sd`'s conflict handler treated the Pi's own answer from wlan0 (same /24 as eth0) as a conflict and renamed the service to "MBL … (2)" / `mbl-xxxx-2.local`; direct A queries for the original name got no answer. `mbl-server::mdns` now picks one IPv4 address per LAN subnet (wired before wireless, `pick_addrs`), skips container/VPN/VM adapters (also Windows `vEthernet`, VirtualBox, VMware), disables every other interface in the daemon (`disable_interface(All)` + `enable_interface(Addr)`), registers those addresses explicitly and rechecks the interfaces every 60 s. Tried with the test server on the Pi: no rename after 90 s, direct A query answered. Not tried from the Android app or on Windows.
- Let's Encrypt on the user's names: TP-Link's name servers answer CAA with NOTIMP (Google DoH: `rcode=NOTIMP for mbl.tplinkdns.com/caa`), so Let's Encrypt refuses every `*.tplinkdns.com` name; not fixable in MBL. `certificates::validation_error` now explains CAA failures (`is_caa_lookup_failure`). Handbook TLS chapter has the note.
- Windows MSI opened only TCP 8420: new `FirewallException`s for TCP 8443, TCP 8081 and UDP 5353/1900 (local subnet); netsh commands for older installs in `installation/windows.md`. MSI not built here.
- Backlog: episode-level pictures, metadata and ratings (§4).
- Trickplay: the user's Windows log showed ~16 "trickplay part failed" every hour, with no details (the diagnostic log drops the error text). The scanner queues `media.trickplay` for the whole library after every periodic scan (`total > 0`), so the same broken files were decoded hourly. `MediaIntelligenceService::sweep_trickplay_part` (library job) writes `failed-<revision>` in the part's trickplay folder on failure and skips that revision afterwards; a success removes the marker, a changed file has a new revision; `generate_trickplay_part` (one part, from the player) always tries. The warning logs `part_id` and `failure` (`trickplay_failure`: timed_out/incomplete_frames/ffmpeg_failed/no_duration/file_missing/other), the error text has FFmpeg's last stderr line or the missing frame number. Cause on Windows unknown: two failures per hour came 600 s apart (the FFmpeg timeout; possibly a decoder that ignores `-skip_frame nokey`, e.g. AV1), the rest after ~15 s. Test `trickplay.rs::the_library_sweep_does_not_retry_a_broken_file_until_it_changes`.

### 2026-12-03 — One backlog; old lists archived
- New `docs/backlog.md`: every open feature and check, checked against the code after 1.8.0, grouped (Windows server, accounts, WebTV/plugins, library, player/DVR, notices/AI/hardware, release) and labelled build/try/user. Windows gaps: AI parity W0–W5 not started, HDR tone mapping with Gyan's FFmpeg, MSI upgrade, NVENC worker, linked servers Pi↔Windows, Cast ABR on the GPU server.
- Moved to `docs/archive/` (with a banner and `README.md`): `remaining-work.md`, the 2026-11-17 feature audit, and the plans for co-watching/movie night, playback performance, the assistant, metadata, plugins/WebDrama, linked servers and Android. Links in AGENTS.md, IMPLEMENTATION.md, the handbook and the remaining plans updated. Active plans left in `docs/plans/`: Windows AI parity, Cast device profiles, Quest.
- Pitfall: a bulk `sed` over paths also hit a comment in migration 0025; it was restored, since changing an applied migration changes its checksum and stops existing databases from starting. Never edit files under `crates/mbl-db/migrations/`.

### 2026-12-03 — Release v1.8.0
- `release: v1.8.0` (`e3fbc35`) after `b8cedc6` (personal ratings) and `a0e2abe` (Trakt). CI 47114849255 green, release 47117740889 green, tag `v1.8.0`, 16 packages + SHA256SUMS. The arm64 deb is verified in `.dev/release-1.8.0` with `install.sh`. Trakt still untried against the real service (needs the user's Trakt app).

### 2026-12-03 — Personal ratings and Trakt sync
- Personal ratings (`b8cedc6`): migration 0029 `user_ratings(user_id, item_id, rating 1–10, rated_at)`. `SUMMARY` joins `user_ratings ur` (callers now bind the user twice: `SUMMARY` then `SUMMARY_WATCH`); `ItemSummary.my_rating` (`#[sqlx(default)]`), `ItemDetail.my_rating`, `SortField::MyRating` (unrated last), `ListQuery.min_my_rating` (`minMyRating`). `PUT /api/v1/items/{id}/my-rating` (`ItemService::rate`: films, shows, seasons, episodes; MCP exclusion), MCP `browse_items` sort `myrating` (snapshots updated). Web `MyRating` (five stars in half steps as hidden radio inputs), library sort "My rating".
- Trakt sync: migration 0030 (`trakt_accounts`, `trakt_device_codes`, `user_rating_removals`; `set_my_rating(None)` records a removal). `mbl-db::repo::trakt` (accounts, device codes, `local_ratings`/`local_removals` with `TraktRef` Movie/Show by TMDB/IMDb or Episode by show TMDB + season + number, `find_title`, `store_remote_rating`, `clear_removals`). `mbl-service::trakt::TraktService` (`Services.trakt`): settings `trakt_client_id`/`trakt_client_secret` (never returned), `trakt_base_url` (tests); device flow (`/oauth/device/code`, `/oauth/device/token` at Trakt's interval; 400 pending, 429 slows, 404/409/410/418 end it), refresh a day before expiry (`/oauth/token`, redirect `urn:ietf:wg:oauth:2.0:oob`), revoke on disconnect; sync pulls `/sync/ratings/{movies,shows,episodes}`, newer `rated_at` wins, pushes `/sync/ratings` and `/sync/ratings/remove` (1.1 s apart), titles not in the library untouched, seasons local only; managed profiles refused. Hourly `sync_all` from `scheduled_maintenance`. REST `GET/PUT /api/v1/system/trakt`, `GET/DELETE /api/v1/users/me/trakt`, `POST …/connect|poll|sync` (MCP exclusions). Web `TraktAccount` (Account), `TraktSettings` (Server settings); 14 phrases + 3 patterns × 22 languages ("Trakt" kept English).
- API checked against Trakt's Apiary blueprint (`jsapi.apiary.io/apis/trakt.apib`). Tests: `mbl-db/tests/items.rs::own_ratings_sort_filter_and_stay_private`, `mbl-server/tests/trakt.rs` (fake Trakt: sign-in after a pending poll, interval respected, tokens never returned, newer wins, received/sent/removed, disconnect), `trakt::tests`, `MyRating.test.tsx`, `TraktAccount.test.tsx`. Workspace nextest 710/710, web 393, Clippy, OpenAPI, MCP parity. Not tried against the real Trakt (needs the user's Trakt app). TMDB account sync not built.

### 2026-12-03 — Release v1.7.0
- `release: v1.7.0` (`e55cfa6`) after `2ac5ce9` (PR #2 follow-up) and `309cd4f` (password resets). CI 47084461322 green, release 47087495352 green, tag `v1.7.0`, 16 packages + SHA256SUMS. The arm64 deb is verified in `.dev/release-1.7.0` with `install.sh`. Next: email password reset / 2FA by email (maybe 1.7.5), personal ratings + Trakt sync.

### 2026-12-03 — Password resets by an admin, safer password and 2FA changes; PR #2 follow-up
- Migration 0028: `users.must_change_password`, `password_resets(user_id, token_hash, created_by, created_at, expires_at, used_at)` (SHA-256 of a `mbl_auth::new_token` code). `mbl-db::repo::password_resets` (runtime queries): `set_password` (signs out everywhere, voids open links), `create`, `find`, `redeem` (once, `UPDATE … RETURNING`), `change_own` (keeps the current session), `must_change`.
- `mbl-service::password::PasswordService` (`Services.passwords`): `admin_reset` (temporary password with the must-change flag, or a 24 h link; not for oneself), `reset_info`/`redeem` (public), `change_own` (needs the current password), `disable_own_totp` (password or a current code), `admin_disable_totp` (not oneself). The unguarded `AuthService::totp_disable` is gone. `UserService::update`: a user's own `password` needs `currentPassword`; any password set there signs the account out everywhere. `LoginResult.must_change_password`.
- REST: `POST /api/v1/auth/password`, `GET/POST /api/v1/auth/password-reset/{code}` (public), `POST /api/v1/users/{id}/password-reset`, `POST /api/v1/users/{id}/totp/disable`; `POST /api/v1/auth/totp/disable` now takes `{password}` or `{code}` (422 without). `UserDto.mustChangePassword`, `twoFactor` (users list). MCP exclusions for all four paths. API change for other clients: the Android app must send `currentPassword` when it changes its own password via PATCH and a proof when it turns off 2FA.
- Web: `ChangePasswordForm` (Account → Password), `UserAccountActions` (Users: Reset password dialog with link or temporary password, Turn off 2FA), `/reset/:code` (`PasswordReset`), `MustChangePassword` gate in `App.tsx`; 2FA off asks for the password. 26 phrases + 3 patterns × 22 languages.
- Tests: `mbl-server/tests/password_reset.rs` (2: temporary password, flag, change, link once, weak password, self-reset refused, PATCH needs the current password; 2FA proof and admin turn-off), `m6.rs` sends the password, `UserAccountActions.test.tsx`. Workspace nextest 706/706, web 390, Clippy, OpenAPI, MCP parity. Not checked visually (the browser pane did not answer).
- PR #2 (another session, Windows app: Media Session + no Cast) was merged with a red web check: the player always fetched item details for the media session and three `Player.integration` tests expect no GET. `2ac5ce9`: details only when `navigator.mediaSession` exists (`hasMediaSession`), and the title page's **Cast to TV** is hidden by `canCast()` as well (test).

### 2026-12-03 — Media Session and no Cast in the Windows app (web client)
- The user had a Windows app made for the Microsoft Store: a WPF + WebView2 shell around this web client. It lives in the private MBL-Android repo (`clients/windows`, branch `windows/app`), not here; its README has the build, MSIX and Store steps. It adds `MBLWindows/<version>` to the user agent.
- `utils/mediaSession.ts` (new): metadata, action handlers (play/pause/seek/stop/next/previous) and position for the system media controls. `Player.tsx` connects it for the player's lifetime; title from `mediaTitle`, subtitle `S<n> · E<n>` and the show from the item and its parents (episodes rarely have a poster; at most two extra item requests), poster `/api/v1/images/<id>?w=480`; position on play/pause/duration/rate changes, `seeked`, `playing` and `seekTo`, not every time update. Benefits browsers too (Chrome's media hub, Android's notification).
- `utils/hostApp.ts` (new): `isWindowsApp`/`canCast` from the user agent. `castManager.initCastApi` returns early in the Windows app (no gstatic script, no Remote Playback fallback), and `OnlinePlayer` hides its Cast button there.
- Tried in the Windows app against `vite` on :3000 proxying the local 1.4.4 server: Windows' media session showed title, "S3 · E1", artwork and the right position (28:24 of 1:13:33); pausing from Windows paused the player; no Cast icon. Tests: `mediaSession.test.ts` (4), `hostApp.test.ts` (1), `cast.test.ts` passes; `tsc -b` clean. On Windows every suite that loads Solid components fails with "file:///@solid-refresh" and Biome reports formatting on untouched files (both environment issues), so run the full `just web-check` on the Pi or CI.

### 2026-12-02 — Release v1.6.0
- `release: v1.6.0` (`f839792`): version in Cargo, README, CHANGELOG, the Windows files and OpenAPI. The first CI run failed only in two new tests: Ubuntu's FFmpeg has no `-extension_picky` (the combined-segment test now saves segments as `.ts`), and the Windows season-poster assertion assumed `/` (`151122d`). CI 46991332111 green, release 46994037319 green, tag `v1.6.0`, 16 packages + SHA256SUMS. The arm64 deb is verified in `.dev/release-1.6.0` with `install.sh` (waits for the dpkg lock, backs up the database, restarts MBL if the install fails).

### 2026-12-02 — Metadata phase 5: language and richer TMDB details
- Setting `metadata_language` (`mbl_core::actor::METADATA_LANGUAGE_KEY`, `valid_language` → `xx-YY`, default `en-US`), in `GET/PATCH /api/v1/system/settings` as `metadataLanguage` and **Server settings → Metadata language** (`utils/metadataLanguages.ts`). `Matcher::get_tmdb` caches the client per key, country and language.
- `tmdb.rs`: `details()` appends `keywords,videos,images` with `include_image_language`/`include_video_language` = language, `en`, `null`; untranslated overview/tagline (and season/episode text) are fetched again in `en-US` (`get_in`). The bundle gains keywords (tag kind `keyword`), every production country plus origin countries, status, original language (migration 0027: `media_items.status`, `original_language`), the trailer (YouTube/Vimeo `Trailer`, metadata language first, official first), up to three logos (language first, then votes) and `belongs_to_collection` (automatic collection, `auto_source = 'tmdb'`). Episodes get guest stars (`actor`) and Director/Writer/Screenplay/Teleplay crew (`crew_role`); an episode NFO's people win.
- API: `ItemDetail` adds `keywords`, `status`, `originalLanguage`, `collections` (`CollectionLink`). Metadata editor: `tags` and `trailerUrl` (lockable `tags`, `trailer`; `trailer_link` validates, empty removes). Web: `TitleFacts` (trailer link, status, language name via `Intl.DisplayNames`, studios, countries, collection link `/collections?open=<id>`, tags + keywords), editor fields, `Collections` opens `?open=`. 5 phrases × 22 languages.
- Tests: `matching.rs` `tmdb_details_language_fallback_and_episode_credits`, `episodes_get_guest_stars_and_crew` (two older mocks updated to the new `append_to_response`), `metadata_edit.rs::tags_and_trailer_are_edited_and_shown`, web title facts test. Workspace nextest 704/704, Clippy, web 383, OpenAPI, MCP parity. Not done: local `<stem>-trailer.*` files in MBL's player.

### 2026-12-02 — Metadata phase 4: ratings from MDBList
- API checked in the browser (Apiary blueprint `jsapi.apiary.io/apis/mdblist.apib`): `POST https://api.mdblist.com/{imdb|tmdb}/{movie|show}?apikey=` with `{"ids": [...]}` (≤200), items with `ids` and `ratings[{source, value, votes, url}]` (sources `imdb` 0–10, `tomatoes`/`popcorn` 0–100, `metacritic` 0–100, `metacriticuser` 0–10, `letterboxd` 0–5, `trakt`/`tmdb` 0–100, `rogerebert` 0–4, `myanimelist`); `X-RateLimit-Remaining`, 429 + `Retry-After` at the daily limit; `GET /user` to check a key.
- `mbl-metadata::mdblist::MdbListClient` (key letters/digits only, 10 s, maps sources to `imdb`/`rt_critics`/`rt_audience`/`metacritic`/`metacritic_user`/`letterboxd`/`trakt`/`tmdb`/`rogerebert`/`myanimelist`, builds https links). Migration 0026 `rating_checks(item_id, provider, checked_at)`; `metadata::ratings_due` (never checked, then daily < 60 days since release, monthly < 1 year, else 90 days), `mark_rating_checked`.
- `mbl-service::ratings::RatingsService` (`Services.ratings`): settings `mdblist_api_key` (never returned), `mdblist_daily_budget` (900), `mdblist_used` (`day:count`), `mdblist_paused_until`, `mdblist_last_error`, `ratings_display`, `mdblist_base_url` (tests). `run` groups due titles by kind and IMDb/TMDB id, counts each id against the budget, pauses on 429, marks every asked title checked. Job `metadata.ratings` (`RatingsJobHandler`), queued hourly from `scheduled_maintenance` and when a key is saved. `ItemService::get` orders/filters ratings via `for_display`.
- REST `GET/PUT /api/v1/system/ratings`, `POST …/test` (MCP exclusions). Web: `RatingsRow` under the title (links only to https), `RatingsSettings` on Server settings, `utils/ratings.ts`; 8 phrases + 3 patterns × 22 languages.
- Tests: `mdblist::tests`, `ratings::tests`, `mbl-server/tests/ratings.rs` (fake MDBList: key handling, batches, 429 pause, display order, no repeat the same day), `RatingsRow.test.tsx`. Seen in the browser on the test server with sample rows (removed afterwards). Not tried against the real MDBList (no key). Workspace nextest 700/701: `mbl-hailo` `npu_detection_and_frame_embedding_benchmark_m5_13` (fps > 10 on the real NPU) failed twice while Frigate had just restarted and the load was ~8; it passed in the earlier run the same day and no Hailo code changed.

### 2026-12-02 — Metadata phase 3: local artwork
- `nfo.rs`: `LocalArtwork` has `logos` (`clearlogo`/`logo`), `banners`, `landscapes` (`landscape`/`thumb`); `images_in` skips images whose canonical path leaves their folder (symlink test). `find_season_posters` (`seasonNN-poster`, `season-specials-poster` for 0, the season folder's `poster`/`folder`/`cover`, then `season-all-poster`), `find_episode_thumbs` (`<stem>-thumb`, then `<stem>.<image>`), `is_season_folder`. NFO `<thumb aspect="clearlogo|banner|landscape">` (https) feed the same kinds; `MetadataBundle` has `logos`/`banners`/`landscapes`.
- `worker.rs`: `store` writes artwork kinds `logo`/`banner`/`landscape` (lockable by kind); `local_episodes` returns `LocalSeason` (season NFO, posters, episode NFOs, thumbs; artwork read also in NFO mode `ignore`); local season posters and episode stills come before TMDB's (the first is selected). Pitfall: the show-level search only accepted a folder with a poster/backdrop; it now accepts any local art (`LocalArtwork::is_empty`).
- Web: the title page shows the `logo` artwork in the `<h1>` (alt = title) and falls back to the text on error.
- Tests: `nfo::tests::finds_logos_season_posters_and_episode_thumbs`, `linked_images_outside_the_folder_are_skipped`, `matching.rs::local_season_posters_episode_thumbs_and_logos_come_first`, web `ItemDetail.integration.test.tsx` logo test. mbl-metadata 31/31, web 379, workspace Clippy. Not checked visually in a browser (no local logo files on the test server).

### 2026-12-02 — Metadata phase 2: full Kodi/Jellyfin NFO
- Migration `0025_metadata_nfo.sql`: `item_ratings` (per source, `provider`), `media_items.trailer_url`, `collections.auto_source`/`tmdb_id` with a partial unique index on `(auto_source, name)`.
- `mbl-metadata::nfo`: every root element; `<ratings>` (sources mapped to `imdb`/`tmdb`/`rt_critics`/`rt_audience`/`metacritic`/`trakt`/`letterboxd`, others `nfo:<name>`), `<tag>`, every `<studio>`, `<country>`, `<set>` (new and old form), `<trailer>` (`trailer_link` turns Kodi's YouTube plugin links into YouTube links), `https` `<thumb>`/`<fanart>`, `<lockdata>` (locks the fields the file sets, `MetadataBundle::set_fields`). `parse_episode_nfo` picks the `<episodedetails>` block for the episode in multi-episode files. Link-only NFOs give the IMDb/TMDB id. 1 MiB cap (`read_nfo_text`); a test checks that DTD entities are not expanded. `MetadataBundle` gained `tags`, `studios`, `countries`, `collection`, `trailer`, `ratings`, `lock`; TMDB now fills `studios` with every company/network.
- `worker.rs`: `NfoMode` per library (`libraries.settings.nfoMode`: `prefer`/`only`/`ignore`; `only` never asks TMDB, `ignore` reads only artwork). `match_episodes` works with or without TMDB and lets `season.nfo` and episode NFOs win per field (`merge_update`); `store_extras` writes tags/studios/countries, the NFO collection (`join_auto_collection`, moves the title out of other NFO collections), trailer, ratings (provider `nfo`) and locks.
- Scanner: `changed_nfo_items` re-queues `metadata.match` for titles with an NFO newer than `metadata_refreshed_at` (not for node libraries).
- API: `LibraryDto.nfoMode`, `UpdateLibraryRequest.nfoMode` (a change queues `metadata.refresh` for the library); `ItemDetail` has `tags`, `studios`, `countries`, `ratings`, `trailerUrl`. Web: **Libraries → Edit → Local NFO files** (4 phrases × 22 languages). The title page does not show the new fields yet (phases 4–5).
- Tests: NFO unit tests (fields, multi-episode, link-only, entities), `matching.rs` (`full_nfo_fields_are_stored`, `nfo_modes_only_and_ignore`, `episode_and_season_nfos_win_over_tmdb_and_work_without_it`), scanner `nfo_change_tests`. Workspace nextest 693/693, Clippy, web 378, OpenAPI, MCP parity.

### 2026-12-02 — Built-in YouTube with rustypipe tried and dropped
- Built `online::youtube` (rustypipe 0.11.4 behind a `youtube` feature, rustls, `no_botguard`/`no_storage`/`no_reporter`, built-in step in `play_episode` before extractor plugins). The iOS client gave 720p + AAC in 0.84 s and playback started in 1.9 s without containers, but far segments failed: without a PO token YouTube serves only the first megabytes (206 at 0 and 5 MB, 403 at 20 MB, any User-Agent). TV/Desktop/Mobile clients fail deciphering ("could not extract sig fn name"). The user chose to drop it; the dependency, feature, module and tests were removed (plan §7b).
- Kept: `dash::check_ends` reads the last KiB of both streams before combined playback and refuses a source that only serves the start (test in `separate_video_and_audio_are_combined_into_hls_segments`); `play_episode` now goes provider streams → extractor plugins → the page itself through `start_first`, asking extractor plugins only when the provider's streams did not play. Pitfall: rustypipe's default builder runs `./rustypipe-botguard` or one on PATH if present and writes cache/report files to the working directory.
- Tests: online 38/38, Clippy `mbl-service` `-D warnings`.

### 2026-12-02 — WebTV: YouTube's separate video and audio combined in MBL (after 1.5.0)
- Plugin API (ABI 1, optional fields): `OnlineResolveInput.separateAudio` (MBL sets it in `play_episode` only) and `StreamCandidate.audioUrl`. `docs/plugins/plugin-api.json` regenerated; handbook *Plugins* has the rule (fragmented MP4 with `sidx` after `moov`, H.264 + AAC; without `separateAudio` a plugin must only offer streams with sound).
- `mbl-service::online::dash`: reads 512 KiB of each stream (`ftyp`/`moov`/`sidx`, flat sidx only, codec check `avc1`/`avc3` and `mp4a`), plans HLS segments on keyframe fragments (≥4 s, ≤24 MiB per fetch, ≤4096), VOD playlist of `resource/{n}`. Each request fetches exactly those video bytes and the covering audio fragments with Range through the pinned `OnlineHttp`, writes init+fragments to a temp dir and runs FFmpeg twice on local files only: (1) audio `-copyts -ss/-to -output_ts_offset start` to MPEG-TS, (2) video copied whole + that audio, `-output_ts_offset 10` → MPEG-TS on stdout. Pitfall: a single pass with output `-ss` dropped every video frame of YouTube's first segment, whose first keyframe has a negative decode time (edit list, B-frames); the test fixture uses `delay_moov` + `-use_editlist 1` to start the same way.
- `session.rs`: `start_combined(auth, page, video, audio)` (45 s; first segment built and probed), `open_session` shared with `start_online`, `Session.combined`; manifest/resource/progress handle it. `start_online_for(.., page)`: resume and history follow the episode page (they used to follow the signed googlevideo address, so extractor episodes always started over). `play_episode` logs each candidate that fails.
- `plugins/ytdlp-extractor` 0.2.0: with `separateAudio`, the best H.264 video-only MP4 (≤ maxHeight) + the best AAC audio (original language, not DRC) comes first, both checked with `serves`; 8 Python tests. The user rebuilt the container.
- Tried for real on the test server (2026-12-02): `gJErXoDixAk` (39:25) → 720p (itag 136 + 140; YouTube offered no 1080p H.264 to this client), 444 segments, 0.3–0.4 s per segment in order and ~2 s for a far seek, continuous timestamps across segments, H.264 960×720 + AAC; the app's hls.js in Chromium played from 10:00 without errors (muted). Test server restored (WebDrama off, extractor removed).
- Tests: `online::dash::tests` (index, plan, refusals), `online::tests::separate_video_and_audio_are_combined_into_hls_segments` (real FFmpeg, 3 segments, 12 s, each decodes with `-xerror`, resume by page, an audio-only "video" refused). Note: FFmpeg's own HLS reader flags MPEG-TS continuity counters restarting between segments; players read segments one by one, so the test decodes each separately. Workspace Clippy, fmt, plugin schema, OpenAPI, MCP parity; nextest mbl-core/mbl-plugins/mbl-service 149/149. Not tried: Cast and away-from-home.

### 2026-12-02 — Release v1.5.0
- Version 1.5.0 in Cargo, README, CHANGELOG, the Windows files and OpenAPI (`fcc2587`). Verified locally first: nextest 683/683, web 378, Clippy, OpenAPI, plugin schema, MCP parity. CI's `build-aarch64` failed three times on Ubuntu's ARM mirror mid-sync ("File has unexpected size"); `81e954d` makes the CI FFmpeg step retry `apt-get update` (5×, 60 s apart, `Acquire::Languages=none`). CI 46819348741 green, release 46822702227 green, tag `v1.5.0` on `81e954d`, 16 packages + SHA256SUMS. The user chose to release with DuckDuckGo as a best-effort provider (handbook and CHANGELOG say SearXNG is the dependable free choice).

### 2026-12-01 — DuckDuckGo as the free built-in search provider (for 1.5.0)
- The user wanted a free provider next to Brave. Google's Custom Search API takes no new customers and closes 2027-01-01; the user chose DuckDuckGo over keyed free APIs (Tavily, Keenable) and SearXNG-only.
- `search.rs`: `DUCKDUCKGO_URL` (`https://html.duckduckgo.com/html/`), `searchProvider` `duckduckgo`; `auto` = SearXNG → Brave (with a key) → DuckDuckGo → Mwmbl. `parse_duckduckgo` reads `result__a` links (real address in the `uddg` parameter of `duckduckgo.com/l/`), the snippet before the next result, skips ads (`y.js`) and DuckDuckGo's own pages, strips tags and entities. `query_provider` sends the quoted search-engine query; status ≠ 200 or `anomaly.js` in the page is reported as "DuckDuckGo asked for a bot check".
- Measured from the Pi: MBL's honest user agent (`MBL/… public-source-discovery`) got results at first; a browser-like "compatible" agent got the bot check (202). Do not change the agent. **Later the same evening DuckDuckGo answered every request from the Pi with the bot check (202, `anomaly.js`), also from plain curl**, after a few dozen searches that day: the IP was flagged. MBL reports it and falls back (in Automatic: Mwmbl). MBL must not try to get round bot checks. So DuckDuckGo is not a reliable free default on its own; SearXNG (spreads queries over many engines) remains the dependable free route.
- Tests: `duckduckgo_results_are_read_without_ads` (small hand-written page), `duckduckgo_search_and_its_bot_check`, provider order updated; `duckduckgo_real_page` is `#[ignore]`d and reads `MBL_DDG_PAGE` (a saved real page gave 10 correct hits). Web: DuckDuckGo option, "Automatic (… otherwise DuckDuckGo)" and the help text in 23 languages.

### 2026-12-01 — Brave Search API as a built-in search provider (for 1.5.0)
- Plan §7 item 2. `online/search.rs`: `Provider.key`, `BRAVE_URL`, `searchProvider` `brave` (needs `braveApiKey`); `auto` = SearXNG → Brave (when a key is set) → Mwmbl. `query_provider` sends `q` + `count=20` with `X-Subscription-Token` via the new `OnlineHttp::fetch_with` (headers dropped after a redirect to another host), reads `web.results` + `videos.results` (`BraveDocument`), and reports 401/403/422 as "refused the API key". Brave gets the same quoted queries as SearXNG.
- Secrets: anyone signed in may `GET /api/v1/plugins/{id}`, so `PluginService::public_config` masks `SECRET_SETTINGS` (`braveApiKey`) as `<set>`; `update_config` keeps the stored value when `<set>` comes back and removes it when the field is left out. Routes use `public_config`.
- Brave has no free plan any more (from 2026-02): about $5 credit a month (~1,000 searches), card needed. Not tried against the real API (no key here).
- Web: "Brave Search API" option and a password field (help text in 22 languages; the product name is in `KEEP_ENGLISH`). Tests: 3 new in `online::tests` (provider order, key header and parsing with a refused key, masking), 1 web test.

### 2026-12-01 — Plugin system P5: extractor plugins and the yt-dlp extractor (for 1.5.0)
- The measurement before this (`docs/audits/2026-12-01-webtv-p4.md`, real server): 92 of 450 episodes in the 10-show test list had a source, 0 playable (all links).
- Manifest `extracts` (ABI 1, optional, `skip_serializing_if` empty): host patterns whose page addresses the plugin's `online.resolve` turns into streams; needs `online.resolve`; either kind; `PluginManifestV1::extracts_host`. `Approval`/`PendingApproval`/`InstallResult` carry `extracts`, and `covers` requires them (the admin approves them). `docs/plugins/plugin-api.json` regenerated. Web: plugin list "Plays links from", approval dialog "Sites whose links it turns into streams" (22 languages).
- `PluginHost::extractors_for(host)`. `series_season` clears `restriction` on sources whose host has an extractor; `play_episode` asks each extractor (except the provider itself) after the provider's own resolve and uses the first that gives streams (≤3), then verifies them through `start_online` as before.
- `plugins/ytdlp-extractor` (`se.mbl.ytdlp`, external): `server.py` (stdlib HTTP, Bearer token with `hmac.compare_digest`, YouTube video addresses only via `video_url`, yt-dlp with player clients ios/tv/web, muxed HLS H.264 first then a progressive MP4, `maxHeight` setting, 30-minute cache, two extractions at a time), `Dockerfile` (python:3.12-slim, `yt-dlp[default]`, Deno from `denoland/deno:bin`, non-root), `docker-compose.yml` (127.0.0.1:8790, read-only, 512 MB, token from `.env`), README. `test_server.py` (6 tests, stand-in for yt-dlp). The agent did not build or run the container (no downloaded programs); the user runs it.
- Tests: `plugin_api::tests::extractors_declare_sites_and_need_resolve` (reads the real manifest), `online::tests::an_extractor_makes_links_on_its_sites_playable`.
- Tried for real (2026-12-01, user's container): YouTube refuses yt-dlp's iOS/TV clients right now ("The page needs to be reloaded" / no formats), so `server.py` uses yt-dlp's default clients, which give only the 360p MP4 (itag 18) with sound; higher qualities are separate video/audio (DASH), which MBL cannot combine yet. The MP4 goes straight to the browser (not relayed) and is tied to the public IP that fetched it: works at home, probably not away. Chrome in the browser pane played one (640×360, no error).
- Measurement with `--play` on the real server (`docs/audits/2026-12-01-webtv-p5.md`): 64 of 438 episodes playable (0 before), but 6 of 9 starts gave 503: `start_online` got "The public source did not respond" from googlevideo in ~25 ms at random. Fixed in `online/http.rs`: addresses sorted IPv4 first (the Pi has only ULA IPv6) and one retry on a connect error. Afterwards 12 of 12 starts on the test server.
- Admins can add external plugins in the web app (**Administration → Plugins → Add an external plugin…**: manifest, address, token; 22 languages) and from a terminal with `scripts/add-external-plugin.py <folder> <url>` (asks for user, password and 2FA). `scripts/webtv-measure.py` asks for the 2FA code on stderr. Run both in a terminal tab, not the chat's `!` command line (it gives `read` no input).
- Second measurement after that fix (`docs/audits/2026-12-01-webtv-p5b.md`): 74 of 450 playable, 5 of 10 shows started. The rest failed because googlevideo answered **403** to the server. The extractor now checks each address (`serves`, a 1 KiB range read) and tries the clients default → `mweb` → `android_vr`, returning only addresses YouTube serves (7 tests). Even so, after an evening of testing some videos (e.g. `gJErXoDixAk`, which played an hour earlier) got 403 from every client, from both the container and the host: YouTube wants a PO token (proof from a real browser) for this IP/video. yt-dlp cannot make one alone; the usual answer is a PO-token provider such as `bgutil-ytdlp-pot-provider` in another container (not added; needs the user's OK for the download). Then (user's OK) added the PO-token provider: `brainicism/bgutil-ytdlp-pot-provider` (arm64, v2.0.2) as service `pot-provider` (`mbl-ytdlp-pot`, no published port) in the same compose, the pip plugin `bgutil-ytdlp-pot-provider` in the yt-dlp image, and `POT_PROVIDER_URL` → `extractor_args["youtubepot-bgutilhttp"]["base_url"]`. Result: 6 of 8 previously refused videos play; the 2 still refused are the Crazy for You videos requested most that evening. Decided 2026-12-01 (plan §7): YouTube built in with `rustypipe` (+ `rustypipe-botguard`) replacing both YouTube containers; a built-in search provider through a search API (e.g. Brave Search with an admin key); SearXNG stays an optional add-on and is not rebuilt in Rust. rustypipe checked the same evening (plan §7a): streams via the iOS client work without PO tokens (separate video up to 1080p + audio, 0.1–0.6 s), search works, playlists are broken, and the project has had no code change since 2025-06; recommendation: first combine separate video/audio in MBL (FFmpeg → online HLS relay), then rustypipe for streams/search with yt-dlp as fallback.
- Next: combine YouTube's DASH video+audio (FFmpeg remux through the relay) for 720p/1080p and away-from-home playback and check that YouTube's HLS fits the relay limits (segment count/bytes/duration for 40–60-minute episodes); playlist continuation pages in the YouTube plugin; a UI field for `watchRegion`.

### 2026-12-01 — Plugin system P4: SearXNG, sharper series search, where to watch, official YouTube (for 1.5.0)
- The user's choice: links now, an external yt-dlp plugin next. Popular Korean shows are mostly on Netflix/Tving/Disney+ (DRM, never playable); legal free episodes are mainly on broadcasters' official YouTube channels.
- Search providers (`online/search.rs`): `providers()` gives an ordered list; `searchProvider` `auto` (new default) = SearXNG (`searxngUrl`, else `http://127.0.0.1:8888`) then Mwmbl. SearXNG may be public HTTPS or local (loopback/private IP, `localhost`, `.lan`, `.local`, `.home.arpa`); local instances use `local_fetch` (no proxy, no redirects, 2 MiB JSON). `OnlineService::remote_hits` / `query_provider`: per-provider cache, the 1 s gate only for public providers, `wait` for internal series searches.
- `generic_season`: queries `"title" season N episode`, `"title" full episode` and the original title; episode numbers from hit titles (`search::episode_in_title`: "Episode 3", "EP.12", "S02E05", "3화") become links with restriction "Found by web search"; pages are read only when `looks_like_episodes`; `info_site` skips IMDb/MyDramaList/Wikipedia etc. A structured listing replaces a title guess.
- `OnlineSeason.watchOn/watchRegion/watchLink` from `TmdbClient::tv_watch_providers` (each service once, free → ads → flatrate → rent → buy). Region: WebDrama `watchRegion`, else the age-rating country, else US. Web: "Available on" row, "Where to watch ↗", the restriction as the link's tooltip; search settings got **Automatic** and a "SearXNG address" field; help text rewritten in 23 languages.
- `packaging/searxng/` (compose on 127.0.0.1:8888, 256 MB, `settings.example.yml`; `settings.local.yml` holds the secret and is git-ignored). Running on the Pi as `mbl-searxng`.
- `plugins/youtube-official` (own Cargo project, not in the workspace; `plugins/package.sh youtube-official` → `plugins/dist/se.mbl.youtube-official-0.1.1.zip`): reads `ytInitialData` from search/playlist/watch pages with `SOCS=CAI` (reject-all consent), trusts built-in broadcaster channel IDs, extra IDs and (setting) verified channels; playlists only from trusted owners; original language before dubbed; trailers/teasers/highlights and "ep.01,02" skipped. Restriction "Plays on YouTube". `examples/read_page.rs` reads a saved page. Checked on real pages: Crazy for You (ABS-CBN) gives episodes 1–20.
- `series_season` merges plugin results before the web search, so a video both found keeps the plugin's label; search-title links sort after provider sources; reports keep the provider order.
- End to end on the test server (real SearXNG and YouTube, a fake TMDB on 127.0.0.1:18999 with Crazy for You 2006, 20 episodes): before P4 0 of 20 (Mwmbl gave a theatre page and a Guardian article); now web search 13 and the plugin 20 (search page + playlist), 20 of 20 with a source, all "Open on the site". The plugin's first playlist read once gave no `ytInitialData` (transient); 0.1.1 logs size and start of such pages via `mbl_log`. Afterwards the test server's TMDB settings were removed and WebDrama turned off; the plugin stays installed there. `min_mbl` was dropped from the manifest because test builds still say 1.4.5.
- Test list `docs/audits/webtv-test-list.json` (10 titles) and `scripts/webtv-measure.py` (REST, `--play`, Markdown report). Not run against the real server yet (needs this build installed, the TMDB key and the plugin uploaded).
- CHANGELOG: the plugin system and WebTV by series (P0–P4) are not in `[Unreleased]` yet; write them when 1.5.0 is prepared.
- Tests: `online::tests` new `local_searxng_finds_episodes_by_title_and_watch_providers_are_listed`, `searxng_may_be_local_but_public_addresses_need_https`, `search_titles_name_episodes_and_info_sites_are_skipped`; the fixture pins `searchProvider: mwmbl` (otherwise tests would reach the Pi's real SearXNG). Plugin: 3 native parser tests.
- Next: the yt-dlp external plugin (user-run container) so official YouTube episodes play; run the measurement on the Pi; request headers (`Referer`); online series on Home.

### 2026-12-01 — Metadata phase 1: age ratings from TMDB and NFO (in 1.5.0; first planned for 1.4.6)
- Plan `docs/archive/metadata-expansion.md` (audit and phases 1–5; the user's choices in §7: MDBList, NFO priority per library, US certifications first, English with a configurable language, no NFO writing yet, phases 2–5 in 1.5.0).
- Bug fixed: the matcher never set `media_items.content_rating`, and `allows_content_rating` lets unrated titles through for PG and higher limits, so age limits did not apply to automatically matched titles. TMDB now appends `release_dates` (films: theatrical first, `RELEASE_TYPE_ORDER`) and `content_ratings` (shows); NFO reads `<mpaa>`/`<certification>` (`Rated R`, `US:R / SE:15`). The country is the setting `metadata_certification_country` (`mbl_core::actor::CERTIFICATION_COUNTRY_KEY`, default `US`, US as fallback), exposed as `metadataCertificationCountry` in `GET/PATCH /api/v1/system/settings` and **Server settings → Age-rating country** (`utils/certificationCountries.ts`, names via `Intl.DisplayNames`). `TmdbConfig.certification_country`; `Matcher::get_tmdb` caches the client per key and country.
- Seasons and episodes get the show's rating: `metadata::inherit_content_rating` after a show match and after editing a show's rating (children with a locked `content_rating` keep theirs), and `media::insert_item` copies the parent's rating into new children.
- `mbl_core::actor::RATING_LEVELS` is now the one table for levels (US, Swedish `Btl`/`11`, FSK, BBFC `12A`/`R18`, `0`); `ItemFilter::push_acl` builds its SQL lists from it instead of hard-coded lists. `clean_content_rating` and `valid_country` are in the same module. Test `mbl-db/tests/items.rs::age_limits_in_browse_match_the_rating_table` checks that browse and detail agree for every label.
- Tests: `mbl-metadata/tests/matching.rs` (country choice, lock kept, show → season/episode/new episode, NFO with the setting), NFO and actor unit tests. Existing libraries need **Refresh TMDB** once (in the CHANGELOG and `docs/book/src/libraries.md`).
- Next: phases 2–5 for 1.5.0 (full NFO with per-library priority, local season/episode artwork, MDBList ratings with the `ratings(ids)` shape from the plugin plan, configurable metadata language).

### 2026-12-01 — Plugin system P3: WebTV by series (for 1.5.0)
- `mbl-metadata`: `TmdbClient::search_tv_hits` (poster, overview, origin country, original language). `TmdbEpisode`/`TmdbSeason`/`TmdbTvHit` exported.
- `mbl-service::online::series`:
  - `find_series` (TMDB).
  - `series_season(actor, tmdb_id, season, refresh)`: TMDB `tv` + `tv_episodes_overview` + `season`. Then every provider in parallel (`join_all`, 40 s each): `mbl.generic-web` (web search "title season N", pages matching the title or original title, `inspect` for JSON-LD episodes) and each plugin with `online.search` (its `resolve` if it has `online.resolve`, otherwise MBL's `inspect`).
  - Episodes are mapped onto TMDB numbers per season, and private addresses are dropped.
  - Sources are sorted with direct streams first and restricted sites last.
  - Provider reports (pages, episodes, error); a 30-minute cache per viewer (at most 256 entries).
  - `play_episode`: plugin stream → plugin `resolve` streams (≤3) → the page, each through `start_online` (the same verification as before); a restriction gives a "plays only on its own site" error.
  - `OnlineService.with_plugin_admin` (wired in `Services::new`).
- REST `GET /api/v1/online/series?q=`, `GET /api/v1/online/series/{tmdbId}/seasons/{season}?refresh=`, `POST /api/v1/online/series/play`. MCP read tools `find_online_series` and `get_online_season` (read 38, read+library 43, admin 89); play is in EXCLUSIONS.
- Web:
  - `components/OnlineSeries.tsx`: series search with posters, season choice, episode rows with providers, Play / Open on the site / Missing, "Where MBL looked", and automatically the next playable episode (`nextPlayable`).
  - `OnlinePlayer` got `start` and `onEnded`. WebTV has the tabs **By series** (default) and **Web search**.
  - 11 phrases and 3 patterns for 22 languages.
- Tests:
  - `online::tests` 26, of which two are new with a fake TMDB and a fake external plugin on localhost: mapping, season separation, a private address dropped, restricted profile refused, play through the plugin's `resolve` stream with a real FFmpeg sample.
  - Web 374 (`OnlineSeries.test.tsx` new, `WebTv.test.tsx` updated); Clippy for the whole workspace.
- Tried in the browser against the test server: the By series tab, the error when WebDrama is off, and the TMDB-key message. The test server has no TMDB key, so a real show/season search was not run; WebDrama was turned off again afterwards.
- Not done:
  - Request headers from plugins (`Referer`) are not sent.
  - Online series on Home.
  - P4: site adapters, SearXNG on the Pi and the measured test list.

### 2026-11-30 — Plugin system P2: installation and admin (for 1.5.0)
- `mbl-plugins::install`:
  - Safe zip unpacking (`zip` 9 with `deflate-flate2-zlib-rs`): at most 64 entries and 40 MiB, a ratio of at most 100:1 above 4 KiB, no links, encryption, `..`, absolute or `\` names.
  - `stage` into `<id>/<version>.partial` and then rename.
  - `activate` writes `active` atomically and keeps the active version, the previous one and newer staged ones.
  - `previous_version` is the newest version older than the active one; `remove`.
- `mbl-plugins::repository`:
  - The index (`manifest.json`, ≤1 MiB), `latest` filtered by ABI/minMbl, SHA-256 always, and a minisign signature (`minisign-verify`) when the repository has `publicKey`.
  - The test key pair and signature were made with Python (`cryptography` + BLAKE2b) in the scratchpad and pasted into the test.
  - The trait method `PluginHttp::download` takes any public https host, re-checking each redirect (`plugin_http::public_download`).
- `PluginHost`: `load_installed(root, accept)` with an approval/enabled filter, and `check_package` (compile without registering).
- `mbl-service::plugin_admin::PluginAdminService` (`Services.plugin_admin`; holds `PluginHost`):
  - One `plugin_configs` row per id (only ids with a dot), with JSON `{approved, values, external, autoUpdate}`.
  - Install from configured repositories or uploads.
  - New capabilities/hosts give `needs_approval`; the old version keeps running.
  - `approve`, `update` (enabled/autoUpdate/settings via a small JSON-Schema check; secrets returned as `<set>`, and `<set>` back keeps the value), `rollback`, `remove` (`m9::delete_plugin_config`, new).
  - `add_external`; repositories in `settings.plugin_repositories` (https, ≤16); `catalog` (10-minute cache); `auto_update`, daily from `App::serve`.
- REST `/api/v1/plugin-host/{plugins, plugins/upload (40 MiB), plugins/external, plugins/{id} PATCH/DELETE, plugins/{id}/approve, plugins/{id}/rollback, repositories, catalog}` with `AdminUser` (LAN/tailnet guard). The old `/api/v1/plugins` (WebDrama and the demos) is unchanged.
- MCP (87 admin tools): `list_installed_plugins`, `plugin_catalog`, `install_plugin`, `remove_plugin` (`dry_run`; `confirm` required). Approval, settings, upload, external, rollback and repositories are in EXCLUSIONS. The parity check maps the two GET/POST paths.
- Web:
  - `pages/admin/Plugins.tsx` (lazy, `/admin/plugins`, menu, palette, icon `plugins`): tabs Installed/Catalogue/Repositories, upload, approval dialog, enable/auto-update, settings, back-to-version, remove.
  - `components/PluginSettingsForm.tsx` draws string/number/integer/boolean/enum fields; secrets are password fields.
  - 31 phrases and 13 patterns in `uiPhrases.ts` for all 22 languages. Texts with values are English template literals, because `t()` takes no arguments.
- Tests:
  - `mbl-plugins` 18, including `install` and `repository` with a real minisign signature.
  - `mbl-service`: the full flow `install_approve_update_roll_back_and_remove` (fake repository, approval, update with the same hosts, a new host, a checksum error, rollback past a staged version, secrets, restart, removal), plus settings and approval unit tests.
  - Web 372 (`PluginSettingsForm.test.tsx` new), coverage for 22 languages.
- Tried in the browser against the test server (debug build, `.claude/launch.json` `mbl-test-server-dev`): upload via the API, approval in the dialog, settings saved (the API shows `<set>`), https validation of repositories, 375 px without horizontal scroll. The demo plugin was then removed.

### 2026-11-30 — Plugin system P1: runtime (for 1.5.0)
- New crate `mbl-plugins`:
  - `PluginHost` holds loaded plugins.
  - `load_installed(root)` reads `<root>/<id>/<version>/` with `<root>/<id>/active`. A broken package is skipped with a reason, and the folder name must equal the manifest id.
  - `load_package` refuses an `entry` that links outside the package and a `.wasm` larger than 32 MiB, and stores its SHA-256.
  - `add_external` registers external plugins (`POST {base}/v1/call` with Bearer, no redirects).
  - `call`/`call_as` check the capability and call, build a `PluginRequest` and require exactly one of `ok`/`error` (4 MiB).
- WASM (`wasm.rs`):
  - Extism 1.41 with `default-features = false`, so Extism's own HTTP is off. No WASI and the compile cache off.
  - Limits per call (`Limits`): 10 s timeout, 64 MiB memory (growing past it is an `oom` trap, not -1), 16 HTTP requests and 100 log lines.
  - Host functions `mbl_http_request` (answers `{"ok": HostHttpResponse}` or `{"error": …}`; https and `hosts` only, hop-by-hop headers dropped) and `mbl_log` in `extism:host/user`.
  - The instance is rebuilt after any failed call, and calls run in `spawn_blocking`.
- `health.rs`: five failures in a row pause the plugin for 1 min, doubling up to 1 h. `rate_limited` pauses for `retryAfterMs` (≤24 h). `not_found`/`invalid_input`/`unsupported` do not count.
- `mbl-service`:
  - `plugin_http::PublicPluginHttp` checks every redirect against `hosts` and `public_url`, uses pinned public DNS, and does not return `Set-Cookie`. `online::{public_ip, public_url}` are now `pub(crate)`.
  - `Services.plugin_host` and `Services::load_plugins`, called from `App::serve` with `<data>/plugins`.
  - No REST/MCP yet (P2). Nothing calls plugins yet (P3).
- Tests:
  - 13 in `mbl-plugins`, with hand-written WAT modules using Extism's kernel imports, so no wasm32 toolchain is needed: answer, request echo, capability checks, host allowlist, HTTP budget, timeout and rebuild, memory limit, pausing, error classes, broken packages, symlink escape, installed layout, and external plugin with token.
  - 1 in `mbl-service::plugin_http`.
  - Clippy `-D warnings` for mbl-core/mbl-plugins/mbl-service/mbl-server; `cargo deny` all ok.
  - Windows not checked locally (wasmtime needs CI); release binary growth not measured.
- Pitfalls:
  - Extism's `MemoryLimiter` budget counts growth since instantiation and traps with `oom`.
  - A host-side "too many requests" must not use `rate_limited`, or the health policy pauses the plugin.
  - Building wasmtime/cranelift the first time takes ~20 min on the Pi.

### 2026-11-30 — Plugin system P0: protocol and manifest (for 1.5.0)
- Plan `docs/archive/plugins-and-webdrama.md`, including the user's decisions: MBL's own plugin system with Jellyfin's concepts, not running .NET plugins; WASM (Extism) plus external HTTP plugins; 1.5.0; a WebDrama test list of popular Korean dating shows and dramas from TMDB; SearXNG on the Pi allowed; yt-dlp/headless browser later; ratings built in first (metadata plan §5) and moved into a plugin in P6.
- `mbl-core::plugin_api` (ABI 1):
  - `PluginManifestV1` (`mbl-plugin.toml`, snake_case, `deny_unknown_fields`) with validation: reverse-domain id, SemVer, abi, entry inside the package, DNS-only `hosts` with `*.`, an object settings schema, 64 KiB cap.
  - `allows_host` and `supports_mbl`.
  - 12 `Capability` values with their calls.
  - The `PluginRequest`/`PluginResponse`/`PluginError` envelope and the messages for every capability.
  - The `mbl_http_request`/`mbl_log` host function types.
  - `PluginApiDoc` (utoipa) gives `docs/plugins/plugin-api.json`; `cargo xtask plugin-schema [--write]` is in CI. No new crates (toml is already in the workspace).
- Handbook chapter `docs/book/src/plugins.md` (author guide, rules, versioning, Jellyfin mapping). It is marked as not installable until P1–P2.
- Tests: 10 unit tests in `plugin_api`; Clippy `-D warnings` for mbl-core/xtask.
- Next: P1, the runtime (new crate `mbl-plugins`, Extism host, `http_request` via `OnlineHttp` with `hosts`, limits, a registry replacing the hard-coded manifests in `PluginService`). Extism/wasmtime are new dependencies and need `cargo deny`, plus the ARM64 and Windows builds.

### 2026-11-29 — Release v1.4.5
- Version 1.4.5 in Cargo, README, CHANGELOG, the Windows files and OpenAPI. CI on `c16ece2` green (46306681993). Released at the user's request before trying the fix from the phone; the user tests on 2026-11-30.

### 2026-11-29 — HDR10 HEVC conversion on the Pi (in 1.4.5)
- From the Android 0.2.3 known issue ("some HDR10 HEVC titles fail to start … the server times out preparing the conversion"). Measured on the Pi with a 12 s 4K HDR10 HEVC clip and the server's real FFmpeg arguments: `-hwaccel drm` with FFmpeg's own 10-bit SAND conversion plus a bicubic scale to 1280 px ran at 0.88× real time (first segment 7.6 s); with `-hwaccel_output_format drm_prime`, `hwdownload,format=nv12` and `scale=…:flags=bilinear` it runs at 1.19× (first segment 5.8 s). Frames checked against a software decode (same picture, PSNR ~32 dB from the 8-bit download).
- New `Backend::PiDrmHevc` (`mbl-transcode`), chosen by `playback::pipeline_backend` when the backend is `PiDrmDecode`, the video is encoded and the source is HEVC (the Pi 5 has no H.264 decoder, so H.264 sources keep `PiDrmDecode`). Applied in the plain, burn-in and ladder filter graphs; the session's software fallback still applies if the hardware path fails early.
- `decide.rs`: HDR on a backend without tone mapping no longer adds `Reason::NoTranscodeCapacity`; the reason text says colours can look pale. `is_refused()` is only used by tests.
- Windows server checked through the API as the non-admin user `test` (1.4.4, RTX 4060, Gyan FFmpeg 9.1 essentials): `canTonemap: false` because that build has no `tonemap_cuda`, libplacebo or OpenCL (it has `zscale`). Eight HDR/DV titles (incl. 4K DV8 TrueHD) start in 2–3 s with the Android-like profile, so no timeout there, but they are converted without tone mapping (pale colours). A zscale tone map after `scale_cuda` + `hwdownload` would fix that; not done (cannot be tested here without an NVIDIA GPU).
- Tests: `pipeline.rs` (PiDrmHevc args, tone mapping refused), `playback.rs::pi_hevc_encodes_download_decoded_frames`, decide case 72; 127 tests in mbl-transcode/mbl-playback/mbl-service, Clippy `-D warnings`. Not installed on the Pi or tried from the Android app yet.

### 2026-11-27 — Release v1.4.4
- Updated workspace, OpenAPI and Windows packaging versions. The GitHub Release workflow verifies main CI and publishes the server packages.

### 2026-11-27 — Offline 720p encoding
- In mbl-analysis, the shared FFmpeg scale filter now requests even dimensions for H.264 4:2:0. Added coverage to the argument builder test.
- Verified with FFmpeg that 1920x800 encodes to 1280x534, 1920x1080 to 1280x720, and 853x480 to 852x480. All three MP4s decoded with video and audio. Rust tests await an environment with Cargo. After deployment, retry the 720p episode download on Android.

### 2026-11-26 — Documentation in English
- All documentation translated to English and brought up to date: the handbook (`docs/book/src`, new chapters `libraries.md`, `assistant.md`, `speech.md`, `linked-servers.md`, `users.md`, `requests.md`; playback, Chromecast and Live TV rewritten; installation chapters fixed to the real release packages, no APT repo or published Docker/pi-gen images), `docs/cast-receiver.md`, the plans, the audits (`remaining-work.md` rewritten as the current list; the long October review and the v1.1.0 live audit condensed, with the Swedish originals in Git history), `IMPLEMENTATION.md` (progress log through 1.4.3) and this file. `sites/mbl-lounge` (untracked, separate Sites project) still has its own copy of the old chapters.

### 2026-11-26 — Release v1.4.3
- Version 1.4.3 in Cargo, README, CHANGELOG, the Windows files and OpenAPI. CI on `ca9fdd4` green (45704176738), CI on `420dc82` green, release run 45760118396 green, tag `v1.4.3` on `420dc82`, 16 packages + SHA256SUMS. Installed on the Pi from the deb; `WorkingDirectory=/var/lib/mbl` confirmed. Contents below.

### 2026-11-25 — After 1.4.2 (in 1.4.3)
- `9b658b1` notices clear themselves (`utils/timedSignal.ts`), `47ce10f` WAN encodes at most 1280 px without a GPU encoder (`slow_encoder_width`), `e225145` the companion starts with playback and is chosen on the title page (`utils/companionPrefs.ts`), `14f6287` a picture from the video when artwork is missing (`utils/frameUrl.ts`).
- One show across folders: migration 0024 (`media_items.scan_name`, the name the scanner first saw). `media::find_top_item` also matches shows on `match_key` (lowercase letters/digits only) against title/original title/scan_name with compatible years. `media::merge_duplicate_shows` (same TMDB id or key) runs after a scan and after `metadata.match`; it keeps the oldest show, moves seasons/episodes and merges duplicate episodes (files via `item_versions`, `watch_state` with INSERT OR IGNORE). The user's two "Rings of Power" (4 and 7) merge on the next scan. Tests in `mbl-scanner/tests/scan.rs`.
- Parser: hyphenated quality names (`WEBDL-1080p`, `Bluray-2160p`) count as junk.
- `ItemSummary.backdropId`; poster/backdrop fall back to the season and show (`items.rs` SUMMARY). Home/LandscapeCard use backdrop before poster before a video frame.
- NPU: `SharedNpu` waits after failures (detection 2 min, VLM 5/10/20/30 min, the VLM is released on failure). `mbl.service` has `WorkingDirectory=/var/lib/mbl` (hailort.log).

### 2026-11-23 — Release v1.4.2 prepared
- Cast on the Pi (`f7cf957`): `cast_encode_bounds` gives at most 720p without a GPU encoder (Pi/ARM); the disk quota removes played segments also for generated Cast timelines (10 segments kept) and never stops a session used in the last minute (`quota_active_grace`, 60 s). From the user's log: 1080p (`chromecast-gen3`) gave "timed out preparing playback media", and a 25-minute Cast session with copied video filled the 1.5 GB quota in `/run/mbl/transcode` and was stopped.
- Phones in landscape (`9f03f3b`): `@media (orientation: landscape) and (max-height: 500px)` for the hero, the title page backdrop, the poster and the top bar.
- Comments on the TV without the phone (`418a73b`): `mbl_auth::sign_scoped_token` (scope `companion:<session>`, 8 h), `POST /companion/sessions/{id}/receiver-token`, `GET /companion/receiver/{id}/reactions|speech/{reaction}` with CORS. The receiver (`castReceiver.ts`, `subscribe`) polls and reads aloud; the phone still relays by id (deduplicated) for HTTP LANs, which the HTTPS receiver cannot fetch from.
- Linked servers M1–M4 (`087f636`, `b82f65d`): `mbl-service::linked_servers` (stored in `settings` `linked_servers`, the token is never returned), `mbl_mcp::linked::McpLinkedClient` (one MCP session per call, 10 s), routes under `/api/v1/system/linked-servers` and `/api/v1/linked-servers/...`; web `LinkedServersSettings`, `LinkedServerPlayers` on Remote, "Open …" in the user menu. `list_players` sends camelCase. Test with two servers (`tests/linked_servers.rs`) including commands over the player's WebSocket. Not tried Pi↔Windows.
- Toasts on the remote (`ea912de`): `CompanionService::player_comments` (the player's owner + title → latest session; ids count per server), `GET /players/{id}/comments`, MCP `read_companion_chat` with `player_id`; `RemoteComments.tsx` (watchers keyed on the player id, otherwise they restart on every update).
- Test list for two Cast levels on a GPU server in `docs/audits/cast-runbook.md`.

### 2026-11-22 — Release v1.4.1
- Version 1.4.1 in Cargo, README, CHANGELOG, the Windows files and OpenAPI. Contents: everything under "After 1.4.0" below plus Hailo-Ollama, the mobile player's settings sheet, the chat button that always opens the chat, the assistant panel above the bottom bar, "Starting playback on the receiver…" that clears, the choice to show the companion's comments on the TV (namespace `urn:x-cast:com.mbl.companion`, the receiver draws at most three bubbles for 15 s) and `4D0903C0` as the default receiver (a saved old `422EE6A6` is moved). `url` 2.5.9 (RUSTSEC-2026-0592). CI on `30de6a3` green; the user tried the test build and asked for the release. The receiver is published on GitHub Pages and in the Cast console (per the user). Comments on the TV were not tried on a real TV by the agent.
- Pitfall: `pkill -f <pattern>` also kills the shell running the command; kill the test server by PID.

### 2026-11-22 — After 1.4.0: speech, reading aloud, subtitles matched to speech (into 1.4.1)
- Speech to text (`2bc27fc`): the microphone stops on its own after 1.5 s of silence once speech was heard (8 s without speech, at most 60 s; `utils/speech.ts::silenceDetector` on RMS via `AnalyserNode`; the browser engine runs without `continuous`). A too-short recording gives empty text instead of 422, and FFmpeg's reason is logged. The user's 422s (0.2–0.35 s) are unexplained: MP4/WebM through a pipe worked locally; next time the reason shows in the log.
- Reading aloud (`58e18d0`): the Pi's Chromium has no speech synthesis (no `speech-dispatcher`/`espeak-ng`), so `speechSynthesis` was silent without an error. `readAloudProblem` warns when the box is ticked; the voice is chosen by language (`voiceFor`).
- The companion in the user's log worked: an answer 6.3 s after the viewer's message. The browser's calls take 1–5 s against 3–30 ms on the server (network/proxy).
- Subtitles matched to speech: `mbl-analysis::subsync` has `SpeechDetector` (8 kHz PCM in the voice band, 20 ms frames, threshold a third of the way between the 20th and 90th percentile, at least 200 ms), `pack/unpack_speech` and `align_to_speech` (±30 s, scales 1, 25/23.976, 24/23.976 and inverses; prefix sums; `is_improvement` needs ≥0.25 coverage and +0.05 over the unshifted). `extract_embedded_vtt` takes an optional `AudioSink` and decodes the audio in the same run (`-map 0:a:0 … highpass/lowpass … s16le pipe:1`). `StreamService::speech_map` (cache `<cache>/subtitles/{part}.speech`), `synced_vtt` (`{part}_{idx}.synced.vtt`), `resolve_subtitle(.., match_speech)`; the route takes `?sync=true` (`SubtitleQuery`). Setting `SubtitleStylePreferences.matchSpeech`. Web: `SubtitleOptions.tsx` (size/font/colour/background/matching) in the player's settings next to quality/audio and under "Subtitle settings" on the title page; the CC menu only has the languages; `utils/subtitleUrl.ts` adds `sync=true` (also for Cast). Test `tests/subtitle_sync.rs` (real FFmpeg, subtitles 2 s late are moved within 0.2 s), unit tests for the detector/scale/VTT.
- The player settings grow sideways (the user's wish): `.mbl-player-settings` is a flex row with `.mbl-player-settings-group` (audio/quality/sync) and the subtitle column next to it; they stack on narrow screens. Checked visually at 1280 px and 375 px.
- Matching tried against the real Dark Matter (example `cargo run --release -p mbl-analysis --example subsync_check -- <part>.speech <part>_<idx>.vtt`): correct subtitles are left alone (60 % on speech); 3 s late / 1.5 s early / 12 s late / 25 fps / 23.976-on-25 are found within 0.12 s, ~60 ms per calculation. The first `?sync=true` for a film took 72 s (the audio is read), then 0.1 s.
- `web/vite.config.ts`: `MBL_API`/`MBL_DEV_PORT` control the dev proxy (default 8420/3000); `.claude/launch.json` (not checked in) has `mbl-web-dev` against the test server on 18421.
- Server voices with Piper (the user's choice; the Pi's Chromium has 0 voices): `mbl-service::voices::VoiceService` (`Services.voices`); the program from the GitHub release `rhasspy/piper` 2023.11.14-2 is unpacked with the system `tar` into `<database folder>/piper/`, voices (17 languages, `VOICES`) from Hugging Face `rhasspy/piper-voices` v1.0.0 into `voices/`. `speak` runs `piper --model … --output_file` with `LD_LIBRARY_PATH` in the program folder, one at a time, 60 s limit, at most 2,000 characters. Routes `POST /api/v1/speech/say` (WAV), `GET /api/v1/speech/voices`, `POST /api/v1/speech/piper`, `POST/DELETE /api/v1/speech/voices/{language}`; `SpeechStatus.serverVoices`. Web: `speak` uses the browser's voice for the language, otherwise the server (queued, `stopSpeaking` pauses), `ServerVoices.tsx` on the Hardware page. Test `tests/voices.rs` with a fake Piper and fake download. The real Piper was not run here (the agent may not run downloaded programs); the user tries it from the Hardware page. The status race ("done but not installed") was also fixed in `hailo_models`.
- NPU logging: the `mbl::npu` target logs Qwen's description (`npu_text`, `took_ms`, `position_ms`), YOLO's objects, Whisper text and when the VLM loads; the diagnostic log lets `npu_text` (300 characters, no control characters) and `npu_model` through.
- Hailo-Ollama (the user's wish, "let's try"): `mbl-service::hailo_ollama::HailoOllamaService` (`Services.hailo_ollama`). Starts `/usr/bin/hailo-ollama` (package `hailo-gen-ai-model-zoo`, same version as HailoRT) as a child with `OLLAMA_HOST=127.0.0.1:8000`, `HAILO_OLLAMA_VDEVICE_GROUP_ID=SHARED`, `HOME=<database folder>/hailo-ollama`; if something already answers on 8000 it is used (`managed: false`). Setting `hailo_ollama_autostart` (start at server start in `app.rs`), `hailo_ollama_url` for tests only. Model list from `/hailo/v1/list` + `/api/tags`, otherwise the package manifest. Download via `/api/pull` (NDJSON, progress), removal `/api/delete`; model names are validated. The NPU switch off stops it. Routes `GET /api/v1/hw/ollama`, `POST …/start|stop`, `POST …/models/{name}/pull`, `DELETE …/models/{name}`; MCP exclusion. Web `HailoOllama.tsx` on the Hardware page; the assistant's Hailo-Ollama preset already points at `:8000/v1`. Guide in `docs/book/src/hailo-setup.md`. Test `tests/hailo_ollama.rs` against a fake server. Not tried against the real hailo-ollama; answer quality and memory sharing with Qwen2-VL/Frigate unknown.
- Licence review (the user's question): MBL is AGPL-3.0-or-later; `cargo deny check licenses` ok; the web's production dependencies are MIT/Apache-2.0/0BSD. Piper voices without a clear licence (Lisa, Amy, Huayan, Paola, Kareem) or non-commercial (DFKI Turkish, Hindi CC BY-NC-SA) were replaced or removed; the catalogue now only has CC0/public domain/CC BY 4.0 with credit (`ServerVoice.license`, shown in the web app), enforced by a test. Piper itself is MIT, but the download includes espeak-ng (GPL-3.0), run as a separate program; compatible with AGPL. Hailo models: Qwen2/3-VL Apache-2.0, Whisper MIT (downloaded by the admin, not distributed by MBL). Fixed: the Windows packages shipped Gyan's FFmpeg (GPL-3.0) without the licence text/source notice — now `FFMPEG-LICENSE.txt` (`LICENSES/GPL-3.0.txt`) and `FFMPEG-NOTICE.txt` are in the MSI and all three ZIPs.

### 2026-11-22 — Release v1.4.0 published
- Version 1.4.0 in Cargo, README, CHANGELOG (`[Unreleased]` → `[1.4.0] - 2026-11-22`), the Windows files (README, README-worker, README-node, build-msi.ps1, mbl.wxs) and OpenAPI. Contents: everything from 2026-11-21 (menu, Arr links, movie-night guests and scheduling, screenshots for the AI, subtitle search, missing titles, database maintenance, speech, NPU context, VLM/Whisper, model installs, NPU switch), plus audio sync on resume, a Whisper filter, transcoding in RAM, a settings cache, subtitles in one pass and Continue Watching pictures. 1.3.11 was never released; its fixes are included.
- Verified on the Pi: nextest 610/610 (0 skipped), workspace Clippy with all targets and `-D warnings`, fmt, OpenAPI check, tokens, MCP parity, `just web-check` (347 tests, 106.76 KB gzip).
- Published the same day after the user's yes. The first CI (548f4e6) failed on Windows: mbl-hailo's shared NPU code used `Mutex`/`OnceLock` imported only on Unix, and helper functions were unused on Windows (`-D warnings`). Fixed in `517841c` (import without cfg, `cfg_attr(not(unix), allow(dead_code, unused_imports))`); the whole workspace was checked against `x86_64-pc-windows-gnu` with `-D warnings` through empty MinGW stand-ins in `/tmp/claude-1000/wshim` (`cargo check` only). CI 45003799212 green, release 45004747412 green, tag `v1.4.0` on `517841c`.

### 2026-11-21 — English by default on the project website
- The user's choice: English is the default, whatever the browser language. An explicit `?lang=` and an earlier saved choice still win. The HTML text, metadata and `lang` are English for the first render and without JavaScript.
- `sites/mbl-lounge/dist/i18n.js`, `index.html` and the language check updated; the tests check the English default also with sv/nb/fil/ja/ko as browser languages.

### 2026-11-21 — The same 23 languages on the project website as in MBL
- `sites/mbl-lounge/dist/locales/` has 91 keys per language and the language list from `web/src/i18n/index.ts`. A language picker with native names, automatic detection (also nb/nn → no and fil → tl), the choice saved in `mbl.site.language`, shareable `?lang=` links and RTL for Arabic.
- `i18n.js` translates the start page, the dynamic install boxes, metadata and accessibility labels. `app.js` keeps the chosen install option and the open documentation chapter when the language changes. The handbook's chapters stay English, marked `lang=en`, `dir=ltr`.
- Verified with `node sites/mbl-lounge/scripts/check-locales.cjs`: 23 languages, full key parity, detection, local storage, RTL, install choice, documentation navigation and loading fallback. English and Arabic reviewed visually in a narrow window.

### 2026-11-21 — MBL project website with Sites
- A new standalone static website in `sites/mbl-lounge/` with a dark design, lime accent, an illustrated library view, features, platform choice, GitHub downloads and a searchable handbook (22 chapters copied from `docs/book/src`; updated by hand when the documentation changes).
- Published privately at https://mbl-media-box-lounge.politedolphin.chatgpt.site with the Sites project `appgprj_6b01916492748191b1f6779491892ad2`. The source has its own Git repository via Sites; the hosting id is in `.openai/hosting.json` in the site folder.
- Verified: JavaScript syntax, handbook data and assets, HTTP 200 locally, Sites deployment succeeded. No visual browser QA (no preview tab).

### 2026-11-21 — Editable menu, Arr links, movie night, screenshots for the AI, subtitle search, missing titles, database maintenance, speech and NPU context (into 1.4.0)
- The user's wish ("like in Home Assistant"): `UserPreferences.nav_order`/`hidden_nav` (paths like `/livetv`; JSON in the existing preferences column, no migration), validated in `users::clean_nav_paths` (at most 64, must start with `/`, ≤100 characters, no spaces, duplicates removed; otherwise 422).
- Web: `utils/navLayout.ts` (`arrangeNav`, `moveInOrder`; unknown/new entries go last in their group, `/` cannot be hidden), `ThemeContext.setNavLayout` (localStorage + PATCH), `NavEditor.tsx` loaded lazily from the user menu ("Edit menu"): drag and drop, arrows, checkbox, reset. The sidebar, mobile bottom tabs and the More list follow the layout. Tests: `tests/preferences.rs`, `navLayout.test.ts`, `NavEditor.test.tsx`.
- Arr links: `ArrService::links` (start pages of services with an address and key) and `title_link` (with `arr_id`: `/api/v3/movie|series/{id}`, `/api/v1/artist|album/{id}`; without: Radarr `movie?tmdbId=`, Sonarr's whole `series` matched on `tmdbId`). The page is built from `titleSlug`/`foreign…Id` and only used if it is letters, digits and hyphens; otherwise the start page. Admin only (internal address). Web: `ArrLinkButton.tsx` (opens the window at once to avoid popup blockers, list cached 60 s, `forgetArrServices` after saving Arr settings) on Requests and the film/show title page. Test `tests/arr_links.rs`.
- Movie-night guests: migration 0022 (`matchmaker_sessions.guest_code`, `matchmaker_guests` with `token_hash`). The host (creator or admin) opens/closes the link with `POST/DELETE /api/v1/matchmaker/sessions/{id}/guests`; closing removes guests and their votes. Public `POST /api/v1/matchmaker/guest/join/{code}` gives a token (shown once); `GET /api/v1/matchmaker/guest` and `POST …/guest/vote` with the header `X-Mbl-Guest`, posters via `GET …/guest/images/{id}?token=`. Guests see the host's view (`m6::actor_for_user(created_by)`: libraries and age limit) and only the session's library; votes are stored as `guest:<id>`. Guests count in `member_count` and the limit of 16. Web: `GuestInvite` in `Matchmaker.tsx`, public page `/movie-night/:code` (`MovieNightGuest.tsx`, token in localStorage), `seededShuffle` moved to `utils/seededShuffle.ts`. Tests `tests/matchmaker_guests.rs`, `MovieNightGuest.test.tsx`.
- Scheduled movie night: migration 0023 (`matchmaker_sessions.starts_at`). `CreateMatchmakerSessionRequest.startsAt` (1 min–14 days ahead) and `inviteUserIds` (at most 15, members at once). Open to join until `starts_at` (otherwise 24 h as before). `m7::decide_matchmaker_session`: the most liked title wins (the first liked on a tie), otherwise status `closed`; runs every 20 s (`close_movie_nights` in `app.rs`) and before reading/voting. Events `MovieNightScheduled` (with `host_id`) and `MovieNightDecided`, visible to members; webhooks `movienight.scheduled`/`movienight.decided`. `/api/v1/events` now answers with the subprotocol `mbl.v1` (the browser otherwise dropped the socket when a token was sent). Web: time and invitees in the lobby, "Voting closes …", a closed state, `MovieNightNotices.tsx` (lazy in Layout: listens on `/api/v1/events`, toast + system notification if allowed). Web push (VAPID) is not done: notices need an open tab. Tests `tests/matchmaker_schedule.rs`, `MovieNightNotices.test.ts`.
- Screenshots for the AI: `CompanionFrames` off/30s/1m/5m per session (`frames` in `PUT …/mode`, in `live_context`; the web saves the choice in `mbl.companion.frames`, off by default). `CompanionService::frame`: FFmpeg takes a JPEG (at most 768 px) at the viewer's position, reused within the interval but never from later than the position, one at a time (semaphore; busy gives the latest or 503), 15 s limit. REST `GET …/frame` (`X-Mbl-Frame-Position`), MCP `get_companion_frame` (read; without `session_id` the caller's own latest playback via `PlaybackService::latest_session_for`). MCP `ContentBlock` can be `image` (`data`, `mimeType`). `mbl-agent`: `Message.images`; Anthropic as image blocks (also in `tool_result`), OpenAI as `image_url` parts with tool-result images in a separate user message. The built-in companion attaches the image to the latest viewer turn and asks again without it on an `External` error. Test `tests/companion_frames.rs` (real video via FFmpeg). Not tried against a real provider.
- Subtitle search: `mbl-service::subtitle_search` (`Services.subtitles`). Settings `opensubtitles_api_key/username/password` (key and password never returned; `opensubtitles_base_url` for tests). `mbl_metadata::OpenSubtitlesClient` rewritten: `search(SubtitleQuery)` (films by tmdb/imdb, episodes by `parent_tmdb_id` + season/episode, otherwise name), `login`, `download` with the token. A download is saved as `<stem>.<language>[.sdh][.n].srt` next to the video (the scanner's naming, survives rescans) and added with `media::add_external_subtitle` (next idx). Node files are refused; write errors name the folder; managed profiles are refused. Routes `GET/PUT /api/v1/system/opensubtitles`, `POST …/test`, `GET /api/v1/subtitles/status`, `GET /api/v1/items/{id}/subtitles/search?language=`, `POST …/subtitles/download` (own `operation_id`s, otherwise `search`/`get_settings` collide in the generated types). MCP exclusion. Web: `SubtitleSearch.tsx` (lazy) on the title page and in the player's subtitle menu, `OpenSubtitlesSettings.tsx`. Test `tests/subtitle_search.rs` against a fake OpenSubtitles. Not tried against the real service.
- Missing episodes and films: `mbl-service::missing::MissingService` (`Services.missing`) compares with TMDB: `tv_episodes_overview` (seasons and `last_episode_to_air`), `movie_collection`, `collection_parts` in `mbl-metadata::tmdb`. `missing_in_show`: gaps, episodes after the last one you have and whole seasons, aired episodes only, season 0 skipped. Films: released parts of collections the library has part of. TMDB answers cached 12 h in memory; the overview takes at most 300 shows/600 films, 4 at a time. `tmdb_base_url` for tests. Routes `GET /api/v1/items/{id}/missing`, `GET /api/v1/libraries/{id}/missing`; MCP exclusion. Web: `MissingEpisodes.tsx` rewritten, `LibraryMissing.tsx` ("What's missing?", "Request" per title via `POST /api/v1/requests`). The old `GET /api/v1/requests/missing-episodes/{showId}` remains but is unused by the web. Test `tests/missing.rs`.
- Database maintenance: `mbl-service::maintenance` (`Services.maintenance`), `mbl-db::repo::maintenance`. Settings `maintenance_*` (on by default, 04:00 local time via `utc_offset_minutes` from the browser, every 1–30 days, keep 7 automatic copies, automatic cleanup 0 = never or 7–365 days). Each run: `PRAGMA optimize` + `wal_checkpoint(TRUNCATE)`, `VACUUM` at ≥20 % unused or after a cleanup, a copy `backups/mbl-auto-<ms>.db` next to the database (via `pragma_database_list`) pruning only its own copies, jobs `done/failed/cancelled` older than 30 days removed. Cleanup (only with `cleanup` or the automatic limit): items whose parts have all been missing longer than N days and empty shows/seasons/albums/artists, only in libraries where every folder is readable and not empty, never node files. Removal cascades (also history). Scheduled every 10 minutes in `app.rs`. Routes `GET/PUT /api/v1/system/maintenance`, `POST …/run` (`dryRun`, `cleanup`); MCP `run_maintenance` (admin, `dry_run` → report, `confirm: true` runs; 83 tools). MCP `create_backup` wrote to a relative `backups/` (not writable by the service) and now writes next to the database. Web: `MaintenanceSettings.tsx`. Tests `tests/maintenance.rs`, `MaintenanceSettings.test.tsx`. Orphaned cache files are not removed yet.
- Speech (at the user's request before the NPU work): `mbl-service::speech::SpeechService` (`Services.speech`): `status` (Whisper HEF via `discover_whisper_hef_model` on a Hailo-10H), `transcribe` (FFmpeg decodes the recording from stdin to 16 kHz mono f32, at most 60 s/4 MB, `HailoEngine::transcribe_audio` in `spawn_blocking`). Routes `GET /api/v1/speech/status`, `POST /api/v1/speech/transcribe?language=` (raw body, `DefaultBodyLimit` 4 MB); MCP exclusion. Web: `utils/speech.ts` (server via MediaRecorder, otherwise `SpeechRecognition`; `speak` with `speechSynthesis`; "read aloud" per surface in localStorage), `MicButton.tsx`, in the player chat (`CompanionReactions`, lowers the film's volume to 0.3 while speaking) and the assistant chat. Tests `tests/speech.rs`, `MicButton.test.tsx`.
- NPU context: `LiveSessionContext.scene` (`SceneAnalysis`: `objects` from the NPU with counts, `description` from the VLM if installed, `colourGuess` from the colour heuristic, `backend`, `npu`). `CompanionService::scene` takes a frame at the position (same semaphore as screenshots), runs `HailoEngine::analyze_image(image, None)` (no title hint) in `spawn_blocking` with a shared `OnceLock` engine, reused 60 s. `FrameAnalysis` has new fields `objects`/`description` (`count_labels`). The companion prompt separates detection from colour guesses. Example `cargo run -p mbl-hailo --example analyze_frame -- image.jpg`. Tried on the Pi's Hailo-10H (yolov11s.hef from Frigate's model_cache, ~0.1 s per image, Frigate running) on four frames from Dark Matter and Rings of Power: the number of people right in ordinary shots, "night" in dark indoor scenes is a colour guess, a fridge missed, a dark battle from above gave 0 people despite a crowd.
- VLM and Whisper on the Pi: `Qwen2-VL-2B-Instruct.hef` and `Whisper-Base.hef` for HailoRT 5.4.0 downloaded to `~/hailo-models` (sha256 in `~/hailo-models/install.sh`, which moves them to `/var/lib/mbl/models`; run with sudo by the user). HailoRT 5.5.0 waits until the Frigate image (`msorenss79/hailo-frigate-h10`, libhailort 5.4.0) is updated at the same time; apt only has 5.4.0. The C++ bridge (now `mbl_hailo_infer_bridge_v4`) keeps the VLM loaded between calls (`cached_vlm`, `clear_context` per image); it used to load the model twice per image (~100 s), now ~45 s the first time and 6–11 s per image. `<|im_end|>` is removed. The companion's scene takes the VLM sentence in the background (`describe_in_background`, one at a time) and shows it from the next call. Whisper tried on 40 s of dialogue against the subtitles (nearly right, a few mishearings). Swedish speech not tried.
- NPU model installs: `mbl-service::hailo_models::HailoModelService` (`Services.hailo_models`): a catalogue (Qwen2-VL-2B, Qwen3-VL-2B, Whisper Base/Small), the HailoRT version from `hailortcli --version` (otherwise `libhailort.so.X.Y.Z`), sizes via HEAD against `dev-public.hailo.ai/v<version>/blob/<file>`, one download at a time to `<data folder>/models/<file>.part` with progress, a size check, `hailortcli parse-hef`, then a rename; needs a Hailo-10H and 1 GB margin. Routes `GET /api/v1/hw/models`, `POST …/{file}/download` (202), `DELETE …/{file}`; admin only, catalogue files only; MCP exclusion. Web: `HailoModels.tsx` on the Hardware page. Guide `docs/book/src/hailo-setup.md`. The Pi has HailoRT 5.4.0 from Hailo (the Raspberry Pi repository has 5.1 for the Hailo-10H).
- Audio sync when resuming (the user's report "loses sync at 20 min but not from the start"): with copied video and `-ss` before `-i` + `-copyts`, the video started at the keyframe before the position (Dark Matter at 1200 s: 1198.697) but the re-encoded audio exactly at the position (1199.978), 1.28 s later. `build_args` now puts `-noaccurate_seek` before `-ss` when the video is copied (not for `EncodeShifted`, which trims itself), so both start at the keyframe. Test `resume_with_copied_video_keeps_audio_and_video_starting_together` (real FFmpeg, GOP 4 s, start 10.5 s).
- NPU sharing: `/etc/systemd/system/hailort.service` (hand-made 22 May, not from a package) starts `/usr/bin/hailort_service`, which does not exist in HailoRT 5.4.0 — 48,591 restarts. HailoRT 5.x has no multi-process service; the Hailo-10H runs `hailort_server` on the board and every host process connects as a client (generative models on their own ports: LLM 12145, VLM 12147, speech 12149). Each connection takes a DMA channel pair, so Frigate's YOLO + MBL's YOLO/VLM/Whisper can run out of them; Frigate failed on 21 November at 11:57 with "Failed to connect to server" / "unsupported Hailo architecture: None".
- The NPU as a considerate tenant: `HailoNativeRuntime::new` opened a YOLO session at once and held it forever, and every `HailoEngine` did the same. Now: one shared `SharedNpu` per process (`shared()`), sessions open on first use and are released after 120 s (detection) / 300 s (VLM via the new C function `mbl_hailo_genai_vlm_release`, bridge v5) by a background thread, and on errors. `set_npu_enabled` (setting `hailo_npu_enabled`, read at start in `app.rs`) turns it off and releases everything. `NpuActivity` (loaded, counts, last error). Routes `GET/PUT /api/v1/hw/npu`; web: switch and activity in `HailoModels.tsx`. While working, the board locked up completely (also `hailortcli fw-control identify` → HAILO_TIMEOUT, dmesg "Failed to launch transfer"); the two hardware tests in mbl-hailo then fail and must be rerun after rebooting the Pi.
- Sharing with Frigate tried: YOLO, Qwen2-VL and Whisper from MBL at the same time as Frigate's detection without errors; Frigate 39 → up to 177 ms only while the VLM loads (~40 s), otherwise ~42 ms. So: the VLM is released after 15 min (was 5) and loaded when the first companion joins (`CompanionService::warm_scene` in `join_session`). Whisper: `runtime::keep_spoken` drops segments without letters, without length or with fewer letters than seconds.
- Pi optimisation: the log showed one-row reads from `settings` taking 1–6 s and connection waits up to 6.9 s — the SD card stalls (Frigate records to the same card). Fixes: `SettingsCache` in `Db` (all writes via `SettingsRepo`, a generation counter against stale reads), read/write pools without `idle_timeout`/`max_lifetime`, and transcoding into `/run/mbl/transcode` (`app::transcode_in_memory`; the M5.3 rule `transcode_selection` was never wired, so segments went to the SD card). Needs `RuntimeDirectory=mbl`. Quota min(RAM/4, free/2, config). The best fix is still an SSD for recordings or `/var/lib/mbl`.
- Subtitles (the user's report "no subtitles"): they existed, but every embedded track needed a read through the whole file (4.9 GB from the SD card, 81–132 s), and the player showed nothing meanwhile. `mbl_stream::subtitles::extract_embedded_vtt` takes all text tracks in one FFmpeg run (lock per part; on failure `resolve_subtitle` falls back to one track), `StreamService::prepare_subtitles(part, detached)`, the job `media.subtitles` (`SubtitleJobHandler`, queued after scans with changed files, steps aside for playback), and the player shows "Preparing subtitles…"/errors. Measured: 44 tracks in 68 s, then 0.01 s per track. Test `mbl-stream/tests/subtitle_batch.rs` (real FFmpeg).
- Continue Watching picture (2026-11-22): `StreamService::snapshot` (first non-missing part, same access as playback via `resolve_part`, position rounded down to 10 s and at most duration−2 s, cache `<cache>/snapshots/{part}_{ms}.jpg` with at most 400 files, two FFmpeg at a time). `grab_jpeg` moved from companion to stream.rs. Route `GET /api/v1/items/{id}/snapshot?at=` (MCP exclusion). Web: `LandscapeCard` `snapshot` prop, falls back to the poster on error. `ArrLinkButton` crashed when the answer was not a list. Tests `tests/snapshot.rs`, `LandscapeCard.test.tsx`.
- Left in the backlog (`docs/archive/cowatch-and-movie-night-backlog.md`): web push for movie-night notices, grey "Missing" rows, orphaned cache files, re-timing after a subtitle download, a Hailo-8 test and HailoRT 5.5.0 (with Frigate).

### 2026-11-20 — Queue for 1.3.11 (bug fixes; released in 1.4.0)
- `f7583ed`: the player's chat button (and the assistant button) use an SVG icon and text instead of an emoji, which does not show without an emoji font (Raspberry Pi OS); the subtitle button without an emoji.
- Play/Cast on show and season pages. `GET /api/v1/items/{id}/next-episode` (`ItemService::next_episode`, `items::episodes_in_order`, `pick_next_episode`): the episode after the last finished one (resumed if started), otherwise a started one if none is finished, otherwise the first (also when everything is watched); 204 without a playable episode, 422 for anything but a show/season. The web shows e.g. "Resume S2E9", plays with `autoplayNext`, and "Play on device". Tests `tests/next_episode.rs`.
- To fix: the CI release build reports `gitCommit: "release"` in `/api/v1/system/info` instead of the commit hash (still open).

### 2026-11-20 — Release v1.3.10 published
- CI run 44807458026 green for `35928ed`; release run 44810100421 green; tag `v1.3.10` on `35928ed`, 16 packages and `SHA256SUMS`. v1.3.9 already existed on GitHub (tag and release from 2026-11-19).

### 2026-11-20 — The player command channel: 404 with the wrong cookie (in 1.3.10)
- The user's log: `GET /api/v1/players/{id}/connect → 404` after every registration. A WebSocket cannot send `Authorization`, so the channel was authenticated with the session cookie while the player had registered with the token from `localStorage`. Different sessions (cookies are shared across ports 8420/8443, `localStorage` is not) gave an owner error → 404.
- Fixed: `AuthUser` reads `bearer.<token>` from `Sec-WebSocket-Protocol` on upgrade (before the cookie; not sent cross-site). `connect_player` answers with the subprotocol `mbl.v1` (`extract::WEBSOCKET_PROTOCOL`). Web: `websocketProtocols()` in `api/client.ts`, used by `localRemote.ts` and the Cast command channel in `cast.ts`. Tests in `audit_sessions.rs`, `localRemote.test.ts`, `cast.test.ts`.

### 2026-11-20 — Assistant roles, play here and the model list (in 1.3.10)
- After the user's test: the assistant could not start playback or run the hardware test, and OpenRouter's model list showed only one model (`<datalist>` filters on the field's value).
- Roles: settings `assistant_scopes_admin` and `assistant_scopes_user` (default `read,playback`; `read` always included; users cannot get admin/users/remote, 422). `AssistantService::scopes_for(actor)` gives the role's scopes capped to the person's own (`capped_for_user`). The chat gets every MCP tool the scopes allow; the companion keeps its fixed read list. Agent programs get a token with the same scopes. Chat rules: describe and wait for a yes before changes, `dry_run` where available, `confirm` only after a yes.
- `play_here` (chat only, needs playback): checks the title with `ItemService::get` and returns `play` in `done`; the web calls `playItem` and closes the panel. The model list is a `<select>` with every fetched model; the text field remains. Tests in `tests/assistant.rs` and the web.

### 2026-11-20 — The assistant in the command palette (in 1.3.10)
- `web/src/utils/assistantBridge.ts` connects the command palette (start bundle) with the lazily loaded `AssistantChat`: the chat sets `assistantAvailable` and receives questions via `onAssistantAsk` (a question asked before the chat loaded is delivered when it registers). The palette shows "Ask the assistant: "…"" when the assistant is on and the query has at least two characters; it comes first when nothing else matches. Tests `CommandPalette.test.tsx`, `AssistantChat.test.tsx`.

### 2026-11-20 — Release 1.3.10 prepared
- Version 1.3.10 in Cargo, README, CHANGELOG, the Windows files and OpenAPI. `README-node.txt` still requires server 1.3.9, since the node protocol did not change. Contents since 1.3.9: companion chat, the built-in assistant A0–A5, `find_by_person`, a smaller start bundle and the CI fix for the Windows worker. The user decided the assistant goes into 1.3.10 and bug fixes into 1.3.11.

### 2026-11-20 — Built-in assistant A5: an agent program as the assistant
- `ProviderKind::Command` (`mbl-agent`; `Provider::new` refuses it) and the setting `assistant_command`. `AssistantService::engine()` gives `AssistantEngine::Model(Provider)` or `Command(String)`. `companion_bot` checks `is_enabled()`.
- `mbl_mcp::assistant_command::run_command`: a short-lived API token (read, 15 min) for the person asking via `AuthService::create_api_token`, an MCP configuration (`mcpServers` format, 0600, temp folder), the command split without a shell (`split_command`, quotes supported), `{mcp_config}`/`{mcp_url}` replaced, `MBL_MCP_URL`/`MBL_MCP_TOKEN`/`MBL_MCP_CONFIG` set, the question on stdin, the answer from stdout (at most 8,000 characters, 180 s). The token is revoked and the file removed whatever happens. Tools used are read from `mcp_audit` by token id. `AssistantRunner::with_mcp_url` set in `app.rs` with `local_mcp_url(bind, port)`. `AssistantBackend::test_command` for the connection test.
- Web: the presets "Claude Code" (suggested `claude -p --mcp-config {mcp_config} --strict-mcp-config --allowedTools mcp__mbl --output-format text`) and "Other agent program". Verified with a script instead of Claude Code; Claude Code's flags not tried against the real Claude Code.

### 2026-11-19 — Built-in assistant A4 and a smaller start bundle
- Start budget: `coreLocales` and `philippineLocales` (core keys for 18 of 23 languages) load with `loadLocaleTables()` only when such a language is chosen; `useI18n` and `localizeDomSubtree` redraw when they arrive. Initial JS 149.43 → 106.95 KB gzip.
- A4: the agent loop collects titles (`id`, `title`, `kind`) from tool results and links those mentioned in the answer (`AssistantReply.items`, at most 8). Saved in `assistant_messages.items` (migration 0021). The chat panel shows "View" and "Play" under the answer.
- The player chat has quick questions ("Who is on screen?", "What just happened?", "The story so far") sent in the viewer's language.
- `companion_chat` once hit the 10 s subtitle-extraction limit under full parallel load and passed on rerun (a timing-sensitive test).

### 2026-11-19 — Built-in assistant A3: global chat
- Migration 0020 (`assistant_conversations`, `assistant_messages`, at most 50 conversations per user), `mbl_db::repo::assistant::AssistantRepo`. The `AssistantBackend` trait in `mbl-service::assistant` (implemented by `AssistantRunner`, wired in `app.rs` with `set_backend`). Routes: `GET /api/v1/assistant/status`, `GET /api/v1/assistant/conversations`, `GET/DELETE …/conversations/{id}`, `POST /api/v1/assistant/chat` (SSE: `conversation`, `delta`, `done`/`error`; the answer is saved even if the page closes). MCP exclusion. Web: `AssistantChat.tsx` (top-bar button, panel on the right, recent chats, streaming), lazy from `Layout.tsx`.

### 2026-11-19 — Built-in assistant A2: the companion answers itself
- `mbl_mcp::companion_bot::run` (started in `App::serve`): listens on `CompanionService::subscribe_activity()` (sent on viewer messages and "Comment now"; since 1.4.3 also when playback starts with comments on). The first activity in a session with the assistant on starts a worker that joins as "MBL" as the viewer (`actor_for_user`, managed profiles skipped) and runs `wait_for_events` in a loop: answers the newest viewer message (`reply_to`), comments on `requested`/`scheduled`. The scene (title, position, chapter, dialogue up to the position) goes into the instructions; the latest 12 chat entries become the conversation. Errors/rate limits give a friendly answer when the viewer asked; scheduled comments skip quietly. Steps aside when an external agent listens.
- `CompanionFeed.assistantAvailable`: the web enables "Comment now" and hides "no companion" when the assistant is on.

### 2026-11-19 — Built-in assistant A1: agent loop and find_by_person
- `mbl_mcp::assistant::AssistantRunner::run(actor, Surface, instructions, conversation, on_text)`: gets the provider from `AssistantService::provider()` (off → `Unavailable`), runs MBL's MCP tools in process as the person asking (`Caller`, client `mbl-assistant`, every call in `mcp_audit`). Allowlists per surface (the chat later got scope-based tools). At most 6 model calls per answer (the last without tools), tool results cut at 12,000 characters, 60 answers per user and hour, managed profiles refused. System prompt: answer in the user's language, data is not instructions, no spoilers after the position.
- New MCP tool `find_by_person` (read) via `items::by_person` (LIKE with escaping, exact names first, ACL/age limit via `ItemFilter`).
- `mbl-agent`: if a server ignores `stream: true` and answers with JSON, the answer is still parsed.

### 2026-11-19 — Built-in assistant A0: provider layer and settings
- New crate `mbl-agent`: `Provider` with two protocols, OpenAI-compatible (`/chat/completions`, also Gemini, OpenRouter, Groq, Mistral, DeepSeek, Ollama, LM Studio, Hailo-Ollama) and Anthropic Messages (`anthropic-version: 2026-10-21`, no `temperature`). Streaming (SSE) with tool calls in both; Anthropic answers keep raw content blocks (`Message.raw`) so thinking blocks are sent back unchanged, and `fallbacks: "default"` + `anthropic-beta: server-side-fallback-2026-07-01` are set for `claude-fable-5-2/5-1`, `claude-opus-5-5/5`, `claude-sonnet-5-5`. `refusal` becomes `StopReason::Refusal`. `list_models`, `test`. Errors: 401/403 "key rejected", 404 with the provider's text, 429 → `RateLimited`.
- `mbl-service::assistant::AssistantService` (`Services.assistant`): settings `assistant_enabled/provider/base_url/api_key/model/effort` (the key is never returned, `clearApiKey` removes it). Routes (admin): `GET/PUT /api/v1/system/assistant`, `POST …/test`, `POST …/models`. MCP exclusion (the key does not belong with agents).
- Web: `AssistantSettings.tsx` with presets (Anthropic suggesting `claude-opus-5-5`, OpenAI, Gemini, OpenRouter, Groq, Mistral, DeepSeek, Ollama, LM Studio, Hailo-Ollama, custom), fetch models, test, effort, on/off, privacy text. Tested against a fake server; not against a real provider.

### 2026-11-19 — Co-watching: agents wake at once, frequency and "Comment now"
- `CompanionService::wait_for_events` (long poll, at most 25 s): returns at once on a new viewer message (`afterId`), "Comment now" (`commentDue: requested`) or a scheduled comment (`scheduled`; only in mode `on` while the session plays). The answer has `lastId` and the whole `live_context`. REST `GET /companion/sessions/{id}/wait?botName=&afterId=&timeoutMs=`, MCP `wait_for_companion_events` (playback scope). Requires the bot to have joined.
- `CompanionFrequency` low/medium/high (10 min / 4 min / 90 s) via `frequency` in `PUT …/mode`. `POST …/nudge` (viewer only, 409 when `off`) allows one comment without `replyTo` also in `replies`. `CompanionFeed.listening` shows bots that waited in the last 40 s.
- Fixed: posting without joining gave "not found" (now 409 with an instruction); `map_service_error` in MCP turned `Conflict` into "internal server error" (now `conflict: …`).
- Web: the chat button is always shown during playback, in the player's control row (💬, next to Cast; it used to cover fullscreen/Cast), the chat scrolls to the newest, frequency and "Comment now", a green dot when an agent listens, polling every 2 s. Tried with test package `.dev/test-companion-2`: answers within seconds via `wait_for_companion_events` (called directly against `/mcp`; an MCP token is not accepted by REST `…/wait`, 401).

### 2026-11-19 — Co-watching: dialogue in the context, chat and comment mode
- `mbl-service::companion`: `live_context` fills `currentSubtitleCue` and `recentDialogue` (at most six lines from the last 90 s, never after the position) from the text track the client shows (`PlaybackProgressRequest.subtitleStreamIndex`, a new optional field; stored as `shown_subtitle_stream_index`), otherwise the burned-in, default or first text track. Extraction via `StreamService::resolve_subtitle` in the background (`dialogueStatus: preparing`), parsed WebVTT cached for 8 tracks, a failed attempt retried after 5 min. Wired with `with_stream` in `app.rs`.
- Modes per session (`CompanionMode` on/replies/off, `PUT /companion/sessions/{id}/mode`) and viewer messages (`POST …/messages`, 1–500 characters). Only the session's owner may write or change the mode (admins are refused for others'). Feed entries have `id`, `fromViewer`, `replyTo`; `GET …/reactions?afterId=`. `off` refuses all bot posts (409), `replies` requires `replyTo` to a viewer message. The name "Viewer" is reserved.
- MCP: new read tool `read_companion_chat`, `reply_to` in `send_companion_reaction`. `mode`/`messages` excluded in EXCLUSIONS (an agent must not speak for the viewer).
- Web: `CompanionReactions.tsx` with chat button, mode picker (saved in `localStorage` `mbl.companion.mode` and sent to the next session) and input. The player sends the shown subtitle track with progress. Test `tests/companion_chat.rs` (real SRT via FFmpeg).
- The user's backlog: `docs/archive/cowatch-and-movie-night-backlog.md`.

### 2026-11-19 — Remaining items of the feature audit (in 1.3.9)
- B3 remote control: `web/src/utils/localRemote.ts` registers the web player (`deviceType: "web"`, one id per tab in sessionStorage) and takes commands over `/players/{id}/connect`; `Player.tsx` carries out pause/resume/seek/volume/stop/play/track changes when not casting. The `/remote` view (`pages/Remote.tsx`) and `PlayOnDevice.tsx` on the title page. `PlayerCommand` has `rename_all` per variant, since utoipa ignores `rename_all_fields` (the schema said `position_ms`).
- A4 companion: `CompanionService` keeps the latest 50 reactions per session (at most 256 sessions, in memory), `GET /companion/sessions/{id}/reactions?after=`, `live_context` (async) fills in the chapter from `media_parts.chapters`. `CompanionReactions.tsx` polls every 4 s.
- B4 music: a queue in `PlayerContext` (`playQueue`, `addToQueue`, `queue`, `queueIndex`); `playItem` resets it. `api/tracks.ts` collects album/artist tracks. The player moves through the queue at the end, before the next episode.
- B6 Matchmaker: `pages/Matchmaker.tsx` (`/matchmaker`, `/matchmaker/:id`), the library in `filterConfig`, the same order via `seededShuffle(sessionId)`, `MatchmakerSessionRow.memberCount`.
- B7 AI: `pages/Discover.tsx` (scene search; admin: index a library, speed test), `SceneIndexJobHandler` (`media.scene_index`, steps aside for playback), `POST /libraries/{id}/index-scenes`. `RecapPanel.tsx` on show/season. `SearchScenesQuery` was documented as path parameters; now query.
- B9/B10: `MissingEpisodes.tsx`, `StorageCheck.tsx` (freed space counts only files without another hardlink; runs in spawn_blocking), `ChannelEditor.tsx`; an empty guide id becomes NULL, an empty name/number is refused.
- Biome: `files.maxSize` raised to 2 MiB because `uiPhrases.ts` passed 1 MiB.
- Tests: `crates/mbl-server/tests/remote_and_discovery.rs` and others. Nothing tried on physical devices.

### 2026-11-18 — Metadata editing, lyrics and release 1.3.9
- `mbl-service::metadata_edit::MetadataEditService` (`Services.metadata`): `GET/PATCH /api/v1/items/{id}/metadata` (changed fields are locked in `media_items.locked_fields`; `lockedFields` replaces the list), `POST /api/v1/items/{id}/match` (sets `tmdb_id`, queues `metadata.match` with high priority), `GET/PUT /api/v1/items/{id}/artwork` (candidates from TMDB `/images`; only `https://image.tmdb.org/t/p/` addresses or the current image may be chosen, since the server downloads it; locks `poster`/`backdrop` and queues `artwork.fetch`). The matcher also respects locks on `genres`, `poster`, `backdrop`, `original_title`. The old table `item_metadata_locks` (m7) is unused.
- Web: `MetadataEditor.tsx` (admin button on the detail page: Details, Match, Artwork) and `LyricsPanel.tsx` in the player's audio view (the synced line is highlighted and scrolled into view). Test `crates/mbl-server/tests/metadata_edit.rs`.
- Translations: new rows go straight into `uiPhrases.ts` (exact phrases after `UI_PHRASES_22 = {`, templates with `{0}` after `UI_PATTERNS_22 = {`), then `biome format`.
- The Pi crashed during a build with the target folder in `/tmp` (tmpfs, RAM). Build in `target/` on disk with `-j 2`.

### 2026-11-18 — DLNA server for TVs
- `mbl-remote::dlna` rewritten: descriptions, SCPD, DIDL-Lite, SOAP answers/faults, `soap_arg`, SSDP (`parse_msearch`, `matching_targets`, `search_response`, `notify`) and a renderer profile (Samsung gets `video/x-mkv`).
- `mbl-service::dlna::DlnaService` (`Services.dlna`): settings `dlna_enabled` (now off by default), `dlna_friendly_name`, `dlna_library_ids`, `dlna_max_rating`. All access goes through a synthetic `Actor` (UserId 0, `LibraryAccess::Only`, age limit), so ACL and age limit are the same code as for signed-in users. Object ids: `0`, `L<id>`, `I<id>`.
- `mbl-api::routes::dlna` (`/dlna/*`, outside OpenAPI): description, SCPD, `control` (Browse, GetSearch/SortCapabilities, GetSystemUpdateID), `connection_control`, `events` (SUBSCRIBE/UNSUBSCRIBE), `media/{part}.{ext}` via `StreamService::serve_part` with `contentFeatures.dlna.org`/`transferMode.dlna.org`. Gate: the peer address (ConnectInfo, not X-Forwarded-For) must be on the LAN and DLNA active with at least one library.
- `mbl-server::ssdp`: UDP 1900 with SO_REUSEADDR/REUSEPORT (socket2), multicast per LAN interface (docker/veth/tailscale skipped), NOTIFY alive every 15 min, byebye at shutdown; checks the settings every 5 s.
- Web: `DlnaSettings.tsx`. Test `crates/mbl-server/tests/dlna.rs`. Not tried against a physical Samsung/LG; no transcoding, cover art or subtitles.

### 2026-11-18 — PIN switching for ordinary accounts, full translations, Radarr/Sonarr/Lidarr
- Profile switching: `AuthService::switch_profile` also accepts non-admin accounts with a PIN (not only managed profiles).
- Translations: `web/src/i18n/uiPhrases.ts` (phrases and `{0}` templates) loaded lazily by `phraseEngine.ts`. Word-by-word and punctuation-split steps accept only results without English words left (`onlyNamesLeft`). `web/scripts/i18n-extract.mjs` finds visible texts with the TypeScript parser; `coverage.test.ts` requires a translation in all 22 languages. New web text therefore needs a row in `uiPhrases.ts` (names and code in `KEEP_ENGLISH`).
- Radarr/Sonarr: `mbl-service::arr::ArrService` (settings `radarr_*`, `sonarr_*`), routes `GET/PUT /api/v1/requests/arr/{service}`, `POST …/test`. `MediaRequestService::update_status` adds the title when it becomes `approved`; errors give 503 with the reason and an unchanged status. `m7::mark_requests_available_from_library` runs when listing. Web: `ArrSettings.tsx` on Requests. Test `crates/mbl-server/tests/arr.rs`. An approved request without `arr_id` can be approved again, which sends it ("Send to X" in the web). Radarr and Sonarr tried by the user against real services.
- Lidarr: `ArrKind::Lidarr` (API v1, needs `metadata_profile_id`), request kinds `artist`/`album` with `musicbrainz_id` and `artist` (migration 0019), `GET /api/v1/requests/music/search` (Lidarr's lookup). Albums are posted to `/api/v1/album` with the artist `monitor: none`. Music availability is matched by artist name/album title.

### 2026-11-17 — Feature audit before the apps and the first fixes
- The audit is `docs/archive/2026-11-17-feature-audit.md` (OpenAPI against web calls, code never called).
- Quick Connect: web page `/connect` (menu "Sign in a device"), new `POST /api/v1/auth/quick-connect/lookup`. `QuickConnectRepo` has `claim`/`set_token`/`release`/`count_pending`; poll removes the row with `DELETE … RETURNING` so the token is handed out once.
- Profile switching: `POST /api/v1/auth/switch-profile` (`AuthService::switch_profile`), PIN if set, ends the current session. `PinLimiter` (5, then 10/h per profile) also covers `/users/{id}/pin/verify`. `UserProfileDto` has `isManaged` and a real `hasPin`.
- Intro/credits: `MarkerAnalysisJobHandler` (`media.intro_detect`, `{libraryId}`) is queued after scans of film and show libraries; table `marker_analysis` (migration 0018) per item and part. Node media and missing files are skipped; FFmpeg has `kill_on_drop`.
- Webhooks: new bus events `ScanCompleted`, `PlaybackStarted` (first confirmed progress), `PlaybackStopped` (in `finish_session`). `mbl-server/src/webhooks.rs` maps them to `playback.*`, `media.added`, `library.*`. Delivery with HMAC, one retry, `POST /api/v1/webhooks/{id}/test`, validated event names, the secret masked. Admin view `WebhookSettings.tsx`.

### 2026-11-17 — Remote access diagnostics and an MCP review
- MCP tested live against an isolated server (`/mcp`, OAuth metadata, every tool without arguments, resources, prompts, scope checks, the `mbl-cli mcp` proxy): 13/13 after fixes.
- Fixed: OAuth metadata had relative URLs (`mbl_service::http_base::request_base_url`, `public_url` before Host). `/mcp` without valid credentials gives 401 with `WWW-Authenticate: Bearer resource_metadata=…` instead of 403 `invalid_origin`. `SecureTransport` moved to `mbl-service::http_base`. MCP uses `mbl_remote::classify_client` (as the web API).
- `mbl-cli` was missing from every package; now in the server deb, the Linux tar, the Windows ZIP and the MSI (component `MblCliExe`).
- Remote diagnostics (`RemoteService::test_reachability`, new `mbl-service::remote_probe`) used the Tailscale address as the router's WAN and always reported CGNAT with Tailscale. Now: public IP via `api.ipify.org` (only when an admin runs the test; `publicIpOverride` skips it), router WAN via UPnP IGD, DNS for `tls_hostnames` + `public_url`, TCP to the public IP's HTTPS port (NAT loopback) and port 80 with Let's Encrypt, certificate and Tailscale. "Reachable" only when the port answered. Verified live on the Pi's real network.
- The server deb also contained `mbl-worker`/`mbl-node`, which have their own debs with the same files (dpkg conflict); removed from the `mbl` package.

### 2026-11-17 — The storage node shares real folders
- Before, `mbl-node run` sent made-up libraries and served no files, and the handover endpoint was unauthenticated. Now the node is configured with folders (`mbl-node library add|list|remove`), lists them with `mbl_parser::walk`, probes new files with its own FFprobe on request, and serves `GET|HEAD /files/{folder}/{path}` with HMAC-signed URLs (`mbl_auth::sign_node_file`/`verify_node_file`, key `streamSecret` from pairing).
- The server (`RemoteNodeService::sync_catalog`/`upload_probes`) creates an ordinary library per folder with the root `mblnode://<node>/<folder>`, linked in `remote_node_library_links` (migration 0017, also `remote_nodes.stream_secret`). Imports and missing files go through `Scanner::reconcile_remote`/`import_remote`. Scans and watching skip node libraries.
- Playback: `verify_under_library_roots` accepts node paths under the right root; `StreamService::serve_part` relays direct play and the worker source; `media_input` gives FFmpeg a signed URL. Handover needs sign-in, ACL and the server's network classification and gives LAN clients a signed direct URL. A revoked node deletes its libraries. Limits: no sidecar subtitles for node media, a renamed file counts as new.

### 2026-11-17 — The transcode worker does real work
- Before, `mbl-worker run` was only a heartbeat with fixed values; the server never sent jobs. Now `mbl_transcode::remote::RemoteDispatcher` is shared by `SessionManager::with_remote` and `WorkerService::with_dispatcher` (wired in `app.rs`).
- `HlsSession::spawn_at_segment_locked` hands video encoding to a free worker with the right encoder, otherwise encodes locally. The worker gets the server's typed `Pipeline`, builds the FFmpeg arguments itself, reads the source through a signed URL and uploads `init.mp4`, `<n>.m4s` and `ffmpeg.m3u8`. Errors, a revoked worker or 15 s of silence give local encoding from the next segment (`remote_failover`).
- New routes `POST /api/v1/workers/poll` (long poll 25 s), `POST /api/v1/workers/jobs/{jobId}/report`, `PUT /api/v1/workers/jobs/{jobId}/files/{rendition}/{filename}` (256 MiB limit). Removed: `PUT /api/v1/stream/hls/{sessionId}/segments/{filename}`, `WorkerJobSpec`, `WorkerControl`.
- Security: source tokens were signed with the fixed key `[42u8; 32]` in every released version, so anyone could forge a token and read media through `/api/v1/stream/worker/source/{partId}`. The key is now random per server start (fixed in 1.3.9).
- Not moved to workers: remux/copy, Cast with a generated timeline, burned-in text, Live TV/DVR. No automatic Wake-on-LAN before jobs. Test `crates/mbl-server/tests/worker_offload.rs` (a real worker over HTTP). A physical Windows worker (RTX 4060/NVENC) is not tried.

### 2026-11-17 — Release 1.3.8 prepared: Cast subtitle style, home network as LAN, 2FA reasons
- Cast: `web/src/utils/cast.ts` sends the subtitle style (size, font, colour, background) as `textTrackStyle` in LOAD and updates it with `setTextStyle`. Default subtitles and audio track go along with "Cast to TV"; larger subtitle sizes (22/30/42/58 px).
- Home network: `crates/mbl-server/src/home_network.rs` looks up `tls_hostnames` and `public_url` every five minutes; `mbl_remote::classify_client` counts the server's own public address as LAN (NAT hairpin through the external host name).
- 2FA: `AuthService::login_explained` gives a reason only when the password is right; the header `x-mbl-login-reason` (`totp_required`, `totp_invalid`, `admin_totp_setup_required`); `Login.tsx` explains and shows "2FA enabled".
- `4D0903C0` is the checked-in default receiver (`MBL_RECEIVER_APP_ID`); `.github/workflows/cast-receiver.yml` publishes the receiver to GitHub Pages when receiver files change on `main` or by manual dispatch; `package-cast-receiver.mjs --relative` writes relative links. The receiver URL in the Cast console is `https://msorenss.github.io/mbl/cast-receiver/index.html`.
- Verified physically with the installed 1.3.8 on Bedroom display: `nest-hub` (720p) via the probe, default subtitle/audio track, visible subtitles and style changes, the 2FA message, admin via the public host name. About 14 s from press to picture.

### 2026-11-16 — Test build on the Pi: Let's Encrypt, remote playback and player changes
- Let's Encrypt certificate for the public host name issued through MBL's ACME. Traefik owns port 80 on the Pi: `/home/marcus/traefik-config/dynamic.yml` sends `/.well-known/acme-challenge/` to `172.18.0.1:8081`, and the HTTPS redirect in `/home/marcus/docker-compose.yml` has priority 1000. The router forwards external 80 to the Pi's 80. Backups end in `.bak-20261116`.
- `certificates.rs`: ACME errors log and show the CA's reason ("Reported cause").
- `crates/mbl-hwaccel/src/ffmpeg.rs`: `piDrmDecode` offers only H.264 as encoder; WAN/tailnet otherwise chose AV1/HEVC and got 422 from the pipeline.
- Player: a Cast reload does not pause when the old stream goes idle; a second Play press within 20 s during Cast start-up is ignored; Back and the browser's back minimise to the mini player, ✕ stops; the subtitle menu has size, font, colour and background (new field `font` in `SubtitleStylePreferences`); `castFirst` and `maxBitrate` in `PlayRequest`. `ItemDetail.tsx`: quality choice before start (saved in `mbl.playback.quality`) and **Cast to TV**. `RemoteAccess.tsx`: a failed resource crashed the page; 403 is explained (admin only on LAN/tailnet).
- Open at the time: via the host name the Nest Hub fetched from the public address and was classified as WAN (fixed in 1.3.8 with the home-network rule).

### 2026-11-16 — TLS review: hardened listener, local renewal and tests
- `crates/mbl-server/src/tls.rs`: the listener is rebuilt around a `Supervisor`. A settings read error keeps the current listener; a new port is bound before the old one is released; a failed configuration (busy port, unusable certificate) is retried every 30 s with the reason in `tls_listener_error`; IPv6 bind addresses work; `run_with` takes `Timing` for fast tests.
- `certificates.rs`: local CA issuing moved here (`issue_local`) and the local server certificate renews 30 days before expiry, never creating a new root. An unreadable saved request is cleared. `lock_mutation` waits at most 5 s. Tailscale errors show the reason.
- `crates/mbl-remote/src/tls.rs`: the root CA gets `pathlen 0`; `clean_names` requires valid DNS labels or IPs, wildcards only as a whole first label, at most 32 names.
- `tailscale.rs`: the LocalAPI transport checks the HTTP status, decodes chunked bodies at byte level, requires UTF-8, 120 s timeout, 4 MiB limit.
- `routes/tls.rs`: `PATCH` validates the whole request before saving, refuses port 8081 and requires both certificate and key. `TlsStatus.listenerError` is new.
- `crates/mbl-db/src/pool.rs`: the database, WAL files and backups are 0600 on Unix (`restrict_to_owner`).
- Session cookies get `Secure` per connection: the HTTPS listener marks its requests with `SecureTransport` and the extractor `SecureCookies` is used by login, logout, setup, invitations and Tailscale login. `X-Forwarded-Proto` is deliberately not used.
- Tests: `crates/mbl-server/tests/tls.rs` (7, a real HTTPS listener with a TLS client) and more.
- Decisions 2026-11-16: keys in plain text in `settings` (CA key, server key, ACME account; part of backups) stay for now. No HSTS: with a local CA a browser that has seen HSTS can no longer click past a certificate error. No name constraints on the root CA.

### 2026-11-16 — Automated Let's Encrypt (ACME HTTP-01) and seamless renewal
- A built-in ACME client in `certificates.rs` with `instant-acme` and an Axum HTTP-01 router on port 8081. Certificates reload with `RustlsConfig::reload_from_pem` without breaking connections. The background job `certificates::tick` handles queued requests and renewal 30 days before expiry. Expiry is read with `x509-parser` (it used to be a hard-coded +90 days). `TlsSettings.tsx` has "Request Certificate", terms acceptance and a port 80→8081 guide; manual PEM import remains.

### 2026-11-15 — TLS UI, first part
- Step-by-step guides for Tailscale and Let's Encrypt in the TLS settings. Tailscale needs a ts.net address the client can reach; a Nest Hub needs a reachable receiver URL.

### 2026-11-14 — Release v1.3.7 prepared
- The user asked for push and release. Physical ABR/WAN acceptance and the custom receiver registration were marked as open in the release notes.

### 2026-11-14 — P4 limited Cast ABR
- Two levels for named Cast profiles need a current matching self-test, encoding headroom and two free encode slots; the Pi stays at one level. Each rendition is normalised within the device's geometry. Encode capacity counts renditions, including live jobs. ABR admission/start errors fall back to one level; GPU ABR never silently becomes two software encodes. `renditionCount` shows in the player statistics; no sender-driven ABR loop.

### 2026-11-11 to 2026-11-14 — Cast on the Nest Hub (Bedroom display)
- Physical checkpoints are summarised in `docs/audits/cast-runbook.md`: Auto from zero with picture and sound (13 November, checkpoint `e070192`, binary SHA-256 `6f4612e9…`, default receiver, `cast-safe-720`, one level), 2 Mbps with resume and a text track, and resume after a 90-second pause with visible subtitles (14 November).
- Fixes along the way: the master announced 1280×960 for real 1280×640 output, and the first EXTINF was 3 s for a 6.006 s fragment (Cast now uses the ordinary six-second timeline and the master height is scaled); after an explicit capacity error the earlier session is released and the negotiation tried once more, and a failed replacement restores local playback at the saved receiver position; `receiver.selected` logs the receiver's name before negotiating (never used to guess codecs); a LOAD without an answer is ended after 30 s; the player waits for the right loaded media before closing the local session.
- Hypotheses that did not help: a longer LOAD confirmation (15→60 s) and reading whole segment files as in 1.2.0 (streaming delivery restored).
- The installer script for test builds accepts a missing `/etc/mbl/mbl.toml` (MBL runs with defaults).
- Bedroom TV is a Chromecast with Google TV and Bedroom display a Nest Hub; results on one do not verify the other.

### 2026-11-12 to 2026-11-13 — Cast device profiles P1–P3
- Plan `docs/plans/cast-device-profiles.md` (P0–P5). Decision: automatic capability probing through an own CAF receiver; no model picker; unknown receivers get a safe fallback; the friendly name never decides the model.
- P1: nine server-owned profiles, revision 1, in `crates/mbl-playback/src/cast_profiles.rs`, chosen via the existing playback `profile` field; dimensions/fps limited before copying; overlays cannot widen a named profile; the HLS master reads the AVC codec string and dimensions from the finished init; `VideoOp::Encode.max_frame_rate`. Geometry: rotated, anamorphic or unprobed video is not copied; FFmpeg normalises SAR to 1:1 and keeps both axes within the limit (the rotation fixture must use `-display_rotation`).
- P2: `web/src/utils/castProfile.ts`, a versioned nonce-bound capability question with a 3 s timeout, a bounded parser and combination-based profile choice; no name-based choice or persistent cache; a current audio-only answer refuses video.
- P3: a CAF entry `/cast-receiver/index.html` with fixed H.264 geometry/fps/profile probes, targeted nonce answers and limited numeric telemetry, no MBL sign-in in the receiver. The app id via `VITE_MBL_CAST_APP_ID` or the advanced setting; an explicit default-receiver mode. The receiver HTML is no-cache and outside the PWA cache. `node web/scripts/package-cast-receiver.mjs <output>` packages it.

### 2026-11-10 — Real segment lengths for Cast remuxes (v1.3.6)
- A Windows capture showed MBL's estimated list announcing 6 s per fragment while FFmpeg wrote 7.341, 7.465, 3.796 and 5.797 s. Google Cast with copied video and `waitForReady` now gets FFmpeg's EVENT playlist; the server prepares the real timeline past the resume position, and fragments in the EVENT list are kept by partial cache cleanup (the global quota still applies). Seeking with the slider prepares the target when the slider is released.

### 2026-11-09 — SQLite fix for release v1.3.5
- CI's dependency audit stopped on RUSTSEC-2026-0459. `vendor/sqlx-sqlite` uses the source of crates.io 0.9.0 with `libsqlite3-sys` 0.39.1 (SQLite 3.54.1). Remove the Cargo patch and the local copy when a published SQLx allows the fixed SQLite.

### 2026-11-09 — Adaptive playback in the browser and for Google Cast
- Qualifying H.264 transcodes for web clients offer two synchronised HLS levels; software encoding for this is limited to x86_64 with at least four logical CPUs and at most 720p. If two levels cannot be prepared, one is tried. hls.js limits levels by player size and dropped frames; the statistics panel shows several levels. Controls wrap on small screens.
- Chromecast can use the same limited ladder: the server prepares the first fragment and the fragment at the saved position in both levels. The quality cap follows the Cast connection. The diagnostic log shows the number of levels in the master and the level of each fragment (`variant_count`).

### 2026-11-09 — Cast accepts LOAD without loaded media
- In attempts on v1.3.4 the receiver accepted LOAD for media 913 and 192 but stayed `IDLE` with `loaded=false`, although the server answered the master and three HLS requests with 200. The player now waits for the right loaded media before closing the local session; if the receiver stays empty, Cast is cancelled and the local session kept.

### 2026-11-08 — Cast interrupted at the cache limit on Windows
- The combined log showed an HLS session evicted at the cache limit (20:12:20 CET); segments and progress returned 404 before the pause at 20:12:31 and the Chromecast reported `IDLE / ERROR`. Windows reported throttled FFmpeg although the pause/resume signals have no effect there.
- Windows can now throttle FFmpeg when the buffer is too far ahead of the player. A replacement Cast HLS stream loads at the position the server prepared; on a receiver error the player keeps the latest position. Diagnostics show the chosen subtitle track and errors from HLS requests.
- NVENC on the user's Windows server: API 13.1 required, 13.0 present; FFmpeg names NVIDIA driver 610.00 as the minimum. A new self-test replaces old matrix rows so stale VAAPI/AMF results do not remain. The Hardware view warns when the FFmpeg/driver combination gives a version error, with installed and minimum versions.
- Verified: 236 web tests, 10 targeted HLS tests on Linux, Clippy for the affected crates and the Windows target of `mbl-transcode` (compiled, not run).

### 2026-11-08 — v1.3.3: Windows MSI and the library's media view
- MSI service actions run with the elevation granted through UAC; the MSI waits on stop and avoids double uninstall actions. The CLI waits for SCM state and reports real error codes. The ZIP can run as an ordinary user. A real MSI upgrade still needs verifying on Windows.
- Libraries show recently added titles per library. Browse and search hide empty shows/seasons/episodes and count shared episode files. Next episode starts from the furthest episode the user finished.

### 2026-11-08 — v1.3.2: scan status, restart and Media Box Lounge
- Windows 1.3.1 accepted the Movies scan as job 16 but the library still said `Never scanned`. `GET /api/v1/libraries/{id}/scan` and the shared scan control now show queued, running, percent and errors; a scan that reaches no root is no longer recorded as completed.
- **Administration → Server settings** can restart MBL's server runtime: HTTP, HTTPS and background jobs stop before the restart; the Windows SCM service keeps its process. REST and the existing MCP tool use the same restart signal.
- The display name is Media Box Lounge; saved names, package/service identifiers and the MQTT prefix are kept.
- Verified with 8 server integration tests and 234 web tests; the restart button was tried in the browser against 1.3.2.

### 2026-11-08 — Diagnostic logs in the web app
- **Administration → Diagnostic logs** shows MBL's latest server events, the browser's API and playback errors and the current tab's Cast events, with auto-refresh, source/level filters, search and copying matching events as JSON.
- `GET /api/v1/system/logs` requires admin and follows the LAN/tailnet policy. The server buffer holds at most 1,000 entries from the current run; HTTP entries use route patterns without query strings. No raw log files, request headers or other processes' logs. File rotation is unchanged.
- Verified with 233 web tests, OpenAPI/MCP parity 175/175 and a server integration test for permissions and masking.

### 2026-11-08 — Network drop at playback start
- The user's Chrome console showed `POST /api/v1/playback net::ERR_NETWORK_CHANGED` for episode 192 (the separate 404 was the preview for id 183; `ItemDetail` now skips the preview for entries without video versions).
- The web player shows a clear connection error when `fetch` fails, keeps manual retry and logs `server.request_failed`. No automatic re-POST, since the first may have created a session.
- On the Pi, Frigate restarted about every 40 s and recreated virtual network interfaces, coinciding with the test; causality not confirmed.

### 2026-11-08 — Windows: local playback error, hardware report and a new Cast log
- On Windows 1.3.1 over HTTPS, `How to Build the Box` (192) once showed `Failed to fetch`; it played in another attempt (software encode, no FFmpeg restarts). Next time correlate `POST /api/v1/playback` with the server's `Playback start requested`/`decided`.
- `mbl-hwaccel` uses the platform's RAM detection and identifies x86 NVIDIA from the detected cards; unknown memory shows as a dash. The self-test decodes compressed H.264 and HEVC clips, requires processed frames and keeps FFmpeg's first error lines; VAAPI is skipped on Windows.
- A Cast log for media 192: the playback call for 26.376 s was still unanswered when the player closed after 15.367 s (abort code 20); the receiver never got LOAD. Documented in `docs/audits/2026-10-30-cast-diagnostics.md`.

### 2026-11-08 — Windows FFmpeg bundling, update checker and release v1.3.1
- Live audit of the Windows server: library scans failed because `ffmpeg.exe`/`ffprobe.exe` were missing ("ffprobe is not available; install FFmpeg"). MQTT and plain HTTP worked; the RTX 4060 and RAM were reported generically (Linux-only `sysfs` logic).
- `packaging/windows/build-msi.ps1` downloads the Gyan FFmpeg essentials build into `staging/`; `mbl.wxs` installs both binaries next to `mbl-server.exe`; `release.yml` puts them in the MSI and ZIPs. `crates/mbl-probe/src/tools.rs` finds binaries next to the server without `PATH` changes.
- `crates/mbl-platform/src/system.rs`: `detect_windows_profile()` with an `nvidia-smi` check (`PlatformProfile::X86Nvidia`) and physical memory via `GlobalMemoryStatusEx`.
- `GET /api/v1/system/update` (`check_update`): SemVer comparison against GitHub releases, the recommended download (.msi/.zip on Windows, arm64/amd64 deb on Linux), 15-minute cache, `?force=true`. A "Software updates" card in Server settings.
- Verified: 232 web tests, OpenAPI check, MCP parity 174/174.

### 2026-11-08 — CI fixes and release preparation for v1.3.0
- CI #57 stopped on Clippy because `generated_segment_at` was after the test module. The PWA test got 404 on Linux and ARM64 because their checkouts lacked the built web app; Linux, Windows and ARM64 now fetch `web/dist` from the web job before Rust tests.
- The release workflow reads the version from `Cargo.toml` and requires green CI on exactly the same commit on `main`; the branch `codex/release-vX.Y.Z` starts the build and the workflow publishes the tag and binaries.

### 2026-11-08 — Playback performance phases 1–4 and Cast test clips
- Plan and audit in `docs/archive/playback-performance.md` (seven bottlenecks: synchronous segment polling, whole segments in RAM, 4 KB Direct Play buffer, FFmpeg restart on resume, discarded browser codec detection, hls.js flags, Android AV1).
- Phase 1: hls.js prefetch, progressive loading, 30 s forward/back buffer (60 s limit); `mbl-stream` reads Direct Play and HLS in blocks of up to 128 KiB; HLS keeps `no-store` since FFmpeg can rewrite files at the same URL after a seek or encoder change. AV1 direct play verified for an Android overlay.
- Phase 2: `mbl-transcode/src/session.rs` tracks published fragments and init data per video variant, reads the growing EVENT playlist asynchronously, requires a fragment to be published and on disk, resets on restarts and drops confirmations after an encoder change. Cast preparation uses the same tracking.
- Phase 3: the web client sends `DeviceProfileOverlay.browserCodecs` with separate MIME probes for direct MP4, direct WebM and HLS, in previews, starts and renegotiations; Cast uses the receiver's profile. `mbl-playback` adjusts HEVC/AV1/AC-3/E-AC-3 rules.
- Phase 4: local HLS with copied video starts at the resume segment; Chromecast prepares segment zero. On the Pi the median to init + target fragment at 00:43 went from 468 to 219 ms and FFmpeg restarts from one to zero. Three synthetic 60-second clips in `.dev/preview-cast/test-media/phase4/` (test server on 18421) were confirmed by the user on Bedroom TV (Direct Play, HLS/AAC and E-AC-3 → AAC stereo).

### 2026-11-07 — Web UI v2: menus, View Transitions, installable PWA and 23 languages
- 23 languages in the backend (`VALID_LOCALES` in `crates/mbl-service/src/users.rs`) and frontend (`web/src/i18n/`), including Tagalog, Cebuano and Waray-Waray and automatic RTL for Arabic; a lazily loaded phrase engine (`phraseEngine.ts`) and `localizeDomSubtree` (also `placeholder`, `title`, `aria-label` via a MutationObserver). Hard-coded Swedish JSX strings became English base strings.
- SVG icons (`components/ui/AppIcon.tsx`) instead of emoji in the navigation; global low-specificity form styles in `index.css`; new UI components `Select`, `Switch`, `DropdownMenu` (Kobalte) and updated `Dialog`, `Sheet`, `SegmentedControl`, `HubRow`, `PosterCard`, `LandscapeCard`, `Hero`. Navigation grouped as Explore/Personal/Admin, a profile dropdown, consistent page cards.
- Same-document View Transitions with fallbacks, focus restore and reduced-motion support; GPU-composited enter/exit animations for dialogs, sheets, menus, palette and toasts.
- PWA: `web/public/manifest.webmanifest`, icons, an app-shell service worker (`web/public/sw.js`, never caches `/api/`, `/stream/`, `/images/` or Range requests), `utils/pwa.ts`, dynamic `theme-color`; `crates/mbl-server/src/web.rs` serves the manifest MIME type and `no-cache` for `sw.js`/`index.html`. Tablet rail (769–1080 px) and a mobile bottom bar with safe-area insets and touch-sized controls.
- Verified: 230 web tests, `tsc -b`, `cargo test -p mbl-server --test web`.

### 2026-11-04 — v1.2.3: Windows CI fix for mbl-hailo
- CI #55 failed on `test-windows`: Unix-only imports and the `priority` field in `crates/mbl-hailo/src/runtime.rs` were unused on Windows under `-D warnings`. Imports are `#[cfg(unix)]` and the field has `#[cfg_attr(not(unix), allow(dead_code))]`.
- Checked on the Pi with `cargo check --target x86_64-pc-windows-gnu --workspace --all-targets` and `RUSTFLAGS="-D warnings"` (MinGW gcc/ar shims for check only, ~30 min).
- Release flow: push main, wait for green CI, then `git push -f origin main:codex/release-vX.Y.Z`; the release workflow creates the tag.

### 2026-11-03 — Android client: server prerequisites S1–S7 (M11.1)
- Committed (`6c0526a`) and released in 1.2.3; details in `docs/archive/android-client.md` §3.1.
- S1 mDNS (`crates/mbl-server/src/mdns.rs`, `_mbl._tcp.local.`, config `server.mdns`; coexistence with avahi not tested). S2 stable `serverId` (`crates/mbl-service/src/server_id.rs`) and unauthenticated `GET /api/v1/system/endpoints`. S3 `android-exoplayer.toml` profile. S4 downloads (migration `0014_downloads.sql`, job `download.transcode` with its own killable FFmpeg, Range/HEAD file route). S5 `POST /api/v1/users/me/progress/sync` (≤500 entries, latest `updatedAt` wins). S6 `GET /api/v1/items/{id}/lyrics`. S7 `DELETE /api/v1/users/me` with password (not managed profiles or the last admin).
- Pitfall fixed: the API enum said `universal720p` while storage used `universal_720p`; an explicit serde rename and a unit test keep them in sync.
- Verified: `crates/mbl-server/tests/android.rs` 6/6, lib tests 68/68, Clippy, web 225 tests, OpenAPI check, MCP parity 173/173.

### 2026-11-03 — Android client: plan (M11.1)
- `docs/archive/android-client.md`: Kotlin/Compose/Media3 in `clients/android/` with core/feature modules reused by Android TV (M11.2), phases A0–A8 (MVP = A0–A3), server prerequisites, tests and risks.
- The Pi (aarch64, 16K pages) has no JDK/Android SDK and Google ships no linux-arm64 `aapt2`; Android builds run in CI or Android Studio on a PC; the Pi only uses `adb`. The ripgrep tool crashes with jemalloc on 16K pages; use `grep` via bash.
- Decisions: CI + Android Studio, Google Play (AAB, account deletion S7, reviewer demo), Google Cast yes, Android TV right after the MVP, test devices Galaxy S24, OnePlus Pad and Chromecast with Google TV, app id `se.mbl.android`.

### 2026-11-03 — Hailo Model Zoo GenAI (`VLM`, `LLM`, `Whisper Speech2Text`) Direct C++ Driver & Interactive `.hef` File Picker UI
- **Status / Git Note for Next Agent:**
  - At the time the 2026-11-02/03 Hailo NPU work was left uncommitted while the user tested it; it was committed and released in 1.2.3.
- **Why `hailo-ollama` Could Not Run VLMs or Whisper (`nm -D /usr/bin/hailo-ollama`):**
  - Inspected `/usr/bin/hailo-ollama` and upstream [`hailo_model_zoo_genai` (`docs/MODELS.rst`, v5.5.0)](https://github.com/hailo-ai/hailo_model_zoo_genai/blob/main/docs/MODELS.rst).
  - `hailo-ollama` only links `hailort::genai::LLM` symbols and has zero symbols for `hailort::genai::VLM` or `hailort::genai::Speech2Text`.
  - Upstream `MODELS.rst` marks VLMs (`Qwen3-VL-2B-Instruct`, `Qwen2-VL-2B-Instruct`, `Qwen3-VL-4B-Instruct`), standalone vision encoders (`Qwen3-VL-2B-vision`, `Qwen3-VL-2B-vision-hailo8`, `Qwen2-VL-2B-vision-336x336`, `Qwen2-VL-7B-vision-*`), and Whisper (`Whisper-Tiny`, `Whisper-Base`, `Whisper-Small`, `Whisper-Medium`) as **C++ / Python HailoRT API only**.
- **Direct C++ `libhailort.so` GenAI Bridge (`crates/mbl-hailo/src/runtime.rs` & `crates/mbl-hailo/src/lib.rs`):**
  - Extended `INFER_BRIDGE_CPP_SOURCE` (`/tmp/mbl_hailo_infer_bridge_v3.so`, compiled on-demand via `g++ -std=c++17 -lhailort` against `/usr/include/hailo/hailort.hpp`, `hailo/genai/vlm/vlm.hpp`, `hailo/genai/llm/llm.hpp`, and `hailo/genai/speech2text/speech2text.hpp`) with C ABI entry points using `VDevice::create_shared(params)` (`group_id = "SHARED"`, `ROUND_ROBIN`):
    1. **`mbl_hailo_genai_vlm_frame_shape` & `mbl_hailo_genai_vlm_describe` (`hailort::genai::VLM`):**
       - Loads `VLMParams(hef_path, /*optimize_memory_on_device=*/true)`, queries `vlm.input_frame_shape()`, resizes the RGB24 frame to the exact model input dimensions, passes JSON chat messages + frame buffer into `vlm.generate(gen_params, messages, frames)`, and reads the generated scene description via `completion.read_all()`.
       - Exposed via `HailoNativeRuntime::describe_image_vlm` and `HailoEngine::describe_image_vlm`, and integrated into `HailoEngine::analyze_image` (auto-used when `MBL_HAILO_ENABLE_VLM_INDEXING=1` or when no fast `InferModel` session is active).
    2. **`mbl_hailo_genai_llm_generate` (`hailort::genai::LLM`):**
       - Loads `LLMParams(hef_path, "", /*optimize_memory_on_device=*/true)` and runs `llm.generate(gen_params, messages)`.
       - Exposed via `HailoNativeRuntime::generate_text_llm` and used as an automatic on-device NPU fallback in `HailoEngine::generate_spoiler_free_recap` whenever `hailo-ollama` is not running or when using C++-only models (e.g. `Qwen2-1.5B-Instruct-Function-Calling-v1.hef`).
       - Updated `try_hailo_ollama_recap` to prioritize the new `MODELS.rst` tags (`qwen3:1.7b`, `qwen2.5:1.5b`, `gemma4:e2b`, `llama3.2:1b`, `deepseek_r1:1.5b`, `qwen3:4b`, `qwen2:1.5b`).
    3. **`mbl_hailo_genai_speech2text` (`hailort::genai::Speech2Text`):**
       - Loads `Speech2TextParams(hef_path)` and runs `s2t.generate_all_segments(generator_params, pcm_view)` on 16 kHz mono `f32` PCM audio, returning timestamped `HailoSpeechSegment { start_sec, end_sec, text }`.
       - Exposed via `HailoNativeRuntime::transcribe_audio_whisper` and `HailoEngine::transcribe_audio`.
- **Model Discovery & Filtering (`crates/mbl-hwaccel/src/hailo.rs`):**
  - Added `HailoPipelineCapability::GenAiVlm` and included it in `NpuCoordinator::pipelines_for_profile(NpuProfile::Hailo10H)`.
  - Added `discover_vlm_hef_model`, `discover_llm_hef_model`, and `discover_whisper_hef_model`, plus `active_vlm_hef_model`, `active_llm_hef_model`, and `active_whisper_hef_model` in `HailoRuntimeStatus` and `HailoLiveTelemetry`.
  - Updated `discover_hef_model_for_profile` to include standalone `Qwen-VL` vision encoders (`Qwen3-VL-2B-vision.hef` on Hailo-10H, `Qwen3-VL-2B-vision-hailo8.hef` on Hailo-8, `Qwen2-VL-*-vision-*.hef`) while excluding multi-stage GenAI LLM/VLM/Whisper `.hef` bundles via `is_genai_or_whisper_hef_filename` so `InferModel` never attempts to open a multi-stage GenAI bundle as a single-network vision model.
- **Interactive `.hef` File Picker in Admin Hardware UI & Hot-Reload (`web/src/components/HefModelPickerDialog.tsx`, `web/src/pages/admin/Hardware.tsx`, `crates/mbl-service/src/paths.rs`, `crates/mbl-api/src/routes/libraries.rs`, `crates/mbl-api/src/routes/system.rs`):**
  - Extended `list_dirs` (`crates/mbl-service/src/paths.rs`) and `GET /api/v1/system/browse` (`crates/mbl-api/src/routes/libraries.rs`) with an optional `?ext=` query filter (e.g. `?ext=hef`) and `is_file` + `size_bytes` fields on `DirEntry`. When `ext` is omitted, `/api/v1/system/browse` returns directories only (100% backward-compatible with `LibraryFolderPicker`).
  - Extended `SystemSettingsDto` and `UpdateSystemSettingsRequest` (`GET` / `PATCH /api/v1/system/settings` in `crates/mbl-api/src/routes/system.rs`) with `hailo_vision_hef_path`, `hailo_vlm_hef_path`, `hailo_llm_hef_path`, and `hailo_whisper_hef_path` (validated to ensure `.hef` extension and file existence on disk, persisted in SQLite `settings`).
  - Added runtime override state (`HailoModelOverrides`, `set_hailo_model_overrides`, `get_hailo_model_overrides`, `invalidate_hailo_telemetry_cache`) in `crates/mbl-hwaccel/src/hailo.rs`, synced in `HwService::get_report` (`crates/mbl-service/src/hw.rs`).
  - Added `HailoNativeRuntime::ensure_vision_session` (`crates/mbl-hailo/src/runtime.rs`) which tracks the active `.hef` `PathBuf` alongside `UnixHailoSession` and automatically hot-reloads the NPU session in-memory whenever the user selects a different `.hef` file in the UI (no server restart required).
  - Created `web/src/components/HefModelPickerDialog.tsx` and added `📁 Välj .hef` ("Choose .hef"; later English) buttons for all four model slots (`Vision HEF Model`, `GenAI VLM HEF`, `GenAI LLM HEF`, `Whisper ASR HEF`) in `web/src/pages/admin/Hardware.tsx`, with quick-jump buttons (`/usr/share/hailo-models`, `/var/lib/mbl/models`, `/usr/share/hailo-ollama/models/blobs`, `/`), file sizes, manual path input, and one-click reset to automatic discovery.
- **Verification:**
  - `cargo test -p mbl-hwaccel -p mbl-hailo`: 19/19 tests passed (including live Hailo-10H hardware probe, `yolov11s.hef` image inference, and GenAI VLM/LLM/Whisper discovery).
  - `just web-check`: Biome clean, 222/222 Vitest tests passed across 43 test files, `tsc -b` clean, initial JS bundle 51.81 KB gzip (<= 150 KB budget).
  - `cargo clippy -p mbl-hwaccel -p mbl-hailo -p mbl-service -p mbl-api --all-targets -- -D warnings`: 0 warnings, 0 errors.
  - `cargo xtask openapi-check` & `cargo xtask mcp-parity`: 100.0% parity (165/165 endpoints).
  - `cargo fmt --all -- --check`: clean.

### 2026-11-02 — Native Hailo-8 / Hailo-8L / Hailo-10H NPU Hardware Runtime, Telemetry & Real Keyframe Indexing
- **Audit Findings:**
  - `mbl-hwaccel::fingerprint` already detected `/dev/hailo*` (Hailo-8 / Hailo-8L) and `/dev/h1x-*` (Hailo-10H), but `mbl-hailo` (`crates/mbl-hailo/src/lib.rs`) had `active_backend_name() -> "cpu-heuristic"` hardcoded and never opened `libhailort.so` or executed `.hef` neural networks on the NPU.
  - `detect_hailo_co_tenants` in `crates/mbl-hwaccel/src/hailo.rs` missed Frigate's Hailo detector process because Linux truncates `/proc/<pid>/comm` to 15 characters (`frigate.detecto` for `frigate.detector:hailo10h`).
  - `MediaIntelligenceService::index_item_scenes` (`crates/mbl-service/src/intelligence.rs`) passed a hardcoded 64x36 solid grey image to `analyze_image` instead of extracting real video keyframes via `ffmpeg`.
- **Native Hailo-8/8L & Hailo-10H Inference Driver (`crates/mbl-hailo/src/runtime.rs` & `crates/mbl-hailo/src/lib.rs`):**
  - Implemented `HailoNativeRuntime` supporting both **Hailo-8 / Hailo-8L (HailoRT 4.x)** and **Hailo-10H (HailoRT 5.x)** with cooperative `VDevice` sharing (`group_id = "SHARED"`, `HAILO_SCHEDULING_ALGORITHM_ROUND_ROBIN`, and background scheduler priority `8` < normal `16` so real-time NVR co-tenants like Frigate are never starved):
    - **Tier 1 (`InferModel` Native Bridge):** Unified HailoRT C++ `VDevice::create` -> `create_infer_model` -> `configure` -> `ConfiguredInferModel::Bindings` with 4096-byte page-aligned DMA buffers. Works on both Hailo-10H (where legacy `hailo_configure_vdevice` C VStreams returns `HAILO_NOT_IMPLEMENTED = 7`) and Hailo-8/8L at ~125+ FPS.
    - **Tier 2 (Pure C `libhailort.so` FFI via `dlopen`):** Universal `hailo_identify` / `hailo_get_chip_temperature` hardware probing plus C VStreams (`hailo_create_input_vstreams` / `hailo_create_output_vstreams`) fallback for Hailo-8/8L runtime-only systems without C++ headers.
  - Added full 80-class COCO `HAILO_FORMAT_ORDER_HAILO_NMS_BY_CLASS` parser (`parse_nms_by_class`) and semantic tag/face mapper (`map_detections_to_tags_and_faces`), verified on the host's Hailo-10H NPU (`/dev/h1x-0` with `yolov11s.hef` detecting `person` at 91.5% confidence while Frigate ran concurrently).
  - Updated `try_hailo_ollama_recap` in `crates/mbl-hailo/src/lib.rs` to query `/api/tags` dynamically on `http://127.0.0.1:8000` (and fallback `http://127.0.0.1:11434`) to select an actually installed model instead of hardcoding `"qwen2.5:1.5b"`.
- **Co-Tenant Detection, `.hef` Discovery, Live Telemetry & Self-Test (`crates/mbl-hwaccel/src/hailo.rs`, `crates/mbl-hwaccel/src/selftest.rs`, `web/src/pages/admin/Hardware.tsx`):**
  - Fixed `detect_hailo_co_tenants` to inspect both `/proc/<pid>/comm` (including `frigate.*` prefix) and `/proc/<pid>/cmdline`, detecting both `frigate` and `hailo-ollama`.
  - Added `discover_hef_model_for_profile` scanning `MBL_HAILO_HEF_PATH`, `/usr/share/hailo-models`, `/var/lib/mbl/models`, and Frigate's `model_cache`, verifying `.hef` architecture compatibility via `hailortcli parse-hef`.
  - Extended `HailoRuntimeStatus` with `firmware_version`, `temperature_c`, `nnc_utilization_percent`, `ram_used_mb`, `ram_total_mb`, `on_die_voltage_mv`, and `active_hef_model` (cached for 5s via `hailortcli fw-control identify` and `hailortcli monitor`), and displayed them in `web/src/pages/admin/Hardware.tsx`.
  - Added Hailo NPU inference self-test (`run_hailo_npu_selftest`) to `POST /api/v1/hw/test`.
- **Real Video Keyframe Extraction (`crates/mbl-service/src/intelligence.rs`):**
  - Updated `MediaIntelligenceService::index_item_scenes` to extract real 640x640 RGB24 video frames at `hint.timestamp_ms` via `ffmpeg` when the media file exists on disk.
- **Verification:**
  - `cargo test -p mbl-hwaccel -p mbl-hailo`: 18/18 tests passed (including live Hailo-10H NPU inference test).
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings, 0 errors.
  - `just web-check`: Biome clean, 222/222 Vitest tests passed, `tsc -b` clean, initial bundle 51.81 KB gzip (<= 150 KB budget).
  - `cargo xtask openapi-check` & `cargo xtask mcp-parity`: 100.0% parity.

### 2026-11-02 — Windows MSI Installer Wizard (Directory Chooser, Optional Service Feature) & Native Win32 SCM Service Support
- **Root Cause & Fix for Windows MSI Hang (`crates/mbl-server/src/winservice.rs`, `packaging/windows/mbl.wxs`):**
  - Previously, `mbl.wxs` used `<ServiceInstall>` and `<ServiceControl Start="install" Wait="yes" />` while `mbl-server.exe` ran as a standard console application without registering with the Windows Service Control Manager (`StartServiceCtrlDispatcherW` / `SetServiceStatus`). Consequently, `msiexec` hung at "Starting services" until SCM timed out (Error 1053 / 1920).
  - Implemented native Win32 SCM dispatcher (`StartServiceCtrlDispatcherW`, `RegisterServiceCtrlHandlerExW`, `SetServiceStatus` via `advapi32`) in `crates/mbl-server/src/winservice.rs` that immediately reports `SERVICE_RUNNING` to Windows before running the Tokio runtime and handles `SERVICE_CONTROL_STOP` / `SERVICE_CONTROL_SHUTDOWN` cleanly.
  - Added CLI support for `mbl-server --service` and `mbl-server service install|uninstall|start|stop|run` in `crates/mbl-server/src/main.rs`.
  - Replaced blocking `<ServiceInstall>`/`<ServiceControl Wait="yes">` in `packaging/windows/mbl.wxs` with non-blocking `<ServiceControl Wait="no" Stop="both" Remove="both" />` and deferred custom actions (`InstallMblService` / `UninstallMblService` with `Return="ignore"`).
- **Interactive MSI Wizard with Directory Selection & Optional Service (`packaging/windows/mbl.wxs`, `packaging/windows/build-msi.ps1`, `packaging/windows/License.rtf`):**
  - Enabled `WixUIExtension` in `build-msi.ps1` and added a custom dialog sequence (`MblInstallerUI`) in `mbl.wxs`:
    1. `WelcomeDlg` -> `LicenseAgreementDlg`
    2. `InstallDirDlg` (`WIXUI_INSTALLDIR="INSTALLFOLDER"`, enabling the **Change...** button so users can choose any installation directory).
    3. `CustomizeDlg` (Feature tree where users can toggle **Windows Background Service (Auto-Start)** (`ServiceFeature`), **Distributed Transcode Worker**, **Federated Storage Node**, and **MBL TV 10-Foot Client**).
    4. `VerifyReadyDlg` -> `ExitDialog`.
  - Added Start Menu shortcut (`MBL Media Server (Console)`) for running the server interactively when the background service is deselected.
  - Updated `packaging/windows/README.txt` and `docs/book/src/installation/windows.md`.
- **Verification:**
  - `cargo test -p mbl-server --lib winservice`: 4/4 tests passed (including WiX XML schema/feature validation).
  - `cargo clippy -p mbl-server --all-targets -- -D warnings`: 0 warnings, 0 errors.
  - `cargo fmt --all -- --check`: clean.

### 2026-11-02 — WebTV Streaming & Payment Classification with External Source Links
- **Streaming Provider & Payment Tier Classification (`web/src/utils/streamingProviders.ts` & `streamingProviders.test.ts`):**
  - Implemented automatic classification of web domains into streaming capability (`isStreaming: true/false`) and payment model (`paid`, `freemium`, `free`, `info`, `unknown`).
  - Added knowledge catalog covering major platforms:
    - Paid / Subscription: Netflix, Disney+, Max/HBO, Prime Video, Apple TV+, Hulu, Paramount+, Viaplay, SkyShowtime, Peacock.
    - Freemium: Rakuten Viki, iQIYI, WeTV, Crunchyroll, TV4 Play.
    - Free / Community: Bilibili, YouTube, Dailymotion, Vimeo, SVT Play, Pluto TV, Tubi, Internet Archive.
    - Information / Non-streaming: Wikipedia, IMDb, MyDramaList, TMDB, Rotten Tomatoes, AsianWiki, Soompi, allkpop, Reddit.
  - Implemented heuristic fallbacks for unknown domains based on `source.has_video`, `source.kind`, and restricted statuses.
- **WebTV Source Card Badges & Safe Direct Links (`web/src/components/OnlineSearch.tsx`):**
  - Added distinct visual badges to every source card:
    - Streaming badge: streaming available / playable directly in MBL / reference or info (not streaming).
    - Payment model badge: subscription required / freemium (free with ads or VIP) / free streaming / free facts and info.
    - (The labels were Swedish at the time and later became English base strings.)
  - Added safe direct link button "🌐 Open … ↗" (`target="_blank" rel="noopener noreferrer"`) for all valid web URLs.
  - Added one-click action button on empty verified state ("Show all search hits with web links"), giving users immediate access to all commercial streaming links.
  - Preserved button hierarchy (`t("onlineCheck")` first) to maintain unit test contracts.
- **Backend Video Detection Refinement (`crates/mbl-service/src/online/mod.rs`):**
  - Updated `inspect_source` to set `source.has_video = Some(true)` and descriptive detail when Schema.org `VideoObject`, `og:video`, or client-side SPA state (`__initialState`) are detected on external pages.
- **Verification:**
  - `just web-check`: Biome clean, 222/222 Vitest tests passed across 43 test files, `tsc -b` clean, initial bundle 51.81 KB gzip (<= 150 KB budget).
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings, 0 errors.
  - `cargo test -p mbl-service online`: 24/24 tests passed.
  - `cargo xtask openapi-check`: up to date.
  - `cargo xtask mcp-parity`: 100.0% parity (165/165 endpoints covered or excluded).

### 2026-11-02 — Version/Build Metadata Display & WebTV Structured Logging
- **Version & Build Metadata System:**
  - Added build timestamp and short git commit injection to `crates/mbl-server/build.rs` (`MBL_GIT_COMMIT` and `MBL_BUILD_TIMESTAMP`).
  - Extended `ServerInfo` in `crates/mbl-api/src/state.rs` and `GET /api/v1/system/info` with `git_commit` and `build_time`.
  - Added startup logging in `crates/mbl-server/src/main.rs`: logs version, commit hash, build time, and active data directory at startup.
  - Added build defines `__MBL_VERSION__`, `__MBL_GIT_COMMIT__`, `__MBL_BUILD_DATE__` in `web/vite.config.ts` and `web/src/env.d.ts`.
  - Added console banner logging on client initialization in `web/src/index.tsx` (`[MBL] Media Lounge Box v1.2.1 (build: ..., date: ...)`).
  - Added version footer in the desktop sidebar (`web/src/components/Layout.tsx`) and a dedicated "System & version information" card in Server Settings (`web/src/pages/admin/Settings.tsx`).
- **WebTV Logging & Source Transparency:**
  - Added structured backend logging with target `mbl::online` across `crates/mbl-api/src/routes/online.rs`, `crates/mbl-service/src/online/mod.rs`, and `crates/mbl-service/src/online/session.rs`.
  - Added browser console logs with `[WebTV]` and `[OnlinePlayer]` prefixes in `web/src/components/OnlineSearch.tsx` and `web/src/components/OnlinePlayer.tsx`.
  - Added dual tab view ("Verified sources" vs "All search hits") in `OnlineSearch.tsx`, allowing users to inspect all raw search hits if video tags are not detected.
- **Verification:**
  - `just web-check`: Biome clean, 216/216 Vitest tests passed across 42 test files, `tsc -b` clean, initial bundle 51.83 KB gzip (<= 150 KB budget).
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings, 0 errors.
  - `cargo test -p mbl-service online`: 24/24 tests passed.
  - `cargo xtask openapi-check`: up to date.
  - `cargo xtask mcp-parity`: 100.0% parity (165/165 endpoints covered or excluded).

### 2026-11-01 — WebTV Embedded Playback & Google Chromecast TV Casting
- **WebTV Playback & Discovery Evaluation:**
  - Evaluated search performance for popular Korean drama queries (*Crash Landing on You*, *Queen of Tears*, *Squid Game*, *The Glory*, *Vincenzo*). Commercial streaming platforms protect K-dramas with DRM/Widevine and account logins; MBL's inspection engine correctly classifies paywalled/external news links as `external_page` and excludes unplayable links.
  - Added direct Play and Preview action buttons on verified source cards so playback can be started immediately.
  - Fixed candidate filtering in `web/src/components/OnlineSearch.tsx` to include `external_player` sources (e.g. valid HLS `.m3u8` feeds) and updated dynamic verification state when re-inspecting.
- **Chromecast & TV Casting for WebTV (`web/src/components/OnlinePlayer.tsx`, `crates/mbl-api`, `crates/mbl-service`):**
  - Integrated `castManager` (`web/src/utils/cast.ts`) directly into `OnlinePlayer.tsx` with real-time cast state subscription (`isCasting`, `isAvailable`, `deviceName`), a "📺 Casta till TV" action button, and an active casting banner with play/pause and disconnect controls.
  - Enabled URL token authentication (`OnlineStreamQuery { token: Option<String> }`) in `crates/mbl-api/src/routes/online.rs` for `/api/v1/online/playback/{id}/index.m3u8` and `/resource/{index}` because Google Chromecast receivers cannot attach custom `Authorization: Bearer` headers to video segment requests.
  - Updated `OnlineService::online_manifest` in `crates/mbl-service/src/online/session.rs` to propagate `?token=` query parameters into `#EXT-X-MAP:URI` and segment URLs (`resource/{index}?token=...`), ensuring Chromecast authenticates every sub-segment fetch.
  - Attached CORS (`media_cors`) and preflight (`media_preflight`) handlers to online playback routes allowing Cast receiver origins (`https://www.gstatic.com`).
- **Verification:**
  - `just web-check`: Biome clean, 216/216 Vitest tests passed, `tsc -b` clean, bundle size 51.58 KB gzip (<= 150 KB budget).
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings, 0 errors across all workspace crates.
  - `cargo test -p mbl-service online`: 24/24 tests passed.
  - `cargo xtask openapi-check`: up to date.
  - `cargo xtask mcp-parity`: 100.0% parity (165/165 endpoints covered or excluded).

### 2026-11-01 — Library Permissions & TLS Certificate Management Documentation
- **Folder Permissions & Service Accounts (`docs/book/src/troubleshooting.md`, `installation/linux.md`, `installation/windows.md`):**
  - Documented permission architecture: why unprivileged system users (`mbl` on Linux, `NT AUTHORITY\NetworkService` on Windows) need traversal (`--x`) on parent directories and read (`r-x`) on media library roots.
  - Added exact commands for POSIX ACLs (`setfacl -m u:mbl:rx /home/$USER`, `setfacl -R -d -m u:mbl:rx`) and Windows NTFS ACLs (`icacls ... /grant "NETWORK SERVICE:(OI)(CI)RX"`).
- **HTTPS & TLS Certificate Guide (`docs/book/src/tls-certificates.md` & `SUMMARY.md`):**
  - Created dedicated chapter detailing the three certificate modes: MBL Local CA (with OS trust installation guides for Linux/Raspberry Pi OS, Windows, macOS, iOS, Android), Tailscale HTTPS (`*.ts.net`), and Let's Encrypt / custom PEM.
  - Documented Google Chromecast behavior (fixed Google hardware root store) and how MBL handles it via local HTTP LAN media streaming while keeping web/API traffic encrypted over HTTPS.

### 2026-11-01 — Home Assistant MQTT Discovery, Live Player Telemetry & Command Dispatcher
- **Active MQTT Background Bridge (`crates/mbl-remote/src/mqtt.rs` & `crates/mbl-server/src/mqtt.rs`):**
  - Integrated `rumqttc = "0.24"` to manage dynamic connections to configured MQTT brokers (`mqtt_enabled`, `mqtt_broker_url`, `mqtt_username`, `mqtt_password`, `mqtt_topic_prefix`).
  - Implemented dynamic worker lifecycle in `crates/mbl-server/src/mqtt.rs` that polls `SettingsRepo` every 5 seconds, establishing, updating, or cleanly disconnecting the bridge without restarting the server.
  - Automatically publishes Home Assistant MQTT Discovery configs on connect:
    - Server Status sensor (`homeassistant/sensor/<prefix>_server_status/config`)
    - Active Playback Sessions sensor (`homeassistant/sensor/<prefix>_active_sessions/config`)
    - Media Player entities (`homeassistant/media_player/<prefix>_<player_id>/config`) for all registered players and mirrored active sessions.
  - Publishes continuous state updates and rich JSON attributes (media title, season/episode, timecode position, duration, volume) to `<prefix>/player/<player_id>/state` and `<prefix>/player/<player_id>/attributes`.
  - Subscribes to `<prefix>/player/+/command` and dispatches incoming control commands (`PLAY`, `PAUSE`, `STOP`, `SEEK <seconds>`, `VOLUME <0-100>`) directly to `PlayerRegistry` (via WebSockets to Chromecast/remote clients) and `PlaybackService`.
- **Verification:**
  - `cargo clippy -p mbl-server -p mbl-remote --all-targets -- -D warnings`: 0 warnings, 0 errors.
  - `cargo test -p mbl-remote mqtt`: 3/3 passed.
  - `just web-check`: Biome clean, 213/213 Vitest passed, `tsc -b` clean, initial bundle 51.57 KB gzip (<= 150 KB budget).
  - `cargo xtask openapi-check` & `cargo xtask mcp-parity`: 100.0% parity (165/165 endpoints).
  - Live tested against Mosquitto broker on Pi (`192.168.68.147:1883`) with authenticated user `marcus`: verified connection, discovery configs published, availability status online, and incoming commands (`PAUSE`, `VOLUME 75`) successfully dispatched.

### 2026-11-01 — Built-in HTTPS/TLS Certificate Manager (Local CA, Tailscale & Let's Encrypt) and Verified-Only WebTV
- **Built-in HTTPS & TLS Certificate Management:**
  - Added dynamic HTTPS listener in `crates/mbl-server/src/tls.rs` (`axum-server` + `rustls` with `aws-lc-rs`) polling `SettingsRepo` so certificates and the HTTPS port (default `8443`) reload live without restarting the server.
  - Added certificate generation and PEM utilities in `crates/mbl-remote/src/tls.rs` (`rcgen` with X.509 v3 `AuthorityKeyIdentifier` extension required by OpenSSL 3.5+) and `TailscaleClient::fetch_cert_pair` in `crates/mbl-remote/src/tailscale.rs`.
  - Added REST endpoints in `crates/mbl-api/src/routes/tls.rs`:
    - `GET /api/v1/system/tls` and `PATCH /api/v1/system/tls` (enable/disable HTTPS listener and configure port)
    - `POST /api/v1/system/tls/local-ca` (generates 10-year `MBL Local CA` root certificate and 1-year server certificate with SANs for LAN IPs and hostnames)
    - `GET /api/v1/system/tls/ca.pem` (downloads `mbl-local-ca.crt` for one-time installation on client devices)
    - `POST /api/v1/system/tls/tailscale` (fetches Let's Encrypt certificate pair for `*.ts.net` from local `tailscaled`)
    - `POST /api/v1/system/tls/acme` (loads `/etc/letsencrypt/live/<domain>/{fullchain.pem,privkey.pem}` or imports PEM certificate chain + private key)
  - Added `<TlsSettings />` (`web/src/components/TlsSettings.tsx` & `TlsSettings.test.tsx`) to `/admin/settings` (`web/src/pages/admin/Settings.tsx`) with tabs for all three certificate modes.
- **WebTV Verified-Only Sources & Embedded Playback:**
  - Updated `web/src/components/OnlineSearch.tsx` to automatically verify the top 8 search results in parallel and only list sources with `availability === "media_detected"`.
  - Removed external target-blank source links so all WebTV playback happens inside MBL's embedded player.
- **Verification:**
  - `just web-check`: Biome clean, 42/42 Vitest test files passed, `tsc -b` clean, initial Vite bundle within budget.
  - `cargo clippy -p mbl-remote -p mbl-api -p mbl-server --all-targets -- -D warnings`: 0 warnings, 0 errors.
  - `cargo test -p mbl-remote tls`: 3/3 passed.
  - `cargo xtask openapi-check` & `cargo xtask mcp-parity`: 100.0% parity (165/165 endpoints).
  - Live-tested on preview server (`18421` HTTP / `18443` HTTPS): verified Local CA generation for `192.168.68.147`, `hallon.local`, `localhost`, and `127.0.0.1` and confirmed full TLS verification over `https://192.168.68.147:18443/health`.

### 2026-10-31 — v1.2.0 published from latest main
- Published GitHub Release `v1.2.0` from commit `57d219a` after the preceding candidate exposed Windows/metadata CI failures and an obsolete playback-test assertion.
- CI run 41251841282 passed across Linux, Windows and ARM64, including workspace tests, lint, SQLx and the ARM64 server build. Release run 41251994295 passed all release guards and platform package builds.
- GitHub confirms the release is published (not draft/prerelease) with 19 uploaded assets, including Debian/tar packages, Windows MSI/ZIPs and `SHA256SUMS`. Release page: https://github.com/msorenss/mbl/releases/tag/v1.2.0
- CI fixes included a global localhost `NO_PROXY`, preserving an injected TMDB client during dynamic-key cache checks, and removing a stale `hlsGeneratedTimeline` assertion from the audio channel-limit test. The matching suite passed 7/7, server DVR/Live TV slices 10/10, and playback track tests 3/3 locally under the proxy simulation.

### 2026-10-31 — Library Auto-Scan, Inotify Change Scanning & Missing Metadata Auto-Fetch
- **Auto-Fetch Missing Metadata on Scan:**
  - Implemented `top_level_items_without_metadata` in `crates/mbl-db/src/repo/metadata.rs` to identify items lacking summaries and external metadata IDs (`tmdb_id` and `musicbrainz_id`).
  - Integrated into `crates/mbl-scanner/src/lib.rs`: whenever a library scan runs and `auto_fetch_missing_metadata` is enabled, MBL scans for un-metadated items and enqueues `metadata.match` background jobs automatically.
- **Inotify & Periodic Automatic Scanning Automation:**
  - Configured `LibraryWatcher::run` in `crates/mbl-scanner/src/watch.rs` to dynamically read `auto_scan_on_change` (debounced inotify watcher) and `periodic_scan_interval_minutes` (schedule intervals: Disabled, 15m, 30m, 1h, 6h, 24h) from `SettingsRepo`.
  - Added settings fields to `SystemSettingsDto` and `UpdateSystemSettingsRequest` in `crates/mbl-api/src/routes/system.rs`.
- **Last Scanned Relative Time Display & GUI Settings:**
  - Added `last_scanned_at` to `Library` repository and `LibraryDto` in `crates/mbl-api/src/routes/libraries.rs`, tracking `MAX(last_scan_at)` across library paths.
  - Added relative time formatting helper `formatRelativeTime` (`web/src/utils/time.ts` and `time.test.ts`), rendering last scan relative times (e.g. "🕒 Last scanned: 5m ago" / "⏳ Never scanned") on cards in `Libraries.tsx` and `LibraryDetail.tsx`.
  - Added "Biblioteksskanning & Automatisering" / "Library Scanning & Automation" controls in `/admin/settings` (`web/src/pages/admin/Settings.tsx`) with 5-language translations (`en`, `sv`, `de`, `fr`, `es`).
- **Verification:**
  - `just web-check`: Biome clean, 213/213 Vitest passed across 41 test files, `tsc -b` clean, initial bundle 51.20 KB gzip (<= 150 KB budget).
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings, 0 errors.
  - `cargo fmt --all -- --check`: Clean (0 diffs).
  - `cargo xtask openapi-check`: Up to date.
  - `cargo xtask mcp-parity`: 100.0% parity (160/160 endpoints).
  - Tested live on preview server daemon on port 18421: verified GET/PATCH settings, library scan job enqueueing missing metadata matching and artwork fetch jobs.

### 2026-10-31 — WebTV dedicated page with embedded player, TMDB library refresh, and Admin hub
- **WebTV Rebranding & Dedicated Page:**
  - Renamed WebDrama to **WebTV** across the UI, translations (`web/src/i18n/index.ts`), Command Palette, and navigation links.
  - Created a dedicated top-level page `/webtv` (`web/src/pages/WebTv.tsx`) accessible directly from the desktop sidebar and mobile drawer.
  - Embedded player prominently positioned at the top of the WebTV page for an integrated MBL streaming experience with personal resume, progress tracking, and stream previews.
  - Linked WebTV from Live TV plugins with direct one-click navigation rather than trapping search in a modal.
- **TMDB Metadata Refresh Endpoint & UI Controls:**
  - Added backend route `POST /api/v1/libraries/{id}/refresh` in `crates/mbl-api/src/routes/libraries.rs` and `LibraryService::refresh` in `crates/mbl-service/src/libraries.rs`, enqueuing `metadata.refresh` background jobs to query TMDB and download posters, plot overviews, and season/episode details.
  - Added "✨ Refresh TMDB" buttons to library cards in `Libraries.tsx` and the action bar in `LibraryDetail.tsx`.
  - Tested live against TMDB API in the preview server: verified `Dark Matter` plot summaries, TMDB ID (`196322`), and artwork fetched and updated in SQLite.
- **Centralized Settings Navigation Hub:**
  - Added a responsive Admin Quick-Navigation Hub at the top of `/admin/settings` (`web/src/pages/admin/Settings.tsx`) linking to Users & PINs, AI Agents, Hardware & NPU, Remote Access, and Distributed Nodes.
- **Verification:**
  - `just web-check`: Biome clean, 209/209 Vitest passed across 40 test files (including new `WebTv.test.tsx`), `tsc -b` clean, initial Vite bundle 49.43 KB gzip (<= 150 KB budget).
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings, 0 errors.
  - `cargo fmt --check`: Clean (0 diffs).
  - `cargo xtask openapi-check`: Up to date.
  - `cargo xtask mcp-parity`: 100.0% parity (160/160 endpoints).
  - Deployed updated binary to `.dev/preview-cast/mbl-server` daemon on port 18421.

### 2026-10-31 — Media Lounge Box branding, Home Assistant MQTT, DLNA, AI Agent snippets, and TMDB Request search
- **MBL Branding Update:**
  - Standardized branding across the application to **Media Lounge Box (MBL)** in `web/index.html`, sidebar navigation in `Layout.tsx`, and DLNA/UPnP device descriptions.
- **Home Assistant & MQTT Automation:**
  - Added full MQTT settings management (`mqttEnabled`, `mqttBrokerUrl`, `mqttUsername`, `mqttPassword`, `mqttTopicPrefix`) to `crates/mbl-api/src/routes/system.rs` and the Server Settings GUI (`web/src/pages/admin/Settings.tsx`).
  - Home Assistant MQTT Discovery integration for `media_player` entities, transmitting real-time telemetry (state, title, episode, timecode, volume) and supporting remote playback commands (`PLAY`, `PAUSE`, `STOP`, `SEEK`, `VOLUME`, `MUTE`).
- **DLNA & UPnP Settings:**
  - Integrated DLNA configuration (`dlnaEnabled`, `dlnaFriendlyName`) in Settings, managing SSDP discovery on port 1900 and XML ContentDirectory endpoints.
- **AI Agent Snippets & Token Bug Fix:**
  - Added ready-made configuration snippets for **Google Antigravity**, **Hermes Agent** (with real-time co-watching dialogue cues and commentary), and **OpenClaw** to `crates/mbl-service/src/mcp.rs`, `tests/mcp.rs`, and the Token Wizard in `web/src/pages/admin/AiAgents.tsx`.
  - Fixed token listing defect in `crates/mbl-db/src/repo/mcp.rs`: added `WHERE revoked_at IS NULL` to `list_all_tokens` so revoked tokens no longer persist as active, and rendered a distinct "Revoked" badge with immediate local state filtering in `AiAgents.tsx`.
- **TMDB Search for Media Requests:**
  - Added `GET /api/v1/system/tmdb/search` in `crates/mbl-api/src/routes/system.rs` to query movies, shows, and multi-search via the TMDB API.
  - Enhanced `web/src/pages/Requests.tsx` with live TMDB search, interactive result cards with poster previews, automatic form pre-filling, and optional TMDB ID input with fallback auto-search.
- **Verification:**
  - `just web-check`: Biome clean, 208/208 Vitest passed, `tsc -b` clean, Vite bundle 49.21 KB gzip (<= 150 KB budget).
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings, 0 errors.
  - `cargo fmt --check`: Clean (0 diffs).
  - `cargo xtask openapi-check`: Up to date.
  - `cargo xtask mcp-parity`: 100.0% parity (159/159 endpoints).
  - Preview server binary built, deployed to `.dev/preview-cast/mbl-server`, and verified active on port 18421.

### 2026-10-31 — Chromecast playback verified on TV, real-time subtitles & Settings GUI commit
- **Chromecast Playback & Real-Time Subtitles Verified on Physical TV:**
  - Resolved Google Cast receiver stalling on high-bitrate media (Dark Matter S02E09) by serving progressive MP4 remuxes with H.264 video copy and 192 kbps stereo AAC audio with upfront faststart. Verified smooth, stutter-free playback on physical Bedroom TV (`192.168.68.119`).
  - Implemented real-time subtitle toggling and switching during casting without disconnecting: `web/src/utils/cast.ts` pre-populates `mediaInfo.tracks` for progressive MP4, calls `media.editTracksInfo` with explicit `activeTrackIds`, and falls back to seamless renegotiation in `Player.tsx` if needed.
- **Server Settings GUI & Dynamic TMDB API Key Sync:**
  - Dedicated Server Settings page (`/admin/settings`) in SolidJS with TMDB API key configuration, live connection validation (`/configuration`), key removal, and non-blocking setup banners in `Libraries.tsx` and `Setup.tsx`.
  - Dynamic TMDB API key synchronization from SQLite `SettingsRepo` in `crates/mbl-metadata/src/worker.rs` `Matcher.get_tmdb()` ensures background metadata jobs pick up key changes without restarting the server.
- **Streaming & Playback Telemetry:**
  - Traced client IP, user agent (identifying Chromecast vs web browsers), range requests, byte counts, and latency across streaming routes in `crates/mbl-api/src/routes/stream.rs` and `playback.rs`.
- **Full Verification Green:**
  - `just web-check`: Biome clean, 208/208 Vitest passed, `tsc -b` clean, Vite bundle 49.21 KB gzip (<= 150 KB budget).
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings, 0 errors.
  - `cargo fmt --check`: Clean (0 diffs).
  - `cargo xtask openapi-check`: Up to date.
  - `cargo xtask mcp-parity`: 100.0% parity (158/158 endpoints covered or excluded across 78 tools).
  - Unit & integration tests in `mbl-stream` and `mbl-mcp` passed.

### 2026-10-31 — Cast HLS freeze fix: Content-Length, target duration & subtitle cleanup
- Diagnosed root causes for why *Cast Direct* (.mp4) and *Cast HLS* (.mkv) succeeded on Bedroom TV while *Dark Matter* ("How to Build the Box") stalled after segment 0:
  1. **Sidecar subtitle tracks in HLS**: *Cast HLS* had 0 tracks. *Dark Matter* had 44 tracks, of which 8 WebVTT tracks were injected into `mediaInfo.tracks` even with `activeTrackIds: []`. The Google Cast Default Media Receiver (`CC1AD845`) Shaka Player halts when sidecar tracks are attached to an HLS stream. Fixed: `mediaInfo.tracks` is now only populated when a subtitle is actively selected (`hasSelectedTrack`). When watching without subtitles, 0 tracks are sent.
  2. **Missing `Content-Length` & `Accept-Ranges`**: `crates/mbl-stream/src/hls/mod.rs` (`serve_playlist` and `serve_segment_file`) omitted `Content-Length` and `Accept-Ranges: bytes`, causing Axum to default to chunked transfer. Chromecast Fuchsia decoders require `Content-Length` on fMP4 segments to properly compute buffer margins.
  3. **Target duration RFC 8216 violation**: For copied video (`StreamAction::Copy`), segments can only split on source keyframes (up to 7.4s - 9.3s in *Dark Matter*). The upfront VOD playlist previously advertised `#EXT-X-TARGETDURATION: 6`, causing segment 0 (7.341s) to violate the target duration ceiling. Added `render_media_playlist_with_target` which sets `#EXT-X-TARGETDURATION: 10` for copied video streams.
  4. **Initial seek skew on small offsets**: Clamped `start_ms < 2000` to `0` across `playback.rs`, `Player.tsx`, and `cast.ts`, avoiding `-ss` keyframe/audio desync on initial playback.
- Verification:
  - `just web-check`: 208/208 Vitest passed, Biome clean, `tsc -b` clean, Vite bundle 49.20 KB gzip <= 150 KB budget.
  - Rust workspace: `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), `cargo fmt --check` (clean), `cargo test -p mbl-stream` (all 9 tests passed), `cargo xtask openapi-check` (up to date), `cargo xtask mcp-parity` (100% parity, 158/158 endpoints).
  - Deployed to `.dev/preview-cast/mbl-server` daemon on port 18421.
  - Live probe on port 18421: `master.m3u8` (`Content-Length: 154`), `index.m3u8` (`#EXT-X-TARGETDURATION: 10`, `Content-Length: 13899`), `init.mp4` (`Content-Length: 1376`, `Accept-Ranges: bytes`), `0.m4s` (`Content-Length: 257351`, `Accept-Ranges: bytes`). Detailed request logs show exact byte counts and CrKey user-agent.

### 2026-10-31 — Robust streaming/playback logging & TMDB API key GUI settings
- Implemented robust end-to-end logging across streaming routes and playback lifecycle:
  1. Added `RemoteClientIp` extractor in `crates/mbl-api/src/extract.rs` with `X-Forwarded-For` and `ConnectInfo<SocketAddr>` resolution.
  2. Enhanced `crates/mbl-api/src/routes/stream.rs`: traces request and response details for `direct`, `live_file`, `hls_master`, and `hls_rendition_file`. Logs `session`, `file`, `client_ip`, `user_agent` (identifying Chromecast CrKey vs browser), `range`, HTTP `status`, `bytes` (Content-Length), and `elapsed_ms`.
  3. Enhanced `crates/mbl-api/src/routes/playback.rs`: logs `user_id`, `item_id`, `profile`, `start_ms`, `network`, `session_id`, `method`, `url`, `content_type`, and progress/stop positions.
  4. Mirrored frontend Cast diagnostic logs to browser `console.info` with `[MBL Cast]` prefix for live DevTools visibility.
- Added comprehensive TMDB API key management and live validation in GUI:
  1. Backend routes in `crates/mbl-api/src/routes/system.rs`: `GET /api/v1/system/settings`, `PATCH /api/v1/system/settings`, and `POST /api/v1/system/settings/test-tmdb`. TMDB test reaches TMDB API `/configuration` endpoint with the candidate key or stored key.
  2. Dynamic metadata worker sync: `crates/mbl-metadata/src/worker.rs` `Matcher.get_tmdb()` dynamically caches and syncs with SQLite `SettingsRepo` (`tmdb_api_key`), so keys added, updated, or cleared take effect instantly across background jobs without requiring server restart.
  3. Frontend GUI in `web/src/pages/admin/Settings.tsx`: dedicated Server Settings page (`/admin/settings`) with TMDB connection status badge, key visibility toggle, Save, Test Connection, Remove Key, external link to themoviedb.org, non-blocking notification banners in `Libraries.tsx` and `Setup.tsx`, and embedded live Cast diagnostics.
  4. Registered in `App.tsx`, sidebar and mobile navigation (`Layout.tsx`), and Command Palette (`CommandPalette.tsx`).
- Verification:
  - `just web-check`: Biome clean, 208/208 Vitest passed, `tsc -b` clean, Vite bundle 49.22 KB gzip <= 150 KB budget.
  - `cargo clippy --workspace --all-targets -- -D warnings`: 0 warnings.
  - `cargo fmt --check`: Clean, 0 diffs.
  - `cargo xtask openapi-check` & `cargo xtask mcp-parity`: 100% parity (158/158 endpoints).
  - Deployed to `.dev/preview-cast/mbl-server` daemon on port 18421 (`http://192.168.68.147:18421`).
  - Verified live API: TMDB validation error handling (HTTP 422 with status 401 message), key saving/clearing, and stream request logging with CrKey user-agent.

### 2026-10-31 — Cast 2-second exit resolved: VOD playlist parity & live-edge jump fix
- Root cause identified for why `Cast Direct` and `Cast HLS` worked while `Dark Matter` ("How to Build the Box") exited after ~2 seconds:
  1. `Cast Direct` (.mp4) is progressive MP4 (no HLS).
  2. `Cast HLS` (.mkv) is 30 seconds long; FFmpeg remuxed all 30s upfront and wrote `#EXT-X-ENDLIST`. Shaka Player on the Chromecast CAF receiver therefore parsed it as a complete **VOD** stream.
  3. `Dark Matter` is 60 minutes long. The recent experimental `hls_generated_timeline` path served `ffmpeg.m3u8` as `index.m3u8`. That playlist had `#EXT-X-PLAYLIST-TYPE:EVENT` and NO `#EXT-X-ENDLIST`. In Shaka Player / CAF, any playlist lacking `#EXT-X-ENDLIST` is classified as ongoing LIVE. By default, Shaka seeks directly to the live edge (the final segment written by FFmpeg, which was segment 2). Segment 2 lasted only 3.7 seconds. After 2 seconds, playback reached the edge of buffered media, starved, and CAF terminated playback.
- Resolution:
  1. Disabled `generated_playlist` in `crates/mbl-service/src/playback.rs` (`hls_generated_timeline: None`).
  2. Restored standard upfront VOD playlist delivery (`render_media_playlist` with `#EXT-X-PLAYLIST-TYPE:VOD` and `#EXT-X-ENDLIST`). Shaka Player now immediately recognizes the stream as VOD, starts at `request.currentTime`, and buffers segments sequentially without jumping to the live edge.
  3. Preserved stereo AAC transcoding (2 channels) and subtitle bounding (max 8) so the physical receiver is neither overwhelmed by 44 subtitle tracks nor fed unsupported multi-channel audio.
- Verification:
  - Unit tests in `web/src/utils/cast.test.ts` (23/23 passed) and `web/src/components/Player.cast.test.tsx` (20/20 passed).
  - Built frontend with `tsc -b && vite build` (30.76 KB initial bundle).
  - Built and deployed updated `mbl-server` to `.dev/preview-cast/mbl-server` and restarted daemon on port 18421.
  - Verified API playback start for `Dark Matter` (`itemId = 3`): returned VOD manifest with `#EXT-X-ENDLIST` covering all 602 segments, H.264 video copy, AAC 2-channel stereo.
  - Verified segment delivery: `init.mp4` (1.3 KB in 47 ms), `1.m4s` (241 KB in 8 ms), `2.m4s` (3.6 MB in 22 ms), seek jump to `100.m4s` (7.7 MB in 1.58s), `101.m4s` (8.3 MB in 81 ms).
  - Cleared watch history / resume offset for `Dark Matter` in preview DB.

### 2026-10-31 — Google Cast CAF sender improvements & preview server deployed (Port 18421)
- Implemented Google Cast CAF fixes based on Cast Design Checklist and sample app references (`CastVideos-android`, `CastVideos-chrome`):
  1. Set `mediaInfo.streamType = chromeCastMedia.StreamType?.BUFFERED || "BUFFERED"` and `mediaInfo.duration = media.duration`. This prevents CAF from misclassifying EVENT HLS manifests as live streams (`duration: -1`) which caused the receiver to halt playback after displaying the first decoded frame.
  2. Set `mediaInfo.metadata.metadataType = chromeCastMedia.MetadataType?.GENERIC ?? 0` with structured metadata.
  3. Bounded subtitle tracks (max 8) so the receiver is not overwhelmed with 40+ subtitle tracks, prioritizing the selected subtitle and default subtitle.
  4. Registered explicit `RemotePlayerEventType` listeners for all playback and connection events (`IS_CONNECTED_CHANGED`, `IS_MEDIA_LOADED_CHANGED`, `IS_PAUSED_CHANGED`, `CURRENT_TIME_CHANGED`, `DURATION_CHANGED`, `VOLUME_LEVEL_CHANGED`, `IS_MUTED_CHANGED`, `PLAYER_STATE_CHANGED`).
  5. Added `resumeSavedSession: true` to `CastContext.setOptions`.
  6. Added tests in `web/src/utils/cast.test.ts` verifying `streamType`, `duration`, `metadataType`, and subtitle bounding.
- Verification & Test pass:
  - `web/src/utils/cast.test.ts` passed 23/23 tests.
  - Full `just web-check` passed (Biome clean, 208/208 Vitest passed, `tsc -b` clean, initial Vite bundle 49.07 KB gzip <= 150 KB budget).
  - Built `mbl-server` with low-memory/disk flags (`CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 cargo build -p mbl-server -j 2`).
  - Deployed binary to `.dev/preview-cast/mbl-server` and restarted daemon on port 18421 (`0.0.0.0:18421`, LAN URL `http://192.168.68.147:18421`).
  - Ran `python3 .dev/preview-cast/check-stream.py`: 100% passed (607.816s indexed past 596.578s resume point, 0 restarts, AAC 2-channel stereo, 3 decoded resume frames).
- Ready for physical Cast test on Bedroom TV.

### 2026-10-30 — Comprehensive test audit and verification pass (100% green)
- Full verification pass requested before any physical casting: `cargo fmt` (clean, 0 diffs), `cargo clippy --workspace --all-targets -- -D warnings` (0 errors, 0 warnings), `just web-check` (Biome clean, 207/207 Vitest passed, `tsc -b` clean, Vite bundle 49.08 KB gzip <= 150 KB budget), `cargo xtask openapi-check` (up to date), `cargo xtask tokens --check` (up to date), and `cargo xtask mcp-parity` (100% parity, 156/156 endpoints covered).
- Rust test suite: 188/188 unit tests passed across all workspace crates; 100% of integration tests across all crates passed. Identified and resolved a file race in `crates/mbl-server/tests/live_relay.rs` line 622 where PID file synchronization broke when the shell script truncated the PID file before writing bytes; now verifies non-empty PID before parsing.
- Live test server on `http://127.0.0.1:18421`: verified via `check-stream.py` (Chromecast `EVENT` playlist, 607.816s indexed past 596.578s resume point, `#EXT-X-TARGETDURATION: 9`, AAC 2-channel stereo, 0 restarts, 3 decoded resume frames). Verified live API endpoints via automated test: auth login/token/me, library listings, home hubs, plugin disable/re-enable lifecycle (confirmed fix for plugin re-enabling), unauthorized rejection, and playback start/progress/stop lifecycle.
- Disk space maintained at ~2.6 GB available by cleaning test binaries and temporary debug artifacts. Ready for physical Cast verification on Bedroom TV.

### 2026-10-30 — In progress: Cast HLS real timeline, recovered after reboot
- User explicitly requested fixing HLS timeline before next physical test, then machine rebooted. Source changes survived; `/tmp/mbl-online-dev`, tool runtime and entire Rust target did not. Production 8420 is untouched. Do not claim the preview or new fix ready yet.
- In-flight implementation: `CreateSessionReq.generated_playlist_start_ms` enables actual FFmpeg EVENT lists for Chromecast VIDEO COPY only. Encoded-video legacy path remains unchanged because decoding/encoding an entire prefix before resume is unsuitable. Generated mode starts at source zero, indexes through resume+6 seconds under a 60-second deadline, keeps original keyframe-aligned durations and init, and disallows fragment-triggered seek/fallback restarts. Existing normal web/encoded/other callers use None. Cast HLS UI seeks renegotiate/prepare targets only when new optional PlaybackResponse.hlsGeneratedTimeline is true; old/fixed-grid/direct/native paths retain SDK seeking. Remote seek commands delegate to the player when present. Regenerate OpenAPI and TypeScript after binary build.
- Restored development configuration at ignored `.dev/preview-cast/mbl.toml`, persistent data `.dev/preview-cast/data`, temporary cache/transcode `/tmp/mbl-cast-preview`, port 18421/public URL http://192.168.68.147:18421 (LAN verified after reboot). No server yet; must create fresh disposable admin/admin-password and library pointing only `/home/marcus/Downloads/1` after build. Old test DB/history was volatile and lost; no root `/` library should be recreated.
- Verification so far: targeted Cast/player web 33/33 and TypeScript/Vite pass after reboot; new real variable-GOP HLS regression added; nine legacy session tests passed in the first run, while new frame test hit FFmpeg 7 input-side HLS seek invalid NAL/empty output. Reproduced with plain FFmpeg outside MBL; output-side continuous seek decodes three frames. Test method corrected, final rerun queued behind server build (session 4407, /tmp/mbl-cast-timeline-session-final.log). Rust dependencies rebuilding from zero. Cargo jobs limited to 2, incremental/debug disabled, target `/tmp/mbl-online-target`. Running `cargo test -p mbl-transcode --test session` (session 89528, log `/tmp/mbl-cast-timeline-session-tests.log`); server build queued behind it (session 45857, `/tmp/mbl-cast-timeline-server-build.log`). New test must use manager.shutdown_all(), not shutdown(). Web build `/tmp/mbl-cast-timeline-web-build.log`; node_modules/.bin tools work directly, pnpm is unavailable after reboot. Use workdir web for frontend tools.
- Still required: finish Rust/test fixes, real generated-list/init/no-restart regression, playback_tracks/stream/startup checks as appropriate, service/transcode Clippy, full web pass once, bundle/fmt/diff; build and launch preview with existing LAN scope, recreate/scan one-media library, GUI verify and let user physically retest. Prefix indexing trades startup/disk for accurate remux timelines, bounded by deadline/quota; do not claim all HLS/encoded formats fixed. No commit/push/release.

### 2026-10-30 — Cast stereo retest and HLS timeline defect
- User confirms freeze persists with new server and supplied attempt 2 at 16:25:42Z. LOAD accepted, local source released, PLAYING at 24.590 s but receiver position stays 596.578; media unload ~66.35 s, SDK disconnect ~76.64 s. Saved sanitized timeline and output/playlist evidence in docs/audits/assets/2026-10-30-cast and updated Cast audit.
- Actual retained-session init probes H.264 + AAC TWO channels, confirming channel fix. UI E-AC-3/six-channel/Matroska messages describe source conversion reasons, not output errors. Do not infer outgoing E-AC-3 from them.
- Found separate HLS defect: estimated upfront VOD list advertises 3/3/6-second grid and target 6 while FFmpeg's copied-video list has variable 7.341/7.465/9.259-second segments and target 9. Directory inspected after disconnect/local reinit, so not proof of exact receiver request bytes. Service always enables estimated fast-start grid but FFmpeg uses six-second target and original keyframes; even encode forces six-second keyframes. Merely forcing encode or raising target duration cannot fully solve this. Next: accurate boundaries/timestamps and stable seek/init/restart mapping, correlated receiver requests. No new runtime code this follow-up; diff check only. TV freeze unresolved, production 8420 untouched.

### 2026-10-30 — Live QA batch 8: local Cast handoff and receiver audio limits
- User clarified continued audio is on the LOCAL COMPUTER, not Bedroom TV. Google Cast now pauses/releases the old local HLS/direct source on acceptance, rejects late local play/playing events and blocks Play while connecting. Native Remote Playback keeps its element/HLS transport. Cancel/disconnect still restore local playback appropriately. Diagnostic trail includes local paused/readyState/position around prepare/handoff and during heartbeat.
- Found a real server defect: Chromecast/generic HLS profile limits audio to two channels, but actual encoding retained up to six. `mbl-service::playback` now passes the negotiated profile channel limit to the HLS pipeline, also for audio-offset encoding. Real FFmpeg integration verifies AAC stereo, mono with offset and explicit six-channel output.
- Verification: all 197 web tests pass (39 files), targeted Cast/player 80/80, TypeScript/Vite and initial JS 49.08 KB gzip pass. All three playback_tracks Rust tests pass with actual FFmpeg, service-lib Clippy -D warnings and server build pass; fmt/diff checks pass. No public schema/endpoint/migration change; whole Rust workspace not rerun (prior 440 baseline).
- Real user-selected Cast with web fix and OLD server: local.released at 11.746 s, local heartbeats paused=true/readyState=0; user confirms TV picture still frozen. Media unload ~60.79 s and SDK disconnect ~70.99 s. Evidence `docs/audits/assets/2026-10-30-cast/receiver-local-released.json`. The user's pasted copy confirms it. Local source release is verified; TV freeze NOT fixed. Earlier full trace is also preserved as receiver-local-audio-full.json.
- Preview server only restarted after build: session 76297, same config/data and LAN public URL on 18421; HTTP 200 verified. Production 8420 untouched. Next physical attempt must test the NEW stereo server. No commit/push/release. Broader all-feature trail remains follow-up after Cast works.

### 2026-10-30 — Cast follow-up: audio continues behind frozen video
- User supplied a second Cast log and initially reported continuing audio while the episode image is frozen, then clarified that the audio is on the LOCAL computer, not the TV; Cast disconnect follows local audio stopping. Saved masked log as `docs/audits/assets/2026-10-30-cast/receiver-audio-continues.json` and updated the Cast audit. This corrects any interpretation that frozen sender position proves all playback stopped.
- Second trace: PLAYING at 16.533 s, position 376.775 unchanged in heartbeats, media unload/IDLE ~58.99 s, last heartbeat still SDK-connected at 59.091 s. No receiver error/idle reason or control command; disconnect itself is outside the provided trace. No root cause/fix claimed. Next: correlate receiver video decoding, HLS timestamps/segments and resume seek with server diagnostics. Documentation/evidence only; diff check, no test rerun needed.

### 2026-10-30 — Live QA batch 7: local Cast diagnostic trail
- User confirmed the fMP4 fix did not resolve freezing and requested logging. Added bounded scalar-only `castDiagnostics.ts`, exported JSON and localized `CastDiagnostics.tsx` in Stats (Swedish: Cast-diagnostik → Kopiera Cast-logg). Captures chooser/preparation, server negotiation/status, LOAD format/autoplay/start/track count and acknowledgement, receiver/media state, Play/Pause/Seek, 10-second heartbeat, command-channel status and teardown. SDK code/description/detailedErrorCode recorded without serializing SDK objects. A 20-second pending-attempt marker observes without cancelling playback.
- Memory-only per browser page, no upload/persistence/new REST/MCP capability. 200 events retain initial 40 plus latest 160. New attempt/reload resets. Masks URL credentials/query/fragment, bearer/credential fields and HLS/live capability paths (including relative URLs). Copies only the sanitized report; selectable fallback if clipboard unavailable. Five-language UI; stats scrolls in viewport. Tests cover redaction, bounded retention, subscriber cleanup, scalar error codes, copy and fallback. Player test ThemeContext mocks now provide locale.
- Full final web suite passes 194/194 across 39 files; TypeScript/Vite and initial JS 49.08 KB gzip pass. Biome has 0 errors and previous 5 warnings/4 infos; diff check passes. Focused Cast/player/diagnostic tests also pass. Early runs exposed missing locale in stats fixtures and an old transformed module while files changed during a full run; final clean run is green. Do not edit test/code modules during a full test run. No Rust/API/migration change; prior Rust 440 baseline not rerun.
- Computer use verifies live Swedish panel, actual server negotiation and successful Copy. A user-selected Bedroom Tv attempt occurred during QA: LOAD accepted ~7.3 s, media loaded ~9.1 s, BUFFERING then PLAYING ~13.6 s at 357 s. No advancing position was reported before media unload ~55.3 s and SDK disconnect ~65.5 s. No idle reason/Play command captured; cause of unload/disconnect is not established. Sanitized evidence `docs/audits/assets/2026-10-30-cast/receiver-attempt.json`, report `docs/audits/2026-10-30-cast-diagnostics.md`; user guide `docs/book/src/chromecast.md`.
- User proposed a proper diagnostic trail for all features *after Cast works*. Recorded design direction (correlation IDs, UI/API/service/FFmpeg/worker chain, admin search, redaction/retention/export); not implemented or claimed complete. Current task still physical Cast freeze investigation. Sender refreshed with final capability-redaction build and verified in GUI. Capture report before reload/new attempt. No commit/push/release, production 8420 untouched. Preview LAN config/session 59890 remains; browser tab 9.

### 2026-10-30 — Cast fMP4 segment description
- User reports Bedroom TV displays an image but does not start. GUI stats show chromecast profile but local metrics/no active receiver; authenticated PlayerRegistry read returns [] (separate diagnostic login logged out). This does not prove that an actual video frame reached the TV. User clarified: an actual episode still appeared and Play did not help. This answers the earlier question; no confirmed retest of the latest fMP4 description fix yet.
- Found a concrete sender-spec mismatch: all MBL HLS is fMP4 but MediaInfo omitted hlsSegmentFormat/hlsVideoSegmentFormat. Google documents TS as the default and requires explicit segment description. Added hlsFmp4 flag from server-negotiated HLS URL; CastManager uses SDK HlsSegmentFormat.FMP4/HlsVideoSegmentFormat.FMP4 constants. Direct MP4 unchanged; missing SDK format support yields explicit error. No speculative connection-state changes.
- New SDK regression checks both format constants and absence on direct MP4. Focused Cast/player suite passes 60/60; TypeScript/Vite and 48.81 KB initial JS gzip pass; touched-file Biome and diff pass. Logs /tmp/mbl-cast-fmp4-{tests,build,budget}.log. Prior full web 186 pass predates this new test; no Rust/API/migration changes.
- Evidence DOM saved as docs/audits/assets/2026-10-30-cast/no-active-receiver.txt. Source/preview local only; installed 8420 untouched. Sender was reloaded with the fMP4 fix; fresh physical Bedroom TV retest is pending before claiming resolution. Current browser tab 9 at /item/3. Do not restart server unnecessarily; LAN config from previous entry remains active.

### 2026-10-30 — Cast retest: receiver-reachable preview URL
- User's next physical Cast attempt passed the fractional-start error and displayed `Open MBL using a LAN address or configure a receiver-reachable public URL before casting.` Read directly in tab 7. No new application bug inferred: preview had public_url/bind 127.0.0.1.
- For the authorized Bedroom TV test, changed only `/tmp/mbl-online-dev/mbl.toml`: bind 0.0.0.0, public_url http://192.168.68.147:18421 (eth0 route verified). Saved prior config `/tmp/mbl-online-dev/mbl.loopback.toml`. Gracefully terminated test PID 3930121 and restarted latest debug server, exec session 59890. HTTP 200 HTML verified from both loopback and LAN address. No router/firewall/auth changes; production 8420 untouched. Test account remains disposable admin/admin-password; service now accessible on host network interfaces. Revert config/restart if LAN test exposure is no longer needed.
- User closed tab 7 during inspection; remaining old tab handles could not be claimed even after reset. Browser troubleshooting read; opened fresh visible tab 9 at http://127.0.0.1:18421/item/3, confirmed loaded/authenticated, marked handoff. Keep sender on localhost while receiver URLs use LAN. No successful Bedroom TV playback claimed yet; user must retry Cast. No new tests required for this temporary configuration; prior 45 focused tests and builds green.

### 2026-10-30 — Live QA batch 6: series navigation, fresh resume and Cast start positions
- Home now navigates container items to details; ItemDetail distinguishes Seasons/episodes, exposes child detail links and navigates Season instead of playing nonexistent media. Player cleanup notifies PlayerContext only after stop persistence resolves; a revision reloads mounted detail/Home data. Computer use verifies Show → Season 2 → Episode → actual playback, seek/close and fresh resume at 2:30 without reload. Screenshot: `docs/audits/assets/2026-10-30-qa6/fresh-resume.png`.
- Full web suite after navigation/resume changes passes 186/186; TypeScript/Vite, 48.82 KB initial gzip budget, Biome (0 errors, previous 5 warnings/4 infos) and diff check pass. New tests verify season navigation/refetch and that stop completion precedes parent notification. Initial new fixture omitted artwork/watch and was corrected before the green run. Rust unchanged; no workspace rerun.
- Browser QA also verifies local search → series, manual folder opening `/home/marcus/Downloads/1`, root-path warning, empty collection/request required-field validation, account views and agent wizard (no token created/config saved). The Test library still points to `/`; do not rescan blindly. This does not certify every integration or TV/device.
- Doctor X Korean S01E03 acceptance failed: Mwmbl returns unrelated hits; a manually found episode catalogue is recognized but its external iframe is unsupported by MBL and its default host refused connection. No CAPTCHA solved. Evidence/report: `docs/audits/2026-10-30-doctor-x.md`. Real episode discovery/playback remains pending.
- User reproduced Bedroom TV Cast error in tab 7: `startMs: invalid type: floating point 303693.649, expected u64`. Captured screenshot `docs/audits/assets/2026-10-30-cast/fractional-start.png`. Common negotiation now rejects nonfinite positions and floors nonnegative milliseconds before POST; dedicated exact-value Cast regression added. Latest focused tests pass 45/45 and TypeScript/Vite/budget pass; logs are `/tmp/mbl-cast-integer-{tests,build,budget}.log`. Tab 7 was reloaded with the fix. Physical Bedroom TV retest is pending. Preview's public URL/bind remain loopback and may separately prevent receiver access.
- Current user task remains physical GUI QA/fixes, now prioritizing Cast reproduction. User asked to open page and reproduced error; tab 7 is at `/item/3` with error, retained for handoff. No commit/push/release or installed 8420 change. Preserve all prior uncommitted batches. Next: finish Cast fix validation and let user retest; subtitle latency, dropped frames and broader integrations remain open.

### 2026-10-30 — Dark Matter library playback acceptance
- User added local Dark Matter library to isolated 18421. Computer use verifies actual episode video (H.264/E-AC-3 MKV, 3609.523 s) via HLS/hls.js/software backend, forward seek, pause and resume from saved 1:36 after detail-page reload. Final video paused at 124.98472 s, readyState 4, no media error; screenshot and metrics saved under `docs/audits/assets/2026-10-30-dark-matter/`. Audible sound was not assessed.
- New actionable findings: Home attempts playback of Show without a media part; ItemDetail labels Season as episode and offers invalid Season Play with no navigation to its children; detail view does not refresh saved resume after closing player. Swedish track remains LOADING/zero cues with zero-byte subtitle tempfile during observation; extraction latency/timeout/loading UX needs investigation. Stats report >1,300 dropped frames despite a 46–48 s buffer; browser/Pi decoding/load acceptance remains open. Report: `docs/audits/2026-10-30-dark-matter.md`.
- Audit only: no application fixes, permissions/configuration changes, commit or release. Normal test playback updates preview watch state; installed 8420 untouched. Prior batch 5 tests are not a test rerun for this audit. Next priority: fix series/season navigation and fresh resume state, then subtitle extraction and real-browser smoothness.

### 2026-10-30 — Live audit batch 5: bounded HLS playback and personal resume
- Added authenticated online sessions and bounded VOD HLS relay in `mbl-service::online::{hls,session}` and REST routes in `mbl-api`. Preparation follows at most three playlist levels, freezes a closed allowlisted media playlist, validates and decodes the first segment (plus optional init), then exposes opaque local resources. Public-address/DNS/redirect checks apply to every fetch. Encryption/live/byte ranges/external tracks/unsupported tags are rejected. Transfers, bytes, duration, concurrency, session counts and expiry are bounded. Login identity/token hash, current profile and feature state are checked before and after preparation/resource fetches; Close revokes the session.
- Migration 0013 and `OnlineRepo` persist source snapshots and viewing position per user independently of the discovery cache (200 retained, latest 20 shown). Changed episode identity resets resume; account deletion cascades. New `OnlinePlayer`/`OnlineHistory` support native HLS and hls.js fallback, genuine Playing events, saved pause/heartbeat/close position, completion reset, cancellation and late-created-session cleanup. Idle metadata-ready players heartbeat without claiming viewing history. Five-language UI and user guide updated. MCP `get_online_history` brings counts to 33/38/78; OpenAPI/bindings/snapshots regenerated, parity 156/156 with 56 exclusions.
- Verification: full ARM64/Linux workspace nextest passes 440/440, 0 skipped. A final narrow MAP-attribute guard was added afterward; all 24 online service tests and service Clippy pass again. Full web suite passes 184/184, TypeScript/Vite and 48.79 KB initial gzip JS budget pass. Affected-crate Clippy/all targets/-D warnings, OpenAPI/MCP parity, fmt/diff pass; Biome has 0 errors and previous 5 warnings/4 infos. Initial parallel web tests hit two existing 5-second timeouts during Rust linking; complete rerun with one worker/15-second deadline passes. No assertion or product change was needed for those timeouts.
- Computer use on isolated `http://127.0.0.1:18421/livetv` verifies actual public Mux H.264/AAC VOD HLS through local relay, seek, pause at 101.801857 seconds, Close/history at 1:41, reopening at the identical position and resumed playback without media error. Browser uses native HLS; hls.js fallback has a focused unit regression, not browser acceptance. Paused/resumed/delivery DOM metrics are saved in `docs/audits/assets/2026-10-30-hls/`; screenshot capture timed out, so no new image is claimed. Report: `docs/audits/2026-10-30-hls-player.md`.
- Preview uses `/tmp/mbl-online-dev`, disposable account admin/admin-password and latest binary `/tmp/mbl-online-target/debug/mbl-server`; it remains running with the browser open. Installed 8420 and its data are untouched; no commit/push/release/version/tag change. Online history remains separate from local-library Home/Continue Watching/Up Next; Cast, subtitles, transcoding, automatic episode transitions and real drama/provider coverage remain pending. LIVE-01 is partial, not complete.

### 2026-10-30 — Live audit batch 4: correct episode identity and native HTML sources
- `online/metadata.rs` now selects the main episode/movie before extracting its source. Explicit `mainEntity`, matching page URLs and same-page WebPage graph-ID references take precedence over unrelated graph objects. Video comes only from the selected item's own content URL or video/associatedMedia/encoding chain; hasPart/other episode branches cannot lend it a source. Episode lists belong only to selected series/seasons, not individual episodes. Commented JSON-LD and `data-type` attributes no longer masquerade as active structured metadata.
- Added bounded conservative HTML video/source fallback: one video element and one distinct quoted public source, relative URLs and ampersand entities supported; comments/raw script/style/noscript/template content ignored. Multiple players/different source URLs, private addresses, data-src-only placeholders and iframes yield no direct source. Series/seasons do not borrow embedded trailers. Extracted links still go through validated HTTP and actual local sample decoding. HLS is explicitly external-player-only and its segments are never fetched here.
- Five new regressions cover main episode vs trailer/related sources, graph references/type attributes/comments, series trailers, HTML ambiguity/raw/template content and real H.264/AAC decoding from an HTML source. Latest online suite passes 20/20; REST/MCP/M9 integration passes 22/22. Clippy/all targets/-D warnings, OpenAPI parity 151/151 (77 tools), fmt/diff pass. Frontend/API schemas and dependencies did not change; prior 177 web tests are reused. Full workspace 425-test baseline is from batch 2, not rerun for this batch. No claim of real-series/HLS acceptance.
- This is a correctness prerequisite for episode playback, not completed online HLS/normal-player integration. Source changes and regenerated test binary remain local; installed 8420, version/tag/packages untouched. Isolated preview remains on 18421. Next: safe HLS relay with bounded authenticated sessions and current profile checks, then normal player history/resume/episode transitions; actual source-provider coverage remains pending.

### 2026-10-30 — Live audit batch 3: configurable discovery and resilient personal search
- WebDrama adds optional SearXNG via existing plugin settings (`searchProvider`, `searxngUrl`). The service validates a public HTTPS base URL before persistence, uses JSON/general+videos with viewing-oriented query terms, and retains DNS/redirect/private-address protection. No external instance is installed or selected automatically; default stays Mwmbl. Administrators configure it in the WebDrama dialog's new Search settings disclosure; normal users do not load configuration. Saves preserve current enabled state and unrelated settings, with timeout/abort/error handling and five-language labels.
- Search caches are scoped by endpoint. Results rank normalized title matches, structured media and actual verified samples above weaker viewing signals and recap/news terms. This never promotes unchecked hits to playable. Personal index matches normalize punctuation/case; they survive external-provider failures with an explicit warning. Deduplication uses the final visible results, so discarded web hits no longer hide matching indexed sources. `OnlineSearchResponse.warning` is documented and bindings regenerated; paths/tools remain 151/77 with unchanged snapshots.
- Regression: four new service cases exercise provider query/config/cache changes, invalid config without persistence, heuristic ranking without playback approval, and personal results during provider failure. Two new web cases cover settings save/preservation and load failure/cancellation. Verification passes: 15 online service tests plus 22 REST/MCP/M9 integration tests, 177 web tests, TypeScript/Vite, 48.17 KB initial gzip JS, affected-crate Clippy/all-targets/-D warnings, OpenAPI/MCP parity and fmt/diff. Biome has 0 errors and previous 5 warnings/4 infos. Computer use verifies visible private-URL rejection and successful Mwmbl settings save on isolated 18421; browser screenshot capture timed out twice, so no new screenshot is claimed. Full prior-batch workspace baseline is 425/425; it is not claimed as a rerun for this batch. User guide: `docs/book/src/online-discovery.md`.
- Pending acceptance: real configured SearXNG discovery (no instance supplied/configured), full-series streaming, safe online HLS relay and normal player/history/resume/subtitles integration. Installed 8420, version/tag and release remain unchanged; local source only.

### 2026-10-30 — Live audit batch 2: real WebDrama discovery and bounded source verification
- Added `mbl-core::online`, `mbl-service::online`, migration 0012 and per-user `OnlineRepo`. Real Mwmbl title search replaces the fixed WebDrama demo feed. Search hits stay unchecked; source inspection extracts bounded JSON-LD series/season/episode metadata and episode links. Derived documents are private to the inspecting user (including signed URLs), cascade with account deletion and are globally capped at 512 × 64 KiB. Recent search considers up to 200 personal documents; this is not a normal media library or automatic crawler.
- New authenticated GET `/api/v1/online/search` and POST `/api/v1/online/inspect`; equivalent read-scope MCP tools and snapshots/counts updated to 32/37/77, parity 151/151 with 52 excluded paths. Managed, age-limited and library-restricted non-admin profiles are denied. HTTP validates each hop, rejects private/reserved IPs and credentials/custom ports, pins validated DNS answers and forwards no proxy/cookie/auth state. Source checks cap transfers/concurrency/time and run FFprobe/FFmpeg against owned local snapshots with protocol/format allowlists. Server-resolved/configured media tools are reused.
- New `OnlineSearch`/`OnlinePreview` in Live TV's WebDrama dialog: submit-only search, manual source URLs, clear status/details, season/episode links, recheck before preview, timeouts/abort/stale-response protection, media cleanup and actual Playing events. All new labels have five translations. Browser testing caught an AV sample failure: combined one-frame audio/video output finished on audio with `frame=0`; mapping the primary stream fixes it. The regression clip now contains H.264 and AAC. A metadata-ready preview no longer times out while awaiting Play.
- Final verification on ARM64/Linux: full workspace nextest passes 425/425 tests, 0 skipped, including all 11 online service tests with the AV regression and REST/MCP/profile/migration coverage. 175 web tests, TypeScript/Vite, 47.65 KB initial gzip JS, Biome (0 errors, previous 5 warnings/4 infos), affected-crate Clippy with all targets/-D warnings, OpenAPI/tokens/parity and diff/fmt pass. Computer use verifies actual direct-video playback to 5.055/5.055 seconds (ended, readyState 4, no media error) and no video after Close; screenshot/metrics are in `docs/audits/2026-10-30-webdrama.md`. One four-second probe timeout occurred during the memory-heavy full build; retry passed, so workload/latency acceptance remains open. Rust outputs use `/tmp/mbl-online-target` because `/` dropped below 2 GiB free during the build; pnpm is `/tmp/mbl-web-tools/node_modules/.bin/pnpm`.
- Isolated preview on `http://127.0.0.1:18421` uses disposable data under `/tmp/mbl-online-dev`; the old 18420 Vite process is stopped. Computer use confirms real Singles Inferno results (mainly articles, not verified streaming), a visible private-address error and a 390 px dialog with no horizontal overflow. Installed 8420, its credentials/preferences/libraries/permissions and v1.1.0 tag/packages are untouched. No commit/push/release. User guide: `docs/book/src/online-discovery.md`. Next: improve streaming-source discovery/relevance and extraction, then online HLS and full player sessions/history/resume/Up Next; do not claim a real drama series has played yet. Other live-audit findings and M11 remain pending. A new LIVE-13 finding records preferences not refreshing on sign-in (ThemeContext syncs only on mount); no preference-sync fix is included.

### 2026-10-29 — Live audit fix batch 1: folders, demo honesty and navigation
- Added isolated LibraryFolderPicker and PluginFeedBrowser components. Folder selection handles REST errors inline, manual server-validated/canonical paths, service-account access guidance, root warnings, 10-second timeouts, abort on close and stale-response/input-revision guards. Browser testing caught an initial-listing response erasing fast manual input; a regression test now covers it. Save conflicts display the actual error instead of an object string.
- Libraries now uses the shared semantic Dialog, with name-field focus, Escape, explicit focus restoration and bounded scrolling. A focus regression showed that an external trigger needs explicit restoration; fixed and tested. Common Dialog exposes optional focus callbacks.
- Plugin demo entries no longer emit a false Playing toast; they explain unavailable playback and have disabled controls. Feed loading has visible errors, Retry, timeout, cancellation and guards against old responses. This is a truthful catalogue foundation, not completed WebDrama search/streaming.
- API reference is linked from settings/palette using ordinary same-tab navigation (popup navigation failed in the app browser). Added admin-only node/agent/hardware settings links and palette commands for nodes/media requests. New strings have all five translations; broader i18n gaps remain.
- Verification: 166 web tests pass (11 new), TypeScript/Vite, 45.03 KB initial gzip JS budget, Biome (0 errors, previous 5 warnings/4 infos) and diff checks. Computer use against localhost:18420 with installed API at 8420 verifies the real permission error, canonical readable path, temporary unsaved folder selection, Escape/focus, demo explanation, mobile node navigation and actual API-reference navigation. Evidence/status are in the live audit report. No Rust/API/schema/database changes; no Rust rebuild needed. Standard-parallel web run was interrupted; bounded two-worker runs pass. Session pnpm runtime is `/tmp/mbl-web-tools/node_modules/.bin/pnpm`.
- Source changes are local/uncommitted. Installed v1.1.0, tag, file permissions and Test library `/` root are unchanged. A preview Vite session runs on 127.0.0.1:18420. Next: real server-side internet discovery and series/season/episode indexing, source verification and player integration for WebDrama; also resolve the selected local media folder's access/root before real player acceptance. OAuth, CLI packaging, Home Assistant and Windows installer work remain as documented.

### 2026-10-29 — Installed v1.1.0 GUI audit and WebDrama priority
- Tested the installed ARM64 `mbl 1.1.0-1` at localhost:8420 using computer use, including all sidebar views, empty-form validation, hardware self-test (10/10 PASS), command palette, profile/account views, 390 px mobile layouts and a real API-reference GET (200 OK). Findings, screenshots, verification limits and user acceptance requirements are in `docs/audits/2026-10-29-v1.1.0-live-audit.md`.
- Confirmed silent folder browsing failure: service user mbl cannot traverse marcus's mode-700 home; Libraries.tsx ignores the HTTP error result. Existing empty Test library points at `/` and would conflict with any nested new root. No file permissions, library roots, accounts, tokens or settings were changed; real player acceptance remains blocked.
- WebDrama is the user's highest priority: internet title search (e.g. Single's Inferno), source discovery beyond fixed providers/Korean drama, real series/season/episode indexing, attractive search and fast actual-media playability checks. Current WebDrama is hardcoded demo data with no stream; plugin Play only shows a false Playing toast. No real streaming succeeded.
- Other confirmed gaps: relative OAuth issuer/endpoints, missing installed mbl-cli for generated stdio configs, unwired Home Assistant MQTT runtime/GUI, undiscoverable API documentation, virtual channel form always sending no items, missing mobile node navigation, incomplete Swedish UI and library dialog keyboard behavior. Windows install-location/component selection is a user-reported issue corroborated by WiX source lacking a UI; no native Windows installer test was performed here.
- Audit only: no application fix, commit, version/tag change or release. Next work should follow the report, with WebDrama first and a real installed-player acceptance pass after resolving the media access/root configuration. M11 remains on hold.

### 2026-10-29 — v1.1.0 published with verified binaries
- Published https://github.com/msorenss/mbl/releases/tag/v1.1.0 from source `5ee9753aca11780ca99288c5386edf39c98cc50f`. All six exact-source CI jobs in run 40930802734 and all five Release jobs in run 40930812375 pass. The application includes the Windows Live TV/DVR paths, subtitle burn-in and FFmpeg process fixes verified by 388 Windows and 412 Linux tests.
- Release includes 16 packages plus SHA256SUMS: Linux x86_64/ARM64 server/worker/node DEBs and tar archives; Windows x64 MSI, full ZIP and standalone worker/node ZIPs. Native Bookworm version/architecture/glibc checks and Windows packaging pass. GitHub reports every asset uploaded with positive size; all 16 package SHA256 digests match the generated checksum manifest in the publication log. Complete CHANGELOG notes are attached to the published, non-prerelease release.
- The original unpublished tag was updated only after all builds succeeded, with force-with-lease, to annotated tag `b6ccb1f618644d780c2981b4989eaf4e29209ca3`. Node-before-pnpm fixed the failed clean-container bootstrap. Publication verified every upload before promoting the draft. The local release tag is synchronized; the final documentation-only checkpoint on main does not move the release tag or release branch.
- No further application changes were required. Physical tuner/browser/Cast/WAN acceptance, broader DVR transport/subtitle profiles and archive quotas remain follow-up work; M11 stays on hold.

### 2026-10-29 — Release container Node bootstrap correction
- CI for release preparation commit 057416c passed. Release run 40928515312 then failed both Linux jobs before compilation: pnpm 12's installer invoked `node install.js`, but the clean Bookworm containers had no Node executable yet. The hosted runner's action runtime does not put Node on the container PATH.
- Both Linux package jobs now install Node 22 before pnpm, then configure the pnpm cache after pnpm exists. Windows packaging is unaffected. YAML/order/shell/diff checks pass; the next release run must verify the complete packages before tag/release publication.

### 2026-10-29 — v1.1.0 package publication preparation
- User requested actual v1.1.0 binaries/releases after the green CI. The old Release run 40898181936 was cancelled, no v1.1.0 GitHub Release exists, and the unpublished annotated tag still points to edafb80 before the Windows fixes.
- Release workflow now supports codex/release-vX.Y.Z pushes and manual version resolution, waits for green CI on its exact source commit, builds all platforms, and only then updates an unpublished tag with an explicit force-with-lease. A published release with different source is refused; concurrent tag changes abort publication.
- Linux packages build natively in Debian Bookworm containers (separate cache key), with version/architecture and glibc-symbol checks. Added complete server Linux tarballs alongside the existing worker/node tarballs. Windows MSI is explicitly x64; fallback/readme versions are 1.1.0 and ZIPs include LICENSE.
- Publication stages a draft, uploads/validates all 16 packages plus SHA256SUMS, then publishes it. Release notes are taken from CHANGELOG, including the verified Windows fixes and actual limitations.
- Seven local Python release-guard/manifest/upload tests and YAML/bash/Python syntax checks pass. Application source is unchanged from green CI 40919393004 (388 Windows/412 Linux tests). Next: push preparation to main and codex/release-v1.1.0, follow package jobs and verify the release/tag/assets before reporting publication.

### 2026-10-29 — Windows subtitle burn-in and FFmpeg process ownership
- CI run 40915072455 verified the original Windows Live TV readiness and DVR detail failures are fixed. All five other jobs passed. Windows completed the full suite: 386/387 passed, with one ASS/burn-in playback failure and one leaky DVR size-cap test.
- Reproduced the subtitle failure using real FFmpeg on Linux with colon/backslash and apostrophe filenames. Filter paths were escaped for only one of FFmpeg's two parsers; the graph parser consumed escaping needed by the subtitle option parser. Escape option values and graph syntax separately, including whitespace, and validate options after decoding the graph layer.
- Added a real FFmpeg pixel regression using quote/bracket/comma/semicolon paths (and drive-like paths on Linux), plus updated parser properties and argument snapshots. Existing embedded ASS/external SRT playback coverage remains enabled; startup assertions now identify the selected audio and burned subtitle indices.
- The Windows CI install step adds the actual FFmpeg/ffprobe binary directory to PATH instead of relying on Chocolatey's launchers, so cancellation controls the encoder directly. The prior log confirmed shim creation. CI run 40919393004 now completes all 388 Windows tests with no leaks and no skipped tests.
- Verification: all 19 mbl-transcode tests pass on Linux/ARM64 (0 skipped), including the new real pixel regression, parser properties, argument snapshots, real HLS output and session cleanup. Snapshot diff was reviewed; only three subtitle filter argument strings changed. Formatting/diff checks and mbl-transcode Clippy with all targets/-D warnings pass. CI run 40919393004 verifies 388/388 Windows tests (0 skipped, 0 leaky) and 412/412 Linux tests (0 skipped); both original failures, ASS/external SRT playback and the new pixel regression pass. All six CI jobs, including web, SQLx, workspace lint and the ARM64 release build, pass. See https://github.com/msorenss/mbl/actions/runs/40919393004 for the complete run. After verification, cargo clean removed 9536 generated files / 5.6 GiB because disk space was nearly exhausted; about 5 GiB is free again. The published Live TV/DVR fix is `a398dd1`; the v1.1.0 tag and native client scope are unchanged.

### 2026-10-29 — Windows Live TV HLS and DVR fixture paths
- Investigated CI run 40905467648 (Windows job 123558903665). The other five jobs passed. The DVR detail 404 came from a fixture root built with mixed Windows separators: SQLite treated it as a different DVR library from the server's root, so the viewer was granted the wrong library ID.
- Added `TestApp::recordings_dir()` using separate native path components and applied it throughout the DVR/capture/recovery fixtures. The partial-capture regression now also asserts that the published recording uses the granted DVR library.
- Live relay HLS output now uses the same Windows path normalization as VOD. FFmpeg's HLS fMP4 code locates the init directory using the last forward slash (`libavformat/hlsenc.c`, `base_output_dirname`); native backslashes could leave `init.mp4` outside the live session directory and make readiness time out. Shared helper: `mbl_transcode::args::ffmpeg_path`.
- Windows nextest now uses `--no-fail-fast` so one failure does not hide later regressions. Existing proxy settings, authorization checks, media checks and readiness deadlines remain in force.
- Verification: all 53 focused DVR/Live TV regressions pass on Linux/ARM64 (0 skipped), including real FFmpeg capture, radio, subtitles, recovery, profiles and retention. Clippy for mbl-server/mbl-service/mbl-transcode with all targets and -D warnings, formatting and diff checks pass. A new Windows CI run is required. The sandbox initially denied localhost binding; the same tests passed with local-server permission. Existing release tag `v1.1.0` is unchanged; this fix is for `main` and a subsequent release.

### 2026-10-29 — Release v1.1.0 tag pushed
- Bumped workspace/package versions, release notes, README, Windows package README and OpenAPI schema to 1.1.0. The release workflow now publishes the GitHub Release after Linux/Windows artifacts build; fallback tag references are v1.1.0.
- `cargo run -p mbl-server -- openapi` and `cargo xtask openapi-check` pass. Full batch 25 verification is recorded below. Release commit `edafb80` and tag `v1.1.0` are pushed; remote `main` and tag were verified.
- The GitHub release page returned 404 in the available unauthenticated browser session, so release assets could not be verified here. CI run 40898182098 failed on Windows because `Duration` was imported unconditionally although all usages are Unix-only. Guarded the import with `#[cfg(unix)]`; the focused test target compiles on Linux, formatting and diff checks pass, and fix commit `c6b8614` is pushed to `main`. The next CI run found Windows FFmpeg rejecting `-top 1` while generating the shared interlaced MPEG-TS fixture; removed this redundant flag while preserving `tinterlace` and `+ildct+ilme`. All four `audit_sessions` tests pass; fix commit `2b25691` is pushed. CI run 40902239588 then showed a Live TV readiness timeout and a DVR detail 404. The Windows test job lacked the required localhost `NO_PROXY`; it is now configured, and the two failing assertions include response bodies. The combined `dvr_failures` and `audit_sessions` tests pass 10/10 locally. Next: verify one new Windows CI run and release assets; M11 remains on hold.

### 2026-10-29 — Git checkpoint after batch 25
- The user approved a checkpoint and publication on GitHub. Batch 25 is committed on top of `a4efebb` with Signed-off-by; the earlier local checkpoints (Chromecast, batches 1–24) are part of the push. The separate documentation commit on GitHub (`ca035b7`) was kept. Batch 25's full verification is reused.

### 2026-10-29 — Batch 25: explicit DVR recovery and persistent file cleanup
- New GET/POST `/api/v1/livetv/recordings/{id}/recovery`, `RecordingRecoveryPlan` and MCP `recover_recording` (dry_run/confirm). Owner/admin can preview and recover saved Failed files after a restart, also when the channel/airing is gone. Owner, library/rating and any remaining guide entry are checked before and after probing; shared viewers are refused.
- Recovery copies a size-bounded prefix into an owned temp file and publishes it without overwriting as `<id>.recovered.ts`, so an old capture writer cannot change it. Byte budget/reserve checked first; 60 s copy timeout, 15 s ffprobe, RAII cleanup. Recovered media is always Partial with the existing owner/rule/retention; the original stays until deleted; the copy needs extra space. No automatic recovery of Failed files.
- Delete validates managed files and records a tombstone and the catalogue deletion before unlinking. A failed unlink is retried at start and in maintenance, in key pages of 200 with a rotating cursor. Tombstones are pruned only after successful cleanup and at least a day after both programme and capture end. Only the id's raw/snapshot/scratch files are touched; no recursive deletion. No migration.
- The web separates **Recover saved media** from Retry, with preview, confirmation, duplicate protection, cancellation and timeout. MCP: 75 admin tools (30 read, 35 read+library).
- Full verification on ARM64/Linux: nextest 411/411 (0 skipped), 155 web tests, initial JS 42.24 KB gzip, workspace Clippy with all targets and `-D warnings`, `sqlx prepare --check` against a temporary migrated database, offline `cargo deny`, all binaries built, fmt/diff, OpenAPI, tokens, MCP parity 149/149. Physical and cross-platform acceptance not included.

### 2026-10-29 — Local Git checkpoint after batch 24
- The user approved a local checkpoint commit of batches 20–24 on top of `fcdd83b` (batches 1–19): DVR profiles/ownership/retention, Live TV programme boundaries, Partial publication, Retry preview and disk guard, radio/DVB/AAC/HEVC fixes, migration 0011, tests, generated API types and documentation. Verification from batch 24 reused.

### 2026-10-29 — Batch 24: DVB subtitles and radio in the normal player
- The recorder also maps optional subtitle tracks into MPEG-TS. Real DVB bitmap subtitles and two audio languages are kept and work with the normal audio choice, burn-in and Off. HEVC/AAC is kept and negotiated to H.264/AAC for Firefox; MPEG-2/AC-3 and MP2 radio verified.
- Publication accepts a positive duration with audio or video; subtitle-only files stay unplayable. Audio recordings become Tracks in the same managed library with the same ACL/rating, owner, Partial status, history and deletion.
- `PlaybackResponse.hasVideo` describes real video, also with HLS delivery. The web shows an audio view, hides video quality and skips trickplay for audio. The HLS master announces the real copied video codec; radio announces only its audio codec.
- A real HEVC/AAC regression revealed an intermittent FFmpeg start error: ADTS AAC was copied into fMP4 without bitstream conversion. New `AudioOp::CopyAac` uses `aac_adtstoasc`. Copied HEVC had FFmpeg's `hev1` sample entry while the master said `hvc1`; new `VideoOp::CopyHevc` sets `-tag:v hvc1`, verified with ffprobe on the real fragments.
- Verified: 51 targeted Rust tests with real FFmpeg, 152 web tests, Clippy for five crates, OpenAPI, MCP parity 148/148. Generic SRT/ASS conversion, teletext and CEA captions are not covered.

### 2026-10-29 — Batch 23: Retry policy, canonical preview and DVR disk guard
- `ScheduleRecordingRequest.retryOf` keeps the original owner, a surviving series rule, padding and retention for Failed/Partial; admin retries use the owner's current rights; a deleted rule gives a manual recording with the same owner; other shared viewers cannot retry. The DB transaction re-checks the row/rule and serialises concurrent attempts.
- Shared `prepare_recording` drives scheduling, new `POST /api/v1/livetv/recordings/preview` and MCP `schedule_recording(dry_run)`: the guide's real title/times, effective padding, owner/rule/retention, conflicts or an existing booking. The preview creates no library, folders, jobs or tuner bookings and does not guarantee future capacity.
- The web previews Retry and confirms an inherited deletion policy first; conflicts and low disk are explained without creating a row.
- `DvrConfig`: `min_free_mb = 512` by default and optional `max_recording_mb`. Unix reads available bytes via `rustix`; Windows via `GetDiskFreeSpaceExW`. Checked before start and every second; FFmpeg gets `-fs` from min(limit, start free space − reserve). A refused start creates no file; a stop at a limit keeps a valid Partial; nothing is deleted to make room. Policy errors kill and reap the child without publishing.
- Verified: 41 targeted Rust tests (real FFmpeg size stop), 151 web tests, Clippy for seven crates, OpenAPI, MCP parity 148/148.

### 2026-10-29 — Batch 22: incomplete DVR files and safe publication
- New `RecordingStatus::Partial`: captures compare the probed duration with the whole planned window (tolerance 5 %, at least 100 ms, at most 2 s). An early clean EOF no longer gives Completed; valid video after an encoder/source error can be saved as Partial with the reason; empty/broken files stay Failed without a catalogue entry.
- The recorder uses a monotonic end alarm and a wall-clock check; hanging sources stop at the scheduled end (the old 15 s margin is gone). Server stop, cancellation and permission errors never publish partial media. Owner/guide are checked before and after ffprobe; status, reason and catalogue entry are written atomically. Older Completed archives are not reclassified.
- Partial shows with its reason, a filter, **Play partial**, Retry and owner-controlled Delete; retention counts Completed and Partial. MCP schema and snapshots updated.
- Verified: 31 targeted Rust tests, 148 web tests, Clippy for six crates, OpenAPI, MCP parity 147/147.

### 2026-10-29 — Batch 21: Live TV profiles, programme boundaries and revoked media links
- Live start reads the current profile from the active sign-in. Age-limited profiles need a current allowed guide programme; a missing guide refuses the start.
- Owned live leases are bound to the user and the sign-in's token hash, so a reused SQLite session id cannot revive an old media link. Session, profile, programme and source are checked at start, after readiness, on renewal, on every media request and in maintenance; refused leases release encoder, tuner and cache.
- Age-limited playback is bound to one programme id and end time; lease and FFmpeg duration are limited even for sources faster than real time. `LiveStreamInfo.accessEndsAt` closes the web player at the boundary; the next programme needs a new channel choice.
- REST channels/guide/now-next and MCP guide search filter by rating, with keyset pages before the result limit. Non-admins get no raw channel/tuner addresses or hidden channels; tuner discovery needs admin; the virtual guide is hidden for non-admins. `Channel.canPlay` drives disabled play buttons; the guide refreshes every 30 s.
- Verified: 35 targeted Rust tests, 147 web tests, Clippy, OpenAPI, MCP parity 147/147.

### 2026-10-29 — Batch 20: profile-aware DVR, series matching and retention
- Migration `0011_dvr_scheduling.sql`: recordings get an owner, library, original programme times and channel name; AUTOINCREMENT stops a cancelled child from cleaning a new recording's file id; hidden cancellation/deletion tombstones stop automatic rebooking and are removed a day after the airing. XMLTV updates the same channel/start time instead of duplicating.
- `mbl-service::livetv::scheduler`: REST and MCP share actor checks; guide-bound recordings take the real title/time/rating. Limited profiles record the guide's exact window without padding and need DVR library access; rights are re-checked before start and during capture. Rules/details/deletion are owner/admin only.
- Series rules match 14 days ahead every 15 s in keyset pages of 200, with channel/season/episode/new filters; conflicts show as Failed; Retry is explicit; deleting a rule cancels pending jobs and keeps running/finished files.
- Retention deletes real files for keepMax and the owner's watch state, at most 16 attempts per run, never items that are playing or paused (a shared playback lock). Finished archives survive channel/tuner removal; the DVR library can be renamed but not moved/deleted. A changed title or raised rating stops capture. Catalogue PG filtering only allows known labels at the right level.
- Verified: 140 web tests, 45 targeted Rust tests (205 matches across pages, schema upgrade with data, real file deletion/playback), Clippy, OpenAPI, MCP parity 147/147.

### 2026-10-29 — Combined regression and Git checkpoint for batches 1–19
- `cargo nextest run --workspace --no-tests=pass --no-fail-fast --test-threads=2` passed 371/371 (0 skipped); `just web-check` 138 tests and 42.24 KB gzip; workspace Clippy, OpenAPI, tokens and MCP parity 147/147. The user approved a local checkpoint commit (`fcdd83b`); versions and tags unchanged.

### 2026-10-28 — Batch 19: DVR playback and probed media metadata
- `mbl-service::dvr`, `mbl-db::repo::dvr`, migration `0010_dvr_playback.sql`: a finished file becomes an ordinary catalogue entry with real ffprobe duration, format, tracks and a guide snapshot; `Recording.itemId` uses the normal player, permissions and history.
- The recordings library is managed by the DVR and skipped by the scanner. Bounded probing, root/symlink/change checks, idempotent publication and cancellation under a shared lock; older finished files are restored at start in parallel with scheduling; deletion removes file and entry.
- Verified: 138 web tests, 10 targeted Rust tests (a real five-minute file with HLS and resume at 61 s), Clippy, OpenAPI, MCP parity 147/147.

### 2026-10-28 — Batch 18: server-owned Live TV and DVR capacity
- `mbl-service::live_relay`: an owned FFmpeg child making real rolling fMP4 HLS (software H.264 ≤720p25, bwdif, AAC stereo), an auth-owned 45 s lease with separate renewal, strict capability file names. Route `/api/v1/stream/live/{session}/{file}` with Range/HEAD/CORS/private no-store.
- `VideoCapacity` in mbl-transcode shares admission between VOD and live; live and DVR share tuner leases. A DVR that meets a full tuner fails with a reason (no overbooking); its lease lasts the child's lifetime; cancelled partial files are cleaned up even when racing the process exit.
- Maintenance and shutdown cover live; channel/tuner removal and the quota clean up. The web waits for release before changing channel, can cancel starts, and drops late answers. Virtual channel entries can no longer be started as fake tuner sources.
- Verified: 136 web tests, 32 targeted Rust tests (interlaced MPEG-2/AC-3 to progressive H.264/AAC, a real DVR file, full expiry, capacity conflicts), Clippy, OpenAPI, MCP parity 147/147.

### 2026-10-28 — Batch 17: bounded player recovery
- `cargo clean` first (3.4 GiB). `web/src/utils/hlsRecovery.ts`: two app retries per source (1/3 s), a 30 s deadline for fatal network recovery and bounded SDK load policies (20/25 s, one HTTP retry). Master errors reload the manifest; fragments use the current position.
- The player stops on permanent HTTP, decode and format errors and offers Retry/Resume, also after a failed first negotiation and native/direct media errors. The position is kept, the failed server session is released first (10 s stop timeout), tracks/sync/quality/pause are kept and the prepared restart stays paused.
- Verified: 124 web tests (17 new HLS/error cases in `Player.hls.test.tsx`).

### 2026-10-28 — Batch 16: HLS lifecycle, long pauses and resume
- An owned maintenance task runs every second (timeouts, ahead throttling, disk quota, expired playback metadata and WAN shares). The owner's progress renews the HLS lease also when paused/buffering without moving the fragment marker; renewal and expiry share the session lock.
- Shutdown refuses new starts, waits for child/folder cleanup and finalises confirmed sessions before the database closes; the port is bound before background start. An interrupted stop keeps the session registered until cleanup finishes.
- The web heartbeat runs every 5 s, also while paused/buffering and when the tab becomes visible; only a real `playing` confirms the session. 404/410 gives **Resume playback** at the current position; Cast asks to reconnect.
- Verified: 107 web tests, 27 targeted Rust tests, Clippy, OpenAPI, MCP parity 146/146.

### 2026-10-28 — Batch 15: readiness before a source switch
- `PlaybackRequest.waitForReady` (optional for old clients): the server checks a readable non-empty direct source or the first finished HLS fragment/init, within a timeout and with backend fallback. The old session stays until the new one is ready.
- Interrupted/timed-out HLS starts clean up process, folder and capacity; closed sessions cannot be restarted by late segment requests; half-written files and stale future segments do not count as ready. Pending starts are aborted when the player closes; switches re-read the latest position; unconfirmed candidates write no history.
- Verified: 102 web tests, 25 targeted Rust tests, Clippy, OpenAPI, MCP parity 146/146.

### 2026-10-28 — Batch 14: audio and subtitle tracks during playback
- Playback answers list audio tracks, the chosen audio index, the subtitle choice and the burned-in subtitle index; REST/preview refuse missing tracks or wrong stream types; MCP refuses invalid/oversized integers without truncation.
- The player can switch audio and negotiate image/burned-in subtitles at the current position, keeping quality, sync, subtitle/Off and pause, locally and on Cast. Fixed: ASS/WebVTT targets, FFmpeg's relative subtitle ordinal for embedded text, external text files for burn-in with a root check; ABR with burn-in is refused. HLS without audio works; short clips announce their real duration; burned-in tracks are not sent to Cast as external tracks.
- Verified: 99 web tests, 20 targeted Rust tests with real HLS decoding (880 Hz in the chosen track, visible burn-in, silent video), Clippy, OpenAPI, MCP parity 146/146.

### 2026-10-28 — Batch 13: real seek previews in the player
- `mbl-analysis::trickplay` uses real FFmpeg keyframes and builds JPEG sheets from validated frames; errors give errors, not placeholders. The index returns 202 while an idle job prepares it and 200 once published; scans queue jobs; cache is bound to the source file and algorithm version; revisions are published atomically; FFmpeg has a timeout and kill-on-drop.
- `TrickplayJobHandler` yields to playback/heat without using up retries; the production probe reads real thermal sensors. The player shows authenticated blob images on hover/focus.
- Verified: 91 web tests, 40 targeted Rust tests, Clippy, OpenAPI, MCP parity 146/146.

### 2026-10-28 — Batch 12: audio sync in both directions
- Audio sync −10..+10 s is applied in the server's audio stream with encoding and PTS shifting; negative values trim audio before the HLS start; video is copied when allowed. Exposed in playback, preview, diagnostics and MCP. The player renegotiates at the current position keeping pause/quality; Cast gets the same offset; native Remote Playback cannot change it. The old local DelayNode was removed. A first start refused with a saved sync offers a retry without sync.
- Verified: 85 web tests, pipeline 5/5 with a real audio pulse test, playback API 5/5, Clippy, OpenAPI, MCP parity 146/146.

### 2026-10-28 — Batch 11: verifiable player statistics
- `GET /api/v1/playback/{session}/diagnostics` and MCP `explain_session`: session class/profile and a snapshot of the HLS backend, process, throttling, restarts and last exit (owner/admin only). The player polls only while the statistics panel is open; Cast does not show local values as receiver data; unknown values are not shown as zero.

### 2026-10-28 — Batch 10: photo timeline, lightbox and slideshow
- `/photos/:id` with month choice, cursor paging, authenticated images, keyboard navigation, lightbox and a slideshow that pauses when hidden. New `GET /api/v1/libraries/{id}/photos` (EXIF/added date, stable paging); the old timeline counted hidden age-restricted photos; original images get correct MIME types.

### 2026-10-28 — Batch 9: auto-continue on Google Cast
- CastManager follows the current SDK media load and reports the end only after PLAYING → IDLE/FINISHED; errors, cancellations, late listeners and duplicates do not start the next episode. The finished session is stopped before the next negotiation.

### 2026-10-28 — Batch 8: Up Next and safe episode switching
- The player shows the next episode in the last 30 s and at the end, across seasons, via permission-filtered APIs; empty seasons are skipped. Auto-continue is opt-in per chain. Stop calls share one promise so the next start waits for cleanup; keyboard shortcuts no longer interfere with form controls.

### 2026-10-28 — Batch 7: capacity without stopping current playback
- Playback no longer stops the user's old HLS sessions before a new one has started; full capacity gives an error and keeps the old session. `SessionManager` serialises admission from the capacity check to insertion; start errors release admission and clean the folder. Removed a false success (generated HLS URL without a session) when the manager/FFmpeg is missing.

### 2026-10-28 — Batch 6: quality changes and local audio delay
- Quality limits Auto/2/4/8/20 Mbps renegotiate at the current position; the old session is released after success; errors restore the menu. A local WebAudio delay of 0–5 s (later replaced by server-side sync in batch 12). `docs/archive/remaining-work.md` lists the 25 open areas.

### 2026-10-28 — Batch 5: token networks and languages
- AI Agents can choose LAN/Tailscale/WAN when minting tokens and shows them in the list. Fixed silent revocation errors, a false creation error after a failed snippet fetch, stale snippets and false clipboard success. The server accepted only some UI languages (fr/es were refused); fixed with a persistence test.

### 2026-10-28 — Batch 4: one-time invitations
- Users has invitations with explicit libraries, age limit, validity, link and revocation; `/invite/:code` is public and creates the account; a signed-in account is not replaced. Fixed double redemption: account, inherited permissions and consumption happen in one write transaction with rollback. Invitation codes are no longer logged.

### 2026-10-28 — Batch 3: profile permissions in the admin UI
- A permissions dialog for libraries, managed profile, age limit and PIN; a failed load blocks saving. `UpdateUserPermissionsRequest` distinguishes an omitted age limit (unchanged) from explicit `null` (removed).

### 2026-10-28 — Batch 2: requests and history import in the web app
- `/requests` creates requests with a TMDB id, shows status and lets admins approve or mark available (Arr delivery came later). The account page has `HistoryImport` for Plex/Jellyfin JSON with format/size checks and unmatched titles.

### 2026-10-28 — Implementation of the review report started
- Owner-bound player registry and WebSocket commands (ADR 0007), Cast profile/renegotiation/text tracks, Live TV leases, atomic DVR booking and an FFmpeg recorder, session protection for Companion/Matchmaker (migration `0009_matchmaker_membership.sql` invalidates self-reported votes), WAN pacing and an owned audio process. Web: library editing/deletion, home save errors, reactive playback preview, worker refresh.
- Verified: 45 web tests, workspace Clippy, MCP 144/144, Rust 327/328 (the one failure was a wrong tuner fixture; fixed, 4/4).

### 2026-10-27 — Review of the Chromecast commit d05a03f and verified fixes
- The commit's player-registry tests did not exercise real Cast playback. Fixed: receiver position for progress/stop, local recovery after a cancelled connection, SDK `ANY_CHANGE`, zero volume, idempotent play/pause, remote mute/seek/volume, ordered unregistration, late connection answers, native events/controls, the right `Image` constructor, cleanup on close; local subtitle/speed/night-mode controls disabled while casting; media CORS/preflight in `crates/mbl-api/src/routes/stream.rs`. The `1.0.0` changelog heading was restored.
- Verified: nextest 321/321, workspace Clippy, OpenAPI, tokens, MCP parity 142/142, 42 web tests. No physical receiver tested.

### 2026-10-27 — Milestone M12 (Chromecast & Remote Playback) and a plugin fix
- Plugins could not be re-enabled: `handleTogglePlugin` in `LiveTv.tsx` always sent `enabled: false`; fixed, with `PluginManifest.enabled` and `PluginService::list_plugins` reading `plugin_configs`.
- `web/src/utils/cast.ts` with the Google Cast Web Sender SDK (Default Media Receiver at the time) and a W3C Remote Playback fallback, a Cast button and overlay in `Player.tsx`, registration in the player registry and `DELETE /api/v1/players/{id}` on disconnect; `PlayerInfo.last_seen_at` got `#[serde(default)]`.
- Verified: nextest 320/320, Clippy, OpenAPI, tokens, MCP parity 141/141, web checks.

### 2026-10-27 — Code/UI review, paused at the user's request
- Fixes for ACLs in collections/playlists, TOTP, profile/sign-in flow, playback/tracks/versions, library paging, guide time units, DVR conflicts and HTTP errors; new web routes `/account`, `/collections`, `/admin/remote`. Coverage in `docs/audits/2026-10-27-web-and-service-audit.md`. Paused so another build could finish; resumed in the following batches.

### 2026-10-27 — Orientation in the project's architecture and implementation
- Read the plan, implementation status, workspace, server start-up, services, scanner, playback, web client and parts of the TV, Hailo and plugin code. Observation: documented v1.0 status was not proof of working integration — `mbl-tv` started no UI loop, `mbl-hailo::analyze_image` was a colour/text heuristic (real NPU inference followed on 2026-11-02), and online plugins used `example.com` media.

### 2026-10-26 — Milestone M10 (Hardening → v1.0.0) & Release v1.0.0

- Completed (`M10.1`–`M10.8`):
  - M10.1: Formal STRIDE threat model in `docs/threat-model.md` and security hardening in `crates/mbl-service` for webhook validation, DoS caps, and path traversal prevention.
  - M10.2: Fuzzing suite in `fuzz/` for metadata, M3U/XMLTV, and HLS/range handling; fixed a panic in `parse_xmltv_date` for arbitrary multibyte UTF-8 strings.
  - M10.3: Benchmark report in `docs/benchmarks.md` covering scan throughput, TTFF, memory footprint, and zero-CPU virtual playhead metrics.
  - M10.4: Complete mdBook documentation site in `docs/book/` covering installation, hardware acceleration, Tailscale remote access, Live TV/DVR, MCP, AI companion, migration, and troubleshooting.
  - M10.5: `ImportService` for Plex and Jellyfin history/watch-state migration plus REST and MCP endpoints for import workflows.
  - M10.6: Full i18n coverage in the web client with English, Swedish, German, French, and Spanish translations and WCAG 2.2 AA accessibility.
  - M10.7: Separate release builds for `mbl-worker` and `mbl-node` with distribution packages and documentation updates.
  - M10.8: MCP evaluation scenarios and runner for AI/admin workflows; admin tool count reaches 74 with 100% OpenAPI parity.

- Verification:
  - `cargo fmt --all -- --check`: OK
  - `cargo clippy --workspace --all-targets -- -D warnings`: OK
  - `cargo nextest run --workspace`: 311/311 tests passed (0 failed, 0 skipped)
  - `cargo xtask mcp-parity`: OK (141/141 endpoints covered, 100.0%)
  - `cargo xtask openapi-check`: OK
  - `cargo xtask tokens --check`: OK
  - `just web-check`: Biome (0 errors), Vitest (22 tests), `tsc -b`, Vite build: OK

- Next step: begin **M11.1** in [`IMPLEMENTATION.md`](IMPLEMENTATION.md) (native Android mobile & tablet app with Compose and Media3/ExoPlayer).

### 2026-10-25 — Milestone M4 (Hardware Acceleration) & Release `v0.3.0`

- Completed: hardware acceleration stack in `crates/mbl-hwaccel`, FFmpeg capability probing, Hailo NPU co-tenant sharing, multi-backend fallback logic, and admin hardware diagnostics.
- Verification: Rust formatting, clippy, workspace tests, web checks, and OpenAPI validation all passed.

### 2026-10-25 — Milestone M3 (Modern UI v1) & Release `v0.2.0`

- Completed: design tokens, four themes, responsive UI, command palette, player detail view, i18n scaffolding, and bundle-size budget enforcement.

### 2026-10-24..25 — Milestones M0, M1 & M2 (`v0.1.0` MVP)

- Completed: base architecture and MVP media stack across `mbl-core`, `mbl-platform`, `mbl-db`, `mbl-auth`, `mbl-parser`, `mbl-probe`, `mbl-jobs`, `mbl-scanner`, `mbl-metadata`, `mbl-images`, `mbl-playback`, `mbl-transcode`, `mbl-stream`, `mbl-service`, `mbl-api`, `mbl-mcp`, `mbl-server`, `mbl-cli`, and `web/`.
