> **Archived 2026-12-03.** Kept as history; open items moved to [the backlog](../backlog.md).

# Later: co-watching, NPU context, subtitles, movie night and Arr links

Requests from the user on 2026-11-19. Everything went into 1.4.0 (decision
2026-11-21). Done on 2026-11-21: item 1 (screenshots, also for the assistant),
2 (NPU context, tried on a Hailo-10H; Hailo-8 not tried), 2b (subtitle search;
speech matching followed in 1.4.1), 3 (guests at movie night), 4 (Arr links),
5 (scheduled movie night; notices in an open tab, web push not done), 6
(database maintenance; orphaned cache files not done) and 7 (missing episodes
and films; grey rows in the season list not done), plus an editable menu (a new
request). See AGENTS.md.

The foundation (2026-11-19): chat between viewers and AI companions, the modes
on / replies only / off, dialogue from subtitles in `live_context`, MCP
`read_companion_chat`. See `docs/book/src/ai-companion.md`.

## Still open from this list

- Web push (VAPID) for movie-night notices; today they need an open tab.
- Grey "Missing" rows in a show's season list.
- Removing orphaned cache files (images, trickplay, subtitles, downloads).
- Re-timing a downloaded subtitle automatically (today the player's **Match
  subtitles to speech** does it on demand).
- Trying the NPU context on a Hailo-8.

## 1. Screenshots to the AI with a chosen interval (done)

- The server takes a frame from the running session at the current position,
  at an interval the viewer chooses (off, 30 s, 1 min, 5 min).
- The companion can fetch it over MCP (`get_companion_frame`), scaled down to at
  most 768 px, as JPEG.
- Never a frame after the current position, the same spoiler rule as for
  dialogue.
- The choice is in the chat panel next to the comment mode. Off by default,
  since the picture leaves the server for an external AI.
- One FFmpeg seek per interval and session, one at a time, so a busy server
  skips rather than piles up work.

## 2. NPU analysis as context, on Hailo-8 and Hailo-10H (done on 10H)

- The scene analysis (objects, VLM description, colour guess) is part of
  `live_context`, so the AI can get a text description instead of a picture.
- Tried on real hardware: the Hailo-10H on the Pi. Hailo-8/8L has not been tried;
  GenAI/VLM only exists on the 10H. A Hailo-8 uses detection only.
- Acceptance: descriptions were compared with the pictures, not just checked
  for successful calls. Frigate ran at the same time.
- Without an NPU the colour heuristic is clearly marked as a guess.

## 2b. Downloading subtitles in MBL (done)

- Search and download subtitles (OpenSubtitles) from the title page and the
  player, with a language choice. Saved as a sidecar next to the media; appears
  as a track without a rescan.

## 3. Movie night whoever is signed in (done)

- Matchmaker requires membership per account (migration 0009). The request:
  anyone in the household can join with a name.
- The host creates a movie night and shares a link or code. Guests enter a name
  and vote without an account. A guest's vote is bound to a token from the link,
  not to a self-reported name (the mistake 0009 fixed).
- Guests only see titles the host's profile may see (ACL and age limit).

## 4. Links to Sonarr, Radarr and Lidarr (done)

- An "Open in Radarr/Sonarr/Lidarr" link on requests and titles, only for
  services that are configured.
- Straight to the title when it is known, otherwise to the service's start page.
- Administrators only, since the link reveals an internal address.

## 5. Scheduling a movie night with a notice to everyone (done, without push)

- Choose a time for movie night; everyone invited gets a notice to vote.
- Notice channels considered: web push (the PWA exists), WebSocket in open tabs,
  Home Assistant/MQTT, webhooks, the Android app when it exists. Done: open tabs
  and webhooks.
- Voting closes at the chosen time and the most liked title wins.

## 6. Scheduled database maintenance and cleanup (done, without cache files)

- A recurring job (time and interval can be chosen) runs `PRAGMA optimize`,
  `wal_checkpoint(TRUNCATE)`, `VACUUM` when fragmentation is high, and an
  automatic backup with pruning.
- Removal of entries without media files: items whose parts have all been
  missing for a chosen time, empty shows and seasons, old jobs. Not yet: image,
  trickplay, subtitle and download caches that no longer belong to an item.
- Always with a preview (count and examples) and confirmation, or the setting
  "remove automatically after N days". Missing files on unplugged disks and node
  libraries are not treated as deleted; a library root must be readable and not
  empty before anything is removed.
- MCP: preview and run with `dry_run`/`confirm` (`run_maintenance`).

## 7. Missing episodes and films (done, without grey rows)

- Episodes after the last one you have, and whole seasons, from TMDB's episode
  list; future, unaired episodes do not count.
- An overview per library, not only per show.
- Films in collections, for example part 2 of a trilogy.
- A **Request** button that sends missing items to Sonarr/Radarr through the
  existing requests.
- Not done: missing episodes as grey rows in the season list.
- Specials (season 0) and double episodes (`S01E05-E06`) do not give false gaps.

## Long-term list

### Voice chat with the companion in the apps

- For Android, Android TV, Quest and iOS, once each app exists.
- The viewer talks instead of typing: microphone access in the app, speech to
  text and spoken answers. The film is paused or turned down while someone
  talks.
- Speech to text can run locally: the Hailo-10H has Whisper (done in the web app
  since 1.4.0). Otherwise on the device or through the server.
- Text to speech on the device first (the server's Piper voices exist since
  1.4.1). Spoken answers can be turned off separately from the text chat.
- The microphone only while the viewer holds a button or has turned it on
  explicitly. Never constant listening, and a clear indicator while it is on.
