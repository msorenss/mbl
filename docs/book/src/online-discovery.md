# WebTV: video from the internet

**WebTV** finds and plays video from the web beside your own library. It is off until an administrator turns
it on: **WebDrama**, WebTV's built-in source, under **Administration → Plugins → Online sources**. Then open **WebTV** in the menu.
There are two ways to search.

The general **Search** can look in WebTV too: see [Search everywhere](#search-everywhere).

## By series (since 1.5.0)

**By series** starts from the show's own episode list, not from free text.

1. Search for the title, for example `Singles Inferno`. MBL asks
   [TMDB](https://www.themoviedb.org/) (this needs the TMDB key under **Server
   settings**) and shows matching shows with poster, year, country and original
   title. Pick the right one.
2. MBL shows the season's episodes as TMDB lists them, and asks every source
   provider at the same time:
   - **Web search:** MBL's own path. It runs a few searches (`"title" season N
     episode`, `"title" full episode` and the original title), takes episode
     numbers from hit titles such as "Full Episode 3 | Show" or "S02E05" as
     links, and reads structured episode lists from pages that look like
     episode or series pages (and from pages you checked earlier). Sites about
     shows, such as IMDb, MyDramaList and Wikipedia, and pages that only share
     the name are skipped.
   - **Installed plugins** with the `online.search` capability (see
     [Writing plugins](plugins.md)). A plugin searches its own site; when it
     also has `online.resolve`, it reads its own pages. Otherwise MBL reads
     them.
3. Each episode shows the providers that found it. **Play** uses the first
   source that can play in MBL. A site that needs sign-in, payment, DRM or a
   particular region gets **Open on the site ↗** instead. Episodes nobody
   found are marked **Missing**.
4. When an episode ends, the next episode with a playable source starts.

Sources are not checked until you press **Play**. MBL then verifies the
provider's stream, or the page, exactly as for the web search below: public
addresses only, a bounded sample, and an HLS check. When a plugin says a stream
needs `Referer`, `Origin` or `User-Agent`, MBL sends them on every request it
relays for that stream (other headers are ignored). A direct video file that
needs them cannot play, since the browser fetches it itself.

Shows you play here appear on **Home** under **Online series** with the last
season and episode. A card opens the season here with that episode marked as
**Last played**; **Remove** takes a show off the row.

Results are kept for 30 minutes per viewer. **Search again** asks the providers
again. **Where MBL looked** lists each provider with the number of pages and
episodes it found, or its error. Providers run in parallel, and each has 40
seconds.

The same lookup is available to AI agents as the read-only MCP tools
`find_online_series` and `get_online_season`.

## Web search

**Web search** is the original free-text search. Enter a title such as
`Singles Inferno`; search is not limited to drama or a predefined list of
streaming websites. You can also paste a known public source URL.

With YouTube turned on under **Administration → Plugins**, YouTube's own videos
are among the results. They are marked **Ready to play** and come first, since
they need no check. **Play** is on the other results too: MBL then looks for a
stream, and says so when there is none.

A result shows its picture, length, channel and date when the search knows them.
MBL fetches the pictures itself and keeps the last 200 in memory, so browsers and
apps never connect to the sites for them.

## What the results mean

Which search engine answers depends on the [search settings](#search-provider-settings); without any setup it is
DuckDuckGo. Results can include reviews, news and unrelated pages; a web result is not a promise of a streaming source.
The query is sent to the search provider only when you submit the form.
Repeated queries are cached for ten minutes; external requests are limited to
one per second. A provider failure is displayed rather than replaced by demo
results. Matching personal indexed sources remain available with a warning
even when the external provider fails. A different query or a known source URL may help with missing titles.

Choose **Check source** to fetch that page. Where the website publishes
Schema.org JSON-LD, MBL extracts its series, season and episode information.
Episode links can be checked separately. `mainEntity` objects and graph-ID
references take precedence over unrelated trailers or other episode objects.
Only the selected item's own `contentUrl` or associated video can supply its
structured preview source; child episodes cannot lend their video to the parent.

For pages without an exposed structured media URL, MBL also recognizes one
ordinary HTML `<video>` player with one unique, quoted `src` on the video or
its `<source>` children. Relative URLs and `&amp;` query separators are resolved
against the final page URL. Comments, scripts, styles, templates and noscript
content do not supply HTML players. Multiple players or different source URLs
remain unconfirmed. Series/season pages do not fall back to an embedded trailer.
Every extracted address still passes the public-address and actual-media checks.
HLS found through HTML is offered to the online player. Inspection alone does
not approve it; Play performs the bounded playlist and sample checks below.

Pages requiring JavaScript extraction,
a site-specific adapter, login or DRM may only offer **Open website**.

A check can report:

| Status | Meaning |
| --- | --- |
| Not checked | A search result, or a previous check older than five minutes. |
| Website found | The page loaded, without a directly verifiable media source. |
| HLS source — check in player | HLS was detected; Play validates a supported VOD playlist and sample before opening the relay. |
| Media sample verified | FFprobe recognized streams and FFmpeg decoded a short sample. |
| Access restricted or sign-in required | The website denied access (HTTP 401/403). |
| Unavailable / Playback not confirmed | The request failed or the limited sample could not confirm playback. |

**Preview** checks the source again, then opens the direct media in a browser
player. **Playing** appears only after the browser's actual playback event.
A server-decoded sample does not guarantee browser codec support, continued
source availability, or full-length playback. The check downloads at most
4 MiB per source/media request, so a valid file with metadata at its end can
remain unconfirmed. The check uses the server's resolved FFmpeg/FFprobe tools,
including configured paths and binaries installed beside MBL.

## Index, access and current limits

Inspection metadata is persisted for the inspecting user, including extracted
episodes. Another user's index cannot disclose your signed URLs. This is a
bounded cache, not a saved library: at most 512 source documents are kept across
the server and each user's search considers their latest 200. Deleting a user
removes their documents. The server does not automatically crawl episode links.

Public web content has no trusted parental ratings or local-library ACLs.
Managed profiles, profiles with an age ceiling and non-admin profiles restricted
to selected libraries cannot use internet discovery. While WebDrama is off, the REST
and MCP routes are closed too. Only public HTTP(S) addresses on standard ports
are fetched; private/reserved destinations, credentials in URLs and private
redirects are rejected. Page scripts are not executed. Inspection sample checks
use bounded local snapshots and do not follow playlists; the online player's
separate HLS preparation is described below.

Direct previews do not save viewing position. Use **Play with resume** for the
online player and its per-account history. MBL does not sign in to websites, play DRM-protected video or
convert online video to other formats, and it does not try to get round any restriction.

REST endpoints are `GET /api/v1/online/search?q=...` and
`POST /api/v1/online/inspect` with a JSON `url` field. The equivalent MCP tools
are `search_online_sources` and `inspect_online_source`. Both return untrusted
external metadata as data. The API reference documents the response schemas.

## Search provider settings

Administrators find **Search settings** under **Administration → Plugins → Online sources** and choose:

- **Automatic** (the default since 1.5.0): see the order below.
- **SearXNG** only, at the address you enter.
- **DuckDuckGo** only. Free and without a key: MBL reads DuckDuckGo's plain HTML
  results page itself (like SearXNG does). DuckDuckGo may answer with a bot check
  after a few dozen searches from the same address, and keep doing so for a while.
  MBL then says so and the next provider is tried; it never tries to get round the
  check.
- **Brave Search API** only, with your key.
- **Mwmbl** only. Its index is small and mostly returns articles, not episodes.

**Automatic** tries SearXNG, then Brave Search when a key is saved, then DuckDuckGo,
then search engines from installed plugins, then Mwmbl. Without any setup that means DuckDuckGo, which finds episodes well for
occasional searches. If you search a lot, turn SearXNG on (see below): it
spreads searches over many engines and is the dependable free choice.

### Brave Search API

Without SearXNG, the [Brave Search API](https://api-dashboard.search.brave.com/) gives
MBL a real search engine. Create a key there and paste it under **Brave Search API key**.
Brave has no free plan; every plan includes about $5 of credit a month (roughly 1,000
searches) and needs a card. Searching a season uses about three searches, plus one per
free-text search. The key is stored on the server and never shown again: the settings
show `<set>`, and saving keeps it; clear the field and save to remove it.

A SearXNG address is its base URL, without `/search`, query parameters or
fragments. It can be a public HTTPS instance, or an HTTP(S) address on this
machine or your own network (`127.0.0.1`, `192.168.x.x`, `*.lan`, `*.local`).
Local instances are only asked for search results: MBL sends no redirects and
reads at most 2 MiB of JSON. The instance must enable JSON search; many public
instances disable it. See
[SearXNG's search API](https://docs.searxng.org/dev/search_api.html).

### SearXNG on the server

**Administration → Plugins → Enable SearXNG** (on **Installed**, and in the setup guide under
**Online sources**) needs no Docker, on Linux (64-bit ARM and x86) and Windows. MBL then:

1. downloads SearXNG from GitHub, its Python packages from PyPI and Python (54 MB in all on
   Windows, 71–77 MB on Linux, to `searxng` in the data folder; nothing is installed in the
   system), and uses them only when their checksums are the listed ones;
2. runs SearXNG itself (about 100 MB of memory), starts it again if it stops and ends it when MBL
   ends. It answers only searches from MBL on this computer, at an address with a secret that is
   new at every start, so it cannot be opened in a browser.

- With **Automatic** or **SearXNG** as the search provider MBL uses it at once. An address you had
  entered rests while it is on and is used again when you turn it off.
- **Updates:** the search engines change often. The list of versions is signed with MBL's plugin
  key and looked for once a day. **Update** appears when there is something new; nothing is updated
  by itself. If the new version does not start, the old one stays in use.
- **Turn off** stops it; **Remove** deletes the files.
- What it may do on the computer is the same as for [YouTube's programs](plugins.md#youtube).
- Search engines at times refuse a server that asks a lot. SearXNG then leaves them out for a
  while and uses the others; **Test SearXNG** in the setup guide shows which.

REST: `GET`/`DELETE /api/v1/plugin-host/searxng`, `POST …/searxng/enable`, `…/update` and
`…/disable` (administrators only).

#### In a container instead

`packaging/searxng/` has a Docker Compose file for a SearXNG that listens only on
`127.0.0.1:8888`, with JSON enabled and at most 256 MB of memory:

```bash
cd packaging/searxng
cp settings.example.yml settings.local.yml
sed -i "s/change-me/$(openssl rand -hex 32)/" settings.local.yml
docker compose up -d
```

With **Automatic**, MBL uses it at once. SearXNG asks Google, Bing,
DuckDuckGo and others for you, so results include YouTube, Plex and the
streaming services that carry a show.

### Where to watch

**By series** also shows **Available on**: the streaming services that carry the
show in your region, from TMDB's watch-provider data (JustWatch). Free services
are marked *free*. **Where to watch ↗** opens TMDB's page with a link to each
service. Most of them need a subscription and DRM, so MBL only links to them.
The region is **Region for "Available on"** in the search settings when
set, otherwise the **Age-rating country** under **Server settings**, otherwise
US. Press **Search again** to see a change.

### Official YouTube channels

The plugin **Official YouTube channels** (`se.mbl.youtube-official`, built from
`plugins/youtube-official`) finds full episodes that broadcasters upload
themselves: KBS, MBC, JTBC, ABS-CBN and other verified channels. Uploads from
other channels are ignored. Install `plugins/dist/se.mbl.youtube-official-*.zip`
under **Administration → Plugins → Install from file…** and approve `www.youtube.com`.

On its own, its episodes show **Open on the site ↗**: MBL cannot read YouTube's
player. Add the **yt-dlp extractor** to play them in MBL.

### Playing YouTube links: the yt-dlp extractor

`plugins/ytdlp-extractor` is an external plugin: a small service with
[yt-dlp](https://github.com/yt-dlp/yt-dlp). **Administration → Plugins → Enable YouTube**
downloads and runs it ([more](plugins.md#youtube)), or you run it yourself in a
container. Its manifest declares
`extracts = ["www.youtube.com", "youtu.be", …]`, so any YouTube link, whichever
provider found it, gets **Play**. When you press it, MBL asks the extractor for
streams, verifies them like any other source and relays them through the server.
The best is YouTube's separate H.264 video and AAC audio (720p and 1080p): MBL
reads the index at the start of each, plans HLS segments on the video's
keyframes and builds each segment when the player asks for it, fetching only
those bytes and copying picture and sound into one MPEG-TS segment with FFmpeg
(nothing is re-encoded, and FFmpeg only reads local files). Seeking and resume
work as for any HLS source. Otherwise muxed HLS, then a 360p MP4 that the browser
plays straight from YouTube. See the plugin's README for the container's three
install steps. YouTube's stream addresses are tied to the address that fetched
them, so run the container on the same machine or network as MBL.


## Online player, HLS relay and resume

After checking a source, choose **Play with resume**. This opens the online
player; use its media controls to start playback. Direct media is checked again.
Supported unencrypted **VOD HLS** is fetched through a login-bound server relay:
master selection (one rendition, at most three playlist levels), a closed media
playlist and TS or fMP4 segments (optional single initialization map). The server
decodes a real first-segment sample before creating the player session. Browser
codec compatibility and the rest of the episode still depend on the source.

Each playlist/redirect/resource URL passes public-address and pinned-DNS checks.
The browser gets local opaque resource URLs rather than upstream segment links.
Cookies, credentials and referrer state are not forwarded upstream. Every relay
request checks the current login and profile, including after a segment fetch;
logout, profile restrictions, expiry, feature disable and explicit Close revoke
access. The client clears buffered media on failed heartbeats or fatal playback
errors. Heartbeats run every ten seconds, including while paused.

Limits: 512 KiB playlists, 2,048 resources, 8,192 playlist lines, 16 MiB per
complete segment/init response, four player sessions per account, 16 globally and
four simultaneous segment transfers. Preparation has a 45-second deadline after
source inspection. Sessions expire after four hours or 90 seconds of inactivity;
stale entries are pruned on access/start. No media archive or background download
is created. Encrypted/DRM streams, live or low-latency playlists, byte ranges,
external audio/subtitle renditions and unsupported tags are rejected explicitly.

Once actual playback begins, pause/heartbeat/close save the viewing position.
Loading metadata without playing does not create watch history. A completed item
starts at the beginning next time; subsequent close/heartbeat does not overwrite
completion. Reopening a source checks it again and restores the saved position.
Changed title/series/season/episode metadata resets resume instead of applying an
older episode's position. Failed sources keep their previous saved position.

**Recently played online** is on the WebTV page and refreshes when a video is closed. It lists the latest 20 entries; up to 200 per account are retained with
metadata independently of the discovery cache, and removed with the account.
It is separate from the library's **Continue watching** and **Up next**. [Statistics](statistics.md) count both.

**Save video**, on a search result or in the player, keeps a video under **Saved videos** in WebTV, on every
device you sign in on (at most 500). MBL also remembers your last 20 searches; **Clear searches** forgets them.
Both belong to your account and are not shown to anyone else. Emptying the search field brings the lists back.
Apps use `/api/v1/online/saved` and `/api/v1/online/searches`; the last channels in Live TV are in
`/api/v1/livetv/recent`.

For a Chromecast, send its `profile` when starting a playback, and add the answer's
`castToken` as `?token=` to the stream and subtitle addresses. `height` is the
picture's height, when known.

REST: POST `/api/v1/online/playback`, PATCH/DELETE
`/api/v1/online/playback/{id}`, authenticated manifest/resource GETs, and GET
`/api/v1/online/history`. MCP `get_online_history` reads the caller's history.
Interactive session/relay routes are documented MCP exclusions.

## Search everywhere

The general **Search**, in the web app and in TV mode, looks through your libraries while you type. Press
**Search** to look in karaoke (the song book, USDB, songs with lyrics and YouTube) and in WebTV as well.
WebTV's part includes the search engines and the plugins that find videos. Each place shows its results when it
answers, and a video plays on the search page.

The buttons under the search field choose which places are asked. They are all on to begin with, and your choice
is saved on your account. Only places an administrator has set up are shown, and an account that may not search
outside the server has the song book only. Your words are sent to these places when you press **Search**, not
while you type.
