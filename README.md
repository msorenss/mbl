# MBL – Media Box Lounge

**Your films, series and music at home, and a karaoke night when friends come over.**

MBL is a free, open-source media server that you run yourself, on a Raspberry Pi 5, a Linux computer or a Windows PC. Everyone at home gets their own account, and it all opens in a web browser, on the TV too.

![Karaoke on a TV with the words, the notes and a room code, and a phone singing along](docs/images/karaoke.png)

*The films and the song in the pictures are made up, and the singers are simulated.*

## Karaoke night

1. Play a song on the TV and open a karaoke room.
2. Everyone scans the QR code with their phone. Guests need no account if you allow them.
3. Sing. The phone listens to the pitch and gives points; the TV shows the words, the notes and who is leading.

There are teams, a queue, high scores and recordings to keep. MBL reads UltraStar files, and it can take the singer out of the songs in your own library, on your own computer.

Phone browsers only allow the microphone over HTTPS, so set that up before the guests arrive: [HTTPS in MBL](docs/book/src/tls-certificates.md).

## And the rest of the week

![The start page in TV mode, with films to continue and films recently added](docs/images/tv-mode.png)

- **Films and series:** posters and descriptions, resume where you stopped, skip the intro, subtitles, Chromecast, and watching together on several devices.
- **Music, audiobooks and books:** albums and artists, lyrics, radio and mixes, and a reader for books and comics.
- **TV mode:** a big-screen view for the web browser, made for a remote or the arrow keys. [More](docs/book/src/tv-mode.md)
- **Cameras:** see your Frigate cameras live and look back at events. [More](docs/book/src/cameras.md)
- **Live TV:** a guide, recordings and channels of your own, with a tuner or a playlist. [More](docs/book/src/live-tv-dvr.md)
- **For the whole home:** accounts, child profiles with an age limit, invitations, and access from outside through Tailscale.
- **For those who tinker:** Home Assistant, a REST API, plugins, single sign-on, extra computers that convert video, and an MCP server for AI agents.

### Apps on the way

