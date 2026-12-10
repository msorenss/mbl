# Metadata edge cases and a statistics page (3.0, items 5 and 6)

Asked for by the user on 2026-12-10, right after the Jellyfin API (item 1). Items 2–4
(synced watching, more media types, sign-in and remote access) stay in the list.

## Item 5 — metadata edge cases

### 5a. Theme songs and backdrop videos

The Kodi/Jellyfin/Plex layout, read by the scanner in film and series libraries:

- `theme.<audio>` (mp3, flac, m4a, ogg, opus …) in a film's or a series' folder, and any
  audio file in a `theme-music/` folder there → extra of kind `theme`.
- Video files in a `backdrops/` folder → extra of kind `backdrop`.

Audio files are otherwise ignored in film/series libraries, so the walker lets these
names through. Series get extras too (until now only films had them): the owner of a
file is the series whose episodes lie under the folder.

The title page plays the theme song quietly (once, fading in, stops when leaving or
starting playback) when the user's setting **Play theme songs** is on (default off on
phones, on in TV mode); backdrop videos replace the backdrop picture, muted and looping,
when **Play backdrop videos** is on (default off). Jellyfin apps get them through
`ThemeSongs`/`ThemeVideos`/`ThemeMedia`.

### 5b. Alternative episode orders

A per-series setting `episodeOrder`: `aired` (default), `absolute`, `dvd`, or a TMDB
episode group id. TMDB has the orders as "episode groups" (types: 2 absolute, 3 DVD,
4 digital, 5 story arc, 6 production, 7 TV), so no TVDB key is needed.

- The files keep their numbers; the order says what those numbers mean. `absolute`
  without a group counts aired episodes of seasons 1… in order.
- The matcher maps each local (season, episode) to TMDB's aired (season, episode) and
  takes title, overview, still and rating from there.
- The metadata editor of a series lists the orders TMDB has for it; changing it queues
  a refresh.

### 5c. Anime metadata from AniList

A per-library setting **Anime metadata (AniList)**. For series and films in such a
library the matcher searches AniList (public GraphQL, no key, ≤ 90 requests a minute)
by title and year, stores the AniList id, adds the AniList score as a rating (source
`anilist`), and fills fields TMDB left empty (title, overview, genres, year, poster,
banner as backdrop). NFO `<uniqueid type="anilist">` is read.

AniDB is not used: its HTTP API needs a client registered by the user and bans
addresses that ask more than once every two seconds, and finding a title needs its
daily title dump. A plugin can add it later.

## Item 6 — statistics page

`watch_history` has user, item, start, stop, method, client and network for every
playback that was confirmed. Migration adds what Tautulli-style pages need: `device`
(device or browser name), `position_ms`, `played_ms` (time actually playing, from the
progress reports), `video` and `audio` (copy/transcode), `bitrate`, `width`/`height` of
what was sent, `reasons` (why it was converted). Older rows keep nulls.

`GET /api/v1/stats?days=&userId=` (admin; members may see their own with `userId` = self):

- totals: plays, hours, distinct titles, users;
- per day (plays, hours) for a chart;
- by hour of day and day of week;
- top titles (films, series by episode plays, music by artist), top users;
- by device/client, by method (direct play / direct stream / transcode) with the most
  common reasons, by network (home / remote);
- recent plays (user, title, device, method, started, played).

Web: **Administration → Statistics** (range 7/30/90/365 days, user filter); every member
sees **Account → My statistics** with their own. MCP: `get_statistics` (read, admin for
others).

## Status (2026-12-10)

Built, on branch `claude/jellyfin-api`:

- 5a: parser `ExtraKind::Theme`/`Backdrop`, the walker lets theme audio through, series
  own extras (`media::shows_under_folder`), `ExtraLink.partId`. Web `ThemeMedia.tsx`:
  buttons instead of a setting (kept per browser in `mbl.title.themeSongs` /
  `mbl.title.backdropVideos`, off by default), the song fades to 0.35 volume, nothing
  plays while the player is open. Jellyfin `ThemeSongs`/`ThemeVideos`/`ThemeMedia`.
- 5b: migration 0041 `media_items.episode_order`; `mbl-metadata::episode_order`
  (`group_map`, `absolute_map`), TMDB `episode_groups`/`episode_group`; the matcher maps
  each file's (season, episode) to the aired one and fetches aired seasons as needed;
  season text and posters only for the aired order. REST `GET/PUT
  /api/v1/items/{id}/episode-order` (admin, MCP exclusion); web tab **Episode order** in
  the metadata editor.
- 5c: migration 0041 `media_items.anilist_id`; `mbl-metadata::anilist` (750 ms between
  requests, exact title, year ±1); library setting `animeMetadata`; rating source
  `anilist` (provider `anilist`); setting `anilist_base_url` for tests.
- 6: migration 0040 adds `device`, `position_ms`, `duration_ms`, `played_ms`, `reasons`
  to `watch_history` (not video/audio/bitrate/size: the session's reasons say why it was
  converted, and that was enough for the page). `played_ms` sums the gaps between
  progress reports while playing, at most 30 s each. Jellyfin direct plays are written on
  `Sessions/Playing/Stopped`. `mbl-db::repo::stats`, `mbl-service::stats`,
  `GET /api/v1/stats`, MCP `get_statistics` (93 admin tools). The page is `/stats` for
  everyone (members see themselves) rather than an admin page plus an Account page.

Not done: AniDB; TVDB orders (TMDB's groups cover DVD/absolute); bitrate and resolution
per play.
