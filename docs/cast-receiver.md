# MBL Custom Web Receiver

Status 2026-11-26: the receiver is in use. Since 1.3.8 the default Cast
application id is MBL's own receiver `4D0903C0`, hosted on GitHub Pages and
published in the Cast Developer Console (see *Shared hosting* below). Since
1.4.1 it also shows the AI companion's comments, and since 1.4.2 it fetches
them itself. It has been tested on a Nest Hub (Bedroom display); the
acceptance list at the end is not complete for every device.

## Contents and flow

- `web/cast-receiver/index.html` loads CAF v3 and a separate Vite entry.
- `web/src/castReceiver.ts` starts CAF's ordinary `cast-media-player`. CAF
  handles LOAD, pause, seeking, HLS/fMP4 and external text tracks. MBL sends no
  experimental fMP4 hints of its own and does not swap the player engine.
- `web/src/utils/castReceiver.ts` answers the sender's nonce-bound capability
  question. Seven fixed resolution/fps/level combinations are probed with
  Baseline, Main and High. No model is guessed from the device's name. The
  probes use `canDisplayType("video/mp4", codec, width, height, framerate)`; a
  plain MIME answer is not enough to unlock higher levels.
- `getDeviceCapabilities().display_supported === false` identifies audio-only
  devices. Unknown display capability gives no positive video modes and so the
  fallback profile.
- AAC/MP3 are probed separately. The HLS/fMP4 transport comes from CAF, not from
  a claimed hardware profile. A positive answer does not prove sustained
  decoding performance or flawless network delivery.
- The report goes only to the sender that asked. At most four questions per
  second; no queues or background probes. The sender requires the current
  session, nonce and revision.
- Telemetry uses `urn:x-cast:com.mbl.telemetry`: ERROR, BUFFERING,
  BITRATE_CHANGED, PLAYING, PAUSE and PLAYER_LOAD_COMPLETE. Only numeric error
  codes and bitrate, the buffering flag and the actual video size when known.
  No URLs, request headers, tokens or raw SDK objects are sent. The sender shows
  this as `receiver.caf.*` in the Cast diagnostics.
- Companion comments use `urn:x-cast:com.mbl.companion`: the receiver draws at
  most three bubbles for 15 seconds. When the sender gives it a receiver token
  (`POST /api/v1/companion/sessions/{id}/receiver-token`, scope
  `companion:<session>`, 8 hours), the receiver polls
  `GET /api/v1/companion/receiver/{id}/reactions` itself and fetches spoken
  comments from `…/speech/{reaction}`. That only works when MBL is reached over
  HTTPS; over plain HTTP the phone relays the comments.

- The karaoke view uses `urn:x-cast:com.mbl.karaoke` (since 3.5.0). The sender hands over the
  whole song, since the HTTPS page cannot fetch from a server with an HTTP address:

  ```json
  { "type": "song", "schemaVersion": 1, "id": "<one per sending>",
    "media": "<path of the media's address>", "part": 0, "parts": 3, "data": "<text>" }
  ```

  The `data` of all parts, put together in order, is JSON:
  `{"lines":[{"startMs","text","words":[{"startMs","text"}]}],"voices":[{"name","lines":[{"startMs","endMs","notes":[{"startMs","durationMs","pitch","kind"}]}]}]}`,
  with the lines as in `…/lyrics` and the voices as in `…/karaoke`. A part holds at most 12,000
  characters and a song at most 60 parts. `media` is the path alone, without host, query or token;
  the song is drawn only over that media, by the receiver's own clock. Send the song again after
  each LOAD, and `{"type":"clear"}` when the singer leaves the karaoke view.
- Send the text track as before and leave it selected. A receiver that draws the view hides the
  track itself and selects it again afterwards, so an older receiver, or one that cannot draw,
  keeps showing the text. No answer is sent.

The receiver does not import MBL's API client, sign-in or admin UI. Only media
URLs that are already signed are handed over in the ordinary Cast LOAD, and the
receiver token is limited to one companion session. The stream routes' existing
capability/ACL checks and CORS also apply to the receiver's origin.

## Building and packaging

From the repository root:

```sh
XDG_RUNTIME_DIR=/tmp pnpm -C web build
node web/scripts/package-cast-receiver.mjs /tmp/mbl-cast-receiver
```

