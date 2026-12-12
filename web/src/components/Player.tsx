import Hls from "hls.js";
import {
  createEffect,
  createResource,
  createSignal,
  For,
  lazy,
  on,
  onCleanup,
  onMount,
  Show,
  Suspense,
  untrack,
} from "solid-js";
import client from "../api/client";
import { getDeviceProfileInput } from "../api/deviceProfile";
import { findNextEpisode, type Episode as NextEpisode } from "../api/nextEpisode";
import type { components } from "../api/schema";
import type { PlayRequest } from "../context/PlayerContext";
import { useTheme } from "../context/ThemeContext";
import { lowerCap, StallWatch } from "../utils/autoQuality";
import { type BrowserLogDetails, browserLogs } from "../utils/browserLogs";
import { castManager } from "../utils/cast";
import { castDiagnostics } from "../utils/castDiagnostics";
import { type CastProfileSelection, SAFE_CAST_PROFILE } from "../utils/castProfile";
import {
  CROSSFADE_CHOICES,
  crossfadeSeconds,
  fadeIn,
  setCrossfadeSeconds,
  shouldCrossfade,
  startTail,
  stopTail,
  takeFadeIn,
} from "../utils/crossfade";
import { frameUrl } from "../utils/frameUrl";
import { createHlsRecovery, hlsLoadPolicy } from "../utils/hlsRecovery";
import { startLocalRemote } from "../utils/localRemote";
import {
  connectMediaSession,
  hasMediaSession,
  setMediaSessionInfo,
  setMediaSessionPosition,
} from "../utils/mediaSession";
import {
  createHlsErrorThrottle,
  hlsErrorDetails,
  mediaErrorDetails,
} from "../utils/playbackErrors";
import {
  countAutoplay,
  resetAutoplay,
  SLEEP_CHOICES,
  type SleepChoice,
  shouldAsk,
  sleepDeadline,
} from "../utils/sleepGuard";
import { subtitleSearchAvailable } from "../utils/subtitleSearch";
import { subtitleUrl } from "../utils/subtitleUrl";
import {
  driftAction,
  groupNotice,
  groupPositionMs,
  type WatchGroup,
  type WatchGroupRef,
  WatchTogether,
} from "../utils/syncPlay";
import { createTimedSignal } from "../utils/timedSignal";
import CastDiagnostics from "./CastDiagnostics";
import ClipMaker from "./ClipMaker";
import CompanionReactions from "./CompanionReactions";
import LyricsPanel from "./LyricsPanel";
import PlayerXRay from "./PlayerXRay";
import SubtitleOptions from "./SubtitleOptions";
import TrickplayPreview from "./TrickplayPreview";
import { AppIcon, Button } from "./ui";
import WatchTogetherBar from "./WatchTogetherBar";

const SubtitleSearch = lazy(() => import("./SubtitleSearch"));

type PlaybackResponse = components["schemas"]["PlaybackResponse"];
type PlaybackSubtitleTrack = components["schemas"]["PlaybackSubtitleTrack"];

function playbackFailureMessage(error: unknown, fallback: string): string {
  if (typeof error === "string") return error;
  if (error && typeof error === "object") {
    const problem = error as { error?: { message?: unknown }; detail?: unknown; message?: unknown };
    const message = problem.error?.message ?? problem.detail ?? problem.message;
    if (typeof message === "string") return message;
  }
  return fallback;
}

export interface PlayerProps {
  itemId: number;
  partId?: number;
  initialStartMs?: number;
  audioStreamIndex?: number;
  subtitleStreamIndex?: number | null;
  title?: string;
  subtitle?: string;
  onClose: () => void;
  onStopped?: () => void;
  autoplayNext?: boolean;
  onPlayNext?: (request: PlayRequest) => void;
  /** Keep the chosen speed under this key (an audiobook's) and start at it. */
  speedKey?: string;
  /** The album of this track, so tracks of one album follow without a crossfade. */
  albumId?: number;
  /** Next and previous titles in the play queue, if any. */
  queueNext?: () => PlayRequest | null;
  queuePrevious?: () => PlayRequest | null;
  queuePosition?: () => string | null;
  /** Moves the queue by `delta`; the player is replaced by the new title. */
  onQueueStep?: (delta: number) => boolean;
  /** Quality limit in bit/s chosen before playback; 0 or undefined is automatic. */
  maxBitrate?: number;
  /** Go straight to the Cast chooser instead of starting a local stream first. */
  castFirst?: boolean;
  /** Pause at this position (the end of a clip), in ms. */
  clipEndMs?: number;
  /** Watch in step with a group: play, pause and seek go through the group. */
  watchGroup?: WatchGroupRef;
}

type TvTrackRow = { kind: "audio" | "subtitle"; index: number; label: string; selected: boolean };

interface StreamLevelStats {
  resolution?: string;
  bitrate?: string;
  frameRate?: string;
  codecs?: string;
  bandwidth?: string;
  download?: string;
}

interface SourceFileStats {
  partId: number;
  video: string;
  audio: string;
  file: string;
}

const formatKbps = (kbps: number): string =>
  kbps >= 1000 ? `${(kbps / 1000).toFixed(1)} Mbit/s` : `${Math.round(kbps)} kbit/s`;

/** The quality level hls.js is playing, with its bitrate, frame rate and codecs. */
function hlsLevelStats(hls: Hls | null, fragKbps: number | null): StreamLevelStats | null {
  if (!hls) return null;
  const levels = hls.levels ?? [];
  const level = levels[hls.currentLevel] ?? levels[hls.loadLevel];
  const frameRate = level?.frameRate || Number(level?.attrs?.["FRAME-RATE"]) || 0;
  const bandwidth = hls.bandwidthEstimate;
  return {
    resolution: level?.width && level.height ? `${level.width}×${level.height}` : undefined,
    bitrate: level?.bitrate ? formatKbps(level.bitrate / 1000) : undefined,
    frameRate: frameRate ? `${frameRate.toFixed(frameRate % 1 ? 3 : 0)} fps` : undefined,
    codecs: [level?.videoCodec, level?.audioCodec].filter(Boolean).join(", ") || undefined,
    bandwidth:
      Number.isFinite(bandwidth) && bandwidth > 0 ? formatKbps(bandwidth / 1000) : undefined,
    download: fragKbps ? formatKbps(fragKbps) : undefined,
  };
}

type ItemVersion = components["schemas"]["Version"];

/** The file being played: codecs, size, HDR, overall bitrate. */
export function sourceFileStats(versions: ItemVersion[], partId: number): SourceFileStats | null {
  const version = versions.find((v) => v.parts.some((p) => p.id === partId));
  if (!version) return null;
  const part = version.parts.find((p) => p.id === partId);
  const video = [
    version.videoCodec,
    version.width && version.height ? `${version.width}×${version.height}` : "",
    version.hdr ?? "",
  ]
    .filter(Boolean)
    .join(" · ");
  const audio = [version.audioCodec, version.audioChannels ? `${version.audioChannels} ch` : ""]
    .filter(Boolean)
    .join(" · ");
  const file = [
    version.container,
    version.bitrate ? formatKbps(version.bitrate / 1000) : "",
    part?.size ? `${(part.size / 1_000_000_000).toFixed(2)} GB` : "",
  ]
    .filter(Boolean)
    .join(" · ");
  return { partId, video, audio, file };
}

