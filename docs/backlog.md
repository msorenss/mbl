# Backlog

Refreshed 2027-01-02 for release 3.6.4. This is the one list of open work: what to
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

### Karaoke files made with AI

- **[decide]** Whisper for the words' times, for songs whose lyrics only have a time per line. Measured
  on 13 English songs on a Raspberry Pi (2026-12-29): words within 0.3 s went from 66 to 86 % for the
  median song, at 5–8 minutes a song. In 6 of the 13 a whole part went unheard. Advice: later, as a
  choice that is off from the start, after trying shorter pieces and a model made for placing known
  words. New models need the user's yes.
- **[study]** Tagalog, Cebuano and Waray: needs songs with known word times from the user.
- **[try]** **Make karaoke file** (3.6.0) with real songs and videos.
- **[try]** **Account → Files** (3.6.0) between two real servers with a real library.

### Music and sound

- **[try]** Karaoke step Y7: **Measure** beside **Mic delay** with real microphones, voices
  separated ahead of time with real YouTube videos, and the yt-dlp plugin's `cookies.txt`.
- **[try]** Karaoke rooms with several real phones and voices at once (points, voices in the
  TV's speakers, echo), and karaoke files from the real USDB.
- **[try]** The karaoke search (3.1.0) on a running server with a real USDB account: how fast USDB
  answers, and whether artist and title are guessed right when they are typed without a dash.
- **[try]** The general search in TV mode with a remote. (In the web app with the real services it works,
  2026-12-27.)
- **[try]** The karaoke view on a real Chromecast and Nest Hub (3.5.0): smooth notes, in time with the
  voice, and the text back afterwards. The receiver is published when the change reaches `main`.
- **[try]** Cast of WebTV and karaoke videos to a Nest Hub: the size. (Chromecast from the web app works,
  with text, 2026-12-27.)
- **[try]** Karaoke in another key with real songs and singers: does −3 or +3 sound right, do the
  points hold, and how long does a song take on a Raspberry Pi?
- **[try]** A real voice-only recording played over its song, in the song's key and in another (3.5.0).
- **[try]** The time of day in camera recordings (3.5.0) with a real Frigate, against the clock in the
  camera's own picture, on a real TV, and in full screen on an iPhone.
- **[try]** Downloaded and generated subtitles for a real film with an optimised copy (mended in 3.5.0).
- **[try]** Karaoke levels and several microphones at one computer with real singers, as the
  same plan describes: is Hard too strict, and does one microphone hear the other's singer?
- **[try]** Karaoke files made with AI: sing some of them. The figures are from 39 free songs with
  UltraStar files and the fast voice model only, not from USDB, and nobody has sung to a made file.
- **[try]** Music and audiobooks on a real Chromecast, Nest Hub and speaker (2.10.0).
- **[try]** The web visualiser with real music on a phone (Safari may stop music when the
  screen locks while Web Audio is in use), on a TV and in the Windows app.

### Plugins

What becomes a plugin is decided in [ADR 0009](adr/0009-what-becomes-a-plugin.md)
(2026-12-22). What is left of its order of work:

- **[user]** Keep a copy of the plugin repository's signing key (`~/mbl-plugin-signing.key` on the
  Pi) somewhere safe: without it no plugin and no YouTube update can be published.
- **[try]** The plugins with the real services: Discord and Telegram, DuckDuckGo from the
  published repository, and the daily check that installs a newer DuckDuckGo plugin (needs the
  signing key).
- **[build]** `metadata.images` and `metadata.*` plugins behind TMDB as a second source: large,
  and worth it only when someone needs a source that TMDB, TVmaze (built in for series,
  2026-12-25) and AniList lack. The matcher is built round TMDB's ids.

- **[user]** Spotify S1–S3 ([plan](plans/spotify.md)): playlists and karaoke lists from one's
  Spotify playlists, the remote for Spotify and playing in the browser are built and tried only
  against a fake. Needs the user's own Spotify app (client ID, Premium for its owner) and MBL over
  https.

### Library, sign-in and packaging

