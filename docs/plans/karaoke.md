# Karaoke: lyrics that lead, quieter vocals, scores, every device

The user (2026-12-19): "hur svårt är det med riktig progress med betoning på det ordet som ska
sjungas … Skulle det kunna gå att få att man tävlar med poäng … Hade varit nice om alla
enheter kunde vara med från webb, mobile och vr". Then: lyrics should also be visible during
ordinary music playback, not only in karaoke.

What exists before this plan (branch `feat/karaoke-lyrics`): synced lyrics from `.lrc`
sidecars, tags and online (Karalyr with word times, LRCLIB), the player's `LyricsPanel` with
an inline list and a karaoke view (previous/current/next lines, word fill when the lyrics
have word times), click-to-seek, key **Y**, the visualiser behind it.

## Principles

- **Pitch is measured where the voice is.** Each device that sings works out its singer's
  pitch itself (Web Audio on the web, native audio in the apps) and sends only
  `(time, pitch, loudness)` to the server, a few bytes a second. Scores do not need the voice
  to be streamed, so they work on any device and any network MBL already reaches.
- **One clock.** The song's position comes from the playing device; the others follow it
  with the clock sync from Watch together (lowest-RTT ping). Each singing device measures
  its own delay once when it joins (a click played on the TV, heard by its mic) and takes it
  off before scoring.
- **Melody from files first.** UltraStar `.txt` (notes, syllables, golden notes, duets) next
  to the audio gives the melody exactly. The vocal stem's pitch is the fallback later
  (needs stem separation: GPU or the Windows server, not the Pi's CPU).
- **Voices through the TV's speakers are last**, and optional: they need WebRTC, echo
  handling and 100–200 ms of delay. Playing for points does not need them.

## Steps

### K1 — Karaoke that leads the singer (web)

- Lyrics in ordinary playback too: beside the cover on wide screens, under it on phones,
  following the song; a **Lyrics** button shows or hides them (remembered per device).
- The current line fills from left to right: word by word with word times, otherwise over
  the line's estimated sung length.
- A countdown (● ● ●) before a line that follows an intro or a pause of 4 s or more.
- **Quieter vocals**: a "vocal cut" in the shared audio graph that removes the centre of a
  stereo mix in the voice band (150 Hz–5 kHz), keeping bass, drums' highs and the sides.
  Levels: normal / quieter (half) / off. Works on many studio mixes, not on mono files or
  wide-panned vocals. In the settings menu and as a button in the karaoke view.

### K2 — UltraStar files (done 2026-12-19)

- Scanner reads `<track>.txt` (or `.ultrastar.txt`) next to the audio: `#TITLE`, `#ARTIST`,
  `#BPM`, `#GAP`, notes `: start length pitch syllable`, golden `*`, freestyle `F`, rap `R`,
  line breaks `-`, duets `P1`/`P2`. Served as an API with times in ms.
- Karaoke view: note bars per line (pitch as height), the syllables under them; duets in
  two colours. UltraStar lyrics win over LRC for the karaoke view.

### K3 — Score for one singer (done 2026-12-19; delay set by hand, no click test yet)

- The playing device's own mic (laptop, Quest, phone playing locally): pitch by YIN/
  autocorrelation in an `AudioWorklet`, the singer's line drawn over the note bars.
- Score per note: right pitch class (octave ignored, ±1 semitone half), held long enough;
  golden notes double; a line bonus. 10 000 points per song like UltraStar, so songs compare.
- Delay test once per device (click → mic).

### K4 — A karaoke room for every device (done 2026-12-19, first version)

Built: rooms in memory (`mbl-service::karaoke`), a five-character code and a QR code on the
host, `/karaoke/<code>` on any signed-in browser with lyrics, bars and the singer on the
room's clock (ping/pong offset, the host reports every second and on play/pause/new song),
scores computed on each device and sent as a number, a live leaderboard on the host and the
phones; the room closes with the host. Protocol: `KaraokeClientMessage` / `KaraokeServerMessage`
in `docs/openapi.json`.

Room extras (done 2026-12-19): a colour per member (0–7, the lowest free one; the apps share
an eight-colour palette), a queue (`queue {join}`; the host's `nextSinger`, and a finished
song moves it on), a winner screen (the host sends `finished` when the media ends; the room
gets `result` with the ranking, shown once on every device), high scores per song (migration
0048 `karaoke_scores`, top 10, `GET /api/v1/items/{id}/karaoke/scores`; scores are measured
on the singers' own devices, so they are for fun), and guests without an account when the host
allows them (`guests {allowed}`, off by default): `POST …/rooms/{code}/guest {name}` (limited
like sign-in) gives a token for that room only, sent as `X-Mbl-Karaoke-Guest` or `guest.<token>`
in the socket's protocol; guests read the room's song (lyrics, pitch bars) as its host. The QR
code points at `/sing/<code>`: signed in → `/karaoke/<code>`, else the guest form. Still open:
MBL-Android/Quest clients.

The plan as written:

- The TV (or any player) opens a room: QR code and code like Watch together; phones, tablets,
  laptops, MBL-Android and Quest join, signed in or as guests.
- Every member sees the lyrics, the song's progress and the note bars, following the
  room's clock, so someone not facing the TV can follow on their phone or headset.
- Singers pick a name and colour; their device sends pitch samples; the server scores and
  sends a live leaderboard; a winner screen at the end. Turns, duets (P1/P2) and battles.
- Server: rooms in memory like `syncplay` (WebSocket), no new tables in the first version;
  optional saved high scores per song later (migration).

### K5 — Voices in the TV's speakers (done 2026-12-19, first version)

Built: **Sing on the TV** on the join page sends the phone's microphone over WebRTC (Opus,
`iceServers: []`, so LAN only) with the room's socket as signalling (`signal {to, data}`,
host ↔ member only, ≤ 12 KiB); the host mixes each voice into the player's audio graph
(after the vocal cut and night mode, into the analyser so the visualiser moves too) with a
shared **Voices** volume and a light generated reverb. A toggle rather than push-to-sing.
Then (2026-12-19): a **volume per singer** on the TV (0–2, under the shared Voices slider,
kept while the phone reconnects) and **Hold to sing** on the phone as an option (Always on
is the default; the connection stays up and only the sound is held back; the choice is
remembered in `mbl.karaoke.voiceMode`). The phone offers its voice again when the host moves
on to another song (2026-12-22). Not yet: feedback protection beyond the browser's
echo cancellation, Android/Quest senders.

