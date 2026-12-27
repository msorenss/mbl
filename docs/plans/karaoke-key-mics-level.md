# Karaoke: levels, microphones and key change

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:executing-plans (or
> superpowers:subagent-driven-development when the user asks for subagents). Steps use `- [ ]`.

**Goal:** a singer can choose how strict the points are and which microphone is used, several
people can sing at one computer, and a song can be moved to a key that suits the voice.

**Why:** a comparison on 2026-12-26 found these three missing next to Nightingale, UltraStar
Deluxe and AllKaraoke. The user asked for a plan the same day ("Yes, make a plan"), and then for Part A ("Yes, build
part A"). Part A was released in 3.3.0; Part B is
built on `feat/karaoke-key` (2026-12-27).

**Architecture:** the microphone loop moves out of `KaraokeSinger.tsx` into a class that also
serves extra singers. Extra singers at one computer are ordinary room members, so teams, turns,
winners and history work unchanged. A changed key is a file FFmpeg makes on the server, played by
the element that already plays the backing track in step with the song.

**Tech stack:** SolidJS, Web Audio, Rust (axum, sqlx, utoipa), FFmpeg. No new dependency.

## Decisions

| Question | Decision | Reason |
|---|---|---|
| Where is the key changed? | On the server, with FFmpeg's `rubberband` filter, else `asetrate` + `atempo` | An `AudioWorklet` needs HTTPS, which a TV browser at home often lacks, and it adds delay between notes and sound |
| Is a Pi fast enough? | Yes. 180 s of made-up sound took 15.1 s, of which plain AAC encoding is 11.3 s (Pi 5, load 4–6, two threads) | Measured 2026-12-26 with FFmpeg 7.1.6 |
| Does it stay in step? | Yes: 6–10 ms later than the untouched sound at 5 s and at 170 s, so no drift | Same test. `pitchq=quality` gave up to 70 ms at three of six points and took 20.7 s, so it is not used |
| Which key steps? | −6 to +6 semitones; 0 is the original | Further away the octave above or below is closer |
| Who changes the key? | The one who plays the song; in a room the host | Everybody hears the same sound |
| Who chooses the level? | Each singer | A child and an adult can sing the same song |
| What does the level change? | Semitones off that still count: Easy 2, Normal 1 (as today, and in the released apps), Hard 0.5 | One number, no new scoring. 0.5 may be too strict for a phone near a speaker: it is settled in the trial below, before release |
| Easy and high scores | Easy shows in the ranking and the history, but is not a high score, a record or a top list entry | Else Easy would fill the lists |
| Several microphones | Only in a karaoke room, at most 4 per device | The room already has names, colours, teams and results |

## Not in this plan

- Tempo change, a key per song that is remembered, a suggested key for a voice.
- Key change for WebTV videos whose voice is not separated (the server does not have their sound),
  for sites' own players, and while casting.
- Writing out lyrics from the singing.

## Global constraints

- Released apps must go on reading rooms: every new field is optional and left out at its default,
  but for two that tell an app what the server can do, always there as `maxTeams` is:
  `hasLevels: true` (Task 1) and `maxKey: 6` (Task 7). Only those two are added to the field list
  in `a_room_keeps_what_older_apps_read`. The Android apps ignore fields they do not know (0.6.0).
- An app without `hasLevels` scores on Normal and hides the level, or Easy would count as a high
  score there. Without `maxKey` it hides the key in rooms. An older server ignores `level` and
  `followsKey` in `singer`, and a `key` message, without closing the socket.
- Migrations that are merged are never edited. The next free number is **0070** (2026-12-26); check
  again when starting.
- A new route needs a unique `operation_id`, `docs/openapi.json`, `pnpm gen:api` and an entry in
  `crates/mbl-mcp/EXCLUSIONS.toml`.
- New texts are translated to all 22 languages (`UI_PHRASES_22`); `coverage.test.ts` must pass.
- Routes call `Services`, never `mbl_db`. Access to a song goes through the service.
- A button a remote should reach has `data-tv-action`.
- Test programs of `mbl-server` are named with `--test`; heavy builds do not run on the Pi.
- Browser tests are silent, and the player is closed afterwards.

## Review focus

1. An app that knows no key is in the room (all released ones, up to 0.6.0): it would miss almost
   every note in another key, so the TV names it beside the key before it is changed (Task 7).
2. The key is pressed quickly −1, −2, −3: only −3 is played, whichever file is ready first (Task 6).
3. The next song starts while a file is being made: it plays in its original key (Task 6).
4. A saved microphone is not plugged in: the computer's default is used and the choice is kept
   (Task 2).
5. A microphone is pulled out during a song: that singer stops with a message, and the others go
   on (Task 3).

---

## Part A: level and microphone

### Task 1: the level

**Files:** `web/src/utils/karaokeScore.ts`, `web/src/components/player/KaraokeSinger.tsx`,
`web/src/components/LyricsPanel.tsx`, `web/src/pages/KaraokeJoin.tsx`,
`web/src/components/player/KaraokeHost.tsx` (`Leaderboard`), `KaraokeWinner.tsx`,
`crates/mbl-service/src/streaming/karaoke.rs`,
`crates/mbl-db/src/repo/{karaoke_scores,karaoke_history,karaoke_book,online_songs}.rs`,
migration `0070_karaoke_level.sql`. Tests beside each, and `crates/mbl-server/tests/karaoke_room.rs`.

**Produces:**
- `type KaraokeLevel = "easy" | "normal" | "hard"`,
  `LEVEL_TOLERANCE = { easy: 2, normal: 1, hard: 0.5 }`,
  `hits(note, midi, level = "normal")`, `new KaraokeScorer(voice, level = "normal")`,
  `storedLevel()` and `storeLevel()` with the key `mbl.karaoke.level`.
- Rust `enum KaraokeLevel { Easy, Normal, Hard }`; an optional `level` in the client message
  `singer`, in `KaraokeMember`, `KaraokeRanked` and `KaraokeHighScore`, left out when Normal.
- `onSinging(singing, voice, level)`.

- [x] Write the failing tests. `karaokeScore.test.ts`, for a note at pitch 0 (MIDI 60):
      `hits(note, 62, "easy")` and `hits(note, 61, "normal")` are true;
      `hits(note, 62, "normal")` and `hits(note, 60.6, "hard")` are false;
      `hits(note, 60.4, "hard")` is true; a rap note is hit at every level.
- [x] Write the failing Rust tests. `easy_is_ranked_but_not_a_high_score`: Ann gets 9,000 on Easy
      and Bo 5,000 on Normal. The ranking is Ann, Bo with `level: "easy"` on Ann, the high scores
      hold only Bo, and `newRecord` is false.
      `a_room_keeps_what_older_apps_read` gets `hasLevels` and nothing else.
- [x] Run `pnpm -C web test karaokeScore` and `cargo nextest run -p mbl-service karaoke`; both fail.
- [x] Add the migration: `level TEXT NOT NULL DEFAULT 'normal'` on `karaoke_history_members`,
      `karaoke_scores` and `online_karaoke_scores`.
- [x] Implement. `finish` leaves Easy out of what it records as high scores, and `new_record` is
      false when the winner sang on Easy. `top_songs` and `my_best` leave out `level = 'easy'`.
- [x] Add a **Level** select beside **Part** (Easy, Normal, Hard). A change starts the points over,
      as a change of part does. The level shows after the name on the board when it is not Normal.
- [x] Regenerate OpenAPI and the types, translate, run both suites and `cargo xtask openapi-check`.
- [x] Commit: `feat(karaoke): easy, normal and hard points`.

### Task 2: choose the microphone

**Files:** create `web/src/utils/microphones.ts` and `web/src/utils/singerMic.ts` with tests; modify
`KaraokeSinger.tsx`, `web/src/utils/{karaokeRecorder,micDelay,karaokeVoice}.ts`.

**Produces:**
- `interface MicChoice { deviceId: string; label: string; side: "both" | "left" | "right" }`;
  `deviceId: ""` is the computer's default.
- `listMicrophones(): Promise<MicChoice[]>`; a device with two channels gives three choices, since
  a pair of SingStar microphones is one device with a singer on each side.
- `storedMic()`, `storeMic(choice)` with the key `mbl.karaoke.mic`.
- `micConstraints(choice, base: MediaTrackConstraints): MediaStreamConstraints`. A side needs
  `channelCount: 2` and `echoCancellation: false`, as echo cancellation mixes the sides together.
- `openMic(choice, base): Promise<{ stream: MediaStream; fellBack: boolean }>`.
- `class SingerMic { start(choice, remoteSound): Promise<void>; read(): { midi: number | null };
  readonly latencyMs: number; onEnded: () => void; stop(): void }`: the AudioContext, analyser,
  channel splitter and latency sum that are in `KaraokeSinger.start` today.

- [x] Write the failing tests: the constraints for the default, for one device and for its left
      side; a two-channel device gives "both", "left" and "right"; `openMic` with a device that is
      gone (`OverconstrainedError` or `NotFoundError`) opens the default, gives `fellBack: true`
      and leaves `storedMic()` as it was; `NotAllowedError` is thrown on.
- [x] Run `pnpm -C web test microphones singerMic`; it fails.
- [x] Implement, and move the loop from `KaraokeSinger.tsx` to `SingerMic`. The existing
      `KaraokeSinger.test.tsx` must pass unchanged.
- [x] Add a **Microphone** select, shown when there is more than one choice. Browsers give the names
      only after the microphone is allowed, so the list is read again after the first start and on
      `devicechange`. When `fellBack` is true, show "{0} is not connected. The computer's own
      microphone is used."
- [x] Use the same choice in recording, **Measure** and **Sing on the TV**. The mic delay is kept
      per microphone: `mbl.karaoke.delay.<deviceId>`, falling back to the old key.
- [x] Translate, run `XDG_RUNTIME_DIR=/tmp just web-check`, commit:
      `feat(karaoke): choose the microphone`.

### Task 3: several microphones at one computer

**Files:** create `web/src/components/player/LocalSingers.tsx` with a test; modify
`KaraokeHost.tsx` and its callers in `Player.tsx` and `OnlinePlayer.tsx` (pass the notes).

**Consumes:** `SingerMic`, `listMicrophones`, `KaraokeLevel`, `KaraokeScorer`, `KaraokeRoomClient`.

**Produces:** `LocalSingers(props: { code: string; song: KaraokeSong | null; clock: () => number;
playing: boolean })`. Each singer joins with `POST /karaoke/rooms/{code}/join` and has a
`KaraokeRoomClient` of its own. One account may join more than once, so the server needs no change.

- [x] Write the failing tests with two pretend microphones: two singers send a `singer` message each
      with their own names, and points only from their own microphone; a microphone already in use
      is not offered again; when one track ends, that singer sends `singing: false`, a message
      names the microphone and the other's points go on; removing a singer calls `leave`; there is
      no **Add** button at four singers.
- [x] Run `pnpm -C web test LocalSingers`; it fails.
- [x] Implement under **Microphones on this device** in the room panel: name, microphone, level and
      part per singer, **Add a singer** and **Remove**, all with `data-tv-action`.
- [x] Keep the singers when the room goes on to the next song: `CarriedRoom` gets
      `singers: { memberId, name, mic, level, voice }[]`. Test that no new member joins.
- [x] Update the handbook (`docs/book/src/media-breadth.md`), translate, run the web check, commit:
      `feat(karaoke): several microphones at one computer`.

Phones and tablets often allow only one microphone at a time. The second then shows the browser's
error, and singers use a phone each as today.

---

## Part B: key change

### Task 4: one place where the song enters the graph

**Files:** `web/src/utils/{audioGraph,vocalCut,backingTrack}.ts` and their tests.

Today the vocal cut and the backing track both rewire `graph.source`, so they cannot be used
together. A song in another key needs both.

**Produces:** `AudioGraph.music: GainNode`, wired `source → music → [vocal cut] → input`. The vocal
cut works between `music` and `input`; a replacing track goes into `music`.
`setBackingTrack(graph, song, url)` keeps its signature.

- [x] Write the failing test: with a replacing track and "Vocals: off" on at once, the replacing
      track's node reaches `input` only through the cut, and removing either leaves the other.
- [x] Run `pnpm -C web test audioGraph vocalCut backingTrack`; it fails.
- [x] Implement; existing tests for night mode, visualiser and recording pass unchanged.
- [x] Commit: `refactor(web): the vocal cut and a replacing track work together`.

### Task 5: the server makes the file

**Files:** create `crates/mbl-service/src/catalog/karaoke_key.rs`,
`crates/mbl-api/src/routes/karaoke_key.rs`, `crates/mbl-server/tests/karaoke_key.rs`; modify
`Services`, `openapi.rs`, `EXCLUSIONS.toml`, `cache_sweep.rs`.

**Produces:**

| Call | Answer |
|---|---|
| `POST /api/v1/items/{id}/karaoke/key?semitones=-3&track=song` | `KeyStatus { state: "ready" \| "making" \| "failed" }`; starts the work when needed |
| `GET /api/v1/items/{id}/karaoke/key/audio?semitones=-3&track=song` | the file with `Range`, 404 until ready |
| The same two under `/api/v1/online/songs/{key}/karaoke/key` | `track=backing` only |

- `track` is `song` or `backing`; `backing` is 404 without a separation. `semitones` outside −6 to 6,
  or 0, is 422. Tracks over 15 minutes are 422.
- `KaraokeKeyService::{status, audio, song_status, song_audio}` takes the `Actor`, and finds the
  file through `StemService` so the access rules stay in one place.
- `fn filter(semitones: i8, rubberband: bool) -> String`. With *p* = 2^(semitones/12):
  `aresample=44100,rubberband=pitch=p`, else
  `aresample=44100,asetrate=44100*p,aresample=44100,atempo=1/p`. Whether `rubberband` exists is asked
  once from `ffmpeg -filters`.
- Files: `<cache>/karaoke-key/<name>.m4a`, AAC 192 kbit/s, written through a temporary file. The
  name is a hash of the source's path, size, time, track and semitones, so a changed song gets a
  new file. The folder keeps at most 500 MB, least recently played out first, never one played in
  the last hour.
- One file is made at a time, at low priority, with two threads. Asking twice joins the first.

- [x] Write the failing tests. Unit: `filter(-3, true)` and `filter(-3, false)` as text; the size
      limit removes the oldest. Integration, with a 440 Hz tone made by FFmpeg: at −3 the strongest
      tone is 370 Hz ±2 and the length is within 50 ms of the original, for both filters; a user
      without the library gets 404 on both calls; 0 and 7 give 422; two calls at once start FFmpeg
      once; `Range` gives 206.
- [x] Run `cargo nextest run -p mbl-server --test karaoke_key`; it fails.
- [x] Implement, add the four MCP exclusions, regenerate OpenAPI and the types.
- [ ] Check that Gyan's full FFmpeg build has `rubberband` (Windows); the fallback covers it if not.
- [x] Run the tests, clippy and `cargo xtask openapi-check`; commit:
      `feat(karaoke): the server makes a song in another key`.

### Task 6: the key in the player

**Files:** create `web/src/components/player/useKey.ts` with a test; modify `Player.tsx`,
`OnlinePlayer.tsx`, `LyricsPanel.tsx`, `KaraokeSinger.tsx`, `KaraokeNotes.tsx`.

**Produces:** `useKey(target: () => StemTarget | null, track: () => "song" | "backing")` →
`{ wanted(): number; playing(): number; making(): boolean; problem(): string; change(step: 1 | -1):
void; reset(): void; url(): string | null }`, and `keyShift` on `LyricsPanel` and `KaraokeSinger`.

- [x] Write the failing tests: −1, −2, −3 pressed in a row while the answers come in reverse order
      plays only −3; `target` changing while a file is made sets `wanted` to 0 and starts no track;
      a failed file keeps the earlier key and shows why; with `keyShift` −3, a singer three
      semitones below the note is on it, and is drawn on its bar.
- [x] Run `pnpm -C web test useKey KaraokeSinger`; it fails.
- [x] Implement. The song goes on in the key it has until the file is ready, asked once a second.
      `playing()` changes only when the new track plays, and `keyShift` follows `playing()`, so the
      points never follow a key nobody hears. **Scored pitch = measured pitch − key**, for the
      points and for the singer's line; the bars stay where they are.
- [x] Add **Key** with − and + in the karaoke view: "Original", "−3", "Changing the key…", and a
      press on the number goes back. It is hidden while casting, and for a video without a
      separation. "Vocals: backing track" asks for `track=backing`.
- [x] Try it in the browser, silent: change key in a playing song, seek, night mode on. (The next
      song is covered by tests only.)
- [x] Translate, handbook, web check, commit: `feat(karaoke): change the key of a song`.

### Task 7: the key in a room

**Files:** `crates/mbl-service/src/streaming/karaoke.rs`, `crates/mbl-server/tests/karaoke_room.rs`,
`KaraokeHost.tsx`, `KaraokeJoin.tsx`, `LocalSingers.tsx`.

**Produces:** the client message `key { semitones: i8 }` (host only, −6 to 6); `KaraokeRoom.key`,
left out at 0; an optional `followsKey: bool` in `singer` and `KaraokeMember`, left out when false.

- [x] Write the failing tests: a member who is not host gets Forbidden; a new song sets the key to
      0; a room at key 0 has `maxKey` and otherwise the fields it had; the host's panel names a singer without
      `followsKey` beside the key, already at key 0, and names nobody when all follow.
- [x] Run `cargo nextest run -p mbl-service karaoke` and `pnpm -C web test KaraokeHost`; both fail.
- [x] Implement. The host sends `key` when `playing()` changes. Joined devices and local singers
      use `room.key` as `keyShift` and send `followsKey: true`. The panel's text:
      "{0}'s app cannot follow a changed key and would get the wrong points."
- [x] From the Android session, which has built its side (2026-12-26): `followsKey` comes with
      `singer`, so name only members who sing or have points. Send the room back after every
      `key`, as the TV app repeats it until the room's value is right; it sends the key only when
      the room's clock has gone over to the new song. The apps' recordings hold the voice alone:
      played over the song in its original key they would be wrong, so recordings need an optional
      `key` (not built anywhere).
- [x] Run all karaoke tests, the web check and OpenAPI; commit:
      `feat(karaoke): singers in a room follow the key`.

---

## The apps (MBL-Android and Quest, in their own repository)

- Send `level` and `followsKey`, take `room.key` off the measured pitch, show the level by the name.
- The TV app changes the key in its own player (Media3: `PlaybackParameters(1f, 2^(key/12))`),
  which the Android session prefers (2026-12-26, read in the code, not tried): no wait, and it also
  covers WebTV videos. Sound that is passed on undecoded (AC-3 to a receiver) cannot be changed, so
  it must be decoded or the choice hidden. The server's file is a reserve if large steps sound bad.
- A microphone plugged into the TV is a task of its own there: the released TV app does not ask for
  a microphone at all. The phone uses the system's microphone.
- The Windows app shows the server's web app and gets all of this from it.

## Trying it with people

The level's limits, the delay and the points have never been measured with real voices. Do this
after Part A, with three or four singers:

- [ ] One song sung on each level by the same person, with a phone and with a headset: Hard should
      give clearly fewer points, but a good singer should still pass 6,000. Else change 0.5.
- [ ] The same song in UltraStar Deluxe: is the order between the singers the same?
- [ ] Two microphones a metre apart: how many points does a silent singer get from the other's voice?
      Above 500 of 10,000, add a rule that only the louder microphone counts.
- [ ] After Part B: −3 and +3 on songs people know. Does the voice sound right, and do the points hold?

## Order

| Step | Size | Can be released alone |
|---|---|---|
| Task 1, level | small | yes |
| Task 2, choose microphone | medium | yes |
| Task 3, several microphones | medium | yes, needs 1 and 2 |
| Tasks 4–6, key when singing alone | large | not before Task 7: the room would score wrongly |
| Task 7, key in rooms | small | with 4–6 |

One pull request for Part A and one for Part B.