- **3.7.0: `mbl-worker` goes** (decided 2027-01-01). Remove **Pair transcode worker** and its code dialog from *Workers & nodes*, stop building the `mbl-worker` packages and take its handbook section away. Workers that are already paired keep working. Before that: conversion on a storage node tried on a real computer, and waking a storage node's computer over the network, which only `mbl-worker` can do today (`--mac`) and is to be built into the node in 3.7.0. `mbl-worker` also reaches the server from outside the home network over HTTPS; a node does not get that, Tailscale does the same (decided 2027-01-01).
- **3.7.0: several certificates at the same time** (decided 2027-01-02). MBL keeps one, so fetching Tailscale's takes the DuckDNS name out of use and the other way round. Keep one of each kind, answer each name with its own, and renew them separately.
- **3.7.0: the end of a converted film on Windows.** FFmpeg cannot replace its playlist while MBL has it open, and does not try the last time again. The last segment is then never listed and the player waits for it. Rare: MBL opens the list only when it has grown. Seen in a test that read it all the time (4 of 12 runs). Read `ffmpeg.m3u8.tmp` when FFmpeg has left.
- **3.7.0: where a file is, and what it is** (the user, 2027-01-02). The page of a film, an episode or a song shows, for each version, the computer (this server, or the storage node's name), the whole path, size, container, video and audio format, resolution and bitrate. **Delete from disk** shows the same computer and paths before anything is deleted, so that it is clear where it goes away. Paths are for administrators only.
- **3.7.0: the place in the statistics** (the user, 2027-01-02). Statistics shows the playback method, but not where. For each playback save two things, because they can differ: where the file was (this server or a storage node) and where it was converted (this server, a node, or not at all). Save the name as well as the id, so that the row still makes sense when the node is gone. Show them in the list of playbacks, and as a ranking like **Playback method**. Needs new columns in `watch_history` (migration 0078); older playbacks have no place and show "—". Administrators only, like the paths.
- **3.7.0: say how to allow Funnel** (tried 2027-01-02). When the tailnet does not allow it, the Funnel card only names `nodeAttrs`. Show the steps instead: a link to Tailscale's access controls, and one line to copy and paste right after the first `{` in its JSON editor: `"nodeAttrs": [{"target": ["autogroup:member"], "attr": ["funnel"]}],`. Same in the handbook.
- **3.7.0: automatic quality goes up again** (decided 2027-01-01) when playback has gone well for a while, without swinging back and forth. Today it only goes down. First find out what the phone and TV apps do by themselves, then give them the same.

- **[user]** Docker is on its way out (the user, 2026-12-27), so its images get no more work: `gosu` may
  drop the groups `/dev/dri` needs. Decide what happens to `packaging/docker` and its handbook page.
- **[try]** `mbl-tv` and `mbl-tv.service` from the Linux package on a Raspberry Pi without a desktop.
- **[study]** Still plain text in the database: addresses that hold a key (webhooks, channel lists, an MQTT
  broker) and what plugins store themselves (`plugin_storage`).
- **[study] A lyrics plugin for another source** (decided 2026-12-25: wait): no source with timed
  lyrics and clear terms for this use was found beside LRCLIB and Karalyr. Many free tools read
  other services' lyrics without a licence. Build it when there is a source that allows it.
- **[build]** Server packages for NAS systems (Synology, QNAP, an Unraid template, a TrueNAS
  app) and possibly macOS; today there are Linux debs/tarballs, the APT repository, the
  Windows MSI and Docker.
- **[build]** A server-side 3D/360° override per title for files without metadata or name
  tags (only if the Quest app's own per-device override is not enough; MBL-Android
  `docs/plans/quest-server-work.md`).

## 2. Built, not yet tried against the real thing

### Playback and devices

- DLNA on a real TV, amplifier and phone app. Tried on 2026-12-26 with a strict control point of
  our own, Windows' own UPnP client and FFmpeg as player: lists, paging, seeking, durations,
  covers, turning it on and off. A server whose address changes while it runs is built, not tried.
- From 3.1.0: lyrics as subtitles on a real Chromecast; the closed Windows data folder on an
  existing installation, with YouTube and SearXNG running as the service; the installer with
  the new FFmpeg pair (`packaging/windows/get-ffmpeg.ps1`).
- Karaoke recordings (3.0) with a real microphone, with and without the music, and teams on
  several phones.
- Live TV recordings (3.0) from a real channel: ad breaks found, teletext and closed captions
  read, a channel with FLAC or WebVTT saved as Matroska, the size limit on a full archive.
  Tried with made-up broadcasts only.
- 3D and 180°/360° video (2.8.0) with real files and in MBL Quest; checked on the Pi only
  with made-up files (squeeze to half, subtitles per eye).
- Watch together on two or three real devices at once (phone, TV mode, Cast) and over the
  internet (joining and catching up fixed 2026-12-22 after a test with two web players).
  Tried by the user 2026-12-29 on mobile and TV: watch together and Remote control worked. App
  versions, server and devices were not stated; the rest here is untried.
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
- Sign-in through a real LDAP directory (3.0; OpenLDAP, lldap, FreeIPA, Authentik, Active
  Directory; tested only against one of its own).
- Single sign-on with Authentik, Authelia, Kanidm, Google and Microsoft. (Keycloak and Pocket ID are
  tested: `cargo test -p mbl-server --test oidc_real -- --ignored --test-threads=1`, needs Docker.)
- 3.6.2: the Tailscale guide, sign-in and Funnel with a real account; Funnel stopped again.
- 3.6.2: a storage node on another computer (Windows installer, Pi and Linux packages), and
  converting video there, with a restart of that computer in the middle of a film.
- Friend accounts between two real servers over the internet.
- Linked servers between two real servers (the Pi and the Windows PC): pause/seek/play
  both ways, revoking the token, "Continue watching" from the other server, casting its
  titles.

### Cameras (3.2.0)

- H.265 cameras in each player, and the cameras on a real TV with a remote. (Live, events and
  recordings work in the browser with a real Frigate 0.18.3 since 2026-12-26.)
- Recordings in TV mode, and live streams with their own user name (`rtsp` in go2rtc), with a
  real Frigate (3.4.0).

### WebTV

- WebTV in TV mode on a real TV with a remote, and MP4 files with their index last from real sites.
- Cast and away-from-home playback of combined YouTube video and audio.
- A real `subtitles` plugin (YouTube subtitles through the yt-dlp extractor were tried on
  the Pi 2026-12-10).
- Built-in YouTube again only if rustypipe gets library PO tokens.

### Windows server

- **YouTube without Docker** (2026-12-23, [plan](plans/youtube-one-click.md)): on in the
  installed server (which runs as LocalSystem) since 2026-12-24 with no errors in the log. Left:
  play a video, restart the service and play again, turn it off and remove it.
- SearXNG and YouTube together in the **installed** 3.0 service (tried with a test server running as
  SYSTEM). SearXNG's real programs on Linux and the Pi.
- AI next to NVENC transcoding (W5 of the [plan](plans/windows-ai-parity.md)): frame →
  sentence time, objects per frame, 60 s of speech and GPU memory while transcoding (AI
  should pause while every encoder slot is busy).
- HDR tone mapping with the shipped FFmpeg (zscale on the processor after NVENC scaling):
  colours and speed on the RTX 4060 with an HDR10 and a Dolby Vision title, 4K → 1080p and
  4K unscaled.
- A physical transcode worker on the RTX 4060 (NVENC offload from the Pi).

### AI and quality

- **[try]** **[user]** The assistant on the Hailo-10H: changing between the scene model and a language
  model (with the pause added after Frigate restarted once), Whisper next to a language model, and
  long conversations with Qwen3. The user ended the trial on 2026-12-25; a new one needs a new yes.
- A manual accessibility pass (dialog focus, screen readers, keyboard, mobile) and a
  settings/preferences pass.
- Performance with a large library (100,000+ items: scan, browse, search, Home) on the Pi
  and on Windows; neither size has been measured.

## 3. Waiting for the user

- **[user]** Trakt and TMDB accounts against the real services (ratings, watch history,
  scrobbling; tested against fakes only). Trakt needs a Trakt app (client id and secret).
- **[user]** Live TV/DVR with a real tuner and guide.
- **[user]** NPU: a Hailo-8 (HailoRT 5.5.0 with Frigate's image runs on the Pi's Hailo-10H).
