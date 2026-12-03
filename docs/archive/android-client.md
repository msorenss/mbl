> **Archived 2026-12-03.** Kept as history; open items moved to [the backlog](../backlog.md).

# Plan: MBL Android client (M11.1, prepared for M11.2)

Status: proposal of 2026-11-03; server prerequisites S1–S7 done and released in
1.2.3. Phase A0 has not started; it is the next planned work after the 1.4
series. Sources: `IMPLEMENTATION.md` M11.1/M11.2, `PLAN.md` §8.3, §10.3, §10.9,
`docs/openapi.json` and the current server code.

## 1. Goal and scope

**Goal for the first usable version (MVP):** a native Android app for phones and
tablets that can:

1. find and connect to an MBL server (LAN, Tailscale, public URL),
2. sign in (password, TOTP, Quick Connect) and switch profile (with PIN),
3. browse home, libraries, shows → seasons → episodes, and search,
4. play video with Media3/ExoPlayer: direct play first, server-negotiated HLS
   otherwise, with resume, track changes, subtitles, skip intro/credits, Up
   Next, PiP and gestures,
5. report watch state exactly as the web player does (heartbeat, stop, resume
   after an expired session).

**Then, in order (decision §9):** the Android TV app (M11.2) reusing the same
core modules, then background music (lock screen, Android Auto), offline
downloads, remote control/Cast and Live TV/DVR. Distributed through Google Play.

**Out of scope for now:** Quest/VR (M11.3/M11.4), iOS and push notifications via
FCM.

## 2. What the server already offers (checked in the code)

| Need | Existing support |
|---|---|
| Server identity | `GET /api/v1/system/info` (name, version, commit, platform, `serverId`) |
| Sign-in | `POST /api/v1/auth/login` (`clientName`, `deviceName`, `totpCode`) → bearer token; 30-day sliding session; the reason header `x-mbl-login-reason` says when TOTP is needed |
| TV/code sign-in | `POST /api/v1/auth/quick-connect` + `/lookup` + `/authorize` + `/poll` |
| Profiles | `GET /api/v1/users/profiles`, `POST /api/v1/auth/switch-profile` (PIN, rate-limited) |
| Preferences | `GET/PATCH /api/v1/users/me/preferences` (theme, accent, language, subtitle style, audio sync, menu layout) |
| Browsing | `/hubs/home`, `/libraries/{id}/items` (cursor, sort, filter), `/items/{id}`, `/items/{id}/children`, `/items/{id}/next-episode`, `/search`, `/images/{id}?w=&q=&blur=`, `/items/{id}/snapshot?at=` |
| Playback | `POST /api/v1/playback` with a **full dynamic `DeviceProfile`** (`crates/mbl-playback/src/profile.rs`), `waitForReady`, `maxBitrate`, audio/subtitle index, `audioOffsetMs`, `startMs`; the answer has method, URL, reasons, tracks, markers and `hlsGeneratedTimeline` |
| Session lifecycle | `/playback/{session}/progress` (also while paused), `/stop`, `/diagnostics`; 404/410 means the session expired and playback should be resumed |
| Media | `/stream/direct/{partId}` (Range, `?token=`), HLS fMP4, `/stream/subtitles/{partId}/{target}` (`?sync=true` matches speech), trickplay index/sprites, `/stream/audio/{partId}` |
| Music | `/stream/audio`, OpenSubsonic `/rest/*`, `/items/{id}/lyrics` |
| Remote control | `POST /api/v1/players`, `GET /players/{id}/connect` (WebSocket commands `play`/`pause`/`resume`/`seek`/…, subprotocol `bearer.<token>`), `/players/{id}/command` |
| Events | `GET /api/v1/events` (WebSocket, subprotocol `mbl.v1`) |
| Live TV | channels, guide, server-owned HLS relay with lease, DVR |
| Companion | `/companion/sessions/{id}/*` (chat, modes, wait), speech `/speech/*` |

**Conclusion:** the client can be built against the current API up to the MVP
without breaking it. The gaps were in §3 and are now closed.

## 3. Server changes needed (Rust, small and early)

