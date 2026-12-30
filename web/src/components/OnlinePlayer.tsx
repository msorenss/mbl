import type Hls from "hls.js";
import { createEffect, createSignal, For, on, onCleanup, onMount, Show } from "solid-js";
import client, { getStoredToken } from "../api/client";
import { apiErrorMessage } from "../api/errors";
import type { components } from "../api/schema";
import { useOptionalAuth } from "../context/AuthContext";
import { useI18n } from "../i18n";
import { directionFor, isBack } from "../tv/spatialNav";
import { AMBIENT_LABELS } from "../utils/ambient";
import { audioGraph, existingAudioGraph, wakeAudioGraph } from "../utils/audioGraph";
import { setBackingTrack } from "../utils/backingTrack";
import { castManager } from "../utils/cast";
import { canCast } from "../utils/hostApp";
import { takeRoomWish } from "../utils/karaokeRoom";
import { lyricsOffsetChoices, lyricsOffsetLabel } from "../utils/lyricsTiming";
import { partToSkip, setSkipsNonMusic, skipsNonMusic } from "../utils/skipNonMusic";
import { canVisualize } from "../utils/visualizer";
import { effectiveVocalLevel, setVocalCut, type VocalLevel, vocalLevels } from "../utils/vocalCut";
import KaraokeFileUpload from "./KaraokeFileUpload";
import LyricsPanel, { type LyricsViewMode, lyricsViewMode, setLyricsViewMode } from "./LyricsPanel";
import { useAmbient } from "./player/Ambient";
import KaraokeHost, { carriedRoom } from "./player/KaraokeHost";
import type { KaraokeSong } from "./player/KaraokeNotes";
import KaraokeVersions from "./player/KaraokeVersions";
import KeyControl from "./player/KeyControl";
import MadeKaraokeFile from "./player/MadeKaraokeFile";
import MakeKaraokeFile from "./player/MakeKaraokeFile";
import OtherUploads from "./player/OtherUploads";
import RejectUsdbFile from "./player/RejectUsdbFile";
import { firstTvRow, type TvTrackRow, TvTracks, tvActionRows, tvActions } from "./player/TvTracks";
import UsdbOffer, { type UsdbFile } from "./player/UsdbOffer";
import { useKey } from "./player/useKey";
import { canImprove, stemsLabel, useStems } from "./player/useStems";
import { useVideoVisualizer } from "./player/VideoVisualizer";
import UsdbKaraoke from "./UsdbKaraoke";
import { Row } from "./ui";
import { Button } from "./ui/Button";

type Source = components["schemas"]["OnlineSource"];
type Session = components["schemas"]["OnlinePlayback"];
type Song = components["schemas"]["OnlineSong"];
type VideoStems = components["schemas"]["VideoStemsSetting"];

