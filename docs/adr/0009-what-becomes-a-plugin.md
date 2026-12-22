# 0009. What becomes a plugin, and what stays in MBL

- Status: Accepted by the user 2026-12-22 (study asked for 2026-12-16)
- Date: 2026-12-22

## Context

Plugins (ABI 1, since 1.5.0) are updated from a repository, apart from MBL's releases. The
question is which built-in parts should move there, and what the plugin API lacks for it.
This was checked against the code at 2.11.0.

### What the plugin system did at 2.11.0

- **Four of the twelve capabilities are called:** `metadata.ratings`, `subtitles`,
  `online.search` and `online.resolve`. MBL never calls `metadata.movie`, `metadata.series`,
  `metadata.episode`, `metadata.person`, `metadata.images`, `channel.feed`, `notify` or
  `task`: a plugin with only these installs, is approved, and does nothing.
- `online.search` is asked for a series' episodes, not for the free search box in WebTV.
- Install, approval, settings forms, rollback, daily automatic updates and pausing of broken
  plugins all work. A merge to `main` publishes the plugins in `plugins/`, so they are
  already independent of releases.
- MBL's own repository is **not signed**, though MBL can check minisign signatures. The
  checksum is in the same file as the address, so it does not protect against a changed
  repository. It also lists only the newest version of each plugin, so a plugin that needs a
  newer MBL disappears for older servers.
- Two demo sources from M9 (YouTube and Spotify, sample data only) and WebDrama still use an
  older, separate plugin list (`addons/plugins.rs`, `/api/v1/plugins`).

### What a WASM plugin cannot do

| Limit | Shuts out |
|---|---|
| Only public `https` hosts named in the manifest, on the default port | Services at home (Sonarr, SearXNG, Home Assistant), addresses the admin chooses |
| `GET`, `HEAD` and `POST`; bodies are text, at most 4 MiB | `PUT` APIs, pictures, archives, large datasets |
| No storage, and `Set-Cookie` is not returned | Sign-ins with a session, tokens that must be renewed, "already fetched" |
| One set of settings per server | Anything with an account per user |
| 10 s per call, 16 requests, one call at a time per plugin | Heavy work, many viewers at once |
| No FFmpeg, NPU, files or database | Media analysis, writing next to the media |

An external plugin has none of the network limits, but the admin must run a service.

### How often the outside world has forced a change

The history is short (two months), so it proves little. In it, YouTube is the only source
that has needed repeated work because the site makes access hard, and it is already a plugin.
No changelog entry shows another provider breaking. The choice below therefore rests on how
each source is read: a documented API seldom breaks, a web page read as HTML can break any day.

## Decision

**A part moves out only when all four hold:**

1. it depends on something outside that changes without notice (above all pages read as HTML);
2. it needs no account per user, no address at home and no file or database access;
3. MBL is still useful when it fails or is not installed;
4. the capability is useful for more than one source.

**Parts that move stay in the box.** Otherwise an upgrade would take away a working feature
until an admin installs it, and servers without internet could never get it. As built
(2026-12-22), the built-in code stays as the first version and as the fallback; MBL's own
plugin, built from the same source file, takes over when it is newer. This needs no
WebAssembly in the release packages. The daily check installs such a plugin by itself once
the repository is signed.

### The candidates

| Part | Read through | Verdict |
|---|---|---|
| DuckDuckGo search (WebTV) | HTML results page | **Move.** The most fragile built-in source, small and without an account |
| New lyrics sources | | **New capability `lyrics`.** Karalyr and LRCLIB stay: documented API, the admin can point them at their own address |
| Discord, Telegram and similar notices | | **Connect `notify`.** Webhooks have one dispatch point to hook into. Webhooks and push stay |
| Site adapters for WebTV | HTML | **Plugins only**, never built in. Works today for series; the free search should ask them too |
| Brave, Mwmbl, SearXNG | Documented APIs | **Stay.** SearXNG usually runs at home |
| OpenSubtitles, MDBList ratings | Documented APIs | **Stay.** Other sources can already be added as plugins |
| USDB (karaoke files) | HTML, sign-in with a session | **Stay for now.** Fragile, but needs a session, and the file is checked and written next to the track. Look again if it breaks |
| TMDB, MusicBrainz, AniList | Documented APIs | **Stay.** The matcher is built around TMDB's ids, seasons and episode groups |
| AniDB | API with a registered client and strict bans | **Not built.** Needs storage to stay within the bans, and `metadata.series`, which nothing calls |
| IMDb datasets | Large files | **Stay.** Far over the size limit |
| Trakt, TMDB account, MDBList sync | Documented APIs | **Stay.** Tokens per user, and they write watch history and ratings |
| Sonarr, Radarr, Lidarr | Services at home | **Stay.** Local address and `PUT` |
| Home Assistant, push | Local broker, keys per user | **Stay** |
| Sign-in (SSO, LDAP), playback decisions, access rules, database | | **Never.** A plugin must not decide who gets in or what they may see |

