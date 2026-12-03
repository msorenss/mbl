> **Archived 2026-12-03.** Kept as history; open items moved to [the backlog](../backlog.md).

# Plan: a real plugin system and WebDrama that finds episodes

The user asked for this on 2026-11-30. There are two goals:

1. WebDrama should actually find episodes. Today it mostly finds articles.
2. MBL should get a real, documented plugin system, so that plugins can be
   written the way they are for Jellyfin.

Status: P0–P4 are done (2026-12-01). P4: SearXNG on the server (`packaging/searxng`, search provider **Automatic**), sharper web search for seasons (episode numbers from hit titles, info sites skipped), **Available on** from TMDB watch providers, the plugin `se.mbl.youtube-official` (`plugins/youtube-official`, episodes open on YouTube), the test list `docs/audits/webtv-test-list.json` and `scripts/webtv-measure.py`. The user's decision 2026-12-01: links now, an external yt-dlp plugin next so official YouTube episodes play in MBL. P5 (started 2026-12-01): manifest `extracts` (sites a plugin's `online.resolve` turns into streams, approved by the admin), links on such sites become playable in the season list and `play_episode` asks the extractor; `plugins/ytdlp-extractor` (external, Python + yt-dlp in a container the user runs). Measurement before P5: `docs/audits/2026-12-01-webtv-p4.md`. P3: WebTV **By series** picks the show on TMDB and asks the built-in web search (`mbl.generic-web`) and every `online.search` plugin in parallel for the season, mapping their episodes onto TMDB's numbering; Play verifies the source as before and the next episode follows. P4 (site adapters, SearXNG on the Pi, the measured test list) is next; the Home row and request headers for streams are not done. Earlier phases: the protocol (`mbl-core::plugin_api`), runtime (`crates/mbl-plugins`), installation and admin (**Administration → Plugins**). Guides: `docs/book/src/plugins.md`, `docs/book/src/online-discovery.md`. The user's decisions (2026-11-30) are in §6.

## 1. What exists today (audit)

### Plugins

- `mbl-core::plugins` has a `PluginManifest` with an id, a name and capabilities.
  The capabilities are `LiveTvChannel`, `MediaScraper` and `AudioSource`.
- `mbl-service::PluginService` hard-codes three manifests: YouTube (demo),
  Spotify (demo) and WebDrama.
  - Feeds are a `match plugin_id` in the code.
  - The settings are a JSON blob in `plugin_configs`, and only WebDrama's
    settings are validated.
- No code can be loaded from outside. There is no plugin API, no installation,
  no versioning and no documentation for plugin authors.
- So "plugins" today are built-in features with an on/off switch.

### WebDrama

These parts work:

- Searching Mwmbl or a SearXNG instance.
- A bounded fetch of public pages, with SSRF protection.
- Episode lists from JSON-LD.
- A single HTML `<video>` element.
- Checking a sample with FFprobe/FFmpeg.
- A bounded HLS VOD relay.
- History and resume per user.

The audit of 2026-10-30 (`docs/audits/2026-10-30-doctor-x.md`) showed why
episodes are not found:

1. **The search index.** Mwmbl's index is small. It returns reviews and news,
   not watch pages. SearXNG is better, but there is no instance by default.
2. **Players are built by JavaScript.** Almost every real streaming site builds
   its player with JS or iframes, and MBL executes no JS. That leaves
   "Website found", not a playable source.
3. **No site adapters.** Each site needs its own logic for "series → season →
   episode → stream". Today there is only the generic JSON-LD/HTML path.
4. **The search starts from the wrong end.** It searches free text for the
   title instead of starting from the series' known episode list (TMDB) and
   looking for a source per episode.
5. **No continuation.** There is no automatic next episode, no Cast and no
   subtitles from the sites.

## 2. Plugin architecture

### Jellyfin plugins cannot be run as they are

Jellyfin plugins are .NET DLLs that run inside Jellyfin's process. They use
Jellyfin's internal C# interfaces, such as `IRemoteMetadataProvider`,
`IChannel` and `IScheduledTask`.

Running them in MBL would mean hosting .NET together with a copy of Jellyfin's
whole internal API. That is not realistic, and it would break whenever Jellyfin
changes.

What we can do is take over the **concepts and the experience**:

