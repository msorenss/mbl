> **Archived 2026-12-03.** Kept as history; open items moved to [the backlog](../backlog.md).

# Playback Performance & Format Optimization Plan

This plan summarises the review of MBL's playback architecture (server and web client) made on 2026-11-08. It lists which formats and codecs are supported, how they are delivered, the performance bottlenecks found in the source, and a prioritised plan. Phases 1–4 are implemented (see the checkboxes at the end); later work (adaptive levels, Cast profiles) is in [cast-device-profiles.md](../plans/cast-device-profiles.md).

---

## 1. Goals & principles
1. **Sub-second start (<500 ms):** the stream starts at once, whether Direct Play or Direct Stream (remux).
2. **Gentle on a Raspberry Pi 5:**
   - The Pi 5 has no H.264 hardware encoder (the BCM2712 only decodes HEVC in hardware, via DRM).
   - All video transcoding runs on the ARM Cortex-A76 CPU.
   - **Direct Play** and **Direct Stream (remux with `-c:v copy`)** must always come first, so CPU load stays below 3 %.
3. **Smooth seeking & resume:**
   - Seeking backwards is served from the browser's buffer without new requests.
   - Resuming (`start_ms > 0`) must not start FFmpeg at 0 s and then kill it.
4. **Best picture and sound:**
   - Multichannel audio (AC-3, E-AC-3, FLAC, Opus) passes through when the hardware supports it.
   - Lightweight audio transcoding to AAC/Opus for TrueHD/DTS while the video is copied untouched.

---

## 2. Format matrix – what is supported and how it is delivered

### A. Containers
| Container | Browser | Android (ExoPlayer) | Server handling |
|---|---|---|---|
| **MP4 / M4V / MOV** | Yes (native) | Yes (native) | **Direct Play** (HTTP 206 Range) when the codecs are supported. |
| **WebM** | Yes (Chrome/Firefox/Edge) | Yes (native) | **Direct Play** with VP8/VP9/AV1 + Opus/Vorbis. |
| **MKV (Matroska)** | Needs fMP4 HLS | Yes (native) | **Direct Stream (remux):** the server repackages MKV as HLS fMP4 with `-c:v copy` and `-c:a copy` (or an audio transcode). No quality loss, ~1 % CPU. |
| **MPEG-TS (`.ts`, `.m2ts`)** | Needs fMP4 HLS | Yes (native) | **Direct Stream (remux)** via HLS fMP4. |
| **AVI / WMV / VOB / FLV** | No | Partly | **Full transcode** to H.264 + AAC in HLS fMP4. |

### B. Video codecs & profiles
| Codec | Profiles & limits | Delivery |
|---|---|---|
| **H.264 (AVC)** | Baseline, Constrained Baseline, Main, High up to Level 5.2, 8-bit. | **Direct Play** everywhere. (10-bit H.264 is transcoded, since hardware decoders rarely support it.) |
| **HEVC (H.265)** | Main, Main 10 (8/10-bit), HDR10, HLG, up to 4K@60fps. | **Direct Play / Direct Stream** on Safari, Edge, Android, smart TVs and Chrome (when the OS has a decoder). |
| **AV1** | Main profile, 8/10-bit, up to 4K. | **Direct Play** in compatible browsers and Apple devices. The Android client can get Direct Play when it reports a compatible decoder in its profile. |
| **VP9** | Profile 0 (8-bit), Profile 2 (10-bit HDR), up to 4K. | **Direct Play** in WebM and MP4 on Chrome, Firefox, Edge, Android. |
| **VP8** | Standard 8-bit. | **Direct Play** in WebM on PCs and Android. |
| **MPEG-2 / VC-1** | Old TV broadcasts, DVDs, early Blu-rays. | **Transcoded** to H.264. |

### C. Audio codecs & channels
| Codec | Max channels | Delivery |
|---|---|---|
| **AAC (LC, HE)** | Stereo, 5.1 | **Direct Play** everywhere. The universal transcode target. |
| **MP3** | Stereo | **Direct Play** everywhere. |
| **Opus** | Stereo, 5.1 | **Direct Play** in modern browsers and Android. |
| **FLAC** | Stereo, 5.1, 7.1 | **Direct Play** (lossless) in Chrome, Firefox, Safari, Android. |
| **AC-3 (Dolby Digital)** | Up to 5.1 | **Direct Play** on Safari, Edge, Android, Chromecast; a fast **audio transcode** to AAC (with video copy) when the browser has no licence. |
| **E-AC-3 (Dolby Digital Plus / Atmos)** | Up to 7.1 | **Direct Play** on Edge, Safari, Android, smart TVs. |
| **TrueHD / DTS / DTS-HD MA** | 5.1, 7.1 | Browsers do not support it: **audio transcode to AAC/Opus while the video is copied (`-c:v copy`)**. Under 3 % CPU on a Pi 5. |
| **ALAC** | Stereo, 5.1 | **Direct Play** on Apple devices, otherwise transcoded to AAC/FLAC. |

