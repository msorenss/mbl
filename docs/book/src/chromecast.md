# Chromecast & Remote Playback

The web player casts with the Google Cast Web Sender SDK and falls back to the
browser's Remote Playback API (AirPlay and similar, depending on the browser).
Verified devices, known limits and the troubleshooting flow are in the
[Cast runbook](https://github.com/msorenss/mbl/blob/main/docs/audits/cast-runbook.md).

## The MBL receiver

Since 1.4.1 every installation casts to MBL's own receiver, app id `4D0903C0`,
published at `https://msorenss.github.io/mbl/cast-receiver/index.html`. A
browser that had saved the old test id `422EE6A6` is moved to the new one. The
Google Default Media Receiver (`CC1AD845`) can still be chosen under
**Administration → Network & remote access → TVs & Cast → Google Cast receiver → Cast receiver application (advanced)**; it works, but gets
the safe 720p30 profile and cannot show companion comments or the karaoke view. The receiver
itself is described in [the receiver notes](https://github.com/msorenss/mbl/blob/main/docs/cast-receiver.md).

When a session starts, the sender asks the receiver what it can decode
(resolution, frame rate and H.264 profile, probed with the device's own
`canDisplayType`) and picks the matching server profile, for example
`nest-hub` (720p) or `chromecast-gen3` (1080p). The model is never guessed from
the device's name. A receiver that does not answer gets the safe 720p30
profile. The player shows the chosen ceiling and whether it was verified.

On a Raspberry Pi (no GPU encoder) Cast is encoded at most in 720p, since a
1080p encode cannot keep up. Servers with a GPU encoder and spare capacity can
offer two quality levels to a named Cast profile; the Pi stays at one.

## Using it

Open MBL on an address the receiver can reach, start a title and press the Cast
button, or use **Cast to TV** on the title page to start on the TV without
playing locally first. Your default subtitle and audio track go along.
Play/pause, seeking, volume and mute control the receiver; progress and stop
use the receiver's position. Cancelling the device picker returns to local
playback.

- **Audio track** can be changed while casting; the server renegotiates at the
  receiver's position and keeps the pause state.
- Text subtitles are sent to the receiver as tracks; burned-in subtitles are
  renegotiated into the video. Your subtitle style (size, font, colour,
  background) is sent as the receiver's text style and updated while casting.
- **Audio sync** between −10 and +10 seconds is applied in the server's audio
  stream (negative is earlier, positive later) and follows to the receiver.
  Video is copied when compatible; only the audio is re-encoded.
- **Quality** can be capped while casting through a new negotiation. On *Automatic*, a
  receiver that keeps buffering gets a lower bit rate by itself (see *Web player*).
- Speed and night mode are local controls and are disabled while casting.

If the server reports full transcode capacity, the player releases its own
earlier session and tries once more; if that fails it returns to local
playback at the saved position. If a saved audio sync stops the first start,
**Retry without audio sync** keeps your resume choice.

The web player renews a paused Cast session with the receiver's position. If
the browser or device sleeps longer than the server's timeout, the session can
still be removed; the player then asks you to disconnect and connect again.

A long Cast session no longer fills the transcode quota: segments already
played (more than a minute behind) are removed, and a stream someone is
watching is never stopped to make room.

## WebTV and karaoke videos

MBL asks for the video in a size the receiver can show, for example at most 720p
for a Nest Hub. Nothing is re-encoded: when the site has no such version, the
smallest one is sent and may not play. The Chromecast gets a key in the video's
address that opens that video and its subtitles only, and that ends with the
cast. A single file that the site serves itself is fetched directly from the site.

## The karaoke view on the TV

Cast a song or a karaoke video while the player's lyrics are set to **Karaoke**, and the TV shows
the notes, fills in the words as they are sung and counts in the first line, as in the browser. It
follows the TV's own clock. Choose another lyrics view in the player and the TV goes back to plain
text. A song without notes shows only its words.

This needs MBL's own receiver and lyrics with times. Points are not shown on the TV: a microphone
hears the TV's sound late, so sing for points in a karaoke room.

## Music and audiobooks

Songs and audiobook parts cast like films, from the player's Cast button:

- The TV (or a Nest Hub) shows the cover, the title, and the artist and album (or the author
  and the book). The receiver fetches the cover with the stream's own token
  (`/api/v1/stream/cover/{partId}`), since it cannot sign in.
- **Speakers without a screen** (Nest Audio, Nest Mini, Google Home, speaker groups) play
  music and audiobooks too. A film refuses them with "This Cast receiver does not support
  video".
- A queue goes on on the TV: when a song ends, the next one in the album, playlist, mix or
  book starts there, without the phone or browser having to keep the player open in front.

## Companion comments on the TV

With MBL's receiver, the AI companion's comments appear on the TV (at most
three bubbles for 15 seconds, namespace `urn:x-cast:com.mbl.companion`). Turn it
on in the player's chat, with **Show comments** → **On the TV**. When MBL is
reached over HTTPS, the receiver fetches the comments itself with a token valid
only for that session (8 hours), so they keep coming when the phone sleeps, and
reads them aloud with the server's voice when reading aloud is on. On a plain
HTTP LAN address the phone relays them instead.

## Up Next

Near the end of an episode the next available episode is shown, also across
seasons. **Play next episode** starts it on the connected receiver. Tick
**Automatically play next episode** to continue on its own in the current
chain; it is off by default and needs the web player to stay open.

Continuing on its own needs the receiver's current load to have reported
playing and then `IDLE` with reason `FINISHED`. Pause, buffering, stop,
interruptions and errors do not start the next episode, and late events from
earlier loads are ignored. The finished server session is closed first so its
transcode slot can be reused.

Native Remote Playback uses the existing source: it cannot start the next
episode, change audio sync or burn in subtitles, so those controls are disabled
until it is disconnected.

## Network and media

- Google Cast uses the server's `public_url` when set, otherwise the browser's
  origin. Loopback addresses are refused, since they point at the receiver.
- The receiver must support the server address, certificate and codec.
  Profiles are conservative but not a guarantee for every model.
- Media routes answer CORS preflights for direct streams, HLS and text tracks.
  Signed media links and hard-to-guess HLS paths are used; CORS does not change
  API permissions.

When Chromecast can use the video codec but needs repackaging or other audio,
MBL serves FFmpeg's real segment list, so segment lengths follow the source's
keyframes. The init segment and timestamps stay the same for the whole
session, also when the receiver first fetches the start and then resumes
further in. A late start or seek can take longer, since the copied video before
the target must be indexed; the preparation is limited to 60 seconds and
counts against the transcode quota.

## Player registry and commands

Presence is tied to the user and the sign-in session. The browser opens a
WebSocket command channel for its registered player (authenticated with the
`bearer.<token>` WebSocket subprotocol or the session cookie). Administrators
can control any player; others see their own. An accepted command means it was
queued for the client, not that the TV acted on it. Presence expires after 60
seconds without an update.

## Cast diagnostics in the player

Open **📊 → Cast diagnostics** (or press `s` for statistics) and choose **Copy
Cast log**. If the clipboard is not available, select the text and copy it by
hand. The view stays available after the receiver disconnects.

The log shows the device choice, the server negotiation's HTTP status, media
format, start position, the LOAD request and its acknowledgement, the
receiver's `isConnected`, `isMediaLoaded`, `playerState`, position and
duration, media updates and end reasons, commands, heartbeats and the command
channel. With MBL's receiver it also shows `receiver.caf.*` events (errors,
buffering, bitrate, video size). Times are given in UTC and as milliseconds
from the start of the attempt.

Media links have their query and fragment and the session capability ids
masked. No cookies, tokens, passwords or titles are logged; the receiver's name
is logged in `receiver.selected`. The log lives only in the current page's
memory, at most 200 events (the beginning plus the latest). A new attempt
replaces it and reloading the page clears it, so **copy it after the error and
before the next attempt**. It still contains the server's host and item ids;
check it before sharing.

Administrators also find these events, together with the server's, under
**Administration → Diagnostic logs**.

SDK references: [Media](https://developers.google.com/cast/docs/reference/web_sender/chrome.cast.media.Media),
[end reasons](https://developers.google.com/cast/docs/media/messages),
[supported media and CORS](https://developers.google.com/cast/docs/media).