The plan as written:

- WebRTC audio (Opus) from each singer to the TV, signalling over the room's WebSocket, a
  gain and light reverb per singer in the TV's audio graph. Echo cancellation on the mic;
  push to sing. LAN only (HTTPS needed for the mic: local CA, Let's Encrypt or Tailscale).

### K2b — UltraStar files from USDB (the user, 2026-12-19)

USDB (usdb.animux.de) is the community's database of UltraStar files: text only (notes and
lyrics), no audio. Searching and downloading need a free account. MBL brings only the text
file; the audio must already be in the library.

- An admin enters their own USDB user name and password in Server settings → Libraries &
  metadata (the password is never returned; `<set>` keeps it). Off while empty.
- Server (`mbl-service::usdb`): sign-in posts the site's login form and keeps the PHP session
  cookie in memory, signing in again when a page says "not logged in". Search posts
  `?link=list` with `interpret`/`title` and reads the result rows (id, artist, title,
  language, year, golden notes, views). The file comes from `?link=gettxt&id=N`'s
  `<textarea>`. At most one request a second; 10 s timeouts; 512 KiB per file.
- On a track's page an admin opens **Karaoke file from USDB**: the search is filled in from
  the track; **Use this file** checks that the file parses (notes, `#BPM`), points `#MP3` and
  `#AUDIO` at the track's own file, drops `#VIDEO`/`#COVER`/`#BACKGROUND` (files MBL does not
  have), and writes `<audio stem>.txt` beside the audio (not over an existing one unless
  asked). Lyrics and pitch bars use it at once (UltraStar comes first).
