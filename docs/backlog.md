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

- **[try] AI features without a Hailo NPU** ([plan](plans/windows-ai-parity.md), W0–W4
  built 2026-12-06, handbook `ai-without-npu.md`). Try on the RTX 4060 from **Hardware → AI
  without an NPU**: Ollama with `qwen2.5vl:7b` (scene sentences in the companion), installing
  ONNX Runtime with DirectML + YOLO11s (objects in the companion and scene search; check that
  the DirectML DLL loads), installing whisper.cpp (does GitHub's latest release have a Vulkan
  build? which file was picked is in `ai/whisper/variant.txt`) + Whisper Base and Talk in the
  chat, and Piper voices on Windows (W4: unpacked with the system's `tar.exe`, no console
  window). Then W5: frame→sentence time, objects per frame, 60 s of speech and GPU memory next
  to NVENC transcoding (AI should pause while every encoder slot is busy).
- **[try] HDR tone mapping with the shipped FFmpeg** (built 2026-12-06): NVENC without
  `tonemap_cuda` now scales on the card, downloads and tone maps with zscale on the processor.
  Check colours and speed on the RTX 4060 with an HDR10 and a DV title, both 4K → 1080p and
  4K without scaling (the CPU share is largest there).
- **[try]** A real MSI upgrade from an older version.
- **[try]** A physical transcode worker on the RTX 4060 (NVENC offload from the Pi).
- **[try]** Linked servers between the Pi and the Windows PC (pause/seek/play in
  both directions, revoking the token).
- **[try]** Cast with two quality levels (ABR) and 1080p from the GPU server
  ([Cast runbook](audits/cast-runbook.md)).

## 2. Accounts and security

- **[user] Trakt against the real service** (needs a Trakt app: client id and secret).
- **[build] Optional: TMDB account sync** for personal ratings (not started).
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

- **[build]** Collections and playlists: smart filters (rules that fill a list by themselves).
- **[build]** IMDb ratings per episode: MDBList's API takes films and shows only, so an
  episode's IMDb rating needs another source (today only an episode NFO's `<ratings>`).

## 5. Player, subtitles and live TV

- **[build]** Generating subtitles (Whisper).
- **[build]** X-Ray, sleep guard and clips: web flows (recap and scene search
  have them).
- **[build]** Virtual channels: library choice and real transitions between titles.
- **[build]** DVR: wider transport/codec profiles, general SRT/ASS conversion,
  teletext/CEA captions, a quota for the whole archive.
- **[user]** Live TV/DVR with a real tuner and guide.
- **[try]** Physical receivers: the full Cast matrix (Cast plan P5), the command
  chain to physical players, browsers that sleep for a long time.

## 6. Notices, AI and hardware

- **[try]** The assistant against a real cloud provider and real Claude Code;
  Hailo-Ollama against the real `hailo-ollama`; Piper with real voices.
- **[user]** NPU: a Hailo-8. (HailoRT 5.5.0 with Frigate's image runs on the Pi since 2026-12-06.)
- **[try]** TV mode (`/tv`) on a real TV: a TV browser, Chromium under `cage` on the Pi
  with a CEC remote, and `mbl-tv` on Windows (Edge).
- **[build] The companion's personality** (the user, 2026-12-06): the viewer (and an admin
  as a default) writes their own instruction for how the AI talks, e.g. "talk like a cowboy in
  Italian". Stored per user, added to the companion's rules after MBL's own rules (spoiler and
  safety rules always win), editable in the player's chat settings.
- **[build] Custom intervals for comments and screenshots** (the user, 2026-12-06): today the
  comment frequency is fixed (low/medium/high = 10 min / 4 min / 90 s) and screenshots
  off/30 s/1 min/5 min. Let the viewer pick any interval (with sane limits, e.g. comments
  ≥ 30 s, screenshots ≥ 10 s) in the chat settings.
