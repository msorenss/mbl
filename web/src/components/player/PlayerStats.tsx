import type Hls from "hls.js";
import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import client from "../../api/client";
import type { components } from "../../api/schema";
import type { CastProfileSelection } from "../../utils/castProfile";
import { createTimedSignal } from "../../utils/timedSignal";
import CastDiagnostics from "../CastDiagnostics";

type PlaybackResponse = components["schemas"]["PlaybackResponse"];
type PlaybackDiagnostics = components["schemas"]["PlaybackDiagnostics"];
type ItemVersion = components["schemas"]["Version"];

export interface StreamLevelStats {
  resolution?: string;
  bitrate?: string;
  frameRate?: string;
  codecs?: string;
  bandwidth?: string;
  download?: string;
}

export interface SourceFileStats {
  partId: number;
  video: string;
  audio: string;
  file: string;
}

export const formatKbps = (kbps: number): string =>
  kbps >= 1000 ? `${(kbps / 1000).toFixed(1)} Mbit/s` : `${Math.round(kbps)} kbit/s`;

/** The quality level hls.js is playing, with its bitrate, frame rate and codecs. */
export function hlsLevelStats(hls: Hls | null, fragKbps: number | null): StreamLevelStats | null {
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

export interface PlayerStatsSource {
  video: () => HTMLVideoElement | undefined;
  hls: () => Hls | null;
  /** Speed of the last fragment hls.js loaded, in kbit/s. */
  fragKbps: () => number | null;
  disposed: () => boolean;
  isCasting: () => boolean;
  playbackData: () => PlaybackResponse | null;
  /** The statistics panel is open. */
  open: () => boolean;
}

/**
 * Local and server playback statistics. Local values are sampled once a second and the
 * server's diagnostics every five seconds, only while the panel is open.
 */
export function usePlayerStats(source: PlayerStatsSource) {
  const [droppedFrames, setDroppedFrames] = createSignal<number | null>(null);
  const [bufferAheadSecs, setBufferAheadSecs] = createSignal<number | null>(null);
  const [videoSize, setVideoSize] = createSignal("Not measured");
  const [renderedFps, setRenderedFps] = createSignal<number | null>(null);
  const [decodedFrames, setDecodedFrames] = createSignal<number | null>(null);
  const [streamLevel, setStreamLevel] = createSignal<StreamLevelStats | null>(null);
  const [sourceFile, setSourceFile] = createSignal<SourceFileStats | null>(null);
  let lastFrameSample: { frames: number; at: number } | null = null;
  const [diagnostics, setDiagnostics] = createSignal<PlaybackDiagnostics | null>(null);
  const [diagnosticsError, setDiagnosticsError] = createTimedSignal<string>("", 12000);

  const collect = () => {
    const videoRef = source.video();
    if (!videoRef || source.disposed() || source.isCasting()) return;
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
    setStreamLevel(hlsLevelStats(source.hls(), source.fragKbps()));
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
    const id = source.playbackData()?.sessionId;
    const enabled = source.open();
    if (enabled && !source.isCasting()) collect();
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
      collect();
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
    const data = source.playbackData();
    if (!source.open() || !data) return;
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

  return {
    collect,
    droppedFrames,
    bufferAheadSecs,
    videoSize,
    renderedFps,
    decodedFrames,
    streamLevel,
    sourceFile,
    diagnostics,
    diagnosticsError,
  };
}

export type PlayerStats = ReturnType<typeof usePlayerStats>;

export interface PlayerStatsPanelProps {
  stats: PlayerStats;
  playbackData: () => PlaybackResponse | null;
  isCasting: () => boolean;
  isAudioOnly: () => boolean;
  adaptiveLevels: () => number;
  /** "Active", "Requested; processing unavailable" or "Off". */
  nightEq: () => string;
  playbackRate: () => number;
  selectedAudioIndex: () => number | undefined;
  /** The requested quality limit in bit/s; 0 is automatic. */
  quality: () => number;
  castProfile: () => CastProfileSelection | null;
  onClose: () => void;
}

/** "Stats for nerds": what is playing, how, and how well. */
export function PlayerStatsPanel(props: PlayerStatsPanelProps) {
  const stats = props.stats;
  return (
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
          onClick={props.onClose}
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
            {props.playbackData()?.method || "Unknown"}
          </strong>
        </div>
        <div>
          Reasons:{" "}
          <span>{props.playbackData()?.reasons?.join("; ") || "No server reason reported"}</span>
        </div>
        <Show
          when={!props.isCasting()}
          fallback={
            <p>
              Receiver video dimensions, decoded frames and buffer are not reported by this
              integration.
            </p>
          }
        >
          <div>Local resolution: {props.isAudioOnly() ? "Audio only" : stats.videoSize()}</div>
          <Show when={!props.isAudioOnly()}>
            <div>
              Frame rate shown:{" "}
              {stats.renderedFps() === null
                ? "Measuring…"
                : `${stats.renderedFps()?.toFixed(1)} fps`}
              {stats.decodedFrames() !== null ? ` · ${stats.decodedFrames()} frames decoded` : ""}
            </div>
          </Show>
          <Show when={stats.streamLevel()}>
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
          <Show when={props.adaptiveLevels() > 1}>
            <div>Adaptive streaming: {props.adaptiveLevels()} quality levels</div>
          </Show>
          <div>
            Local buffer:{" "}
            {stats.bufferAheadSecs() === null ? "Not measured" : `${stats.bufferAheadSecs()}s`}
          </div>
          <div>
            Local dropped frames: {stats.droppedFrames() ?? "Not reported"}
            {stats.droppedFrames() !== null && stats.decodedFrames()
              ? ` (${(((stats.droppedFrames() ?? 0) / (stats.decodedFrames() || 1)) * 100).toFixed(1)} %)`
              : ""}
          </div>
          <div>Night Mode EQ: {props.nightEq()}</div>
          <div>Local speed: {props.playbackRate()}x</div>
        </Show>
        <Show when={stats.sourceFile()}>
          {(file) => (
            <>
              <div>Source video: {file().video || "None"}</div>
              <div>Source audio: {file().audio || "None"}</div>
              <div>Source file: {file().file}</div>
            </>
          )}
        </Show>
        <div>Selected audio stream: {props.selectedAudioIndex() ?? "None"}</div>
        <div>Server audio sync: {props.playbackData()?.audioOffsetMs ?? 0} ms</div>
        <div>
          Requested quality limit:{" "}
          {props.quality() ? `${props.quality() / 1000000} Mbps` : "Automatic"}
        </div>
        <Show when={props.isCasting() && props.castProfile()}>
          <div>
            Receiver limit: {props.castProfile()?.maxHeight}p ({props.castProfile()?.source});
            bitrate limit: {props.quality() ? `${props.quality() / 1000000} Mbps` : "Automatic"}.
            Network and server limits are reported separately below.
          </div>
        </Show>
        <Show when={stats.diagnosticsError()}>
          <p role="alert">{stats.diagnosticsError()}</p>
        </Show>
        <Show when={stats.diagnostics()}>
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
                      <Show when={props.isCasting() && runtime().renditionCount === 1}>
                        <p>
                          If playback keeps buffering, select a lower quality limit in the player.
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
  );
}
