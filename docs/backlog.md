# Backlog

Refreshed 2026-12-23 after release 2.13.1. This is the one list of open work: what to
build next, what is built but has not met the real thing, and what waits for the user.
When something is done, remove it and write the details in the AGENTS.md log and the
CHANGELOG. Finished items from earlier versions of this list are in
[`docs/archive/backlog-done-2026.md`](archive/backlog-done-2026.md); older plans in
[`docs/archive/`](archive/README.md).

Native clients (Android, Android TV, Wear OS, the Windows app and MBL Quest) are built
in the separate MBL-Android repository; only the server work they need is listed here.

Labels: **[build]** = code to write, **[study]** = find out and decide before building,
**[try]** = built but not tried against the real thing, **[user]** = waits for the user
(hardware, an account, keys or a choice).

## 1. Next to build

### Music and sound

- **[build] Ambient mode for video**, off by default: a soft glow round the picture or in the
  black bars, driven by the sound (and perhaps the picture's edge colours). The visualiser
  itself is in every web player since 2.10.1 (music, audiobooks, WebTV, Live TV).
- **[build] Karaoke, what is left** ([the plan](plans/karaoke.md); K7 for YouTube videos is
  built up to Y7): teams, and recordings to keep or share.
- **[decide] The cache clean-up in database maintenance** (in the CHANGELOG since `850dffbb`) has
  never run on a server: `MaintenanceService` was not told the cache folder. Turn it on with
  `with_cache_dir` in `mbl-service/src/lib.rs` once the user agrees, as it removes files.
- **[try]** Karaoke step Y7: **Measure** beside **Mic delay** with real microphones, voices
  separated ahead of time with real YouTube videos, and the yt-dlp plugin's `cookies.txt`.
- **[try]** Karaoke rooms with several real phones and voices at once (points, voices in the
  TV's speakers, echo), and karaoke files from the real USDB.
- **[try]** Music and audiobooks on a real Chromecast, Nest Hub and speaker (2.10.0).
- **[try]** The web visualiser with real music on a phone (Safari may stop music when the
  screen locks while Web Audio is in use), on a TV and in the Windows app.

### Plugins

- **[built 2026-12-21, branch `feat/karaoke-youtube`; left: a resolve of a known video in the
  plugin test, and YouTube refusing streams told plainly]** **Setup guides in the app for SearXNG
  and the YouTube plugin** (the user,
  2026-12-21: "annars blir det komplicerat"). Setting both up on the Windows PC took a copy of
  the folders, a generated token and secret, `docker compose`, pasting the manifest and token
  into Plugins, and then finding that SearXNG returned nothing because its engines time out on
  slow DNS (fixed with `outgoing.request_timeout: 5.0`, still under MBL's 8 s). In the app:
  - Plugins → **YouTube**: a step-by-step panel per platform (Docker on Linux/Pi, Docker
    Desktop on Windows) with copyable commands. MBL makes the token itself and fills it into
    the commands, then **Test connection** (health, a resolve of a known video) and **Add**
    without pasting the manifest (MBL has it; the plugin's `/v1/manifest` is read to check
    the version).
  - Search settings → **SearXNG**: the same panel with a `settings.yml` MBL writes (secret,
    JSON on, the timeouts above), **Test** that runs a search and lists engines that timed
    out (SearXNG's `unresponsive_engines`), and the hint about DNS when they all do.
  - Both show what is wrong in plain words (not running, wrong token, YouTube refusing
    streams, no results) instead of only "unavailable". Goes with the one-click item above,
    which removes most of the YouTube steps when it is built.

What becomes a plugin is decided in [ADR 0009](adr/0009-what-becomes-a-plugin.md)
(2026-12-22). What is left of its order of work:

- **[user]** Keep a copy of the plugin repository's signing key (`~/mbl-plugin-signing.key` on the
  Pi) somewhere safe: without it no plugin and no YouTube update can be published.
- **[try]** The plugins with the real services: Discord and Telegram, DuckDuckGo from the
  published repository, and the daily check that installs a newer DuckDuckGo plugin (needs the
  signing key).
- **[build] The YouTube program with fewer rights on Windows** (the user put it off, 2026-12-24).
  The installed service runs as LocalSystem, and the Python program with yt-dlp and Deno most
  likely inherits that, though it reads content from the internet and only needs the network,
  its programs (read) and its `tmp` and cookies. Start it with a restricted token or another
  account, or run the whole service as one with fewer rights (which also touches the media
  folders and the data folder of existing installations). On Linux it already has the `mbl`
  user's rights. Starting point: `mbl-service/src/addons/youtube/process.rs`. Try it as the
  installed service: play, seek, restart the service, update, turn off.
- **[build]** `metadata.images` and `metadata.*` plugins behind TMDB as a second source: large,
  and worth it only when someone needs a source TMDB lacks. The matcher is built round TMDB's ids.
- **[build]** A lyrics plugin for a real source. The capability is there, but which source has
  timed lyrics and may be used this way is not looked into.

- **[user]** Spotify S1–S3 ([plan](plans/spotify.md)): playlists and karaoke lists from one's
  Spotify playlists, the remote for Spotify and playing in the browser are built and tried only
  against a fake. Needs the user's own Spotify app (client ID, Premium for its owner) and MBL over
  https.

### Library, sign-in and packaging

- **[study] Teletext subtitles on Windows** (3.0): Gyan's *essentials* FFmpeg, which the Windows
  packages ship, has no `libzvbi`. Look for a build that has it, and what it adds to the MSI.
- **[build]** The Android apps' other texts in `design/android/`: about 280 of the 728 in
  MBL-Android's `clients/android/tools/ui-texts.tsv` (branch `android/3.0-skip-ads`) are not in
  the web app nor in `own-phrases.json`; the apps show English for them. Also a few the web
  app puts together word by word, such as "No TV channels available.".
- **[build]** Server packages for NAS systems (Synology, QNAP, an Unraid template, a TrueNAS
  app) and possibly macOS; today there are Linux debs/tarballs, the APT repository, the
  Windows MSI and Docker.
- **[build]** A server-side 3D/360° override per title for files without metadata or name
  tags (only if the Quest app's own per-device override is not enough; MBL-Android
  `docs/plans/quest-server-work.md`).

## 2. Built, not yet tried against the real thing

### Playback and devices

- Live TV recordings (3.0) from a real channel: ad breaks found, teletext and closed captions
  read, a channel with FLAC or WebVTT saved as Matroska, the size limit on a full archive.
  Tried with made-up broadcasts only.
- 3D and 180°/360° video (2.8.0) with real files and in MBL Quest; checked on the Pi only
  with made-up files (squeeze to half, subtitles per eye).
- Watch together on two or three real devices at once (phone, TV mode, Cast) and over the
  internet (joining and catching up fixed 2026-12-22 after a test with two web players).
- TV mode (`/tv`) on a real TV: a TV browser, Chromium under `cage` on the Pi with a CEC
  remote, and `mbl-tv` on Windows (Edge). (Tried in Chromium 2026-12-10.)
- The command chain to physical players and browsers that sleep for a long time.
- Virtual channels on a TV and a Chromecast: tuning in mid-title and the move to the next.
- Generated subtitles (Whisper) with the real Hailo Whisper model and whisper.cpp on a
  real film.
- Wear OS media controls (play/pause, skip 5/15 s, volume) on a real watch.
- The Android app's remote against a real web player, also a linked server's players.

### Media types and metadata

- Audiobooks and books/comics with real libraries; covers embedded in `.m4b`/`.mp3` files
  (only folder pictures are used); CBR (RAR) comics; Jellyfin apps' book screens.
- Music like Plexamp (sonic analysis, radio, mixes, crossfade) with a real music library:
  tune the distance weights by ear; crossfade for tracks MBL converts (HLS); radio and
  crossfade in TV mode and on Cast. (A small CC demo library is on the Pi since 2026-12-16.)
- TMDB episode groups (DVD/absolute order on a real series), AniList on a real anime
  library, theme songs and backdrop videos on real folders.

### Apps, accounts and servers

- The Jellyfin-compatible API with the real apps against the Pi (Infuse, Swiftfin,
  Findroid, Streamyfin; phase J4 of [the plan](plans/jellyfin-api.md)).
- Single sign-on with a real provider (Authentik, Authelia, Keycloak, Pocket ID, Google,
  Microsoft; tested only against a fake).
- Tailscale Funnel against a real tailnet with the funnel attribute.
- Friend accounts between two real servers over the internet.
- Linked servers between two real servers (the Pi and the Windows PC): pause/seek/play
  both ways, revoking the token, "Continue watching" from the other server, casting its
  titles.

### WebTV

- Cast and away-from-home playback of combined YouTube video and audio.
- A real `subtitles` plugin (YouTube subtitles through the yt-dlp extractor were tried on
  the Pi 2026-12-10).
- Built-in YouTube again only if rustypipe gets library PO tokens.

### Windows server

- **YouTube without Docker** (2026-12-23, [plan](plans/youtube-one-click.md)): on in the
  installed server (which runs as LocalSystem) since 2026-12-24 with no errors in the log. Left:
  play a video, restart the service and play again, turn it off and remove it.
- AI next to NVENC transcoding (W5 of the [plan](plans/windows-ai-parity.md)): frame →
  sentence time, objects per frame, 60 s of speech and GPU memory while transcoding (AI
  should pause while every encoder slot is busy).
- HDR tone mapping with the shipped FFmpeg (zscale on the processor after NVENC scaling):
  colours and speed on the RTX 4060 with an HDR10 and a Dolby Vision title, 4K → 1080p and
  4K unscaled.
- A physical transcode worker on the RTX 4060 (NVENC offload from the Pi).

### AI and quality

- Hailo-Ollama against the real `hailo-ollama`.
- A manual accessibility pass (dialog focus, screen readers, keyboard, mobile) and a
  settings/preferences pass.
- Performance with a large library (100,000+ items: scan, browse, search, Home) on the Pi
  and on Windows; neither size has been measured.

## 3. Waiting for the user

- **[user]** Trakt and TMDB accounts against the real services (ratings, watch history,
  scrobbling; tested against fakes only). Trakt needs a Trakt app (client id and secret).
- **[user]** Live TV/DVR with a real tuner and guide.
- **[user]** NPU: a Hailo-8 (HailoRT 5.5.0 with Frigate's image runs on the Pi's Hailo-10H).
