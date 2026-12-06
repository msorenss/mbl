import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";

type Listener = (s: Record<string, unknown>) => void;
const cast = vi.hoisted(() => ({
  listeners: [] as Listener[],
  state: { mediaLoadId: 1, currentTime: 42, playerState: "playing", isCasting: true },
  requestCastSession: vi.fn(),
}));
vi.mock("./cast", () => ({
  castManager: {
    requestCastSession: cast.requestCastSession,
    getState: () => cast.state,
    subscribe: (l: Listener) => {
      cast.listeners.push(l);
      return () => {
        cast.listeners = cast.listeners.filter((x) => x !== l);
      };
    },
  },
}));

import { castFromLinkedServer } from "./linkedCast";

afterEach(() => {
  vi.restoreAllMocks();
  cast.listeners = [];
});

it("asks the linked server for a stream in the receiver's profile and ends it when casting stops", async () => {
  const post = vi.spyOn(client, "POST").mockImplementation((async (path: string) =>
    path === "/api/v1/linked-servers/{id}/cast"
      ? {
          data: {
            sessionId: "s9",
            url: "http://pc:8420/api/v1/stream/hls/s9/master.m3u8",
            contentType: "application/x-mpegurl",
            startMs: 60000,
            durationMs: 600000,
            title: "Heat",
            subtitles: [
              {
                index: 3,
                url: "http://pc:8420/s.vtt",
                language: "swe",
                title: null,
                isDefault: false,
                format: "vtt",
              },
            ],
            burnedSubtitleStreamIndex: null,
          },
          response: new Response(),
        }
      : { response: new Response(null, { status: 204 }) }) as never);
  let media: Record<string, unknown> | undefined;
  cast.requestCastSession.mockImplementation(async (_m, _v, prepare) => {
    media = await prepare({ profile: "chromecast-gen3" });
    return true;
  });
  expect(await castFromLinkedServer("s1", 5, 60000)).toBe(true);
  expect(post.mock.calls[0][1]).toMatchObject({
    params: { path: { id: "s1" } },
    body: { itemId: 5, profile: "chromecast-gen3", startMs: 60000 },
  });
  expect(media).toMatchObject({
    contentId: "http://pc:8420/api/v1/stream/hls/s9/master.m3u8",
    hlsFmp4: true,
    currentTime: 60,
    title: "Heat",
  });
  expect(cast.listeners).toHaveLength(1);
  cast.listeners[0]({ ...cast.state, isCasting: false, playbackEnded: false });
  expect(post).toHaveBeenLastCalledWith("/api/v1/linked-servers/{id}/cast/{session}", {
    params: { path: { id: "s1", session: "s9" } },
    body: { positionMs: 42000, state: "playing", stop: true },
  });
  expect(cast.listeners).toHaveLength(0);
});
