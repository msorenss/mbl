# The plan to 2.0

Decided by the user 2026-12-03: this list is the plan for everything up to MBL 2.0. Version 2.0 is released when the items here are done or explicitly moved out of 2.0 (mark such items **Not in 2.0**). Releases on the way stay 1.x.

## Open work (from 1.8.0)

Started 2026-12-03 after release 1.8.0. This is the one list of open features and
checks. It replaces the older lists, which are kept unchanged in
[`docs/archive/`](archive/README.md). When something here is done, remove it (or
move it to **Done since 1.8.0** at the end) and write the details in the AGENTS.md log.

Native clients (Android, Android TV, the Windows app and Quest) are built in the
separate MBL-Android repository and are not part of this list. Server changes they
need are listed here.

Labels: **[build]** = code to write, **[try]** = built but not tried against the
real thing, **[user]** = waits for the user (hardware, account, keys or a choice).

## 1. Windows server

The Windows server plays, transcodes with NVENC and runs as a service. What it
lacks next to the Pi:

- **[build] AI features without a Hailo NPU**
  ([plan](plans/windows-ai-parity.md), phases W0–W5, none started):
  - W0: an engine layer for scene and speech (Hailo behind it).
  - W1: scene sentences through Ollama with a vision model.
  - W2: objects with ONNX Runtime + DirectML (YOLO).
  - W3: speech to text with whisper.cpp (Vulkan or CPU).
  - W4: Piper voices tried on Windows.
  - W5: acceptance on the RTX 4060.
- **[build] HDR tone mapping with the shipped FFmpeg.** Gyan's essentials build has no
  `tonemap_cuda`, libplacebo or OpenCL, so HDR/DV titles play with pale colours. A
  zscale tone map after `scale_cuda` + `hwdownload` would fix it (needs an NVIDIA GPU
  to test).
- **[try]** A real MSI upgrade from an older version.
- **[try]** A physical transcode worker on the RTX 4060 (NVENC offload from the Pi).
- **[try]** Linked servers between the Pi and the Windows PC (pause/seek/play in
  both directions, revoking the token).
- **[try]** Cast with two quality levels (ABR) and 1080p from the GPU server
  ([Cast runbook](audits/cast-runbook.md)).

## 2. Accounts and security

- **[build] Version 1.7.5: email.** SMTP settings, an email address per user,
  password reset by email, and possibly 2FA codes by email.
- **[user] Trakt against the real service** (needs a Trakt app: client id and secret).
- **[build] Optional: TMDB account sync** for personal ratings (not started).
- **[build] Sign in with a QR code.** The TV, the Windows app or a new browser shows a QR
  code (a Quick Connect code); a phone that is already signed in scans it and approves.
  Quick Connect exists with a typed code on `/connect`; today the only QR code is the 2FA
  setup.
- **[build] Watch history and progress to Trakt** (scrobbling while playing, and syncing
  watched films/episodes both ways). Today only personal ratings sync with Trakt.
- **[build] Send history and ratings to MDBList** if its API allows it (check first).
  Today MBL only reads ratings from MDBList.

## 3. WebTV and plugins

- **[build]** YouTube playlist continuation pages in the `youtube-official` plugin
  (long playlists stop after the first page).
- **[build]** A field for `watchRegion` in WebDrama's settings (today it is
  inferred).
- **[build]** Request headers from plugins (`Referer`) when fetching streams.
- **[build]** Online series as a row on Home.
- **[build]** Subtitles from sites (plugin phase P5).
- **[try]** Cast and away-from-home playback of combined YouTube video and audio.
- **[build] Later:** ratings as plugins (plugin phase P6; built in today through
  MDBList). Built-in YouTube again only if rustypipe gets library PO tokens.

## 4. Library and metadata

- **[build]** Full editions and extras on the title page.
- **[build]** Collections and playlists: ordering, smart filters, queueing.
- **[build]** Deleting media: optionally also unmonitor or delete the title in Sonarr/Radarr
  when it is deleted in MBL, so it is not downloaded again.
- **[build]** IMDb ratings per episode: MDBList's API takes films and shows only, so an
  episode's IMDb rating needs another source (today only an episode NFO's `<ratings>`).

## 5. Player, subtitles and live TV