![The Android TV app's start page, and the Android phone app in a karaoke room](docs/images/android-apps.png)

Apps for Android phones, Android TV, Meta Quest and Windows are being tested. They cannot be downloaded publicly yet; the Android apps will come through Google Play. The picture shows test version 0.6.0 for Android.

Already have Jellyfin or Plex? Keep it. MBL can read the same folders, so you can try both side by side.

## Install

**Raspberry Pi OS (64-bit), Debian and Ubuntu** (`arm64`, `amd64`): add MBL's signed package repository once, then install and update it like any other package.

```sh
curl -fsSL https://msorenss.github.io/mbl/apt/mbl-archive-keyring.gpg \
  | sudo tee /usr/share/keyrings/mbl-archive-keyring.gpg > /dev/null
curl -fsSL https://msorenss.github.io/mbl/apt/mbl.list \
  | sudo tee /etc/apt/sources.list.d/mbl.list > /dev/null
sudo apt update
sudo apt install mbl          # updates later with: sudo apt update && sudo apt upgrade
```

Then open `http://<the computer's name or address>:8420` and follow the setup.

**Windows:** the MSI installer from the [latest release](https://github.com/msorenss/mbl/releases/latest).

**Docker:** there is a `Dockerfile`, but no ready-made image yet, so you build it yourself. See [Docker](docs/book/src/installation/docker.md).

Next: the [quick start](docs/book/src/quickstart.md) and the [whole handbook](https://msorenss.github.io/mbl/handbook/).

## Good to know first

- MBL is young: the first release came in October 2026, and new ones come often. Keep your own copies of what matters; MBL also makes [backups](docs/book/src/backups.md) of its database.
- MBL is AI-assisted: much of the code and the documentation is written with the help of AI tools. The tests run on every change, on Linux and Windows.
- The web app is the way in today, on phones, computers and TVs with a modern browser. The apps are still being tested.
- MBL can answer apps made for Jellyfin, such as Findroid and Swiftfin, once you turn that on, but none of them has been tried against a real MBL server. [Which apps](docs/book/src/jellyfin-apps.md)
- A Raspberry Pi 5 has no video encoder. Films your device can play are sent as they are; a conversion to 1080p takes about all the Pi can give. An Intel or NVIDIA graphics chip handles more.
- For access from outside, use Tailscale rather than an open port. [Remote access](docs/book/src/remote-access.md)

## Status

Current release: v3.6.4

3.6.4 keeps films from a storage node playing on a slow connection, and lets the node take out the subtitles inside them. 3.6.3 puts folders on storage nodes in the library of your choice, lets a node that converts video read its own films from disk, and starts films at a quality the connection to the node can carry. 3.6.2 adds storage nodes that need no terminal and can convert video too, leads through Tailscale, makes email easy to set up and closes a hole in its reset links. 3.6.1 puts the words where a video's voice sings them, starts the notes on time, and separates voices on the graphics card in Windows. 3.6.0 takes karaoke files, lyrics, subtitles and recordings along to another server, makes a karaoke file for a song when asked, and makes such files better. 3.5.0 shows the karaoke notes on a Chromecast and the time of day in camera recordings, plays a recorded voice over its song in the right key, and can try to make karaoke files with AI. 3.4.0 searches karaoke and WebTV from the general search, plays karaoke in another key, shows camera recordings in TV mode and encrypts the stored passwords and keys. 3.3.0 adds karaoke levels, a choice of microphone and several microphones at one computer, and encrypts two-factor secrets in the database. 3.2.1 mends DLNA, uses the graphics card from the start and corrects large library pages. 3.2.0 adds cameras from Frigate, saved WebTV videos, a WebTV screen in TV mode, and a choice of start page. Every release is described in [CHANGELOG.md](CHANGELOG.md).

## Help and contributing

- **Questions and ideas:** [Discussions](https://github.com/msorenss/mbl/discussions)
- **Something is wrong:** [report it](https://github.com/msorenss/mbl/issues/new/choose). Logs can hold search words and addresses, so read them before you paste them.
- **A security problem:** [report it privately](SECURITY.md)

Want to help? Start with [CONTRIBUTING.md](CONTRIBUTING.md). You can also support the project on [Patreon](https://www.patreon.com/c/Msorenss).

<details>
<summary><strong>Build it yourself</strong></summary>

MBL is written in Rust, with a web app in SolidJS. How big it is and what takes up the code is in the
[handbook](docs/book/src/architecture.md#how-big-is-mbl).

Requirements:

- Rust toolchain (managed via `rust-toolchain.toml` and `rustup`)
- [`just`](https://github.com/casey/just)
- `cargo-nextest`
- `cargo-deny`
- `sqlx-cli`
- FFmpeg (MBL is developed with version 7)

```sh
just check           # format, clippy, and test suite
just dev             # run the server on http://localhost:8420
just gen-media --quick  # generate the synthetic test library in test-media/out
```

### Repository layout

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

### Documents

- [docs/book](docs/book) — the handbook's source
- [docs/openapi.json](docs/openapi.json) — the REST API (OpenAPI 3.1)
- [docs/adr](docs/adr) — architecture decisions
- [docs/threat-model.md](docs/threat-model.md) — security model
- [docs/worker-protocol.md](docs/worker-protocol.md) — how extra computers take part
- [PLAN.md](PLAN.md) and [IMPLEMENTATION.md](IMPLEMENTATION.md) — the original plan and its milestones

</details>

## Content and third-party services

MBL is software for playing media you have the right to use. It comes with no films, music, videos, lyrics or karaoke files.

- WebTV, lyrics and karaoke can fetch from sites run by others: web search through your own SearXNG, YouTube through the optional yt-dlp plugin, lyrics from LRCLIB and Karalyr, and UltraStar files from USDB with your own account. Your own server fetches what you play or ask for; nothing goes through the MBL project.
- The yt-dlp plugin is optional and not part of MBL's packages. It is added only when an admin chooses to set it up.
- You are responsible for following the terms of the sites you use and the copyright law where you live. Do not use MBL to share content you have no right to share.
- MBL is provided as is, without warranty; see the license.

## License

The server is licensed under AGPL-3.0-or-later; see [LICENSE](LICENSE).

Client SDKs and associated reuse components are covered under MIT; see [LICENSES/MIT.txt](LICENSES/MIT.txt).