### D. HDR & colour
- **HDR10 & HLG:** passed through untouched with Direct Play and Direct Stream to HDR-capable displays.
- **Dolby Vision (DV):** supported via Safari / Apple TV and compatible Android TV devices (profiles 5 and 8).
- **HDR tone mapping:** on a Raspberry Pi 5, CPU tone mapping is blocked ([`crates/mbl-playback/src/decide.rs`](../../crates/mbl-playback/src/decide.rs)) since the software filter drops the frame rate below 5 fps. Direct Play / Direct Stream always come first.

### E. Subtitles
- **SRT, WebVTT, mov_text:** converted/extracted to WebVTT sidecars ([`subtitles.rs`](../../crates/mbl-stream/src/subtitles.rs)) and shown with `<track>` in the player. No CPU cost for the video.
- **ASS / SSA:** converted to WebVTT and shown in the browser without a video transcode.
- **PGS (Blu-ray) & VobSub (DVD):** image subtitles need burning in (`SubtitleDelivery::BurnIn`), which forces a full CPU video transcode.

---

## 3. Bottlenecks found (audit findings)

### Bottleneck 1: synchronous I/O loop in `request_segment`
- **File:** [`crates/mbl-transcode/src/session.rs`](../../crates/mbl-transcode/src/session.rs).
- **Problem:** when a client asked for segment `{n}.m4s`, a loop slept 25 ms at a time. Every 25 ms `refresh_head_segment()` ran `std::fs::read_dir()` over the session folder and, for *every* file, `is_segment_complete()`, which read the whole `ffmpeg.m3u8` with a synchronous `std::fs::read_to_string()`. On a Pi 5 with SD or USB storage this caused heavy I/O and blocked Tokio's thread pool.
- **Fix:**
  1. Keep the highest finished segment in memory.
  2. Once segment $n+1$ exists, segment $n$ is closed and complete; one quick `metadata()` check is enough.
  3. Never read `ffmpeg.m3u8` 40 times a second for every file.

### Bottleneck 2: the whole segment read into RAM
- **File:** [`crates/mbl-stream/src/hls/mod.rs`](../../crates/mbl-stream/src/hls/mod.rs).
- **Problem:**
  1. `serve_segment_file()` read the whole `.m4s` file (often 2–8 MB) into a `Vec<u8>` with `tokio::fs::read(path).await`, allocating needlessly at high bitrates.
  2. A seek or encoder change can replace HLS segments and init data at the same session URL, so once a segment has left the player's buffer the client must be able to fetch the current file.
- **Fix:** stream the file via `ReaderStream` with a 128 KiB buffer and keep `Cache-Control: no-store`. Versioned segment URLs would be needed before the server could promise immutable segments.

### Bottleneck 3: 4 KB default buffer in the Direct Play `ReaderStream`
- **File:** [`crates/mbl-stream/src/direct.rs`](../../crates/mbl-stream/src/direct.rs).
- **Problem:** `ReaderStream::new(file.take(length))` uses the 4,096-byte default buffer. For a 4K remux at 40 Mbit/s that means over 1,200 system calls and context switches per second per client on ARM Linux.
- **Fix:** `ReaderStream::with_capacity(file.take(length), 128 * 1024)`.

### Bottleneck 4: FFmpeg killed and restarted when resuming
- **File:** [`crates/mbl-service/src/streaming/playback.rs`](../../crates/mbl-service/src/streaming/playback.rs).
- **Problem:** when resuming (`start_ms > 0`) with copied video, the code forced `initial_seg = 0` to prepare segment 0 for Cast probing. When the web player then asked for the real segment (for example 300 at minute 30), `session.rs` saw it was outside the head window, killed FFmpeg and started it again at minute 30.
- **Fix:** start the pipeline at the requested segment when the client asks for `start_ms > 0` and is not a Chromecast.