export function Player(props: PlayerProps) {
  let videoRef: HTMLVideoElement | undefined;
  let playerContainerRef: HTMLDivElement | undefined;
  let hlsInstance: Hls | null = null;
  let hlsRecovery: ReturnType<typeof createHlsRecovery> | null = null;
  let localAutoplay = false;
  let lastAdvancingTime = 0;
  // Notices over the player clear themselves after a while (errors a little later).
  const [recoveryNotice, setRecoveryNotice] = createTimedSignal<string>("", 8000);
  const [retryingPlayback, setRetryingPlayback] = createSignal(false);
  const [failedPositionMs, setFailedPositionMs] = createSignal<number | null>(null);
  let progressInterval: number | null = null;
  let disposed = false;
  let stoppingSession: Promise<void> | null = null;
  let stoppedSession: string | null = null;
  let requestedStartMs = 0;
  let confirmedSessionId: string | null = null;
  let localBuffering = true;
  let reportingProgress = false;
  let progressAbort: AbortController | null = null;
  const [sessionExpired, setSessionExpired] = createSignal(false);
  const pendingStarts = new Set<AbortController>();
  let hideControlsTimer: number | null = null;

  // WebAudio nodes for Night Mode / Smart Dialogue Boost
  let audioCtx: AudioContext | null = null;
  let audioSource: MediaElementAudioSourceNode | null = null;
  let dialogueBoostFilter: BiquadFilterNode | null = null;
  let compressorNode: DynamicsCompressorNode | null = null;

  const theme = useTheme();
  const { subtitleStyle, nightMode, setNightMode, audioOffsetMs, setAudioOffsetMs } = theme;
  const updateSubtitleStyle = (patch: Partial<ReturnType<typeof subtitleStyle>>) =>
    theme.setSubtitleStyle?.({ ...subtitleStyle(), ...patch });
  const [audioSyncMs, setAudioSyncMs] = createSignal(
    Math.min(10000, Math.max(-10000, audioOffsetMs?.() ?? 0)),
  );
  const [previewTime, setPreviewTime] = createSignal<number | null>(null);
  const [selectedAudioIndex, setSelectedAudioIndex] = createSignal<number | undefined>(
    props.audioStreamIndex,
  );
  const [quality, setQuality] = createSignal(props.maxBitrate ?? 0);
  /** In automatic quality: the limit chosen after playback kept stalling (0 = none). */
  const [autoCap, setAutoCap] = createSignal(0);
  const effectiveQuality = () => quality() || autoCap();
  const stallWatch = new StallWatch();
  const [minimized, setMinimized] = createSignal(false);
  let castPlayRequestedAt = 0;
  const [adaptiveLevels, setAdaptiveLevels] = createSignal(0);
  const [changingQuality, setChangingQuality] = createSignal(false);
  const [controlNotice, setControlNotice] = createTimedSignal<string>("", 8000);

  const [mediaItemId, setMediaItemId] = createSignal(props.itemId);
  const [mediaTitle, setMediaTitle] = createSignal(props.title);
  const [mediaPartId, setMediaPartId] = createSignal(props.partId);
  const [castStatus, setCastStatus] = createTimedSignal<string | null>(null, 12000);
  const [nextEpisode, setNextEpisode] = createSignal<NextEpisode | null>(null);
  const [nextError, setNextError] = createTimedSignal<string>("", 12000);
  const [ended, setEnded] = createSignal(false);
  const [startingNext, setStartingNext] = createSignal(false);
  const [autoplayNext, setAutoplayNext] = createSignal(props.autoplayNext ?? false);
  const [receiverFinish, setReceiverFinish] = createSignal<{
    loadId: number;
    itemId: number | null;
  } | null>(null);
  const [castProfile, setCastProfile] = createSignal<CastProfileSelection | null>(null);
  const [receiverAutoplaySupported, setReceiverAutoplaySupported] = createSignal(false);
  const [receiverShowsComments, setReceiverShowsComments] = createSignal(false);
  let lastFinishedLoad = -1;
  let lastAutoplayLoad = -1;
  let nextVersion = 0;
  let nextAbort: AbortController | null = null;
  const loadNext = async (id: number) => {
    nextAbort?.abort();
    nextAbort = new AbortController();
    const version = ++nextVersion;
    setNextEpisode(null);
    setNextError("");
    try {
      const episode = await findNextEpisode(id, nextAbort.signal);
      if (!disposed && version === nextVersion) setNextEpisode(episode);
    } catch {
      if (!disposed && version === nextVersion) setNextError("Could not load next episode.");
    }
  };
  createEffect(() => {
    const id = mediaItemId();
    if (props.onPlayNext) {
      setEnded(false);
      void loadNext(id);
    }
  });
  const [playbackData, setPlaybackData] = createSignal<PlaybackResponse | null>(null);
  const isAudioOnly = () => playbackData()?.hasVideo === false;
  const [loading, setLoading] = createSignal(true);
  const [error, setError] = createSignal<string | null>(null);
  const [isPlaying, setIsPlaying] = createSignal(false);
  const [currentTime, setCurrentTime] = createSignal(0);
  const [duration, setDuration] = createSignal(0);
  const [volume, setVolume] = createSignal(1);
  const [isMuted, setIsMuted] = createSignal(false);
  const [showControls, setShowControls] = createSignal(true);
  const [chatOpen, setChatOpen] = createSignal(false);
  const [showResumePrompt, setShowResumePrompt] = createSignal(false);
  const [selectedSubtitleIndex, setSelectedSubtitleIndex] = createSignal<number>(
    props.subtitleStreamIndex ?? -1,
  );
  const [showSubtitlesMenu, setShowSubtitlesMenu] = createSignal(false);
  const [showSubtitleSettings, setShowSubtitleSettings] = createSignal(false);
  // On phones the track, quality and sync controls sit behind one button.
  const [showSettingsSheet, setShowSettingsSheet] = createSignal(false);
  const [subtitlesAvailable] = createResource(subtitleSearchAvailable);
  const [findingSubtitles, setFindingSubtitles] = createSignal(false);
  const [showSpeedMenu, setShowSpeedMenu] = createSignal(false);
  // Crossfade into the next track of the queue (music played as files only).
  const [crossfade, setCrossfade] = createSignal(crossfadeSeconds());
  let crossfading = false;
  let fadingIn = false;
  let stopFadeIn: (() => void) | null = null;
  onCleanup(() => stopFadeIn?.());
  const maybeCrossfade = (video: HTMLMediaElement) => {
    if (crossfading || isCasting() || inGroup() || !isAudioOnly() || video.paused) return;
    const seconds = crossfade();
    const remaining = video.duration - video.currentTime;
    if (!Number.isFinite(remaining) || remaining > seconds) return;
    const next = props.queueNext?.();
    if (
      !shouldCrossfade(
        seconds,
        { itemId: props.itemId, albumId: props.albumId },
        next,
        video.duration,
      )
    )
      return;
    crossfading = true;
    autoAdvance(() => {
      void startTail(video, Math.max(1, remaining)).then((ok) => {
        if (ok) void stepQueue(1);
        else crossfading = false;
      });
    });
  };
  const SPEEDS = [0.5, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
  const savedSpeed = (() => {
    if (!props.speedKey) return 1;
    try {
      const value = Number(localStorage.getItem(`mbl.speed.${props.speedKey}`));
      return SPEEDS.includes(value) ? value : 1;
    } catch {
      return 1;
    }
  })();
  const [playbackRate, setPlaybackRate] = createSignal(savedSpeed);
  const [showStats, setShowStats] = createSignal(false);
  // X-Ray, clips and the sleep guard.
  const [showXRay, setShowXRay] = createSignal(false);
  const [showClip, setShowClip] = createSignal(false);
  const [sleepChoice, setSleepChoice] = createSignal<SleepChoice>(0);
  const [sleepAt, setSleepAt] = createSignal<number | null>(null);
  const [askStill, setAskStill] = createSignal<"autoplay" | "timer" | null>(null);
  let clipEnded = false;
  const sleepTimer = window.setInterval(() => {
    const at = sleepAt();
    if (at !== null && Date.now() >= at) {
      setSleepAt(null);
      setSleepChoice(0);
      videoRef?.pause();
      setAskStill("timer");
    }
  }, 5000);
  onCleanup(() => window.clearInterval(sleepTimer));
  const chooseSleep = (choice: SleepChoice) => {
    setSleepChoice(choice);
    setSleepAt(sleepDeadline(choice, Date.now()));
  };
  /** Starts the next title on its own, unless the sleep guard says to ask first. */
  const autoAdvance = (start: () => void) => {
    if (sleepChoice() === -1) {
      setSleepChoice(0);
      void stopPlayback();
      return;
    }
    if (shouldAsk()) {
      setAskStill("autoplay");
      pendingAdvance = start;
      return;
    }
    countAutoplay();
    start();
  };
  let pendingAdvance: (() => void) | null = null;
  const [droppedFrames, setDroppedFrames] = createSignal<number | null>(null);
  const [bufferAheadSecs, setBufferAheadSecs] = createSignal<number | null>(null);
  const [videoSize, setVideoSize] = createSignal("Not measured");
  // Measured once a second while the statistics are open.
  const [renderedFps, setRenderedFps] = createSignal<number | null>(null);
  const [decodedFrames, setDecodedFrames] = createSignal<number | null>(null);
  const [streamLevel, setStreamLevel] = createSignal<StreamLevelStats | null>(null);
  const [sourceFile, setSourceFile] = createSignal<SourceFileStats | null>(null);
  let lastFrameSample: { frames: number; at: number } | null = null;
  let lastFragKbps: number | null = null;
  const [diagnostics, setDiagnostics] = createSignal<
    components["schemas"]["PlaybackDiagnostics"] | null
  >(null);
  const [diagnosticsError, setDiagnosticsError] = createTimedSignal<string>("", 12000);

  // Chromecast & Remote Playback state (M12)
  const [isCasting, setIsCasting] = createSignal(false);
  // Keep the receiver's subtitle appearance in step with the browser setting.
  createEffect(
    on(
      subtitleStyle,
      (style) => {
        if (isCasting()) void castManager.setTextStyle(style);
      },
      { defer: true },
    ),
  );
  const [castDevice, setCastDevice] = createSignal<string | null>(null);
  const [isCastAvailable, setIsCastAvailable] = createSignal(false);
  const [castConnecting, setCastConnecting] = createSignal(false);

  createEffect(() => {
    const finish = receiverFinish();
    const next = nextEpisode();
    const enabled = autoplayNext();
    const busy = castConnecting();
    if (!isCasting() || !receiverAutoplaySupported() || !finish || finish.itemId !== mediaItemId())
      return;
    setEnded(true);
    setShowControls(true);
    if (lastFinishedLoad !== finish.loadId) {
      lastFinishedLoad = finish.loadId;
      void stopPlayback();
    }
    if (enabled && next && !busy && lastAutoplayLoad !== finish.loadId) {
      lastAutoplayLoad = finish.loadId;
      queueMicrotask(() => {
        if (!disposed && isCasting() && autoplayNext() && mediaItemId() === finish.itemId)
          void playNextEpisode();
      });
    }
  });

  const collectLocalStats = () => {
    if (!videoRef || disposed || isCasting()) return;
    const quality = videoRef.getVideoPlaybackQuality?.();
    setDroppedFrames(quality?.droppedVideoFrames ?? null);
    const frames = quality?.totalVideoFrames ?? null;
    setDecodedFrames(frames);
    const now = performance.now();
    if (frames !== null && lastFrameSample && now > lastFrameSample.at && !videoRef.paused) {
      setRenderedFps(((frames - lastFrameSample.frames) * 1000) / (now - lastFrameSample.at));
    } else if (videoRef.paused) {
      setRenderedFps(null);
    }
    lastFrameSample = frames === null ? null : { frames, at: now };
    setStreamLevel(hlsLevelStats(hlsInstance, lastFragKbps));
    setVideoSize(
      videoRef.videoWidth && videoRef.videoHeight
        ? `${videoRef.videoWidth}x${videoRef.videoHeight}`
        : "Not measured",
    );
    let end = videoRef.currentTime;
    for (let index = 0; index < videoRef.buffered.length; index++) {
      if (
        videoRef.buffered.start(index) <= videoRef.currentTime &&
        videoRef.buffered.end(index) >= videoRef.currentTime
      )
        end = videoRef.buffered.end(index);
    }
    setBufferAheadSecs(Math.max(0, Math.round(end - videoRef.currentTime)));
  };
  createEffect(() => {
    const id = playbackData()?.sessionId;
    const enabled = showStats();
    if (enabled && !isCasting()) collectLocalStats();
    setDiagnostics(null);
    setDiagnosticsError("");
    if (!enabled || !id) return;
    const abort = new AbortController();
    let closed = false,
      busy = false;
    const refresh = async () => {
      if (busy || closed) return;
      busy = true;
      try {
        const result = await client.GET("/api/v1/playback/{session}/diagnostics", {
          params: { path: { session: id } },
          signal: abort.signal,
        });
        if (closed) return;
        if (result.error || !result.data)
          throw new Error("Server diagnostics unavailable. Retrying while statistics are open.");
        setDiagnostics(result.data);
        setDiagnosticsError("");
      } catch (reason) {
        if (!closed) {
          setDiagnostics(null);
          setDiagnosticsError(
            reason instanceof Error ? reason.message : "Server diagnostics unavailable.",
          );
        }
      } finally {
        busy = false;
      }
    };
    void refresh();
    let ticks = 0;
    const timer = window.setInterval(() => {
      collectLocalStats();
      ticks += 1;
      if (ticks % 5 === 0) void refresh();
    }, 1000);
    onCleanup(() => {
      closed = true;
      abort.abort();
      window.clearInterval(timer);
      lastFrameSample = null;
    });
  });

  createEffect(() => {
    const data = playbackData();
    if (!showStats() || !data) return;
    if (sourceFile()?.partId === data.partId) return;
    let cancelled = false;
    onCleanup(() => {
      cancelled = true;
    });
    void client
      .GET("/api/v1/items/{id}", { params: { path: { id: data.itemId } } })
      .then((res) => {
        if (cancelled || !res.data) return;
        setSourceFile(sourceFileStats(res.data.versions, data.partId));
      })
      .catch(() => {});
  });

  const formatTime = (secs: number) => {
    if (!Number.isFinite(secs) || secs < 0) return "00:00";
    const h = Math.floor(secs / 3600);
    const m = Math.floor((secs % 3600) / 60);
    const s = Math.floor(secs % 60);
    if (h > 0) {
      return `${h}:${m < 10 ? `0${m}` : m}:${s < 10 ? `0${s}` : s}`;
    }
    return `${m < 10 ? `0${m}` : m}:${s < 10 ? `0${s}` : s}`;
  };

  const resetHideControlsTimer = () => {
    setShowControls(true);
    if (hideControlsTimer) clearTimeout(hideControlsTimer);
    hideControlsTimer = window.setTimeout(() => {
      if (isPlaying() && !showStats()) {
        setShowControls(false);
        setShowSubtitlesMenu(false);
        setShowSpeedMenu(false);
      }
    }, 3500);
  };

  // WebAudio setup for Night Mode
  const initWebAudio = () => {
    if (!videoRef || audioCtx) return;
    try {
      const AudioCtxClass =
        window.AudioContext ||
        (window as Window & { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
      if (!AudioCtxClass) return;
      audioCtx = new AudioCtxClass();

      // Center vocal boost peaking filter (~2 kHz, +6 dB)
      dialogueBoostFilter = audioCtx.createBiquadFilter();
      dialogueBoostFilter.type = "peaking";
      dialogueBoostFilter.frequency.value = 2000;
      dialogueBoostFilter.Q.value = 1.4;
      dialogueBoostFilter.gain.value = 6;

      // Dynamics compressor to tame sudden explosions and lift whisper dialogue
      compressorNode = audioCtx.createDynamicsCompressor();
      compressorNode.threshold.value = -24;
      compressorNode.knee.value = 30;
      compressorNode.ratio.value = 12;
      compressorNode.attack.value = 0.003;
      compressorNode.release.value = 0.25;

      audioSource = audioCtx.createMediaElementSource(videoRef);
      connectAudioNodes();
    } catch {
      if (!audioSource) {
        void audioCtx?.close().catch(() => {});
        audioCtx = null;
      }
      // Browser WebAudio policy or already connected
    }
  };

  const connectAudioNodes = () => {
    if (!audioCtx || !audioSource) return;
    audioSource.disconnect();
    if (dialogueBoostFilter) dialogueBoostFilter.disconnect();
    if (compressorNode) compressorNode.disconnect();
    const output = audioCtx.destination;

    if (nightMode() && dialogueBoostFilter && compressorNode) {
      audioSource.connect(dialogueBoostFilter);
      dialogueBoostFilter.connect(compressorNode);
      compressorNode.connect(output);
    } else {
      audioSource.connect(output);
    }
  };

  const toggleNightMode = () => {
    if (isCasting()) return;
    initWebAudio();
    if (audioCtx && audioCtx.state === "suspended") {
      audioCtx.resume();
    }
    const next = !nightMode();
    setNightMode(next);
    connectAudioNodes();
  };

  const negotiatePlayback = async (body: components["schemas"]["PlaybackRequest"]) => {
    if (body.startMs != null && !Number.isFinite(body.startMs)) {
      throw new Error("Invalid playback start position.");
    }
    const startMs = body.startMs == null ? body.startMs : Math.max(0, Math.floor(body.startMs));
    const abort = new AbortController();
    pendingStarts.add(abort);
    try {
      castDiagnostics.record("server.negotiate", {
        itemId: body.itemId,
        profile: typeof body.profile === "string" ? body.profile : body.profile?.name,
        startMs,
        maxBitrate: body.maxBitrate,
        audioStreamIndex: body.audioStreamIndex,
        audioOffsetMs: body.audioOffsetMs,
        subtitleStreamIndex: body.subtitleStreamIndex,
      });
      const result = await client.POST("/api/v1/playback", {
        body: { ...body, startMs, waitForReady: true },
        signal: abort.signal,
      });
      castDiagnostics.record("server.response", {
        status: result.response?.status,
        generatedTimeline: result.data?.hlsGeneratedTimeline,
        method: result.data?.method,
        startMs: result.data?.startMs,
        burnedSubtitleStreamIndex: result.data?.burnedSubtitleStreamIndex,
        url: result.data?.url,
      });
      return result;
    } catch (error) {
      if (!abort.signal.aborted && error instanceof TypeError) {
        castDiagnostics.record("server.request_failed", { kind: "fetch" });
        throw new Error(
          "Could not reach the server to start playback. Check the connection and retry playback.",
        );
      }
      throw error;
    } finally {
      pendingStarts.delete(abort);
    }
  };

  const changeAudioSync = async (milliseconds: number) => {
    if (!Number.isInteger(milliseconds) || Math.abs(milliseconds) > 10000) return;
    if (isCasting()) {
      if (!receiverAutoplaySupported()) return;
      const success = await startReceiverPlayback(
        mediaItemId(),
        currentTime() * 1000,
        isPlaying(),
        selectedAudioIndex(),
        selectedSubtitleIndex() >= 0 ? selectedSubtitleIndex() : null,
        milliseconds,
        true,
      );
      if (success) setAudioOffsetMs?.(audioSyncMs());
    } else {
      await changeQuality(effectiveQuality(), milliseconds);
    }
  };

  const changeQuality = async (
    maxBitrate: number,
    offset = audioSyncMs(),
    audioIndex = selectedAudioIndex(),
    subtitle = selectedSubtitleIndex(),
    retryPositionMs?: number,
  ) => {
    const previous = playbackData();
    if (!previous || loading() || changingQuality() || castConnecting()) return false;
    if (isCasting()) {
      if (!receiverAutoplaySupported()) return false;
      return startReceiverPlayback(
        mediaItemId(),
        Math.floor(currentTime() * 1000),
        isPlaying(),
        audioIndex,
        subtitle < 0 ? null : subtitle,
        offset,
        true,
        maxBitrate,
      );
    }
    setChangingQuality(true);
    setControlNotice("");
    const position =
      retryPositionMs ??
      failedPositionMs() ??
      Math.floor((videoRef?.currentTime ?? currentTime()) * 1000);
    try {
      if (failedPositionMs() !== null) {
        await stopPlayback();
        if (disposed) return false;
      }
      const result = await negotiatePlayback({
        itemId: mediaItemId(),
        partId: mediaPartId(),
        profile: getDeviceProfileInput(),
        startMs: position,
        maxBitrate: maxBitrate || undefined,
        audioOffsetMs: offset,
        audioStreamIndex: audioIndex,
        subtitleStreamIndex: subtitle >= 0 ? subtitle : undefined,
      });
      if (disposed) {
        if (result.data) void stopSession(result.data.sessionId, result.data.startMs);
        return false;
      }
      if (result.error || !result.data)
        throw new Error(
          `${playbackFailureMessage(result.error, "Playback adjustment failed.")} Previous settings are still selected.`,
        );
      const commitPosition =
        retryPositionMs ??
        failedPositionMs() ??
        Math.floor((videoRef?.currentTime ?? currentTime()) * 1000);
      setError(null);
      setPlaybackData(result.data);
      setMediaPartId(result.data.partId);
      if (!(quality() === 0 && maxBitrate === autoCap())) setQuality(maxBitrate);
      setSelectedAudioIndex(
        result.data.audioStreamIndex !== undefined
          ? (result.data.audioStreamIndex ?? undefined)
          : audioIndex,
      );
      setAudioSyncMs(result.data.audioOffsetMs ?? offset);
      setAudioOffsetMs?.(result.data.audioOffsetMs ?? offset);
      const previousReleased = stoppedSession === previous.sessionId;
      const previousStop = previousReleased ? stoppingSession : null;
      initPlayer(result.data, commitPosition, isPlaying(), subtitle < 0 ? null : subtitle);
      setSelectedSubtitleIndex(subtitle);
      if (previousReleased) await previousStop;
      else await stopSession(previous.sessionId, commitPosition);
      return true;
    } catch (reason) {
      if (!disposed)
        setControlNotice(reason instanceof Error ? reason.message : "Playback adjustment failed.");
      return false;
    } finally {
      if (!disposed) setChangingQuality(false);
    }
  };

  // The last hls.js error goes with a failure report, so a decode stop names the fragment it hit.
  let lastHlsError: BrowserLogDetails | null = null;
  const failLocalPlayback = (message: string, expired = false) => {
    if (disposed || ended() || error()) return;
    browserLogs.record(expired ? "warn" : "error", "playback", message, {
      itemId: mediaItemId(),
      ...(playbackData()?.method ? { method: String(playbackData()?.method) } : {}),
      ...mediaErrorDetails(videoRef),
      ...(lastHlsError ?? {}),
    });
    const seconds = videoRef?.currentTime;
    setFailedPositionMs(
      Math.floor(
        (typeof seconds === "number" && Number.isFinite(seconds) && seconds > 0
          ? seconds
          : Math.max(currentTime(), lastAdvancingTime)) * 1000,
      ),
    );
    setSessionExpired(expired);
    hlsRecovery?.dispose();
    hlsInstance?.stopLoad();
    setError(message);
    setLoading(false);
    localAutoplay = false;
    videoRef?.pause();
    setIsPlaying(false);
    // Release failed transcoding capacity before a manual replacement, including on Pi's one-slot limit.
    void stopPlayback();
  };

  const expirePlayback = () => {
    if (disposed || ended() || sessionExpired()) return;
    if (!isCasting()) {
      failLocalPlayback(
        "Playback session expired. Resume to prepare a new stream at this position.",
        true,
      );
    } else {
      setSessionExpired(true);
      setCastStatus("Playback session expired. Disconnect and reconnect the receiver to resume.");
    }
  };

  const localProgressState = (): "playing" | "paused" | "buffering" => {
    if (confirmedSessionId !== playbackData()?.sessionId) return "buffering";
    return !isPlaying() ? "paused" : localBuffering ? "buffering" : "playing";
  };

  const reportProgress = async (state: "playing" | "paused" | "buffering") => {
    const data = playbackData();
    const vid = videoRef;
    if (
      !data ||
      !vid ||
      disposed ||
      ended() ||
      error() ||
      sessionExpired() ||
      reportingProgress ||
      stoppedSession === data.sessionId
    )
      return;

    const casting = isCasting();
    const positionMs = Math.floor((casting ? currentTime() : vid.currentTime) * 1000);
    reportingProgress = true;
    const abort = new AbortController();
    progressAbort = abort;
    const timeout = window.setTimeout(() => abort.abort(), 10000);
    abort.signal.addEventListener("abort", () => window.clearTimeout(timeout), { once: true });
    try {
      const result = await client.POST("/api/v1/playback/{session}/progress", {
        signal: abort.signal,
        params: { path: { session: data.sessionId } },
        body: {
          positionMs,
          state,
          subtitleStreamIndex: selectedSubtitleIndex() >= 0 ? selectedSubtitleIndex() : null,
        },
      });
      if (casting && (state === "paused" || !result.response.ok))
        castDiagnostics.record("server.progress", {
          state,
          positionMs,
          status: result.response.status,
        });
      if (
        !disposed &&
        playbackData()?.sessionId === data.sessionId &&
        stoppedSession !== data.sessionId &&
        (result.response.status === 404 || result.response.status === 410)
      )
        expirePlayback();
    } catch {
      if (casting)
        castDiagnostics.record("server.progress_failed", {
          state,
          positionMs,
          timedOut: abort.signal.aborted,
        });
    } finally {
      window.clearTimeout(timeout);
      if (progressAbort === abort) progressAbort = null;
      reportingProgress = false;
    }
  };

  const recordLocalCastState = (stage: string) => {
    if (!videoRef) return;
    castDiagnostics.record(stage, {
      casting: isCasting(),
      connecting: castConnecting(),
      paused: videoRef.paused,
      ended: videoRef.ended,
      position: videoRef.currentTime,
      readyState: videoRef.readyState,
      muted: videoRef.muted,
    });
  };

  // Native Remote Playback uses this element as its receiver transport. Only
  // Google Cast has a separate source, which must never keep playing locally.
  const rejectLocalCastPlayback = () => {
    if ((isCasting() || castConnecting()) && castManager.getState().supportsAutoplayNext === true) {
      recordLocalCastState("local.play-blocked");
      videoRef?.pause();
      return true;
    }
    return false;
  };

  const heartbeat = () => {
    if (isCasting() || castConnecting()) recordLocalCastState("local.heartbeat");
    if (disposed || ended() || error() || sessionExpired()) return;
    if (isCasting()) {
      const state = castManager.getState().playerState;
      void reportProgress(
        state === "playing" ? "playing" : state === "buffering" ? "buffering" : "paused",
      );
    } else {
      void reportProgress(localProgressState());
      if (isPlaying()) collectLocalStats();
    }
  };

  const stopSession = async (sessionId: string, positionMs: number) => {
    const abort = new AbortController();
    const timeout = window.setTimeout(() => abort.abort(), 10000);
    try {
      await client.POST("/api/v1/playback/{session}/stop", {
        signal: abort.signal,
        params: { path: { session: sessionId } },
        body: { positionMs },
      });
    } catch {
    } finally {
      window.clearTimeout(timeout);
    }
  };

  const stopPlayback = async () => {
    const data = playbackData();
    if (!data) return;
    if (stoppedSession === data.sessionId) {
      await stoppingSession;
      return;
    }
    stoppedSession = data.sessionId;
    stoppingSession = stopSession(
      data.sessionId,
      failedPositionMs() ??
        Math.floor((isCasting() ? currentTime() : (videoRef?.currentTime ?? 0)) * 1000),
    );
    await stoppingSession;
  };

  const retryPlayback = async () => {
    if (retryingPlayback() || changingQuality() || loading() || isCasting() || castConnecting())
      return;
    setRetryingPlayback(true);
    try {
      const data = playbackData();
      if (!data) {
        await startPlaybackSession(requestedStartMs);
        return;
      }
      const position = failedPositionMs() ?? Math.floor(currentTime() * 1000);
      await stopPlayback();
      if (disposed || playbackData()?.sessionId !== data.sessionId) return;
      if (
        await changeQuality(
          effectiveQuality(),
          audioSyncMs(),
          selectedAudioIndex(),
          selectedSubtitleIndex(),
          position,
        )
      ) {
        if (!error()) setControlNotice("Stream prepared. Press Play to continue.");
      }
    } finally {
      if (!disposed) setRetryingPlayback(false);
    }
  };

  const startPlaybackSession = async (startMs = 0, offset = audioSyncMs(), autoplay = true) => {
    requestedStartMs = startMs;
    setLoading(true);
    setError(null);

    try {
      const { data, error: err } = await negotiatePlayback({
        itemId: mediaItemId(),
        partId: mediaPartId(),
        profile: getDeviceProfileInput(),
        startMs,
        maxBitrate: effectiveQuality() || undefined,
        audioOffsetMs: offset,
        audioStreamIndex: selectedAudioIndex(),
        subtitleStreamIndex: props.subtitleStreamIndex ?? undefined,
      });

      if (disposed) {
        if (data) void stopSession(data.sessionId, data.startMs);
        return false;
      }
      if (err || !data) {
        setError(playbackFailureMessage(err, "Failed to start playback session"));
        setLoading(false);
        return false;
      }

      setPlaybackData(data as PlaybackResponse);
      setMediaPartId(data.partId);
      setAudioSyncMs(data.audioOffsetMs ?? offset);
      setSelectedAudioIndex(
        data.audioStreamIndex !== undefined
          ? (data.audioStreamIndex ?? undefined)
          : selectedAudioIndex(),
      );
      initPlayer(data as PlaybackResponse, data.startMs, autoplay, props.subtitleStreamIndex);
      return true;
    } catch (e) {
      if (disposed) return false;
      setError(e instanceof Error ? e.message : "Playback initiation failed");
      setLoading(false);
      return false;
    }
  };

  const initPlayer = (
    data: PlaybackResponse,
    startMs: number,
    autoplay = true,
    subtitleSelection?: number | null,
  ) => {
    stallWatch.reset();
    const vid = videoRef;
    if (!vid) return;

    hlsRecovery?.dispose();
    hlsRecovery = null;
    if (hlsInstance) {
      hlsInstance.destroy();
      hlsInstance = null;
    }

    confirmedSessionId = null;
    localBuffering = true;
    localAutoplay = autoplay;
    lastAdvancingTime = startMs / 1000;
    setFailedPositionMs(null);
    setSessionExpired(false);
    const streamUrl = data.url;
    const isHls = new URL(streamUrl, window.location.href).pathname.endsWith(".m3u8");
    setAdaptiveLevels(0);

    if (isHls && Hls.isSupported()) {
      const hls = new Hls({
        enableWorker: true,
        capLevelToPlayerSize: true,
        capLevelOnFPSDrop: true,
        startFragPrefetch: true,
        progressive: true,
        maxBufferLength: 30,
        maxMaxBufferLength: 60,
        backBufferLength: 30,
        startPosition: startMs > 0 ? startMs / 1000 : -1,
        manifestLoadPolicy: hlsLoadPolicy(),
        playlistLoadPolicy: hlsLoadPolicy(),
        fragLoadPolicy: hlsLoadPolicy(),
      });
      const active = () =>
        !disposed &&
        hlsInstance === hls &&
        playbackData()?.sessionId === data.sessionId &&
        !isCasting();
      const recovery = createHlsRecovery({
        active,
        stop: () => hls.stopLoad(),
        notice: setRecoveryNotice,
        retry: (reloadManifest) => {
          const position = Math.max(
            0,
            vid.readyState > 0 ? vid.currentTime : currentTime() || startMs / 1000,
          );
          // PlaylistLoader.startLoad is a no-op: a failed master needs loadSource again.
          if (reloadManifest) {
            hls.config.startPosition = position;
            hls.loadSource(streamUrl);
          }
          if (active() && !error()) hls.startLoad(position);
        },
        fail: (reason) => {
          if (reason === "expired") return expirePlayback();
          const message =
            reason === "access"
              ? "Access to this stream was denied. Sign in again or retry playback."
              : reason === "media"
                ? "The stream could not be decoded. Retry playback or choose another quality."
                : reason === "unsupported"
                  ? "This stream could not be played. Retry playback or choose another quality."
                  : "The stream could not be loaded. Check the connection and retry playback.";
          failLocalPlayback(message);
        },
      });
      hlsInstance = hls;
      hlsRecovery = recovery;
      // Register before loading: loaders and attach validation may emit errors synchronously.
      hls.on(Hls.Events.MANIFEST_PARSED, (_event, manifest) => {
        if (!active() || error()) return;
        setAdaptiveLevels(manifest?.levels.length ?? 0);
        setLoading(false);
        if (localAutoplay && !castConnecting()) vid.play().catch(() => {});
      });
      lastHlsError = null;
      const logHlsError = createHlsErrorThrottle();
      hls.on(Hls.Events.ERROR, (_event, data) => {
        if (active()) {
          const details = hlsErrorDetails(data);
          lastHlsError = details;
          if (logHlsError(data)) {
            browserLogs.record(data.fatal ? "error" : "warn", "hls", String(data.details), {
              itemId: mediaItemId(),
              ...details,
              ...mediaErrorDetails(vid),
            });
          }
        }
        recovery.error(data);
      });
      hls.on(Hls.Events.FRAG_BUFFERED, () => {
        if (active()) recovery.progress();
      });
      hls.on(Hls.Events.FRAG_LOADED, (_event, loaded) => {
        const stats = loaded.frag.stats;
        const ms = stats.loading.end - stats.loading.start;
        if (ms > 0 && stats.loaded > 0) lastFragKbps = (stats.loaded * 8) / ms;
      });
      hls.loadSource(streamUrl);
      if (!error()) hls.attachMedia(vid);
    } else {
      vid.src = streamUrl;
      if (startMs > 0) {
        vid.currentTime = startMs / 1000;
      }
      setLoading(false);
      if (autoplay) vid.play().catch(() => {});
    }

    const selectedSub = data.burnedSubtitleStreamIndex ?? subtitleSelection;
    const defaultSub = data.subtitles.find((s) => s.isDefault);
    setSelectedSubtitleIndex(selectedSub === null ? -1 : (selectedSub ?? defaultSub?.index ?? -1));
  };

  onMount(() => {
    const initialStart = props.initialStartMs ?? 0;
    if (props.castFirst) {
      // No local stream is started, so the server transcodes once, for the receiver.
      setLoading(false);
      void startReceiverPlayback(
        props.itemId,
        initialStart,
        true,
        props.audioStreamIndex,
        props.subtitleStreamIndex,
      ).then((casting) => {
        if (!casting && !disposed && !isCasting() && !playbackData())
          void startPlaybackSession(initialStart);
      });
    } else if (initialStart > 10000) {
      setShowResumePrompt(true);
    } else {
      startPlaybackSession(initialStart);
    }
    // Browser Back keeps playback running in the mini player while the page behind changes.
    const onPopState = () => setMinimized(true);
    window.addEventListener("popstate", onPopState);
    onCleanup(() => window.removeEventListener("popstate", onPopState));

    progressInterval = window.setInterval(heartbeat, 5000);
    const onVisible = () => {
      if (document.visibilityState === "visible") heartbeat();
    };
    document.addEventListener("visibilitychange", onVisible);

    const handleKeyDown = (e: KeyboardEvent) => {
      const vid = videoRef;
      if (!vid || minimized()) return;
      if (
        e.key !== "Escape" &&
        e.target instanceof HTMLElement &&
        e.target.closest("input, select, textarea, button, a, [contenteditable='true']")
      )
        return;

      resetHideControlsTimer();
      if (tvTrackKey(e)) return;

      switch (e.key) {
        case " ":
        case "k":
          e.preventDefault();
          togglePlay();
          break;
        case "ArrowLeft":
        case "j":
          e.preventDefault();
          seekTo(Math.max(0, currentTime() - 10));
          break;
        case "ArrowRight":
        case "l":
          e.preventDefault();
          seekTo(Math.min(duration() || 0, currentTime() + 10));
          break;
        case "ArrowUp":
          e.preventDefault();
          setPlaybackVolume(Math.min(1, volume() + 0.1));
          break;
        case "ArrowDown":
          e.preventDefault();
          setPlaybackVolume(Math.max(0, volume() - 0.1));
          break;
        case "m":
          e.preventDefault();
          toggleMute();
          break;
        case "f":
          e.preventDefault();
          toggleFullscreen();
          break;
        case "s":
          e.preventDefault();
          setShowStats((prev) => !prev);
          break;
        case "n":
          e.preventDefault();
          toggleNightMode();
          break;
        case "Escape":
          e.preventDefault();
          handleClose();
          break;
      }
    };

    window.addEventListener("keydown", handleKeyDown);

    // Subscribe to CastManager updates (M12)
    const unsubscribeCommands = castManager.setCommandHandler(async (command) => {
      if (command.action === "play" && command.params?.itemId) {
        await startReceiverPlayback(command.params.itemId, command.params.startMs ?? 0, true);
      } else if (command.action === "setTracks") {
        await startReceiverPlayback(
          mediaItemId(),
          currentTime() * 1000,
          isPlaying(),
          command.params?.audioStreamIndex ?? selectedAudioIndex(),
          command.params?.subtitleStreamIndex !== undefined
            ? command.params.subtitleStreamIndex
            : selectedSubtitleIndex() < 0
              ? null
              : selectedSubtitleIndex(),
          audioSyncMs(),
          true,
        );
      } else if (command.action === "seek" && typeof command.params?.positionMs === "number") {
        seekTo(command.params.positionMs / 1000);
      } else if (command.action === "stop") {
        await stopPlayback();
        castManager.disposeSession();
        videoRef?.pause();
        setIsPlaying(false);
        setError(command.params?.message || "Playback stopped remotely");
      }
    });
    // Other devices of the same user can control this browser while it plays locally.
    const stopLocalRemote = startLocalRemote(
      () =>
        isCasting() || castConnecting()
          ? null
          : {
              state: isPlaying() ? "playing" : "paused",
              itemId: mediaItemId(),
              positionMs: currentTime() * 1000,
              durationMs: duration() * 1000,
              volume: (isMuted() ? 0 : volume()) * 100,
            },
      async (command) => {
        if (isCasting()) return;
        switch (command.action) {
          case "pause":
            if (isPlaying()) togglePlay();
            break;
          case "resume":
            if (!isPlaying()) togglePlay();
            break;
          case "seek":
            if (typeof command.params?.positionMs === "number")
              seekTo(command.params.positionMs / 1000);
            break;
          case "setVolume":
            if (typeof command.params?.volume === "number")
              setPlaybackVolume(Math.max(0, Math.min(100, command.params.volume)) / 100);
            break;
          case "stop":
            handleClose();
            break;
          case "play":
            if (command.params?.itemId && props.onPlayNext)
              props.onPlayNext({
                itemId: command.params.itemId,
                initialStartMs: command.params.startMs ?? undefined,
              });
            break;
          case "setTracks":
            if (typeof command.params?.audioStreamIndex === "number")
              await changeAudioTrack(command.params.audioStreamIndex);
            if (typeof command.params?.subtitleStreamIndex === "number")
              await selectSubtitle(command.params.subtitleStreamIndex);
            break;
        }
      },
    );
    const unsubCast = castManager.subscribe((cState) => {
      const wasCasting = isCasting();
      const lastPosition = currentTime();
      setIsCastAvailable(cState.isAvailable);
      setIsCasting(cState.isCasting);
      setCastProfile(cState.profileSelection ?? null);
      setReceiverAutoplaySupported(cState.supportsAutoplayNext === true);
      setReceiverShowsComments(cState.receiverShowsComments === true);
      if (!cState.isCasting || !cState.playbackEnded) setReceiverFinish(null);
      if (wasCasting && !cState.isCasting && !disposed && videoRef && !castConnecting()) {
        const receiverError = castManager.getLastError();
        if (receiverError) setCastStatus(receiverError);
        const data = playbackData();
        if (data)
          initPlayer(
            data,
            lastPosition * 1000,
            false,
            selectedSubtitleIndex() < 0 ? null : selectedSubtitleIndex(),
          );
        setIsPlaying(false);
        setVolume(videoRef.volume);
        setIsMuted(videoRef.muted);
      }
      setCastDevice(cState.deviceName);
      // The receiver answered the play command (or stopped casting): the "starting" notice is done.
      if (
        (!cState.isCasting || cState.playerState === "playing") &&
        (controlNotice() === "Starting playback on the receiver…" ||
          controlNotice() === "The receiver is starting playback…")
      ) {
        castPlayRequestedAt = 0;
        setControlNotice("");
      }
      if (cState.isCasting) {
        if (!wasCasting && cState.supportsAutoplayNext) {
          recordLocalCastState("local.handoff");
          videoRef?.pause();
          hlsRecovery?.dispose();
          hlsRecovery = null;
          hlsInstance?.destroy();
          hlsInstance = null;
          // Drop buffered audio/video, including a direct-play source. A pause
          // alone does not prevent an already queued play() from starting again.
          videoRef?.removeAttribute("src");
          videoRef?.load();
          recordLocalCastState("local.released");
        }
        // The receiver buffering again and again: lower the automatic quality there too.
        if (cState.playerState === "buffering") stallWatch.stalled();
        else if (cState.playerState === "playing" && stallWatch.resumed()) void stepDownAuto();
        setIsPlaying(cState.playerState === "playing");
        setCurrentTime(cState.currentTime);
        if (cState.duration > 0) setDuration(cState.duration);
        setVolume(cState.volume);
        setIsMuted(cState.isMuted);
        if (cState.playbackEnded)
          setReceiverFinish({ loadId: cState.mediaLoadId, itemId: cState.itemId });
      }
    });

    onCleanup(() => {
      disposed = true;
      progressAbort?.abort();
      hlsRecovery?.dispose();
      hlsRecovery = null;
      for (const request of pendingStarts) request.abort();
      pendingStarts.clear();
      nextAbort?.abort();
      unsubscribeCommands();
      stopLocalRemote();
      unsubCast();
      window.removeEventListener("keydown", handleKeyDown);
      document.removeEventListener("visibilitychange", onVisible);
      if (progressInterval) clearInterval(progressInterval);
      if (hideControlsTimer) clearTimeout(hideControlsTimer);
      void stopPlayback().then(() => props.onStopped?.());
      castManager.disposeSession();
      if (hlsInstance) {
        hlsInstance.destroy();
        hlsInstance = null;
      }
      if (audioCtx) {
        audioCtx.close().catch(() => {});
      }
    });
  });

  const startReceiverPlayback = async (
    itemId: number,
    startMs: number,
    autoplay: boolean,
    audioIndex = itemId === mediaItemId() ? selectedAudioIndex() : undefined,
    subtitleIndex: number | null | undefined = itemId === mediaItemId()
      ? selectedSubtitleIndex() < 0
        ? null
        : selectedSubtitleIndex()
      : undefined,
    offset = audioSyncMs(),
    preservePosition = false,
    maxBitrate = effectiveQuality(),
  ) => {
    stallWatch.reset();
    if (castConnecting() || changingQuality()) return false;
    if (isCasting() && !receiverAutoplaySupported()) {
      setCastStatus(
        "This receiver uses the current source. Disconnect before changing media or audio tracks.",
      );
      return false;
    }
    const previous = playbackData();
    const resumeLocalAfterCancel = !isCasting() && isPlaying();
    setShowSpeedMenu(false);
    setShowSubtitlesMenu(false);
    setCastConnecting(true);
    setCastStatus(null);
    let oldPosition = currentTime();
    if (startMs < 5000) {
      startMs = 0;
    }
    let negotiatedStartMs = startMs;
    const preserveReceiverState =
      isCasting() && itemId === mediaItemId() && autoplay === isPlaying();
    let releasedLocalSession = false;
    let releasedReceiverSession = false;
    let negotiated: PlaybackResponse | null = null;
    let negotiatedTitle = itemId === mediaItemId() ? mediaTitle() || "MBL" : "MBL";
    videoRef?.pause();
    try {
      const success = await castManager.requestCastSession(
        {
          contentId: previous?.url ?? "",
          title: mediaTitle(),
          subtitle: itemId === props.itemId ? props.subtitle : undefined,
          currentTime: startMs / 1000,
          duration: duration(),
          itemId,
          autoplay,
        },
        videoRef,
        async (selection = SAFE_CAST_PROFILE) => {
          recordLocalCastState("local.prepare");
          const request = {
            itemId,
            partId: itemId === mediaItemId() ? mediaPartId() : undefined,
            profile: selection.profile,
            startMs,
            maxBitrate: maxBitrate || undefined,
            audioOffsetMs: offset,
            audioStreamIndex: audioIndex,
            subtitleStreamIndex: subtitleIndex ?? undefined,
          };
          let result = await negotiatePlayback(request);
          if (
            !disposed &&
            result.error &&
            playbackFailureMessage(result.error, "").includes(
              "maximum concurrent video transcode sessions",
            )
          ) {
            releasedReceiverSession = isCasting();
            oldPosition = releasedReceiverSession
              ? currentTime()
              : (videoRef?.currentTime ?? currentTime());
            hlsRecovery?.dispose();
            hlsRecovery = null;
            hlsInstance?.destroy();
            hlsInstance = null;
            releasedLocalSession = !releasedReceiverSession;
            await stopPlayback();
            if (disposed) throw new Error("Playback closed.");
            result = await negotiatePlayback(request);
          }
          if (result.error || !result.data)
            throw new Error(
              playbackFailureMessage(
                result.error,
                "Could not negotiate playback for the Cast receiver.",
              ),
            );
          negotiated = result.data;
          try {
            const detail = await client.GET("/api/v1/items/{id}", {
              params: { path: { id: itemId } },
            });
            negotiatedTitle = detail.data?.title || negotiatedTitle;
          } catch {
            /* Optional title lookup must not reject valid receiver playback. */
          }
          if (!releasedLocalSession && !releasedReceiverSession)
            oldPosition = isCasting() ? currentTime() : (videoRef?.currentTime ?? currentTime());
          const hlsFmp4 = new URL(result.data.url, window.location.href).pathname.endsWith(".m3u8");
          // A replacement HLS stream was prepared for the requested position.
          // The previous receiver stream can advance far past it during preparation.
          negotiatedStartMs =
            preservePosition && !hlsFmp4 ? Math.floor(oldPosition * 1000) : result.data.startMs;
          const title = negotiatedTitle;
          return {
            contentId: result.data.url,
            hlsFmp4,
            contentType: result.data.contentType,
            title,
            currentTime: negotiatedStartMs / 1000,
            duration: result.data.durationMs / 1000,
            itemId,
            // Only an explicit pause or play during the reload overrides the
            // request; the old stream going idle or buffering must not pause it.
            autoplay: preserveReceiverState
              ? (() => {
                  const receiver = castManager.getState().playerState;
                  if (receiver === "paused") return false;
                  if (receiver === "playing") return true;
                  return autoplay;
                })()
              : autoplay,
            // The receiver fetches the same, speech-matched files as the browser would.
            subtitles: result.data.subtitles?.map((sub) => ({
              ...sub,
              url: subtitleUrl(sub.url, subtitleStyle().matchSpeech),
            })),
            subtitleIndex: result.data.burnedSubtitleStreamIndex != null ? null : subtitleIndex,
            textStyle: subtitleStyle(),
          };
        },
      );
      // Native Remote Playback uses the browser's existing source; Google Cast uses
      // the server-negotiated receiver profile, MIME and externally reachable URLs.
      const accepted = negotiated as PlaybackResponse | null;
      if (success && !disposed) {
        setReceiverFinish(null);
        setEnded(false);
      }
      if (success && accepted && !disposed) {
        if (previous) {
          if (stoppedSession === previous.sessionId) await stoppingSession;
          else await stopSession(previous.sessionId, Math.floor(oldPosition * 1000));
        }
        setPlaybackData(accepted);
        setFailedPositionMs(null);
        setSessionExpired(false);
        setError(null);
        if (!(quality() === 0 && maxBitrate === autoCap())) setQuality(maxBitrate);
        setAudioSyncMs(accepted.audioOffsetMs ?? offset);
        setMediaItemId(itemId);
        setMediaPartId(accepted.partId);
        setSelectedAudioIndex(
          accepted.audioStreamIndex !== undefined
            ? (accepted.audioStreamIndex ?? undefined)
            : audioIndex,
        );
        setCurrentTime(negotiatedStartMs / 1000);
        setDuration(accepted.durationMs / 1000);
        setSelectedSubtitleIndex(
          accepted.burnedSubtitleStreamIndex ??
            (subtitleIndex === null
              ? -1
              : (subtitleIndex ?? accepted.subtitles.find((s) => s.isDefault)?.index ?? -1)),
        );
        setMediaTitle(negotiatedTitle);
        void reportProgress(isPlaying() ? "playing" : "paused");
      } else if (accepted) {
        await stopSession(accepted.sessionId, accepted.startMs);
      }
      if (!success) {
        setCastStatus(castManager.getLastError());
        if (releasedReceiverSession) castManager.stopCasting();
        if ((releasedLocalSession || releasedReceiverSession) && !disposed && !isCasting()) {
          setCastConnecting(false);
          await startPlaybackSession(
            Math.floor(oldPosition * 1000),
            audioSyncMs(),
            resumeLocalAfterCancel,
          );
        } else if (resumeLocalAfterCancel && !disposed && !isCasting()) {
          void videoRef?.play().catch(() => {});
        }
      }
      return success && !!accepted && !disposed;
    } finally {
      if (!disposed) setCastConnecting(false);
    }
  };

  const handleCast = async () => {
    if (isCasting()) {
      castManager.stopCasting();
      return;
    }
    const replay = ended();
    await startReceiverPlayback(
      mediaItemId(),
      replay ? 0 : currentTime() * 1000,
      true,
      selectedAudioIndex(),
      selectedSubtitleIndex() < 0 ? null : selectedSubtitleIndex(),
      audioSyncMs(),
      !replay,
    );
  };

  const stepQueue = async (delta: number) => {
    if (startingNext() || castConnecting()) return;
    setStartingNext(true);
    try {
      await stopPlayback();
      if (!disposed) props.onQueueStep?.(delta);
    } finally {
      if (!disposed) setStartingNext(false);
    }
  };

  const playNextEpisode = async () => {
    const next = nextEpisode();
    if (
      !next ||
      startingNext() ||
      castConnecting() ||
      changingQuality() ||
      (isCasting() && !receiverAutoplaySupported())
    )
      return;
    setStartingNext(true);
    setControlNotice("");
    try {
      if (isCasting()) {
        if (ended()) await stopPlayback();
        if (!disposed) await startReceiverPlayback(next.id, 0, true);
      } else if (props.onPlayNext) {
        await stopPlayback();
        if (!disposed)
          props.onPlayNext({
            itemId: next.id,
            title: next.title,
            initialStartMs: 0,
            autoplayNext: autoplayNext(),
          });
      }
    } catch {
      if (!disposed) setControlNotice("Could not start next episode. Try again.");
    } finally {
      if (!disposed) setStartingNext(false);
    }
  };

  /**
   * Automatic quality that the stream cannot do by itself (one level, or a file played as it
   * is): after repeated stalls, ask the server for a lower bit rate.
   */
  let steppingDown = false;
  const stepDownAuto = async () => {
    if (quality() !== 0 || steppingDown || changingQuality() || loading() || castConnecting())
      return;
    const hls = hlsInstance;
    // hls.js still has a lower level to switch to on its own.
    if (
      !isCasting() &&
      hls &&
      hls.levels.length > 1 &&
      hls.autoLevelEnabled &&
      hls.currentLevel > 0
    )
      return;
    const current = autoCap() || playbackData()?.streamBitrate || null;
    const cap = lowerCap(current);
    if (!cap) return;
    steppingDown = true;
    const previous = autoCap();
    setAutoCap(cap);
    browserLogs.record("info", "playback", "Automatic quality lowered after stalls", {
      from: current ?? 0,
      to: cap,
      casting: isCasting(),
    });
    try {
      const ok = await changeQuality(cap);
      if (ok)
        setControlNotice(
          `Playback kept stopping, so the quality was lowered to ${formatKbps(cap / 1000)}.`,
        );
      else setAutoCap(previous);
    } finally {
      steppingDown = false;
      stallWatch.reset();
    }
  };
  const stallTimer = window.setInterval(() => {
    if (stallWatch.stillStalled()) void stepDownAuto();
  }, 1000);
  onCleanup(() => window.clearInterval(stallTimer));

  // Watching together: the group decides play, pause and position; this player follows.
  const [watchGroup, setWatchGroup] = createSignal<WatchGroup | null>(null);
  const [watchNotice, setWatchNotice] = createTimedSignal<string>("", 6000);
  let together: WatchTogether | null = null;
  let readyKey = "";
  let startKey = "";
  let startTimer: number | undefined;
  let ownSeekAt = 0;
  const inGroup = () => together !== null && !isCasting();
  const groupKey = (g: WatchGroup) => `${g.itemId}:${g.state}:${g.positionMs}:${g.at}`;
  /** Brings the local player in line with the group. Safe to call at any time. */
  const followGroup = () => {
    const g = watchGroup();
    const vid = videoRef;
    if (!together || !g || !vid || isCasting() || g.itemId !== mediaItemId()) return;
    const now = together.clock.serverNow();
    const target = groupPositionMs(g, now) / 1000;
    const canSeek = vid.readyState >= 1 && !vid.seeking;
    const align = (tolerance: number, to = target) => {
      if (canSeek && Math.abs(vid.currentTime - to) > tolerance) {
        ownSeekAt = Date.now();
        vid.currentTime = to;
      }
    };
    if (g.state !== "playing" || g.at > now) {
      if (vid.playbackRate !== 1) vid.playbackRate = 1;
      if (!vid.paused) vid.pause();
    }
    if (g.state === "waiting") {
      align(0.3);
      const key = groupKey(g);
      if (
        readyKey !== key &&
        vid.readyState >= 3 &&
        !vid.seeking &&
        Math.abs(vid.currentTime - target) <= 0.5
      ) {
        readyKey = key;
        together.send({ type: "ready", itemId: g.itemId, positionMs: Math.round(target * 1000) });
      }
    } else if (g.state === "paused") {
      align(1);
    } else if (g.at > now) {
      align(0.2, g.positionMs / 1000);
      const key = groupKey(g);
      if (startKey !== key) {
        startKey = key;
        window.clearTimeout(startTimer);
        startTimer = window.setTimeout(() => {
          if (watchGroup() && groupKey(watchGroup() as WatchGroup) === key)
            void vid.play().catch(() => {});
        }, g.at - now);
      }
    } else if (vid.paused) {
      align(0.3);
      if (vid.readyState >= 3) void vid.play().catch(() => {});
    } else if (!vid.seeking) {
      const action = driftAction(vid.currentTime * 1000, target * 1000, vid.playbackRate);
      if (action.kind === "seek") align(0, action.toMs / 1000);
      else if (action.kind === "rate") vid.playbackRate = action.rate;
    }
  };
  if (props.watchGroup) {
    const ref = props.watchGroup;
    together = new WatchTogether(ref, {
      onState: (g) => {
        const previous = watchGroup();
        setWatchGroup(g);
        const notice = groupNotice(g);
        if (notice && (!previous || previous.reason !== g.reason || previous.by !== g.by))
          setWatchNotice(notice);
        if (g.itemId !== mediaItemId()) {
          // The group moved on: this player is replaced by one for the new title.
          props.onPlayNext?.({
            itemId: g.itemId,
            title: g.itemTitle,
            initialStartMs: groupPositionMs(g, together?.clock.serverNow() ?? Date.now()),
            watchGroup: ref,
          });
          return;
        }
        followGroup();
      },
      onLeft: (reason) => {
        together = null;
        setWatchGroup(null);
        setWatchNotice(reason);
      },
      onError: (message) => setWatchNotice(message),
    });
    const followTimer = window.setInterval(followGroup, 500);
    onCleanup(() => {
      window.clearInterval(followTimer);
      window.clearTimeout(startTimer);
      // Closing the player leaves the group (handleClose); a new title keeps the membership.
      together?.close(false);
    });
  }
  const leaveGroup = () => {
    together?.close(true);
    together = null;
    setWatchGroup(null);
  };

  const togglePlay = () => {
    if (castConnecting()) return;
    if (inGroup() && together) {
      const g = watchGroup();
      const position = Math.round(currentTime() * 1000);
      const running = g?.state === "playing" || (g?.state === "waiting" && isPlaying());
      together.send(running ? { type: "pause", positionMs: position } : { type: "play" });
      return;
    }
    if (isCasting()) {
      if (isPlaying()) {
        castPlayRequestedAt = 0;
        castManager.pause();
      } else if (Date.now() - castPlayRequestedAt < 20000) {
        // The receiver toggles on every command, so a second press while it is
        // still buffering the first one would pause it again.
        setControlNotice("The receiver is starting playback…");
      } else {
        castPlayRequestedAt = Date.now();
        setControlNotice("Starting playback on the receiver…");
        castManager.play();
      }
      return;
    }
    const vid = videoRef;
    if (!vid || error()) return;
    localAutoplay = vid.paused;
    if (vid.paused) {
      void vid.play().catch(() => {});
    } else {
      vid.pause();
    }
  };

  const toggleMute = () => {
    if (isCasting()) {
      castManager.toggleMute();
      return;
    }
    const vid = videoRef;
    if (!vid) return;
    vid.muted = !vid.muted;
    setIsMuted(vid.muted);
  };

  const toggleFullscreen = () => {
    const container = playerContainerRef;
    if (!container) return;

    if (!document.fullscreenElement) {
      container.requestFullscreen().catch(() => {});
    } else {
      document.exitFullscreen().catch(() => {});
    }
  };

  const needsCastSeekPreparation = () =>
    isCasting() && receiverAutoplaySupported() && playbackData()?.hlsGeneratedTimeline === true;
  const [pendingCastSeek, setPendingCastSeek] = createSignal<number | null>(null);

  const seekTo = (targetTime: number) => {
    if (castConnecting() || !Number.isFinite(targetTime)) return;
    targetTime = Math.max(0, Math.min(duration() || targetTime, targetTime));
    if (needsCastSeekPreparation()) {
      // A growing, actual muxer playlist cannot seek beyond its indexed range.
      // Prepare the target before loading it; keep the old receiver session on failure.
      castDiagnostics.record("control.seek-prepare", { position: targetTime });
      void startReceiverPlayback(mediaItemId(), targetTime * 1000, isPlaying());
      return;
    }
    setCurrentTime(targetTime);
    stallWatch.reset();
    if (inGroup() && together) {
      together.send({ type: "seek", positionMs: Math.round(targetTime * 1000) });
      return;
    }
    if (isCasting()) {
      castManager.seek(targetTime);
      return;
    }
    lastAdvancingTime = targetTime;
    if (videoRef) videoRef.currentTime = targetTime;
    setMediaSessionPosition(duration(), targetTime, playbackRate(), isPlaying());
  };
  const handleSeek = (e: Event & { currentTarget: HTMLInputElement }) =>
    seekTo(Number(e.currentTarget.value));

  const setPlaybackVolume = (v: number) => {
    setVolume(v);
    if (isCasting()) {
      castManager.setVolume(v);
      return;
    }
    if (videoRef) {
      videoRef.volume = v;
      videoRef.muted = false;
    }
    setIsMuted(false);
  };
  const handleVolumeChange = (e: Event & { currentTarget: HTMLInputElement }) =>
    setPlaybackVolume(Number(e.currentTarget.value));

  const handleSetSpeed = (rate: number) => {
    if (inGroup()) {
      setShowSpeedMenu(false);
      setControlNotice("Everyone in the group watches at normal speed.");
      return;
    }
    if (videoRef) {
      videoRef.playbackRate = rate;
      setPlaybackRate(rate);
    }
    if (props.speedKey) {
      try {
        localStorage.setItem(`mbl.speed.${props.speedKey}`, String(rate));
      } catch {
        /* The speed still applies now. */
      }
    }
    setShowSpeedMenu(false);
  };

  const handleClose = () => {
    stopTail();
    leaveGroup();
    props.onClose();
  };

  // System media controls (Windows' media overlay, media keys, Android's notification).
  onCleanup(
    connectMediaSession({
      play: () => {
        if (!isPlaying()) togglePlay();
      },
      pause: () => {
        if (isPlaying()) togglePlay();
      },
      seekBy: (seconds) => seekTo(currentTime() + seconds),
      seekTo,
      stop: handleClose,
      next: props.queueNext ? () => void stepQueue(1) : undefined,
      previous: props.queuePrevious ? () => void stepQueue(-1) : undefined,
    }),
  );
  // Artwork and the show for the system controls: episodes rarely have their own poster, so
  // walk up to the season and show (at most two extra small requests).
  // Only where the system controls exist (not in older browsers or tests): no requests for nothing.
  const [sessionDetails] = createResource(
    () => (hasMediaSession() ? mediaItemId() : undefined),
    async (id) => {
      try {
        let detail = (await client.GET("/api/v1/items/{id}", { params: { path: { id } } })).data;
        const first = detail;
        let poster = detail?.artwork.find((a) => a.kind === "poster");
        const climbs = first?.kind === "episode" ? 2 : first?.kind === "season" ? 1 : 0;
        for (let hops = 0; detail?.parentId != null && hops < climbs; hops++) {
          detail = (
            await client.GET("/api/v1/items/{id}", { params: { path: { id: detail.parentId } } })
          ).data;
          poster ??= detail?.artwork.find((a) => a.kind === "poster");
        }
        const episode = first?.kind === "episode" && first.idx != null;
        return {
          artworkUrl: poster ? `/api/v1/images/${poster.id}?w=480` : undefined,
          subtitle: episode
            ? `${first.parentIdx != null ? `S${first.parentIdx} · ` : ""}E${first.idx}`
            : undefined,
          album: episode && detail?.kind === "show" ? detail.title : undefined,
        };
      } catch {
        return undefined; // Artwork and the show name are optional.
      }
    },
  );
  createEffect(() => {
    const sameItem = mediaItemId() === props.itemId;
    const details = sessionDetails.loading ? undefined : sessionDetails();
    setMediaSessionInfo({
      title: mediaTitle() || "MBL",
      subtitle: (sameItem ? props.subtitle : undefined) ?? details?.subtitle,
      album: details?.album,
      artworkUrl: details?.artworkUrl,
    });
  });
  // Not on every time update: the system extrapolates from position, rate and state.
  createEffect(
    on([isPlaying, duration, playbackRate, mediaItemId], ([playing, length, rate]) =>
      setMediaSessionPosition(length, untrack(currentTime), rate, playing),
    ),
  );

  // TV mode: the remote cannot reach the settings sheet, so Up/Down (or the remote's audio,
  // subtitle or menu key) open a list of audio and subtitle tracks that the arrows walk.
  const [tvTracks, setTvTracks] = createSignal(false);
  const [tvTrackIndex, setTvTrackIndex] = createSignal(0);
  const isTvMode = () => document.documentElement.classList.contains("tv-mode");
  const tvTrackRows = (): TvTrackRow[] => {
    const audio = playbackData()?.audioTracks ?? [];
    const rows: TvTrackRow[] =
      audio.length > 1
        ? audio.map((track) => ({
            kind: "audio",
            index: track.index,
            label: `${track.title || track.language || `Track ${track.index}`} · ${track.codec}${track.channels ? ` · ${track.channels}ch` : ""}`,
            selected: track.index === selectedAudioIndex(),
          }))
        : [];
    rows.push({ kind: "subtitle", index: -1, label: "Off", selected: selectedSubtitleIndex() < 0 });
    for (const sub of subtitleChoices())
      rows.push({
        kind: "subtitle",
        index: sub.index,
        label: `${sub.title || sub.language || `Track ${sub.index}`}${sub.isForced ? " (Forced)" : ""}`,
        selected: sub.index === selectedSubtitleIndex(),
      });
    return rows;
  };
  const openTvTracks = () => {
    const rows = tvTrackRows();
    const current = rows.findIndex((r) => r.kind === "subtitle" && r.selected);
    setTvTrackIndex(Math.max(0, current));
    setTvTracks(true);
  };
  const chooseTvTrack = () => {
    const row = tvTrackRows()[tvTrackIndex()];
    setTvTracks(false);
    if (!row || row.selected) return;
    void (row.kind === "audio" ? changeAudioTrack(row.index) : selectSubtitle(row.index));
  };
  /** Keys while the TV track list is open, or that open it. True when the key was used. */
  const tvTrackKey = (e: KeyboardEvent): boolean => {
    if (tvTracks()) {
      const last = tvTrackRows().length - 1;
      if (e.key === "ArrowUp") setTvTrackIndex((i) => (i <= 0 ? last : i - 1));
      else if (e.key === "ArrowDown") setTvTrackIndex((i) => (i >= last ? 0 : i + 1));
      else if (e.key === " " || e.key === "Enter") chooseTvTrack();
      else if (["Escape", "ArrowLeft", "ArrowRight", "Backspace", "BrowserBack"].includes(e.key))
        setTvTracks(false);
      else return false;
      e.preventDefault();
      return true;
    }
    if (
      isTvMode() &&
      ["ArrowUp", "ArrowDown", "ContextMenu", "Subtitle", "MediaAudioTrack"].includes(e.key)
    ) {
      e.preventDefault();
      openTvTracks();
      return true;
    }
    return false;
  };
  const subtitleChoices = () =>
    playbackData()?.subtitleOptions ??
    (playbackData()?.subtitles ?? []).map((sub) => ({ ...sub, requiresTranscode: false }));
  const changeAudioTrack = async (index: number) => {
    if (index === selectedAudioIndex()) return;
    if (isCasting()) {
      if (!receiverAutoplaySupported()) return;
      await startReceiverPlayback(
        mediaItemId(),
        currentTime() * 1000,
        isPlaying(),
        index,
        selectedSubtitleIndex() < 0 ? null : selectedSubtitleIndex(),
        audioSyncMs(),
        true,
      );
    } else {
      await changeQuality(effectiveQuality(), audioSyncMs(), index);
    }
  };
  const selectSubtitle = async (index: number) => {
    if (loading() || changingQuality() || castConnecting()) return;
    const requiresStream =
      playbackData()?.burnedSubtitleStreamIndex != null ||
      subtitleChoices().find((s) => s.index === index)?.requiresTranscode;
    if (requiresStream) {
      if (isCasting()) {
        if (!receiverAutoplaySupported()) {
          setControlNotice("This receiver cannot renegotiate image subtitles.");
          return;
        }
        if (
          !(await startReceiverPlayback(
            mediaItemId(),
            currentTime() * 1000,
            isPlaying(),
            selectedAudioIndex(),
            index < 0 ? null : index,
            audioSyncMs(),
            true,
          ))
        )
          return;
      } else if (
        !(await changeQuality(effectiveQuality(), audioSyncMs(), selectedAudioIndex(), index))
      )
        return;
    } else {
      if (isCasting() && !(await castManager.selectSubtitle(index < 0 ? null : index))) {
        if (receiverAutoplaySupported()) {
          const success = await startReceiverPlayback(
            mediaItemId(),
            currentTime() * 1000,
            isPlaying(),
            selectedAudioIndex(),
            index < 0 ? null : index,
            audioSyncMs(),
            true,
          );
          if (!success) {
            setCastStatus("The receiver could not change subtitles.");
            return;
          }
        } else {
          setCastStatus("The receiver could not change subtitles.");
          return;
        }
      }
      setSelectedSubtitleIndex(index);
    }
    setShowSubtitlesMenu(false);
  };

  const activeSubtitleTrack = (): PlaybackSubtitleTrack | undefined => {
    const subs = playbackData()?.subtitles || [];
    return subs.find((s) => s.index === selectedSubtitleIndex());
  };
  // Subtitles inside a file are taken out by the server, which reads the whole file the first
  // time; on a slow disk that can take minutes. Say so instead of showing nothing.
  const [subtitleLoad, setSubtitleLoad] = createSignal<"idle" | "loading" | "ready" | "failed">(
    "idle",
  );
  createEffect(
    on(
      () => activeSubtitleTrack()?.url,
      (url) => setSubtitleLoad(url ? "loading" : "idle"),
    ),
  );
  // "The subtitles could not be loaded" goes away after a while like the other notices.
  createEffect(
    on(subtitleLoad, (state) => {
      if (state !== "failed") return;
      const timer = setTimeout(() => setSubtitleLoad("idle"), 10000);
      onCleanup(() => clearTimeout(timer));
    }),
  );

  // Markers: intro, credits, chapters
  const currentMarkers = () => playbackData()?.markers || [];
  const activeIntroMarker = () => {
    const curMs = currentTime() * 1000;
    return currentMarkers().find(
      (m) => m.kind === "intro" && curMs >= m.startMs && curMs <= m.endMs,
    );
  };
  const activeCreditsMarker = () => {
    const curMs = currentTime() * 1000;
    return currentMarkers().find(
      (m) => m.kind === "credits" && curMs >= m.startMs && curMs <= m.endMs,
    );
  };

  // Subtitle cue styling CSS injection
  const subCueStyle = () => {
    const s = subtitleStyle();
    const fontSize =
      s.size === "sm" ? "22px" : s.size === "lg" ? "42px" : s.size === "xl" ? "58px" : "30px";
    const bg =
      s.background === "none"
        ? "transparent"
        : s.background === "solid"
          ? "#000000"
          : "rgba(0, 0, 0, 0.75)";
    const color = s.color === "yellow" ? "#facc15" : s.color === "cyan" ? "#06b6d4" : "#ffffff";
    const family =
      s.font === "serif"
        ? "Georgia, 'Times New Roman', serif"
        : s.font === "mono"
          ? "ui-monospace, 'Courier New', monospace"
          : "system-ui, 'Segoe UI', Arial, sans-serif";
    return `
      video::cue {
        font-family: ${family};
        font-size: ${fontSize};
        background-color: ${bg};
        color: ${color};
        text-shadow: 0 2px 4px rgba(0, 0, 0, 0.8);
      }
    `;
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: mouse movement resets auto-hide controls timer
    <div
      ref={playerContainerRef}
      class="mbl-player-viewport"
      classList={{ "is-minimized": minimized() }}
      onMouseMove={resetHideControlsTimer}
      onPointerDown={resetAutoplay}
      onKeyDown={resetAutoplay}
      style={{
        position: "fixed",
        inset: minimized() ? "auto" : 0,
        background: "#000",
        "z-index": 9999,
        display: "flex",
        "align-items": "center",
        "justify-content": "center",
        cursor: minimized() || showControls() ? "default" : "none",
        "user-select": "none",
      }}
    >
      <style>{subCueStyle()}</style>
      <Show when={minimized()}>
        <div class="mbl-player-mini">
          <span class="mbl-player-mini-title">
            {isCasting() ? "Casting: " : ""}
            {mediaTitle() || "MBL"}
          </span>
          <button type="button" aria-label={isPlaying() ? "Pause" : "Play"} onClick={togglePlay}>
            {isPlaying() ? "❚❚" : "▶"}
          </button>
          <button type="button" aria-label="Expand player" onClick={() => setMinimized(false)}>
            ⤢
          </button>
          <button type="button" aria-label="Stop playback" onClick={handleClose}>
            ✕
          </button>
        </div>
      </Show>

      {/* Resume Prompt Modal */}
      <Show when={showResumePrompt()}>
        <div
          style={{
            position: "absolute",
            background: "rgba(20, 20, 20, 0.95)",
            border: "1px solid var(--border)",
            "border-radius": "var(--radius-lg)",
            padding: "28px 36px",
            "text-align": "center",
            "z-index": 10001,
            "max-width": "420px",
            "box-shadow": "var(--shadow-xl)",
          }}
        >
          <h3 style={{ margin: "0 0 10px", "font-size": "20px", "font-weight": "700" }}>
            Resume playback?
          </h3>
          <p style={{ margin: "0 0 24px", color: "var(--text-secondary)", "font-size": "14px" }}>
            You previously stopped watching at{" "}
            <strong>{formatTime((props.initialStartMs ?? 0) / 1000)}</strong>.
          </p>
          <div style={{ display: "flex", gap: "12px", "justify-content": "center" }}>
            <Button
              variant="primary"
              size="md"
              onClick={() => {
                setShowResumePrompt(false);
                startPlaybackSession(props.initialStartMs ?? 0);
              }}
            >
              Resume ({formatTime((props.initialStartMs ?? 0) / 1000)})
            </Button>
            <Button
              variant="secondary"
              size="md"
              onClick={() => {
                setShowResumePrompt(false);
                startPlaybackSession(0);
              }}
            >
              Start over
            </Button>
          </div>
        </div>
      </Show>

      {/* Loading Overlay */}
      <Show when={loading()}>
        <div
          style={{
            position: "absolute",
            inset: "0",
            display: "flex",
            "align-items": "center",
            "justify-content": "center",
            background: "rgba(0, 0, 0, 0.5)",
            "z-index": "15",
            "pointer-events": "none",
          }}
        >
          <div
            style={{
              width: "48px",
              height: "48px",
              border: "4px solid var(--accent)",
              "border-right-color": "transparent",
              "border-radius": "var(--radius-full)",
              animation: "spin 0.8s linear infinite",
            }}
          />
        </div>
      </Show>

      {/* Error Overlay */}
      <Show when={error()}>
        {(err) => (
          <div
            style={{
              position: "absolute",
              inset: "0",
              display: "flex",
              "flex-direction": "column",
              "align-items": "center",
              "justify-content": "center",
              background: "rgba(0, 0, 0, 0.85)",
              "z-index": "25",
              padding: "var(--space-6)",
              "text-align": "center",
            }}
          >
            <p
              role="alert"
              style={{
                color: "var(--danger)",
                "font-size": "var(--font-size-lg)",
                "margin-bottom": "var(--space-4)",
              }}
            >
              {err()}
            </p>
            <Show when={!isCasting()}>
              <Button
                variant="secondary"
                disabled={retryingPlayback() || changingQuality() || loading()}
                aria-busy={retryingPlayback()}
                onClick={retryPlayback}
              >
                {retryingPlayback()
                  ? "Preparing playback…"
                  : sessionExpired()
                    ? "Resume playback"
                    : "Retry playback"}
              </Button>
            </Show>
            <Show when={!playbackData() && audioSyncMs() !== 0}>
              <Button
                variant="secondary"
                onClick={async () => {
                  if (await startPlaybackSession(requestedStartMs, 0)) setAudioOffsetMs?.(0);
                }}
              >
                Retry without audio sync
              </Button>
            </Show>
            <Button variant="secondary" onClick={props.onClose}>
              Close
            </Button>
          </div>
        )}
      </Show>

      <Show when={castStatus()}>
        <div
          role="alert"
          style={{
            position: "absolute",
            top: "70px",
            padding: "12px",
            background: "var(--bg-surface)",
            "z-index": 30,
          }}
        >
          {castStatus()}
        </div>
      </Show>
      <Show when={retryingPlayback() || changingQuality() || castConnecting()}>
        <p
          role="status"
          style={{
            position: "absolute",
            top: "100px",
            left: "30px",
            "z-index": 10010,
            background: "#222",
            color: "white",
            padding: "12px",
          }}
        >
          Preparing playback…
        </p>
      </Show>
      {/* While casting the receiver loads its own text track; the local one never loads. */}
      <Show
        when={
          !isCasting() && !error() && (subtitleLoad() === "loading" || subtitleLoad() === "failed")
        }
      >
        <p
          role="status"
          style={{
            position: "absolute",
            bottom: "120px",
            left: "50%",
            transform: "translateX(-50%)",
            "z-index": 10010,
            background: "rgba(0, 0, 0, 0.75)",
            color: "white",
            padding: "8px 14px",
            "border-radius": "8px",
            "font-size": "14px",
            "pointer-events": "none",
          }}
        >
          {subtitleLoad() === "loading"
            ? "Preparing subtitles… The first time can take a few minutes."
            : "The subtitles could not be loaded."}
        </p>
      </Show>
      <Show when={recoveryNotice()}>
        <p
          role="status"
          style={{
            position: "absolute",
            top: "145px",
            left: "30px",
            "z-index": 10010,
            background: "#222",
            padding: "12px",
          }}
        >
          {recoveryNotice()}
        </p>
      </Show>
      <Show when={findingSubtitles()}>
        <Suspense>
          <SubtitleSearch
            itemId={mediaItemId()}
            title={mediaTitle() || ""}
            onClose={() => setFindingSubtitles(false)}
            onDownloaded={(track) => {
              setFindingSubtitles(false);
              // A new session lists the new track; it is selected right away.
              void changeQuality(
                effectiveQuality(),
                audioSyncMs(),
                selectedAudioIndex(),
                track.streamIndex,
              );
            }}
          />
        </Suspense>
      </Show>
      <CompanionReactions
        sessionId={playbackData()?.sessionId}
        open={chatOpen()}
        onClose={() => setChatOpen(false)}
        tv={
          isCasting()
            ? {
                available: receiverShowsComments(),
                show: (id, author, text) => void castManager.showComment(id, author, text),
                subscribe: (sub) => void castManager.subscribeComments(sub),
              }
            : null
        }
      />
      <Show when={watchGroup()}>
        {(group) => (
          <WatchTogetherBar
            group={group()}
            memberId={props.watchGroup?.memberId ?? ""}
            notice={watchNotice()}
            onLeave={() => {
              leaveGroup();
              setWatchNotice("You left the group; playback goes on here.");
            }}
          />
        )}
      </Show>
      <Show when={!watchGroup() && watchNotice()}>
        <p class="mbl-watch-notice" role="status">
          {watchNotice()}
        </p>
      </Show>
      <Show when={controlNotice()}>
        <p
          role="alert"
          style={{
            position: "absolute",
            top: "100px",
            left: "30px",
            "z-index": 10010,
            background: "#222",
            color: "white",
            padding: "12px",
          }}
        >
          {controlNotice()}
        </p>
      </Show>
      {/* Main Video Element */}
      {/* biome-ignore lint/a11y/useMediaCaption: dynamic subtitle tracks loaded conditionally */}
      <video
        ref={videoRef}
        playsinline
        crossorigin="anonymous"
        style={{
          width: "100%",
          height: "100%",
          "object-fit": "contain",
        }}
        onTimeUpdate={(e) => {
          if (!isCasting()) {
            const video = e.currentTarget;
            if (
              !localBuffering &&
              !video.paused &&
              !video.seeking &&
              video.currentTime > lastAdvancingTime + 0.25
            )
              hlsRecovery?.progress();
            lastAdvancingTime = video.currentTime;
            setCurrentTime(video.currentTime);
            if (props.clipEndMs && !clipEnded && video.currentTime * 1000 >= props.clipEndMs) {
              clipEnded = true;
              video.pause();
              setControlNotice("End of the clip. Press play to keep watching.");
            }
            setDuration(e.currentTarget.duration || 0);
            if (crossfade() > 0) maybeCrossfade(video);
          }
        }}
        onPlay={() => {
          if (rejectLocalCastPlayback()) return;
          if (!isCasting() && !error()) {
            localAutoplay = true;
            setIsPlaying(true);
            if (nightMode()) {
              initWebAudio();
              if (audioCtx?.state === "suspended") void audioCtx.resume().catch(() => {});
            }
          }
        }}
        onCanPlay={followGroup}
        onSeeked={(e) => {
          followGroup();
          const video = e.currentTarget;
          if (!isCasting())
            setMediaSessionPosition(
              video.duration,
              video.currentTime,
              video.playbackRate,
              !video.paused,
            );
        }}
        onPlaying={(e) => {
          const video = e.currentTarget;
          if (!isCasting())
            setMediaSessionPosition(video.duration, video.currentTime, video.playbackRate, true);
          if (rejectLocalCastPlayback()) return;
          if (!isCasting() && !error()) {
            confirmedSessionId = playbackData()?.sessionId ?? null;
            localBuffering = false;
            if (stallWatch.resumed()) void stepDownAuto();
            if (!fadingIn) {
              fadingIn = true;
              const seconds = takeFadeIn();
              if (seconds && isAudioOnly()) stopFadeIn = fadeIn(video, seconds, volume);
            }
            setIsPlaying(true);
            void reportProgress("playing");
          }
        }}
        onPause={() => {
          if (isCasting() || castConnecting()) recordLocalCastState("local.pause");
          if (!isCasting()) {
            localAutoplay = false;
            setIsPlaying(false);
            void reportProgress(localProgressState());
          }
        }}
        onLoadedMetadata={(e) => {
          if (!isCasting()) {
            // A new source starts at normal speed; keep the chosen one (audiobooks).
            if (!inGroup() && e.currentTarget.playbackRate !== playbackRate())
              e.currentTarget.playbackRate = playbackRate();
            setDuration(e.currentTarget.duration || 0);
            collectLocalStats();
          }
        }}
        onEnded={() => {
          if (isCasting() || crossfading) return;
          setIsPlaying(false);
          setEnded(true);
          setShowControls(true);
          if (inGroup() && together) {
            // The group moves everyone to the next title together.
            together.send({ type: "ended", itemId: mediaItemId() });
            return;
          }
          if (props.queueNext?.()) autoAdvance(() => void stepQueue(1));
          else if (autoplayNext() && nextEpisode()) autoAdvance(() => void playNextEpisode());
          else void stopPlayback();
        }}
        onError={() => {
          if (isCasting()) return;
          failLocalPlayback(
            "The media could not be played. Retry playback at the current position.",
          );
        }}
        onWaiting={() => {
          if (!isCasting()) {
            localBuffering = true;
            void reportProgress("buffering");
            if (!videoRef?.seeking) stallWatch.stalled();
            const g = watchGroup();
            // Our own small catch-up seeks do not hold the whole group.
            if (together && g?.state === "playing" && Date.now() - ownSeekAt > 2000)
              together.send({
                type: "buffering",
                itemId: g.itemId,
                positionMs: Math.round((videoRef?.currentTime ?? 0) * 1000),
              });
          }
        }}
        onClick={togglePlay}
      >
        <Show when={activeSubtitleTrack()}>
          {(sub) => (
            <track
              kind="subtitles"
              src={subtitleUrl(sub().url, subtitleStyle().matchSpeech)}
              srclang={sub().language || "en"}
              label={sub().title || sub().language || "Subtitles"}
              default
              onLoad={(e) => {
                setSubtitleLoad("ready");
                const track = e.currentTarget.track;
                if (track) track.mode = "showing";
              }}
              onError={() => setSubtitleLoad("failed")}
            />
          )}
        </Show>
      </video>

      <Show when={isAudioOnly() && !loading() && !error() && !isCasting()}>
        <section
          aria-label="Audio playback"
          style={{
            position: "absolute",
            inset: 0,
            display: "flex",
            "flex-direction": "column",
            "align-items": "center",
            "justify-content": "center",
            gap: "16px",
            "pointer-events": "none",
            color: "#fff",
          }}
        >
          <span aria-hidden="true" style={{ "font-size": "64px" }}>
            ♫
          </span>
          <strong>{mediaTitle() || "Audio playback"}</strong>
          <span>Audio only</span>
          <Show when={props.queuePosition?.()}>
            {(position) => (
              <div
                style={{
                  display: "flex",
                  gap: "12px",
                  "align-items": "center",
                  "pointer-events": "auto",
                }}
              >
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!props.queuePrevious?.() || startingNext()}
                  onClick={() => void stepQueue(-1)}
                >
                  Previous
                </Button>
                <span>{`Track ${position()}`}</span>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!props.queueNext?.() || startingNext()}
                  onClick={() => void stepQueue(1)}
                >
                  Next
                </Button>
              </div>
            )}
          </Show>
          <Show when={props.queueNext?.()}>
            {(next) => <small>{`Up next: ${next().title ?? "Next track"}`}</small>}
          </Show>
          <LyricsPanel itemId={mediaItemId()} timeMs={currentTime() * 1000} />
        </section>
      </Show>

      {/* Chromecast Active Overlay (M12) */}
      <Show when={isCasting()}>
        <div
          style={{
            position: "absolute",
            inset: 0,
            background: "radial-gradient(circle at center, #1b2838 0%, #0d1117 100%)",
            display: "flex",
            "flex-direction": "column",
            "align-items": "center",
            "justify-content": "center",
            gap: "16px",
            "z-index": 10,
          }}
        >
          <div style={{ "font-size": "56px" }}>📺</div>
          <div
            style={{
              "font-size": "22px",
              "font-weight": "bold",
              color: "#fff",
              "max-width": "90%",
              "overflow-wrap": "anywhere",
              "text-align": "center",
            }}
          >
            Casting to {castDevice() || "Chromecast"}
          </div>
          <div style={{ "font-size": "14px", color: "var(--text-secondary)" }}>
            {mediaTitle()}{" "}
            {mediaItemId() === props.itemId && props.subtitle ? `• ${props.subtitle}` : ""}
          </div>
          <Show when={castProfile()}>
            <p
              role="status"
              style={{ "max-width": "90%", "overflow-wrap": "anywhere", "text-align": "center" }}
            >
              Automatic · up to {castProfile()?.maxHeight}p<br />
              {castProfile()?.source === "receiver-probe"
                ? "Receiver capability verified"
                : "Limited compatibility — receiver capabilities could not be verified"}
            </p>
          </Show>
          <Button variant="secondary" onClick={() => castManager.stopCasting()}>
            Disconnect Cast
          </Button>
        </div>
      </Show>

      {/* Floating Skip Intro / Credits Button */}
      <Show when={activeIntroMarker()}>
        {(intro) => (
          <div style={{ position: "absolute", bottom: "100px", right: "40px", "z-index": 10000 }}>
            <Button
              variant="primary"
              size="lg"
              onClick={() => {
                seekTo(intro().endMs / 1000);
              }}
            >
              Skip intro ›
            </Button>
          </div>
        )}
      </Show>
      <Show when={activeCreditsMarker()}>
        {(credits) => (
          <div style={{ position: "absolute", bottom: "100px", right: "40px", "z-index": 10000 }}>
            <Button
              variant="primary"
              size="lg"
              onClick={() => {
                seekTo(credits().endMs / 1000);
              }}
            >
              Skip credits ›
            </Button>
          </div>
        )}
      </Show>

      {/* Stats for Nerds Overlay (M3.8) */}
      <Show when={tvTracks() && !minimized()}>
        <div class="mbl-tv-tracks" role="listbox" aria-label="Audio and subtitles">
          <For each={tvTrackRows()}>
            {(row, i) => (
              <>
                <Show when={i() === 0 || tvTrackRows()[i() - 1].kind !== row.kind}>
                  <div class="mbl-tv-tracks-heading">
                    {row.kind === "audio" ? "Audio track" : "Subtitles"}
                  </div>
                </Show>
                <div
                  role="option"
                  tabIndex={-1}
                  aria-selected={row.selected}
                  class="mbl-tv-track"
                  classList={{ focused: i() === tvTrackIndex(), chosen: row.selected }}
                >
                  {row.selected ? "✓ " : ""}
                  {row.label}
                </div>
              </>
            )}
          </For>
          <div class="mbl-tv-tracks-hint">OK chooses · Back closes</div>
        </div>
      </Show>
      <Show when={showXRay()}>
        <PlayerXRay
          itemId={mediaItemId()}
          sessionId={() => playbackData()?.sessionId}
          onClose={() => setShowXRay(false)}
        />
      </Show>
      <Show when={showClip()}>
        <ClipMaker
          itemId={mediaItemId()}
          positionMs={currentTime() * 1000}
          durationMs={duration() * 1000}
          onClose={() => setShowClip(false)}
        />
      </Show>
      <Show when={askStill()}>
        {(why) => (
          <div class="mbl-player-still" role="alertdialog" aria-label="Are you still watching?">
            <p>
              <strong>Are you still watching?</strong>
            </p>
            <p>
              <small>
                {why() === "timer"
                  ? "The sleep timer paused playback."
                  : "Several titles have started on their own."}
              </small>
            </p>
            <div style={{ display: "flex", gap: "8px", "justify-content": "center" }}>
              <button
                type="button"
                onClick={() => {
                  resetAutoplay();
                  setAskStill(null);
                  const next = pendingAdvance;
                  pendingAdvance = null;
                  if (next) next();
                  else void videoRef?.play().catch(() => {});
                }}
              >
                Keep watching
              </button>
              <button
                type="button"
                onClick={() => {
                  setAskStill(null);
                  pendingAdvance = null;
                  void stopPlayback();
                }}
              >
                Stop
              </button>
            </div>
          </div>
        )}
      </Show>
      <Show when={showStats()}>
        <div
          class="mbl-player-stats"
          style={{
            position: "absolute",
            background: "rgba(10, 12, 16, 0.88)",
            "backdrop-filter": "blur(8px)",
            border: "1px solid var(--border)",
            "border-radius": "var(--radius-md)",
            padding: "16px 20px",
            color: "#fff",
            "font-family": "var(--font-mono)",
            "font-size": "12px",
            "z-index": 10005,
            "overflow-y": "auto",
            "box-shadow": "var(--shadow-xl)",
          }}
        >
          <div
            style={{
              display: "flex",
              "justify-content": "space-between",
              "margin-bottom": "8px",
              "border-bottom": "1px solid var(--border)",
              "padding-bottom": "6px",
            }}
          >
            <span style={{ "font-weight": "bold", color: "var(--accent)" }}>STATS FOR NERDS</span>
            <button
              type="button"
              onClick={() => setShowStats(false)}
              style={{ background: "none", border: "none", color: "#aaa", cursor: "pointer" }}
            >
              ✕
            </button>
          </div>
          <CastDiagnostics />
          <div style={{ display: "flex", "flex-direction": "column", gap: "4px" }}>
            <div>
              Method:{" "}
              <strong style={{ color: "var(--accent)" }}>
                {playbackData()?.method || "Unknown"}
              </strong>
            </div>
            <div>
              Reasons:{" "}
              <span>{playbackData()?.reasons?.join("; ") || "No server reason reported"}</span>
            </div>
            <Show
              when={!isCasting()}
              fallback={
                <p>
                  Receiver video dimensions, decoded frames and buffer are not reported by this
                  integration.
                </p>
              }
            >
              <div>Local resolution: {isAudioOnly() ? "Audio only" : videoSize()}</div>
              <Show when={!isAudioOnly()}>
                <div>
                  Frame rate shown:{" "}
                  {renderedFps() === null ? "Measuring…" : `${renderedFps()?.toFixed(1)} fps`}
                  {decodedFrames() !== null ? ` · ${decodedFrames()} frames decoded` : ""}
                </div>
              </Show>
              <Show when={streamLevel()}>
                {(level) => (
                  <>
                    <div>
                      Stream:{" "}
                      {[level().resolution, level().bitrate, level().frameRate, level().codecs]
                        .filter(Boolean)
                        .join(" · ")}
                    </div>
                    <Show when={level().bandwidth || level().download}>
                      <div>
                        Network:{" "}
                        {[
                          level().bandwidth && `estimate ${level().bandwidth}`,
                          level().download && `last segment ${level().download}`,
                        ]
                          .filter(Boolean)
                          .join(" · ")}
                      </div>
                    </Show>
                  </>
                )}
              </Show>
              <Show when={adaptiveLevels() > 1}>
                <div>Adaptive streaming: {adaptiveLevels()} quality levels</div>
              </Show>
              <div>
                Local buffer:{" "}
                {bufferAheadSecs() === null ? "Not measured" : `${bufferAheadSecs()}s`}
              </div>
              <div>
                Local dropped frames: {droppedFrames() ?? "Not reported"}
                {droppedFrames() !== null && decodedFrames()
                  ? ` (${(((droppedFrames() ?? 0) / (decodedFrames() || 1)) * 100).toFixed(1)} %)`
                  : ""}
              </div>
              <div>
                Night Mode EQ:{" "}
                {nightMode() && audioCtx
                  ? "Active"
                  : nightMode()
                    ? "Requested; processing unavailable"
                    : "Off"}
              </div>
              <div>Local speed: {playbackRate()}x</div>
            </Show>
            <Show when={sourceFile()}>
              {(file) => (
                <>
                  <div>Source video: {file().video || "None"}</div>
                  <div>Source audio: {file().audio || "None"}</div>
                  <div>Source file: {file().file}</div>
                </>
              )}
            </Show>
            <div>Selected audio stream: {selectedAudioIndex() ?? "None"}</div>
            <div>Server audio sync: {playbackData()?.audioOffsetMs ?? 0} ms</div>
            <div>
              Requested quality limit: {quality() ? `${quality() / 1000000} Mbps` : "Automatic"}
            </div>
            <Show when={isCasting() && castProfile()}>
              <div>
                Receiver limit: {castProfile()?.maxHeight}p ({castProfile()?.source}); bitrate
                limit: {quality() ? `${quality() / 1000000} Mbps` : "Automatic"}. Network and server
                limits are reported separately below.
              </div>
            </Show>
            <Show when={diagnosticsError()}>
              <p role="alert">{diagnosticsError()}</p>
            </Show>
            <Show when={diagnostics()}>
              {(server) => (
                <>
                  <div>
                    Session request network:{" "}
                    {server().network === "tailnetDirect"
                      ? "Tailscale (route not measured)"
                      : server().network}
                  </div>
                  <div>Server profile: {server().profileName}</div>
                  <Show
                    when={server().isHls}
                    fallback={<div>Original quality; server transcoding not used</div>}
                  >
                    <Show
                      when={server().transcode}
                      fallback={<div>Transcode runtime: unavailable</div>}
                    >
                      {(runtime) => (
                        <>
                          <div>
                            {runtime().processRunning ? "Active backend" : "Last backend"}:{" "}
                            {runtime().backend}
                          </div>
                          <Show when={runtime().videoOutput}>
                            <div>Server sends video: {runtime().videoOutput}</div>
                          </Show>
                          <Show when={runtime().audioOutput}>
                            <div>Server sends audio: {runtime().audioOutput}</div>
                          </Show>
                          <div>
                            FFmpeg:{" "}
                            {runtime().processRunning
                              ? runtime().throttled
                                ? "Paused ahead of playback"
                                : "Running"
                              : runtime().lastExitFailed
                                ? "Exited with an error"
                                : "Not running; buffered segments may remain"}
                          </div>
                          <div>
                            {runtime().renditionCount > 1
                              ? `Adaptive streaming: ${runtime().renditionCount} quality levels; player selects quality`
                              : "One quality level; automatic switching unavailable"}
                          </div>
                          <Show when={isCasting() && runtime().renditionCount === 1}>
                            <p>
                              If playback keeps buffering, select a lower quality limit in the
                              player.
                            </p>
                          </Show>
                          <div>Transcode restarts: {runtime().restarts}</div>
                        </>
                      )}
                    </Show>
                  </Show>
                </>
              )}
            </Show>
          </div>
        </div>
      </Show>

      <Show
        when={
          props.onPlayNext &&
          (nextEpisode() || nextError()) &&
          (ended() || (duration() > 0 && duration() - currentTime() <= 30))
        }
      >
        <aside
          aria-label="Up next"
          style={{
            position: "absolute",
            right: "24px",
            bottom: "160px",
            padding: "16px",
            background: "#17191f",
            color: "white",
            "z-index": 10006,
            "max-width": "min(360px, 90vw)",
          }}
        >
          <Show when={nextError()}>
            <p role="alert">{nextError()}</p>
            <Button onClick={() => loadNext(mediaItemId())}>Retry next episode</Button>
          </Show>
          <Show when={nextEpisode()}>
            {(episode) => (
              <>
                <h2>Up next</h2>
                <Show
                  when={
                    episode().posterId
                      ? `/api/v1/images/${episode().posterId}?w=480`
                      : frameUrl({ ...episode(), kind: episode().kind ?? "episode" }, false)
                  }
                >
                  {(src) => (
                    <img
                      src={src()}
                      alt=""
                      style={{
                        width: "100%",
                        "aspect-ratio": "16 / 9",
                        "object-fit": "cover",
                        "border-radius": "var(--radius-sm)",
                        background: "#000",
                      }}
                      onError={(e) => {
                        e.currentTarget.style.display = "none";
                      }}
                    />
                  )}
                </Show>
                <p>{episode().title}</p>
                <Button
                  disabled={
                    startingNext() ||
                    castConnecting() ||
                    changingQuality() ||
                    (isCasting() && !receiverAutoplaySupported())
                  }
                  onClick={playNextEpisode}
                >
                  Play next episode
                </Button>
                <label style={{ display: "block" }}>
                  <input
                    type="checkbox"
                    disabled={isCasting() && !receiverAutoplaySupported()}
                    checked={autoplayNext()}
                    onChange={(event) => {
                      setAutoplayNext(event.currentTarget.checked);
                    }}
                  />
                  Automatically play next episode
                </label>
              </>
            )}
          </Show>
        </aside>
      </Show>

      {/* Player Header Overlay */}
      <div
        class="mbl-player-header"
        style={{
          position: "absolute",
          top: 0,
          left: 0,
          right: 0,
          "z-index": 20,
          background: "linear-gradient(to bottom, rgba(0, 0, 0, 0.85) 0%, transparent 100%)",
          display: "flex",
          "align-items": "center",
          "justify-content": "space-between",
          opacity: showControls() ? 1 : 0,
          transition: "opacity 0.3s ease",
          "pointer-events": showControls() ? "auto" : "none",
        }}
      >
        <div
          class="mbl-player-heading"
          style={{ display: "flex", "align-items": "center", gap: "16px" }}
        >
          <button
            type="button"
            onClick={() => {
              if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
              setMinimized(true);
            }}
            aria-label="Keep playing and browse MBL"
            title="Keep playing and browse MBL"
            style={{
              background: "rgba(255, 255, 255, 0.1)",
              border: "none",
              color: "#fff",
              width: "40px",
              height: "40px",
              "border-radius": "var(--radius-full)",
              cursor: "pointer",
              display: "flex",
              "align-items": "center",
              "justify-content": "center",
              "font-size": "20px",
            }}
          >
            &larr;
          </button>
          <button
            type="button"
            onClick={handleClose}
            aria-label="Stop playback"
            title="Stop playback (Esc)"
            style={{
              background: "rgba(255, 255, 255, 0.1)",
              border: "none",
              color: "#fff",
              width: "40px",
              height: "40px",
              "border-radius": "var(--radius-full)",
              cursor: "pointer",
              "font-size": "16px",
            }}
          >
            ✕
          </button>
          <div class="mbl-player-title">
            <div style={{ "font-size": "18px", "font-weight": "700", color: "#fff" }}>
              {mediaTitle() || "Now playing"}
            </div>
            {mediaItemId() === props.itemId && props.subtitle && (
              <div style={{ "font-size": "13px", color: "var(--text-muted)" }}>
                {props.subtitle}
              </div>
            )}
          </div>
        </div>

        <div style={{ display: "flex", "align-items": "center", gap: "10px" }}>
          <button
            type="button"
            disabled={isCasting()}
            onClick={toggleNightMode}
            title="Toggle night mode (n)"
            style={{
              background: nightMode() ? "var(--accent)" : "rgba(255, 255, 255, 0.15)",
              color: "#fff",
              border: "none",
              padding: "6px 12px",
              "border-radius": "var(--radius-sm)",
              "font-size": "12px",
              "font-weight": "600",
              cursor: "pointer",
            }}
          >
            Night mode
          </button>
          <button
            type="button"
            onClick={() => setShowXRay(!showXRay())}
            title="X-Ray: cast and scene"
            aria-pressed={showXRay()}
            style={{
              background: showXRay() ? "var(--accent)" : "rgba(255, 255, 255, 0.15)",
              color: "#fff",
              border: "none",
              padding: "6px 10px",
              "border-radius": "var(--radius-sm)",
              "font-size": "12px",
              "font-weight": "600",
              cursor: "pointer",
            }}
          >
            X-Ray
          </button>
          <button
            type="button"
            onClick={() => setShowClip(!showClip())}
            title="Make a clip"
            aria-pressed={showClip()}
            style={{
              background: showClip() ? "var(--accent)" : "rgba(255, 255, 255, 0.15)",
              color: "#fff",
              border: "none",
              padding: "6px 10px",
              "border-radius": "var(--radius-sm)",
              "font-size": "12px",
              "font-weight": "600",
              cursor: "pointer",
            }}
          >
            Clip
          </button>
          <select
            class="mbl-player-sleep"
            aria-label="Sleep timer"
            title="Sleep timer"
            value={String(sleepChoice())}
            onChange={(e) => chooseSleep(Number(e.currentTarget.value) as SleepChoice)}
            style={{
              background: sleepChoice() !== 0 ? "var(--accent)" : "rgba(255, 255, 255, 0.15)",
              color: "#fff",
              border: "none",
              padding: "6px 8px",
              "border-radius": "var(--radius-sm)",
              "font-size": "12px",
            }}
          >
            <For each={SLEEP_CHOICES}>
              {(choice) => (
                <option value={String(choice)} style={{ color: "#000" }}>
                  {choice === 0
                    ? "Sleep timer: off"
                    : choice === -1
                      ? "Stop at the end"
                      : `Stop in ${choice} min`}
                </option>
              )}
            </For>
          </select>
          <button
            type="button"
            onClick={() => setShowStats(!showStats())}
            title="Stats for Nerds (s)"
            style={{
              background: showStats() ? "var(--accent)" : "rgba(255, 255, 255, 0.15)",
              color: "#fff",
              border: "none",
              padding: "6px 10px",
              "border-radius": "var(--radius-sm)",
              "font-size": "12px",
              cursor: "pointer",
            }}
          >
            📊
          </button>
        </div>
      </div>

      {/* Bottom Controls Overlay */}
      <div
        class="mbl-player-controls"
        style={{
          position: "absolute",
          bottom: 0,
          left: 0,
          right: 0,
          "z-index": 20,
          background: "linear-gradient(to top, rgba(0, 0, 0, 0.95) 0%, transparent 100%)",
          display: "flex",
          "flex-direction": "column",
          gap: "12px",
          opacity: showControls() ? 1 : 0,
          transition: "opacity 0.3s ease",
          "pointer-events": showControls() ? "auto" : "none",
        }}
      >
        {/* Scrubber timeline with chapter markers */}
        <div
          style={{ position: "relative", display: "flex", "align-items": "center", gap: "12px" }}
        >
          <span
            style={{ "font-size": "12px", color: "#fff", "font-variant-numeric": "tabular-nums" }}
          >
            {formatTime(currentTime())}
          </span>
          <div style={{ position: "relative", flex: 1, display: "flex", "align-items": "center" }}>
            <input
              type="range"
              min={0}
              max={duration() || 100}
              step={0.5}
              value={pendingCastSeek() ?? currentTime()}
              aria-label={isAudioOnly() ? "Seek audio" : "Seek video"}
              onPointerMove={(event) => {
                const rect = event.currentTarget.getBoundingClientRect();
                if (rect.width > 0 && duration() > 0)
                  setPreviewTime(
                    Math.max(0, Math.min(1, (event.clientX - rect.left) / rect.width)) *
                      duration() *
                      1000,
                  );
              }}
              onPointerLeave={() => setPreviewTime(null)}
              onFocus={(event) => setPreviewTime(Number(event.currentTarget.value) * 1000)}
              onBlur={() => {
                setPreviewTime(null);
                setPendingCastSeek(null);
              }}
              onInput={(event) => {
                if (needsCastSeekPreparation())
                  setPendingCastSeek(Number(event.currentTarget.value));
                else handleSeek(event);
                setPreviewTime(Number(event.currentTarget.value) * 1000);
              }}
              onChange={(event) => {
                if (needsCastSeekPreparation()) handleSeek(event);
                setPendingCastSeek(null);
              }}
              style={{
                width: "100%",
                height: "6px",
                cursor: "pointer",
                "accent-color": "var(--accent)",
              }}
            />
            <Show when={!isAudioOnly() && previewTime() !== null && playbackData()?.partId}>
              <div
                style={{
                  position: "absolute",
                  bottom: "24px",
                  "z-index": 2,
                  left: `clamp(85px, ${Math.max(0, Math.min(100, ((previewTime() ?? 0) / ((duration() || 1) * 1000)) * 100))}%, calc(100% - 85px))`,
                  transform: "translateX(-50%)",
                }}
              >
                <TrickplayPreview
                  partId={playbackData()?.partId ?? 0}
                  timeMs={previewTime() ?? 0}
                />
              </div>
            </Show>
            {/* Chapter ticks */}
            <Show when={duration() > 0}>
              <For each={currentMarkers().filter((m) => m.kind === "chapter")}>
                {(chap) => {
                  const pct = (chap.startMs / 1000 / duration()) * 100;
                  return (
                    <div
                      title={chap.title || "Chapter"}
                      style={{
                        position: "absolute",
                        left: `${pct}%`,
                        width: "2px",
                        height: "10px",
                        background: "rgba(255, 255, 255, 0.7)",
                        "pointer-events": "none",
                      }}
                    />
                  );
                }}
              </For>
            </Show>
          </div>
          <span
            style={{
              "font-size": "12px",
              color: "var(--text-muted)",
              "font-variant-numeric": "tabular-nums",
            }}
          >
            {formatTime(duration())}
          </span>
        </div>

        {/* Buttons Row */}
        <div
          class="mbl-player-button-row"
          style={{ display: "flex", "align-items": "center", "justify-content": "space-between" }}
        >
          <div class="mbl-player-transport" style={{ display: "flex", "align-items": "center" }}>
            <button
              type="button"
              onClick={togglePlay}
              title={isPlaying() ? "Pause (Space)" : "Play (Space)"}
              style={{
                background: "transparent",
                border: "none",
                color: "#fff",
                "font-size": "24px",
                cursor: "pointer",
                padding: "4px",
              }}
            >
              {isPlaying() ? "⏸" : "▶"}
            </button>
            <button
              type="button"
              onClick={() => {
                seekTo(Math.max(0, currentTime() - 10));
              }}
              style={{
                background: "transparent",
                border: "none",
                color: "#ccc",
                "font-size": "14px",
                cursor: "pointer",
              }}
            >
              ↺ 10s
            </button>
            <button
              type="button"
              onClick={() => {
                seekTo(Math.min(duration() || 0, currentTime() + 10));
              }}
              style={{
                background: "transparent",
                border: "none",
                color: "#ccc",
                "font-size": "14px",
                cursor: "pointer",
              }}
            >
              10s ↻
            </button>

            {/* Volume */}
            <div
              style={{
                display: "flex",
                "align-items": "center",
                gap: "8px",
                "margin-left": "10px",
              }}
            >
              <button
                type="button"
                onClick={toggleMute}
                style={{
                  background: "transparent",
                  border: "none",
                  color: "#ccc",
                  cursor: "pointer",
                }}
              >
                {isMuted() || volume() === 0 ? "🔇" : "🔊"}
              </button>
              <input
                type="range"
                min={0}
                max={1}
                step={0.05}
                value={isMuted() ? 0 : volume()}
                onInput={handleVolumeChange}
                style={{ width: "70px", height: "4px", cursor: "pointer", "accent-color": "#fff" }}
              />
            </div>
          </div>

          <div
            class="mbl-player-options"
            style={{ display: "flex", "align-items": "center", position: "relative" }}
          >
            <button
              type="button"
              class="mbl-player-settings-toggle"
              aria-expanded={showSettingsSheet()}
              onClick={() => {
                setShowSubtitlesMenu(false);
                setShowSpeedMenu(false);
                setShowSettingsSheet(!showSettingsSheet());
              }}
            >
              Settings
            </button>
            <div class="mbl-player-settings" classList={{ open: showSettingsSheet() }}>
              <button
                type="button"
                class="mbl-player-settings-close"
                onClick={() => {
                  setShowSubtitleSettings(false);
                  setShowSettingsSheet(false);
                }}
              >
                Done
              </button>
              <div class="mbl-player-settings-group">
                <Show when={(playbackData()?.audioTracks?.length ?? 0) > 0}>
                  <label for="player-audio-track">Audio track</label>
                  <select
                    id="player-audio-track"
                    value={selectedAudioIndex()}
                    disabled={
                      loading() ||
                      changingQuality() ||
                      castConnecting() ||
                      (isCasting() && !receiverAutoplaySupported())
                    }
                    onChange={(event) => {
                      const select = event.currentTarget;
                      void changeAudioTrack(Number(select.value)).finally(() => {
                        select.value = String(selectedAudioIndex() ?? "");
                      });
                    }}
                  >
                    <For each={playbackData()?.audioTracks}>
                      {(track) => (
                        <option value={track.index}>
                          {track.title || track.language || `Track ${track.index}`} · {track.codec}
                          {track.channels ? ` · ${track.channels}ch` : ""}
                        </option>
                      )}
                    </For>
                  </select>
                </Show>
                <Show when={isAudioOnly() && !props.speedKey}>
                  <label for="player-crossfade">Crossfade</label>
                  <select
                    id="player-crossfade"
                    value={crossfade()}
                    onChange={(event) => {
                      const seconds = Number(event.currentTarget.value);
                      setCrossfadeSeconds(seconds);
                      setCrossfade(crossfadeSeconds());
                    }}
                  >
                    <For each={CROSSFADE_CHOICES}>
                      {(seconds) => (
                        <option value={seconds}>{seconds === 0 ? "Off" : `${seconds} s`}</option>
                      )}
                    </For>
                  </select>
                </Show>
                <Show when={!isAudioOnly()}>
                  <label for="player-quality">Quality limit</label>
                  <select
                    id="player-quality"
                    value={quality()}
                    disabled={
                      loading() ||
                      changingQuality() ||
                      castConnecting() ||
                      (isCasting() && !receiverAutoplaySupported())
                    }
                    onChange={(event) => {
                      const select = event.currentTarget;
                      setAutoCap(0);
                      stallWatch.reset();
                      void changeQuality(Number(select.value)).finally(() => {
                        select.value = String(quality());
                      });
                    }}
                  >
                    <option value={0}>
                      {autoCap() > 0
                        ? `Automatic (now ${formatKbps(autoCap() / 1000)})`
                        : "Automatic"}
                    </option>
                    <option value={2000000}>2 Mbps</option>
                    <option value={4000000}>4 Mbps</option>
                    <option value={8000000}>8 Mbps</option>
                    <option value={20000000}>20 Mbps</option>
                  </select>
                </Show>
                <label for="player-audio-delay">Audio sync (− earlier, + later)</label>
                <select
                  id="player-audio-delay"
                  value={audioSyncMs()}
                  disabled={
                    loading() ||
                    changingQuality() ||
                    castConnecting() ||
                    (isCasting() && !receiverAutoplaySupported())
                  }
                  onChange={(event) => {
                    const select = event.currentTarget;
                    void changeAudioSync(Number(select.value)).finally(() => {
                      select.value = String(audioSyncMs());
                    });
                  }}
                >
                  <For
                    each={Array.from(
                      new Set([
                        -10000,
                        -5000,
                        -2000,
                        -1000,
                        -500,
                        -250,
                        -100,
                        0,
                        100,
                        250,
                        500,
                        1000,
                        2000,
                        5000,
                        10000,
                        audioSyncMs(),
                      ]),
                    )}
                  >
                    {(milliseconds) => <option value={milliseconds}>{milliseconds} ms</option>}
                  </For>
                </select>
                <Show when={subtitleChoices().length > 0}>
                  <span>Subtitles</span>
                  <div class="mbl-player-menu-anchor">
                    <button
                      type="button"
                      class="mbl-player-sub-settings-toggle"
                      aria-expanded={showSubtitleSettings()}
                      onClick={() => {
                        setShowSubtitlesMenu(false);
                        setShowSpeedMenu(false);
                        setShowSubtitleSettings(!showSubtitleSettings());
                      }}
                    >
                      Subtitle settings
                    </button>
                    <Show when={showSubtitleSettings()}>
                      <div class="mbl-player-menu mbl-player-sub-settings">
                        <SubtitleOptions
                          style={subtitleStyle()}
                          onChange={updateSubtitleStyle}
                          hideMatchSpeech={isCasting()}
                        />
                      </div>
                    </Show>
                  </div>
                </Show>
              </div>
            </div>
            {/* Speed Selector */}
            <div class="mbl-player-menu-anchor">
              <button
                type="button"
                disabled={isCasting()}
                onClick={() => {
                  setShowSubtitlesMenu(false);
                  setShowSubtitleSettings(false);
                  setShowSpeedMenu(!showSpeedMenu());
                }}
                style={{
                  background: "rgba(255, 255, 255, 0.1)",
                  border: "none",
                  color: "#fff",
                  padding: "6px 10px",
                  "border-radius": "var(--radius-sm)",
                  cursor: "pointer",
                  "font-size": "12px",
                  "font-weight": "bold",
                }}
              >
                {playbackRate()}x
              </button>
              <Show when={showSpeedMenu()}>
                <div
                  class="mbl-player-menu"
                  style={{
                    position: "absolute",
                    bottom: "40px",
                    right: 0,
                    background: "rgba(20, 20, 20, 0.95)",
                    border: "1px solid var(--border)",
                    "border-radius": "var(--radius-md)",
                    padding: "6px 0",
                    width: "80px",
                    "z-index": 10002,
                  }}
                >
                  <For each={props.speedKey ? SPEEDS : [0.5, 0.75, 1.0, 1.25, 1.5, 2.0]}>
                    {(rate) => (
                      <button
                        type="button"
                        onClick={() => handleSetSpeed(rate)}
                        style={{
                          display: "block",
                          width: "100%",
                          padding: "6px 12px",
                          "text-align": "center",
                          background: playbackRate() === rate ? "var(--accent)" : "transparent",
                          color: "#fff",
                          border: "none",
                          cursor: "pointer",
                          "font-size": "12px",
                        }}
                      >
                        {rate}x
                      </button>
                    )}
                  </For>
                </div>
              </Show>
            </div>

            {/* Subtitles Menu */}
            <Show when={subtitleChoices().length > 0}>
              <div class="mbl-player-menu-anchor">
                <button
                  type="button"
                  aria-label="Subtitle tracks"
                  disabled={loading() || changingQuality() || castConnecting()}
                  onClick={() => {
                    setShowSpeedMenu(false);
                    setShowSubtitleSettings(false);
                    setShowSubtitlesMenu(!showSubtitlesMenu());
                  }}
                  style={{
                    background:
                      selectedSubtitleIndex() >= 0 ? "var(--accent)" : "rgba(255,255,255,0.1)",
                    border: "none",
                    color: "#fff",
                    padding: "6px 12px",
                    "border-radius": "var(--radius-sm)",
                    cursor: "pointer",
                    "font-size": "13px",
                    "font-weight": "600",
                  }}
                >
                  CC
                </button>
                <Show when={showSubtitlesMenu()}>
                  <div
                    class="mbl-player-menu"
                    style={{
                      position: "absolute",
                      bottom: "40px",
                      right: 0,
                      background: "rgba(20, 20, 20, 0.95)",
                      border: "1px solid var(--border)",
                      "border-radius": "var(--radius-md)",
                      padding: "8px 0",
                      width: "200px",
                      "z-index": 10002,
                    }}
                  >
                    <button
                      type="button"
                      onClick={() => selectSubtitle(-1)}
                      style={{
                        display: "block",
                        width: "100%",
                        padding: "8px 14px",
                        "text-align": "left",
                        background:
                          selectedSubtitleIndex() === -1 ? "var(--accent-light)" : "transparent",
                        color: selectedSubtitleIndex() === -1 ? "var(--accent)" : "#fff",
                        border: "none",
                        cursor: "pointer",
                        "font-size": "13px",
                      }}
                    >
                      Off
                    </button>
                    <For each={subtitleChoices()}>
                      {(sub) => (
                        <button
                          type="button"
                          onClick={() => selectSubtitle(sub.index)}
                          style={{
                            display: "block",
                            width: "100%",
                            padding: "8px 14px",
                            "text-align": "left",
                            background:
                              selectedSubtitleIndex() === sub.index
                                ? "var(--accent-light)"
                                : "transparent",
                            color: selectedSubtitleIndex() === sub.index ? "var(--accent)" : "#fff",
                            border: "none",
                            cursor: "pointer",
                            "font-size": "13px",
                          }}
                        >
                          {sub.title || sub.language || `Track ${sub.index}`}
                          {sub.isForced ? " (Forced)" : ""}
                          {sub.requiresTranscode ? " (video conversion)" : ""}
                        </button>
                      )}
                    </For>
                    <Show when={subtitlesAvailable() && !isCasting()}>
                      <button
                        type="button"
                        onClick={() => {
                          setShowSubtitlesMenu(false);
                          setFindingSubtitles(true);
                        }}
                        style={{
                          display: "block",
                          width: "100%",
                          padding: "8px 14px",
                          "text-align": "left",
                          background: "transparent",
                          color: "#fff",
                          border: "none",
                          "border-top": "1px solid var(--border)",
                          cursor: "pointer",
                          "font-size": "13px",
                        }}
                      >
                        Find subtitles…
                      </button>
                    </Show>
                  </div>
                </Show>
              </div>
            </Show>

            <button
              type="button"
              onClick={() => setChatOpen((open) => !open)}
              aria-pressed={chatOpen()}
              aria-label="Chat"
              title="Chat"
              style={{
                background: chatOpen() ? "var(--accent)" : "transparent",
                border: "none",
                color: "#fff",
                cursor: "pointer",
                padding: "4px 8px",
                "border-radius": "var(--radius-sm)",
                display: "inline-flex",
                "align-items": "center",
                gap: "6px",
              }}
            >
              {/* An SVG, not an emoji: many Linux browsers have no emoji font. */}
              <AppIcon name="chat" size={18} />
              <span class="mbl-desktop-only" style={{ "font-size": "13px" }}>
                Chat
              </span>
            </button>

            {/* Chromecast / Remote Playback Button (M12) */}
            <Show when={isCastAvailable()}>
              <button
                type="button"
                onClick={handleCast}
                disabled={castConnecting() || changingQuality()}
                title={
                  isCasting()
                    ? `Casting to ${castDevice() || "Chromecast"}`
                    : "Cast to TV (Chromecast)"
                }
                style={{
                  background: isCasting() ? "var(--accent)" : "transparent",
                  border: "none",
                  color: "#fff",
                  "font-size": "18px",
                  cursor: "pointer",
                  padding: "4px 8px",
                  "border-radius": "var(--radius-sm)",
                  display: "flex",
                  "align-items": "center",
                  "justify-content": "center",
                }}
              >
                ⎚
              </button>
            </Show>

            <button
              type="button"
              onClick={toggleFullscreen}
              title="Fullscreen (f)"
              style={{
                background: "transparent",
                border: "none",
                color: "#fff",
                "font-size": "18px",
                cursor: "pointer",
                padding: "4px",
              }}
            >
              ⛶
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

export default Player;
