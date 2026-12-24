# Live TV, EPG & DVR

Administrators can discover HDHomeRun tuners and import M3U channels under
**Administration → Live TV & DVR → Tuners & sources**. Viewers use the **Live TV**
page: **TV guide**, **Channels** and **Recordings**. XMLTV text links programmes to the channels' EPG ids.
The guide shows a time window, now/next and programme search. From a programme
you can watch live or schedule a recording with start and end padding.

## Watching live

Press play next to an ordinary tuner channel. **Preparing live playback…** is
shown while the server prepares the first finished piece of video; **Cancel**
stops waiting. Source and capacity errors show the server's reason.

The server fetches the HTTP/HTTPS source and makes HLS with real fMP4
fragments. The browser gets an address on the MBL server and needs no access of
its own to the tuner's address, sign-in or CORS. The base profile is
software-encoded H.264, at most 1280 × 720 at 25 fps, with deinterlacing of
frames marked interlaced and AAC stereo. It shares the server's encoder limit
with ordinary playback. Hardware acceleration and HDR for live streams are not
done yet.

The live player has the usual video controls and limited network recovery.
After a lasting error the reservation is released and you can choose the
channel again. Closing, changing channel or the stream ending releases the
process; a channel change waits for the old process so its encoder slot can be
reused.

The client renews its reservation every 15 seconds. Without renewal it expires
after 45 seconds, whatever media is fetched, and the server's periodic cleanup
stops the process and removes the cache. The media address is a short-lived
secret link; do not share it. Disk quota and server shutdown can also close the
stream. The HLS cache is a small rolling window, not timeshift or recording;
after a long pause or sleep you may need to choose the channel again.

## Profiles and programme boundaries

A profile with an age limit may only start a programme that is on now and
allowed by the guide. Without a current guide programme the start is refused.
Unknown ratings follow the normal rating policy; PG or higher can allow
programmes without a rating. The guide hides programmes that are not allowed and
disables play when the current one is not. An open guide refreshes every 30
seconds.

Limited profiles watch one programme at a time: at the programme's end in the
guide, both the reservation and the player close, and the channel has to be
chosen again for the next allowed programme. Profiles without an age limit can
watch across programme boundaries.

Sign-in and the current rating policy are also checked on renewal, media
requests and server maintenance; signing out or losing rights closes the
stream. Non-administrators only get the server relay's address; raw channel
and tuner addresses are shown to administrators only.

## Recording and tuner limits

The DVR uses the same tuner reservations as live viewing. A busy tuner is never
overbooked: active reservations keep their place, and a recording that cannot
get one is marked **Failed** with the reason. There is no setting yet to stop
someone's live viewing in favour of a recording.

Schedule and status are kept in the database. A background process fetches the
channel with FFmpeg and writes MPEG-TS, or Matroska when the channel needs it, under the
server's `recordings/` data folder. Cancelling stops the process and removes its partial file. After a
server stop or restart, interrupted recordings and missed recording windows are
marked failed.

## Playing a saved recording

When a file is finished, the server checks it with ffprobe and stores the real
duration, tracks and format. The recording is added to the **TV recordings**
library automatically. On the **DVR Recordings** tab, choose **Play**; the
normal player is used, with resume, quality, audio tracks and history.
Recordings in progress and failed ones cannot be played. The list refreshes
every ten seconds while the tab is open.

Library permissions and the recording's age rating apply. Rating and
description are stored when scheduling, so they remain after the guide is
cleared. Pending and running recordings are shown to their owner and to
administrators; only they can cancel or delete one. Older finished files in the
recordings folder are catalogued when the server starts; missing, unreadable or
misplaced files get no play button. An ordinary library scan never imports the
DVR folder's partial files. **Delete** removes both the saved file and its
library entry after you confirm.

## Formats, subtitles and radio

The recorder saves MPEG-TS with the video, audio and subtitle tracks copied. MPEG-TS has no
place for some formats, such as FLAC sound and WebVTT subtitles; a channel that sends one is
saved as Matroska (`.mkv`) instead, still without encoding.
Several audio languages and DVB bitmap subtitles remain choices in the normal
player; browsers get DVB subtitles burned in when the track is chosen, and
**Off** shows the picture without them. MPEG-2/AC-3 and HEVC/AAC have been
verified with synthetic sources. The player adapts delivery to the client, for
example H.264/AAC in HLS.

Audio-only radio can be recorded too. It appears as a track in the same DVR
library and opens with **Play** or **Play partial** in an audio view with
title, timeline, volume and audio tracks.

Subtitles sent as **teletext** (common in Europe) and **closed captions** inside the picture
(CEA-608/708, North America) are read from the finished recording and saved as subtitle files
next to it, so every player can show them without encoding the picture. That happens in the
background, waits while someone is watching, and can take a few minutes for a long recording.
Only the teletext pages the channel names as subtitles are read. It needs an FFmpeg with
`libzvbi`, as in Debian's and most Linux packages; without it, teletext is left out. The FFmpeg
that comes with MBL for **Windows** does not have it, so there only closed captions are read. Checked
with hand-made broadcasts only, not yet with a real channel.

## Ad breaks

After a recording, MBL looks for ad breaks: places where the picture goes black and the sound
silent at the same moment, several times in a row at the distances adverts have. While a break
plays, the player shows **Skip ads**. In the player's settings, **Ad breaks → Skip
automatically** does it for you, once per break; go back into a break to see it. The choice is
kept in that browser.

It works on channels that cut to black between adverts. Others get no marks, and a mark can be
wrong, which is why the skipping is not automatic from the start. Nothing is cut out of the
file. Recordings shorter than five minutes are not searched. An administrator turns the search
off under **Administration → Live TV & DVR → Recordings**. Jellyfin apps get the breaks as
*Commercial* segments.