### Bottleneck 5: the browser's capability detection was thrown away
- **Files:** [`web/src/api/deviceProfile.ts`](../../web/src/api/deviceProfile.ts) & [`web/src/components/Player.tsx`](../../web/src/components/Player.tsx).
- **Problem:** `detectBrowserCapabilities()` tests whether the browser handles HEVC, AV1, AC3 and EAC3 with `MediaSource.isTypeSupported()`, but `getPreferredProfile()` only returned a fixed name (`"chrome"`, `"firefox"` …).
  - Chrome without the HEVC extension still got HEVC → decoding error / black screen.
  - Machines with AC3/EAC3 support had the audio transcoded needlessly, since `chrome.toml` lacks AC3.
- **Fix:** send the detected capabilities in the backend's existing [`DeviceProfileOverlay`](../../crates/mbl-playback/src/profile.rs).

### Bottleneck 6: hls.js without performance flags
- **File:** [`web/src/components/Player.tsx`](../../web/src/components/Player.tsx).
- **Problem:** the default configuration had no fragment prefetching and no progressive fMP4 parsing.
- **Fix:**
  ```typescript
  const hls = new Hls({
    enableWorker: true,
    startFragPrefetch: true,       // fetch the first segment alongside the playlist
    progressive: true,             // parse fMP4 progressively while downloading
    maxBufferLength: 30,           // 30 s forward buffer
    maxMaxBufferLength: 60,
    backBufferLength: 30,          // 30 s back buffer for instant seeking back
    capLevelToPlayerSize: true,    // limit ABR to the player's real size
    testBandwidth: false,
    startPosition: startMs > 0 ? startMs / 1000 : -1,
    manifestLoadPolicy: hlsLoadPolicy(),
    playlistLoadPolicy: hlsLoadPolicy(),
    fragLoadPolicy: hlsLoadPolicy(),
  });
  ```

### Bottleneck 7: the Android client must detect AV1 support
- **File:** [`crates/mbl-playback/profiles/android-exoplayer.toml`](../../crates/mbl-playback/profiles/android-exoplayer.toml).
- **Action:** let the Android client add `av1` to both `directPlay` and `codecLimits` in its `DeviceProfileOverlay` after detecting the device. Android offers decoding from Android 10 but only requires it from Android 14. [Android's format documentation](https://developer.android.com/media/platform/supported-formats#video-formats)

---

## 4. Implementation plan

### Phase 1: fast start and buffering

- [x] Prefetching and progressive fragment loading in the web player. Forward buffer target 30 s, limit 60 s, back buffer 30 s. Keep the player's bandwidth test at start.
- [x] Stream whole Direct Play responses, byte ranges and HLS files with a 128 KiB buffer. Keep `no-store` for HLS files that can be replaced at the same URL.
- [x] Verify that the server picks Direct Play for AV1 when an Android client announces support. Device detection belongs to the Android client.
- [ ] Measure start time and memory use on a Pi 5.

### Phase 2: fewer disk reads while waiting for segments

- [x] Keep finished segments and FFmpeg's position in memory per video variant. Read the growing EVENT playlist asynchronously when its size changes. Use publication in the playlist as confirmation, also for the last segment, and check that the requested file still exists.
- [x] Reset the playlist state at every restart. Keep fragments confirmed before an ordinary seek target. After an encoder change, only fragments for the new encoder's init data count.
- [x] Use the same tracking for Cast preparation, and keep serving FFmpeg's real playlist with its timestamps.

### Phase 3: a dynamic `DeviceProfileOverlay` from the client

- [x] Detect HEVC, AV1, AC-3 and E-AC-3 separately for direct MP4, direct WebM and fMP4 via HLS. Use MSE probes for hls.js and file probes when the browser plays HLS natively.
- [x] Send the same `browserCodecs` in previews, local starts, quality and track changes. Cast uses the receiver's own profile.
- [x] Verify with API tests that reported AC-3 support gives Direct Play and that a profile without HEVC support picks H.264.
- [ ] Verify real playback in a Chrome installation with AC-3 support.

### Phase 4: start at the resume point for remuxes

- [x] Prepare the segment at the resume point for local HLS with copied video, limited to the known duration. Chromecast prepares segment zero so the receiver can read the start of the VOD list before seeking.
- [x] Verify real FFmpeg fragments at 00:43 for web and Cast: the web prepares segment 7 directly and Cast segment 0; both decode.
- [x] Measure resume on a Pi 5: on a synthetic 60-second clip the median over local HTTP until the init and target fragment arrived went from 468 to 219 ms over five attempts per build, and FFmpeg restarts from one to zero per attempt.
- [x] Verify physical Cast for the three synthetic clips on Bedroom TV: the user confirmed MP4/AAC via Direct Play, MKV/AAC via HLS, and MKV/E-AC-3 via HLS with AAC stereo.
