# Web player & seek previews

Start a title from its detail page. The title page lets you choose quality,
audio track, subtitles and the AI companion before you press Play; the choices
are remembered for the next title.

## Seek previews

Point at the timeline with the mouse, or focus the seek slider with the
keyboard, to see a preview image. The arrow keys move the position while the
slider has focus. The image follows the current media version, even when the
server has picked an optimised file.

Previews are made from the video's real keyframes, one frame per 10 seconds,
in JPEG sheets of 10 × 10 frames. They are coarse seek previews: the keyframe
spacing decides how precise they are. Short clips also get an image.

A scan with new or changed videos queues the previews as background work. If
previews are missing when you open the timeline, they are queued then. The
player says the images are waiting for the server and tries again for a limited
time; playback does not wait for them. The work uses one CPU thread and steps
aside when playback or heat needs it, without using up the job's retries.

A frame that cannot be decoded never becomes a placeholder image. After an
error, point at or focus the slider again to retry; after a permanent job error
the server waits five minutes before queueing a new attempt. Changed source
files and missing sheets invalidate the cache. Previews need the same library
and age permission as the video.

The sampling uses FFmpeg's [fps filter](https://ffmpeg.org/ffmpeg-filters.html#fps).

## Pictures for titles without artwork

A title without artwork (for example in a library without TMDB metadata) shows
a picture taken from the video on the start page, in the Continue watching and
Up next rows and in the player's Up Next box. An episode without its own
artwork shows its season's or show's poster and backdrop.

## Starting and switching streams

While the player shows **Preparing playback…** the server waits for a readable,
non-empty direct source or the first finished HLS video fragment with its init
segment. The wait is limited by the server's configured window (15 seconds for
HLS by default). Known early hardware errors can fall back to the next backend.
If the start fails, the reason is shown.

**Automatic quality.** With the quality limit on *Automatic* the browser picks between the
levels the server offers (a 640 px level under 720p conversions, and a 720p level under
1080p conversions made on a graphics card). When there is nothing lower to switch to (a
file played as it is, or a conversion with one level) and playback keeps stopping to wait
for data (three stops within 90 seconds, or one longer than 8 seconds, not counting the
first seconds after a start or a jump), the player asks the server for a lower bit rate,
one step at a time (20, 12, 8, 4, 2, 1 Mbit/s), shows a message and keeps the place. The
quality menu then says *Automatic (now …)*. The same happens while casting when the
Chromecast keeps buffering. Choosing a quality yourself turns this off.

When you change quality, audio sync or a track, the old session keeps playing
while the new one is negotiated. If preparing fails, the old one stays. A
successful switch uses the latest position and pause state, even if you kept
watching while the answer was on its way. Failed or cancelled candidates are
cleaned up and write no history before playback is confirmed. Closing the
player cancels its pending start.

The check confirms the server's first data. It does not guarantee that every
browser or receiver can decode the film, or that the rest of the file is
intact.

On a Raspberry Pi (no GPU encoder), a stream that has to be re-encoded, for
example at the lower bitrate used outside home, is at most 1280 px wide so the
first segment is ready in time.

**Jumping in a converted stream.** When the video is re-encoded, a jump beyond what
is already converted restarts the conversion at the new place, and the player waits
for the first piece there. These streams are cut in 2-second pieces (6 seconds
otherwise), so on a Raspberry Pi 5 with a 1080p film playback starts again about
2 seconds after a jump (it was 4–8 seconds with 6-second pieces). Streams where the
video is copied, and Cast, keep 6-second pieces. The playback answer's
`seekRestartMs` says how long such a jump has usually taken on this server, so apps
that jump to catch up (watching together) can aim that far ahead.

## Errors and retries

After a temporary HLS network error the player shows **Connection interrupted.
Retrying** and makes at most two attempts of its own for the current stream.
Requests and recovery have time limits. A pause made while waiting is kept even
when the playlist is loaded again. Lasting access, format and decoding errors
stop loading and show a reason.

**Retry playback** prepares a new session at the saved position, with the same
audio and subtitle tracks, audio sync and quality. The failed session is
released first so its transcode slot can be reused. The prepared stream stays
paused; press Play to continue. A format error may need another quality.

