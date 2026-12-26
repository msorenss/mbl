# Media Box Lounge (MBL)

MBL is an open-source, Plex-inspired media center built in Rust. It is designed around the Raspberry Pi 5, but it also runs well on Windows and Linux desktops and fully leverages Intel and NVIDIA GPU acceleration. The stack is AI-native and ships with a built-in Model Context Protocol (MCP) server.

- Product plan: [PLAN.md](PLAN.md)
- Implementation roadmap: [IMPLEMENTATION.md](IMPLEMENTATION.md)
- Architecture decisions: [docs/adr](docs/adr)
- Documentation site: [docs/book](docs/book)
- Release notes: [CHANGELOG.md](CHANGELOG.md)

## Why MBL

MBL aims to combine the reliability of a self-hosted home media stack with the flexibility of modern streaming, AI-assisted discovery, distributed transcoding, live TV, remote access, and media intelligence.

Key capabilities include:

- Unified library scanning and metadata enrichment
- Direct play and adaptive HLS/fMP4 streaming
- Hardware-accelerated transcoding for Pi, Intel, and NVIDIA
- Local-first remote access with Tailscale-aware networking
- Live TV, DVR, virtual channels, and plugin-based streaming sources
- The home's cameras from Frigate: live, events and recordings, for the accounts you choose
- AI-powered scene search, tagging, recaps, and watch-companion features
- Web UI plus MCP tooling for automation and admin workflows

## Status

Current release: v3.2.0

