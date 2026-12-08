/** Clips: a stretch of a title as a link (`/item/<id>?t=<start>&end=<end>`, in seconds). */

export interface Clip {
  startMs: number;
  endMs: number;
}

/** Longest clip MBL makes a link for. */
export const MAX_CLIP_MS = 10 * 60_000;

/** The clip in a page address, if it has a sane one. */
export function clipFromSearch(search: string): Clip | null {
  const params = new URLSearchParams(search);
  const t = Number(params.get("t"));
  const end = Number(params.get("end"));
  if (!params.has("t") || !Number.isFinite(t) || t < 0) return null;
  const startMs = Math.round(t * 1000);
  if (!params.has("end")) return { startMs, endMs: Number.POSITIVE_INFINITY };
  if (!Number.isFinite(end) || end <= t || (end - t) * 1000 > MAX_CLIP_MS) return null;
  return { startMs, endMs: Math.round(end * 1000) };
}

/** The address of a clip of `itemId` on this server. */
export function clipLink(origin: string, itemId: number, clip: Clip): string {
  const s = (ms: number) => String(Math.round(ms / 100) / 10);
  const end = Number.isFinite(clip.endMs) ? `&end=${s(clip.endMs)}` : "";
  return `${origin}/item/${itemId}?t=${s(clip.startMs)}${end}`;
}

/** `1:02:03` or `2:03`. */
export function clock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const sec = String(total % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}
