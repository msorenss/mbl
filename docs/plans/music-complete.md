# Music, finished: artwork, metadata, quick start, karaoke

The user, 2026-12-19: "we finish everything with music first. Album covers and artists? Metadata
for that too. So finish music and karaoke before we start anything else." Branch
`feat/karaoke-lyrics` (karaoke view `7073a5f`, online lyrics `4814a2e`).

## What is missing today (checked 2026-12-19)

- **No album covers and no artist pictures at all.** The scanner keeps folder pictures only
  for books and audiobooks (`write.rs` `folder_cover`); pictures embedded in music files
  are never read. The CC demo library on the Pi has an embedded JPEG in every MP3, and MBL
  shows none.
- **No genres for music.** The demo files are tagged `genre: Electronic`; the album and its
  tracks have none (`write_track` does not read `genre`).
- **No online music metadata.** `mbl-metadata::musicbrainz` (artist/release search, Cover Art
  Archive URL, 1 request/s) exists but nothing calls it; `MetadataWorker::match_item` skips
  artists and albums ("arrives in M7.1").
- **Too many taps to start music** (the user); which steps is still to be found out.
- **Karaoke** not tried in a browser.

## Phases

### M1 — Local artwork and tags (no internet)

- Album cover, first match wins: a picture in the album folder (`cover`, `folder`, `front`,
  `album`, `albumart`, `<album name>`; jpg/jpeg/png/webp), else the picture embedded in the
  album's first track (ID3 `APIC`, FLAC `PICTURE`, MP4 `covr`, Ogg `METADATA_BLOCK_PICTURE`),
  as a new artwork source `embedded:<path>` read with the pure-Rust `lofty` crate (front
  cover preferred, ≤ the existing image size cap).
- Artist picture: `artist.*` or `folder.*` in the artist folder (the album folder's parent,
  only when the album folder sits inside a folder named like the artist, so a flat
  `Music/Album/` folder never makes the library root a picture), and `artist.*` in the album
  folder.
- Genres from the `genre` tag (split on `;`, `/`, `,` and NUL) on the track, collected on its
  album and artist; MusicBrainz ids from tags (album, artist, release group) kept for M2.
- Tracks show their album's cover where they have none of their own (web, Jellyfin,
  Subsonic `coverArt`).

### M2 — Online metadata (done 2026-12-19; offline when the library uses only NFO files)

- **MusicBrainz**: album → release group/release (artist + album + year + track count, or
  the tag's id), with type (album/EP/single/compilation), first release date, label,
  genres/tags; artist → id, type, country, life span, genres.
- **Cover Art Archive**: the front cover when the album has none locally.
- **Wikidata → Wikipedia/Wikimedia Commons**: through MusicBrainz's URL relations, the
  artist's picture (P18) and a short biography (Wikipedia summary in the server's language,
  English otherwise), with attribution and the licence shown.
- 1 request per second to MusicBrainz with MBL's User-Agent; results cached in the item
  like TMDB data; field locks respected; refresh from the title page.

### M3 — Pages

- Music library: albums and artists as cover grids; artist page with picture, biography,
  genres and albums by year; album page with cover, year, type, label, genres, length and
  tracks; play/shuffle buttons in reach.
- TV mode and the Jellyfin/Subsonic APIs get the same pictures.

### M4 — Start music with fewer taps (done in the web, 2026-12-19)

- Was: library → artist → album (a TV-style page with "Episodes") → a track's own page → Play.
  Now: the music library shows album (or artist) covers with a ▶ on each, so one tap plays an
  album; on an album page one tap on a track plays it and the rest of the album after it.
- The player shows the cover large and blurred behind everything (also behind the
  visualiser), with artist · album under the title; the music pages have the cover as a
  blurred background.

### M5 — Karaoke, tried

- Karaoke view with the visualiser and online lyrics in the browser pane (muted) against a
  throwaway server with a real word-synced song, and in TV mode.

### M6 — Cast music and books from the phone (the user, 2026-12-19)

- From a phone, music and audiobooks (and the reader's page?) go to a Cast device or a TV
  running MBL, like films do today: check what the web and the Android app lack (Cast of
  audio-only items, the queue sent along, cover and title in the receiver's media info).

What was missing (checked 2026-12-19): the web and the Android app both refused speakers
without a screen ("cannot show video") even for music; Cast got film metadata (title only,
no artist, album or cover, and a cover URL would need a sign-in the receiver cannot send); the
web's queue stopped on the TV after one song; the Android app's music screen has no Cast
button at all. The reader's page is not cast (a TV running MBL opens the book itself).

Built on the web and server (2026-12-19): `PlaybackResponse.coverUrl` (without video) →
`GET /api/v1/stream/cover/{partId}?token=` (stream token, the album's or book's poster,
CORS `*`); speakers give `audioOnly` and play only titles without video (`requireVideo`);
`MusicTrackMediaMetadata` / `AudiobookChapterMediaMetadata` with artist/album or authors/book
(`castMetadataFor`); a queue steps on to the next title on the TV (`onQueueStep(delta,
castFirst)`). Not tried on a real Chromecast, Nest Hub or speaker. Android: still to do in
MBL-Android (Cast button in `MusicScreen`, music metadata and `coverUrl` in
`CastPlayback.start`, speakers for audio, the next part or song on `IDLE_REASON_FINISHED`).

### M7 — Lyrics and progress on every device in the session (the user, 2026-12-19)

- Someone who cannot see the TV follows the song on their own phone or headset: title,
  cover, progress and the lyrics line (word by word in karaoke), from the playing device's
  position. Builds on watch together's clock sync (`utils/syncPlay.ts`) or the player
  registry: a "follow" view that shows without playing sound.

Built (2026-12-20, branch `feat/music-follow`): on karaoke rooms, which already carry the clock,
the title and the lyrics. **Follow on another device** in the music view opens a room
(`KaraokeHost follow`, QR link `/sing/<code>?mode=follow`); the join page shows cover, artist
and album, a progress bar and lyrics (`LyricsPanel` inline, no microphone), with a Follow/Sing
choice kept in `mbl.karaoke.joinMode`. Guests read `GET /api/v1/karaoke/guest/info` and
`…/guest/cover` (as the host); signed-in people read the item themselves (`followInfo.ts`). A
queue step hands the room to the next player (`carryRoomToNextTitle`), so phones stay through an
album or a book; this also keeps karaoke rooms open between songs. Not on Android/Quest yet;
watch together is not used, since it would play the sound on every device.

## Next round: karaoke with device microphones (study first)

- How to keep a phone's microphone in step with the TV: each device's delay (mic → network →
  TV mix) measured and taken off, clocks synced like watch together, and levels normalised;
  see the backlog's karaoke item. To be thought through after M1–M7.

## Not in this round

- Phones as karaoke microphones and karaoke battles (backlog §1).
- Paid or keyed sources (Fanart.tv, TheAudioDB, Last.fm, Discogs); a plugin candidate.