- a repository URL with a list of plugins;
- install, update and uninstall from the admin view;
- one settings page per plugin;
- the same kinds of extension points.

Popular Jellyfin plugins can then be ported, or written anew against MBL's API.

### Proposal: two kinds of plugins with the same protocol

| Kind | How it runs | Suitable for |
|---|---|---|
| **WASM plugin** (recommended as the main kind) | A `.wasm` file run in the process with [Extism](https://extism.org/), on top of wasmtime. It is sandboxed: no file system, and network only through MBL's host function `http_request`, with the same SSRF protection, rate limits and allowlist of hosts the plugin declares. Memory and time limits per call. | Metadata sources, site adapters for WebDrama, subtitle sources, notifications. Plugins can be written in Rust, Go, JS (via QuickJS), Python (extism-py), C# (.NET WASI), AssemblyScript and more. |
| **External plugin** | A separate program or service that MBL talks to over HTTP (JSON). It is configured with a URL and a token, like linked servers. | Heavy things that do not fit in WASM, for example a headless browser for JS sites, yt-dlp, or AI models on a different machine. They are run by the user (Docker or a service), never started by MBL from a downloaded binary. |

Both kinds implement the same **capability interfaces**, with versioned JSON
messages:

| Capability | Calls | Corresponds to in Jellyfin |
|---|---|---|
| `metadata.movie` / `metadata.series` / `metadata.episode` / `metadata.person` | `search`, `get` (by TMDB/IMDb id or name) | `IRemoteMetadataProvider` |
| `metadata.ratings` | `ratings(ids)` | ratings parts of OMDb/MDBList plugins |
| `metadata.images` | `images(ids)` | `IRemoteImageProvider` |
| `subtitles` | `search`, `download` | `ISubtitleProvider` |
| `online.search` | `search(query)` → hits | (the channel search) |
| `online.resolve` | `resolve(url)` → series/season/episode and stream candidates | `IChannel` + resolver |
| `channel.feed` | `feeds()`, `items(feed, cursor)` | `IChannel` |
| `notify` | `event(type, payload)` | Webhook/notification plugins |
| `task` | `run(ctx)` on a schedule | `IScheduledTask` |

The settings schema is declared in the manifest as JSON Schema. The admin view
generates the settings form from it, so no plugin-specific UI code is needed.
Secrets are marked `"secret": true` and are never returned by the API.

### Manifest (`mbl-plugin.toml`)

```toml
id = "se.example.viki"           # reverse domain, unique
name = "Viki"
version = "1.2.0"                # SemVer
abi = 1                          # MBL plugin ABI version
min_mbl = "1.5.0"
kind = "wasm"                    # or "external"
entry = "viki.wasm"
capabilities = ["online.search", "online.resolve"]
hosts = ["www.viki.com", "api.viki.io"]   # the only hosts it may call
license = "MIT"
[settings]                        # JSON Schema (as TOML)
```

### Repositories and installation

- A repository is a `manifest.json` at an HTTPS URL, like Jellyfin's. It lists
  plugins, versions, a download URL, `sha256` and an optional signature.
- MBL ships with no repository enabled by default. MBL's own repository can be
  offered as an option.
- When installing, MBL:
  1. downloads the `.zip`;
  2. checks sha256 and, when there is one, the signature (minisign/ed25519 with
     the repository's public key);
  3. unpacks it into `<data folder>/plugins/<id>/<version>/`;
  4. validates the manifest and ABI.
- The admin approves the plugin's `hosts` and capabilities before it is turned
  on, the same way as app permissions.
- Updates are checked daily and shown. They are installed automatically only if
  the admin has chosen that.
- Rollback to the previous version is one click, because the old folder is kept.
- Upload of a local `.zip` is supported for development (admin only).

### Security and limits

- WASM gets no direct network or file access. Every HTTP request goes through
  `OnlineHttp`, which keeps today's SSRF protection, public addresses only and a
  size cap, plus the declared `hosts`.
- Each call has a time limit (default 10 s), a memory limit (64 MB) and a fuel
  or instruction budget. A plugin that fails repeatedly is paused with a visible
  reason.
- Plugin answers are untrusted data: they are validated against the schema and
  never become instructions for the assistant.
- Managed profiles and age limits apply as today: plugin content without an age
  rating is hidden from limited profiles.
- MCP:
  - `list_plugins` (read);
  - `install_plugin`, `update_plugin` and `remove_plugin` (admin, with
    `dry_run`/`confirm`);
  - plugin calls are exposed through the existing online and metadata tools.

### Built-in features become plugins

- WebDrama's generic path (JSON-LD/HTML/HLS) stays built in and is exposed as
  the plugin `mbl.generic-web`.
- Mwmbl and SearXNG become `online.search` plugins.
- The YouTube and Spotify demos are removed, or replaced with real plugins.
- The metadata plan's rating sources (OMDb, MDBList, Trakt;
  `docs/archive/metadata-expansion.md` §5) are implemented as `metadata.ratings`
  plugins, so they do not need to be hard-coded in `mbl-metadata`. **Coordinate
  with that plan.** Ratings could be built in first and become plugins later,
  but the interface should be the same.

## 3. WebDrama: finding episodes for real

Changes in order of expected effect:

1. **Start from the episode list.**
   - Searching for a series first gives TMDB matches. The user chooses the
     series, and MBL gets seasons and episodes from TMDB (`tv_episodes_overview`
     already exists).
   - Then each `online.search`/`online.resolve` plugin is asked: "do you have
     this series, ids tmdb/imdb, original title, Korean title?".
   - The result is a season list with a source per episode. Each source is
     marked "verified", "found, not verified" or "missing".
2. **Site adapters as plugins**, for legal, publicly available sources without
   DRM:
   - The first ones are chosen with the user (see §6).
   - Candidates include official free services with an open web player and
     official YouTube channels (KBS World, tvN, SBS, MBC upload whole episodes
     in some regions).
   - Internet Archive.
   - Free services with an open API, such as Tubi/Pluto (region-locked).
   - SVT Play / TV4 Play for Swedish content (to check: DRM per title).
   - Adapters may never bypass DRM, sign-in, geoblocking or ads. Paid services
     are shown as "available at X" with a link, as today.
3. **SearXNG on the Pi.**
   - A guide and a one-line Docker compose for a local SearXNG instance with
     JSON output, configured as the default when it exists. This gives Google,
     Bing and DuckDuckGo results through the user's own instance, instead of
     Mwmbl's small index.
   - Searches are formulated per episode as `"<title>" <season>x<episode>`,
     `"<title>" episode <n>`, and the original-language title from TMDB.
4. **External extractor (optional).**
   - An external plugin that runs yt-dlp, or a headless Chromium, in a separate
     container that the user installs themselves. It resolves the JS players of
     sites that yt-dlp supports.
   - MBL never starts it itself and never downloads it.
   - It is too heavy for the Pi together with Frigate (Chromium ~300–500 MB of
     RAM per page), so it is probably best on the Windows PC or as a container
     that is started on demand.
5. **Watching.**
   - Next episode automatically from the episode list.
   - Subtitles from the site (WebVTT/SRT in HLS or as a separate file),
     converted through the existing subtitle path.
   - Cast through the existing relay with a token.
   - Online series appear on Home under "Continue watching" (separate from the
     library, but in the same row).
6. **Measurable acceptance.**
   - A fixed test list of about 10 series is chosen with the user, for example
     Singles Inferno, Doctor X (Korean) and a couple of Swedish ones.
   - A run gives a report of how many episodes were found and played, per
     source. "Done" means the list reaches an agreed share, not that the API
     answers.

## 3b. P2 design: installation and admin (2026-11-30)

- **Package:** a `.zip` (crate `zip` 9 with `deflate-flate2` only) holding `mbl-plugin.toml`, the `.wasm` file and optionally `README.md`, `LICENSE` and `icon.png`. Unpacking is capped at 64 entries, 40 MiB in total and a 100:1 compression ratio. Only plain files with relative names, no `..` and no links are accepted. The package goes into `<data>/plugins/<id>/<version>.partial/`, is loaded and test-instantiated there, and is then renamed to `<version>/`; finally `active` is written atomically (temp file and rename). The previous version folder is kept for rollback; older ones are removed, so at most two versions are kept.
- **Repository:** `manifest.json` at an `https` URL (fetched with the same public-HTTP rules), at most 1 MiB:
  `{"name", "publicKey"?, "plugins": [{"id", "name", "description", "versions": [{"version", "abi", "minMbl", "url", "sha256", "signature"?, "changelog"?, "published"}]}]}`.
  - The download must match `sha256`.
  - If the repository has a `publicKey` (minisign, Ed25519; crate `minisign-verify`), every version must have a valid `signature` over the zip.
  - Repositories are stored in `settings` (`plugin_repositories`); none are enabled by default.
  - Download URLs must be https and public.
- **Approval:** installing shows the manifest's capabilities and `hosts`. The admin approves them, and they are stored in `plugin_configs.settings` under `_approved` (`{version, hosts, capabilities}`). An update that adds hosts or capabilities is downloaded and staged but not activated until the admin approves the difference. A plugin whose approval does not cover its manifest is not loaded.
- **Settings:** the existing `plugin_configs` row per plugin id (`enabled`, `settings`). Values are validated against the manifest's settings schema (types, `required`, `enum`, string length; a small validator, not a full JSON Schema). Properties marked `secret` are never returned by the API; the answer gives `"<set>"`, and sending `null` removes the value.
- **External plugins:** added by the admin with an id, base URL, token and capabilities (the manifest is entered in the form or fetched from `GET {base}/v1/manifest`). The token is a secret setting.
- **REST** (admin, LAN/tailnet guard like other admin routes):
  - `GET /api/v1/plugin-host/plugins` (installed, with status and health);
  - `POST /api/v1/plugin-host/plugins` (install from repository `{repository, id, version}` or upload as a raw zip body);
  - `POST …/{id}/approve`, `PATCH …/{id}/settings`, `POST …/{id}/enable|disable`, `POST …/{id}/rollback`, `DELETE …/{id}`;
  - `GET/PUT /api/v1/plugin-host/repositories`, `GET /api/v1/plugin-host/catalog` (merged repository listings with installed/update flags), `POST /api/v1/plugin-host/check-updates`;
  - `/api/v1/plugin-host/*` keeps the old `/api/v1/plugins` (built-in WebDrama/demo feeds) working until P3 moves WebDrama.
- **MCP:** `list_installed_plugins` (read); `install_plugin`, `update_plugin` and `remove_plugin` (admin, `dry_run` shows capabilities/hosts, `confirm: true` required). Settings, upload and repositories go in `EXCLUSIONS.toml` (secrets and file bodies).
- **Updates:** a daily check of every repository; available updates show in the admin view. Automatic installation only for plugins where the admin turned it on, and only when the approval covers the new version.
- **Web:** `pages/admin/Plugins.tsx` (lazy):
  - installed list with health and pause reason, enable/disable, settings, rollback, remove;
  - a catalogue tab;
  - a repositories tab;
  - an upload button;
  - the approval dialog;
  - `PluginSettingsForm.tsx` draws string/number/integer/boolean/enum fields from the schema, with `title`/`description` and secret fields as password inputs.
  - New texts get rows in `uiPhrases.ts`.
- **Tests:** a fake repository (axum) with signed and unsigned packages; zip-bomb, link and `..` entries refused; checksum and signature failures; staging failure keeps the old version; rollback; approval of an extended `hosts` list; secret masking; MCP dry-run.

## 4. Documentation

- `docs/plugins/`, a separate mdBook section or chapters in the handbook:
  - concepts;
  - the manifest;
  - capabilities with JSON schemas, generated from Rust types with `schemars`
    so they cannot drift;
  - host functions;
  - limits;
  - repositories and signing;
  - versioning and the ABI promise.
- Example plugins in `plugins/examples/`, built and tested in CI:
  - a Rust ratings plugin against OMDb;
  - a JS (QuickJS) site adapter;
  - a Python plugin;
  - an external HTTP plugin in Python/FastAPI.
- A plugin SDK crate, `mbl-plugin-pdk` (types and macros over the Extism PDK),
  and an npm package of types for JS/TS.
- A "porting a Jellyfin plugin" guide: interface by interface, what it is called
  in MBL.

## 5. Phases

| Phase | Content | Done when |
|---|---|---|
| **P0** Protocol | Capability types in `mbl-core::plugin_api` (versioned, `schemars`), the manifest, ABI 1, and the docs skeleton | Schemas generated and documented |
| **P1** Runtime | Extism host in `mbl-plugins` (new crate): loading, limits, `http_request` via `OnlineHttp` with `hosts`, logging, error pausing; a registry that replaces the hard-coded manifests; external plugins over HTTP | Example plugin in Rust and JS loads and answers in tests; limits tested (timeout, memory, forbidden host) |
| **P2** Installation | Repositories, download with sha256/signature, approval of hosts, update/rollback, uploading a zip; admin UI with a generated settings form; MCP tools | Install/update/rollback against a fake repository in tests |
| **P3** WebDrama core | Search from TMDB's episode list; `online.search`/`online.resolve` through plugins; season list with a source per episode; next episode; Home row; the built-in path as `mbl.generic-web` | The flow works end to end with a fake site plugin |
| **P4** Site adapters | The first 2–4 adapters (chosen with the user); a SearXNG guide/compose; the test list and report | The test list reaches the agreed share on the Pi |
| **P5** Extras | Subtitles from sites, Cast of online episodes, external extractor plugin (yt-dlp/Chromium) | Per item |
| **P6** Metadata plugins | OMDb/MDBList/Trakt ratings as plugins, coordinated with `metadata-expansion.md` | Ratings show on the title page via a plugin |

The new crates (`mbl-plugins`, wasmtime/Extism) make the binary larger
(~+10–15 MB) and need checking against the ARM64 and Windows builds and
`cargo deny`. Wasmtime builds on aarch64 and x86_64 Windows.

## 6. Decisions (the user, 2026-11-30)

| # | Question | Decision |
|---|---|---|
| 1 | Run real .NET Jellyfin plugins? | No. MBL's own plugin system with Jellyfin's concepts is enough. |
| 2 | Plugin kinds | Left to the agent: **WASM (Extism) as the main kind plus external HTTP plugins**, as proposed in §2. |
| 3 | Which sites first | "Various." P4 picks adapters by coverage of the test list (below), legal sources without DRM/sign-in only; others become links. |
| 4 | Test list | Korean dating shows and dramas that are popular right now. The list is taken at P4 from TMDB (trending/popular TV with `origin_country=KR`, reality/dating and drama, about 10 titles), saved with its date in `docs/audits/`, so the measurement is repeatable. |
| 5 | SearXNG container on the Pi next to Frigate | Yes. |
| 6 | External extractor (yt-dlp/headless browser) | Later; not part of 1.5.0. |
| 7 | Ratings built in first or as plugins | Built in first (metadata plan §5), with the same `ratings(ids)` shape so they move into a plugin in P6. |
| 8 | Release | The plugin system goes into **1.5.0**. |

## 7. Fewer containers: building search and YouTube into MBL (the user's wish, 2026-12-01)

P4–P5 added three containers next to MBL: `mbl-searxng` (~280 MB), `mbl-ytdlp` (~85 MB) and
`mbl-ytdlp-pot` (PO tokens for YouTube). The user wants a plain install to need no extra
services. Decided 2026-12-01:

1. **YouTube built in with [`rustypipe`](https://crates.io/crates/rustypipe)** (and
   `rustypipe-botguard` for PO tokens). It replaces both `mbl-ytdlp` and `mbl-ytdlp-pot`
   inside the server process, as a built-in extractor behind the same `extracts` mechanism,
   and can search YouTube directly, so broadcasters' official episodes are found without any
   search engine (it could also replace the WASM plugin `se.mbl.youtube-official`). Like
   yt-dlp, it is maintained by others who follow YouTube's changes. To check first: licence
   (AGPL compatibility), binary size, the ARM64 and Windows builds, whether it gives
   combined or separate video/audio (MBL must remux DASH for more than 360p), and how
   quickly it follows YouTube's changes compared with yt-dlp. The external yt-dlp plugin
   stays as an option for sites other than YouTube.
2. **A built-in search provider through a real search API**, for example the Brave Search
   API with a key the admin enters. Legal, stable and small (about a day). Brave has had a
   free tier of a couple of thousand queries a month, and MBL makes only a few queries per
   season; check the current terms when building it.
3. **SearXNG stays optional**, outside MBL, for those who want the widest results; MBL finds
   it automatically as now (search provider **Automatic**).

**Not doing: rebuilding SearXNG in Rust.** SearXNG is a meta-search engine with adapters for
about 200 engines, and each breaks when an engine changes its pages or starts blocking
automated use; its maintainers fix that continuously. A minimal Rust version with 2–3
engines would take 1–2 weeks and then need constant upkeep (captchas, blocking, the
engines' terms). MBL already works without SearXNG (Mwmbl as fallback), and the API
provider above covers the default install.

Result: a plain MBL install needs no extra containers; SearXNG and the yt-dlp plugin are
add-ons.

Measured on 2026-12-01 with PO tokens: 6 of 8 YouTube videos that YouTube had refused now
play; the 2 that still fail had been requested many times that evening.

### 7a. `rustypipe` checked on the Pi (2026-12-01)

- **Licence:** `rustypipe` is GPL-3.0 (compatible with MBL's AGPL-3.0-or-later; `deny.toml`
  must allow `GPL-3.0`), `rustypipe-botguard` MIT.
- **Upkeep:** the last crates.io release is 0.11.4 (2025-04-23). On Codeberg the last code
  change is 2025-06-18; only a licence-identifier fix followed (2026-08-03). In practice the
  project has stood still for about 17 months, while yt-dlp releases almost weekly.
- **Video streams work today:** `query().player(id)` answered in 0.1–0.6 s (yt-dlp: 4–9 s)
  for four test videos, through YouTube's **iOS client**, without a PO token. It gives no
  combined streams, but separate video (H.264 and AV1, up to 1080p) and audio; all six
  addresses tried answered 206, including a video yt-dlp was refused for that evening.
- **Search works** (0.7–0.9 s, with channel id and the verified flag).
- **Playlists are broken** in both 0.11.4 and Codeberg main
  (`Extraction(InvalidData("itemSectionRenderer empty"))`): YouTube's playlist pages
  changed and nobody has fixed it.
- **PO tokens:** `rustypipe-botguard` is a separate command-line program with a trimmed
  Deno/V8 runtime, not a library; building it into MBL would add V8.
- **Size:** a test program with rustypipe, tokio, rustls and QuickJS (`rquickjs`, used to
  decipher stream addresses) was 11 MB; it brings `reqwest` 0.12 next to MBL's 0.13.

**Consequence.** Building rustypipe in would make MBL own YouTube's churn as soon as
something breaks (as with playlists now), which is what §7 wanted to avoid for SearXNG.
Recommendation:

1. **First, combine separate video and audio in MBL** (FFmpeg reads both addresses, copies
   H.264 + AAC into the existing online HLS relay). Needed whichever extractor is used, and
   it lifts YouTube from 360p to 720p/1080p and makes it play away from home (relayed).
2. **Then a built-in YouTube extractor with rustypipe for streams and search only**, behind
   `extracts` like the yt-dlp plugin, with the yt-dlp plugin kept as the fallback when it
   fails. Playlists keep coming from the WASM plugin `se.mbl.youtube-official` (which works).
3. If rustypipe breaks for streams too and is not fixed, drop it and offer yt-dlp as a
   program MBL downloads on the admin's request (like Piper), still with a PO-token source.

### 7b. Outcome (2026-12-02): rustypipe dropped

Step 1 is done (MBL combines separate video and audio; 720p through the yt-dlp plugin, see
the AGENTS.md log). Step 2 was built and tried against YouTube, then removed at the user's
choice:

- The iOS client still answers in under a second with 720p H.264 + AAC, but **without a PO
  token YouTube serves only the first megabytes** of those addresses: byte ranges at 0 and
  5 MB answered 206, at 20 MB 403, with MBL's and with the iOS app's User-Agent. An episode
  would stop after a few minutes. The 2026-12-01 check only read the start of each stream.
- The TV, Desktop and Mobile clients fail with "could not extract sig fn name" / "could not
  get deobf data": rustypipe 0.11.4 can no longer decipher YouTube's player.
- So rustypipe would add 11 MB of GPL-3.0 code, QuickJS and a second reqwest for nothing
  today. YouTube stays with the yt-dlp plugin and its PO-token provider.
- Kept from the attempt: before combined playback MBL reads the last KiB of both streams
  and refuses a source that only serves the start (`dash::check_ends`), and `play_episode`
  asks extractor plugins only when the provider's own streams did not play.
- Revisit if rustypipe gets PO tokens as a library (not the `rustypipe-botguard` program)
  or a maintained fork appears; the `extracts` mechanism and the combining are ready for it.

