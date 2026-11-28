# Cast: operation, device support and regression troubleshooting

Updated 2026-11-26 for 1.4.3. This is the reference for troubleshooting.
[The user guide](../book/src/chromecast.md) describes the controls and
[the historical review](2026-10-30-cast-diagnostics.md) the earlier errors.
Release notes are not proof of physical acceptance.

## Current state

- Since 1.3.8 every installation casts to MBL's own receiver (`4D0903C0`,
  GitHub Pages). The sender asks the receiver what it can decode and picks a
  named server profile (`nest-hub`, `chromecast-gen3`, …); without an answer it
  uses `cast-safe-720`. See [the receiver notes](../cast-receiver.md).
- Since 1.4.2, a server without a GPU encoder (the Pi) encodes Cast at most in
  720p (`cast_encode_bounds`): `chromecast-gen3` (1080p) timed out preparing.
- Since 1.4.2, segments of a Cast stream that are more than a minute behind are
  removed, and the quota never stops a session used in the last minute
  (`quota_active_grace`): a 25-minute session with copied video used to fill the
  1.5 GB quota in `/run/mbl/transcode` and stop.
- Two quality levels (P4) need a self-test less than 24 hours old for the same
  encoder, FFmpeg and driver, at least three times the source's frame rate, two
  free encode slots, and H.264 SDR up to 720p30 without burned-in text. The Pi
  keeps one level. `renditionCount` in the statistics shows how many levels were
  offered, **not** which one the receiver plays; check the variant numbers of the
  HLS requests and an advancing position. A two-level master alone does not
  prove ABR.

## Verified state

| Receiver | Identification | Result |
|---|---|---|
| Bedroom TV | Chromecast with Google TV (per the user) | Remux/Auto worked earlier; 2 Mbps worked on 12 November. A higher profile from a GPU server is not yet tested (list below). |
| Bedroom display | Nest Hub (per the user) | 13 November: Auto from zero with picture and sound (default receiver, safe 720p30, one level). 14 November: visible subtitles and perceived A/V sync, resume after a 90-second pause. 17 November with 1.3.8 and MBL's receiver: `nest-hub` profile through the probe, default subtitle and audio track, subtitle style changes while casting; about 14 s from press to picture. |
| Kitchen display | Exact model not known | 12 November, before the timeline fix: the same IDLE error at 2 Mbps. Must be tested again; Bedroom results prove nothing for Kitchen. |
| Other models | Unknown | Check model, firmware, codec limits and physical playback separately. |

## Device requirements and Auto

