# Code and UI review 2026-10-27

This is the report of the October 2026 review of the server and web app, and
of the 25 batches of fixes that followed (2026-10-28 to 2026-10-29). It was
translated from Swedish on 2026-11-26 and the batch notes were condensed; the
full original notes are in the Git history of this file and in AGENTS.md. The
current list of open areas is [remaining-work.md](remaining-work.md).

## Scope and conclusion

The existing Rust server and SolidJS web app were reviewed against
`IMPLEMENTATION.md`, mainly M2/M3/M6–M10. Native Android/TV/VR clients (M11)
were not included. Ticked boxes in the documentation and milestone names in
tests were not taken as proof of working product flows. No full security
certification or hardware/network testing was part of the review.

The web app had a usable base for libraries and playback, but **not all of the
specified web functionality existed**. Several later milestones consisted of
APIs and data models, or helper functions without a connected user journey.

## Findings fixed in the first round

| Finding | Effect before the change | Change |
|---|---|---|
| Items in collections and public playlists were read without library/age filters | Restricted users could see protected item ids and counts, and add forbidden ids to their own playlist | Shared SQL filtering via `ItemFilter`, filtered counts and a check when adding. HTTP regressions in `crates/mbl-server/tests/audit.rs`. |
| A new TOTP setup reset an active 2FA | A setup call turned the factor off and replaced the secret | Refused with 409 while the factor is active. |
| The login form had no TOTP field | Accounts with 2FA could not sign in from the web | A code field passed to the API. |
| Choosing a profile changed no server session; PIN `0000` was checked locally | Users believed another profile and its rights/history were used | The local PIN stub was removed. (PIN-based switching followed on 2026-11-17.) |
| No web view for account security and sessions | No way to turn on 2FA or sign out other devices | `/account`: TOTP and device sessions. |
| No web view for remote access | Server policies could not be managed from the web | `/admin/remote`. |
| No web view for collections/playlists | The CRUD API could not be used from the UI | `/collections`. |
| Audio/subtitle choices on the detail page were ignored at start | Wrong language or subtitles | The choices are passed to the player and the API; the version picker chooses the right part. |
| Direct play could be chosen for another embedded audio track | The browser played its default language despite the server's decision | DirectStream/remux for a non-default audio choice. |
| The detail view loaded only on mount | Navigating between titles could show the previous one | Reactive reload on the id, with protection against late answers. |
| Restart sent no start value | The saved position could be reused | Explicit `startMs: 0`. |
| The player could be reused across titles; late session answers leaked | An earlier session could live on | A keyed player and closing sessions that arrive after unmount. |
| Libraries stopped at the first 200 items | Larger libraries looked incomplete | Cursor-based **Load more**. |
| Search results could be overwritten by older calls | Results did not match the query | Version checks in search and the command palette. |
| Watch state and several Live TV mutations treated HTTP errors as success | False success messages | The API client's `error` is checked first. |
| The Live TV button opened no player and never released the tuner | No viewing; the tuner filled up after repeated clicks | A player for compatible HTTP/HLS sources, release on close/channel change. (The server relay followed in batch 18.) |
| The guide mixed seconds and milliseconds | Wrong dates and programmes outside the grid | Milliseconds throughout. |
| DVR conflicts were only checked per channel, without padding | Overbooking across channels on the same tuner | Peak concurrency per tuner across all channels, with padding. |
| WAN sharing forced at least 1.5 Mbps even under a lower budget | The sum could exceed the upload limit; zero did not mean unlimited | The budget is respected; zero means unlimited. |

Also: an explicit `partId` must belong to the requested `itemId`; the worker
view handles HTTP errors.

## Review of the Chromecast commit `d05a03f`

The commit's player-registry tests exercised HTTP registration and the command
bus, not an SDK client or a physical receiver; the documentation described more
than the code did. Fixed in the review:

