import Hls from "hls.js";
import type { BrowserLogDetails } from "../../utils/browserLogs";
import { createHlsRecovery, type HlsFailure, hlsLoadPolicy } from "../../utils/hlsRecovery";
import { createHlsErrorThrottle, hlsErrorDetails } from "../../utils/playbackErrors";

/**
 * One hls.js instance for a local stream, with the player's buffer settings and bounded
 * error recovery. The player owns the session: it says whether this instance is still the
 * current one, and gets told about levels, notices, failures and errors.
 */
export function createHls(opts: {
  video: HTMLVideoElement;
  url: string;
  startMs: number;
  /** Still the player's current stream (not closed, replaced or casting). */
  isActive: (hls: Hls) => boolean;
  /** The player already shows a failure; loading stops there. */
  hasFailed: () => boolean;
  /** Where to resume after a reload: the video's time, else the last known one. */
  position: () => number;
  notice: (message: string) => void;
  fail: (reason: HlsFailure) => void;
  /** The master playlist was read: its number of levels. */
  onManifest: (levels: number) => void;
  /** An hls.js error while active; `log` is false when the same kind was logged just now. */
  onError: (details: BrowserLogDetails, fatal: boolean, kind: string, log: boolean) => void;
  /** The speed the last fragment arrived at, in kbit/s. */
  onFragmentKbps: (kbps: number) => void;
}) {
  const { video, url, startMs } = opts;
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
  const active = () => opts.isActive(hls);
  const recovery = createHlsRecovery({
    active,
    stop: () => hls.stopLoad(),
    notice: opts.notice,
    retry: (reloadManifest) => {
      const position = Math.max(0, opts.position());
      // PlaylistLoader.startLoad is a no-op: a failed master needs loadSource again.
      if (reloadManifest) {
        hls.config.startPosition = position;
        hls.loadSource(url);
      }
      if (active() && !opts.hasFailed()) hls.startLoad(position);
    },
    fail: opts.fail,
  });
  // Register before loading: loaders and attach validation may emit errors synchronously.
  hls.on(Hls.Events.MANIFEST_PARSED, (_event, manifest) => {
    if (!active() || opts.hasFailed()) return;
    opts.onManifest(manifest?.levels.length ?? 0);
  });
  const logHlsError = createHlsErrorThrottle();
  hls.on(Hls.Events.ERROR, (_event, data) => {
    if (active()) {
      opts.onError(hlsErrorDetails(data), data.fatal, String(data.details), logHlsError(data));
    }
    recovery.error(data);
  });
  hls.on(Hls.Events.FRAG_BUFFERED, () => {
    if (active()) recovery.progress();
  });
  hls.on(Hls.Events.FRAG_LOADED, (_event, loaded) => {
    const stats = loaded.frag.stats;
    const ms = stats.loading.end - stats.loading.start;
    if (ms > 0 && stats.loaded > 0) opts.onFragmentKbps((stats.loaded * 8) / ms);
  });
  return {
    hls,
    recovery,
    /** Loads the master playlist and attaches the video (after the caller kept `hls`). */
    start: () => {
      hls.loadSource(url);
      if (!opts.hasFailed()) hls.attachMedia(video);
    },
  };
}