The package contains `/cast-receiver/index.html` and only its dependencies under
`/assets/`. Serve the package root; do not move just the HTML file. The same
page is part of the server's embedded web build. The HTML must be served with
`Cache-Control: no-cache`; hashed assets can be immutable. The receiver page is
left out of the PWA's app-shell cache. Vite target `chrome80` avoids syntax that
older Cast runtimes cannot parse.

## Shared hosting (default since 1.3.8)

The default Cast application id (`4D0903C0`, `MBL_RECEIVER_APP_ID` in
`web/src/utils/castReceiverConfig.ts`) is one receiver shared by every MBL
installation. The receiver is a static page without MBL sign-in; each sender
supplies its own media URLs. A browser that saved the old test id `422EE6A6` is
moved to the new one.

- `.github/workflows/pages.yml` builds the web app, packages the
  receiver with `node web/scripts/package-cast-receiver.mjs _site --relative`
  and deploys it to GitHub Pages when receiver files change on `main`, on
  manual dispatch, and after every successful run of the Release workflow (the
  same site holds the APT repository, see `packaging/apt/README.md`, the
  plugin repository and the handbook). GitHub
  Pages must use **GitHub Actions** as its source. Release tags themselves are
  not a trigger: the github-pages environment only accepts the default branch.
- The receiver URL registered in the Cast Developer Console is
  `https://msorenss.github.io/mbl/cast-receiver/index.html`, and the application
  is published so unregistered devices can start it.
- Every MBL version in use loads the same receiver page. Keep the capability,
  telemetry, companion and karaoke messages backwards compatible, or bump their schema
  version.

## Your own receiver

1. Sign in to the [Google Cast SDK Developer Console](https://cast.google.com/publish/)
   (the account owner pays any registration fee).
2. Register a **Custom Receiver** with the exact receiver URL. Google allows
   HTTP for registered development devices, for example
   `http://<server>:8420/cast-receiver/index.html`.
3. Register your test devices as described by Google (Android TV uses the Cast
   software's serial number). Do not keep serial numbers or account details in
   Git. Restart the devices as the console tells you.
4. Public use needs stable HTTPS hosting with a trusted certificate. A
   self-signed certificate is not trusted by the TV because you accepted it in
   your browser.
5. Enter the app id under **Administration → Network & remote access → TVs & Cast → Google Cast
   receiver**. It is a setting in this browser. Disconnect Cast
   before changing it; the button reloads the page. To ship it to everyone,
   build with `VITE_MBL_CAST_APP_ID=<app id>`.
6. The Default Media Receiver (`CC1AD845`) can be chosen as a compatibility
   mode. It sends no MBL report and gets the 720p30 fallback. MBL does not
   switch back silently if the chosen app cannot start.

## Physical acceptance

Play the same file on each device and save separate logs with the device name
and build. First check that `receiver.application` shows the custom app id, then
`receiver.profile` with `source: receiver-probe` before `server.negotiate`.

- Bedroom display (Nest Hub): Auto must stay within the reported 720p
  combination. Verified 2026-11-17 with 1.3.8: `nest-hub` profile, default
  subtitle and audio track, subtitle style changes while casting.
- Bedroom TV (Chromecast with Google TV): a higher compatible combination must
  be picked without a model choice. On a Raspberry Pi the server still caps
  Cast at 720p.
- Try Auto and 2 Mbps from zero and from a saved position. Check motion,
  audio/video sync, subtitles, pausing from the receiver and the next episode.
- Change receiver while preparing and after connecting; the previous profile
  and answers must not be reused. Try a refused or missing capability channel.
- Log demux/decode error codes, the actual bitrate and buffering. Positive
  probing is not acceptance of the media itself.

## Primary sources

- [Google: Custom Receiver](https://developers.google.com/cast/docs/web_receiver/basic)
- [Google: CastReceiverContext and canDisplayType](https://developers.google.com/cast/docs/reference/web_receiver/cast.framework.CastReceiverContext)
- [Google: registration and development devices](https://developers.google.com/cast/docs/registration)
- [Google: receiver events](https://developers.google.com/cast/docs/reference/web_receiver/cast.framework.events)
