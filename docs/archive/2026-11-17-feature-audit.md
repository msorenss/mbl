> **Archived 2026-12-03.** Kept as history; open items moved to [the backlog](../backlog.md).

# Feature audit before the apps (2026-11-17)

Purpose: find features that exist in the API, settings or documentation but do
not work from end to end. Method: OpenAPI compared with the web app's calls, a
search for functions that are never called, and reading the service code. Does
not replace physical acceptance.

Status 2026-11-26: everything below except B8 (downloads, waiting for the
Android client) was fixed between 2026-11-17 and 2026-11-19; see the sections at
the end.

## Not working at all (the code exists but is not wired up)

| # | Feature | Finding |
|---|---|---|
| A1 | Webhooks | `WebhookService::dispatch_event` was called nowhere. Webhooks could be created via the API but were never sent. No admin view. |
| A2 | Radarr/Sonarr | `RequestService::forward_to_arr` was never called and there were no Arr settings. An approved request led to no download. Sonarr also needs a TVDB id, not a TMDB id. |
| A3 | DLNA/UPnP | The `dlna_enabled` setting was saved (default *on*), but no SSDP announcement or ContentDirectory started. `mbl-remote::dlna` was only used by the player registry. |
| A4 | Companion reactions | Reactions were sent on a broadcast channel nobody listened to; the player never showed them. `current_subtitle_cue` and `current_chapter` were always empty. |
| A5 | Intro/credits analysis | Audio fingerprinting for intros and black frames/silence for credits only ran from a manual API call without a UI. No job after scanning; "Skip Intro" only showed when the file had chapters. |

## Backend exists, no way to use it in the web app

| # | Feature | Missing |
|---|---|---|
| B1 | Quick Connect (TV/app sign-in) | No page where a signed-in user approves the code. Blocks app/TV sign-in. |
| B2 | Profile switching | The profiles page sent you to sign-in; PIN verification (`/users/{id}/pin/verify`) was unused. |
| B3 | Remote control | `/players/{id}/command` unused; no view to control another player. |
| B4 | Music | Tracks played in the video player. No queue, album/artist playback, audio mini player or lyrics (`/items/{id}/lyrics`). |
| B5 | Metadata | No APIs or views to edit, lock fields, re-match or choose artwork, despite field locks in the database. |
| B6 | Matchmaker | The whole flow (create, join, vote) had no web view. |
| B7 | AI features | Scene search, indexing, recaps and the benchmark had no web view. |
| B8 | Downloads | The offline API (for the apps) has no web view; acceptable until the Android client exists. |
| B9 | Requests | Missing episodes and the hardlink analysis had no view. |
| B10 | Live TV | Channel editing (`PATCH/DELETE /livetv/channels/{id}`) had no view. |

## Partly

- Online providers: YouTube and Spotify are marked as demos and cannot play.
  WebTV/WebDrama works.
- Virtual channels: still open (library choice, transitions between titles).
- Remaining-work items 22–24 (languages, accessibility, settings) were unchanged
  at the time.

## Out of date in `remaining-work.md` at the time

- 03 Workers/nodes: real offload and storage nodes implemented 2026-11-17.
- 11 Home Assistant: MQTT lifecycle and commands implemented 2026-11-01.
- 16 Requests: TMDB search existed; Arr delivery was missing (A2).
- 19 Remote access: diagnostics with real checks 2026-11-17.

## Fixed 2026-11-17

- B1 Quick Connect: approval page `/connect`, a lookup step, a one-time token, no
  session before the claim, a limit on pending codes.
- B2 Profile switching: PIN-based switching to managed profiles, the old session
  ends, a PIN lockout; `hasPin` was always `false` in the profile list.
- A5 Intro/credits: a background job after scanning with `marker_analysis`
  (migration 0018); FFmpeg stops when the job is cancelled.
- A1 Webhooks: events for playback and scanning, signed delivery with a retry, a
  test call and an admin view.

## Fixed 2026-11-18

- A2 Radarr/Sonarr: settings with a connection test (root folder and quality
  profile fetched from the service); approving adds the title and starts a
  search; Sonarr is looked up via `tmdb:`; a title already added is not added
  again; errors leave the request pending with the reason; a request becomes
  available when the title is in a library; a decline button. The old
  `forward_to_arr` sent wrong fields and was never called; removed.
- Lidarr: requests for artists and albums (migration 0019), music search via
  Lidarr's lookup, adding via API v1 with a metadata profile. An album is added
  with its artist unmonitored so only the album is fetched. Availability is
  matched by name since the scanner only stores MusicBrainz ids for tracks.
- Profile switching: PINs work for ordinary (non-admin) accounts with a PIN.
- Translations: every visible text is translated into 22 languages;
  `web/src/i18n/coverage.test.ts` fails on a missing translation.
- A3 DLNA (evening): SSDP on UDP 1900 (starts and stops with the setting),
  device and service descriptions, ContentDirectory Browse with paging,
  ConnectionManager, accepted GENA subscriptions, media with Range and DLNA
  headers. The admin chooses libraries and a rating limit; off by default; LAN
  clients only. No transcoding, cover art or subtitles yet; not tried on a TV.
- B5 Metadata: field editing with locks, re-matching to a chosen TMDB entry and
  choosing a poster/backdrop from TMDB.
- B4 partly: lyrics in the player.

## Fixed 2026-11-19

- A4 Companion: reactions are kept per session (latest 50, in memory) and shown
  in the player; the current chapter is filled in. (Dialogue lines followed the
  same day.)
- B3 Remote control: the web player registers and takes commands; `/remote` and
  **Play on device**.
- B4 Music: queue (play all, shuffle, add to queue, continue through the album,
  previous/next).
- B6 Matchmaker: `/matchmaker` with a shared link, the same order for everyone
  and the number of members.
- B7 AI: scene search `/discover`, indexing a whole library as a background job,
  a speed test and "Previously on…" on show/season pages.
- B9 Requests: missing episodes on the show page and the storage check.
- B10 Live TV: channel editing and deletion for admins.
- Remaining: B8 downloads (waiting for the Android client). None of the above
  was tried on physical devices at the time.
