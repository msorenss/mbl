# 0008. TV mode in the web app

- Status: Accepted
- Date: 2026-12-06
- Supersedes: [0005](0005-tv-ui-stack.md)

## Context
ADR 0005 chose a native Slint UI with embedded libmpv for `mbl-tv`. That interface was never
finished: `mbl-tv` only printed its configuration, Slint is not in the dependency tree and the
Pi has no libmpv. Meanwhile the web client grew everything a TV needs (home hubs, next episode,
resume, the player with HLS, subtitles, audio choice, Cast) and runs on the devices people
actually put next to a TV: Chromium on the Pi, TV browsers, the Windows app (WebView2).

## Decision
The 10-foot interface is a TV mode of the web app at `/tv` (`web/src/tv`): large type sized
from the screen width, a focus ring that cannot be missed, and spatial navigation where the
remote's arrows move focus to the nearest element in that direction. It reuses the web app's
API calls and its player. `mbl-tv` becomes a launcher: it finds the server and opens `/tv` in
a Chromium-family browser in kiosk mode; on a Pi without a desktop it runs inside the `cage`
kiosk compositor.

## Consequences
- One interface to maintain; new features reach the TV through the web client.
- Playback is the browser's: HDR passthrough, refresh-rate matching and audio bitstreaming
  (which libmpv would have given) are not available; the server converts what the browser
  cannot play. The libmpv/CEC/refresh-rate code in `crates/mbl-tv` stays as building blocks.
- HDMI-CEC remotes work where the TV or the Pi's kernel turns CEC buttons into key presses
  (arrow keys, Enter, Back); `mbl-tv` does not talk to libcec itself.
