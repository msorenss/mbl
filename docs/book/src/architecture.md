# Architecture

MBL is one server program and a web app that is built into it. The code is a Cargo workspace of 31 crates, each with one job.

## Workspace Layout

```
mbl/
├── crates/
│   ├── mbl-server/       # The server program: configuration, start, web app, scheduled work
│   ├── mbl-api/          # HTTP routes, WebSockets, the OpenAPI document, Jellyfin and Subsonic APIs
│   ├── mbl-mcp/          # Model Context Protocol server: tools, OAuth, audit log
│   ├── mbl-service/      # The rules: libraries, accounts, playback, karaoke, live TV, AI, integrations
│   ├── mbl-db/           # SQLite: migrations and queries
│   ├── mbl-core/         # Shared types, IDs and errors
│   ├── mbl-auth/         # Argon2id passwords, sessions, API tokens, TOTP
│   ├── mbl-jobs/         # Background job queue that survives restarts
│   ├── mbl-parser/       # Reads titles, seasons and episodes from file names
│   ├── mbl-scanner/      # Walks and watches the library folders
│   ├── mbl-probe/        # What a media file contains (ffprobe)
│   ├── mbl-metadata/     # TMDB, TVmaze, AniList, MusicBrainz, OpenSubtitles, NFO files
│   ├── mbl-images/       # Fetches, resizes and caches artwork
│   ├── mbl-books/        # EPUB, CBZ and PDF
│   ├── mbl-playback/     # Device profiles; decides between direct play, remux and transcoding
│   ├── mbl-stream/       # Sends files and HLS streams
│   ├── mbl-transcode/    # Builds and runs FFmpeg pipelines
│   ├── mbl-hwaccel/      # Finds graphics cards, video encoders and NPUs
│   ├── mbl-analysis/     # Loudness, speech, intros, seek previews, melody, ad breaks
│   ├── mbl-ai/           # Scene descriptions, objects, speech and voice separation
│   ├── mbl-agent/        # Language model providers for the assistant
│   ├── mbl-hailo/        # Models on a Hailo NPU
│   ├── mbl-plugins/      # Runs WASM and external plugins
│   ├── mbl-remote/       # Tailscale, network classes, DLNA, MQTT, bandwidth
│   ├── mbl-platform/     # Differences between operating systems
│   ├── mbl-ui-kit/       # Design tokens for native programs
│   ├── mbl-cli/          # Command-line helper, for example MCP over stdio
│   ├── mbl-tray/         # Icon in the notification area
│   ├── mbl-tv/           # Opens TV mode full screen in a browser
│   ├── mbl-worker/       # Converts video on another computer
│   └── mbl-node/         # Shares a library from another computer
├── web/                  # The web app: SolidJS, Kobalte, TanStack Query, hls.js, Biome
├── design/               # Design tokens, icons and texts shared with the native apps
├── plugins/              # Plugins and their signed repository
├── packaging/            # systemd, Debian, Windows MSI, Docker, Raspberry Pi image
└── fuzz/                 # Fuzzing targets
```

The apps for Android, Android TV, Meta Quest and Windows are in a repository of their own and use the same HTTP API as the web app.

## How big is MBL?

About **286,000 lines** on 26 December 2026: 216,000 lines of program and 70,000 lines of tests. Empty lines are not counted, comments are.

| Part | Lines | Share |
|---|---:|---:|
| Server and its helper programs (Rust) | 142,000 | 50 % |
| Web app (TypeScript and CSS) | 70,000 | 24 % |
| Scripts and database definitions | 4,000 | 1 % |
| Tests for the server | 50,000 | 18 % |
| Tests for the web app | 20,000 | 7 % |

Not in those figures: 85,000 lines of translations, 34,000 lines of API types that are generated, 15,000 lines of documentation, other people's code, and the apps, which are in their own repository.

What takes the most space in the Rust code:

| Area | Lines |
|---|---:|
| The rules in `mbl-service`: library and karaoke, add-ons and WebTV, AI, playback, integrations, accounts, live TV, cameras | 55,000 |
| HTTP routes, with the Jellyfin and Subsonic APIs (`mbl-api`) | 19,000 |
| Database queries (`mbl-db`) | 15,000 |
| Video and sound: FFmpeg, graphics cards, streaming, analysis (six crates) | 11,000 |
| Tools for AI agents (`mbl-mcp`) | 9,000 |
| AI models and the Hailo NPU (three crates) | 6,000 |
| Everything else | 26,000 |

`scripts/count-lines.py` in the repository counts again.

## How a request travels

Routes (`mbl-api`) and MCP tools (`mbl-mcp`) only translate: they call `mbl-service`, which checks who is asking and what that person may see, and reads and writes through `mbl-db`. That way a new route cannot forget the access rules.

FFmpeg always runs as a separate process, so a damaged media file cannot take the server down with it.

## Data Storage

- **One SQLite database** in WAL mode, with one writer and several readers. There is no database server to install.
- **Migrations** run by themselves at start. A migration that has been released is never changed.
- **Foreign keys** remove what belongs to a title or library when it is deleted.
- **Search** uses SQLite's full-text index (FTS5).
- **Your media files are read, not changed.** MBL writes next to them (a karaoke file, subtitles) or deletes them only when someone with the right to do so asks for it.

Decisions and the reasons for them are in the [architecture decision records](https://github.com/msorenss/mbl/tree/main/docs/adr).