- **[build]** Generating subtitles (Whisper) and re-timing a downloaded subtitle
  automatically.
- **[build]** X-Ray, sleep guard and clips: web flows (recap and scene search
  have them).
- **[build]** Virtual channels: library choice and real transitions between titles.
- **[build]** DVR: wider transport/codec profiles, general SRT/ASS conversion,
  teletext/CEA captions, a quota for the whole archive.
- **[user]** Live TV/DVR with a real tuner and guide.
- **[try]** Physical receivers: the full Cast matrix (Cast plan P5), the command
  chain to physical players, browsers that sleep for a long time.

## 6. Notices, AI and hardware

- **[build]** Web push (VAPID) for movie-night notices (today they need an open
  tab).
- **[try]** The assistant against a real cloud provider and real Claude Code;
  Hailo-Ollama against the real `hailo-ollama`; Piper with real voices.
- **[user]** NPU: a Hailo-8, and HailoRT 5.5.0 together with Frigate's image.
- **[build] Faster software encoding on the Pi.** The Pi 5 has no video encoder, so every
  re-encode is x264 on the CPU, today `veryfast` with CRF 21 everywhere
  (`mbl-transcode::pipeline`, `EncoderCaps` default). Try a Pi preset for software encoding
  on ARM: `superfast`/`ultrafast`, shorter lookahead (`rc-lookahead`), possibly
  `-tune zerolatency`; expected 30–50 % faster at somewhat lower quality per bit. Measure
  speed (×real time, time to first segment) and quality (PSNR/VMAF) on the same clips as the
  HDR10 work, with Frigate running, before choosing.
- **[build] Hardware page by platform.** The page shows the Hailo cards (NPU, models,
  `.hef` pickers, Hailo-Ollama) to everyone, also on Windows where they never apply. Show
  sections by what the server actually has, from the hardware report: Hailo only with a
  Hailo device; GPU encoders, driver/FFmpeg versions and tone mapping first on Windows and
  x86; temperature, voltage, V4L2/DRM and the Pi encoding limits on the Pi. One page, not one
  per OS (a Linux PC can have a Hailo card too); hidden sections reachable under "Show all".
- **[build]** `mbl-tv` has no finished interface.
- **[build] Remote control of a web client from the Android app.** The server side
  exists: the web player registers as a player and takes commands (`/players/{id}/connect`),
  and the web's **Remote** page controls it. Missing: a remote view in the Android app
  (MBL-Android repository) and a check that it works end to end.
- **[build] Quick server switching in the settings.** A list of the user's MBL servers
  (linked servers, the server's own LAN/tailnet/public addresses from
  `/api/v1/system/endpoints`, and servers added by hand) under Settings, with one-click
  switching that remembers the sign-in per server, so moving between the Pi and the Windows
  server needs no new login each time. Today the user menu only opens a linked server's web
  app, where the user signs in again (linked servers M4).
- **[build] Later:** linked servers M5 ("Continue watching" from linked servers,
  casting a title from B through A's sender).

## 7. Release and quality

- **[try]** A manual accessibility pass (dialog focus, screen readers, keyboard,
  mobile) and a settings/preferences pass.

- **[build]** Remove the 14 wasmtime ignores (RUSTSEC-2026-0633…0648) in `deny.toml` when
  Extism releases a version on a fixed wasmtime (≥50.0.4 or ≥51.0.1); 1.41.0 needs wasmtime 49.

## Done since 1.8.0

- Episode level: pictures (still, frame, show backdrop), overview, air date, runtime,
  TMDB and personal ratings in the episode list and on the episode page (for 1.9.0).
- Grey "Missing" rows for aired episodes and whole seasons the library lacks (for 1.9.0).
- Release builds report their real commit (`MBL_GIT_COMMIT` from the release workflow).
- Local trailer files (`<stem>-trailer.*`, `trailer.*`, `Trailers/`) play in MBL's own
  player; other extras are stored with their film (shown later by "Full editions and extras").
- Database maintenance removes orphaned cache files (images, subtitles, trickplay,
  snapshots, downloads).
- Admins delete films, shows, seasons and episodes from disk after a preview (files,
  whole folders, space); empty seasons/shows leave the library.
