# Writing plugins

> Status: plugin **ABI 1** comes with MBL 1.5.0. Not every capability is called
> yet; [the table](#capabilities-and-calls) says which. The
> [order of work](https://github.com/msorenss/mbl/blob/main/docs/adr/0009-what-becomes-a-plugin.md)
> tells what comes next.

Plugins add metadata sources, ratings, artwork, subtitles, online video sources,
channels, notifications and scheduled tasks to MBL. The extension points are
the same as in Jellyfin's plugin system. The plugins themselves are different:
Jellyfin plugins are .NET assemblies that run inside Jellyfin, so they cannot be
loaded by MBL. A Jellyfin plugin can be ported by reimplementing its provider
against the messages below. The table in [Coming from Jellyfin](#coming-from-jellyfin)
maps the interfaces.

## Installing plugins (admins)

Open **Administration → Plugins**.

- **Repositories:** MBL lists its own repository
  (`https://msorenss.github.io/mbl/plugins/manifest.json`, built from the
  project's `plugins/` folder) until you change the list; removing it keeps it
  off. Add the `https` address of another repository's `manifest.json` only
  when you trust it.
- **Catalogue:** lists what the repositories offer, with the newest version
  this MBL can run. Signed repositories are marked. **Check for updates**
  reads the repositories again.
- **Install from file…** installs a plugin `.zip` you have, for example one
  you are developing.
- **Approval:** a new plugin, or an update that asks for more capabilities or
  web addresses, waits until you approve exactly what it asks for. An update
  that asks for nothing new is activated at once.
- **Settings:** each plugin has its own form, drawn from its settings schema.
  Secret values such as API keys can be replaced but are never shown again.
- **Versions:** MBL keeps the version before the current one, and **Back to …**
  switches to it.
- **Automatic updates:** with **Update automatically** on, MBL checks once a
  day and installs updates that need no new approval.
- **Health:** a plugin that keeps failing is paused, and its card shows the
  last error.

External plugins are added under **Add an external plugin…** with their manifest,
address and token, or through `POST /api/v1/plugin-host/plugins/external`. For
YouTube you need none of this: see below.

### YouTube

**Enable YouTube** on the **Installed** page (and in the setup guide under **Online
sources**) lets WebTV play YouTube without Docker, on Linux (64-bit ARM and x86) and
Windows. MBL then:

1. downloads yt-dlp, Python and Deno from their makers (about 70 MB, to `youtube` in the
   data folder; nothing is installed in the system), and uses them only when their
   checksums are the listed ones;
2. runs them itself, reachable only from this computer, starts them again if they stop and
   ends them when MBL ends.

- **Updates:** YouTube changes often, so newer versions come without a new MBL. The list of
  versions is signed with MBL's plugin key and looked for once a day. **Update** appears when
  there is something new; nothing is updated by itself. If the new versions do not start, the
  old ones stay in use.
- **Videos that need a sign-in…** takes an account's `cookies.txt`. How to export one, and why
  it should not be your own account:
  [the plugin's README](https://github.com/msorenss/mbl/tree/main/plugins/ytdlp-extractor#when-youtube-asks-for-a-sign-in).
- **Turn off** stops the programs; **Remove** deletes them and the cookies.
- **The container still works**, and takes over again when you turn this off. It has two
  advantages: it is more shut in, and it can make
  the proof-of-origin tokens YouTube sometimes asks for. Use it if YouTube keeps refusing videos.

**What the programs may do:** on Linux they have MBL's own rights. The Windows service has all
rights, so there they run as the account LocalService without privileges: they read their own
folder, write to a temporary one in it, and cannot open the rest of the data folder or the
settings files `mbl.toml`, `worker.json` and `node.json` next to it. SearXNG runs the same way, and
the two cannot open each other's folders. Like other programs they can
read what every user of the computer may read. If you start `mbl-server` yourself on Windows they
have your rights.

REST: `GET`/`DELETE /api/v1/plugin-host/youtube`, `POST …/youtube/enable`, `…/update` and
`…/disable`, `PUT …/youtube/cookies` (administrators only).

## Publishing a repository

A repository is one JSON file at an `https` address:

```json
{
  "name": "Example plugins",
  "publicKey": "RWQ…",
  "plugins": [
    {
      "id": "se.example.viki",
      "name": "Viki",
      "description": "Finds Viki episodes",
      "versions": [
        {
          "version": "1.2.0",
          "abi": 1,
          "minMbl": "1.5.0",
          "url": "https://example.com/viki-1.2.0.zip",
          "sha256": "<hex SHA-256 of the zip>",
          "signature": "<the full text of viki-1.2.0.zip.minisig>",
          "changelog": "Season pages"
        }
      ]
    }
  ]
}
```

- List older versions too, each with its `minMbl`: MBL offers the newest one it
  can run.
- `sha256` is always checked against the downloaded file.
- `publicKey` is optional. When it is set, every version must have a
  [minisign](https://jedisct1.github.io/minisign/) signature made with that key
  (`minisign -Sm viki-1.2.0.zip`). Use the second line of `minisign.pub` as the
  key.
- Downloads may redirect, for example to GitHub release files, but only to
  public `https` addresses.
- Limits: the index is at most 1 MiB and a package at most 40 MiB. A package
  has at most 64 files, unpacks to at most 40 MiB and has no links or `..`
  paths.

## Two kinds of plugins

| Kind | Runs | Use it for |
|---|---|---|
| `wasm` | A WebAssembly module inside MBL ([Extism](https://extism.org/)). No file system and no direct network: every HTTP request goes through MBL, only to the hosts the manifest lists, and with time and memory limits per call. | Metadata, ratings, site adapters, subtitles, notifications. Write it in Rust, Go, JavaScript/TypeScript, Python, C#, AssemblyScript or another language with an Extism PDK. |
| `external` | Your own service, which MBL calls over HTTP(S) with a token. You run it yourself, for example in Docker. MBL never downloads or starts it. | Heavy work that does not fit in WASM, such as a headless browser or a large model on another machine. |

Both kinds receive the same requests and answer the same responses.

## The package

A plugin is a `.zip` file with `mbl-plugin.toml` at its root and, for WASM
plugins, the module. Installed packages are unpacked to
`<data folder>/plugins/<id>/<version>/`. The file `<data folder>/plugins/<id>/active`
holds the version that is loaded when MBL starts:

```text
viki-1.2.0.zip
├── mbl-plugin.toml
└── viki.wasm
```

### `mbl-plugin.toml`

```toml
id = "se.example.viki"      # lowercase reverse-domain id, never reused
name = "Viki"
version = "1.2.0"           # SemVer
abi = 1                     # must match the server's plugin ABI
min_mbl = "1.5.0"           # optional
kind = "wasm"               # or "external"
entry = "viki.wasm"         # WASM only: relative path inside the package
capabilities = ["online.search", "online.resolve"]
hosts = ["www.viki.com", "*.viki.io"]   # WASM only: the hosts it may call
extracts = ["www.viki.com"]  # optional: sites whose links its online.resolve turns into streams
description = "Finds Viki episodes"
author = "Example"
license = "MIT"             # SPDX
homepage = "https://example.com/viki"

# JSON Schema for the settings form the admin sees.
[settings]
type = "object"
[settings.properties.apiKey]
type = "string"
title = "API key"
secret = true               # write-only through MBL's API
```

The server checks these rules and names the first field that breaks one:

- `id` has at least two dot-separated parts made of `a–z`, `0–9` and `-`.
- `version` and `min_mbl` are `MAJOR.MINOR.PATCH`, optionally with a `-pre`
  suffix.
- `abi` equals the server's ABI (1).
- At least one capability, and no duplicates.
- A WASM plugin has an `entry` ending in `.wasm`, inside the package. It cannot
  be an absolute path or contain `..`.
- `hosts` holds at most 32 DNS names. `*.example.com` covers subdomains but not
  `example.com` itself. IP addresses and `localhost` are refused.
- An external plugin has neither `entry` nor `hosts`.
- `extracts` holds at most 32 DNS names with the same rules as `hosts`, and
  needs the `online.resolve` capability. It may be used by both kinds. When a
  link on such a site was found by any provider, WebTV offers **Play** and MBL
  asks this plugin to resolve it. The admin approves these sites together with
  the capabilities and hosts.
- `settings`, when present, is a JSON Schema whose `type` is `object`.
- Unknown keys are refused, so a misspelled key is not silently ignored.
- The file is at most 64 KiB.

## Capabilities and calls

| Capability | Calls | Input → output |
|---|---|---|
| `metadata.movie`, `metadata.series`, `metadata.episode`, `metadata.person` | `search`, `get` | `MetadataSearchInput` → `MetadataSearchOutput`; `MetadataGetInput` → `MetadataGetOutput` |
| `metadata.ratings` | `ratings` | `RatingsInput` → `RatingsOutput` |
| `metadata.images` | `images` | `ImagesInput` → `ImagesOutput` |
| `subtitles` | `search`, `download` | `SubtitleSearchInput` → `SubtitleSearchOutput`; `SubtitleDownloadInput` → `SubtitleDownloadOutput` |
| `lyrics` | `get` | `LyricsInput` → `LyricsOutput` |
| `web.search` | `search` | `WebSearchInput` → `OnlineSearchOutput` |
| `online.search` | `search` | `OnlineSearchInput` → `OnlineSearchOutput` |
| `online.resolve` | `resolve`, and optionally `search` | `OnlineResolveInput` → `OnlineResolveOutput`; `WebSearchInput` → `OnlineSearchOutput` |
| `channel.feed` | `feeds`, `items` | `{}` → `FeedsOutput`; `FeedItemsInput` → `FeedItemsOutput` |
| `notify` | `event` | `NotifyInput` → `{}` |
| `task` | `run` | `TaskInput` → `{}` |

MBL does not call `metadata.movie`, `metadata.series`, `metadata.episode`,
`metadata.person`, `metadata.images` or `channel.feed` yet. A plugin with
only these can be installed, but nothing asks it. The approval dialog marks them **Not used by MBL yet**.

The full JSON Schema of every message is in
[`docs/plugins/plugin-api.json`](https://github.com/msorenss/mbl/blob/main/docs/plugins/plugin-api.json)
(OpenAPI 3.1 components). It is generated from the Rust types in
`mbl-core::plugin_api`, so it always matches the server.

### Requests and responses

Every call is a `PluginRequest`:

```json
{
  "abi": 1,
  "capability": "metadata.ratings",
  "call": "ratings",
  "requestId": "4f1c…",
  "settings": { "apiKey": "…" },
  "input": { "title": { "kind": "movie", "ids": { "imdb": "tt0111161" } } }
}
```

The plugin answers with exactly one of `ok` and `error`:

```json
{ "ok": { "ratings": [ { "source": "imdb", "value": 9.3, "max": 10, "votes": 3000000 } ] } }
```

```json
{ "error": { "code": "rate_limited", "message": "OMDb quota used", "retryAfterMs": 3600000 } }
```

The error codes are:

| Code | Meaning |
|---|---|
| `not_found` | Nothing matched. This does not count as a failure. |
| `invalid_input` | The input was not acceptable. |
| `not_configured` | A setting, often a key, is missing or rejected. |
| `rate_limited` | Called too often. |
| `unavailable` | The remote service is down or timed out. |
| `unsupported` | The call is not implemented. |
| `internal` | Anything else. |

For `rate_limited` and `unavailable`, `retryAfterMs` tells MBL how long to wait
before calling again.

`online.resolve` → `search` is optional: videos on the plugin's own site for some words, with
`durationMs` when the site's list has it. MBL's karaoke search asks the plugin that `extracts`
YouTube addresses. Answer `unsupported` when there is no search, and `not_found` when the site
does not answer: other codes pause the plugin, and then its videos do not play either.

For a music video, an `online.resolve` answer may carry `skip`, a list of
`{ "startMs", "endMs" }` parts that are not music, which MBL's player skips.

An `online.resolve` plugin may add a `reason` when the site itself does not play the
video, and MBL then tells the viewer why: `signIn`, `ageLimit`, `cookiesRejected`,
`busy`, `private`, `membersOnly`, `region`, `notStarted` or `removed`. Use `not_found`
for what is true of that one video, so that it does not pause the plugin.

- **WASM plugins** export one function, `mbl_call`. Its input is the request
  JSON and its output is the response JSON.
- **External plugins** answer `POST {base}/v1/call` with the response JSON.
  Each request carries the header `Authorization: Bearer <token>` with the
  token the admin configured.

### Host functions (WASM)

Host functions live in the Extism namespace `extism:host/user`. They take and
return Extism memory offsets (`I64`), like any Extism host function.

| Function | Input → output | Rules |
|---|---|---|
| `mbl_http_request` | `HostHttpRequest` → `{"ok": HostHttpResponse}` or `{"error": PluginError}` | `GET`, `HEAD` or `POST` to a public `https` URL on the default port. The host must be in `hosts`, and redirects are checked against the same list. DNS answers must be public addresses and are pinned for the request. At most 16 requests per call, a 1 MiB request body and a 4 MiB response. `Host`, `Content-Length`, `Connection`, `Transfer-Encoding`, `Upgrade`, `TE` and `Proxy-*` headers are dropped, and `Set-Cookie` is not returned. A refused request gives `invalid_input`; a network failure gives `unavailable`. |
| `mbl_storage_get` | `HostStorageRequest` → `{"ok": HostStorageValue}` or `{"error": …}` | A small text the plugin saved earlier, or `null`. (MBL 2.12.0) |
| `mbl_storage_set` | `HostStorageRequest` → `{"ok": {}}` or `{"error": …}` | Saves a text under a key, or deletes it when `value` is left out. Keys have 1–200 bytes, values at most 256 KiB, and one plugin at most 1 MiB in all. Nobody else reads it, and it is deleted with the plugin. (MBL 2.12.0) |
| `mbl_log` | `HostLog` → nothing | Written to MBL's log under the target `mbl::plugins` with the plugin's id. At most 100 lines per call, 1,000 characters each, without control characters. |

Extism's own `http_request` is switched off. WASI is not available, so a module
that imports `wasi_snapshot_preview1` fails to load. Build plugins for
`wasm32-unknown-unknown`, or use a PDK that does not need WASI.

### A complete example

`plugins/youtube-official` is a working plugin in Rust with
[`extism-pdk`](https://github.com/extism/rust-pdk): `online.search` and
`online.resolve`, a settings form, and a parser module tested natively
(`cargo test`). The host function is declared like this:

```rust
#[host_fn("extism:host/user")]
extern "ExtismHost" {
    fn mbl_http_request(request: Json<HttpRequest>) -> Json<HostAnswer>;
}
```

`plugins/omdb-ratings` is a small `metadata.ratings` plugin: a secret
`apiKey` setting, one host (`www.omdbapi.com`) and a parser tested natively.
MBL asks rating plugins from its hourly ratings job, at most 100 titles per
plugin and run, on the same schedule as MDBList (daily for new titles, then
monthly or every 90 days). Ratings must use a known source (`imdb`,
`rt_critics`, `metacritic`, …) or the plugin's own `x-<name>`; links must be
`https`. They are stored under the plugin's id, so they never replace MDBList's
or an NFO's.

Subtitles reach the viewer two ways. `online.resolve` may list `subtitles`
(`vtt` or `srt`, `https`) with the streams; MBL fetches at most eight (2 MiB
each) through the same checks as media and serves them to the WebTV player as
WebVTT. A `subtitles` plugin answers `search` and `download` for films and
episodes in the library and is asked next to OpenSubtitles; MBL saves its
`srt` or `vtt` file as an `.srt` next to the video.

A `lyrics` plugin gets a song's title, artist, album and length and answers with
LRC text (per line, or per word with `<mm:ss.xx>`) or plain text. It is asked
only when an administrator has turned **Lyrics online** on, and only when
Karalyr and LRCLIB have no timed lyrics. The answer is saved with the song, and
so is `not_found` for a week; other errors are asked again next time. All lyrics
plugins together get 12 seconds. Set `min_mbl` to the first version with this
capability (2.12.0): older servers refuse a manifest with a capability they do
not know.

A `web.search` plugin is a search engine for the whole web. WebTV asks one
engine at a time and goes on to the next only when one fails: SearXNG, Brave,
DuckDuckGo, installed engines, Mwmbl. `online.search` plugins know a site of
their own; WebTV asks all of them, for a series' episodes (`title`) and for
what is typed in the search box (`query`), and adds what they find.

`plugins/duckduckgo` takes over WebTV's built-in DuckDuckGo search, so that a
change to DuckDuckGo's page can be answered without a new MBL. Both are built
from the same file. A version newer than the
built-in one is installed by the daily check without asking, with the same
single web address; remove the plugin to keep it away.

A `notify` plugin gets the [webhook events](media-breadth.md#webhooks) `media.added`,
`library.scan_completed`, `library.unavailable`, `movienight.scheduled` and
`movienight.decided` with the same payloads, and `test` from **Send a test
message**. `playback.started` and `playback.stopped` tell who watches what, so
MBL only sends them to a plugin that has a boolean setting `playbackEvents` and
where the administrator has turned it on. An `unavailable` answer gets one more
try after 10 seconds.

`plugins/chat-notify` sends these events to Discord and Telegram.

A `task` plugin is run every `everyHours` hours (a number setting of the plugin,
1–720, 24 when there is none), the first time a few minutes after it starts. A
failed run is tried again after an hour. The usual limits per call apply, so a
large job is done in pieces, with `mbl_storage_set` to remember how far it came.

`plugins/build-repository.py <out> <base-url>` packs every WASM plugin in
`plugins/`, signs it when `plugins/signing.pub` holds a key, keeps the five
newest versions and writes the repository's `manifest.json` (the Pages workflow
runs it; see `plugins/README.md`).

`plugins/ytdlp-extractor` is an external plugin in Python: `POST /v1/call` with
the Bearer token, `online.resolve` only, `extracts` for YouTube, a Dockerfile
and tests with a stand-in for yt-dlp. MBL also runs the same program itself, without the
container, when YouTube is turned on in the app.

`plugins/package.sh <folder>` builds a plugin for `wasm32-unknown-unknown` and
packs `mbl-plugin.toml`, the `.wasm` file and `README.md` into
`plugins/dist/<id>-<version>.zip`, ready for **Install from file…**.

## Rules MBL enforces

- **Answers are data.** MBL validates every answer against the schema. Text from
  a plugin is never treated as instructions, including by the AI assistant.
- **URLs are checked.** URLs in answers (images, pages, streams, subtitles) are
  checked by the same public-address rules before MBL fetches them. Streams are
  verified, by sample or playlist check, before they are offered for playback.
- **Separate video and audio.** When MBL sets `separateAudio` in
  `OnlineResolveInput` (1.6.0 and later), a stream may be video only with its
  sound in `audioUrl`. Both must be fragmented MP4 with a `sidx` index right
  after `moov`, H.264 video and AAC audio, as YouTube serves them; MBL combines
  them without re-encoding. Without `separateAudio`, offer only streams with
  picture and sound: older MBL would play a video-only stream silently.
- **Host functions are linked by name.** A module that imports a function this MBL
  does not have cannot be loaded; set `min_mbl` when you use a newer one.
- **Limits per call:** 10 seconds and 64 MiB of linear memory by default. A
  call that runs out of time, or tries to grow memory past the limit, is stopped, and the plugin instance is rebuilt
  before the next call, so no state survives a failed call.
- **Pausing:** after five failures in a row (time-outs, traps, invalid answers,
  or `unavailable`, `not_configured` and `internal` errors), the plugin is paused
  for a minute. Each further failure doubles the pause, up to an hour. A
  `rate_limited` answer pauses it for `retryAfterMs`, at most a day.
  `not_found`, `invalid_input` and `unsupported` are normal answers and never
  pause it.
- **Content without an age rating** is hidden from profiles with an age limit
  and from managed profiles.
- **No bypassing restrictions.** A plugin must not bypass DRM, sign-in, payment,
  geoblocking or ads. Pages that need one of them are reported with
  `restriction`, and MBL shows a link instead of a player.

## Versioning

Within ABI 1, fields can be added but are never removed or retyped. Plugins and
MBL ignore fields they do not know, so a newer server works with older plugins
and the other way around. A breaking change gets ABI 2, and MBL then says which
installed plugins need an update.

## Coming from Jellyfin

| Jellyfin | MBL capability |
|---|---|
| `IRemoteMetadataProvider<Movie, MovieInfo>` | `metadata.movie` |
| `IRemoteMetadataProvider<Series, SeriesInfo>` / `<Episode, EpisodeInfo>` | `metadata.series` / `metadata.episode` |
| `IRemoteMetadataProvider<Person, PersonLookupInfo>` | `metadata.person` |
| `IRemoteImageProvider` | `metadata.images` |
| Community ratings from OMDb/MDBList plugins | `metadata.ratings` |
| `ISubtitleProvider` | `subtitles` |
| `IChannel` | `channel.feed` (+ `online.resolve` for item pages) |
| `IScheduledTask` | `task` |
| Notification/webhook plugins | `notify` |
| Plugin configuration page | the `settings` JSON Schema; MBL draws the form |
| Repository `manifest.json` | the same idea, with a SHA-256 checksum and an optional minisign signature per version |