3.2.0 shows the home's cameras from Frigate, live and recorded, in the web app and TV mode for the accounts an administrator chooses. WebTV's results have pictures, length and channel and can be saved, WebTV has a screen in TV mode, each library remembers its sorting, and you choose the page MBL opens on. WebTV's searches and addresses are no longer in the log. 3.1.0 gives karaoke one search with a choice of where to look (the song book, USDB, songs with lyrics or YouTube), open to everyone who may use WebTV, and puts any song found in a karaoke list. USDB's karaoke files can be fetched by themselves, and the voice can be taken out of a song in seconds with a fast model. A Hailo board is easier to set up and runs the assistant without Hailo-Ollama (an experiment on the Hailo-10H), series get data from TVmaze where TMDB lacks it, and on Windows MBL's data folder is closed to the computer's other accounts. YouTube's own search needs version 0.6.0 of the yt-dlp plugin when it runs in Docker (rebuild its container). 3.0.0 lets people sign in with their name and password from an LDAP directory or Active Directory, skips ads in Live TV recordings, turns their teletext and closed captions into subtitles and keeps the archive within a size you choose. Karaoke gets teams, recordings to keep or share, and a screen of its own in TV mode, and the players can fill the black around a video with ambient light. SearXNG for WebTV's search now runs without Docker, like YouTube, and in the Windows service both run with few rights. The web app refuses scripts that are not MBL's own. 2.14.0 gives karaoke a page of its own in the menu, with the song book, lists, history, top lists and rooms to join or open, and turns YouTube on without Docker, from the Plugins page. 2.13.1 counts what is played in WebTV, YouTube too, on the statistics page, lets an account play four WebTV videos at once instead of two and says so when there is no room, and answers lists over MCP in the form that clients require. 2.13.0 makes karaoke on YouTube fit better: the words and notes find their place in the video by themselves, instrumental versions of a song can be found and sung, videos can get their voice separated ahead of time, and MBL says why a video does not play. It also connects to Spotify (optional, off until an administrator sets it up): playlists and karaoke lists of MBL's own music made from your Spotify playlists, a remote for what Spotify plays, and Spotify's own player in the browser. The new YouTube features need version 0.5.0 of the yt-dlp plugin; **Administration → Plugins** shows how to update it. 2.12.1 fixes karaoke in WebTV: the notes and words fit the video, the backing track no longer repeats itself, full screen keeps the lyrics, and closing a video returns to the list it came from. YouTube videos start more reliably with version 0.4.0 of the yt-dlp plugin (rebuild its container). 2.12.0 gives WebTV a Karaoke tab: a song book of every song that can be sung and where its notes come from, karaoke lists for an evening, a song queue in the karaoke room filled from the phones, history and top lists, and (for admins) USDB's own lists; search results show what MBL already has for each video. Plugins can now keep data between calls, run on a schedule, send notices to Discord and Telegram, bring lyrics and act as search engines, and MBL's plugin repository is signed. 2.11.0 brings karaoke to YouTube videos in WebTV: lyrics over the video, singing for points, karaoke rooms and high scores, UltraStar files from USDB found by the video they were made for, and (when an admin turns it on) the singer taken out of a video with AI voice separation. A setup guide in the app starts SearXNG search and the YouTube plugin, and a database now moves between the Windows and Linux builds. 2.10.1 lets an admin upload an UltraStar file of their own and move a track's lyrics earlier or later, shows the visualiser in the WebTV and Live TV players, and fixes karaoke buttons that could not be clicked. 2.10.0 makes music a first-class part of MBL: album and artist pages with covers, pictures and biographies from MusicBrainz, lyrics while music plays (also online), and a full karaoke: UltraStar files (also from USDB), points for the right notes, rooms where phones join by QR code to follow, sing and send their voices to the TV, high scores, and the singer taken out of any song with AI voice separation (HTDemucs). Music and audiobooks can be cast with their covers, also to speakers without a screen. 2.9.0 adds a music visualiser to the web player and TV mode: rings, bars or a sound wave that move with the music behind the title. 2.8.0 recognises 3D (side by side or over-under) and 180°/360° video from the file or its name, shows it on the title page and tells headset players such as MBL Quest how to show it; converted 3D keeps each eye in its half, with subtitles in each eye. 2.7.0 makes jumps in converted streams start again sooner (about 2 s instead of 4–8 s on a Raspberry Pi 5), lets players watching together land in step after a jump, and adds a built-in playback profile for MBL Quest on Meta Quest headsets. 2.6.1 closes a hole in the Subsonic API (any token signed in as any user; Subsonic apps now sign in with the password and see only what the account may see), fixes book files that could break reading or stall a scan, and cleans up the code behind the scenes after a code-quality audit. 2.6.0 adds single sign-on with OpenID Connect: people sign in with Authentik, Authelia, Keycloak, Pocket ID, Kanidm, Google, Microsoft or another provider, link it to their account, or join from an invitation (the handbook walks through each provider). 2.5.0 lets friends with their own MBL server open yours signed in, without a password there, and can make MBL reachable from the internet through Tailscale Funnel with one switch (no port forward, also behind CGNAT). 2.4.1 made MBL's players show up in Home Assistant as devices with controls, and counts requests through an unlisted reverse proxy as coming from the internet. 2.4.0 added watching together in step on several devices, audiobook and book/comic libraries with a reader in the browser, music radio and mixes from sonic analysis with crossfade, and makes automatic quality step down when playback keeps stopping (also on Chromecast). 2.3.1 fixes QR sign-in over HTTPS, closes the security findings of a code audit (addresses behind a reverse proxy, pairing codes, the Hailo bridge, the TMDB key) and logs why playback failed. 2.3.0 lets apps made for Jellyfin (Infuse, Swiftfin, Findroid, Streamyfin …) use MBL as their server, adds a statistics page (what was watched, by whom, on which devices, direct play or transcode), theme songs and backdrop videos on title pages, alternative episode orders from TMDB and anime metadata from AniList. 2.2.1 showed cast photos served by MBL, made 720p and 1080p downloads about a quarter of their old size, and fixed pictures after a QR sign-in. 2.2.0 added a tray icon and Start menu entry on Linux and Windows that shows whether MBL is running and opens it, and let you send pictures to the assistant (from the web app and the Android app). 2.1.0 reorganised the web app: an admin overview, admin pages by subject (AI, network, hardware, Live TV), settings in groups, a calmer look with switches, phone-friendly tables and WCAG AA contrast, and more in the player's statistics (frame rate, bitrate, source and output). 2.0.0 synced watch history with Trakt (both ways, with scrobbling) and ratings with your TMDB account, sent history and ratings to MDBList and kept IMDb ratings for every episode. Plugins could give subtitles and ratings and MBL's own plugins came from the built-in catalogue; Raspberry Pi OS, Debian and Ubuntu got a signed APT repository, and the player gained X-Ray, a sleep timer and clips. 1.14.1 fixed AI on Windows: an AI log on the Hardware page, Ollama's own error when a scene description fails, whisper.cpp installs again and Ollama on the same computer is recognised by name. 1.14.0 added smart collections and playlists that fill themselves from rules, virtual channels built from your libraries that play from title to title like a broadcast, and subtitles written by Whisper from the film's speech. WebTV reads long YouTube playlists to the end, sends the headers plugins ask for, lets you pick the region for "Available on" and shows your online series on Home. 1.13.0 brought AI without a Hailo NPU on Windows and PCs. See [CHANGELOG.md](CHANGELOG.md) for the release summary and [docs/book](docs/book) for operational documentation.

