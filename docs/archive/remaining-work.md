> **Archived 2026-12-03.** Kept as history; open items moved to [the backlog](../backlog.md).

# Remaining work after the code and UI review

Updated 2026-11-26 (after 1.4.3). The October review split the open work into
25 named areas. A line is ticked only when the whole flow is implemented and
verified. Native clients (M11) are not part of this list. The batch-by-batch
history is in [the review report](../audits/2026-10-27-web-and-service-audit.md) and
AGENTS.md; [the feature audit of 2026-11-17](2026-11-17-feature-audit.md)
superseded several lines.

## Areas

- [ ] 01. **Live TV.** Server-owned HLS relay, decodable H.264/AAC, owned
  45-second lease with periodic cleanup, the encoder limit shared with VOD and
  tuner reservations shared with the DVR (batch 18). Current sign-in and rating
  are checked at start, readiness, renewal, media requests and maintenance;
  age-limited profiles are bound to one allowed programme (batch 21).
  **Open:** a real tuner and guide clock, physical/browser/WAN acceptance, more
  live profiles; the small rolling cache is not timeshift.
- [ ] 02. **DVR.** Recording and playback through the library and player, probed
  duration, profile-aware scheduling, series rules, retention, Partial/Failed,
  retry with a preview, disk guard, DVB subtitles, radio, recovery of saved
  media and persistent cleanup (batches 19–25). **Open:** wider transport and
  codec profiles, general SRT/ASS conversion, teletext/CEA captions, a quota for
  the whole archive, and physical tuner/browser/receiver acceptance.
- [x] 03. **Workers and nodes.** Real offload and storage nodes since 2026-11-17
  (see AGENTS.md). A physical Windows worker (RTX 4060/NVENC) is not tried.
- [x] 04. **Trickplay.** Real keyframes, idle jobs, safe cache invalidation and
  authenticated previews (batch 13).
- [x] 05. **Music.** Queue, album/artist play, mini player and synced lyrics
  (2026-11-18/19).
- [x] 06. **Photos.** Timeline, lightbox and slideshow (batch 10). Originals are
  used; no RAW conversion or photo thumbnail pipeline.
- [x] 07. **Metadata.** Editing with field locks, re-matching and artwork choice
  (2026-11-18).
- [ ] 08. **Subtitles.** Track choice and burn-in (batch 14), search and download
  from OpenSubtitles (1.4.0), extraction of all tracks in one pass, and matching
  to the speech (1.4.1). **Open:** generating subtitles, and re-timing a
  downloaded subtitle automatically.
- [ ] 09. **Player.** Quality changes, server audio sync, Up Next, verifiable
  statistics, readiness before source changes, HLS lease maintenance, limited
  recovery, track changes, two-level HLS on x86 and self-clearing notices.
  **Open:** physical receiver acceptance, browsers that sleep for a long time,
  and verified decoder/bandwidth/receiver telemetry.
- [ ] 10. **Collections and playlists.** Ordering, smart filters, queueing and
  automatic collection links.
- [x] 11. **Home Assistant.** MQTT lifecycle and commands (2026-11-01).
- [x] 12. **Admin.** Jobs, diagnostic logs, webhook administration and database
  maintenance.
- [x] 13. **Companion.** Player overlay, chat, modes, dialogue, screenshots, NPU
  context, the built-in companion, comments on the TV and the remote.
- [ ] 14. **X-Ray, recap, sleep guard, clips.** Recap and scene search have web
  views; X-Ray, sleep guard and clips have no complete web flows.
- [x] 15. **Movie night.** Lobby, guests, scheduling and decisions (2026-11-19/21).
- [x] 16. **Requests.** TMDB/Lidarr search, Radarr/Sonarr/Lidarr delivery,
  storage check and links (2026-11-18/21).
- [ ] 17. **Virtual channels.** Library choice and real transitions between
  titles.
- [ ] 18. **Remote players.** Browser players, Chromecast, linked servers and
  DLNA serving are done. **Open:** a fully verified command chain to physical
  receivers.
- [x] 19. **Remote access.** Diagnostics with real checks (2026-11-17).
- [x] 20. **Profile switching.** PIN-based switching, also for ordinary accounts
  with a PIN (2026-11-17/18).
- [ ] 21. **Detail view.** Title logos and full edition/extras handling.
- [x] 22. **Languages.** 23 languages with a coverage test that fails on
  missing translations (2026-11-18).
- [ ] 23. **Accessibility.** Dialog focus, screen readers, mobile and keyboard
  navigation need a manual pass.
- [ ] 24. **Settings.** Account switching and verified theme/preference storage
  (preferences sync with the account; a fresh pass is open).
- [ ] 25. **Online providers.** Real adapter flows; YouTube and Spotify are demo
  entries. WebTV/WebDrama works but rarely finds playable episodes. Plan for a
  real plugin system and episode discovery:
  [plugins-and-webdrama.md](plugins-and-webdrama.md).

## Other open items

- Web push (VAPID) for movie-night notices.
- Grey "Missing" rows in a show's season list.
- Removing orphaned cache files (images, trickplay, subtitles, downloads).
- NPU: trying a Hailo-8, and HailoRT 5.5.0 together with Frigate's image.
- The CI release build reports `gitCommit: "release"` instead of the commit hash.
- Linked servers between the Pi and Windows are not tried.
- The assistant against a real cloud provider and real Claude Code, Hailo-Ollama
  against the real `hailo-ollama`, Piper with real voices.
- `mbl-tv` has no finished interface.

## Final verification before a release

- [ ] Full Rust and web regression, fmt/Clippy/OpenAPI/tokens/MCP parity on the
  release candidate. (CI runs Linux and Windows tests on every push to main.)
- [ ] Rendered user flows against a real server and test media.
- [ ] Manual responsive and accessibility checks.
- [ ] Physical Cast/native receivers and tuner/DVR; real WAN and worker tests.
- [ ] Reports, specification and release notes match what was verified.
