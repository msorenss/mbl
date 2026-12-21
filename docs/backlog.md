# Backlog

Refreshed 2026-12-16 after release 2.9.0. This is the one list of open work: what to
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

- **[build] A visualiser for every player, not only music** (the user, 2026-12-16). The web
  visualiser (2.9.0, `components/player/MusicVisualizer.tsx`, `utils/visualizer.ts`,
  `utils/audioGraph.ts`) draws only in the music player's audio view. Make it one layer any
  player can use:
  - WebTV (`OnlinePlayer`): YouTube and other online sources, for music videos and audio-only
    streams. Web Audio only hears sources it may read: streams MBL relays (combined YouTube
    HLS, online HLS) work; a direct cross-origin MP4 without CORS gives silence, so the
    visualiser must then stay off (or the stream go through the relay).
  - Live TV radio and audiobooks.
  - For video, an optional ambient mode: a soft glow round the picture or in the black bars,
    driven by the sound (and perhaps the picture's edge colours), off by default.
  - The same choice everywhere (one setting), TV mode included.
  - Native apps: phone, TV and the Quest music room are planned in MBL-Android
    `docs/plans/music-visualizer.md` (MBL-Android#20).
- **[build] Karaoke mode** (the user, 2026-12-16). MBL already reads synced lyrics (`.lrc`
  sidecars and embedded tags, `catalog/lyrics.rs`; the player's `LyricsPanel`). A karaoke
  mode would add:
  - a full-screen lyrics view with large lines, the current line lit word by word when the
    file has word times (enhanced LRC `<mm:ss.xx>`), otherwise line by line; the next line
    shown below; works with the remote in TV mode and on Cast as a receiver view;
  - quieter vocals: first a quick phase-cancelling "vocal cut" in the shared audio graph (the
    centre of a stereo mix; works on many studio mixes, not on mono or wide vocals), later
    real stem separation on the server (an ONNX model through `mbl-ai`, on a GPU or the
    Windows server, cached per track; far too slow for the Pi's CPU), with a vocal level
    slider;
  - lyrics for tracks without any: an online lyrics source (for example LRCLIB, free and
    synced) — a candidate for a plugin, see the study below;
  - **phones as microphones** (the user, 2026-12-16): karaoke runs on the TV (TV mode, the
    Pi's `cage` kiosk or a Cast receiver) and each singer uses their own phone as the mic,
    like a party game. A phone joins the TV's karaoke room by scanning a QR code on the TV
    (the Quick Connect / Watch together pattern: room code, signed-in or guest join like
    movie night), opens a page with a big **Sing** button, the lyrics and a volume, and sends
    its microphone to the TV:
    - transport: WebRTC audio (Opus, about 100–200 ms on a home network), with MBL's server
      only passing the offers/answers over the existing WebSocket; the TV's browser mixes
      every phone into the shared audio graph next to the music, with a gain and a light
      reverb per singer. A plain WebSocket PCM stream is the fallback, with more delay;
    - several singers at once (duets), each with a name and a colour on the TV;
    - phones need a secure page for the microphone (`getUserMedia` only works over HTTPS or
      on localhost), so the room link uses the server's HTTPS address (local CA, Let's
      Encrypt or Tailscale) and the page says so when it cannot;
    - echo: the TV's speakers reach the phone's mic; use the browser's echo cancellation and
      noise suppression on the phone, keep the mic close, and mute a phone that is not
      singing (push to sing);
    - **any device in the session can be a mic** (the user, 2026-12-16): a phone, a tablet,
      a laptop, the MBL-Android app (native audio, lower delay) or MBL Quest (the headset's
      own mic is close to the mouth, so little echo; in the headset the singer sees the
      lyrics on a stage or, in passthrough, the real room and TV);
    - **karaoke battle:** singers or teams take turns or sing the same song, the TV shows
      each singer's pitch line and a live score, and a winner at the end. Scoring needs the
      song's melody: from UltraStar `.txt` files (notes and syllables, a common karaoke
      format; a library could hold them next to the audio) or from the vocal stem's pitch.
      To be fair, each device's delay is measured when it joins (a click played on the TV
      and heard by its mic) and taken off before scoring, and levels are normalised so a
      loud phone does not win;
    - not over the internet in the first version (the delay is too long to sing in time);
  - later: a score per singer (pitch from the mic against the vocal stem), recordings to
    keep or share.
- **[build] Karaoke on YouTube videos** (the user, 2026-12-20): the karaoke logic (lyrics,
  pitch bars, scores, rooms, follow mode, USDB, timing, voice separation) for videos played
  through the yt-dlp plugin. Plan K7 in `docs/plans/karaoke.md` (Y1–Y5, about a week and a
  half for the web). First check whether USDB files name the YouTube video in `#VIDEO`.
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
- **[study] What should move out of MBL into plugins** that can be updated apart from MBL
  releases (the user, 2026-12-16). Write it up as an ADR with a list ordered by gain and
  effort. Today plugins (WASM through Extism, or external over HTTP; ABI 1) have 12
  capabilities: metadata (movie, series, episode, person, ratings, images), `subtitles`,
  `online.search`, `online.resolve`, `channel.feed`, `notify`, `task`; MBL's own
  repository has YouTube channels, the yt-dlp extractor and OMDb ratings. Questions:
  - Which built-in parts change because the outside world changes, and so break between
    releases? Candidates: WebTV search providers (Brave, DuckDuckGo, SearXNG, Mwmbl) and
    site adapters; metadata and ratings sources (AniList, MDBList, Trakt, TMDB account
    sync, IMDb datasets; AniDB as a new one); OpenSubtitles; lyrics sources (for karaoke);
    the Arr links (Radarr, Sonarr, Lidarr); Home Assistant MQTT, webhooks and push.
  - Which must stay in MBL (sign-in, playback decisions, the database, anything that holds
    a secret the plugin should not see), and what a plugin may not do.
  - Which new capabilities that needs (`lyrics`, `requests` for Arr, `sync` for watch
    history and ratings, `notify` extended), and whether plugins need their own settings
    pages, schedules and secrets storage (some of it exists: settings schemas, secrets
    shown as `<set>`).
  - Plugins in the web app: visualiser styles, a karaoke theme, a page of its own. There is
    no way for a plugin to add web UI today; that needs a design for safe loading
    (sandboxed iframes or web components with a fixed API) and review.
  - Cost: plugin calls are slower than built-in code, and a WASM plugin cannot use FFmpeg or
    the NPU; versioning and support of the ABI; the catalogue and its signing.
- **[build]** More plugins in the catalogue (after the study): AniDB, site adapters for
  WebTV, lyrics.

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
  internet.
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