| Priority | Finding | Fix |
|---|---|---|
| P1 | Progress and stop read the paused local video's time while casting | The receiver's position is used. |
| P1 | A cancelled Cast dialog left the local video paused and could open a second native picker | The local state is restored. |
| P1 | `DELETE /players/{id}` was never called; late heartbeats could re-register a disconnected player | Disconnect cleans up and unregisters in order. |
| P1 | No CORS on HLS manifests/segments and subtitle/direct routes | CORS/preflight limited to media routes, with tests. |
| P2 | The SDK subscription used an undocumented event | `ANY_CHANGE`. |
| P2 | `volumeLevel || 1` showed a muted receiver at full volume | A nullish default keeps zero. |
| P2 | Play/pause was a blind toggle; mute, seek and volume changed the local video | Idempotent controls aimed at the active receiver. |
| P2 | The native fallback was marked connected without following its state | Native events are followed. |
| P2 | Artwork used the wrong `Image` constructor | Fixed. |
| P2 | Subtitle, speed and night-mode controls looked active but only affected the local video | Disabled while casting. |

Open Cast obstacles at the time (all later addressed): a receiver profile/MIME
(own receiver and profiles, P1–P3), a real command transport and owner isolation
(ADR 0007), URLs from localhost/proxies (`public_url`), subtitles and track choice
on the receiver. The commit also removed the `1.0.0` heading from the changelog;
it was restored.

## Coverage against the specified interface (October 2026)

Status as found in October; the right column notes what changed since.

| Specification | Status then | Since then |
|---|---|---|
| M2 setup, libraries, browsing, search, watch state | Present | Library editing and scan status added. |
| M3.2 themes/accent | Present | Preferences follow the account. |
| M3.3 Storybook/axe | No complete chain | Still open. |
| M3.5 responsive navigation | Partly | Tablet rail, mobile bottom bar, editable menu. |
| M3.6 home and hub order | Partly | Save errors handled. |
| M3.7 detail view | Partly | Choices before Play; title logos and extras still open. |
| M3.8 player | Partly | Quality, audio sync, Up Next, statistics, track changes. |
| M3.10/M10.6 languages and accessibility | Partly | 23 languages with a coverage test; a manual accessibility pass is open. |
| M6.1/M6.2 profiles, ACL, age limits, PIN, invitations | Partly | Permissions dialog, invitations, PIN switching. |
| M6.2 API tokens and devices | Partly | Network limits in the token form. |
| M6.3 2FA | Basic flow added | Reason messages on the login page. |
| M6.8/M6.11 remote access | Partly | Diagnostics with real checks; ACME in the web. |
| M7.3 music | Missing | Queue, album/artist play, lyrics. |
| M7.5 photos | Missing | Timeline, lightbox, slideshow. |
| M7.6 collections/playlists/editions | Partly | Smart filters, ordering and extras still open. |
| M7.7 metadata editing | Missing | Editor with locks, re-match and artwork. |
| M7.8/M7.17 subtitles | Partly | Search/download, speech matching; generation open. |
| M7.9/M7.10/M7.13 DLNA/Cast/remote | Partly | DLNA server, own Cast receiver, remote control, linked servers. |
| M7.11 webhooks, jobs, dashboard | Missing | Webhook admin, diagnostic logs, maintenance. |
| M7.15 Home Assistant MQTT | Not wired | Wired (2026-11-01). |
| M7.16 AI companion | Missing in the player | Chat, modes, built-in companion, TV comments. |
| M7.18 X-Ray, recap, sleep guard, clips | No complete journey | Recap and scene search; the rest open. |
| M7.19 Matchmaker | Missing | Movie night with guests and scheduling. |
| M7.20 requests/Arr/storage | Missing | Requests with Radarr/Sonarr/Lidarr and storage check. |
| M8.8 workers/nodes | Partly | Real offload and storage nodes. |
| M9 guide/tuners/DVR | Partly | Relay, DVR engine, playback, series rules, retention. |
| M9.6 online plugins | Demo data | WebTV/WebDrama real; YouTube/Spotify still demos. |
| M9.7 virtual channels | Partly | Still open. |
| M10.5 Plex/Jellyfin migration | API only | Import dialog on the account page. |

## Server findings and priorities (October 2026)

