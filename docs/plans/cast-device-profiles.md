# Device-aware Google Cast and adaptive Auto

Status 2026-11-26: P1–P3 are implemented and in use; P4's limited two-level
path is implemented. MBL's own receiver (`4D0903C0`) is the default since 1.3.8,
hosted on GitHub Pages and published. On 2026-11-17 a Nest Hub (Bedroom display)
reported the `nest-hub` profile through the probe and played with subtitles and
audio tracks. Since 1.4.2 a server without a GPU encoder (the Pi) caps Cast at
720p, since `chromecast-gen3` (1080p) timed out preparing. Open: the full
physical matrix (P5), physical ABR/WAN acceptance (P4), and a higher profile on
Bedroom TV from a server with a GPU encoder (test list in
[the Cast runbook](../audits/cast-runbook.md)).

## Goal and definition of done

Auto must choose the highest reasonable quality that the receiver, the source,
the network and the server can all handle. A Nest Hub must never get original
video above its verified limit just because it supports H.264. A Google TV must
not be lowered to Hub quality. A manual bitrate choice must not bypass the
device's hard limits.

Done means physical verification on Bedroom display and Bedroom TV, separate
verification on Kitchen display after checking its model, automated
regressions, understandable messages in the UI, and logs that explain every
quality decision. One successful LOAD or one clip is not enough.

## Starting point and technical limits (2026-11-12)

- `DeviceProfile::builtin("chromecast")` reused `generic-hls.toml`: H.264 level
  4.1, 1920×1080, stereo and HLS fMP4. Every model was treated the same.
- Auto sent no explicit quality limit and could pick copied 1920×960 video from
  the test file; 2 Mbps gave re-encoded 1280×640 and worked on Bedroom display.
- Browser codec probes must not be used as the Cast receiver's capabilities.
- The sender SDK's Receiver gives a name, label, receiverType and coarse
  audio/video capabilities, not a complete decoder profile. The label is bound
  to the browser profile and origin; it is not a global device id.
- `canDisplayType(mime, codecs, width, height, framerate)` exists on the
  receiver side. Calling it in our browser is not a receiver probe, and the
  Default Media Receiver gives us no channel for such answers.

