import type { ErrorData } from "hls.js";
import type { BrowserLogDetails } from "./browserLogs";

const MEDIA_ERROR_NAMES: Record<number, string> = {
  1: "aborted",
  2: "network",
  3: "decode",
  4: "src_not_supported",
};

/** Browser and hls.js error texts can name URLs with session tokens; keep only the reason. */
export function cleanErrorText(text: string | undefined | null, max = 200): string {
  if (!text) return "";
  return text
    .replace(/[a-z][a-z0-9+.-]*:\/\/\S+/gi, "<url>")
    .replace(/\/api\/v1\/\S+/g, "<path>")
    .split("")
    .map((c) => (c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127 ? " " : c))
    .join("")
    .replace(/ {2,}/g, " ")
    .trim()
    .slice(0, max);
}

function bufferedAheadMs(video: HTMLMediaElement): number {
  const t = video.currentTime;
  const ranges = video.buffered;
  for (let i = 0; i < ranges.length; i++) {
    if (ranges.start(i) <= t + 0.1 && t <= ranges.end(i)) {
      return Math.max(0, Math.round((ranges.end(i) - t) * 1000));
    }
  }
  return 0;
}

/** What the video element knows about a failure: code, the browser's own reason and where it was. */
export function mediaErrorDetails(video: HTMLMediaElement | undefined): BrowserLogDetails {
  if (!video) return {};
  const details: BrowserLogDetails = {
    readyState: video.readyState,
    networkState: video.networkState,
  };
  if (Number.isFinite(video.currentTime)) {
    details.positionMs = Math.floor(video.currentTime * 1000);
    details.bufferedAheadMs = bufferedAheadMs(video);
  }
  const error = video.error;
  if (error) {
    details.mediaErrorCode = error.code;
    details.mediaError = MEDIA_ERROR_NAMES[error.code] ?? "unknown";
    const message = cleanErrorText(error.message);
    if (message) details.mediaErrorMessage = message;
  }
  return details;
}

/** The parts of an hls.js error that say what failed: kind, fragment and HTTP status. */
export function hlsErrorDetails(data: ErrorData): BrowserLogDetails {
  const details: BrowserLogDetails = {
    hlsType: String(data.type),
    hlsDetails: String(data.details),
    hlsFatal: Boolean(data.fatal),
  };
  const frag = data.frag;
  if (frag && typeof frag.sn === "number") {
    details.fragment = frag.sn;
    if (Number.isFinite(frag.start)) details.fragmentStartMs = Math.floor(frag.start * 1000);
  }
  const status = data.response?.code;
  if (typeof status === "number" && status > 0) details.httpStatus = status;
  if (data.sourceBufferName) details.sourceBuffer = String(data.sourceBufferName);
  const reason = cleanErrorText(data.error?.message ?? data.reason);
  if (reason) details.hlsReason = reason;
  return details;
}

/** Logs each kind of non-fatal hls.js error at most once per window, so stalls do not flood the log. */
export function createHlsErrorThrottle(windowMs = 10_000, now: () => number = Date.now) {
  const last = new Map<string, number>();
  return (data: ErrorData): boolean => {
    if (data.fatal) return true;
    const key = `${data.type}:${data.details}`;
    const at = now();
    const previous = last.get(key);
    if (previous !== undefined && at - previous < windowMs) return false;
    last.set(key, at);
    return true;
  };
}
