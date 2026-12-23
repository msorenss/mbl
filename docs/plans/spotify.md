# Spotify in MBL: what is possible, and a plan

The user, 2026-12-22, when the M9 demo source was removed: "vi vill ha en riktig spotify plugin
åtminstone". S1–S3 are built (2026-12-23, see *Status*). Spotify's rules below were read on 2026-12-22 (the policy in its
version effective 2027-01-07); how they apply to MBL is our reading, not legal advice.

## What Spotify allows

| Rule | What it means for MBL |
|---|---|
| Playback only for Premium subscribers, through Spotify's own player (Web Playback SDK) or on a Spotify Connect device ([policy](https://developer.spotify.com/policy) IV.1, [SDK](https://developer.spotify.com/documentation/web-playback-sdk)) | MBL never gets the sound itself: no streaming through the server, no Cast through MBL, no downloads |
| Not integrated with streams or content from another service, **song lyrics included** (III.5) | No karaoke and no lyrics from LRCLIB or USDB over a Spotify song |
| Not synchronised with visual media (III.6); not mixed or overlapped with other audio (III.7) | No visualiser driven by the song, no crossfade, no voices from phones on top |
| No games (III.2), no analysis (III.13), nothing for AI (III.14) | No scores, no sonic radio or mixes, no play statistics, nothing to the assistant |
| No control by voice (III.3) | The assistant's Talk button must not control it |
| Must not replicate Spotify's core experience (III.11); must credit Spotify, link back and show the cover (II.4, II.5) | A page of its own with a clear purpose, not a second Spotify |
| Sign-in returns only to an `https` address, or to `127.0.0.1` with a port ([redirect URIs](https://developer.spotify.com/documentation/web-api/concepts/redirect_uri)) | The server needs HTTPS, as for the microphone in karaoke |

Each household registers its own app with Spotify. Such an app is in *development mode*: its
owner needs Premium and it takes at most five users
([TechCrunch](https://techcrunch.com/2026/02/06/spotify-changes-developer-mode-api-to-require-premium-accounts-limits-test-users/)).
More needs *extended access*, which the policy offers to businesses only (VII.3), so MBL cannot
ship one shared app. The API still has a user's own playlists and their songs, saved music, search
(10 results) and playback control
([February 2026 changes](https://developer.spotify.com/documentation/web-api/tutorials/february-2026-migration-guide)).

There are unofficial libraries that fetch the sound directly. They go round Spotify's player and
its terms, can cost the user their account, and are left out, by the same rule as for other
plugins: nothing that bypasses protection, sign-in or payment.

## Not a WASM plugin

A plugin has one set of settings per server and no storage, and cannot send `PUT`
([ADR 0009](../adr/0009-what-becomes-a-plugin.md)). Spotify needs a sign-in per person, tokens
that are renewed, and `PUT` for play and pause. So it is built as an optional part of MBL, like
Trakt: off until an admin enters the app's client ID, and each person then connects their own
account. Signing in with PKCE needs no client secret.

## Steps

| Step | What | Size |
|---|---|---|
| S1 | **Connect and bring playlists.** Account → connect Spotify; a Spotify page with the person's playlists and saved songs; *Make a playlist from what I have*: match them to MBL's own music by artist, title and length, make an MBL playlist, and list the songs MBL lacks | M |
| S2 | **Remote for Spotify.** What is playing, play/pause, next, volume and choice of device (phone, TV, speaker: Spotify Connect). Works from the web and later the apps, since the server makes the calls. Needs Premium | S–M |
| S3 | **Play in the browser** with Spotify's player on the Spotify page, separate from MBL's player. Needs Premium | M |

S1 first: it gives something Spotify's own app does not, and the policy explicitly lets a person
move their own playlists' details (III.9). In the music MBL has itself, everything works: lyrics,
karaoke, visualiser and radio. S3 last, if at all: Spotify's app already does it better.

## Karaoke

The user, 2026-12-23: "Fundera på om vi kan få med karaoke via spotify också". Not over Spotify's
own sound: lyrics (III.5), pictures in time with the music (III.6) and games (III.2) are all
ruled out. What is possible, and part of S1, is to let a Spotify playlist choose the songs: MBL
finds them in its own song book (tracks with a karaoke file, timed lyrics or a separated voice,
and videos someone played) and makes a karaoke list, which a karaoke room can queue. MBL does not
search USDB or YouTube for the missing songs by itself, since that would send Spotify's content
to others (Developer Terms IV.2); a person can search for a title there as before.

## Status

S1, 2026-12-23. `mbl_service::spotify` (`matching.rs` recognises songs), `routes/spotify.rs`,
`repo::spotify` + migration 0058, web `pages/Spotify.tsx` and `SpotifySettings.tsx`, handbook
`spotify.md`.

- Sign-in: Authorization Code with PKCE, no secret, state bound to the user and the browser. The sign-in ends 180 days after approval, renewed or not.
- The API as of February 2026: `/playlists/{id}/items` with `item` (the old `track` is still
  read). 429 is waited for up to 5 s.
- The Developer Terms (version of 2026-12-08, read in summary) allow no stored copy of Spotify's
  content and want a person's data deleted within five days of disconnecting: only the sign-in is
  stored, songs are in memory for five minutes, and disconnecting deletes both at once.
- Not given to MCP or the assistant (exclusions).
- Since Spotify's December 2026 change apps may read other people's playlists too, so every
  playlist can be opened; one Spotify still refuses says so.

S2, 2026-12-23. `spotify/player.rs`, `GET/POST /api/v1/users/me/spotify/player`, `GET …/devices`,
web `SpotifyRemote.tsx` and `utils/spotifyRemote.ts` on the Spotify page, a link from Remote.

- Two more scopes (`user-read-playback-state`, `user-modify-playback-state`). What a person
  approved is stored (migration 0059); one who connected before is asked to connect again.
- What plays is read every five seconds and just after a song ends, only while the page is in
  view, and once a minute after a 429. Nothing of it is stored.
- No seeking: the design guidelines want the progress bar only to show. No shuffle or queue.
- Spotify's reasons `PREMIUM_REQUIRED` and `NO_ACTIVE_DEVICE` are known from older documentation;
  a refusal without them gets a general text.

S3, 2026-12-23. `utils/spotifyPlayer.ts` (Spotify's Web Playback SDK), `SpotifyHere.tsx`,
`POST /api/v1/users/me/spotify/player/token`, setting `spotify_browser_player`.

- The SDK is a script from Spotify that must run in MBL's own page: a sandboxed frame has no
  protected playback. There it could read the session token in `localStorage`, the reason
  [ADR 0009](../adr/0009-what-becomes-a-plugin.md) allows no plugin scripts. So it is a choice for
  the administrator, off from the start and explained at the switch, and the script is fetched only
  when a person presses *Play in this browser*.
- The scopes `streaming user-read-email user-read-private` are asked for only when it is on; who
  connected before connects again. The browser gets the person's own one-hour Spotify token
  (`no-store`), never the renewal token.
- The player is one more device for the remote and lives while the Spotify page is open. It pauses
  when MBL's own player opens or anything else on the page makes a sound (III.7).
- Needs a secure address (https or this computer) and a browser with protected playback.

Open:

- Not tried against the real Spotify with an account. The player's real script was loaded once
  (2026-12-23) with a made-up token, in a browser without protected playback: it started and said
  so. Sound has not been heard; the rest was tried with a stand-in.
- The design guidelines want Spotify's logo by its content; MBL writes the name and links to each
  song. The logo is a file to download from Spotify under its own terms.
- The terms ask for encryption at rest; MBL's database, with this sign-in as with Trakt's, is
  protected by file permissions only.
- The terms want a privacy policy and an agreement shown to users. The page says what is read and
  kept; whoever registers the app is the one Spotify holds to the terms.
