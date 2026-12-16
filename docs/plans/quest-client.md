# Plan: MBL on Meta Quest (M11.3, prepared for M11.4)

Status: proposal with decisions of 2026-11-28 (§9). Order: Q0 → Q1 → Q2 → Q4 → Q3 → Q5. Hardware: one **Quest 2** and a Windows PC with
Android Studio. Builds on the Android client in the separate repository
[msorenss/MBL-Android](https://github.com/msorenss/MBL-Android) (version 0.2.3:
`app-mobile`, `app-tv`, `core:server`, `core:viewer`, `core:designsystem`;
Kotlin, Compose, Media3, Gradle convention plugins, minSdk 26, target/compile
SDK 36). Sources: `IMPLEMENTATION.md` M11.3/M11.4, `docs/archive/android-client.md`,
Meta's Horizon OS documentation (links at the end).

## 1. Goal and scope

Meta Horizon OS is Android (AOSP) without Google Play Services. That gives two
steps that build on each other:

1. **A 2D panel app** (phase Q0–Q1): the existing phone/tablet app runs as a
   floating window in the headset, with the controllers' laser pointer and hand
   tracking. Little new code; MBL is usable in VR within days.
2. **An immersive cinema** (phase Q2–Q4): a large screen in a virtual room or in
   your own room (passthrough), with screen size, distance and curvature, then
   3D films and 180°/360° video. This is M11.3.

**Later (M11.4, phase Q5):** watching together in VR and the AI companion as an
avatar beside you.

**Out of scope for now:** Quest-specific social features before Q5, a Unity or
Unreal client, Apple Vision Pro / Android XR (the module boundaries below keep
Android XR possible later).

### What a Quest 2 means for the plan

- **Performance:** Snapdragon XR2 (Gen 1), 6 GB RAM; Meta's guidance gives Quest 2
  a 4.4 GiB memory limit per app. The immersive scene must stay simple (one
  screen, a light room); no heavy real-time lighting.
- **Video decoding:** the Quest 2 decodes H.264 and HEVC in hardware; AV1 is
  not expected to be supported (it is on Quest 3/3S). The app's existing profile
  builder reads `MediaCodecList`, so the real capabilities decide; verify on the
  headset in Q0 and keep the result in the test matrix.
- **Passthrough** on the Quest 2 is greyscale and low resolution. Mixed-reality
  placement still works but looks plainer than on a Quest 3; the virtual rooms
  are the main experience on this headset.
- **Support horizon:** Meta treats Quest 3/3S as the current generation and
  Quest 2 as a legacy target to test on. Declare `quest2|quest3|quest3s|questpro`
  so the app also runs on newer headsets.
- **Meta Spatial SDK on Quest 2** must be confirmed before Q2 (the SDK's runtime
  knows the `quest2` device type, but no page found states the supported
  headsets). Q2 therefore starts with a short spike; see §6.

## 2. What already exists

| Need | Where |
|---|---|
| Server discovery, sign-in, profiles, session storage | `core:server` (`ServerDiscovery`, `ServerClient`, `SessionStore`), `core:viewer` (`ProfilePicker`) |
| Browsing, search, details | `app-mobile` `BrowseScreen.kt` (not yet in a shared module) |
| Video playback with Media3, heartbeat, Up Next, markers | `app-mobile` `PlaybackScreen.kt`, `VideoSessionService.kt` |
| Co-watching chat, Live TV, discovery | `core:viewer` (`CoWatchControl`, `LiveTv`, `DiscoveryTools`) |
| Music, offline downloads, remote control | `app-mobile` |
| Google Cast | `app-mobile` (`CastControls.kt`, `MblCastOptions.kt`); `CastContext.getSharedInstance` is already wrapped in `runCatching`, but `play-services-cast-framework` is a hard dependency |
| Server side | Everything the web and Android apps use: playback negotiation with a dynamic `DeviceProfile`, HLS, subtitles (`?sync=true`), the player registry and remote control, the companion API, speech |

## 3. Architecture

### 3.1 Modules (in MBL-Android)

```
clients/android/
  app-mobile/          phone/tablet (unchanged behaviour)
  app-tv/              Android TV
  app-quest/           NEW: Horizon OS app (2D panel first, immersive later)
  core/server          shared (unchanged)
  core/viewer          shared (unchanged)
  core/designsystem    shared (unchanged)
  core/mobileui        NEW in Q0: Browse/Details/Playback/Music screens moved out of app-mobile
  core/cast            NEW in Q0: Google Cast code moved out of app-mobile (app-quest does not depend on it)
  core/immersive       NEW in Q2: the cinema scene, screen layout, stereo/360 rendering
```

