# Music, Photos & Media Breadth

MBL is a complete personal media platform spanning video, music, and photography.

## Music & Hi-Res Audio

- **Tag Extraction:** Integrated with `lofty` for deep inspection of FLAC, ALAC, MP3, AAC, OGG, and Opus files.
- **Covers and artist pictures from your files:** an album's cover is a picture in its folder (`cover`, `folder`, `front`, `album`, `albumart`; `.jpg`, `.jpeg`, `.png` or `.webp`, any case), else the picture inside its tracks (MP3, FLAC, M4A, Ogg …). An artist's picture is `artist.*` in an album folder, or `artist.*`/`folder.*` in the artist's folder when albums sit in `Artist/Album/` folders. Tracks show their album's cover. Genres come from the tracks' `genre` tags (lists split on `;`, `/` and `,`) and are collected on the album and artist. A library scanned with an older MBL gets them on its next scan.
- **Artists and albums from MusicBrainz:** after a scan each artist is looked up on [MusicBrainz](https://musicbrainz.org) (free, no key; MBL asks at most once a second, as MusicBrainz requires). An artist gets its type (person, group …), country and years, and through Wikidata a picture from Wikimedia Commons and a biography from Wikipedia (in the server's metadata language when that Wikipedia has the article, else English; the page links to the article, CC BY-SA). An album gets its type (album, EP, single; live, compilation …), first release date, label, genres and, when the files have no cover, the front cover from the [Cover Art Archive](https://coverartarchive.org). Files tagged with MusicBrainz Picard are matched by their MusicBrainz ids, others by name (the artist's name, then the album's title under that artist, nearest year first). What the files give wins: their covers, genres and year are kept, and locked fields are never changed. **Refresh metadata** on the library page asks again; a library set to use only NFO files stays offline.
- **EBU R128 Loudness Normalization:** Analyzes integrated LUFS, loudness range (LRA), and True Peak values to provide gapless, uniform-volume playback without clipping.
- **Progressive Audio Transcode:** Streams on-the-fly transcoded audio to Opus, AAC, or MP3 with direct HTTP stdout streaming.
- **Play queue:** **Play all** and **Shuffle** on album and artist pages queue every track; **Add to queue** on a track appends it. Playing a track from an album continues through the album. The audio view shows the position in the queue with Previous and Next. The queue belongs to the browser tab and is cleared when the player is closed.
- **Radio:** **Radio** on a track, album or artist page plays up to 50 tracks that sound like it. After a music library is scanned, MBL analyses each track once in the background (a minute from the body of the track: tempo, loudness and how much it moves, how bright and how noisy it sounds, how clear the beat is, key and the notes heard); this steps aside while anyone plays something. The radio picks among the closest tracks with some chance, so it differs each time, never puts two tracks of one album after each other and lets an artist return only after two others. An artist radio plays the artist for at most a quarter of the tracks. Until the seed is analysed, the radio plays the artist's tracks in random order and says so. Jellyfin apps' *Instant Mix* uses the same radio.
- **Mixes:** Home shows **Mixes** once enough tracks are analysed: *Your mix* (sounds like the tracks you played lately), *Discovery mix* (the same, only tracks you have not played), *Upbeat mix* and *Calm mix* (by loudness, tempo and beat). Each start gives a new order. Before that, Home says how far the analysis has come. Admins can queue it again with `POST /api/v1/music/analysis`; `GET` gives the numbers.
- **Crossfade:** in the player's settings for music: off, 2, 4, 6, 8 or 12 seconds, kept in the browser. The end of a track fades out while the next fades in. Tracks that follow each other on one album play without a fade, so live and gapless albums stay whole; tracks MBL has to convert (HLS) switch without a fade.
- **Visualiser:** while music plays, the player can draw a picture from the sound behind the title: **Rings** (the spectrum as a ring that pulses with the bass and throws sparks on beats), **Bars** (the spectrum as bars, bass in the middle) or **Wave** (the sound wave). Choose it with the button under the title, in the player's settings, with the **V** key, or in TV mode with Up/Down and OK. The choice is kept in the browser. It follows the accent colour, slows to a few still pictures a second when the system asks for reduced motion, and is not shown while casting. The sound then goes through the browser's Web Audio (as with night mode) until the player closes; in Safari on iPhone and iPad music may stop when the screen locks with the visualiser on.
- To compare files yourself: `cargo run --release -p mbl-analysis --example sonic -- a.flac b.mp3` prints the features of each and the distances between them.
- **Subsonic API (`/rest/*`), limited:** apps such as Symfonium, DSub and Feishin can sign in, list music folders, artists, albums and playlists, and search. They cannot play yet (there is no `stream` or `download`), and only JSON answers (`f=json`) carry content. Sign in with the account's password: choose plain-password or "legacy" authentication in the app, since token sign-in (`t`/`s`) needs the password in plain text and MBL keeps only a hash. The app sees what the account may see (libraries, age limit). Accounts with two-step sign-in cannot use Subsonic apps, and administrators can only at home or over Tailscale.

## Photos & Timeline

- **EXIF Extraction:** Reads camera make, lens model, aperture, shutter speed, ISO, and GPS coordinates using `kamadak-exif`.
- **Chronological Timeline:** Automatically clusters and indexes media items by year and month (`/api/v1/libraries/{id}/timeline`).

## Collections & Playlists

- **Manual & Smart Collections:** Create rule-based dynamic collections (e.g., "Horror Movies from the 80s") or curated static collections. Tick **Smart (fills itself from rules)** when creating a collection or playlist and set its rules: libraries, kinds, genres to include or leave out, years, a lowest rating, watched or not, added in the last days, words in the title, order and the number of titles. A smart list fills itself for each viewer, within their age limit; edit its rules where it is renamed.
- **Metadata editing and locks:** administrators open **Edit metadata** on an item page to change title, sort title, original title, year, content rating, studio, genres, tagline and summary. Changed fields are locked so metadata refreshes keep them; a lock can be cleared to let the next refresh replace the value. Movies and shows can be matched to another TMDB entry, and a poster or backdrop can be chosen from TMDB's images (needs a TMDB API key).
- **Lyrics:** music tracks with a sidecar `.lrc` file or embedded lyrics show them in the player; synced lyrics follow playback, and a click on a line jumps there. Enhanced LRC (`<mm:ss.xx>` before each word) lights the line word by word. **Karaoke** (the button under the title, the player's settings, **Y**, or the lyrics row in TV mode) shows the lyrics full screen: the line being sung in large letters, filling as it is sung (over the whole line when there are no word times), the one before and after, and a count-in (● ● ●) after an intro or a pause of 4 s or more. During ordinary playback the lyrics sit beside the cover (under it on phones); **Show/Hide lyrics** or **T** turns them off and on. **Vocals** in the player's settings (also a button in the karaoke view) makes the singer quieter or takes them out: it removes the centre of a stereo mix in the voice band, which works on many studio mixes but not on mono files or vocals recorded wide.
- **UltraStar karaoke files:** put an UltraStar `.txt` next to the track, with the same name (`Song.mp3` + `Song.txt`) or anywhere in the folder as long as its `#MP3:` (or `#AUDIO:`) line names the track. MBL then takes the lyrics from it, syllable by syllable, and karaoke shows pitch bars above the line: how high and how long each note is, golden notes in gold, freestyle notes as outlines, two lanes for a duet. The file's `#GAP` must match your recording; files made for another version of the song can run early or late. UTF-8 and older Windows-1252 files are both read. Song packs laid out the UltraStar way (`Artist - Title/song.txt` with `audio.mp3` or `audio.ogg`, often without tags) work as they are: when the audio file has no title or artist, MBL takes them from the `.txt`, and a folder named "Artist - Title" gives the album without the artist. Free Creative Commons songs to try it with are in the UltraStar Deluxe project's [songs repository](https://github.com/UltraStar-Deluxe/songs) (folder *Creative Commons*).
- **Karaoke for points:** with an UltraStar file, **Sing for points** in the karaoke view uses the microphone of the device you are on. The pitch is worked out on that device and nothing is recorded or sent. Each note counts when you sing it in any octave and at most a semitone off; golden notes count double and whole lines give a bonus, up to 10 000 points. Your pitch is drawn over the bars (green on the note). In a duet choose your part. If the points come early or late on a device (Bluetooth speakers add delay), change **Mic delay**. Browsers only allow the microphone on HTTPS pages or on the computer MBL runs on; the echo cancellation keeps most of the music out, but a headset or a mic close to the mouth scores best.
- **Karaoke room (several singers):** in the karaoke view on the device that plays the music (the TV or a laptop on the stereo), **Open karaoke room** shows a five-letter code and a QR code. Everyone else opens the QR code with their phone, tablet, laptop or headset browser (or goes to `/karaoke` on MBL and types the code) and signs in with their own account. Each of them then sees the lyrics, the pitch bars and how far the song has come, following the TV, and can press **Sing for points**: every device scores its own singer with its own microphone and sends only the points, so the TV and every phone show a live leaderboard. In a duet each singer picks a part. Only the host moves the song; closing the room (or the host leaving) ends it for everyone. The members' microphones need HTTPS just as for one singer; a phone without it can still follow the lyrics. The room only lives while the server runs.
- **Turns, winners and high scores:** each singer has a colour on the leaderboard. **Sing next** on a phone puts its singer in the queue shown on the TV (**Up next**); the TV's **Next singer** moves it on, and so does a song that ends. When a song plays to its end, every device shows the ranking with the winner, and the scores are kept as the song's high scores (the best ten; **Best on this song** on the TV). The scores are measured on each singer's own device, so they are for fun rather than proof.
- **Guests without an account:** switch on **Guests without an account may join** in the TV's room panel. Someone without an account then opens the QR code, gives a name and joins; they can follow, sing, queue and appear on the leaderboard, but their pass works only in that room and only for that song's lyrics and bars, nothing else on the server. People with an account who open the QR code go straight to the room. Switching it off lets no new guests in; those already in stay until they leave or the room closes.
- **Voices on the TV:** in a karaoke room a singer can press **Sing on the TV** on their phone: the phone's microphone then plays through the TV's speakers, with a little reverb, and **Voices** on the TV sets how loud all voices are. The sound goes straight from the phone to the TV over your home network (WebRTC; nothing passes through the internet or is recorded), so both must be on the same network. Hold the phone close to your mouth and away from the TV, or the sound loops and howls; the phone's echo cancellation helps but cannot stop it all. Like the scores, it needs MBL over HTTPS on the phone.
- **Lyrics online:** for tracks without lyrics of their own an administrator can turn on *Server settings → Libraries & metadata → Lyrics online*. MBL then sends the track's artist, title, album and length to [Karalyr](https://karalyr.com) (word-synced lyrics for karaoke) and, when Karalyr has nothing synced, to [LRCLIB](https://lrclib.net); both are free and need no account. The answer is saved per track, and so is "nothing found" (asked again after a week); a provider that does not answer is asked again next time. Either address can be changed (for example to your own LRCLIB copy) or left empty to skip that provider, and *Clear saved lyrics* forgets everything fetched. Off by default, since it sends track names outside the server. Lookups use the album artist, so compilations filed under "Various Artists" seldom match.
- **Subtitle search:** with an OpenSubtitles API key, subtitles can be searched and downloaded from title pages and the player (see [Web player](playback.md#finding-subtitles)).
- **DLNA / UPnP Media Server:** smart TVs on the home network can browse and play chosen libraries (see below).

## Movie night

**Movie night** (`/matchmaker`) helps a group pick something to watch. One person chooses a movie or TV library and sends the link. Everyone opens it signed in with their own account and swipes **Like** or **Pass** through the same titles in the same order. When every member has liked the same title, everyone sees the match. A session holds up to 16 people and can be joined for 24 hours.

People without an account can join too. The person who started the movie night chooses **Invite guests** and shares the guest link. A guest types a name and swipes like everyone else; their votes belong to that browser, not to the name, so nobody can vote in someone else's place. Guests see the titles the host's profile may see (the same libraries and age limit), and count toward the 16 people. **Turn off guest link** removes the guests and their votes.

A movie night can also be planned: choose **When** and who to **Invite** before starting it. Invited people become members right away and see a notice in MBL, and a system notification on devices where they turned on **Account → Email & notices → Notices** (also when MBL is closed). Voting closes at the chosen time: the title most people liked wins, or nothing when no one liked anything. Members get a notice with the result, and webhooks can react to `movienight.scheduled` and `movienight.decided` (for example to announce it through Home Assistant).

## Missing episodes, movies and storage

- **Check for missing episodes** on a show page compares the show with TMDB: gaps, episodes after the last one you have and whole seasons, with episode titles and air dates. Only aired episodes count; specials (season 0) are left out, and a file with two episodes (`S01E05-E06`) counts as both. **Request the show** sends it to the Requests page (and on to Sonarr when connected).
- **What's missing?** on a TV or movie library page lists the shows with missing episodes and the released movies from collections you have part of (for example the second film of a trilogy), each with **Request**. It needs the TMDB API key under Server settings; titles without a TMDB match are skipped and counted. TMDB answers are kept for 12 hours, and one check covers up to 300 shows or 600 movies.
- **Storage check** (Administration → Server settings → Integrations) counts the library files and how many are hardlinked elsewhere, for example from a Radarr or Sonarr download folder. Deleting a hardlinked file from the library frees no space until the other link is also removed, so the estimate counts only files without another link.

## DLNA for TVs

**Administration → Network & remote access → TVs & Cast → DLNA for TVs** lets smart TVs (Samsung, LG and other DLNA players) on the home network find the server and play from it without an app.

- DLNA has no sign-in, so everyone on the network sees the same content. Choose which libraries are shared and, if needed, a maximum content rating. Nothing is shared until at least one library is chosen. DLNA is off by default.
- Only devices on the local network are answered (by their real address; forwarding headers are ignored). Tailscale and internet clients are refused.
- TVs find the server through SSDP on UDP port 1900 and fetch descriptions and media over the server's HTTP port (8420 by default). Turning DLNA on or off takes effect within a few seconds, without a restart.
- Folders follow the library: movies directly, TV shows as show → season → episode, music as artist → album → track.
- Files are sent as they are, with seeking. There is no transcoding for DLNA yet: if a TV cannot play a format (for example some MKV files or audio codecs), play it with Cast or an MBL app instead.
- Not yet: cover art, subtitles in the TV's own player, search, and change notifications (the TV sees new titles when it browses again).

## Webhooks

**Administration → Server settings → Integrations → Webhooks** sends a JSON `POST` to an address when something happens. Use **Test** to check that the receiver answers.

| Event | When |
|---|---|
| `playback.started` | A client confirmed playback (first progress report) |
| `playback.stopped` | A confirmed session ended; `completed` is true from 90 % watched |
| `media.added` | A scan added new items (`count`) |
| `library.scan_completed` | A library scan finished (`added`, `missing`) |
| `library.unavailable` | A library folder could not be read |
| `movienight.scheduled` | A movie night was planned (`startsAt`, `host`, `invited`) |
| `movienight.decided` | Voting closed on a planned movie night (`itemId` and `title` of the pick, or null) |

The header `X-MBL-Event` carries the event name. With a secret, `X-MBL-Signature: sha256=<hex>` is the HMAC-SHA256 of the raw body with the secret as key. A failed delivery is retried once after 10 seconds. Example body:

```json
{
  "event": "playback.stopped",
  "timestamp": 1763400000000,
  "sessionId": "…",
  "user": { "id": 2, "username": "anna" },
  "item": { "id": 412, "title": "Pilot", "kind": "episode", "year": 2024, "show": "Dark Matter", "season": 1, "episode": 1 },
  "positionMs": 3120000,
  "durationMs": 3300000,
  "completed": true
}
```

For Home Assistant, create an automation with a *Webhook* trigger and use its URL (`http://homeassistant.local:8123/api/webhook/<id>`).