Google lists H.264 High ≤4.1 at 720p/60 for the Nest Hub and 720p/30 for the Hub
Max; Chromecast with Google TV has higher limits. See
[Google's supported media](https://developers.google.com/cast/docs/media)
(checked 2026-11-12). These are model requirements, not proof that our stream is
accepted.

**Auto means no explicit maxBitrate from the quality control. It does not always
mean adaptive streaming.** The server's profile and network, and the source,
decide the path:

| Decision | Delivery | Important difference |
|---|---|---|
| Direct Play | A signed direct link to a compatible original file | No video encode; the real model must support the file. |
| Copied video / remux, perhaps new audio | HLS fMP4 with FFmpeg's real EVENT list for Cast `waitForReady` | The original's resolution and keyframes are kept. |
| Video encode | H.264/AAC HLS fMP4, normally six-second segments | Can scale down and fix codec/bitrate. |
| Adaptive video encode | Two synchronised HLS levels when the conditions are met | GPU servers only for Cast. |

The test source is H.264 1920×960 with E-AC-3 5.1 in MKV. Auto can copy that
video while the audio becomes stereo; at 2 Mbps the source's higher bitrate
forces an encode (fragments show H.264 High 3.1, 1280×640, yuv420p, AAC-LC
stereo 48 kHz). With a named profile, a Hub never gets video above 720p.

## The flow from Play to the receiver

1. Local browser playback negotiates with the browser's profile.
2. The Cast button opens the Google Sender SDK's picker. The application is
   MBL's receiver unless the Default Media Receiver (`CC1AD845`) was chosen in
   the settings. Native Remote Playback is a separate fallback that keeps the
   browser's media element.
3. `receiver.selected` logs the name; `receiver.profile` logs the chosen profile
   and whether it came from the probe. `POST /api/v1/playback` uses that
   profile, whole milliseconds, audio/text choices, audio offset, quality limit
   and `waitForReady`. The server prepares the HLS data.
4. On an explicit "maximum number of video transcodes" error, the earlier
   session is released and the negotiation is tried exactly once more, also for
   changes while casting. Other server errors do not trigger this.
5. The media URL must be reachable by the receiver itself. Relative links
   against a private HTTPS origin are rewritten to HTTP (8443 becomes 8420,
   18443 becomes 18421); absolute URLs pass through. Always check the real
   `load.send.url`, `public_url`, port and CORS. A local TLS certificate the
   browser accepted does not help Cast.
6. LOAD uses BUFFERED, duration, start position and autoplay. Muxed fMP4 must
   not get arbitrary `hlsSegmentFormat`/`hlsVideoSegmentFormat` hints: earlier
   experiments gave the legacy MPL error `Unable to derive timescale`.
7. The LOAD call's answer has a 30 s limit; then the client waits for the right
   contentId and `isMediaLoaded=true`, at most 60 s. `load.accepted` only means
   acknowledged: require `load.ready`, PLAYING and an advancing position after
   the current LOAD.
8. The local source is emptied at handover to avoid double sound. If it has to
   close earlier for capacity, the position is saved first. A failed
   replacement after freeing capacity restores the local source.
9. Progress, pause and stop use the receiver's position; a paused session is
   renewed too. The browser must stay active for control and renewal; long
   sleep, the cache quota and network interruptions are separate error sources.

## Subtitles, audio and quality

External text tracks use WebVTT and can be updated with `editTracksInfo`; a new
server session is loaded when needed. At most eight text tracks are sent and the
chosen one must be among them. Image subtitles need burning in and a video
encode; a burned-in track is never sent as an external track id. The subtitle
style is sent as the receiver's `textTrackStyle`.

Audio track, audio sync, quality and some text changes can need a new session.
New HLS is loaded at the server's prepared position; a later receiver position
is not used for fragments not yet prepared. The pause state follows the change.
A Pi with one transcode slot cannot run two encodes at once: the capacity
handover gives a loading break, not a seamless switch.

## What we learned and must not bring back

- 2026-11-12: the master announced 1280×960 although the real output was
  1280×640. A single encode must scale the announced height too.
- Same capture: the first EXTINF was 3 s but the video in the first fragment was
  6.006 s. Cast must not get synthetic 3+3 start segments. The fix was followed
  by Bedroom display working at 2 Mbps; two metadata changes shipped together,
  so isolated causality is not proven.
- Copied video can have, for example, 7.341 s and 7.465 s segments although 6 s
  was asked for. Use FFmpeg's real times, not estimated VOD times, for remuxes.
- A longer LOAD confirmation (15→60 s) and reading whole files as in 1.2.0 did
  not fix the display error. Streaming segment delivery is restored.
  Content-Length is still sent; HTTP 200 does not mean the receiver decoded it.
- E-AC-3/six-channel/Matroska in the preview describe the source. Inspect the
  output before reading such a message as a wrong codec on the receiver.
- v1.2.0's release notes about progressive MP4/faststart do not match the tag's
  remux path, which uses HLS. Trust code and captured traffic.
- Do not overwrite a saved local position after the media element was emptied
  to 0.
- A working Google TV test does not verify a Nest Hub, or the other way round.
- A 1080p encode on the Pi does not keep up with Cast; the server caps it.

## Reproducible troubleshooting

1. Note the installed binary/commit, server platform, FFmpeg version, receiver
   model/firmware, file and item id. The version number alone is not enough for
   test builds; save the binary's SHA-256 when installing.
2. Start with 2 Mbps, from zero, subtitles off. Export logs at once. Then try
   the same file and device with a saved position, subtitles, pause and finally
   Auto, changing one thing at a time. For each test: picture, sound, sync, time.
3. Copy **Statistics → Cast diagnostics** and **Administration → Diagnostic
   logs**, and correlate UTC, attempt and `receiver.selected`. The export is
   limited; early attempts may already have left the server log.
4. Match the server's full log on session, receiver IP and user agent.
   Fuchsia/CrKey and the browser are different clients. Follow master → media
   playlist → init → segment 0 → target segment → following segments.
5. If only init/segment 0 are fetched: save the exact playlist, init and
   fragments while the session lives. Compare EXTINF, TARGETDURATION,
   RESOLUTION, CODECS, keyframes and timestamps with ffprobe. Sessions can be
   removed after stop.
6. Analyse locally, without publishing signed URLs:

   ```bash
   cat init.mp4 0.m4s > first.mp4
   ffprobe -v error -show_streams -show_format -of json first.mp4
   ffmpeg -v error -threads 1 -i first.mp4 -f null -
   ```

   This shows that FFmpeg can decode it, not that Google's hardware accepts it.
   Also check init + the target fragment when resuming.
7. Require physical acceptance after a code change; an SDK mock cannot test the
   receiver's demuxer. Record negative results too.

| Symptom | Check first |
|---|---|
| 503 before LOAD | Transcode slots, and whether the retry after stop succeeds. |
| "timed out preparing playback media" | Encode too slow for the profile (the Pi at 1080p), the server log's FFmpeg speed. |
| LOAD accepted, IDLE/loaded=false | The receiver's media requests and the real stream; acknowledgement is not enough. |
| 404 after a pause | Session lifetime, cache quota, heartbeat and the right session id. |
| Stops after ~25 minutes | "evicting HLS session" in the log; fixed in 1.4.2. |
| Sound on the computer | The local source paused/emptied; native Remote Playback vs Google Cast. |
| Picture/sound out of sync | Timestamps, real segment times, audio offset, restarts and text changes. |
| 2 Mbps works, Auto fails | Remux vs encode, source resolution, codec profile and the EVENT list. |

Plan: [Device-aware Cast and adaptive Auto](../plans/cast-device-profiles.md).

## Test list: two quality levels (ABR) on a server with a GPU

The Pi always encodes one level, so two Cast levels are tried on a server with a
GPU encoder, for example the Windows server with an RTX 4060 (NVENC). The
conditions in the code (`HwService::supports_cast_ladder` and
`start_hls_session`):

- The receiver is MBL's own (`4D0903C0`) and reports a named profile (the
  statistics show "receiver capability verified", not "Limited compatibility").
