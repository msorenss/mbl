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

- **[try]** AI next to NVENC transcoding (W5 of the [plan](plans/windows-ai-parity.md)):
  frame→sentence time, objects per frame, 60 s of speech and GPU memory while transcoding
  (AI should pause while every encoder slot is busy). The AI engines themselves were tried
  by the user on 2026-12-10.
- **[try] HDR tone mapping with the shipped FFmpeg** (built 2026-12-06): NVENC without
  `tonemap_cuda` now scales on the card, downloads and tone maps with zscale on the processor.
  Check colours and speed on the RTX 4060 with an HDR10 and a DV title, both 4K → 1080p and
  4K without scaling (the CPU share is largest there).
- **[try]** A physical transcode worker on the RTX 4060 (NVENC offload from the Pi).
- **[try]** Linked servers between the Pi and the Windows PC (pause/seek/play in
  both directions, revoking the token).

## 2. Accounts and security

- **[user] Trakt and TMDB accounts against the real services** (ratings, watch history,
  scrobbling; tested against fakes only). Trakt needs a Trakt app (client id and secret);
  TMDB uses the server's TMDB key. (MDBList tried by the user 2026-12-10.)

## 3. WebTV and plugins

- **[try]** Cast and away-from-home playback of combined YouTube video and audio.
- **[try]** A real `subtitles` plugin (YouTube subtitles through the yt-dlp extractor were
  tried on the Pi 2026-12-10).
- Built-in YouTube again only if rustypipe gets library PO tokens.

## 4. Library and metadata

- **[try]** 3.0 metadata against the real services: TMDB episode groups (DVD/absolute
  order on a real series), AniList on a real anime library, theme songs and backdrop videos
  on real folders.

## 5. Player, subtitles and live TV

- **[build]** Music visualiser in the native apps (MBL-Android): Android phone and TV (spectrum
  from an ExoPlayer audio processor, no microphone permission), and in MBL Quest a music room
  in the Spatial SDK living room that moves with the music. The web visualiser
  (`components/player/MusicVisualizer.tsx`, `utils/visualizer.ts`) shows the styles and maths.
- **[try]** The web visualiser with real music on a phone (Safari locks, battery) and a TV.

- **[try]** Generated subtitles (Whisper) with the real Hailo Whisper model and whisper.cpp
  on a real film (tested with a stand-in recognizer).
- **[try]** Virtual channels on a TV and a Chromecast: tuning in mid-title and the move to
  the next title.
- **[user]** Live TV/DVR with a real tuner and guide.
- **[try]** The command chain to physical players and browsers that sleep for a long time
  (the Cast matrix was tried by the user 2026-12-10).

## 6. Notices, AI and hardware

- **[try]** Hailo-Ollama against the real `hailo-ollama` (the assistant with a cloud
  provider and Claude Code, and Piper voices on the Pi, were tried 2026-12-10).
