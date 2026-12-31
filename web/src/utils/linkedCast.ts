import client from "../api/client";
import { serverReason } from "../api/errors";
import { castManager } from "./cast";

const PROGRESS_EVERY_MS = 10000;

/**
 * Cast a title from a linked MBL server through this browser's Cast sender (linked servers M5).
 * The linked server makes the stream for the receiver's profile; this server passes it on and
 * keeps it open with progress reports until casting stops. False when the receiver did not take
 * it.
 */
export async function castFromLinkedServer(
  serverId: string,
  itemId: number,
  startMs = 0,
): Promise<boolean> {
  let session: string | null = null;
  const ok = await castManager.requestCastSession(
    { contentId: "", title: "" },
    undefined,
    async (selection) => {
      const res = await client.POST("/api/v1/linked-servers/{id}/cast", {
        params: { path: { id: serverId } },
        body: { itemId, profile: selection.profile, startMs },
      });
      if (!res.data) {
        const message = serverReason(res.error);
        throw new Error(
          message?.replace(/^[a-z_]+:\s*/, "") || "The linked server sent no stream.",
        );
      }
      session = res.data.sessionId;
      return {
        contentId: res.data.url,
        hlsFmp4: new URL(res.data.url).pathname.endsWith(".m3u8"),
        contentType: res.data.contentType,
        title: res.data.title ?? "",
        currentTime: res.data.startMs / 1000,
        duration: res.data.durationMs / 1000,
        autoplay: true,
        subtitles: res.data.subtitles.map((s) => ({
          index: s.index,
          url: s.url,
          language: s.language,
          title: s.title,
          isDefault: s.isDefault,
          format: s.format ?? undefined,
        })),
        subtitleIndex: null,
      };
    },
  );
  if (ok && session) followLinkedCast(serverId, session);
  return ok;
}

/** Report the receiver's position to the linked server, and end its stream when casting ends. */
export function followLinkedCast(serverId: string, session: string): () => void {
  const loadId = castManager.getState().mediaLoadId;
  let last = 0;
  let done = false;
  const report = (stop: boolean) => {
    const s = castManager.getState();
    void client
      .POST("/api/v1/linked-servers/{id}/cast/{session}", {
        params: { path: { id: serverId, session } },
        body: {
          positionMs: Math.max(0, Math.floor(s.currentTime * 1000)),
          state: s.playerState === "idle" ? "paused" : s.playerState,
          stop,
        },
      })
      .catch(() => undefined);
  };
  const finish = () => {
    if (done) return;
    done = true;
    clearInterval(timer);
    unsubscribe();
    report(true);
  };
  const timer = setInterval(() => {
    if (Date.now() - last >= PROGRESS_EVERY_MS) {
      last = Date.now();
      report(false);
    }
  }, PROGRESS_EVERY_MS);
  const unsubscribe = castManager.subscribe((s) => {
    if (!s.isCasting || s.playbackEnded || s.mediaLoadId !== loadId) finish();
  });
  return finish;
}