- Moving the screens to `core:mobileui` lets `app-quest` reuse them without
  copying; `app-mobile` keeps exactly its current behaviour.
- `app-quest` has its own `applicationId` (`se.mbl.android.quest`), manifest and
  version, like `app-tv`. It never pulls in Google Play Services.
- `core:immersive` holds the parts a future Android XR build could share.

### 3.2 Technology choice for the immersive part

| Option | For | Against |
|---|---|---|
| **Meta Spatial SDK (Kotlin, Android)** — recommended | Same language, build and modules as the Android app; "hybrid apps" switch between the 2D panel and an immersive scene in one app; Media3 renders into a panel in the scene; Compose UI panels in 3D | Newer SDK; Quest 2 support to be confirmed |
| Unity + OpenXR (C#) | Most freedom for graphics, many VR examples | A second code base: sign-in, sessions, heartbeat, profiles and the verified playback rules would have to be rebuilt; heavier on a Quest 2 |
| Unreal + OpenXR | Best visuals | Too heavy for this scope and for a Quest 2 |

If the Q2 spike shows the Spatial SDK does not run well on a Quest 2, fall back
to a plain OpenXR + OpenGL ES scene inside `app-quest` (still Kotlin plus a small
native renderer) rather than Unity, so the Android modules stay reused.

### 3.3 Playback in VR (same rules as the web and the Android app)

- The same negotiation (`POST /api/v1/playback` with the dynamic profile from
  `MediaCodecList`), heartbeat every 5 s, Resume after 404/410, stop before the
  next episode, track changes by renegotiating.
- The video surface is a texture on the virtual screen instead of a
  `PlayerView`; Media3 renders into a `Surface` from the scene.
- The player registers as `deviceType: "quest"` so the web app's Remote control
  and linked servers can control it.
- Spatial audio in Q4: the film's sound is placed at the screen; stereo stays
  the default.

## 4. Server changes

| # | Change | Why | Phase |
|---|---|---|---|
| Q-S1 | A built-in fallback profile `quest` (TOML), like `android-exoplayer`: H.264 and HEVC, AAC/AC-3 stereo and 5.1, no AV1 | A safe start if the dynamic profile is missing | Q1 (**done** 2026-12-15: `crates/mbl-playback/profiles/quest.toml`, name `quest` or `meta-quest`; the app sends it as `profile` or as the `name`/`base` of its overlay) |
| Q-S2 | Stereo 3D in the media metadata: read ffprobe's `stereo3d` side data and file-name tags (`.3D.`, `.SBS.`, `.HSBS.`, `.OU.`, `.TAB.`), returned in the playback answer (`stereoMode`: `mono`, `sbs`, `half_sbs`, `ou`, `half_ou`) | The headset must know how to split the picture | Q3 (**done** 2026-12-16, see below) |
| Q-S3 | Spherical video: ffprobe's `spherical` side data and tags (`180`, `360`, `_LR`, `_TB`) → `projection` (`flat`, `equirect_180`, `equirect_360`) | 180°/360° rendering | Q3 (**done** 2026-12-16, see below) |
| Q-S4 | Keep stereo when transcoding: the HLS pipeline must not scale a side-by-side picture as if it were mono, and must keep the side data or pass `stereoMode` through | Transcoded 3D must still be 3D | Q3 (**done** 2026-12-16, see below) |

Q-S2–Q-S4 were built on 2026-12-16, ahead of Q3. `mbl_core::video_layout` holds the types and the
file-name tags; `mbl-probe` reads `Stereo 3D` (side by side, top and bottom) and `Spherical Mapping`
(equirectangular, half equirectangular, tiled equirectangular with VR180 bounds) side data and
Matroska's `stereo_mode` tag, plus the display aspect. No migration: the layout is worked out from
the stored probe and the file path when a title is read (`Version.stereoMode`/`projection`) and when
playback starts (`PlaybackResponse.stereoMode`/`projection`), so files scanned earlier get their name
tags without a new probe (metadata needs the file to be probed again). Half or full comes from the
name, else from the shown shape (flat side by side ≥ 2.5:1 is full, over-under < 1.25:1 is full; 180°
and 360° use 1:1 and 2:1 per eye). Conversions keep the picture's shape, so the layout is unchanged
(test `mbl-server/tests/stereo_layout.rs` checks each eye's colour after an MPEG-2 → H.264
conversion). A full picture that is shrunk anyway is encoded as half (`VideoOp::Encode.height`,
square pixels, never taller than the source; `fit_stereo` in `PlaybackService`), and burned-in
subtitles go into each eye (`VideoOp::Encode.eyes`: text drawn on each eye stretched back to its
real shape, image subtitles fitted to one eye and laid over both; `mbl-transcode/tests/stereo.rs`).
What the Quest client must do is in MBL-Android `docs/plans/quest-server-work.md`.
| Q-S5 | Synced group playback ("watch party"): a room with a shared position, play/pause/seek broadcast over WebSocket, drift correction | M11.4 | Q5 |

Each new endpoint or field follows AGENTS §3.5–3.6 (OpenAPI, TS types, MCP tool
or `EXCLUSIONS.toml`). The web app gets the stereo/projection badges at the same
time, so the information is visible outside VR too.

## 5. Build environment and distribution

- **PC with Android Studio** (as for the Android app), JDK 17, the existing
  Gradle wrapper. Builds run in GitHub Actions too (`android.yml` gets an
  `app-quest` job). The Pi is not used for builds.
- **The headset:** a Meta developer account (free), developer mode turned on in
  the Meta Horizon app on the phone, USB-C cable to the PC. Install with
  `adb install` or Meta Quest Developer Hub; logs with `adb logcat`.
- **Manifest for Horizon OS** (in `app-quest/src/main/AndroidManifest.xml`):
  `com.oculus.supportedDevices` = `quest2|quest3|quest3s|questpro`,
  `installLocation="auto"`, the head-tracking feature not required for the panel
  app (required only once the immersive activity is added), and a default panel
  size with `android:defaultWidth`/`defaultHeight` (for example 1024 × 640 dp).
  Check Meta's current target-SDK range for 2D apps (32–36/37 depending on the
  page) against the project's 36 before publishing.