Each new endpoint follows AGENTS §3.5–3.6: register it in `openapi.rs`,
regenerate `docs/openapi.json` and the TS types, and add an MCP tool or an
`EXCLUSIONS.toml` entry.

**Status 2026-11-03:** S1–S7 are implemented on the server (S7 also in the web
app), see §3.1.

| # | Change | Why | Phase |
|---|---|---|---|
| S1 ✅ | **mDNS announcement** `_mbl._tcp.local.`, TXT: `id`, `version`, `https_port`, `path=/` | The server announced nothing; `mbl-tv` only probed fixed URLs. Needed for discovery via Android NSD. | A0 |
| S2 ✅ | **Stable server id + connection candidates**: LAN URLs, tailnet URL, public URL and CA fingerprint | The app must switch LAN ↔ Tailscale ↔ WAN without signing in again and recognise the same server | A0 |
| S3 ✅ | **Built-in base profile `android-exoplayer`** (TOML) with a regression test for a typical phone profile (HEVC Main10, HDR10, E-AC-3, ASS → WebVTT) | A safe fallback if the dynamic profile is missing or incomplete; tests the `deny_unknown_fields` contract | A3 |
| S4 ✅ | **Offline API**: `POST /api/v1/items/{id}/downloads` (original or a quality preset → file job), status/deletion and a download URL with Range | Did not exist | A5 |
| S5 ✅ | **Batch sync of offline progress** with client timestamps (latest write wins per item) | Offline viewing must sync without overwriting a newer position | A5 |
| S6 ✅ | **Synced lyrics** (LRC from a sidecar or tag) | Needed for the M11.1 requirement "synced lyrics" | A4 |
| S7 ✅ | **Account deletion** from the app and the web | Play requires it when the app can create accounts (`register-invite`) | A1 (before the first Play submission) |

### 3.1 Implemented (S1–S7)

| # | Implementation |
|---|---|
| S1 | `crates/mbl-server/src/mdns.rs`: `_mbl._tcp.local.` with TXT `id`, `version`, `path=/` and `https_port` when HTTPS is on. Controlled by `server.mdns` (default `true`). |
| S2 | Stable `serverId` (32 hex, stored in `settings`) in `GET /api/v1/system/info`, and unauthenticated `GET /api/v1/system/endpoints` (`lanUrls`, `tailnetUrls`, `publicUrl`, `httpsPort`, `caSha256`). |
| S3 | `crates/mbl-playback/profiles/android-exoplayer.toml` with a snapshot regression in `mbl-playback/tests/decide.rs`. |
| S4 | Migration `0014_downloads.sql`, `POST /api/v1/items/{id}/downloads` (`original`, `universal_1080p`, `universal_720p`), `GET /api/v1/downloads`, `GET`/`DELETE /api/v1/downloads/{id}` and `GET /api/v1/downloads/{id}/file` (Range/HEAD, `Content-Disposition`). Optimised qualities run as the `download.transcode` job and are cached per part and quality. |
| S5 | `POST /api/v1/users/me/progress/sync`: up to 500 entries with `updatedAt`, latest write wins. Outcome per entry: `applied`, `stale` or `not_found`. |
| S6 | `GET /api/v1/items/{id}/lyrics`: `.lrc` sidecar first, otherwise an embedded tag. Synced lines in ms. |
| S7 | `DELETE /api/v1/users/me` with the password. Managed profiles and the last admin are refused. A button on the web's account page. |

All new routes are excluded in `crates/mbl-mcp/EXCLUSIONS.toml` (client
functions, not admin tools). Integration tests: `crates/mbl-server/tests/android.rs`.

## 4. Technical architecture

### 4.1 Stack