- The video is encoded to H.264: no HDR, at most 30 fps, no burned-in subtitle,
  no deinterlacing, and the source is at least 960 px wide.
- The Hardware page has a current self-test for the same encoder, FFmpeg and
  driver, and the server has two free encode slots (no other encodes running).

Steps (log with Diagnostic logs → Copy, and the Cast diagnostics in the player's
statistics):

1. Hardware → Run self-test. Check that NVENC passes and nothing else encodes.
2. Cast a 1080p H.264 film at 24 or 25 fps that needs an encode (for example
   E-AC-3 audio and a bitrate over the limit), from the start. Expected in the
   log: `variant_count=2` for the master and, after a while, segments from both
   level 0 and 1.
3. The same from a saved position. Both levels should be prepared and playback
   start within about 10 s.
4. WAN: cast through the public name with mobile data or another network, or
   limit the bandwidth on the router. The receiver should switch to the lower
   level (`variant_index=1` in the log) without a break, and back when there is
   enough bandwidth.
5. Pause for 2 minutes and continue; seek 10 minutes forward. No 404 on segments.
6. Let it play for 30 minutes. No "evicting HLS session" in the log; memory and
   disk in the transcode folder do not grow without limit.
7. Start a second encode at the same time (another browser). The new Cast
   session should get one level (not two), and neither should be interrupted.