Decision (after the user's wish): automatic capability negotiation is the main
path and a requirement for the first delivery; build an own CAF receiver early.
The user should not need to know or choose the receiver's model. Unknown or
missing support gets a cautious fallback automatically, with a clear message.
An advanced compatibility choice may only lower verified limits, never let the
user pick a stronger model and bypass them.

## Decision model

Four kinds of information are kept apart:

1. **Hardware support:** allowed codec/profile/level combinations, dimensions,
   fps, bit depth, HDR, audio formats/channels, transport/container.
2. **User choice:** the wanted quality limit and possibly a stricter profile.
3. **Network:** LAN/WAN policy, the server's bandwidth budget and measured
   receiver throughput when available. The sender's network is not the
   receiver's.
4. **Server:** available encoder, concurrency, real encoding speed and cache
   space. Server capacity must never widen the device's format support.

A candidate is chosen from the intersection of allowed combinations, not from
independent maximums: 1080p30 and 720p60 are two different allowed
combinations. The original is kept only when picture, audio, container and all
other conditions are met. No upscaling; the aspect ratio is kept, rotation/SAR
are respected and dimensions are even. Both width and height are limited,
including portrait and unusual formats, and fps is lowered when needed.

## Data contract

A versioned capability report and a server-owned profile id. Profile catalogue:
`cast-safe-720`, `nest-hub`, `nest-hub-max`, `chromecast-legacy`,
`chromecast-gen3`, `chromecast-ultra`, `google-tv-hd`, `google-tv-4k`,
`google-tv-streamer`. Exact combinations are checked against each model's
documentation; HD and 4K are not mixed. Codecs are not enabled just because a
model mentions them.

A report holds the schema version, profile id, source (`manual`,
`receiver-probe`, `fallback`), capability revision and time, the allowed
video/audio combinations and transports, a local receiver key (not a claimed
global hardware id) and whether support is verified, stated or unknown.

The server validates types, sizes and ranges. The report never controls FFmpeg
arguments directly or bypasses ACLs, WAN policy, quotas or session ownership.

## Phase P0 — baseline and measurable regressions

- [ ] Save the installed binary hash, commit, FFmpeg version and hardware model.
- [ ] Capture Auto and 2 Mbps separately from zero on the same file and receiver.
- [ ] Save master/media playlists, init, the first two fragments and a resume
  fragment, without putting tokens or media in Git.
- [ ] Check the real resolution, fps, codec profile, EXTINF and timestamps.
- [ ] Integration tests for the Cast errors already fixed: scaled master height,
  and no synthetic 3+3 segments when FFmpeg writes 6-second segments.

## Phase P1 — server profiles and safe format choice (done)

- [x] A profile catalogue with documented combinations and a profile revision.
- [x] The playback contract takes a validated Cast profile; `chromecast` keeps
  working for existing clients.
- [x] `decide.rs` handles dimension/fps limits and the right scale factor.
- [ ] The profile is respected in Direct Play, remux, transcode, resume,
  text/audio changes, next episode, quality and optimised versions (implemented;
  not every path verified end to end).
- [ ] An unknown video receiver starts conservatively: H.264 SDR 8-bit, at most
  720p30 and AAC stereo. Audio-only receivers are not offered video.
- [x] The master playlist describes the real output: resolution, CODECS and a
  reasonable bandwidth including audio, read from the encoder/probe.

Implementation notes (2026-11-12/13):

- Catalogue revision 1 in `mbl-playback/src/cast_profiles.rs`, chosen with the
  existing `profile` string field, for example `nest-hub`. No new endpoint.
- Hardware is limited to H.264 SDR/stereo in revision 1; Google TV HD uses the
  safe 720p30 until its profile is verified. HEVC/AV1/HDR are not enabled on
  assumption.
- A high bitrate, a full profile or an overlay cannot widen a named profile.
  Missing dimensions fail a Cast HLS start; unknown fps or codec metadata does
  not allow copying the video with the new profiles.
- FFmpeg gets an fps limit when needed, also for interlaced/unknown fps. The
  init segment is read after preparation; the master gets the real AVC CODECS
  and dimensions. Output above the dimension limit is refused and the session
  slot cleaned up.
- Geometry normalisation (2026-11-13): the probe records whether pixels are
  square and the video unrotated. Unknown older probes or odd geometry prevent
  copying for new Cast profiles. FFmpeg normalises SAR to 1:1 after autorotation
  and limits both axes. Real FFmpeg tests verify anamorphic 2:1, 90° rotation and
  60→30 fps (the test file's rotation is written with `-display_rotation`; the
  older `rotate` tag created no display matrix with FFmpeg 7.1.5).

## Phase P2 — automatically chosen capability profile in the UI (done, physical QA partly)

- [x] Connect to MBL's receiver and wait for its capability report before
  negotiating with the server. The SDK label is only used locally.
- [x] Choose the effective profile automatically from verified format
  combinations. The exact model name is not needed: correct decoding is the goal.
- [x] No model picker in the normal flow. The player shows, for example, "up to
  720p · receiver support verified", and the real format in the statistics.
- [x] A missing or insufficient report gives the safe fallback with the text
  that the receiver's support could not be verified. A model is never claimed
  as identified when the fallback is used.
- [x] No persistent cache; every Cast session asks again. Late answers from
  another device cannot change the current profile.
- [x] The profile follows every renegotiation and changes atomically when the
  receiver changes.
- [ ] Show whether the effective quality is limited by the device, bitrate,
  server or network.
- [ ] Mobile QA of loading, timeout, fallback, retries and long device names.

Sender contract (revision 1):

- Namespace `urn:x-cast:com.mbl.capabilities`.
- Request: `{schemaVersion: 1, type: "probe", nonce: <UUID>}`.
- Answer: `{schemaVersion: 1, revision: 1, nonce, video, hlsFmp4, mp4,
  aacStereo, mp3Stereo, modes}`; booleans report real support.
- `modes`: at most 16 entries `{width, height, fps, avcLevel, sdr8Bit}`. Each
  positive entry means H.264 Baseline/Main/High up to that level, SDR 8-bit, in
  both MP4 and HLS/fMP4, verified for that combination.
- At most 8,192 characters, exact schema/revision and the current nonce. Unknown
  fields are refused. Another session's answer never changes the profile.
- A 3-second timeout or a missing channel gives `cast-safe-720` (at most
  720p30). A valid current `video: false` stops the video attempt. Old answers,
  positive or negative, are ignored.

## Phase P3 — own receiver for real automatic discovery (done)

- [x] A CAF receiver; app id registered, receiver hosted on GitHub Pages and
  published (see [the receiver notes](../cast-receiver.md)).
- [x] The receiver reports limited `canDisplayType` probes and available
  capabilities over a versioned `urn:x-cast:` namespace.
- [x] Chosen format combinations are tested with explicit CAF probes; a
  positive MIME test is not taken as proof of performance or the HDR/audio chain.
- [x] The report is bound to the current Cast session and a request nonce.
- [x] A short handshake timeout (3 s); missing or negative answers use the safe
  fallback with a visible reason.
- [x] The profile is set before `POST /playback`. No admin token goes to the
  receiver or the log.
- [x] The Default Media Receiver remains an explicit compatibility mode.
- [x] Limited receiver telemetry: demux/decode errors, buffering, format and
  the real representation, without raw URLs, cookies or large SDK objects.

## Phase P4 — adaptive quality within the device's limits (implemented, not accepted)

- [x] At most two levels at first, for example up to 720p and 480p for a Hub.
- [x] Each level is filtered by the device's codec/fps/HDR limits, with
  compatible init, synchronised keyframes, audio and segment boundaries.
- [x] Direct Play/remux with one level is labelled as original/one level, not
  adaptive.
- [x] The receiver's player does the ABR when two levels exist; no competing
  sender loop.
- [x] The Pi does not start two software encodes just because the client
  supports ABR; one safe level with a clear message.
- [x] With one level, a lasting problem can offer lower quality; position, text,
  pause and audio are kept, with no ping-pong between qualities.
- [ ] Verify the WAN budget and real receiver traffic, not browser bandwidth.

Implemented 2026-11-14: named Cast profiles can use the two-level path for
H.264 SDR, at most 720p and 30 fps, without burned-in text. Each FFmpeg branch
normalises SAR/rotation separately; master metadata is read from each real init.
It needs a self-test less than 24 hours old for the same FFmpeg and driver,
encoding at least three times the source's fps, and two free encode slots.
Each rendition takes a slot in the shared VOD/live budget. A failed admission or
preparation tries one level; GPU ABR never silently falls back to two software
encodes. The statistics panel shows the real number of levels.

## Phase P5 — regressions, physical acceptance and release

Automated tests:

- [ ] Decision tables for codec/level, 720/1080/4K, 24/30/60 fps, HDR, Dolby
  audio, portrait/SAR video, unknown devices and every manual quality limit.
- [ ] Real FFmpeg fragments: format, decoding, timeline, two levels, resume and
  stable init; API ownership and validation.
- [ ] Browser: change of device/account, timeout, wrong or late reports,
  fallback, interruptions and kept playback choices.
- [ ] One transcode slot: successful and failed replacement with recovery at the
  right position; no leaked session or double local audio.

Physical matrix per model (log the binary hash and the outcome):

| Scenario | Passes when |
|---|---|
| Auto from zero and from a saved position | Right profile, PLAYING with an advancing position, visible picture and sound |
| 2/4/8/20 Mbps | No format above the device's limit; clear effective quality |
| Subtitles off/on/changed, audio tracks | Right text and audio, A/V sync kept |
| Pause 1 and 10 minutes, resume | The session is renewed and resumes without losing the position |
| Seek forward/back and near the end | Right segment, stable init, no false completion |
| At least 30 minutes of continuous playback | No cache eviction, drift or unannounced stop (the 1.4.2 quota fix) |
| Limited network and short interruptions | Reasonable adaptation/recovery without a retry loop |
| Switching Hub ↔ Google TV, restarting browser/server | No leftover profile/session; understandable errors |

- [ ] Translate new UI strings; check mobile and accessibility.
- [ ] Update the runbook, changelog and IMPLEMENTATION with what was actually
  tested.
- [ ] A rollback for the receiver app/profile revision that does not bring back
  wrong segment times or master dimensions.

## Diagnostics and order

Log `receiver.profile`, the profile source/revision, allowed formats,
`playback.decision` with its reason, the real output, the number of levels and
any fallback reason. Correlate session/attempt without public capability tokens.

Order used: P0 → P3 prototype → P1 → finished P3 → P2 → first physical
acceptance → P4 → full P5. If Auto still fails with correct ≤720p output, go back
to the EVENT/remux analysis rather than lowering the resolution further.

## Primary sources and code anchors

Checked 2026-11-12:

- [Receiver in the Sender SDK](https://developers.google.com/cast/docs/reference/web_sender/chrome.cast.Receiver): the label is bound to origin/browser; capabilities are coarse.
- [Receiver context](https://developers.google.com/cast/docs/reference/web_receiver/cast.framework.CastReceiverContext): `canDisplayType` and device capabilities run on the receiver.
- [Google's supported media](https://developers.google.com/cast/docs/media): model limits.
- [CastSession message listeners and sendMessage](https://developers.google.com/cast/docs/reference/web_sender/cast.framework.CastSession).

Code: `web/src/utils/cast.ts`, `castProfile.ts`, `castReceiver.ts`,
`Player.tsx`, `castDiagnostics.ts`, `crates/mbl-playback/src/profile.rs`,
`cast_profiles.rs`, `decide.rs`, `crates/mbl-service/src/streaming/playback.rs`
(`cast_encode_bounds`), `crates/mbl-transcode/src/args.rs`, `session.rs`,
`crates/mbl-stream/src/hls/`.
