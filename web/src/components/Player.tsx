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
import { apiErrorMessage } from "../api/errors";
import { findNextEpisode, type Episode as NextEpisode } from "../api/nextEpisode";
import type { components } from "../api/schema";
import { useOptionalAuth } from "../context/AuthContext";
import type { PlayRequest } from "../context/PlayerContext";
import { useTheme } from "../context/ThemeContext";
import { AMBIENT_LABELS } from "../utils/ambient";
import { audioGraph, existingAudioGraph, wakeAudioGraph } from "../utils/audioGraph";
import { lowerCap, StallWatch } from "../utils/autoQuality";
import { setBackingTrack } from "../utils/backingTrack";
import { type BrowserLogDetails, browserLogs } from "../utils/browserLogs";
import { type CastMediaOptions, castManager } from "../utils/cast";
import { castDiagnostics } from "../utils/castDiagnostics";
import { castMetadataFor } from "../utils/castMetadata";
import { type CastProfileSelection, requireVideo, SAFE_CAST_PROFILE } from "../utils/castProfile";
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
import type { createHlsRecovery } from "../utils/hlsRecovery";
import { takeRoomWish } from "../utils/karaokeRoom";
import { startLocalRemote } from "../utils/localRemote";
import { lyricsOffsetChoices, lyricsOffsetLabel } from "../utils/lyricsTiming";
import {
  connectMediaSession,
  hasMediaSession,
  setMediaSessionInfo,
  setMediaSessionPosition,
} from "../utils/mediaSession";
import { mediaErrorDetails } from "../utils/playbackErrors";
import { resetAutoplay, SLEEP_CHOICES, type SleepChoice } from "../utils/sleepGuard";
import { subtitleSearchAvailable } from "../utils/subtitleSearch";
import { subtitleUrl } from "../utils/subtitleUrl";
import type { WatchGroupRef } from "../utils/syncPlay";
import { createTimedSignal } from "../utils/timedSignal";
import {
  nextVisualizerStyle,
  setVisualizerStyle,
  VISUALIZER_LABELS,
  VISUALIZER_STYLES,
  type VisualizerStyle,
  visualizerStyle,
} from "../utils/visualizer";
import {
  effectiveVocalLevel,
  nextVocalLevel,
  setVocalCut,
  storedVocalLevel,
  storeVocalLevel,
  VOCAL_LABELS,
  type VocalLevel,
  vocalLevels,
} from "../utils/vocalCut";
import ClipMaker from "./ClipMaker";
import CompanionReactions from "./CompanionReactions";
import LyricsPanel, { type LyricsViewMode, lyricsViewMode, setLyricsViewMode } from "./LyricsPanel";
import PlayerXRay from "./PlayerXRay";
import { useAmbient } from "./player/Ambient";
import { createHls } from "./player/createHls";
import KaraokeHost, { carriedRoom, carryRoomToNextTitle } from "./player/KaraokeHost";
import type { KaraokeSong } from "./player/KaraokeNotes";
import KeyControl from "./player/KeyControl";
import MadeKaraokeFile from "./player/MadeKaraokeFile";
import MakeKaraokeFile from "./player/MakeKaraokeFile";
import { MusicVisualizer } from "./player/MusicVisualizer";
import { CoverBackdrop, useNowPlaying } from "./player/NowPlaying";
import { formatKbps, PlayerStatsPanel, usePlayerStats } from "./player/PlayerStats";
import RejectUsdbFile from "./player/RejectUsdbFile";
import { StillWatching } from "./player/StillWatching";
import { firstTvRow, type TvTrackRow, TvTracks, tvActionRows, tvActions } from "./player/TvTracks";
import { UpNext } from "./player/UpNext";
import { useKey } from "./player/useKey";
import { useNightAudio } from "./player/useNightAudio";
import { useSleepGuard } from "./player/useSleepGuard";
import { canImprove, stemsLabel, useStems } from "./player/useStems";
import { useWatchTogether } from "./player/useWatchTogether";
import SubtitleOptions from "./SubtitleOptions";
import TrickplayPreview from "./TrickplayPreview";
import { AppIcon, Button, Row } from "./ui";
import WatchTogetherBar from "./WatchTogetherBar";

