# Watch together and more media types (3.0 items 2 and 3)

The user asked on 2026-12-12 to build backlog 3.0 items "Synced group watching" and
"More media types" (audiobooks, books/comics, music like Plexamp). Branch
`claude/syncplay-media`. This plan records the design choices made without asking;
change them here if the user decides otherwise.

## Status (2026-12-12)

- **1 Watch together: built.** `mbl-service::syncplay`, routes `/api/v1/syncplay/…` (MCP
  exclusions), web `utils/syncPlay.ts`, `WatchTogetherBar`, `WatchTogetherButton`,
  `pages/Together.tsx`. Test `mbl-server/tests/syncplay.rs`. Not tried on real devices.
- **2 Audiobooks: built** (folder or `.m4b`, author from tags or the folder above, narrator
  and series tags, folder cover, parts in order, `next-episode` continues them, speed per
  book in the browser). Embedded covers not read yet.
- **3 Books and comics: built.** New crate `mbl-books` (EPUB 2/3, CBZ with ComicInfo, PDF
  page count/title), covers through the `zip:` artwork source, migration 0042
  `reading_progress`, `mbl-service::books`, routes `/api/v1/books/…`, web `BookDetail`,
  `pages/Reader.tsx`, `ContinueReadingRow`. Tests `mbl-scanner/tests/books.rs`,
  `mbl-server/tests/books.rs`. PDF pages are the browser's viewer, so the place in a PDF
  only follows MBL's own page buttons.
- **4 Music: built.** `mbl-analysis::sonic` (FFmpeg decodes 60 s from the body at
  11,025 Hz mono; own FFT; tempo from the onset autocorrelation with a 120 BPM prior,
  energy/dynamics/brightness/roll-off/flatness/pulse, Krumhansl key, 12-bin chroma;
  weighted distance where double time counts as close), migration 0043 `track_features`
  (one row per track, errors stored and not retried until `VERSION` changes),
  `mbl-db::repo::sonic`, `mbl-service::music` (radio from a track/album/artist,
  `pick` with chance and variety, a distance cut-off so a radio does not drift, mixes
  for-you/discover/upbeat/calm, `MusicAnalysisJobHandler` queued after music scans),
  routes `/api/v1/music/…` (MCP exclusions), Jellyfin Instant Mix uses the radio. Web
  `utils/crossfade.ts` (a detached copy of the ending track fades out, the next fades in;
  not between tracks of one album, not for HLS), **Radio** buttons, `MusicMixesRow` on
  Home. Differs from the design above: 60 s instead of 90 s, 11,025 Hz, no zero-crossing
  rate, no genre in the distance, and the crossfade copies the ending track instead of
  starting the next one in a second element (the player is replaced per track). Tests
  `sonic::tests`, `music::tests`, `mbl-server/tests/music.rs` (real FFmpeg audio),
  `crossfade.test.ts`. Not tried with a real music library.
- Also in this branch: automatic quality steps down after repeated stalls (local and Cast,
  `web/src/utils/autoQuality.ts`), and 1080p GPU conversions get a 720p level.

## 1. Watch together (synced group watching)

Like Jellyfin's SyncPlay: several people on their own devices watch the same title in
step. Each member plays through their own playback session (own quality, transcode,
subtitles and audio track); only position and play/pause are shared.

- **Groups live in memory** (`mbl-service::syncplay`), like Jellyfin's. A server restart
  ends them. At most 64 groups and 16 members a group.
- **Who sees what:** a group is listed to signed-in users who may see its current title
  (library access and age limit through `ItemService::get` with their own actor). Joining
  checks the same. When the group moves to a title a member may not see, that member is
  removed with a reason. Managed profiles may join.