1. **P1:** live tuner reservations needed an owner, session id and timeout — done (leases, batch 18/21).
2. **P1:** the DVR needed a real recording engine and atomic reservations — done (batches 18–25).
3. **P1:** session/participant isolation for Companion and Matchmaker — done (migration 0009, owner checks).
4. **P1:** WAN bandwidth was not an end-to-end policy — done (classification at start, saved budget, pacing).
5. **P1:** claimed Hailo inference was a heuristic — real NPU inference added 2026-11-02, and the colour heuristic is labelled as such.
6. **P2:** demo/fallback shown as success (node mock catalogue, trickplay placeholders, online demo streams) — nodes and trickplay are real; online demos are labelled.
7. **P2:** error handling and accessibility — error handling done in many views; an accessibility pass is open.
8. **P2:** tests with more value — new tests mount real components and use real FFmpeg.
9. **P1:** the progressive audio stream did not own its FFmpeg process — fixed.

A machine snapshot is in [`2026-10-27-api-ui-inventory.json`](2026-10-27-api-ui-inventory.json):
181 OpenAPI operations, 94 of which matched literal API client calls in the web
app at the time. This is **not** a coverage percentage.

## Fix batches (condensed)

| Batch | Area | Summary |
|---|---|---|
| 2 | Requests, history import | Web flows for media requests and Plex/Jellyfin history import with error/retry handling. |
| 3 | Profile permissions, PIN | Admin dialog for libraries, managed status, age limit and PIN; explicit `null` removes an age limit. |
| 4 | Invitations | One-time links; account creation, permissions and consumption in one transaction. |
| 5 | Token networks, languages | LAN/Tailscale/WAN per token; fr/es accepted by the server. |
| 6 | Quality, audio delay | Quality limits with renegotiation at the current position; local audio delay (later replaced). |
| 7 | Transcode admission | Capacity check and start serialised; a full server refuses without killing the old session. |
| 8 | Up Next | Next episode across seasons, opt-in auto-continue, shared stop promise. |
| 9 | Cast auto-continue | Continue only after PLAYING → IDLE/FINISHED of the current load. |
| 10 | Photos | Timeline, lightbox, slideshow, filtered counts, image MIME types. |
| 11 | Player statistics | Owner-bound session diagnostics in REST/MCP. |
| 12 | Audio sync | Server-side −10..+10 s in FFmpeg, kept through quality and Cast. |
| 13 | Seek previews | Real keyframes, idle jobs, versioned cache. |
| 14 | Tracks | Audio and subtitle changes during playback, correct burn-in, silent videos. |
| 15 | Start readiness | `waitForReady`; failed candidates cleaned up; positions re-read at switch. |
| 16 | Session maintenance | Periodic maintenance, heartbeats during pause, Resume playback after expiry, clean shutdown. |
| 17 | HLS recovery | At most two app retries per source with deadlines; permanent errors stop with Retry. |
| 18 | Live TV relay | Server-owned HLS relay, shared encoder budget and tuner reservations with the DVR. |
| 19 | DVR playback | Finished recordings published into a managed library and played in the normal player. |
| 20 | DVR scheduling | Owners, series rules over 14 days, conflicts, retention against real files. |
| 21 | Live TV profiles | Sign-in/rating checked throughout; age-limited profiles bound to one programme. |
| 22 | Partial recordings | Probed duration decides Completed/Partial/Failed; hanging sources stopped at the end. |
| 23 | Retry and disk guard | Retry keeps owner/rule/retention; a read-only preview; disk reserve and size limit. |
| 24 | DVB subtitles, radio | Subtitle tracks kept; radio becomes playable tracks; `hvc1` and `aac_adtstoasc` fixes. |
| 25 | Recovery and cleanup | Recover saved media from Failed recordings; persistent deletion tombstones. |

After batch 25 the whole workspace passed 411/411 Rust tests and 155 web tests,
with Clippy, SQLx, cargo deny, OpenAPI, tokens and MCP parity green. Physical
tuner/browser/Cast/WAN/Windows acceptance was not part of it.