- Not done: syncing many songs at once, comments with timing fixes, uploading changes back.
  The handbook explains the steps and the manual way (USDB Syncer, or a `.txt` copied by
  hand next to the audio).

### K6 — Melody without UltraStar files

- Stem separation (ONNX through `mbl-ai`, cached per track) gives a clean vocal stem: its
  pitch track becomes the melody, and the instrumental replaces the vocal cut. GPU or the
  Windows server only.
- Built (2026-12-20). Hailo was looked at first: there is no source-separation model for
  the Hailo-10H, and compiling one needs Hailo's Dataflow Compiler (x86, an account), so the
  NPU is not used. The model is HTDemucs (Meta's Demucs v4, MIT), the `webnn/stem-separator`
  export of only its network (`fwd(x, xt)`, 2.4 MB graph + 168 MB weights), installed from
  the AI page at a fixed revision with SHA-256 checks. MBL does the rest as Demucs does
  (`mbl_ai::stems`): STFT 4096/1024 with Demucs' padding, normalisation, 7.8 s pieces with a
  quarter overlap and triangular weights; vocals = source 3, backing = mix − vocals (AAC in
  MP4, `GET /api/v1/items/{id}/karaoke/backing`). The melody is YIN on the vocals at 11 kHz
  every 10 ms, a 5-window median, held pitches joined on the semitone grid
  (`mbl_analysis::melody`), grouped into the lines of the timed lyrics. `GET …/karaoke` falls
  back to it (`fromVocals`). The web plays the backing in its own element through the audio
  graph, following the song's clock (jump > 0.25 s, ±3 % rate > 0.03 s).
- Not yet tried with the real model (only with a stand-in network in the tests), nor on
  Android/Quest.

### K7 — Karaoke on YouTube videos (proposal, the user 2026-12-20)

The user: "kan vi även köra karaoke på youtube videor? … knyta hela den logiken vi har nu
till videor på youtube". **Y1–Y5 built 2026-12-21** (branch `feat/karaoke-youtube`).

**Why it is mostly reuse.** YouTube already plays through MBL: the yt-dlp extractor plugin
finds the stream and the server relays it on the same origin
(`/api/v1/online/playback/…`). So the browser's Web Audio can read the sound, as the
visualiser in the WebTV player already does (`useVideoVisualizer`, 2026-12-20). Scores,
pitch bars, rooms, guests, follow mode and the winner screen only need a clock and a list of
notes; they do not care whether the sound is a library file or a stream.

**What can be reused as it is**

- Online lyrics (Karalyr, LRCLIB) look songs up by artist and title. yt-dlp often gives
  `artist`/`track` for music videos; otherwise the title is split at " - ".
- USDB: **checked 2026-12-21.** All 11 popular songs looked at (ABBA, Queen, Toto, a-ha,
  Adele, Lady Gaga, Coldplay …) embed their official YouTube video in the comments of the
  song's page (`?link=detail&id=`), which needs no sign-in; Roxette – The Look has two. The
  `#VIDEO` line of the file itself needs a sign-in and was not looked at. So a USDB song can
  open its video, and a video can find its file by searching artist and title and keeping
  the result whose page names the same video id. Fetching the file still needs the admin's
  USDB account; without one a video has only online lyrics or an uploaded file.
- The per-track lyrics timing (`lyrics_timing`, 2026-12-20) is needed even more: a music
  video's intro is often longer than the record's, so a file made for the record runs early.

**New work**

| Step | What | Effort |
|---|---|---|
| Y1 | A key for online titles (`youtube:<id>`, from the provider and the extractor's id) wherever karaoke is tied to `item_id` today: lyrics cache and lookup, lyrics timing, karaoke files, high scores, the room's title check | 1–2 days |
| Y2 | A karaoke view over the video in the WebTV player: lines at the bottom, pitch bars at the top, the video still visible; **Sing for points** with the player's clock | 2 days |
| Y3 | Rooms, follow mode and high scores for videos (the host's clock already drives the song; guests get the lyrics, not the video) | 1–2 days |
| Y4 | USDB ↔ YouTube: a video finds its USDB file (search, then the result whose page embeds the same video id), a USDB result offers **Open video**; each link seen is remembered. Needs the admin's USDB account | 1–2 days |
| Y5 | Voice separation (HTDemucs) for a video: the server fetches the audio once through yt-dlp, keeps the backing and the melody like a track's. Off by default, an admin switch | 1–2 days |

About a week and a half for the web; Y1–Y2 are enough for a first version to sing along with.

**Built (Y1–Y5)**

- Y1: playing a YouTube address (WebTV search, a pasted link or "By series") saves it in
  `online_songs` under `youtube:<id>`, artist and title from the plugin's `music` (yt-dlp's
  `artist`/`track`) or from the video title split at its dash with "(Official Video)" and
  the like removed; the playback answer names it in `song`. Lyrics (`online_lyrics_cache`,
  looked up without album and length, which a video seldom shares with the record), timing
  (`online_lyrics_timing`) and an uploaded UltraStar file (`<data>/karaoke/youtube/<id>.txt`)
  hang on the key: `GET /api/v1/online/songs/{key}`, `…/lyrics`, `…/karaoke`,
  `PUT …/lyrics/offset`, `POST …/karaoke/file`. `online_karaoke_scores` is ready for Y3.
  `POST /api/v1/online/playback` goes through extractors for sites that have one.
- Y2: the WebTV player offers **Lyrics: Off / Under the video / Karaoke** when the song has
  lyrics; karaoke lies over the video above its controls, with pitch bars and singing when
  the song has an UltraStar file. **Full screen** takes the video and the lyrics together.
  Admins get **Timing** as in the music player, **Upload karaoke file** and **Karaoke file
  from USDB** for the video.
- Y3: rooms carry `songKey` next to `itemId` (0 for a video); the service checks a video
  with a `SongCheck` (the song must have been played, WebTV rules) as it checks a track with
  `TitleCheck`. Guests read the video's lyrics, notes and details through the guest routes
  (no cover). Scores go to `online_karaoke_scores`, `GET …/songs/{key}/karaoke/scores`.
  **Open karaoke room** in the WebTV player; the join page follows a video like a track.
- Y4: `GET /api/v1/karaoke/usdb/{id}/videos` reads a USDB song page's YouTube links
  (embeds, `watch?v=`, `youtu.be/`) and keeps them a month (`usdb_song_videos`).
  `GET /api/v1/online/songs/{key}/karaoke/usdb` searches by the song's artist and title,
  reads the pages of the five most viewed results and puts those linking to the video first
  (`sameVideo`); `POST` saves the chosen file for the video. On a track page **Find its
  video** links each result's videos to WebTV (`/webtv?play=<address>&title=<name>`).
- Y5: setting `karaoke.video_stems` (`GET/PUT /api/v1/karaoke/video-stems`, off by default).
  `POST /api/v1/online/songs/{key}/karaoke/stems` (admins) asks the extractor plugin for the
  video's streams and queues `karaoke.stems` with `{songKey, audio: {url, headers}}`; the job
  reads the sound with FFmpeg (HTTPS only, the plugin's Referer/Origin/User-Agent) and goes
  through the same separation as a track. Result under `stems/youtube/<id>/`. A video without
  a karaoke file sings from its voice's melody in its lyrics' lines;
  `…/karaoke/backing` feeds "Vocals: Backing track (AI)" in the WebTV player
  (`utils/backingTrack`, the video's sound cut off in the audio graph).

### Y6 — Finding, keeping and ranking karaoke songs (proposal, the user 2026-12-21)

After the first evening with YouTube karaoke on the TV app, the user: "Det är svårt att veta
vilket sökresultat är usdb och har texter. Sen spellistor, historik osv. Topplista är något vi
vill ha med Android-apparna också." The web has none of this either, and the server has no
routes for it; the apps follow once it is there (MBL-Android `docs/plans/karaoke-and-music.md`).

**What is missing**

1. **Search results that say what they can do.** A WebTV result is only a title and an
   address today. A YouTube result should say, before it is played, whether MBL knows it as a
   song and what it has: **karaoke file** (uploaded or from USDB: notes and points),
   **lyrics** (cached online lyrics), **voice separated** (backing track), **sung before**
   (with the best score). Read from what the server already keeps, by the video id in the
   address (`online_songs`, `online_lyrics_cache`, `<data>/karaoke/youtube/`, `stems/youtube/`,
   `online_karaoke_scores`), so a search costs no extra requests to other sites. A video MBL
   has not seen can still be marked **USDB has a file** when its id is in `usdb_song_videos`
   (a USDB page already read names it). Either a `karaoke` object on each result of
   `GET /api/v1/online/search`, or `POST /api/v1/online/songs/lookup` with the result addresses
   (one call after the search, so the search itself stays as fast as now).
2. **A song book.** `GET /api/v1/karaoke/songs?q=&sort=recent|popular|name` lists what can be
   sung: library tracks with an UltraStar file or synced lyrics, and videos from
   `online_songs` with a file or lyrics, each with artist, title, what it has (as in 1), times
   sung, last sung and best score. One list for tracks and videos (`SongRef`: `itemId` or
   `songKey`), so the apps can offer **Sing** without a search.
3. **Playlists with videos.** Playlists hold library items only (`playlist_items.item_id`).
   Karaoke needs a list of songs for an evening that mixes tracks and videos: a playlist
   entry with a `song_key` beside `item_id`, played in order by the WebTV player and the
   music player alike. With it, a room's **song queue**: members add songs from their phone
   (from the song book or a search), the host plays the next when a song ends. Today a room
   queues singers, not songs.
4. **History.** What was sung, when, in which room, by whom and with what score:
   `karaoke_sessions` (a room's songs) written when the host reports `finished`, read by
   `GET /api/v1/karaoke/history` (an account sees its own songs and the rooms it was in;
   guests by name only, as on the winner screen). "Continue watching" in WebTV
   (`online/history`) stays as it is.
5. **Top lists beyond one song.** Per song exists (`…/karaoke/scores`). Missing: the best
   singers overall and over a period (`GET /api/v1/karaoke/top?period=week|month|all`), the
   most sung songs, and an account's own best per song. Guests count under their name per
   room only, so they cannot take over an account's place.

**Steps**

| Step | What | Effort |
|---|---|---|
| Y6a | Markers on search results (1), web: badges on each result | 1 day |
| Y6b | Song book (2), web: a **Karaoke** tab in WebTV with the list and filters | 1–2 days |
| Y6c | Playlists with videos and a room's song queue (3) | 2 days |
| Y6d | History and top lists (4, 5), web: in the Karaoke tab | 1–2 days |
| Y6e | USDB's own lists (most viewed, best rated, by language), marked with what MBL has, in the Karaoke tab | 1 day |

**Moved (decided 2026-12-23):** karaoke is a main category of its own in every client. In the web it is `/karaoke` with the same `?list=` and `?play=`, plus `?list=rooms`; `/webtv?tab=karaoke` redirects there. What follows is how it was first built.

**Where it lives (decided 2026-12-21):** a third tab in WebTV, **Karaoke**, beside **By series** and **Web search** (`/webtv?tab=karaoke`), so singing is never mistaken for looking for a show. The song book, history, top lists and USDB's lists are its sections.

**Y6e, USDB's lists:** `?link=list` sorted by `views` or `rating` (and a language), no artist or title, 50 a page with `start=`; kept a few hours so USDB is asked rarely (one request a second at most, the admin's own account). Each row is marked like Y6a (in the library by artist and title, the video USDB names, a karaoke file MBL has) with **Sing** where MBL has the audio or a video. USDB brings no audio, so a song with neither can only be found, not sung.

**Y6a built 2026-12-21** (branch `feat/karaoke-y6a`): `POST /api/v1/online/songs/lookup`
(`SongLookupInput {urls}` → `SongLookup {songs: [SongMarks]}`, at most 100, videos with nothing
left out; `usdbFile` from `usdb_song_videos`, `voiceSeparated` from `stems/youtube/`, `bestScore`
from `online_karaoke_scores`). Web: `components/KaraokeMarks.tsx` (`useSongMarks`, `KaraokeBadges`)
in WebTV search results and **Recently watched**.

**Y6b built 2026-12-21** (same branch): the **Karaoke** tab in WebTV (`components/KaraokeBook.tsx`,
`?tab=karaoke`). `GET /api/v1/karaoke/book` → `SongBook {songs: [BookSong], sweeping, sweptAtMs}`
(`mbl-service::song_book`): tracks the caller may open with an UltraStar file, `.lrc` lyrics,
cached online lyrics, a score or a separated voice; videos (when WebTV is open to them) with a
karaoke file, cached lyrics, a separated voice or a score. Each has `notes: NotesFrom {source:
usdb|upload|folder|file|voice, usdbId, edition, creator}` and `lyrics: LyricsFrom {source:
karaoke|lrc|karalyr|lrclib|online, synced}`. Migration 0053: `karaoke_tracks` (what a sweep over
the tracks' folders found; each folder listed once, `#EDITION`/`#CREATOR` read from the file) and
`online_karaoke_files` (where a video's file came from). A saved file (USDB, upload) is recorded at
once and keeps its source through later sweeps. The sweep runs in the background when the book is
opened and the last one is over 6 h old, or on `POST /api/v1/karaoke/book/sweep` (admins). **Sing**
opens a track in the player in karaoke (`PlayRequest.karaoke`) and a video in the web tab.

**Y6d built 2026-12-22** (same branch): **history and top lists**. Migration 0055:
`karaoke_history` (a finished song: room code, when the room started, `item_id` or
`song_key`, title, `sung_at`) and `karaoke_history_members` (everyone in the room then, with
their account or only a name, and the score, 0 when they did not sing). Saved when the host
sends `finished`, beside the per-song best scores. `mbl-service::karaoke_history`:
`GET /api/v1/karaoke/history?before=` (the songs of rooms the account was in, the latest
first, 50 a page, `next` for the next page; each with `singers` best first and `mine`) and
`GET /api/v1/karaoke/top?period=week|month|all` (month by default): `singers` (the best average
score, an account once, a guest by name), `songs` (the most sung) and `mine` (the account's
best per song), 20 rows each; a song shows only when the caller may sing it. Web: **History**
(by room and evening, **Sing** again) and **Top lists** (this week / this month / all time) in
the Karaoke tab (`components/KaraokeStats.tsx`, `?list=history`, `?list=top`). Nothing is
pruned yet: a row per song and person in the room.

**Y6c built 2026-12-21** (same branch): **karaoke lists** of their own instead of playlist
entries, because Jellyfin and Subsonic apps read playlists and know only library items. Migration
0053: `karaoke_lists` (per account) and `karaoke_list_songs` (`item_id` or `song_key`, title and
artist as added, `position`). `mbl-service::karaoke_lists`: `GET/POST /api/v1/karaoke/lists`,
`GET/PATCH/DELETE …/{id}`, `POST …/{id}/songs {itemId | songKey}`, `DELETE …/{id}/songs/{song}`,
`PUT …/{id}/order {songs}`; only the owner, each song checked when added (a track they may open,
a video when WebTV is open to them), at most 100 lists of 200 songs. A room's **song queue**:
`KaraokeRoom.songs: [KaraokeQueuedSong {id, itemId, songKey, title, artist, addedBy,
addedByName}]` (at most 100, in memory with the room). Socket messages `addSong {itemId |
songKey}` and `addList {listId}` (members with an account, checked for their own account),
`removeSong {id}` (the host, or who added it) and `moveSong {id, to}` (host). When the host's
clock starts a queued song, it leaves the queue. Web: **My lists** in the Karaoke tab
(`components/KaraokeLists.tsx`, `?list=lists`) and **Add to list** on every song in the song
book; on the phone (`KaraokeSongPicker.tsx`) the queue, **Add a song** (a search over the song
book) and **Add a karaoke list**; on the host the queue with ↑ and ✕ and **Play next: …**. The
next song takes the room with it: a track opens in the player, a video in WebTV
(`PlayerContext.playVideo`, followed by `Layout`; `?play=` is read again when it changes), and the
new player takes the handed-over room (`carriedRoom`, now 90 s for a video's stream to start).
Guests cannot add songs (they have no song book).

**Y6e built 2026-12-21** (same branch): admins switch the Karaoke tab between **Song book** and
**USDB lists** (`components/UsdbCharts.tsx`, `?tab=karaoke&list=usdb`). `GET
/api/v1/karaoke/usdb/chart?order=views|rating|latest&language=&edition=&start=` (admin, the
admin's own USDB account) posts USDB's list form with no artist or title, `order`, `ud=desc`, 50 a
page (`start` a multiple of 50, at most 950). A list is kept in memory for 3 h (at most 64 lists),
so paging back and forth asks USDB once. Each row is a `UsdbSong` (now with `rating` 0–10, counted
from the star images) plus what MBL has: `trackId` (same artist and title, the caller's access
applied), `trackNotes` and `trackHasThis`, `videoUrl` (a video MBL keeps this file for, else the
first one the song's USDB page names, as far as MBL has read it) and `videoHasThis`. Rows offer
**Sing**, **Use this file** (a track without one), **Play video** and **Find video**. The form
field names `language` and `edition` follow the search form; check them against the live site.

Y6a first: it answers the user's first point and is the cheapest. The Android, TV and Quest
apps take each step as it lands (the same badges in WebTV search, the song book under
**Karaoke**, the song queue in the room, the top lists beside the room's leaderboard).

### Y7 — Timing, reliability and finishing touches (proposal, 2026-12-21)

Found while building Y1–Y5 and testing them on the Windows server (v2.11.0).

**Singing**

1. **Automatic timing.** A USDB file made for another recording of the song is often off by
   seconds against a video (another intro, another edit). Once the voice is separated (Y5),
   the server can line the file's notes up with the melody of the voice (cross-correlation
   of note pitch over time) and store the best shift as the song's timing, shown as
   "Timing found automatically" with **Timing** still there to move it. Makes every USDB
   file usable, not only those made for the video.
2. **Skip what is not music.** Many music videos open with a scene or speech. SponsorBlock
   marks it (`music_offtopic`), and yt-dlp reads those segments: the plugin sends them, the
   player skips them, and the karaoke clock is not thrown off.
3. **Karaoke versions on YouTube.** Instrumental videos (Sing King and others) already exist.
   Search can offer one beside the original, with the original's lyrics and karaoke file
   (same artist and title, the timing found as in 1): a lighter path than separating the
   voice.

**Running it**

4. **When YouTube refuses streams** (`LOGIN_REQUIRED` for some clients, 2026-12-21): the
   plugin may use cookies from an account an admin gives it (`cookies.txt`, kept by the
   plugin, never by MBL), and MBL says in plain words what happened and what helps, instead
   of "YouTube refused the stream addresses".
5. **Clean up separated videos.** `stems/youtube/` only grows. A size limit, removal of what
   has not been sung for a long time, and a list under Administration (size, last sung,
   **Remove**).
6. **Separate ahead of time.** When a video is added to a playlist or a room's song queue
   (Y6c), the server separates its voice before its turn, one at a time.

**Missing in the interface**

7. **A switch for voice separation for videos** in Administration (AI or karaoke): today the
   player turns it on, and only the API (`PUT /api/v1/karaoke/video-stems`) turns it off.
8. **Mic delay calibration.** **Mic delay** is set by hand; a short test (clap or sing to a
   beat) can measure it per device and remember it.
9. **Small faults.** The SearXNG check runs two sentences together ("…1937 ms.Engines that
   did not answer").

**To check**

10. **Chromecast:** whether the cast receiver shows the lyrics over a YouTube video.
11. **Duets:** whether UltraStar files with two voices (P1/P2) work for videos as for tracks.

**Steps**

| Step | What | Effort |
|---|---|---|
| Y7a | Switch in Administration (7), small faults (9), check Chromecast and duets (10, 11) (**done 2026-12-23**) | ½ day |
| Y7b | Automatic timing (1) (**done 2026-12-23**) | 1–2 days |
| Y7c | Clearer YouTube errors and cookies in the plugin (4) (**done 2026-12-23**) | 1 day |
| Y7d | Skip non-music parts (2) and karaoke versions (3) (**done 2026-12-23**) | 1–2 days |
| Y7e | Clean-up (5), separate ahead of time (6), mic calibration (8) (**done 2026-12-23**) | 1–2 days |

Y7a, Y7b and Y7c give the most for the least; Y7b also needs Y5's separated voice.

**Y7a built 2026-12-23** (branch `feat/karaoke-y7`): the switch is under Administration → AI →
Engines & models. Duets: notes and points work for videos as for tracks (same parser), but the
words came from the first singer only and `P3` (both sing) was read as the first singer; both
fixed in `catalog/ultrastar.rs`. Chromecast, from the code (not tried on a device): the receiver
shows **no** lyrics over a video, since `OnlinePlayer.handleCast` sends no text track. A way in:
the song's lyrics as a WebVTT address, given to the cast as a selected subtitle.

**Y7b built 2026-12-23** (same branch): `mbl_analysis::melody::find_shift` compares pitches
without octaves and in any key, for every shift up to ±30 s, and answers only when one is clearly
best. Looked for once, the first time a video with a file and a voice is asked for
(`OnlineService::timing`; migration 0056 keeps who set the shift, so an admin's own stays), again
when the file is replaced, and with `POST …/lyrics/offset`. On three real songs the right voice
was found within 80 ms and the wrong one always refused. It also showed that the melody's times
drifted (`hop` was rounded): fixed, and old results are corrected as they are read. Left: the
same for library tracks with a karaoke file and separated vocals.

**Y7c built 2026-12-23**: `PluginError.reason` says why a site does not play a video and MBL words
it for the viewer. The plugin uses `cookies/cookies.txt` only for videos that ask for a sign-in.
Reasons tested against YouTube; signing in with real cookies is not tested.

**Y7d built 2026-12-23**: an instrumental has no voice, so Y7b's way does not work for it.
`mbl_analysis::music_match` compares the chords of the two recordings instead, in any key, up to
±180 s. Against 18 real karaoke versions of three songs, 14 were placed (one a semitone lower, five
against a video with 2.5 minutes of film first), 4 were refused (another speed or arrangement), and
none matched another song. A version is recognised by its title (`online_songs.version_of`); the
sound is read once and not kept.

**Y7e built 2026-12-23**: `stems/library.rs` keeps separated videos within a limit (10 GB by default,
least recently played first; "last played" is `online_songs.updated_at`), and
`online/ahead.rs` separates queued videos one at a time (off by default, because any member can
add songs). The waiting videos are kept in memory only and are forgotten at a restart. **Measure**
finds the mic delay from clicks; it is hidden for room guests, whose music comes from another
device. Not tested yet: a real microphone, and separating ahead against real YouTube.

**Risks**

- Online lyrics are found only when the title can be read as artist and title.
- yt-dlp breaks now and then when YouTube changes (already true for WebTV).
- A live video or a remix seldom matches any karaoke file; the timing setting helps only
  with a constant shift.
- YouTube's terms forbid downloading; Y5 is a clearer step than playing through the relay,
  hence off by default and an administrator's choice.

## Native apps

The Android, Android TV, Quest and Windows clients follow K1's view and K4's room protocol;
their plan is MBL-Android `docs/plans/karaoke-and-music.md`.