- **Control:** every member may pause, play and seek (Jellyfin's default). The host
  (creator) or an admin can end the group and choose "only the host controls".
- **Transport:** one WebSocket per member, `GET /api/v1/syncplay/groups/{id}/socket`
  (bearer through `Sec-WebSocket-Protocol` like the player channel). The member sends
  `ping`, `ready`, `buffering`, `pause`, `play`, `seek`, `ended`; the server sends
  `pong` (clock), `state` and `left`.
- **State:** `waiting | paused | playing`, `positionMs` at server time `at`, the queue
  and its index. Playing state means: position = `positionMs + (now − at)`.
- **Play:** a member's play puts the group in `waiting` at the position; when every
  connected member reports `ready` (or after 8 s, members still not ready are marked
  lagging and catch up on their own) the server sends `playing` with `at = now + 500 ms`.
- **Buffering:** a member that buffers while playing pauses the group (`waiting`) until
  it is ready again, at most 15 s; then the group goes on without it.
- **Seek:** pauses the group at the new position (`waiting`) and resumes when ready if
  it was playing.
- **End of title:** the first `ended` for the current index moves the group to the next
  queue entry (or `paused` at the end when the queue is done).
- **Clock:** the client estimates the server clock offset from `ping`/`pong` (the
  sample with the shortest round trip of the last 8).
- **Drift:** more than 1 s off → seek; 0.12–1 s → playback rate 0.95/1.05 until within
  0.05 s.
- **API:** `GET/POST /api/v1/syncplay/groups`, `GET/DELETE /api/v1/syncplay/groups/{id}`,
  `POST …/join`, `POST …/leave`, `PUT …/queue`, `PUT …/settings`. MCP: exclusions
  (agents do not take part in group playback).
- **Web:** "Watch together" on the title page (start a group), a `/together` page with
  open groups to join, and a group bar in the player (members, who is buffering, leave).
  The player hooks in like the local remote does (`utils/syncPlay.ts` holds the pure
  logic and is unit-tested).
- **Not in this step:** Jellyfin apps' SyncPlay (`/SyncPlay/*` and their socket
  messages); Cast receivers as members.

## 2. Audiobooks

- New library kind `audiobook` and item kind `audiobook`. The book is a top-level
  `audiobook` item; each audio file is a `track` under it (so the audio player, queue,
  direct play and lyrics work as for music). A single `.m4b`/`.m4a` with chapters is one
  track whose chapters show in the player.
- Folder layout: `Author/Book title/…` or `Author - Book title/…` or a single file in the
  root; tags win (`album` = book, `album_artist`/`artist`/`composer` = author,
  `narrator`/`performer` tag or `comment` "Read by" = narrator, `series`/`mvnm` and
  `series-part`/`mvin` = series and number). Files in a book are ordered by disc, track,
  then file name (natural order).
- Authors, narrators and series are stored as tags (`author`, `narrator`, `series`), so
  the library can be filtered by them.
- **Position per book:** the book page shows "Continue part N at mm:ss" (the started
  part, else the one after the last finished; `GET /api/v1/items/{id}/next-episode`
  also takes audiobooks). Playing a book queues all its parts from there.
- **Speed:** 0.75–3× in steps, kept per book in the browser, applied with
  `preservesPitch`. The sleep timer already exists.
- **Chapters:** the player lists chapters (embedded chapters, else the parts) and jumps.
- Cover: embedded picture or `cover.jpg`/`folder.jpg` in the book folder.

## 3. Books and comics

- New library kind `book` and item kind `book`. Files: EPUB, PDF, CBZ (and comic
  folders are not books). CBR (RAR) is skipped: no RAR reader without a non-free
  dependency.
- The scanner does not run FFprobe for books; `mbl-scanner::books` reads the file:
  EPUB (container.xml → OPF: title, creators, language, description, series
  `calibre:series`/`belongs-to-collection`, spine, cover), CBZ (`ComicInfo.xml`:
  Series, Number, Title, Writer, Summary, Year; pages = image entries in natural order),
  PDF (page count and `/Title`/`/Author` from the trailer's info dictionary when not
  compressed; otherwise the file name).
- Series become a tag and the item's index, so a series sorts by number.
- Covers: EPUB cover image, the first comic page; stored as the book's poster artwork.
- **Reader** (`/read/:id`): comics page by page (server sends one page image at a time,
  ≤ 32 MiB per entry, zip entries checked like plugin packages); EPUB chapters from the
  file in a sandboxed iframe (`sandbox="allow-same-origin"`, no scripts, CSP
  `script-src 'none'`), with font size and previous/next; PDF with the browser's own
  viewer opened at the saved page.
- **Progress:** new table `reading_progress(user_id, item_id, locator, progress,
  updated_at)`; "Continue reading" on Home and the library; finished at ≥ 98 %.

## 4. Music like Plexamp

- **Sonic analysis:** a job `music.analysis` decodes up to 90 s from each track with
  FFmpeg (mono, 22,050 Hz) and computes a small feature vector: tempo, loudness (RMS
  mean and spread), spectral centroid, roll-off, flatness, zero-crossing rate and
  12 chroma bins. Stored per part and file revision in `track_features`; steps aside
  for playback.
- **Radio:** `GET /api/v1/music/radio?seed=<track|album|artist>` gives up to 50 tracks
  near the seed in feature space (features standardised over the library), not the same
  artist twice in a row, no repeats, a little randomness; genre match counts too.
  `GET /api/v1/music/mixes` gives mixes from recent plays and calm/energetic mixes.
  Tracks without analysis fall back to genre/artist neighbours.
- **Crossfade:** 0–12 s, a user preference; the web player starts the next track in a
  second audio element and fades both (direct play only; transcoded tracks switch
  without crossfade).