| Area | Choice | Reason |
|---|---|---|
| Language/UI | Kotlin 2.x, Jetpack Compose, Material 3 with an MBL theme | Required by M11.1; shared with Compose for TV in M11.2 |
| SDK levels | `minSdk 26` (Android 8.0), `target/compileSdk 35+` | PiP, `MediaCodecInfo` performance and adaptive icons; covers practically all active devices |
| Player | AndroidX Media3: ExoPlayer, `media3-exoplayer-hls`, `media3-session`, `media3-ui-compose`, `DownloadManager` | Hardware decoding, HLS fMP4, MediaSession and downloads in one family |
| Network | OkHttp + Retrofit + kotlinx.serialization; Media3 `OkHttpDataSource` with the same client | One auth/TLS stack for API, images and media |
| API models | Generated from `docs/openapi.json` (openapi-generator `kotlin`, kotlinx-serialization) and checked in; `DeviceProfile`/`PlayerCommand` written by hand | The generator's OpenAPI 3.1 support is incomplete (`type: [x, "null"]`, `oneOf`). A contract test compares the models with the schema (§7). |
| Architecture | Unidirectional data flow: Compose → ViewModel (`StateFlow`) → Repository → API/Room | Testable and standard on Android |
| DI | Hilt | Standard, good support for ViewModel/WorkManager/Service |
| Images | Coil 3 via OkHttp, always `?w=` for the real view width | Saves bandwidth on mobile networks |
| Lists | Paging 3 against the cursor API | `/libraries/{id}/items` is already cursor-based |
| Local data | Room (cache and downloads), DataStore (settings), Keystore-encrypted storage for the token | The token must never be stored in plain text |
| Navigation | Navigation Compose (type-safe routes), adaptive layout (`NavigationSuiteScaffold`: bottom tabs on phones, rail on tablets) | Follows PLAN §10.3 |

### 4.2 Modules (`clients/android/`, a separate Gradle build outside Cargo)

```
clients/android/
  settings.gradle.kts, gradle/libs.versions.toml (version catalogue)
  build-logic/                  convention plugins (android-app, android-lib, compose, hilt)
  app-mobile/                   phone/tablet: Activity, navigation, PiP, manifest
  app-tv/                       (M11.2) Compose for TV, reuses the core/feature logic
  core/model                    plain Kotlin models and DeviceProfile
  core/network                  generated API client, auth interceptor, TLS/CA pinning, mDNS (NSD)
  core/data                     repositories, Room, DataStore, session handling, multi-server
  core/designsystem             generated tokens (colour, type, radii, motion) + components
  core/player                   Media3 integration, profile builder, playback session, MediaSession
  core/i18n                     generated strings.xml (the web's 23 languages)
  feature/onboarding            server choice, sign-in, Quick Connect, profile picker
  feature/home, library, detail, search
  feature/player                player UI, gestures, tracks, Up Next, trickplay, statistics
  feature/music                 library, queue, Now Playing, lyrics
  feature/downloads             (A5)
  feature/remote                (A6) remote control and Cast
  feature/livetv                (A7)
  feature/settings
```

### 4.3 Sources shared with the rest of the repository

- **Design tokens:** extend `cargo xtask tokens` so `design/tokens.json` also
  generates `core/designsystem/.../MblTokens.kt`, with `--check` covering it, so
  web and Android stay in sync.
- **Translations:** a new `cargo xtask android-strings` (or a Gradle step)
  exports the relevant part of `web/src/i18n` to `values-*/strings.xml`, with
  `--check`. App-specific strings are added to the same source.
- **API models:** an `xtask`/Gradle task regenerates the Kotlin client from
  `docs/openapi.json`; CI fails when it is out of date, like `openapi-check`.

### 4.4 Playback flow (must match the web player's verified behaviour)

1. **Profile builder:** `MediaCodecList` (codecs, profiles/levels, max
   resolution), `Display.hdrCapabilities`, `AudioCapabilities` (passthrough),
   screen size and network type (mobile, Wi-Fi or VPN) give a `DeviceProfile`.
   It is cached per device and shown in the statistics panel.
2. `POST /playback` with the profile, `startMs` (an integer; a fractional value
   was an earlier Cast bug), the chosen tracks and `waitForReady: true`.
3. **Direct:** a progressive source via OkHttp with Range. **HLS:**
   `HlsMediaSource`. A bearer header for the API and HLS, `?token=` for direct
   URLs the server signs.