- **[user]** NPU: a Hailo-8. (HailoRT 5.5.0 with Frigate's image runs on the Pi since 2026-12-06.)
- **[try]** TV mode (`/tv`) on a real TV: a TV browser, Chromium under `cage` on the Pi
  with a CEC remote, and `mbl-tv` on Windows (Edge). (Tried in Chromium 2026-12-10.)
- **[try]** The Android app's remote (MBL-Android 6) against a real web player: titles,
  seek, volume and "Play on this player", also for a linked server's players.
- **[try]** Linked servers M5 between two real servers: "Continue watching" from the other
  server on Home, and casting its titles to a Chromecast through this browser.
- **[try] Media controls on Android Wear (Wear OS)** (the user, 2026-12-12): play/pause,
  skip 5/15 s and volume from the watch are built in MBL-Android (PR MBL-Android#7, branch
  `claude/wear-seek`; no server change needed). Left: CI's build and a try on a real watch.

## 7. Release and quality

- **[try]** A manual accessibility pass (dialog focus, screen readers, keyboard,
  mobile) and a settings/preferences pass.
- **[try] Before 2.0: work through the [try] items above** on real devices and services.
  Plex and Jellyfin have years of real use behind them; MBL's biggest gap for 2.0 is not
  features but that much of what is built has never met the real thing.
- **Tried by the user 2026-12-10:** the statistics page with real plays, AI without an
  NPU on Windows, an MSI upgrade, Cast ABR and 1080p from the GPU server, MDBList, YouTube
  subtitles (Pi), the plugin repository on Pages and OMDb, IMDb episode ratings, X-Ray /
  sleep timer / clips, the Cast matrix, the assistant (cloud and Claude Code), Piper on
  the Pi, TV mode in Chromium.
- **[try]** Performance with a large library (100,000+ items: scan, browse, search, Home)
  on the Pi and on Windows; neither size has been measured.

## Planned for 3.0

Decided by the user 2026-12-06, after a comparison with Plex and Jellyfin at v1.13.0.
These are not part of 2.0. (Native apps for iOS, tvOS, Roku, Tizen and webOS are the
biggest gap of all; the API layer below is the cheapest way to close part of it.)

- **[build] A Jellyfin-compatible API layer.** Jellyfin has a large ecosystem of
  third-party clients (Infuse, Swiftfin, Findroid, Kodi's Jellyfin add-on, Streamyfin).
  A layer that speaks Jellyfin's API would give MBL iOS, tvOS and Kodi support without
  apps of its own; probably the largest gain per effort. MBL already speaks OpenSubsonic
  (music) and DLNA. Plan: [docs/plans/jellyfin-api.md](plans/jellyfin-api.md). J1–J3
  (sign-in, browsing, playback, watch state, favourites, music, photos, collections,
  playlists, `/socket`) are built and the calls in Findroid's, Streamyfin's and
  Swiftfin's code are answered; left: **[try]** the real apps against the Pi (J4).
- **[try] Synced group watching** (built, [plan](plans/watch-together-and-media-types.md)):
  groups on **Watch together**, members follow the group's play, pause, seek and buffering
  over a WebSocket, drift is corrected by speed or a jump. Left: try it on two or three
  real devices at once (phone, TV mode, Cast) and over the internet.
- **[build] More media types:**
  - **[try]** Audiobooks and books/comics are built (scanner, title pages, parts with the
    place and speed per book, a reader for EPUB, CBZ and PDF with the place kept). Left:
    try them with real libraries; covers embedded in `.m4b`/`.mp3` files (only folder
    pictures are used); CBR (RAR) comics; Jellyfin apps' book screens.
  - **[try]** Music like Plexamp is built (sonic analysis, radio, mixes, crossfade). Left:
    try it with a real music library and tune the distance weights by ear; crossfade for
    tracks MBL converts (HLS); radio and crossfade in TV mode and on Cast.
- **Sign-in and remote access:**
  - **[try]** Single sign-on with OpenID Connect is built (Authentik, Authelia, Keycloak,
    Pocket ID, Kanidm, Google, Microsoft Entra ID and other providers; linking, accounts
    made at first sign-in, allowed and administrator groups; handbook
    [Single sign-on](book/src/sso.md)). Left: try it against a real provider (tested only
    against a fake one in the test suite).
  - **[build]** Sign-in through LDAP (Jellyfin has it through a plugin).
  - **[try]** Tailscale Funnel from the Network page is built (reaches a server behind CGNAT
    without a port forward). Left: try against a real tailnet with the funnel attribute.
  - **[try]** Friend accounts across servers are built (friend links, Friends' servers,
    sign-in through the friend's own server). Left: try between two real servers over the
    internet.
- **[build] Metadata edge cases:** AniDB as a plugin (AniList, episode orders from TMDB,
  theme songs and backdrop videos are built: [plan](plans/metadata-and-statistics-3.0.md)).

- **Moved from 2.x** (the user, 2026-12-10: built after the items above):
  - **[build]** DVR: wider transport/codec profiles, general SRT/ASS conversion,
    teletext/CEA captions, a quota for the whole archive.
  - **[build]** DVR: detect and skip commercials in recordings (Plex has this; Jellyfin
    through a plugin).
  - **[build]** One design for the Android apps, step D0 of [the design plan](plans/android-design-system.md): `cargo xtask tokens` also writes `MblTokens.kt`, the 26 icons exported to `design/icons/`, and a `strings.xml` exporter for the 22 languages, all checked in CI.
  - **[build]** Server packages for NAS systems (Synology, QNAP, an Unraid template, a
    TrueNAS app) and possibly macOS; today there are Linux debs/tarballs, the Windows MSI
    and Docker.
  - **[build]** More plugins in the catalogue (MBL's repository has YouTube channels and OMDb
    ratings), e.g. anime metadata and site adapters as plugins.

## Done since 2.0.0

Details per release are in [CHANGELOG.md](../CHANGELOG.md); items still to try on real
devices stay in the lists above.

- **Not released yet:** single sign-on with OpenID Connect (see section 3.0 → Sign-in).
- **2.5.0** (2026-12-12): friends on other MBL servers; Tailscale Funnel from the Network
  page; no empty red box on *Sign in a device* and the password form hidden under the QR
  code. Outside this repository: Wear OS media controls (MBL-Android#7).
- **2.4.1** (2026-12-12): Home Assistant players as MQTT devices with sensors, buttons and
  numbers; requests through an unlisted reverse proxy count as internet.
- **2.4.0** (2026-12-12): Watch together (synced group playback); audiobook, book and comic
  libraries with a reader; music radio, mixes and crossfade; automatic quality steps down
  when playback keeps stopping.
- **2.3.1** (2026-12-11): the security audit's findings, QR links over HTTPS, the QSV
  self-test, player failure details in the diagnostic log.
- **2.3.0** (2026-12-10): the Jellyfin-compatible API (J1–J3), statistics, theme songs and
  backdrop videos, episode orders, AniList.
- **2.2.1 / 2.2.0** (2026-12-09/10): cast photos through MBL, smaller 720p/1080p downloads,
  the Quick Connect cookie; tray icon and Start menu entry; pictures in the assistant chat.
- **2.1.0** (2026-12-08): admin overview and pages by subject, settings in groups, shared
  page blocks, WCAG AA contrast, more in the player's statistics.

## Done since 1.14.0 (for 2.0)

- Trakt: watch history both ways (three-way merge), places to resume from Trakt, and
  scrobbling while playing (start, pause, stop); each can be turned off per user.
- TMDB account: personal ratings both ways (films, shows, episodes).
- MDBList account per user: ratings and watch history sent, and scrobbling.
- IMDb ratings per episode from IMDb's datasets (weekly, admin opt-in), shown on episode rows.
- WebTV subtitles from sites (plugin phase P5): `online.resolve` subtitles reach the WebTV
  player; the yt-dlp extractor 0.3.0 sends YouTube's; `subtitles` plugins are searched next
  to OpenSubtitles.
- Ratings as plugins (P6): `metadata.ratings` plugins in the ratings job; the OMDb ratings
  plugin.
- MBL's own plugin repository on GitHub Pages, listed in the catalogue by default.
- Player: X-Ray (cast, chapter, line on screen, scene), sleep timer and "Are you still
  watching?", clips as links.
- Extism 1.42 on wasmtime 50.0.4; the 14 wasmtime advisory ignores are gone.

## Done since 1.13.0

- Smart collections and playlists: rules (libraries, kinds, genres, years, rating, watched,
  added within, title, order, limit) fill the list for each viewer, within their age limit.
- Virtual channels from libraries and rules (refresh picks up new titles); only titles with a
  file and a length air; Watch Channel starts at the channel's place and plays on into the
  next titles; the guide's ▶ works for virtual channels.
- Generated subtitles with Whisper (Hailo NPU, whisper.cpp or another `mbl-ai` engine), only
  where people speak, saved as `<film>.<lang>.whisper.srt` and added as a track.
- WebTV: continuation pages of long YouTube playlists (`youtube-official` 0.2.0), a region
  setting for "Available on", plugin `Referer`/`Origin`/`User-Agent` headers on every relayed
  fetch, and "Online series" on Home.

## Done since 1.12.0

- Remote control of a web player from the Android app (MBL-Android): players of this and
  linked servers, titles, play/pause, ±10 s, seek and volume, search and "Play on this player".

- The companion's personality (per user, with an administrator's default, after MBL's rules),
  custom intervals for comments (≥ 30 s) and screenshots (≥ 10 s), and richer context for its
  comments (show, S/E, year, genres, plot, main cast; 12 dialogue lines from 3 minutes).
- NPU scene sentences without "Based on the provided image" filler; NPU counters on the
  Hardware page update every 3 seconds.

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
