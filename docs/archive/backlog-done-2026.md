# Finished backlog items, 2.0–2.5 and before (archived 2026-12-16)

Moved here from [docs/backlog.md](../backlog.md) when it was refreshed after release 2.9.0.
Details per release are in [CHANGELOG.md](../../CHANGELOG.md).

## Tried by the user 2026-12-10

The statistics page with real plays, AI without an NPU on Windows, an MSI upgrade, Cast ABR
and 1080p from the GPU server, MDBList, YouTube subtitles (Pi), the plugin repository on
Pages and OMDb, IMDb episode ratings, X-Ray / sleep timer / clips, the Cast matrix, the
assistant (cloud and Claude Code), Piper on the Pi, TV mode in Chromium.

## Done since 2.0.0

Details per release are in [CHANGELOG.md](../../CHANGELOG.md); items still to try on real
devices stay in the lists above.

- **2.6.0** (2026-12-13): single sign-on with OpenID Connect.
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