4. **Heartbeat:** every 5 seconds, also while paused or buffering and when the
   app returns to the foreground. Only a real `isPlaying` confirms the session.
5. **404/410 on a heartbeat:** show "Resume playback" at the current position,
   keeping tracks, sync and quality.
6. **Track, quality and sync changes:** negotiate a new session at the current
   position; switch only when it is ready, then stop the old one (the same rules
   as the web).
7. **`hlsGeneratedTimeline`:** seek beyond the indexed prefix by negotiating
   again, not with an ExoPlayer seek.
8. **Stop:** one idempotent call with a timeout. The next episode waits for the
   stop to finish.
9. **Errors:** permanent HTTP/decoding errors give a clear view with
   Retry/Resume; other errors get limited retries (like `hlsRecovery.ts`).

## 5. Build environment and tools

**Limitation:** the Pi is aarch64 with a 16K page size and little free disk.
Google does not ship Android build tools/`aapt2` for linux-arm64, and the SDK
plus Gradle cache need several GB.

| Route | Use |
|---|---|
| **GitHub Actions (primary)** | A new `.github/workflows/android.yml` (Ubuntu, JDK 21, Gradle cache) runs `lint`, unit tests and `assembleDebug`, and uploads the APK as an artefact on every push. `release.yml` builds a signed release and attaches it to the GitHub release. |
| **A PC with Android Studio (recommended for development)** | Emulator, layout inspector, profiling and debugging on a phone |
| **The Pi** | Only `adb` (`apt install adb`) to install a CI-built APK on the phone and read `logcat`. No local Android build. |

## 6. Phases, deliverables and acceptance

Each phase ends with green CI, updated `IMPLEMENTATION.md`/`AGENTS.md` and a
test on a real phone against the server.

### A0: decisions, skeleton and server prerequisites
- ADR `docs/adr/0008-android-client-stack.md` (stack, modules, build route, distribution).
- `clients/android/` with a version catalogue, convention plugins, an empty app and a theme from the generated tokens.
- `android.yml` in CI: lint, unit tests and a debug APK as an artefact.
- Server: S1 (mDNS) and S2 (server id and connection candidates) — done.
- **Done when:** CI produces an installable APK that starts, and NSD finds the server on the LAN.

### A1: connecting, signing in and profiles
- Server picker: NSD discovery, manual URL, several saved servers and automatic choice of the first reachable candidate (LAN before tailnet before WAN).
- TLS: HTTPS with the system CAs. The **MBL Local CA** is accepted trust-on-first-use: fetch `ca.pem`, show its SHA-256 fingerprint, let the user confirm and pin it per server. No global user CA. Plain HTTP only to private and tailnet addresses, with a warning.
- Sign-in with a TOTP step, or Quick Connect: the app shows a code that is approved in the web app (`/connect`). The reverse flow, where the phone approves a TV's code, comes in A6.
- Profile picker with PIN and age-limited profiles. The token is stored encrypted. Signing out revokes the session on the server.
- **Done when:** a sign-in survives a restart, profile switching respects PIN and rating, and switching Wi-Fi → mobile + Tailscale keeps the sign-in.

### A2: browsing
- Home hubs (Continue Watching, Up Next, Recently Added) following the user's `homeLayout`/`hiddenHubs`.
- Libraries with Paging, sorting and filters. Detail views for film, show, season and episode with correct navigation.
- Search, watched/unwatched and resume indicators. A Room cache for fast cold starts and reading without a network.
- Theme and accent from `preferences`, the web's languages.
- **Done when:** Dark Matter can be browsed Show → Season → Episode, images load at the right size and lists scroll smoothly on a mid-range phone.