### No plugins in the web app for now

A plugin cannot add pages, visualisers or themes, and this should stay so. The web app keeps
its session token where any script on the page can read it, and sends no
`Content-Security-Policy`, so a plugin's script would have the viewer's full access,
the admin's included. The order, if it is wanted later:

1. themes and visualiser presets as **data** (colours and numbers MBL draws itself);
2. a `Content-Security-Policy` for the web app, worth having without plugins too;
3. only then a sandboxed `iframe` without access to MBL's origin, talking through a small
   fixed set of messages.

## Order of work

By gain for the effort. S, M and L are relative sizes.

| # | Step | Size | Gain |
|---|---|---|---|
| 1 | **Make it honest and safe.** Sign the repository and require it for MBL's own; list older versions; show in the install view which capabilities MBL uses; remove the two demos | S | High: automatic updates run code from there |
| 2 | **`lyrics`** (search by artist, title, album, length; answers LRC text), asked after the built-in sources, only when online lyrics are on, through the same cache | S | High for karaoke |
| 3 | **Free search asks plugins**, and DuckDuckGo becomes the first bundled plugin | M | High: fixes to the most fragile source without a release, and proves bundling |
| 4 | **`notify`** from the webhook dispatch, with the events chosen per plugin | S | Medium |
| 5 | **Small storage per plugin** (key and value, about 1 MiB, removed with the plugin) and `task` | M | Medium: opens for sources with sessions or bans |
| 6 | **`metadata.images`**, then `metadata.*` behind TMDB as a second source | L | Low until someone needs a source TMDB lacks |

`channel.feed` stays unused until there is a plugin that wants it.

YouTube with one click (its own item in the backlog) is a third kind: a program MBL
downloads and runs when an admin asks. It does not fit in WASM and is not decided here.

## Consequences

- Plugins stay a complement. Most of MBL's integrations stay built in, since they hold
  accounts, reach services at home or write to the database.
- Additions are made within ABI 1. An older MBL refuses a manifest with a capability it does
  not know, so such a plugin must set `min_mbl`; the catalogue then offers older servers an
  older version, which is why step 1 lists those.
- A part that moves has one source file, built into both MBL and its plugin.
- Signing needs a key pair. The private key belongs in the repository's secrets, and losing
  it means a new MBL release before plugins can be updated again.

## The user's answers (2026-12-22)

1. The rule holds: parts move only when they read pages that change without notice.
2. Bundled plugins update automatically, once the repository is signed.
3. The demo sources are removed. The user wants a real Spotify integration instead; it needs an
   account per person, so by the rule it is not a plugin but an optional part of MBL. See
   [the plan](../plans/spotify.md).

## Built

Steps 1–5 on 2026-12-22, except the signing key itself, which the repository's owner makes
(`plugins/README.md`).

- **2:** `lyrics`. No plugin for a real source yet.
- **3:** a capability of its own, `web.search`, for engines that search the whole web, since
  `online.search` plugins only know their own site and are all asked at once. The free search
  asks both kinds.
- **4:** `plugins/chat-notify` (Discord, Telegram). Who watches what is only sent when a plugin's
  `playbackEvents` setting is on.
- **5:** `mbl_storage_get`/`mbl_storage_set` and `task`. `Set-Cookie` is still not returned, so a
  source that needs a signed-in session is still out of reach.

Step 6 (`metadata.*`) is left until there is a source that needs it.