/** "sv" → "Swedish" in the viewer's language (the code itself when unknown). */
function languageName(code: string): string {
  try {
    return new Intl.DisplayNames(undefined, { type: "language" }).of(code) ?? code;
  } catch {
    return code;
  }
}
/** 83 → "1:23". */
function clockTime(seconds: number): string {
  const s = Number.isFinite(seconds) ? Math.max(0, Math.floor(seconds)) : 0;
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

const isYoutube = (url: string) =>
  /^https?:\/\/((www|m|music)\.)?(youtube\.com|youtu\.be)\//.test(url);

/** What a karaoke video offers under "Vocals"; the backing track once its voice is separated. */
const VIDEO_VOCALS: Record<VocalLevel, string> = {
  normal: "Original",
  quieter: "Quieter",
  off: "Off (karaoke)",
  backing: "Backing track (AI)",
};

export function OnlinePlayer(props: {
  /** Started from this song in USDB's lists, whose file the video does not have: offered. */
  usdbFile?: UsdbFile;
  /** The song it was chosen as in the karaoke search: lyrics are looked up by its name. */
  song?: components["schemas"]["ChosenSong"];
  source: Source;
  onClose: () => void;
  onSaved?: () => void;
  /** Starts the session another way (for example a series episode); defaults to the source URL. */
  start?: (signal: AbortSignal, profile?: string) => Promise<Session>;
  /** Called after playback reached the end, for example to play the next episode. */
  onEnded?: () => void;
  /** TV mode: fills the screen, starts by itself in karaoke and is driven by a remote. */
  tv?: boolean;
  /** How the lyrics start in TV mode; karaoke when left out. */
  lyrics?: LyricsViewMode;
  /** Plays another video in place of this one (a karaoke version of the song). */
  onPlay?: (url: string, title: string) => void;
  /** Saves the video to the account, or removes it again; no button when left out. */
  save?: { saved: boolean; toggle: () => void };
}) {
  const { t } = useI18n();
  const [error, setError] = createSignal("");
  const [ready, setReady] = createSignal(false);
  const [playing, setPlaying] = createSignal(false);
  const [isCasting, setIsCasting] = createSignal(castManager.getState().isCasting);
  const [isCastAvailable, setIsCastAvailable] = createSignal(castManager.getState().isAvailable);
  const [castDevice, setCastDevice] = createSignal(castManager.getState().deviceName);
  const [castConnecting, setCastConnecting] = createSignal(false);
  let media!: HTMLVideoElement;
  let section!: HTMLElement;
  // The music visualiser over the video, for MBL's own streams only (`canVisualize`).
  const [ownStream, setOwnStream] = createSignal(false);
  const visual = useVideoVisualizer(() => media, ownStream);
  const ambient = useAmbient(
    () => media,
    () => true,
    ownStream,
  );
  let session: Session | undefined;
  // What the TV plays, when it needs another picture size than this device.
  let castSession: Session | undefined;
  const [subtitles, setSubtitles] = createSignal<NonNullable<Session["subtitles"]>>([]);
  // A music video MBL knows as a song (karaoke K7): its lyrics follow the video.
  const [song, setSong] = createSignal<Song | null>(null);
  const [hasLyrics, setHasLyrics] = createSignal(false);
  const [lyricsMode, setLyricsMode] = createSignal<LyricsViewMode>(
    props.tv ? (props.lyrics ?? "karaoke") : lyricsViewMode(),
  );
  const chooseLyricsMode = (mode: LyricsViewMode) => {
    if (!props.tv) setLyricsViewMode(mode);
    setLyricsMode(mode);
  };
  const karaoke = () => song() !== null && hasLyrics() && lyricsMode() === "karaoke";
  // A karaoke room for the video: phones join with its code and sing along (K7 Y3).
  // A room the previous song's player handed over (a karaoke room's song queue) stays open.
  const [hostingRoom, setHostingRoom] = createSignal(takeRoomWish() || carriedRoom() !== null);
  const [timeMs, setTimeMs] = createSignal(0);
  // Parts of a music video that are not music (karaoke K7 Y7d), each skipped once: going back
  // to one plays it.
  const [parts, setParts] = createSignal<NonNullable<Session["skip"]>>([]);
  const [skipping, setSkipping] = createSignal(skipsNonMusic());
  const skipped = new Set<number>();
  const skipPart = () => {
    if (!skipping() || isCasting() || media.seeking) return;
    const part = partToSkip(parts(), media.currentTime * 1000, skipped);
    if (!part) return;
    skipped.add(part.startMs);
    const end = Number.isFinite(media.duration) ? media.duration : part.endMs / 1000;
    media.currentTime = Math.min(part.endMs / 1000, end);
  };
  let frame = 0;
  const followTime = () => {
    cancelAnimationFrame(frame);
    const tick = () => {
      setTimeMs(media.currentTime * 1000);
      if (!media.paused) frame = requestAnimationFrame(tick);
    };
    tick();
  };
  const auth = useOptionalAuth();
  const isAdmin = () => auth?.user()?.isAdmin ?? false;
  const [lyricsOffset, setLyricsOffset] = createSignal(0);
  /** The shift that counts as "On time": where MBL matched the words. */
  const [onTime, setOnTime] = createSignal(0);
  const [usdbFile, setUsdbFile] = createSignal<number | null>(null);
  const [madeFile, setMadeFile] = createSignal<"made" | "rejected" | null>(null);
  const [canMake, setCanMake] = createSignal(false);
  const [timingFound, setTimingFound] = createSignal(false);
  const [findingTiming, setFindingTiming] = createSignal(false);
  const [lyricsRevision, setLyricsRevision] = createSignal(0);
  /** The song's notes, for singers with a microphone at this device. */
  const [notes, setNotes] = createSignal<KaraokeSong | null>(null);
  const [lyricsOffsetError, setLyricsOffsetError] = createSignal("");
  // A karaoke version's timing is found in the background: ask again, for two minutes at most.
  let timingChecks = 0;
  let timingCheck: ReturnType<typeof setTimeout> | undefined;
  const checkTiming = () => {
    clearTimeout(timingCheck);
    if (timingChecks++ < 40) timingCheck = setTimeout(() => setLyricsRevision((n) => n + 1), 3000);
  };
  onCleanup(() => clearTimeout(timingCheck));
  const changeLyricsOffset = async (offsetMs: number) => {
    const key = song()?.key;
    if (!key) return;
    setLyricsOffsetError("");
    const result = await client.PUT("/api/v1/online/songs/{key}/lyrics/offset", {
      params: { path: { key } },
      body: { offsetMs },
    });
    if (!result.data) {
      setLyricsOffsetError(apiErrorMessage(result.error, "Could not move the lyrics."));
      return;
    }
    setLyricsOffset(result.data.offsetMs);
    setLyricsRevision((n) => n + 1);
  };
  /** The server matches the karaoke file's notes with the separated voice (karaoke K7 Y7b). */
  const findLyricsOffset = async () => {
    const key = song()?.key;
    if (!key) return;
    setLyricsOffsetError("");
    setFindingTiming(true);
    try {
      const result = await client.POST("/api/v1/online/songs/{key}/lyrics/offset", {
        params: { path: { key } },
      });
      if (!result.data) {
        setLyricsOffsetError(apiErrorMessage(result.error, "Could not find the timing."));
        return;
      }
      setLyricsOffset(result.data.offsetMs);
      setLyricsRevision((n) => n + 1);
    } finally {
      setFindingTiming(false);
    }
  };
  // The video's voice apart from its backing (karaoke K7 Y5): notes to sing for points, and
  // "Vocals: Backing track", which plays the backing in place of the video's sound. Without it,
  // "Quieter" and "Off" take the voice out of the video's own sound (`utils/vocalCut`).
  const stems = useStems(() => song()?.key ?? null);
  const [vocalsChoice, setVocals] = createSignal<VocalLevel>("normal");
  const vocals = () => effectiveVocalLevel(vocalsChoice(), stems.ready());
  const backing = () => vocals() === "backing";
  /** Only MBL's own stream on this device goes through Web Audio. */
  const canChooseVocals = () => song() !== null && ownStream() && !isCasting();
  const [stemsError, setStemsError] = createSignal("");
  const [videoStems, setVideoStems] = createSignal<VideoStems | null>(null);
  // Another key, made by the server from the backing track (the video's own sound is not kept).
  const songKey = useKey(
    () =>
      backing() && stems.ready() && ownStream() && !isCasting() ? (song()?.key ?? null) : null,
    () => "backing",
  );
  const applyVocals = () => {
    if (!media || isCasting()) return;
    const key = song()?.key;
    const level = key && ownStream() ? vocals() : "normal";
    // The plain sound needs no graph, unless one was made before.
    const graph = level === "normal" ? existingAudioGraph(media) : audioGraph(media);
    if (!graph) return;
    if (level !== "normal") wakeAudioGraph(graph);
    const url =
      key && level === "backing"
        ? (songKey.url() ?? `/api/v1/online/songs/${encodeURIComponent(key)}/karaoke/backing`)
        : null;
    setBackingTrack(graph, media, url);
    setVocalCut(graph, level === "backing" ? "normal" : level);
  };
  createEffect(on([vocals, song, ownStream, songKey.url], applyVocals, { defer: true }));
  // Notes from the voice count once ready: the karaoke view loads them again.
  createEffect(
    on(
      stems.ready,
      (ready) => {
        if (ready) setLyricsRevision((n) => n + 1);
      },
      { defer: true },
    ),
  );
  const separate = async (model?: "best") => {
    setStemsError("");
    setStemsError(await stems.separate(model));
  };
  const turnOnVideoStems = async () => {
    setStemsError("");
    const result = await client.PUT("/api/v1/karaoke/video-stems", {
      body: { enabled: true },
    });
    if (!result.data) {
      setStemsError(apiErrorMessage(result.error, "Could not turn it on."));
      return;
    }
    setVideoStems(result.data);
    await separate();
  };
  createEffect(
    on(isAdmin, (admin) => {
      if (!admin) return;
      void client.GET("/api/v1/karaoke/video-stems").then((r) => setVideoStems(r.data ?? null));
    }),
  );
  // Full screen on the video and the karaoke view together (the video's own full screen
  // would leave the lyrics behind).
  let stage!: HTMLDivElement;
  const [fullscreen, setFullscreen] = createSignal(false);
  const onFullscreen = () => {
    setFullscreen(document.fullscreenElement === stage);
    // The video's own full screen leaves the karaoke view behind: take the stage instead.
    if (document.fullscreenElement === media && karaoke())
      void document
        .exitFullscreen()
        .then(() => stage.requestFullscreen?.())
        .catch(() => {});
  };
  document.addEventListener("fullscreenchange", onFullscreen);
  onCleanup(() => document.removeEventListener("fullscreenchange", onFullscreen));
  const toggleFullscreen = () => {
    if (document.fullscreenElement) void document.exitFullscreen?.();
    else void stage.requestFullscreen?.();
  };
  // TV mode: OK plays and pauses, left and right seek, up and down open a list of what else
  // can be done, Back closes the list or the video.
  const [tvRows, setTvRows] = createSignal<TvTrackRow[]>();
  const [tvRow, setTvRow] = createSignal(0);
  const [tvBar, setTvBar] = createSignal(false);
  let tvBarTimer: ReturnType<typeof setTimeout> | undefined;
  let tvButtons: HTMLButtonElement[] = [];
  const showTvBar = () => {
    clearTimeout(tvBarTimer);
    setTvBar(true);
    tvBarTimer = setTimeout(() => setTvBar(false), 4000);
  };
  const saveLabel = () => (props.save?.saved ? "Remove from saved" : "Save video");
  const openTvRows = () => {
    tvButtons = tvActions(section);
    const rows = tvActionRows(tvButtons);
    if (canChooseVocals())
      for (const [index, level] of vocalLevels(stems.ready()).entries())
        rows.push({
          kind: "vocals",
          index,
          label: VIDEO_VOCALS[level],
          selected: level === vocals(),
        });
    if (song() && hasLyrics())
      rows.push(
        { kind: "lyrics", index: 0, label: "Karaoke", selected: karaoke() },
        { kind: "lyrics", index: 1, label: "Hide lyrics", selected: !karaoke() },
      );
    if (props.save) rows.push({ kind: "save", index: 0, label: t(saveLabel()), selected: false });
    for (const [index, mode] of ambient.modes().entries())
      rows.push({
        kind: "ambient",
        index,
        label: AMBIENT_LABELS[mode],
        selected: mode === ambient.mode(),
      });
    setTvRow(
      firstTvRow(
        tvButtons,
        rows.findIndex((r) => r.selected),
      ),
    );
    setTvRows(rows);
  };
  const chooseTvRow = () => {
    const row = tvRows()?.[tvRow()];
    setTvRows(undefined);
    if (!row || row.selected) return;
    if (row.kind === "action") tvButtons[row.index]?.click();
    else if (row.kind === "save") props.save?.toggle();
    else if (row.kind === "ambient") ambient.choose(ambient.modes()[row.index]);
    else if (row.kind === "vocals") setVocals(vocalLevels(stems.ready())[row.index]);
    else chooseLyricsMode(row.index === 0 ? "karaoke" : "off");
  };
  const tvKey = (e: KeyboardEvent) => {
    const dir = directionFor(e);
    const ok = ["Enter", " ", "MediaPlayPause", "MediaPlay", "MediaPause"].includes(e.key);
    const back = isBack(e);
    const seek = e.key === "MediaRewind" ? -10 : e.key === "MediaFastForward" ? 10 : 0;
    if (!dir && !ok && !back && !seek) return;
    // Before the page under the video sees the key.
    e.preventDefault();
    e.stopPropagation();
    const rows = tvRows();
    if (rows) {
      if (dir === "up") setTvRow((i) => (i <= 0 ? rows.length - 1 : i - 1));
      else if (dir === "down") setTvRow((i) => (i >= rows.length - 1 ? 0 : i + 1));
      else if (ok) chooseTvRow();
      else setTvRows(undefined);
      return;
    }
    if (back) {
      props.onClose();
      return;
    }
    if (dir === "up" || dir === "down") {
      openTvRows();
      return;
    }
    showTvBar();
    if (ok) {
      if (e.repeat) return;
      if (media.paused) void media.play()?.catch(() => {});
      else media.pause();
      return;
    }
    const end = Number.isFinite(media.duration) ? media.duration : Number.POSITIVE_INFINITY;
    const step = seek || (dir === "left" ? -10 : 10);
    media.currentTime = Math.min(end, Math.max(0, media.currentTime + step));
  };
  if (props.tv) {
    window.addEventListener("keydown", tvKey, true);
    onCleanup(() => {
      window.removeEventListener("keydown", tvKey, true);
      clearTimeout(tvBarTimer);
    });
  }
  let hls: Hls | undefined;
  let disposed = false;
  let closed = false;
  let pending: Promise<void> = Promise.resolve();
  let sending = false;
  let hasPlayed = false;
  let completed = false;
  let heartbeat: ReturnType<typeof setInterval> | undefined;
  let loadDeadline: ReturnType<typeof setTimeout> | undefined;
  let expiry: ReturnType<typeof setTimeout> | undefined;
  const abort = new AbortController();
  const deadline = setTimeout(() => abort.abort(), 70000);
  const snapshot = (ended = false) => ({
    position: media.currentTime,
    duration: media.duration,
    ended: ended || completed,
    heartbeatOnly: !hasPlayed,
  });
  const progress = (ended = false) => {
    if (!session || !ready() || closed || !Number.isFinite(media.duration)) return;
    const current = session;
    const body = snapshot(ended);
    sending = true;
    pending = pending
      .then(async () => {
        const res = await client.PATCH("/api/v1/online/playback/{id}", {
          params: { path: { id: current.id } },
          body,
          signal: AbortSignal.timeout(15000),
          keepalive: true,
        });
        // A refusal (signed out, access taken away, the session gone) stops playback; a server
        // error does not, the stream may still play.
        if (res.response.status >= 400 && res.response.status < 500)
          throw new Error(apiErrorMessage(res.error, t("onlinePlayerError")));
        if (res.error) console.warn("[OnlinePlayer] Could not save the position", res.error);
      })
      .catch((cause) => {
        if (disposed) return;
        // A slow or lost save (a busy server, a slow link) is not a playback error: the next
        // heartbeat saves again.
        if (cause instanceof DOMException || cause instanceof TypeError) {
          console.warn("[OnlinePlayer] Could not save the position", cause);
          return;
        }
        fail(apiErrorMessage(cause, t("onlinePlayerError")));
      })
      .finally(() => {
        sending = false;
      });
  };
  const stop = () => {
    clearTimeout(loadDeadline);
    clearInterval(heartbeat);
    clearTimeout(expiry);
    cancelAnimationFrame(frame);
    hls?.destroy();
    hls = undefined;
    media.pause();
    media.removeAttribute("src");
    media.load();
  };
  const endSession = (id: string) =>
    client
      .DELETE("/api/v1/online/playback/{id}", {
        params: { path: { id } },
        signal: AbortSignal.timeout(5000),
        keepalive: true,
      })
      .then(
        () => {},
        () => {},
      );
  const endCastSession = () => {
    if (castSession) void endSession(castSession.id);
    castSession = undefined;
  };
  const release = () => {
    if (closed) return;
    closed = true;
    endCastSession();
    const id = session?.id;
    if (id)
      void pending.finally(async () => {
        await endSession(id);
        props.onSaved?.();
      });
  };
  const fail = (message: string) => {
    if (disposed || error()) return;
    console.warn(`[OnlinePlayer] Playback error: ${message}`);
    setError(message);
    setPlaying(false);
    release();
    stop();
  };
  onMount(async () => {
    console.info(
      `[OnlinePlayer] Initializing player for "${props.source.title}" (${props.source.url})`,
    );
    const unsubCast = castManager.subscribe((cState) => {
      if (isCasting() && !cState.isCasting) endCastSession();
      setIsCasting(cState.isCasting);
      setIsCastAvailable(cState.isAvailable);
      setCastDevice(cState.deviceName);
    });
    onCleanup(unsubCast);
    section.scrollIntoView?.({ block: "nearest" });
    try {
      session = await startSession(abort.signal);
      setSubtitles(session.subtitles ?? []);
      setSong(session.song ?? null);
      setParts(session.skip ?? []);
      console.info(
        `[OnlinePlayer] Session started: id=${session.id}, HLS=${session.hls}, resumePos=${session.position}s`,
      );
      if (disposed) {
        endSession(session.id);
        return;
      }
      loadDeadline = setTimeout(() => fail(t("onlinePlayerError")), 20000);
      expiry = setTimeout(
        () => fail(t("onlinePlayerError")),
        Math.max(0, session.expiresAt - Date.now()),
      );
      heartbeat = setInterval(() => {
        if (!sending) progress();
        // The TV's own session only has to be kept alive; the place is saved with this one.
        if (castSession && Number.isFinite(media.duration))
          void client
            .PATCH("/api/v1/online/playback/{id}", {
              params: { path: { id: castSession.id } },
              body: { ...snapshot(), heartbeatOnly: true },
              signal: AbortSignal.timeout(15000),
            })
            .catch(() => {});
      }, 10000);
      if (session.hls) {
        const url = new URL(session.streamUrl, location.href);
        if (url.origin !== location.origin || !url.pathname.startsWith("/api/v1/online/playback/"))
          throw new Error(t("onlinePlayerError"));
        setOwnStream(canVisualize(session.streamUrl));
        if (media.canPlayType("application/vnd.apple.mpegurl")) media.src = session.streamUrl;
        else {
          const { default: HlsClass } = await import("hls.js");
          if (disposed) return;
          if (!HlsClass.isSupported()) throw new Error(t("onlinePlayerError"));
          hls = new HlsClass({
            maxBufferLength: 30,
            maxMaxBufferLength: 60,
            xhrSetup(xhr) {
              const token = getStoredToken();
              if (token) xhr.setRequestHeader("Authorization", `Bearer ${token}`);
            },
          });
          hls.on(HlsClass.Events.ERROR, (_event, data) => {
            if (data.fatal) fail(t("onlinePlayerError"));
          });
          hls.loadSource(session.streamUrl);
          hls.attachMedia(media);
        }
      } else {
        setOwnStream(canVisualize(session.streamUrl));
        media.src = session.streamUrl;
      }
    } catch (cause) {
      if (!disposed) fail(apiErrorMessage(cause, t("onlinePlayerError")));
    } finally {
      clearTimeout(deadline);
    }
  });
  /** Starts the video: with a Cast profile, in a picture size that receiver takes. */
  const startSession = async (signal: AbortSignal, profile?: string): Promise<Session> => {
    if (props.start) return props.start(signal, profile);
    const res = await client.POST("/api/v1/online/playback", {
      body: { url: props.source.url, song: props.song, profile },
      signal,
    });
    if (!res.data) {
      // Without the kind of error in front, which says nothing to the viewer.
      const why = apiErrorMessage(res.error, t("onlinePlayerError"));
      throw new Error(t(why.replace(/^unavailable: /, "")));
    }
    return res.data;
  };
  /** The TV reads the stream itself. This key opens nothing but this video. */
  const forCast = (on: Session, url: string) => `${url}?token=${encodeURIComponent(on.castToken)}`;
  /** The song's timed lyrics and the site's subtitles, which the TV fetches from MBL itself. */
  const castSubtitles = async (on: Session) => {
    const tracks = (on.subtitles ?? []).map((track, index) => ({
      index: index + 1,
      url: forCast(on, track.url),
      language: track.language,
    }));
    if (!song() || !hasLyrics() || lyricsMode() === "off")
      return { subtitles: tracks, subtitleIndex: null };
    const url = forCast(on, `/api/v1/online/playback/${on.id}/subtitles/lyrics.vtt`);
    // Lyrics without times cannot follow the song, and a track that is not there stops the TV.
    const there = await fetch(url, { signal: AbortSignal.timeout(5000) })
      .then((res) => res.ok)
      .catch(() => false);
    return there
      ? { subtitles: [{ index: 0, url, title: "Lyrics" }, ...tracks], subtitleIndex: 0 }
      : { subtitles: tracks, subtitleIndex: null };
  };
  const castMedia = async (on: Session) => ({
    contentId: on.hls ? forCast(on, on.streamUrl) : on.streamUrl,
    title: props.source.title,
    subtitle: props.source.seriesTitle || undefined,
    currentTime: Number.isFinite(media.currentTime) ? media.currentTime : 0,
    duration: Number.isFinite(media.duration) ? media.duration : undefined,
    contentType: on.hls ? "application/x-mpegurl" : "video/mp4",
    ...(await castSubtitles(on)),
  });
  /** The session the TV plays: a smaller one of its own when this one is too much for it. */
  const sessionFor = async (own: Session, profile: string, maxHeight: number) => {
    if (own.height && own.height <= maxHeight) return own;
    const smaller = await startSession(abort.signal, profile).catch(() => null);
    if (!smaller) return own;
    endCastSession();
    if (closed) endSession(smaller.id);
    else castSession = smaller;
    return smaller;
  };
  const handleCast = async () => {
    if (isCasting()) {
      castManager.stopCasting();
      return;
    }
    const own = session;
    if (!own) return;
    setCastConnecting(true);
    try {
      media.pause();
      const casting = await castManager.requestCastSession(
        await castMedia(own),
        media,
        async (receiver) => castMedia(await sessionFor(own, receiver.profile, receiver.maxHeight)),
      );
      if (!casting) endCastSession();
    } catch {
      // Handled by castManager
      endCastSession();
    } finally {
      setCastConnecting(false);
    }
  };

  onCleanup(() => {
    disposed = true;
    castManager.showKaraoke(null);
    abort.abort();
    clearTimeout(deadline);
    progress();
    release();
    stop();
  });
  return (
    <section
      ref={section}
      aria-label={t("onlinePlayerTitle")}
      class={props.tv ? "mbl-online-tv" : undefined}
      style={{
        border: "1px solid var(--border)",
        padding: "12px",
        "border-radius": "var(--radius-md)",
      }}
    >
      <h3>{props.source.title}</h3>
      <Show when={!karaoke()}>
        <p>{t("onlinePlayerHelp")}</p>
      </Show>
      <Show when={isCasting()}>
        <div
          style={{
            padding: "20px 16px",
            background: "var(--bg-base)",
            border: "1px solid var(--accent)",
            "border-radius": "var(--radius-md)",
            "text-align": "center",
            display: "flex",
            "flex-direction": "column",
            "align-items": "center",
            gap: "10px",
            "margin-bottom": "12px",
          }}
        >
          <div style={{ "font-size": "44px" }}>📺</div>
          <div style={{ "font-size": "17px", "font-weight": "bold" }}>
            Casting to {castDevice() || "Chromecast"}
          </div>
          <div style={{ color: "var(--text-secondary)", "font-size": "13px" }}>
            {props.source.title}
          </div>
          <Row gap={2}>
            <Button
              size="sm"
              variant="secondary"
              onClick={() => {
                if (castManager.getState().playerState === "playing") {
                  castManager.pause();
                } else {
                  castManager.play();
                }
              }}
            >
              {castManager.getState().playerState === "playing" ? "⏸ Pause" : "▶ Play"}
            </Button>
            <Button size="sm" variant="secondary" onClick={() => castManager.stopCasting()}>
              Disconnect Cast
            </Button>
          </Row>
        </div>
      </Show>
      <div
        ref={stage}
        class="mbl-online-stage"
        data-fullscreen={fullscreen() || props.tv ? "" : undefined}
        data-karaoke={karaoke() ? "" : undefined}
      >
        <div class="mbl-online-screen">
          <ambient.Backdrop />
          <video
            ref={media}
            controls={!props.tv}
            // While karaoke is on, full screen is the stage's (video and lyrics together).
            controlslist={karaoke() ? "nofullscreen" : undefined}
            onDblClick={(event) => {
              if (!karaoke()) return;
              event.preventDefault();
              toggleFullscreen();
            }}
            playsinline
            preload="metadata"
            onLoadedMetadata={() => {
              if (disposed || !session) return;
              if (Number.isFinite(media.duration) && session.position > 0)
                media.currentTime = Math.min(session.position, Math.max(0, media.duration - 1));
              clearTimeout(loadDeadline);
              setReady(true);
              if (props.tv) void media.play()?.catch(() => {});
            }}
            onPlaying={() => {
              visual.attach();
              ambient.attach();
              followTime();
              completed = false;
              hasPlayed = true;
              setPlaying(true);
              progress();
            }}
            onPause={() => {
              setTimeMs(media.currentTime * 1000);
              setPlaying(false);
              if (!sending) progress();
            }}
            onEnded={() => {
              completed = true;
              setPlaying(false);
              progress(true);
              props.onEnded?.();
            }}
            onTimeUpdate={skipPart}
            onSeeked={() => setTimeMs(media.currentTime * 1000)}
            onError={() => fail(t("onlinePlayerError"))}
          >
            <track kind="captions" />
            <For each={subtitles()}>
              {(sub) => (
                <track
                  kind="subtitles"
                  src={sub.url}
                  srclang={sub.language}
                  label={languageName(sub.language)}
                />
              )}
            </For>
          </video>
          <visual.Overlay />
          <Show when={song()}>
            {(current) => (
              <div class="mbl-online-karaoke" data-online-karaoke={karaoke() ? "on" : "off"}>
                <div class="mbl-online-karaoke-corner">
                  <Button type="button" variant="secondary" size="sm" onClick={toggleFullscreen}>
                    {fullscreen() ? "Exit full screen" : "Full screen"}
                  </Button>
                </div>
                <LyricsPanel
                  itemId={0}
                  songKey={current().key}
                  timeMs={timeMs()}
                  mode={karaoke() ? "karaoke" : "off"}
                  onSeek={(seconds) => {
                    media.currentTime = seconds;
                  }}
                  onAvailability={setHasLyrics}
                  onTvSong={(song) => castManager.showKaraoke(song)}
                  onOffset={(ms, found, placed) => {
                    setOnTime(placed);
                    setLyricsOffset(ms);
                    setTimingFound(found);
                  }}
                  onUsdbFile={setUsdbFile}
                  onMadeFile={setMadeFile}
                  onCanMake={setCanMake}
                  onPending={checkTiming}
                  revision={lyricsRevision()}
                  onExitKaraoke={() => chooseLyricsMode("inline")}
                  clock={() => media.currentTime * 1000}
                  music={ownStream() ? () => media : undefined}
                  playing={playing()}
                  keyShift={songKey.playing()}
                  wantNotes={hostingRoom()}
                  onNotes={setNotes}
                />
              </div>
            )}
          </Show>
        </div>
        {/* Inside the stage, so the code, the singers and the winner show in full screen too. */}
        <Show when={hostingRoom() && song()}>
          {(current) => (
            <KaraokeHost
              itemId={0}
              songKey={current().key}
              clock={() => media.currentTime * 1000}
              playing={playing()}
              keyShift={songKey.playing()}
              media={() => media}
              notes={notes()}
              onClose={() => setHostingRoom(false)}
              onLeaveForSong={() => props.onClose()}
            />
          )}
        </Show>
      </div>
      <Show when={props.tv && !error() && (tvBar() || !playing())}>
        <div class="mbl-tv-video-bar">
          <strong>{props.source.title}</strong>
          <span role="status">
            {ready()
              ? `${clockTime(timeMs() / 1000)} / ${clockTime(media.duration)}`
              : t("onlinePlayerLoading")}
          </span>
        </div>
      </Show>
      <Show when={tvRows()}>{(rows) => <TvTracks rows={rows()} focused={tvRow()} />}</Show>
      <Show when={song() && hasLyrics() && lyricsMode() === "inline"}>
        <div style={{ "margin-top": "12px", display: "flex", "justify-content": "center" }}>
          <LyricsPanel
            itemId={0}
            songKey={song()?.key}
            timeMs={timeMs()}
            mode="inline"
            onSeek={(seconds) => {
              media.currentTime = seconds;
            }}
            revision={lyricsRevision()}
          />
        </div>
      </Show>
      <Show when={isAdmin() && props.usdbFile && song()}>
        {(current) => (
          <Show when={props.usdbFile}>
            {(file) => (
              <UsdbOffer
                songKey={current().key}
                file={file()}
                onSaved={() => setLyricsRevision((n) => n + 1)}
              />
            )}
          </Show>
        )}
      </Show>
      <Show
        when={error()}
        fallback={
          <p role="status">
            {playing()
              ? t("onlinePlaying")
              : ready()
                ? t("onlinePreviewReady")
                : t("onlinePlayerLoading")}
          </p>
        }
      >
        <p role="alert">{error()}</p>
        <Show when={!props.tv && isYoutube(props.source.url) && props.onPlay}>
          {(play) => (
            <OtherUploads
              url={props.source.url}
              title={props.source.title}
              onPlay={(url, title) => play()(url, title)}
            />
          )}
        </Show>
      </Show>
      <div
        style={{
          display: "flex",
          "flex-wrap": "wrap",
          gap: "8px",
          "align-items": "center",
          "margin-top": "12px",
          "white-space": "nowrap",
        }}
      >
        <Show when={canCast() && (isCastAvailable() || (media && "remote" in media))}>
          <Button
            type="button"
            variant={isCasting() ? "primary" : "secondary"}
            disabled={castConnecting()}
            onClick={handleCast}
          >
            {isCasting()
              ? `Connected to ${castDevice() || "TV"}`
              : castConnecting()
                ? "Connecting..."
                : "Cast to TV"}
          </Button>
        </Show>
        <Show when={song() && hasLyrics()}>
          <label style={{ display: "inline-flex", gap: "6px", "align-items": "center" }}>
            Lyrics
            <select
              aria-label="Lyrics"
              value={lyricsMode()}
              onChange={(event) => chooseLyricsMode(event.currentTarget.value as LyricsViewMode)}
            >
              <option value="off">Off</option>
              <option value="inline">Under the video</option>
              <option value="karaoke">Karaoke</option>
            </select>
          </label>
        </Show>
        <Show when={song() && hasLyrics() && isAdmin()}>
          <label style={{ display: "inline-flex", gap: "6px", "align-items": "center" }}>
            Timing
            <select
              aria-label="Lyrics timing"
              value={lyricsOffset()}
              disabled={findingTiming()}
              onChange={(event) => {
                const select = event.currentTarget;
                const change =
                  select.value === "auto"
                    ? findLyricsOffset()
                    : changeLyricsOffset(Number(select.value));
                void change.finally(() => {
                  select.value = String(lyricsOffset());
                });
              }}
            >
              <Show when={stems.ready() || song()?.versionOf}>
                <option value="auto">Find automatically</option>
              </Show>
              <For each={lyricsOffsetChoices(lyricsOffset(), onTime())}>
                {(ms) => <option value={ms}>{lyricsOffsetLabel(ms - onTime())}</option>}
              </For>
            </select>
            <Show when={timingFound()}>
              <small style={{ color: "var(--text-secondary)" }}>Timing found automatically</small>
            </Show>
          </label>
        </Show>
        <Show when={song() && hasLyrics()}>
          <Button
            type="button"
            variant={hostingRoom() ? "primary" : "secondary"}
            data-tv-action={hostingRoom() ? undefined : ""}
            onClick={() => setHostingRoom(!hostingRoom())}
          >
            {hostingRoom() ? "Close karaoke room" : "Open karaoke room"}
          </Button>
        </Show>
        <Show when={canChooseVocals()}>
          <label style={{ display: "inline-flex", gap: "6px", "align-items": "center" }}>
            Vocals
            <select
              aria-label="Vocals"
              value={vocals()}
              onChange={(event) => setVocals(event.currentTarget.value as VocalLevel)}
            >
              <For each={vocalLevels(stems.ready())}>
                {(level) => <option value={level}>{VIDEO_VOCALS[level]}</option>}
              </For>
            </select>
          </label>
          {/* Only the backing track can change key, so a press goes over to it. */}
          <Show when={stems.ready()}>
            <KeyControl songKey={songKey} onPress={() => setVocals("backing")} />
          </Show>
        </Show>
        <Button type="button" variant="secondary" onClick={toggleFullscreen}>
          {fullscreen() ? "Exit full screen" : "Full screen"}
        </Button>
        <Show when={props.save}>
          {(save) => (
            <Button type="button" variant="secondary" onClick={() => save().toggle()}>
              {t(saveLabel())}
            </Button>
          )}
        </Show>
        <Show when={parts().length > 0 && !isCasting()}>
          <label style={{ display: "inline-flex", gap: "6px", "align-items": "center" }}>
            <input
              type="checkbox"
              checked={skipping()}
              onChange={(event) => {
                setSkipping(event.currentTarget.checked);
                setSkipsNonMusic(event.currentTarget.checked);
              }}
            />
            Skip parts without music
          </label>
        </Show>
        <visual.Picker id="online-visualizer" />
        <ambient.Picker id="online-ambient" />
        <Button type="button" onClick={props.onClose}>
          {t("close")}
        </Button>
      </div>
      <Show when={song()?.versionOf}>
        <p class="mbl-help">Karaoke version: the lyrics and notes come from the original song.</p>
      </Show>
      <Show when={props.onPlay && song()?.artist && !song()?.versionOf ? song() : null}>
        {(current) => (
          <KaraokeVersions
            songKey={current().key}
            onPlay={(url, title) => props.onPlay?.(url, title)}
          />
        )}
      </Show>
      <Show when={isAdmin() && song()}>
        {(current) => (
          <div
            style={{
              display: "flex",
              gap: "8px",
              "align-items": "flex-start",
              "flex-wrap": "wrap",
              "margin-top": "8px",
            }}
          >
            <UsdbKaraoke
              itemId={0}
              songKey={current().key}
              artist={current().artist ?? undefined}
              title={current().title}
              onSaved={() => setLyricsRevision((n) => n + 1)}
            />
            <KaraokeFileUpload
              itemId={0}
              songKey={current().key}
              onSaved={() => setLyricsRevision((n) => n + 1)}
            />
            <Show when={madeFile()}>
              {(state) => (
                <MadeKaraokeFile
                  itemId={0}
                  songKey={current().key}
                  state={state()}
                  onChanged={() => setLyricsRevision((n) => n + 1)}
                />
              )}
            </Show>
            <Show when={usdbFile()}>
              {(file) => (
                <RejectUsdbFile
                  itemId={0}
                  songKey={current().key}
                  file={file()}
                  onRejected={() => setLyricsRevision((n) => n + 1)}
                />
              )}
            </Show>
            <Show when={videoStems()?.engineInstalled}>
              <Show
                when={videoStems()?.enabled}
                fallback={
                  <span style={{ display: "inline-grid", gap: "6px", "max-width": "420px" }}>
                    <Button variant="secondary" onClick={() => void turnOnVideoStems()}>
                      Turn on and separate the voice
                    </Button>
                    <small style={{ color: "var(--text-secondary)" }}>
                      {
                        "Voice separation for videos is off. Turning it on lets MBL fetch a video's sound once and keep its backing track and melody on the server."
                      }
                    </small>
                  </span>
                }
              >
                <Show when={canMake()}>
                  <MakeKaraokeFile
                    itemId={0}
                    songKey={current().key}
                    onMade={() => {
                      stems.reload();
                      setLyricsRevision((n) => n + 1);
                    }}
                  />
                </Show>
                <Show when={stemsLabel(stems.status(), canMake())}>
                  {(label) => (
                    <Button
                      variant="secondary"
                      title="For songs without timed lyrics: takes the singer out and finds the notes, so you can sing for points."
                      disabled={
                        stems.status()?.state === "queued" || stems.status()?.state === "running"
                      }
                      onClick={() => void separate()}
                    >
                      {label()}
                    </Button>
                  )}
                </Show>
                <Show when={canImprove(stems.status())}>
                  <Button
                    variant="secondary"
                    title={
                      stems.status()?.error ??
                      "Separate the voice again with the best model. It takes longer; the current backing track plays meanwhile."
                    }
                    onClick={() => void separate("best")}
                  >
                    Improve the backing track
                  </Button>
                </Show>
              </Show>
            </Show>
          </div>
        )}
      </Show>
      <Show when={stemsError() || stems.status()?.error}>
        <p role="alert">{stemsError() || stems.status()?.error}</p>
      </Show>
      <Show when={lyricsOffsetError()}>
        <p role="alert">{lyricsOffsetError()}</p>
      </Show>
    </section>
  );
}