### A3: video player (the MVP core)
- Profile builder (§4.4) and server S3. Direct/HLS, resume, heartbeat, stop and resume after expiry.
- Player UI in Compose: gestures (swipe for brightness/volume, double tap ±10 s, pinch to zoom/fill), lock mode, PiP and automatic rotation.
- Audio and subtitle choice through renegotiation, subtitle style from preferences, a quality cap for Wi-Fi/mobile, and audio sync.
- Markers (Skip Intro/Credits), Up Next with opt-in auto-continue and trickplay previews while scrubbing.
- Statistics panel: method, the server's reasons, codecs, bitrate, buffer and dropped frames (`/diagnostics`).
- The player registers as `device_type: "android"` in the player registry.
- **Done when:** an H.264/E-AC-3 MKV plays, HEVC 10-bit direct-plays on a capable phone, track changes keep the position, PiP works, a 10-minute pause followed by resume works, and progress shows at once in the web app.

> **MVP = A0–A3.** Can be installed and used for real.

### A4: music and background audio
- `MediaLibraryService` + `MediaSession`: notification, lock screen, Bluetooth buttons and audio focus.
- Music library: artists, albums, tracks, playlists and queue. Gapless playback. `/stream/audio` transcoded by network type.
- Android Auto through the same `MediaLibraryService` exposing a browse tree.
- Synced lyrics (S6).
- **Done when:** music keeps playing with the screen off, lock-screen controls work and Android Auto (Desktop Head Unit) can browse and play.

### A5: offline downloads
- Server S4 and S5.
- Media3 `DownloadManager` and a foreground service. Presets: Original, 1080p/8 Mbps, 720p/4 Mbps and 480p/1.5 Mbps. Wi-Fi only, a storage overview, deletion and downloading a whole season.
- Offline playback with local progress synced on reconnect, latest timestamp wins.
- **Done when:** an episode downloads, plays in flight mode, and its position shows in the web app after reconnecting.

### A6: remote control and Cast
- The phone as a target: the WebSocket `/players/{id}/connect` lets the web app, Home Assistant and MCP control the phone's player.
- The phone as a remote for other MBL players (`GET /players`, also on [linked servers](../book/src/linked-servers.md)) and approving Quick Connect codes (the phone signs in the TV).
- A Google Cast sender (`play-services-cast-framework`) to MBL's receiver (`4D0903C0`) with its capability probe, and the web's lessons: fMP4 segment format, integer `startMs`, no sidecar tracks in HLS when subtitles are off, and a receiver-reachable URL.
- **Done when:** the web app pauses the phone, and the phone casts to Bedroom TV with resume and subtitle changes.

### A7: Live TV, DVR and the rest
- Channels, now/next, the guide grid, live playback with lease renewal and release, DVR scheduling and the recordings list. Perhaps WebTV and photos.
- **Done when:** a channel can be watched, changing channel releases the tuner, and a recording can be scheduled and played.

