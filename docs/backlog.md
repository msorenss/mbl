# Backlog

Refreshed 2026-12-22 after release 2.11.0. This is the one list of open work: what to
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
- **[build] Karaoke, what is left** (K1–K6 are released; [the plan](plans/karaoke.md)):
  - each device's delay measured when it joins (today **Mic delay** is set by hand);
  - teams, and recordings to keep or share.
- **[build] Karaoke on YouTube videos** (the user, 2026-12-20): the karaoke logic (lyrics,
  pitch bars, scores, rooms, follow mode, USDB, timing, voice separation) for videos played
  through the yt-dlp plugin. Plan K7 in `docs/plans/karaoke.md` (Y1–Y5, about a week and a
  half for the web). First check whether USDB files name the YouTube video in `#VIDEO`.
- **[try]** Karaoke rooms with several real phones and voices at once (points, voices in the
  TV's speakers, echo), and karaoke files from the real USDB.
- **[try]** Music and audiobooks on a real Chromecast, Nest Hub and speaker (2.10.0).
- **[try]** The web visualiser with real music on a phone (Safari may stop music when the
  screen locks while Web Audio is in use), on a TV and in the Windows app.

### Plugins

- **[build] YouTube support with one click, without Docker** (the user, 2026-12-21: "kan vi
  inte bara lägga till den som en standardplugin?"). Today YouTube needs the user to build
  and run two containers (`mbl-ytdlp`, `mbl-ytdlp-pot`) and to register the plugin with a
  token by hand. Instead, **Administration → Plugins → Enable YouTube** downloads yt-dlp and
  Deno at pinned versions (SHA-256 checked, like Piper voices and HTDemucs on the AI page),
  plus a PO-token source, and MBL runs them itself as a local extractor with a token it makes.
  Same on the Pi and Windows; an **Update** button because YouTube changes often. Still off
  until an admin turns it on (YouTube's terms forbid downloading). This is step 3 of the
  rustypipe outcome in `docs/archive/plugins-and-webdrama.md` §7 and changes its rule "MBL
  never downloads or starts yt-dlp" to "only when an admin asks". To check first: yt-dlp's
  standalone builds for Linux ARM64 and Windows, whether the bgutil PO-token provider runs
  in its script mode under Deno (no Node), and how a running server updates them safely. The
  external container stays supported.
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

- **[user]** The plugin repository's signing key is made (2026-12-22); the secret
  `MINISIGN_SECRET_KEY` must be set on GitHub, and the key file kept somewhere safe.
- **[try]** The plugins with the real services: Discord and Telegram, DuckDuckGo from the
  published repository, and the daily check that installs a newer DuckDuckGo plugin (needs the
  signing key).
- **[build]** `metadata.images` and `metadata.*` plugins behind TMDB as a second source: large,
  and worth it only when someone needs a source TMDB lacks. The matcher is built round TMDB's ids.
- **[build]** A lyrics plugin for a real source. The capability is there, but which source has
  timed lyrics and may be used this way is not looked into.
- **[build]** A `Content-Security-Policy` for the web app (found in the study; useful without
  plugins too).

- **[user]** Spotify S1 ([plan](plans/spotify.md)): playlists and karaoke lists from one's
  Spotify playlists are built, tried only against a fake. Needs the user's own Spotify app
  (client ID, Premium for its owner) and MBL over https.
- **[build]** Spotify S2: a remote for Spotify Connect (what plays, play/pause, next, volume,
  device). Spotify's rules forbid lyrics, karaoke, the visualiser and crossfade with its music.

### Library, sign-in and packaging

- **[build]** Sign-in through LDAP (Jellyfin has it through a plugin; a plugin candidate too).
- **[build]** DVR: wider transport/codec profiles, general SRT/ASS conversion,
  teletext/CEA captions, a quota for the whole archive.
- **[build]** DVR: detect and skip commercials in recordings (Plex has it; Jellyfin
  through a plugin).
- **[build]** Server packages for NAS systems (Synology, QNAP, an Unraid template, a TrueNAS
  app) and possibly macOS; today there are Linux debs/tarballs, the APT repository, the
  Windows MSI and Docker.
- **[build]** One design for the Android apps, step D0 of
  [the design plan](plans/android-design-system.md): `cargo xtask tokens` also writes
  `MblTokens.kt`, the icons exported to `design/icons/`, and a `strings.xml` exporter for
  the 22 languages, all checked in CI.
- **[build]** A server-side 3D/360° override per title for files without metadata or name
  tags (only if the Quest app's own per-device override is not enough; MBL-Android
  `docs/plans/quest-server-work.md`).

## 2. Built, not yet tried against the real thing

### Playback and devices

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