- **[build] Richer context for companion comments**: the prompt has the title, position,
  chapter, the last ~6 subtitle lines (90 s), the current cue and the NPU's scene sentence and
  objects; summary, genres, cast, episode/season and what happened earlier only come if the
  model calls a tool. Put a short metadata block (show, S/E, episode summary, main cast) and a
  longer dialogue window in the prompt.
- **[build] NPU scene sentences without filler**: Qwen-VL starts nearly every sentence with
  "Based on the provided image, …". Ask for a direct description in the prompt, or strip such
  openings before the sentence is used and logged.
- **[build] NPU activity counters on the Hardware page update live**: "Since start: N frames
  analysed, N scene descriptions …" is only read when the page loads, while the NPU log beside it
  updates every few seconds.
- **[build] Remote control of a web client from the Android app.** The server side
  exists: the web player registers as a player and takes commands (`/players/{id}/connect`),
  and the web's **Remote** page controls it. Missing: a remote view in the Android app
  (MBL-Android repository) and a check that it works end to end.
- **[try]** Linked servers M5 between two real servers: "Continue watching" from the other
  server on Home, and casting its titles to a Chromecast through this browser.

## 7. Release and quality

- **[try]** A manual accessibility pass (dialog focus, screen readers, keyboard,
  mobile) and a settings/preferences pass.

- **[build]** Remove the 14 wasmtime ignores (RUSTSEC-2026-0633…0648) in `deny.toml` when
  Extism releases a version on a fixed wasmtime (≥50.0.4 or ≥51.0.1); 1.41.0 needs wasmtime 49.

## Done since 1.12.0

- AI without a Hailo NPU (Windows plan W0–W4): new crate `mbl-ai` with one engine layer for
  scene sentences, objects and speech (Hailo first); Ollama vision models, YOLO through ONNX
  Runtime (DirectML) and whisper.cpp, installed and chosen under Hardware → AI without an NPU;
  GPU engines give way to transcoding. Piper on Windows; Microsoft's neural browser voices first.
- HDR tone mapping with NVENC when FFmpeg has no `tonemap_cuda` (zscale on the processor).
- Ollama vision models to install from the Hardware page, with download size, graphics memory
  and whether each fits the server's card.
- TV mode: audio and subtitle tracks with the remote (Up/Down while playing) and a Settings
  screen (profile switch with PIN digits, subtitle size, night mode).
- Linked servers M5: "Continue watching on <server>" on Home (each account's own token there)
  and casting a linked server's title through this browser's Cast sender.
- Editable scene question for the NPU and Ollama, with the title's metadata (and optionally its
  characters) in it.
- NPU log on the Hardware page (scene sentences, objects, speech, loads and failures, with model,
  place in the film and time taken), and a clear reason when a vision model does not fit on the
  board. Tried on the Pi with HailoRT 5.5.0: Qwen3-VL 2B works next to Frigate; Qwen3-VL 4B does
  not fit there.

## Done since 1.11.0

- Web push: movie-night invitations and results reach devices with no MBL tab open
  (Account → Notices; VAPID, RFC 8291 encryption, known push services only).
- Let's Encrypt with DuckDNS DNS-01 (no port forwarding; renews itself).
- TV mode in the web app (`/tv`) with remote navigation; `mbl-tv` opens it in a kiosk browser.

## Done in 1.11.0

- Email (1.11): SMTP settings with a test message, an address per account (confirmed by
  a code), password reset by email from the login page, sign-in codes by email as a second
  factor.
- Sign in with a QR code: the login page shows a Quick Connect code and QR code; a
  signed-in phone approves. The TOTP setup shows a QR code too.
- Quick server switching under Account → Servers (this server's addresses, linked servers,
  servers added by hand).

## Done in 1.10.0

- Deleting a title can also stop Radarr/Sonarr monitoring it (film, show, season, episode).
- Extras grouped on the film's page and edition names in the version picker.
- Downloaded subtitles are re-timed to the speech automatically.
- The Hardware page hides the Hailo sections on servers without a Hailo device.
- Collections and playlists: ordering and playing them as a queue.
- Faster x264 on the Pi (`superfast`, CRF 23; measured).

## Done in 1.9.0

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