### A8: hardening and release
- R8/minification, baseline profiles, TalkBack/accessibility (the web's WCAG goal), large fonts, a dark/OLED theme and the tablet layout.
- A signed AAB to Google Play (internal test → closed test → production), Play App Signing, store listing, data safety and privacy policy. The APK stays a CI artefact for sideloading.
- A local crash log that can be exported, like the web's Cast diagnostics (masked, no third-party service).
- Documentation: `docs/book/src/android.md`.

### Then: M11.2 Android TV
`app-tv` with Compose for TV, D-pad focus, frame-rate matching
(`Surface.setFrameRate`/`Display.Mode`), HDR matching, passthrough via
`AudioCapabilities` and Watch Next channels. `core/*` and the playback session
logic are reused unchanged, which is the reason for the module boundaries above.

## 7. Test strategy

| Level | Tools | Covers |
|---|---|---|
| Unit (JVM) | JUnit, Turbine, kotlinx-coroutines-test, MockWebServer | ViewModels, repositories, session lifecycle (heartbeat, 404/410, stop order) and the profile builder with fake codec lists |
| Contract | A test that reads `docs/openapi.json` and deserialises examples/fixtures into the Kotlin models | API changes on the server are caught in CI |
| Compose UI | Robolectric + Compose test | Navigation, error views, PIN and player controls |
| End-to-end (A3+) | A CI job that builds `mbl-server`, starts it with `test-media/`, runs an emulator (`android-emulator-runner`) and an instrumented test: sign in, play, check progress via the API | Real integration without a physical device |
| Manual | A real phone against the server, Bedroom TV for Cast | Hardware decoding, HDR, PiP, Bluetooth and Android Auto (DHU) |

## 8. Risks and countermeasures

| Risk | Countermeasure |
|---|---|
| OpenAPI 3.1 generates poorly to Kotlin | Generate, check in and hand-write problem types. A contract test in CI. |
| No local Android build on the Pi, little disk | CI first, Android Studio on a PC, only `adb` on the Pi. |
| A wrong or too optimistic codec profile gives a black picture or no sound | A conservative profile with verified codecs and `MediaCodecInfo.isHardwareAccelerated`. On a decoding error: renegotiate automatically with a lower profile and show the reason. |
| Own CA and plain HTTP | Trust-on-first-use pinning per server. Plain HTTP only for private/tailnet addresses, with a warning. |
| Paused sessions expire when Android kills the app | Heartbeat in the foreground; 404/410 → Resume at the saved position (as on the web). |
| Seeking in a generated HLS timeline | Respect `hlsGeneratedTimeline` and renegotiate. |
| No Google Play Services (Huawei, F-Droid) | Cast in a separate flavour; the app works fully without it. |
| Scope creep (VR, TV and everything at once) | A strict phase order. TV straight after A3, then A4 onwards. |
| Play rejection (reviewer access, account deletion, foreground services) | The requirements in §9.1 are built in from A0. A demo server/demo mode and S7 are ready before the first submission. |

## 9. Decisions (made 2026-11-03)

| Question | Decision | Consequence |
|---|---|---|
| Build environment | GitHub Actions + Android Studio on a PC | §5 applies unchanged; the Pi only uses `adb`. |
| Distribution | **Google Play Store** | See §9.1. The release artefact is an AAB with Play App Signing; an APK is still built in CI for sideload tests. |
| Google Cast | Yes | `play-services-cast-framework` is included from the start; no flavour without Play Services is needed for Play distribution. |
| Priority after the MVP | **Android TV (M11.2)** before music and offline | Phase order: A0 → A1 → A2 → A3 → **TV** → A4 → A5 → A6 → A7 → A8. The Play requirements (§9.1) are worked in from A0, not saved for A8. |
| Test devices | Samsung Galaxy S24, OnePlus Pad, Chromecast with Google TV | See §9.2. |
| Application id | `se.mbl.android` | The TV app is published in the same Play listing, either as the same package with `leanback` support or as a separate package `se.mbl.android.tv`; decided in the TV phase's ADR. |

### 9.1 Play Store requirements that affect the design now
- **Target SDK:** Play requires a current API level for new apps and updates. We follow the latest stable level and check the requirement at every release.
- **Foreground service types:** the player uses `mediaPlayback`, downloads `dataSync`. Both are declared and explained in the Play Console.
- **Data safety and privacy policy:** the app only talks to the user's own server and has no tracking. The policy is published (for example in `docs/book`) and linked from the listing.
- **Account deletion:** the app can create accounts through invitations, so Play requires a way to delete an account, in the app and on the web. Done as **S7**.
- **Reviewer access:** Play reviewers need a working server. Plan a demo server or a demo mode with `test-media`, otherwise the app may be rejected.
- **Android TV on Play:** needs `LEANBACK_LAUNCHER`, a banner, `touchscreen required=false` and full D-pad navigation. The TV review is stricter and separate.
- **Plain HTTP:** only to private and tailnet addresses with a clear warning (§A1), explained in the review.

### 9.2 Test matrix (expected capabilities, verified in A3/TV)
| Device | Role | To verify in particular |
|---|---|---|
| Galaxy S24 | Primary phone | HEVC Main10/HDR10/HDR10+, AV1 decoding, that Dolby Vision is probably **not** supported (Samsung) and so the HDR10 fallback, PiP and gestures |
| OnePlus Pad | Tablet | Rail layout and large screen, rotation, HDR screen and PiP in windowed mode |
| Chromecast with Google TV | TV (M11.2) and Cast target | D-pad, frame-rate matching, HDR/DV matching and audio passthrough (DD/DD+/Atmos; DTS may need transcoding). Also the Cast receiver for A6. |
