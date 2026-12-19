# Music, finished: artwork, metadata, quick start, karaoke

The user, 2026-12-19: "vi gör klart allt med musik först. album covers och artister? Metadata
för det också. Så kör klart musik och karaoke innan vi börjar något annat." Branch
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

### M2 — Online metadata (free sources, no keys; on per music library, default on like TMDB)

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

### M4 — Start music with fewer taps

- Find which steps the user means (album → track → player → play?), then: one tap on a track
  plays it (and the album after it), play buttons on album and artist cards, no extra
  confirm, and the player opens playing.

### M5 — Karaoke, tried

- Karaoke view with the visualiser and online lyrics in the browser pane (muted) against a
  throwaway server with a real word-synced song, and in TV mode.

## Not in this round

- Phones as karaoke microphones and karaoke battles (backlog §1).
- Paid or keyed sources (Fanart.tv, TheAudioDB, Last.fm, Discogs); a plugin candidate.