## A size limit for all recordings

**Administration → Live TV & DVR → Recordings** shows what the recordings take and has a
**Size limit for all recordings**; there is none from the start. When it is reached, MBL either

- removes recordings their owner has watched, then the oldest, until the rest fit, or
- starts no new recordings until there is room.

Choose **Keep** on a recording to protect it from this and from its series rule's own clean-up.
Recordings being played are never removed. If everything left is kept, new recordings wait.

## Profiles and scheduling

The recordings library is created the first time a recording or series rule is
scheduled. The administrator can then give managed profiles access in the user
settings. A profile with an age limit must pick an allowed programme from the
guide; the server uses the guide's channel, title, time and rating, and ignores
extra padding so the recording does not include another programme. Free time
ranges can be used by profiles without an age limit. Programmes that have ended
cannot be scheduled.

Permissions are checked again before and during recording; revoked access or a
deleted owner stops the job. The recordings library can be renamed, but its
path and the library itself cannot be changed with the normal library
controls. Finished recordings remain when their tuner or channel is removed;
pending jobs get a source error.

## Series rules and retention

**New Series Rule** can be limited to a channel, a season, episodic programmes
and the guide's "new" flag. The server matches the next 14 days every 15
seconds, also after new guide imports. Overlapping rules do not make several
copies for the same profile, and reimporting the guide does not make
duplicates.

A schedule conflict is shown as **Failed** with the reason; when there is
capacity, the owner can choose **Retry** before the programme ends. A
cancelled airing is not added back by its rule. **Delete Rule** cancels pending
jobs but keeps running and finished recordings.

**Keep latest saved recordings** removes older saved Completed/Partial files
for the rule; empty keeps all. **Delete after my profile watches** uses the
rule owner's watch history. Both remove files automatically and are off by
default. Players that are active or paused are protected; at most 16 deletions
are tried per run.

## Incomplete recordings

**Partial** means a valid part was saved but not the whole window, or the
source or encoder reported an error. The reason and the real length are shown,
and **Play partial** opens the normal player. An empty or unreadable file
becomes **Failed** and gets no playable entry.

The server compares the probed duration with the whole scheduled time, allowing
5 % of the window for packet boundaries and start jitter (at least 100 ms, at
most 2 s). This catches sources that end early, not packet loss inside the
stream. Sources that hang are stopped at the scheduled end.

**Retry** can book a new attempt while the programme is still on. The old part
is kept and the new attempt gets a new file id; parts are not joined. The new
attempt keeps the owner, padding and a remaining series rule with its
retention; if the rule was removed it becomes a manual recording with the same
owner. When an inherited automatic deletion applies, the web asks you to
confirm it.

## Recovering saved media after a failure

A **Failed** recording can still have a file after a server stop or another
error. The owner or an administrator can choose **Recover saved media**. The
server checks the saved bytes and the free space before you confirm. Nothing is
fetched from the source, so this works after the programme ended or the channel
was removed; **Retry**, in contrast, records again and needs time left.

Recovery makes a separate snapshot of the saved media and checks it with
ffprobe, so an old capture process cannot change the published copy. Valid
media always becomes **Partial**, with the same owner, library, rule and
retention. The copy needs extra space up to the saved file's size; the original
stays until it is deleted.

Deletion is recorded in the database first. If the file is locked or cleanup is
interrupted, the server tries again at start and during maintenance. Unknown
files and misplaced or non-regular paths are never deleted automatically.

MCP uses `recover_recording(recording_id, dry_run=true)` to preview and
`confirm=true` to recover. REST uses GET/POST on
`/api/v1/livetv/recordings/{id}/recovery`.

## Previews and disk limits

Retry fetches a plan before anything is created. The same plan is available
from `POST /api/v1/livetv/recordings/preview` and MCP `schedule_recording` with
`dry_run: true`. With a programme id, the guide's title and times are used.
`retryOf` (REST) or `retry_of` (MCP) picks an earlier failed or partial attempt
and keeps its owner and rule. The preview shows the padding, retention,
conflicts, an existing booking and the disk status. It creates nothing and does
not guarantee future capacity.

DVR limits can be set in the server's TOML file:

```toml
[dvr]
min_free_mb = 512
# Optional limit per recording; leave out for no separate size limit:
# max_recording_mb = 8192
```

Values are in MiB; the environment variables are `MBL_DVR__MIN_FREE_MB` and
`MBL_DVR__MAX_RECORDING_MB`. Restart the server after a change. `min_free_mb = 0`
turns the reserve off; a size limit of 0 is invalid. MCP `get_settings` shows
the applied policy and the current free space under `dvr`.

The disk guard checks before the start and every second while recording.
Stopping at a limit can leave a playable Partial with a clear reason. A new
recording that cannot start is Failed and can be retried once space is free.
No saved files are deleted to make room, beyond the retention you chose. The
guard does not reserve space against other writers and is not a quota for the
whole archive.

## Virtual channels

A virtual channel airs titles from your libraries around the clock. Under
**Administration → Live TV & DVR → Virtual channels → Create Virtual Channel**, pick the libraries and
rules (kinds, genres, years, lowest rating, added in the last days, words in the
title, order and at most how many titles), and whether the channel plays in order
or shuffled (the shuffle is the same every time). A show airs its episodes in
order. Only titles with a file and a known length air.

**Watch Channel**, and ▶ in the guide, start the title airing now at the
channel's place and play on into the next titles, so each title runs to its end
before the next starts. **Refresh** fills a channel again with new titles that
match its rules. Deleting a channel also removes it from the guide.

Local synthetic MPEG-TS sources verify the relay, fragments, capacity and DVR.
Physical HDHomeRun/IPTV, guide clock, browser, WAN and receiver acceptance is
still open.