Write the result (device, levels, time to picture, level changes, errors) under
*Verified state* above.

## Source map

- `web/src/utils/cast.ts`: SDK, LOAD, receiver state, URL and text tracks.
- `web/src/utils/castProfile.ts`, `castReceiver.ts`: capability question and answer.
- `web/src/components/Player.tsx`: negotiation, capacity handover, position,
  quality and recovery. Tests in `Player.cast.test.tsx`.
- `web/src/utils/castDiagnostics.ts`: masking and bounded in-memory logs.
- `crates/mbl-playback/src/profile.rs`, `cast_profiles.rs`, `decide.rs`:
  profiles, format decisions and width choice.
- `crates/mbl-service/src/playback.rs`: HLS session, height, timeline, ABR and
  `cast_encode_bounds`.
- `crates/mbl-transcode/src/args.rs`, `session.rs`: FFmpeg, fragment readiness
  and the quota.
- `crates/mbl-stream/src/hls/`: playlist rendering and HTTP bodies.
- `crates/mbl-api/src/routes/stream.rs`: media routes and request logs.

## Log of physical checkpoints

### 2026-11-12 — attempt 3, Bedroom display, 2 Mbps
Log `4b83e14d-…`, attempt 3, 17:23:13 UTC: media id 3 (How to Build the Box),
start 268,593 ms, maxBitrate 2,000,000, audio track 1, subtitle track 38. The
first negotiation got 503; the slot was released and the second got 200. LOAD
17:23:18.420, `load.ready` 17:23:22.931, the new stream PLAYING 17:23:32.077 and
the position advanced 268–305 s. `tracks=8`, `burnedSubtitleStreamIndex=null`:
text tracks were sent, not burned in. The log does not prove visible text or
long A/V sync. Server export `8c6d64be-…`.

### 2026-11-13 — Bedroom display, 2 Mbps
Attempt 3, 19:05 UTC, item 3, resume 10.073 s: the new `cast-safe-720` was
accepted. 503 was followed by a released local session and a successful retry.
LOAD to PLAYING took about 12.3 s; the SDK position went 10→24 s. Master, init
and segments 0–7 delivered with 200, `variant_count=1`.

### 2026-11-13 — Auto from zero on Bedroom display
Attempt 4, 19:08 UTC: item 3, startMs=0, no manual maxBitrate, `cast-safe-720`.
The server chose an encode and answered 200 after about 3 s. LOAD → PLAYING in
about 4 s; pause gave PAUSED and progress 204. The user confirmed picture and
sound. Installed checkpoint `e070192`, binary SHA-256
`6f4612e97845265d5c782c0c949f92e1f8d79a936a464ab01f0ba1cba8ac1674`, FFmpeg
7.1.5-0+deb13u1+rpt2. Default receiver, safe 720p30, one level.

### 2026-11-14 — Bedroom display resumes after a 90-second pause
The default receiver stayed connected during the pause and went back to PLAYING
from 858 s. Attempt 6 changed to text track 38 at 883 s; after a 503 and a new
negotiation the replacement reached PAUSED, resumed after about 31 s and reached
894 s. The user confirmed synced picture and sound and visible subtitles.

### 2026-11-17 — 1.3.8 with MBL's receiver on Bedroom display
The receiver reported `nest-hub` (720p) through the probe; default subtitle and
audio track went along with **Cast to TV**; subtitles were visible and style
changes applied while casting. About 14 s from press to picture (4.8 s server
preparation, the segment 0 detour and 5 s encoding of the first target segment).

### 2026-11-23 — 1.4.2 on the Pi
From the user's log: `chromecast-gen3` (1080p) gave "timed out preparing
playback media"; a 25-minute session with copied video filled the 1.5 GB quota
and was evicted. Both fixed in 1.4.2 (720p cap without a GPU encoder, removing
played segments, never evicting an active session).