- **Distribution: the Meta Horizon Store** (decision §9). Sideloading is only for
  development. The panel app (Q1) is submitted first, as a 2D app checked
  against Meta's VRC packaging rules; the cinema (Q2) is added in a later version
  and must then also meet the stricter performance and comfort rules for
  immersive apps. Same privacy policy and account deletion (S7) as the Play
  version. Store requirements to build in from Q0: the manifest in §5, a release
  signing key kept outside Git (CI secret), store listing texts and images, a
  data-safety answer (only the user's own server, no tracking), and a way for
  Meta's reviewers to try the app (a demo server or demo mode with test media,
  as for Google Play).

## 6. Phases, deliverables and acceptance

Every phase ends with green CI, a test on the Quest 2 against the real server,
and updated `IMPLEMENTATION.md`/`AGENTS.md`.

### Q0: modules and a panel build (no new features)
- Move the shared screens to `core:mobileui` and Google Cast to `core:cast`;
  `app-mobile` and `app-tv` behave exactly as before (their tests pass).
- New `app-quest` that hosts the same Compose UI in an Activity, without Cast.
- Horizon OS manifest as in §5.
- **Done when:** the APK installs on the Quest 2, finds the server via NSD, signs
  in, browses and plays an H.264 and an HEVC 10-bit film in the panel; the
  decoders the headset reports are written into the test matrix.

### Q1: a good panel app
- Controls sized for the laser pointer and hand tracking (larger hit areas,
  hover states), controller buttons mapped to play/pause/seek, no PiP (not used
  on Quest), wide and tall panel layouts.
- `deviceType: "quest"`, the server's `quest` fallback profile (Q-S1).
- The companion chat and speech work with the headset's microphone (the existing
  `MicButton` flow; the microphone only while held).
- Store submission of the panel app: release build in CI, listing, privacy
  policy, reviewer access (§5).
- **Done when:** a whole episode plays without problems, Up Next works, Remote
  control in the web app pauses the headset, the panel can be resized, and the
  build passes Meta's upload validation (VRC packaging).

### Q2: the immersive cinema (spike first)
- **Spike (1–2 days):** a Spatial SDK hello-world with a video panel on the
  Quest 2: measure frame rate, memory and decode at 1080p. Decide Spatial SDK or
  the OpenXR fallback (§3.2) and record it in ADR `0009-quest-client.md`.
- "Watch in cinema" from the player: a hybrid switch from the panel to an
  immersive scene with one large screen; a dark virtual room and a "void"; on
  the Quest 2 a simple passthrough room as well.