const SubtitleSearch = lazy(() => import("./SubtitleSearch"));
/** The lyrics layouts in the order the TV list and the settings show them. */
const LYRICS_MODES: readonly LyricsViewMode[] = ["off", "inline", "karaoke"];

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
  /** `castFirst`: the next title plays on the connected TV, as the current one did. */
  onQueueStep?: (delta: number, castFirst?: boolean) => boolean;
  /** Quality limit in bit/s chosen before playback; 0 or undefined is automatic. */
  maxBitrate?: number;
  /** Go straight to the Cast chooser instead of starting a local stream first. */
  castFirst?: boolean;
  /** Pause at this position (the end of a clip), in ms. */
  clipEndMs?: number;
  /** Watch in step with a group: play, pause and seek go through the group. */
  watchGroup?: WatchGroupRef;
  /** Start in karaoke (the song book's Sing), whatever lyrics view was chosen last. */
  karaoke?: boolean;
}

/** This browser's choice for ad breaks in recordings: skip them, or show a button. */
const SKIP_ADS_KEY = "mbl.skipAds";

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

  const theme = useTheme();
  const { subtitleStyle, nightMode, setNightMode, audioOffsetMs, setAudioOffsetMs } = theme;
  const nightAudio = useNightAudio({
    video: () => videoRef,
    nightMode,
    setNightMode,
    isCasting: () => isCasting(),
  });
  const toggleNightMode = nightAudio.toggle;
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
  // Cover, album and artist of a playing track (music only).
  const nowPlaying = useNowPlaying(() => (isAudioOnly() ? mediaItemId() : null));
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
  // The music visualiser behind the audio view; it reads the shared audio graph, which is
  // made the first time a style is chosen (a click) or a track plays with one chosen.
  const [visualizer, setVisualizer] = createSignal<VisualizerStyle>(visualizerStyle());
  const [analyser, setAnalyser] = createSignal<AnalyserNode | null>(null);
  const attachVisualizer = () => {
    if (!videoRef || isCasting() || visualizer() === "off" || !isAudioOnly()) return;
    const graph = audioGraph(videoRef);
    wakeAudioGraph(graph);
    setAnalyser(graph?.analyser ?? null);
  };
  const ambient = useAmbient(
    () => videoRef,
    () => !isAudioOnly() && !isCasting() && !minimized(),
    () => true,
  );
  // Karaoke's "quieter vocals": a centre cut in the shared audio graph (`utils/vocalCut`), or
  // the backing track HTDemucs separated on the server (`utils/backingTrack`).
  const stems = useStems(() => (isAudioOnly() ? mediaItemId() : null));
  const [vocalsChoice, setVocals] = createSignal<VocalLevel>(storedVocalLevel());
  const vocals = () => effectiveVocalLevel(vocalsChoice(), stems.ready());
  // Another key: the server makes the song, or its backing track, in it.
  const songKey = useKey(
    () => (isAudioOnly() && !isCasting() ? mediaItemId() : null),
    () => (vocals() === "backing" ? "backing" : "song"),
  );
  const applyVocals = () => {
    if (!videoRef || isCasting() || !isAudioOnly()) return;
    const level = vocals();
    const inKey = songKey.url();
    if (level === "normal" && !inKey && !existingAudioGraph(videoRef)) return;
    const graph = audioGraph(videoRef);
    if (!graph) return;
    wakeAudioGraph(graph);
    const backing = `/api/v1/items/${mediaItemId()}/karaoke/backing`;
    setBackingTrack(graph, videoRef, inKey ?? (level === "backing" ? backing : null));
    // While the backing is made in the key, the song plays in it with its voice cut.
    const voiceless = inKey ? songKey.track() === "backing" : level === "backing";
    setVocalCut(graph, voiceless ? "normal" : level === "backing" ? "off" : level);
  };
  createEffect(on(songKey.url, () => applyVocals(), { defer: true }));
  // A backing track that becomes ready while "backing" is chosen starts at once.
  createEffect(on(stems.ready, () => applyVocals(), { defer: true }));
  const chooseVocals = (level: VocalLevel) => {
    storeVocalLevel(level);
    setVocals(level);
    applyVocals();
  };
  const chooseVisualizer = (style: VisualizerStyle) => {
    setVisualizerStyle(style);
    setVisualizer(style);
    attachVisualizer();
  };
  const [hasLyrics, setHasLyrics] = createSignal(false);
  // The track's lyrics shift on the server, and a counter that makes the lyrics load again.
  const auth = useOptionalAuth();
  const isAdmin = () => auth?.user()?.isAdmin ?? false;
  const [lyricsOffset, setLyricsOffset] = createSignal(0);
  /** The shift that counts as "On time": where MBL matched the words. */
  const [onTime, setOnTime] = createSignal(0);
  const [usdbFile, setUsdbFile] = createSignal<number | null>(null);
  const [madeFile, setMadeFile] = createSignal<"made" | "rejected" | null>(null);
  const [canMake, setCanMake] = createSignal(false);
  const [lyricsRevision, setLyricsRevision] = createSignal(0);
  /** The song's notes, for singers with a microphone at this device. */
  const [notes, setNotes] = createSignal<KaraokeSong | null>(null);
  const [lyricsOffsetError, setLyricsOffsetError] = createSignal("");
  const changeLyricsOffset = async (offsetMs: number) => {
    setLyricsOffsetError("");
    const result = await client.PUT("/api/v1/items/{id}/lyrics/offset", {
      params: { path: { id: mediaItemId() } },
      body: { offsetMs },
    });
    if (!result.data) {
      setLyricsOffsetError(apiErrorMessage(result.error, "Could not move the lyrics."));
      return;
    }
    setLyricsOffset(result.data.offsetMs);
    setLyricsRevision((n) => n + 1);
  };
  const [lyricsMode, setLyricsMode] = createSignal<LyricsViewMode>(
    props.karaoke ? "karaoke" : lyricsViewMode(),
  );
  const chooseLyricsMode = (mode: LyricsViewMode) => {
    setLyricsViewMode(mode);
    setLyricsMode(mode);
  };
  const inKaraoke = () => isAudioOnly() && hasLyrics() && lyricsMode() === "karaoke";
  // A karaoke room hosted by this player: phones join with its code and sing along.
  // A room the previous title of the queue handed over stays open for this one.
  const [hostingRoom, setHostingRoom] = createSignal(takeRoomWish() || carriedRoom() !== null);
  /** The room was opened to follow the song on other devices, not for karaoke. */
  const [followRoom, setFollowRoom] = createSignal(carriedRoom()?.follow ?? false);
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
  const { sleepChoice, chooseSleep, askStill, autoAdvance, keepWatching, stopWatching } =
    useSleepGuard({
      pause: () => videoRef?.pause(),
      stop: () => void stopPlayback(),
      play: () => void videoRef?.play().catch(() => {}),
    });
  let clipEnded = false;
  let lastFragKbps: number | null = null;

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
    // A queue (an album, a playlist, a book's parts) goes on on the TV after each title.
    if (!next && props.queueNext?.() && !busy && lastAutoplayLoad !== finish.loadId) {
      lastAutoplayLoad = finish.loadId;
      queueMicrotask(() => {
        if (!disposed && isCasting() && mediaItemId() === finish.itemId) void stepQueue(1);
      });
    }
    if (enabled && next && !busy && lastAutoplayLoad !== finish.loadId) {
      lastAutoplayLoad = finish.loadId;
      queueMicrotask(() => {
        if (!disposed && isCasting() && autoplayNext() && mediaItemId() === finish.itemId)
          void playNextEpisode();
      });
    }
  });

  const stats = usePlayerStats({
    video: () => videoRef,
    hls: () => hlsInstance,
    fragKbps: () => lastFragKbps,
    disposed: () => disposed,
    isCasting,
    playbackData,
    open: showStats,
  });
  const collectLocalStats = stats.collect;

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
      lastHlsError = null;
      const { hls, recovery, start } = createHls({
        video: vid,
        url: streamUrl,
        startMs,
        isActive: (hls) =>
          !disposed &&
          hlsInstance === hls &&
          playbackData()?.sessionId === data.sessionId &&
          !isCasting(),
        hasFailed: () => !!error(),
        position: () => (vid.readyState > 0 ? vid.currentTime : currentTime() || startMs / 1000),
        notice: setRecoveryNotice,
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
        onManifest: (levels) => {
          setAdaptiveLevels(levels);
          setLoading(false);
          if (localAutoplay && !castConnecting()) vid.play().catch(() => {});
        },
        onError: (details, fatal, kind, log) => {
          lastHlsError = details;
          if (log)
            browserLogs.record(fatal ? "error" : "warn", "hls", kind, {
              itemId: mediaItemId(),
              ...details,
              ...mediaErrorDetails(vid),
            });
        },
        onFragmentKbps: (kbps) => {
          lastFragKbps = kbps;
        },
      });
      hlsInstance = hls;
      hlsRecovery = recovery;
      start();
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
    } else if (initialStart > 10000 && !props.watchGroup) {
      // A group member starts where the group is, without asking: the group decides.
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
        case "v":
          if (!isAudioOnly()) break;
          e.preventDefault();
          chooseVisualizer(nextVisualizerStyle(visualizer()));
          break;
        case "y":
          if (!isAudioOnly() || !hasLyrics()) break;
          e.preventDefault();
          chooseLyricsMode(lyricsMode() === "karaoke" ? "inline" : "karaoke");
          break;
        case "t":
          if (!isAudioOnly() || !hasLyrics()) break;
          e.preventDefault();
          chooseLyricsMode(lyricsMode() === "off" ? "inline" : "off");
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
      castManager.showKaraoke(null);
      castManager.disposeSession();
      if (hlsInstance) {
        hlsInstance.destroy();
        hlsInstance = null;
      }
      setAnalyser(null);
      nightAudio.close();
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
          if (selection.audioOnly && result.data.hasVideo) {
            // A speaker cannot show the picture: end the session made for it.
            await stopSession(result.data.sessionId, 0);
            requireVideo(selection, true);
          }
          negotiated = result.data;
          let castMeta: Pick<CastMediaOptions, "kind" | "artist" | "album"> = {};
          try {
            const detail = await client.GET("/api/v1/items/{id}", {
              params: { path: { id: itemId } },
            });
            negotiatedTitle = detail.data?.title || negotiatedTitle;
            castMeta = await castMetadataFor(detail.data);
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
            // Music and audiobooks: the cover, artist and album on the receiver or speaker.
            imageUrl: result.data.coverUrl ?? undefined,
            ...castMeta,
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
    // On the TV the next title goes to the TV too.
    const casting = isCasting() && receiverAutoplaySupported();
    try {
      await stopPlayback();
      if (!disposed && hostingRoom() && props.queueNext) carryRoomToNextTitle();
      if (!disposed) props.onQueueStep?.(delta, casting);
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

  const group = useWatchTogether({
    ref: props.watchGroup,
    video: () => videoRef,
    isCasting: () => isCasting(),
    mediaItemId,
    seekRestartMs: () => playbackData()?.seekRestartMs ?? undefined,
    onPlayNext: (next) => props.onPlayNext?.(next),
  });
  const inGroup = group.inGroup;
  const watchGroup = group.group;
  const followGroup = group.follow;
  const leaveGroup = group.leave;

  const togglePlay = () => {
    if (castConnecting()) return;
    if (inGroup()) {
      const g = watchGroup();
      const position = Math.round(currentTime() * 1000);
      const running = g?.state === "playing" || (g?.state === "waiting" && isPlaying());
      group.send(running ? { type: "pause", positionMs: position } : { type: "play" });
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
    if (inGroup()) {
      group.send({ type: "seek", positionMs: Math.round(targetTime * 1000) });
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
  const [tvButtons, setTvButtons] = createSignal<HTMLButtonElement[]>([]);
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
    rows.unshift(...tvActionRows(tvButtons()));
    // Music seldom has subtitles; then the list shows only the visualiser.
    if (!isAudioOnly() || subtitleChoices().length > 0)
      rows.push({
        kind: "subtitle",
        index: -1,
        label: "Off",
        selected: selectedSubtitleIndex() < 0,
      });
    for (const sub of subtitleChoices())
      rows.push({
        kind: "subtitle",
        index: sub.index,
        label: `${sub.title || sub.language || `Track ${sub.index}`}${sub.isForced ? " (Forced)" : ""}`,
        selected: sub.index === selectedSubtitleIndex(),
      });
    if (isAudioOnly())
      for (const [index, style] of VISUALIZER_STYLES.entries())
        rows.push({
          kind: "visualizer",
          index,
          label: VISUALIZER_LABELS[style],
          selected: style === visualizer(),
        });
    for (const [index, mode] of (ambient.allowed() ? ambient.modes() : []).entries())
      rows.push({
        kind: "ambient",
        index,
        label: AMBIENT_LABELS[mode],
        selected: mode === ambient.mode(),
      });
    if (isAudioOnly() && hasLyrics()) {
      for (const [index, mode] of LYRICS_MODES.entries())
        rows.push({
          kind: "lyrics",
          index,
          label: mode === "karaoke" ? "Karaoke" : mode === "off" ? "Hide lyrics" : "Inline",
          selected: mode === lyricsMode(),
        });
      for (const [index, level] of vocalLevels(stems.ready()).entries())
        rows.push({
          kind: "vocals",
          index,
          label: VOCAL_LABELS[level],
          selected: level === vocals(),
        });
    }
    return rows;
  };
  const openTvTracks = () => {
    setTvButtons(tvActions(playerContainerRef));
    const rows = tvTrackRows();
    const kind = isAudioOnly() ? "visualizer" : "subtitle";
    const current = rows.findIndex((r) => r.kind === kind && r.selected);
    // In karaoke its own actions come first: a room, the next song, singing for points.
    setTvTrackIndex(firstTvRow(tvButtons(), current));
    setTvTracks(true);
  };
  const chooseTvTrack = () => {
    const row = tvTrackRows()[tvTrackIndex()];
    setTvTracks(false);
    if (!row || row.selected) return;
    if (row.kind === "action") tvButtons()[row.index]?.click();
    else if (row.kind === "visualizer") chooseVisualizer(VISUALIZER_STYLES[row.index]);
    else if (row.kind === "ambient") ambient.choose(ambient.modes()[row.index]);
    else if (row.kind === "lyrics") chooseLyricsMode(LYRICS_MODES[row.index]);
    else if (row.kind === "vocals") chooseVocals(vocalLevels(stems.ready())[row.index]);
    else void (row.kind === "audio" ? changeAudioTrack(row.index) : selectSubtitle(row.index));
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

  const adMarkers = () => currentMarkers().filter((m) => m.kind === "ad");
  const activeAdMarker = () => {
    const curMs = currentTime() * 1000;
    // Not in the last second: a skip lands there, and the button would blink.
    return adMarkers().find((m) => curMs >= m.startMs && curMs < m.endMs - 1000);
  };
  const [skipAds, setSkipAds] = createSignal(localStorage.getItem(SKIP_ADS_KEY) === "auto");
  const chooseSkipAds = (auto: boolean) => {
    setSkipAds(auto);
    localStorage.setItem(SKIP_ADS_KEY, auto ? "auto" : "ask");
  };
  // Each break is skipped by itself once, so going back into one shows it. A group follows
  // every seek, so there it is left to the button.
  const skippedAds = new Set<string>();
  createEffect(() => {
    const ad = activeAdMarker();
    if (!ad || !skipAds() || inGroup() || loading() || !isPlaying()) return;
    const key = `${props.itemId}:${ad.startMs}`;
    if (skippedAds.has(key)) return;
    skippedAds.add(key);
    untrack(() => seekTo(ad.endMs / 1000));
  });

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
          <Row gap={3} justify="center">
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
          </Row>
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
            partId={playbackData()?.partId ?? mediaPartId()}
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
        {(current) => (
          <WatchTogetherBar
            group={current()}
            memberId={props.watchGroup?.memberId ?? ""}
            notice={group.notice()}
            onLeave={() => {
              leaveGroup();
              group.setNotice("You left the group; playback goes on here.");
            }}
          />
        )}
      </Show>
      <Show when={!watchGroup() && group.notice()}>
        <p class="mbl-watch-notice" role="status">
          {group.notice()}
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
      <ambient.Backdrop />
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
            if (nightMode()) nightAudio.resume();
            attachVisualizer();
            ambient.attach();
            applyVocals();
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
          if (inGroup()) {
            // The group moves everyone to the next title together.
            group.send({ type: "ended", itemId: mediaItemId() });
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
            if (group.active() && g?.state === "playing" && !group.recentOwnSeek())
              group.send({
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
        <CoverBackdrop src={nowPlaying()?.cover ?? null} />
        <MusicVisualizer style={visualizer} analyser={analyser} />
        <section
          aria-label="Audio playback"
          class="mbl-audio-view"
          classList={{ "with-lyrics": hasLyrics() && lyricsMode() === "inline" }}
          style={{
            position: "absolute",
            inset: 0,
            display: "flex",
            "align-items": "center",
            // A view taller than the room starts at the top instead of running under the bar.
            "justify-content": "safe center",
            gap: "12px",
            // Room for the controls at the bottom.
            "padding-bottom": "120px",
            "pointer-events": "none",
            color: "#fff",
            // Keeps the title readable over the visualiser.
            "text-shadow": "0 1px 10px rgba(0, 0, 0, 0.85)",
          }}
        >
          <Show when={!inKaraoke()}>
            <div class="mbl-audio-info">
              <Show
                when={nowPlaying()?.cover}
                fallback={
                  <Show when={visualizer() === "off" || !analyser()}>
                    <span aria-hidden="true" style={{ "font-size": "64px" }}>
                      ♫
                    </span>
                  </Show>
                }
              >
                {(cover) => <img class="mbl-now-cover" src={cover()} alt="" />}
              </Show>
              <strong style={{ "font-size": "22px" }}>{mediaTitle() || "Audio playback"}</strong>
              <Show
                when={nowPlaying()?.artist || nowPlaying()?.album}
                fallback={<span>Audio only</span>}
              >
                <span style={{ opacity: 0.85 }}>
                  {[nowPlaying()?.artist, nowPlaying()?.album].filter(Boolean).join(" · ")}
                </span>
              </Show>
              <div
                style={{
                  display: "flex",
                  gap: "8px",
                  "align-items": "center",
                  "pointer-events": "auto",
                }}
              >
                <Button
                  variant="ghost"
                  size="sm"
                  title="Visualiser (V)"
                  aria-label={`Visualiser: ${VISUALIZER_LABELS[visualizer()]}`}
                  onClick={() => chooseVisualizer(nextVisualizerStyle(visualizer()))}
                >
                  {visualizer() === "off" ? "Show visualiser" : VISUALIZER_LABELS[visualizer()]}
                </Button>
                <Show when={hasLyrics()}>
                  <Button
                    variant="ghost"
                    size="sm"
                    title="Lyrics (T)"
                    aria-pressed={lyricsMode() !== "off"}
                    onClick={() => chooseLyricsMode(lyricsMode() === "off" ? "inline" : "off")}
                  >
                    {lyricsMode() === "off" ? "Show lyrics" : "Hide lyrics"}
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    title="Karaoke (Y)"
                    onClick={() => chooseLyricsMode("karaoke")}
                  >
                    Karaoke
                  </Button>
                </Show>
                <Show when={!hostingRoom()}>
                  <Button
                    variant="ghost"
                    size="sm"
                    title="Show the song, its progress and the lyrics on a phone or headset"
                    onClick={() => {
                      setFollowRoom(true);
                      setHostingRoom(true);
                    }}
                  >
                    Follow on another device
                  </Button>
                </Show>
              </div>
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
            </div>
          </Show>
          <Show when={inKaraoke()}>
            {/* The title is in the player's top bar; a second copy here ran under its buttons. */}
            <span style={{ "pointer-events": "auto" }}>
              <Button
                variant="ghost"
                size="sm"
                title="Quieter vocals"
                onClick={() => chooseVocals(nextVocalLevel(vocals(), vocalLevels(stems.ready())))}
              >
                {VOCAL_LABELS[vocals()]}
              </Button>
              <Show when={!isCasting()}>
                <KeyControl
                  songKey={songKey}
                  onPress={() => videoRef && wakeAudioGraph(audioGraph(videoRef))}
                />
              </Show>
              <Show when={canMake()}>
                <MakeKaraokeFile
                  itemId={mediaItemId()}
                  onMade={() => {
                    stems.reload();
                    setLyricsRevision((n) => n + 1);
                  }}
                />
              </Show>
              <Show when={stemsLabel(stems.status(), canMake())}>
                {(label) => (
                  <Button
                    variant="ghost"
                    size="sm"
                    title={
                      stems.status()?.error ??
                      "For songs without timed lyrics: takes the singer out and finds the notes, so you can sing for points."
                    }
                    disabled={
                      !stems.status()?.canSeparate ||
                      stems.status()?.state === "queued" ||
                      stems.status()?.state === "running"
                    }
                    onClick={() => void stems.separate()}
                  >
                    {label()}
                  </Button>
                )}
              </Show>
              <Show when={canImprove(stems.status())}>
                <Button
                  variant="ghost"
                  size="sm"
                  title={
                    stems.status()?.error ??
                    "Separate the voice again with the best model. It takes longer; the current backing track plays meanwhile."
                  }
                  onClick={() => void stems.separate("best")}
                >
                  Improve the backing track
                </Button>
              </Show>
              <Show when={!hostingRoom()}>
                <Button
                  variant="ghost"
                  size="sm"
                  title="Let phones join, follow the lyrics and sing for points"
                  data-tv-action=""
                  onClick={() => {
                    setFollowRoom(false);
                    setHostingRoom(true);
                  }}
                >
                  Open karaoke room
                </Button>
              </Show>
            </span>
          </Show>
          <Show when={hostingRoom() && isAudioOnly()}>
            <KaraokeHost
              itemId={mediaItemId()}
              clock={() => (videoRef?.currentTime ?? 0) * 1000}
              playing={isPlaying()}
              keyShift={songKey.playing()}
              media={() => videoRef}
              follow={followRoom()}
              notes={notes()}
              onClose={() => setHostingRoom(false)}
            />
          </Show>
          <LyricsPanel
            itemId={mediaItemId()}
            timeMs={currentTime() * 1000}
            mode={lyricsMode()}
            onSeek={(seconds) => seekTo(seconds)}
            onAvailability={setHasLyrics}
            onTvSong={(song) => castManager.showKaraoke(song)}
            onOffset={(ms, _found, placed) => {
              setOnTime(placed);
              setLyricsOffset(ms);
            }}
            onUsdbFile={setUsdbFile}
            onMadeFile={setMadeFile}
            onCanMake={setCanMake}
            revision={lyricsRevision()}
            onExitKaraoke={() => chooseLyricsMode("inline")}
            clock={() => (videoRef?.currentTime ?? 0) * 1000}
            music={() => videoRef}
            playing={isPlaying()}
            keyShift={songKey.playing()}
            melody={stems.ready()}
            wantNotes={hostingRoom()}
            onNotes={setNotes}
          />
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
              data-tv-action=""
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
              data-tv-action=""
              onClick={() => {
                seekTo(credits().endMs / 1000);
              }}
            >
              Skip credits ›
            </Button>
          </div>
        )}
      </Show>

      <Show when={activeAdMarker()}>
        {(ad) => (
          <div style={{ position: "absolute", bottom: "100px", right: "40px", "z-index": 10000 }}>
            <Button
              variant="primary"
              size="lg"
              data-tv-action=""
              onClick={() => seekTo(ad().endMs / 1000)}
            >
              Skip ads ›
            </Button>
          </div>
        )}
      </Show>

      {/* Stats for Nerds Overlay (M3.8) */}
      <Show when={tvTracks() && !minimized()}>
        <TvTracks rows={tvTrackRows()} focused={tvTrackIndex()} />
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
          <StillWatching reason={why()} onKeepWatching={keepWatching} onStop={stopWatching} />
        )}
      </Show>
      <Show when={showStats()}>
        <PlayerStatsPanel
          stats={stats}
          playbackData={playbackData}
          isCasting={isCasting}
          isAudioOnly={isAudioOnly}
          adaptiveLevels={adaptiveLevels}
          nightEq={() =>
            nightMode() && nightAudio.ready()
              ? "Active"
              : nightMode()
                ? "Requested; processing unavailable"
                : "Off"
          }
          playbackRate={playbackRate}
          selectedAudioIndex={selectedAudioIndex}
          quality={quality}
          castProfile={castProfile}
          onClose={() => setShowStats(false)}
        />
      </Show>

      <Show
        when={
          props.onPlayNext &&
          (nextEpisode() || nextError()) &&
          (ended() || (duration() > 0 && duration() - currentTime() <= 30))
        }
      >
        <UpNext
          episode={nextEpisode()}
          error={nextError()}
          onRetry={() => loadNext(mediaItemId())}
          onPlay={playNextEpisode}
          playDisabled={
            startingNext() ||
            castConnecting() ||
            changingQuality() ||
            (isCasting() && !receiverAutoplaySupported())
          }
          autoplay={autoplayNext()}
          autoplayDisabled={isCasting() && !receiverAutoplaySupported()}
          onAutoplay={setAutoplayNext}
        />
      </Show>

      {/* Player Header Overlay */}
      <div
        class="mbl-player-header"
        classList={{ shown: showControls() }}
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
              color: nightMode() ? "var(--accent-on)" : "#fff",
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
              color: showXRay() ? "var(--accent-on)" : "#fff",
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
              color: showClip() ? "var(--accent-on)" : "#fff",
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
              color: sleepChoice() !== 0 ? "var(--accent-on)" : "#fff",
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
              color: showStats() ? "var(--accent-on)" : "#fff",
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
                <Show when={adMarkers().length > 0}>
                  <label for="player-ads">Ad breaks</label>
                  <select
                    id="player-ads"
                    value={skipAds() ? "auto" : "ask"}
                    onChange={(event) => chooseSkipAds(event.currentTarget.value === "auto")}
                  >
                    <option value="ask">Show a skip button</option>
                    <option value="auto">Skip automatically</option>
                  </select>
                </Show>
                <Show when={isAudioOnly()}>
                  <label for="player-visualizer">Visualiser</label>
                  <select
                    id="player-visualizer"
                    value={visualizer()}
                    onChange={(event) =>
                      chooseVisualizer(event.currentTarget.value as VisualizerStyle)
                    }
                  >
                    <For each={VISUALIZER_STYLES}>
                      {(style) => <option value={style}>{VISUALIZER_LABELS[style]}</option>}
                    </For>
                  </select>
                </Show>
                <ambient.Picker id="player-ambient" />
                <Show when={isAudioOnly() && hasLyrics()}>
                  <label for="player-lyrics-mode">Lyrics</label>
                  <select
                    id="player-lyrics-mode"
                    value={lyricsMode()}
                    onChange={(event) =>
                      chooseLyricsMode(event.currentTarget.value as LyricsViewMode)
                    }
                  >
                    <option value="off">Hidden</option>
                    <option value="inline">Inline</option>
                    <option value="karaoke">Karaoke</option>
                  </select>
                  <label for="player-vocals">Vocals</label>
                  <select
                    id="player-vocals"
                    value={vocals()}
                    onChange={(event) => chooseVocals(event.currentTarget.value as VocalLevel)}
                  >
                    <option value="normal">Normal</option>
                    <option value="quieter">Quieter</option>
                    <option value="off">Off (karaoke)</option>
                    <Show when={stems.ready()}>
                      <option value="backing">Backing track (AI)</option>
                    </Show>
                  </select>
                  <Show when={isAdmin()}>
                    <label
                      for="player-lyrics-offset"
                      title="Moves this track's lyrics and notes for everyone, when they come early or late"
                    >
                      Lyrics timing
                    </label>
                    <select
                      id="player-lyrics-offset"
                      value={lyricsOffset()}
                      onChange={(event) => {
                        const select = event.currentTarget;
                        void changeLyricsOffset(Number(select.value)).finally(() => {
                          select.value = String(lyricsOffset());
                        });
                      }}
                    >
                      <For each={lyricsOffsetChoices(lyricsOffset(), onTime())}>
                        {(ms) => <option value={ms}>{lyricsOffsetLabel(ms - onTime())}</option>}
                      </For>
                    </select>
                    <Show when={lyricsOffsetError()}>
                      <small
                        role="alert"
                        style={{ "grid-column": "1 / -1", color: "var(--danger)" }}
                      >
                        {lyricsOffsetError()}
                      </small>
                    </Show>
                    <Show when={madeFile()}>
                      {(state) => (
                        <div style={{ "grid-column": "1 / -1" }}>
                          <MadeKaraokeFile
                            itemId={mediaItemId()}
                            state={state()}
                            onChanged={() => setLyricsRevision((n) => n + 1)}
                          />
                        </div>
                      )}
                    </Show>
                    <Show when={usdbFile()}>
                      {(file) => (
                        <div style={{ "grid-column": "1 / -1" }}>
                          <RejectUsdbFile
                            itemId={mediaItemId()}
                            file={file()}
                            onRejected={() => setLyricsRevision((n) => n + 1)}
                          />
                        </div>
                      )}
                    </Show>
                  </Show>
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
                          color: playbackRate() === rate ? "var(--accent-on)" : "#fff",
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
                color: chatOpen() ? "var(--accent-on)" : "#fff",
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
                  color: isCasting() ? "var(--accent-on)" : "#fff",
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
