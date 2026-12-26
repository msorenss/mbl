# YouTube with one click, without Docker

**Status:** built 2026-12-23 on branch `feat/youtube-one-click`; left: Windows, see *Tried*.

Today YouTube needs two containers, a token made by hand and a plugin registered by hand.
The goal: **Administration → Plugins → Enable YouTube**, on the Pi and on Windows. Off until
an administrator turns it on. The container stays supported.

## What was checked (2026-12-23)

| Question | Answer |
|---|---|
| yt-dlp for Linux ARM64 and Windows | The `yt-dlp` file (2.9 MB, pure Python, 3.11 or later) runs on both and carries what it needs for YouTube (its JavaScript solver, `yt-dlp-ejs`). The stand-alone builds (39 MB) unpack themselves at every start, which is slow on an SD card. |
| Python | Windows has none. `python-build-standalone` has the same Python for Linux ARM64/x64 and Windows x64 (21–30 MB), so both get the same one. |
| JavaScript | Deno 2.9 for all three (39–42 MB). yt-dlp runs YouTube's script in it without access to files or the network. |
| PO tokens (bgutil) without Node | It has a mode for Deno, but it needs a tree of npm packages and `canvas`, a native module, with access to files, environment, network and native code. In its container that is shut in; beside MBL it would have MBL's rights. |
| Are PO tokens needed? | Not on this day and this network: without the provider three videos gave H.264 video (1080p, 720p, 1080p) and AAC audio, and YouTube served the start, 60 % and the end of each. On 2026-12-02 other clients were cut off after the first megabytes, so this can change. |

## How it works

- **Three files**, 66–74 MB to download, each at a pinned version with its SHA-256 checked before
  it is unpacked: Python, yt-dlp, Deno. They go in `<data>/youtube/`; nothing is installed in
  the system.
- **The same `server.py`** as in the container, compiled into MBL. One program to maintain and
  test, and the reasons, cookies and SponsorBlock parts come along.
- **MBL starts and stops it** as a process of its own: only on `127.0.0.1` with a free port, a
  token MBL makes at every start, an environment without MBL's own variables. Started again when
  it stops, with longer waits each time, and ended with MBL.
- **The plugin** is the same `se.mbl.ytdlp`, so its settings and everything built on it stay. When
  the container is in use, the button says that it takes over; **Turn off** gives the container
  back.
- **Updates without a new MBL.** YouTube changes often. The versions and checksums are a small
  file (`youtube-programs.json`) in MBL's plugin repository, signed with the key that signs the plugins; the list compiled
  into MBL is used until a newer signed one is found. An **Update** button, no silent update.
  The new versions are started and must load yt-dlp and Deno before the old ones are removed;
  each version has a folder of its own, named after its checksum.
- **No PO-token source** in the one-click version. When YouTube refuses its streams, the page says
  so and points to the container, which has one.
- **Off** stops the process; **Remove** also deletes the files.

## Tried

On the Pi 5 with a throwaway server beside the real one, 2026-12-23: from the press to running
took 8.5 s. MBL then played the start, 60 % and the end of three videos (1080p, 1080p, 720p, with
sound); a lookup took 9–14 s on the busy Pi. The program was back 5 s after it was killed, and
nothing was left running when the server was killed. Turning off and removing left no files.

Not tried when this was written: Windows, above all as the installed service with its own account (the user has
since installed it that way); the published list
(it is published when the branch reaches `main`; until then MBL uses the one compiled in); cookies
from a real account.

## Limits

- On Linux the process has the rights of the `mbl` user under systemd's limits, where the
  container has fewer. On Windows it had LocalSystem's; since 2026-12-24 LocalService's, without
  privileges (`mbl_platform::limited`).
- Other machines than Linux ARM64/x64 and Windows x64 get the container guide as today.
- YouTube's terms forbid downloading; MBL only plays, and an administrator chooses to turn it on.

## Steps

1. **Y1 Files:** the list of versions, download with checksum, unpacking, removal; the shared
   parts of the AI page's installer moved out so both use them.
2. **Y2 Process:** start, watch, stop, token and port, the plugin registered by MBL.
3. **Y3 Page:** Enable, progress, state, Update, Turn off, Remove; 22 languages.
4. **Y4 Updates:** the signed list in the plugin repository and its job.
5. **Y5 For real:** on the Pi and on the Windows PC against real YouTube; handbook and CHANGELOG.

No migration: the state is kept in settings. Files touched: `addons/plugin_admin*`, a new
`addons/youtube/`, `ai/ai_engines.rs` (the shared installer parts), `routes/plugin_host.rs`,
`plugins/`, `web/src/pages/admin/Plugins.tsx`, `WebTvSetupGuide.tsx`.