- Screen size, distance, height, tilt and curvature, with presets ("TV", "big
  screen", "IMAX"); recentre with the Meta button.
- Comfort: 72 Hz minimum frame rate, no forced camera motion, dimmed
  surroundings while playing.
- **Done when:** a 1080p film plays in the cinema for 30 minutes at a stable
  frame rate on the Quest 2, the screen settings are remembered, and switching
  back to the panel keeps the position.

### Q3: 3D and 180°/360° (secondary, after Q4)
- Server Q-S2–Q-S4. Side-by-side, over-under (full and half) rendered per eye;
  equirectangular 180° (stereo and mono) and 360°.
- Manual override in the player ("this is 3D SBS") for files without metadata,
  remembered per title.
- **Done when:** a half-SBS and a full-OU test file and a 180° stereo clip show
  correctly per eye, also after a transcode; the web app shows the 3D/360 badge.
- Frame-packed MVC 3D (Blu-ray) is not planned: decoders do not support it.

### Q4: spatial audio and the controls in 3D
- The film's sound placed at the screen (Spatial SDK audio or Android spatializer
  API), on/off.
- Player controls as a curved panel under the screen; laser scrubbing with the
  trickplay previews.
- **Done when:** sound follows the screen when you turn your head, and seeking
  with previews works with both controllers and hands.

### Q5: watching together and the AI companion (M11.4)
- Server Q-S5 (synced rooms); several headsets, phones and browsers in one room.
- Voice chat between viewers (or using an existing service) and simple avatars.
- The AI companion as a seated figure with its comments spoken from its place
  (the existing companion API and Piper voices).
- Tested with the Quest 2 and a browser as the second participant (decision §9);
  a second headset is not needed.
- **Done when:** the Quest and a browser stay within 0.5 s of each other through
  pause and seek, and the companion speaks from beside you.

## 7. Tests

| Level | Covers |
|---|---|
| JVM unit tests | The moved screens' view models, stereo/projection parsing, screen layout maths |
| Instrumented tests on the emulator | `app-mobile`/`app-tv` regressions after the module move |
| Rust tests (server) | `quest` profile decisions, stereo/spherical metadata from real FFmpeg test files, stereo kept through HLS |
| Manual on the Quest 2 | Decoders, frame rate and memory, comfort, controllers and hands, passthrough, a 30-minute session |

## 8. Risks

| Risk | Countermeasure |
|---|---|
| Spatial SDK does not support the Quest 2 well | The spike in Q2 first; fallback to OpenXR + GLES in Kotlin/native, not Unity |
| Quest 2 performance (memory, thermal) | One screen, a light room, 1080p cap in the cinema, measure in the spike |
| No Google Play Services | Cast lives in `core:cast`, which `app-quest` does not include |
| Store rules for immersive apps are stricter | The panel app goes to the store first (Q1); the cinema follows in a later version once it meets the performance and comfort rules |
| 3D files without metadata | File-name tags and a manual override per title |
| The module move breaks the phone and TV apps | Q0 changes no behaviour; existing tests must pass before anything else |

## 9. Decisions (2026-11-28)

| Question | Decision | Consequence |
|---|---|---|
| Store or sideload | **Meta Horizon Store** | Store requirements are built in from Q0 (§5); the panel app is submitted in Q1, the cinema in a later version. |
| 3D/360 content | **Secondary, wanted later** | Q3 comes after Q4; the server work Q-S2–Q-S4 waits until then. |
| Testing watch-together | **A browser is enough** as the second participant | Q5 is tested with the Quest 2 and the web app; no second headset. |

## Sources

- [Meta: quick start (current headsets, memory limits)](https://developers.meta.com/horizon/essentials/quick-start/)
- [Meta: Spatial SDK for Android developers](https://developers.meta.com/horizon/blog/guide-meta-spatial-sdk-android-developers-mixed-reality-mobile)
- [Meta: Spatial SDK hybrid apps](https://developers.meta.com/horizon/documentation/spatial-sdk/hybrid-apps-overview)
- [Meta: porting an existing Android app](https://developers.meta.com/horizon/documentation/android-apps/port-an-existing-app/)
- [Meta: making Android apps compatible](https://developers.meta.com/horizon/documentation/android-apps/making-apps-compatible-overview)
- [Meta: manifest requirements for the store](https://developers.meta.com/horizon/resources/publish-mobile-manifest/)
- [Meta: 2D app features on Horizon OS](https://developers.meta.com/horizon/resources/2d-features)