## Install

**Raspberry Pi OS (64-bit), Debian and Ubuntu** (`arm64`, `amd64`): add MBL's signed APT repository once, then install and update MBL like any other package.

```sh
curl -fsSL https://msorenss.github.io/mbl/apt/mbl-archive-keyring.gpg \
  | sudo tee /usr/share/keyrings/mbl-archive-keyring.gpg > /dev/null
curl -fsSL https://msorenss.github.io/mbl/apt/mbl.list \
  | sudo tee /etc/apt/sources.list.d/mbl.list > /dev/null
sudo apt update
sudo apt install mbl          # updates later with: sudo apt update && sudo apt upgrade
```

Then open `http://<the computer's name or address>:8420`. The transcode worker and storage node are `mbl-worker` and `mbl-node`. **Windows**: the MSI or ZIP from the [latest release](https://github.com/msorenss/mbl/releases/latest). Downloaded `.deb` files and Docker: see the [installation chapters](docs/book/src/installation/).

## Quick start (development)

Requirements:

- Rust toolchain (managed via `rust-toolchain.toml` and `rustup`)
- [`just`](https://github.com/casey/just)
- `cargo-nextest`
- `cargo-deny`
- `sqlx-cli`
- FFmpeg 6.1+

```sh
just check           # format, clippy, and test suite
just dev             # run the server on http://localhost:8420
just gen-media --quick  # generate the synthetic test library in test-media/out
```

## Repository layout

```text
.
├── crates/            # Rust crates for server, media stack, AI, workers, and plugins
├── docs/              # OpenAPI schema, ADRs, benchmarks, book, and protocol docs
├── evals/             # MCP evaluation scenarios
├── fuzz/              # Fuzz targets and fuzz harnesses
├── packaging/         # Docker, systemd, Pi, and Windows packaging
├── web/               # SolidJS web client
├── AGENTS.md          # Agent handoff and environment notes
├── IMPLEMENTATION.md  # Milestone roadmap and acceptance criteria
├── PLAN.md           # Product and architecture plan
├── README.md          # Project overview and local developer quickstart
├── Cargo.toml         # Workspace configuration
├── justfile           # Common commands for development and verification
└── LICENSE            # AGPL-3.0-or-later
```

## Documentation

- [PLAN.md](PLAN.md) — overall product and architecture plan
- [IMPLEMENTATION.md](IMPLEMENTATION.md) — milestone checklist and execution log
- [docs/book](docs/book) — end-user and operator documentation
- [docs/openapi.json](docs/openapi.json) — generated OpenAPI 3.1 schema
- [docs/worker-protocol.md](docs/worker-protocol.md) — distributed worker protocol specification
- [docs/threat-model.md](docs/threat-model.md) — security model and threat analysis

## Content and third-party services

MBL is software for playing media you have the right to use. It comes with no films, music, videos, lyrics or karaoke files.

- WebTV, lyrics and karaoke can fetch from sites run by others: web search through your own SearXNG, YouTube through the optional yt-dlp plugin, lyrics from LRCLIB and Karalyr, and UltraStar files from USDB with your own account. Your own server fetches what you play or ask for; nothing goes through the MBL project.
- The yt-dlp plugin is optional and not part of MBL's packages. It is added only when an admin chooses to set it up.
- You are responsible for following the terms of the sites you use and the copyright law where you live. Do not use MBL to share content you have no right to share.
- MBL is provided as is, without warranty; see the license.

## License

The server is licensed under AGPL-3.0-or-later; see [LICENSE](LICENSE).

Client SDKs and associated reuse components are covered under MIT; see [LICENSES/MIT.txt](LICENSES/MIT.txt).