Retry is also offered when the first negotiation fails or a direct stream
cannot be played. Retries stop when the player closes or changes source.

Notices over the player (Cast errors, "Starting playback on the receiver…",
next-episode errors, subtitle errors) clear themselves after 8–12 seconds. The
playback error with Retry stays until you act.

## Pausing and the session's lifetime

While the web player is open it sends a heartbeat every five seconds, also when
paused or buffering. The server renews the session without moving the seek
position. Abandoned HLS sessions are removed after 60 seconds without a
heartbeat or media request; abandoned direct sessions also leave the player
list. The server watches the transcode disk quota and pauses an FFmpeg process
that runs too far ahead of the viewer. Transcoding works in `/run/mbl/transcode`
(memory) when the service has it. When the server stops, processes are closed
and their temporary folders removed.

The operating system or browser can stop timers while the device sleeps or a
tab stays in the background. If the session has been removed by then, the
player shows **Resume playback**, which prepares a new stream at the current
position with the same tracks, quality and audio sync. A paused film stays
paused. Low disk space can also evict an HLS session; the same button resumes
it when space is available. No watch history is saved for a start that is only
waiting or blocked by autoplay.

## Audio and subtitle tracks

Choose **Audio track** during playback to change language or audio track. The
server takes the track from the current file and renegotiates at the current
position, keeping quality, audio sync and subtitles. A pause made while the
switch waits is respected. If the switch is refused, the current session and
choice stay and the server's reason is shown.

The CC menu lists the text and image subtitle tracks. Text the profile can show
on its own switches without a new video stream; ASS/SSA is converted to WebVTT
for web profiles. Tracks marked **video conversion** need a new negotiation to
be burned in; so does turning off or replacing a burned-in subtitle. **Off** is
kept through later quality or audio changes. Embedded text subtitles are
counted as subtitle tracks for FFmpeg's
[subtitles filter](https://ffmpeg.org/ffmpeg-filters.html#subtitles-1), and
external files are read only inside the library roots.

Embedded subtitles are extracted from the file once, all text tracks in one
pass, by a background job after a scan (`media.subtitles`). The player shows
**Preparing subtitles…** if you start before that is done.

### Subtitle settings

The player's settings sheet has the subtitle options next to quality, audio
and sync (on narrow screens they stack): size, font, colour, background and
**Match subtitles to the speech**. The same options are on the title page under
**Subtitle settings**. They are saved with your account and sent to Cast.

**Match subtitles to the speech** compares the subtitle timing with where people
speak in the audio and shifts it when the subtitles are early or late (within
±30 seconds), or made for another frame rate (25 vs 23.976 fps). Subtitles
already in time are left as they are. The first time for a film the server
reads its whole audio track (about a minute on a Raspberry Pi), after that the
result is cached.

## Finding subtitles

When an administrator has entered an OpenSubtitles API key (**Server settings →
Libraries & metadata → Subtitle search**; a username and password give more downloads per day), film
and episode pages show **Find subtitles**, and the player's subtitle menu shows
**Find subtitles…**. Choose a language, search and download: the file is saved
next to the video as `<name>.<language>.srt` (another one in the same language
becomes `<name>.<language>.1.srt`) and becomes a track at once, without a
rescan. In the player the new subtitle is selected straight away. Films are
searched by TMDB/IMDb id, episodes by the show's TMDB id with season and
episode, anything else by name. The MBL service must be allowed to write in the
media folder; otherwise the error names the folder. Managed profiles cannot
download.

A downloaded subtitle is often timed for another release of the film (a few
seconds early or late, or for 25 instead of 23.976 frames per second). After the
download MBL compares its cues with where people speak in the video and, when
that fits clearly better, moves the cues and writes the `.srt` file back in place
(within 30 seconds either way). A well-timed file is left as it is. For a video
whose speech has not been mapped yet this reads the whole file once, which can
take a minute or two on a Raspberry Pi; turn the subtitles off and on again
afterwards to get the new timing.

## Up next

During the last 30 seconds of an episode (and when it ends) the player shows
the next one, with its picture, also across seasons. Continuing on its own is
opt-in for the current chain of episodes. Series and season pages have **Play**
(or **Resume S2E9**) for the next episode to watch, and **Play on device**.

## X-Ray, sleep timer and clips

- **X-Ray** (top of the player) lists the title's cast and, while it plays, the
  chapter, the subtitle line on screen and what MBL sees in the scene (objects
  from the NPU or ONNX Runtime, and a sentence when a vision model is installed).
  Nothing after your position is shown.
- **Sleep timer** stops playback after 15–90 minutes, or at the end of the title
  (then nothing starts on its own). When three titles in a row have started on
  their own without anyone touching the player, MBL pauses before the next and
  asks **Are you still watching?**
- **Clip** makes a link to up to ten minutes of the title (the last 30 seconds by
  default): `/item/<id>?t=<start>&end=<end>`, in seconds. The title page then
  offers **Play clip**, and playback pauses at the clip's end. Only people signed
  in to your server who may see the title can play it.

## 3D and 180°/360° video

MBL tells players how a 3D or 180°/360° video is laid out, so a headset (MBL Quest) can show
each eye its own half or wrap the picture around you. The title page shows it as a badge
(**3D Half-SBS**, **3D OU**, **180°**, **360°**).

MBL reads the layout from the file's own metadata (Matroska's stereo mode and MP4's stereo and
spherical boxes, as FFmpeg reports them). Most files have none, so tags in the file name count
too, as whole words between dots, dashes, underscores or spaces:

| Tag | Layout |
|---|---|
| `HSBS`, `Half-SBS` | side by side, each eye squeezed to half the width |
| `FSBS`, `Full-SBS` | side by side, each eye at full width |
| `SBS`, `LR` | side by side; half or full from the picture's shape |
| `HOU`, `Half-OU`, `HTAB` | over-under, each eye squeezed to half the height |
| `FOU`, `Full-OU` | over-under, each eye at full height |
| `OU`, `TAB`, `TB` | over-under; half or full from the picture's shape |
| `180`, `VR180` | 180° equirectangular |
| `360`, `VR360` | 360° equirectangular |

For example `Avatar.2009.3D.HSBS.1080p.mkv` or `Reef_dive_180_LR.mp4`. The short tags (`OU`,
`TAB`, `TB`, `LR`, `180`, `360`) do not count as the first word of the name, so a film called
*360* stays a flat film. Metadata wins over the name. A renamed file counts as soon as MBL
has noticed the new name (the library watcher or the next scan).

When MBL converts a 3D video, each eye stays in its half. A full side-by-side or over-under
picture that has to be made smaller anyway (a lower bit rate, or the 1280 px limit on a
Raspberry Pi) is sent as half instead: a 3840 × 1080 full side-by-side film becomes
1280 × 720 half side by side, so each eye keeps 720 lines instead of 360. The playback answer
then says `half_sbs` (or `half_ou`). Subtitles that MBL burns into a 3D picture are drawn into
each eye. Frame-sequential 3D (Blu-ray MVC) and cube-map or fish-eye video are not recognised
and play as ordinary video.

## Remote control

A browser that plays registers as a player for the account. **Remote control**
(`/remote`) on another device signed in to the same account shows it, as well
as Chromecast sessions and players on [linked servers](linked-servers.md), with
play/pause, 10 s back, 30 s forward, stop and volume. **Play on device** on a
title page starts the title on such a device. Only devices that are playing are
listed; a tab that is not playing cannot be started remotely. Other users do
not see your devices. The browser may need a click before sound plays when
playback was started remotely.

While you control a player, what the AI companion says about what it plays
pops up as a notice on the remote (or is read aloud with **Read companion
comments aloud**).

Quality and audio sync while casting are described in
[Chromecast & Remote Playback](chromecast.md).

## Offline downloads

Apps can download a title to watch without a connection (`POST
/api/v1/items/{id}/downloads`): the original file, or a converted H.264/AAC MP4
in 720p or 1080p. The conversion aims for a fixed picture quality and spends
only what a scene needs, up to 2.5 Mbit/s for 720p and 5 Mbit/s for 1080p, and
never more than the original file itself uses. An hour of 720p is usually about
0.5 GB and at most about 1.2 GB. Until the file is ready, `estimatedBytes` says
how large it will be at most. Converted files are kept in the cache and shared
by everyone who downloads the same title in the same quality.
