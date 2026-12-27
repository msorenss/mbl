import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import type { components } from "../api/schema";
import { OnlineHistory } from "./OnlineHistory";
import { OnlinePlayer } from "./OnlinePlayer";

const hlsMock = vi.hoisted(() => ({ load: vi.fn(), attach: vi.fn(), destroy: vi.fn() }));
vi.mock("hls.js", () => ({
  default: class {
    static Events = { ERROR: "error" };
    static isSupported() {
      return true;
    }
    on() {}
    loadSource = hlsMock.load;
    attachMedia = hlsMock.attach;
    destroy = hlsMock.destroy;
  },
}));
vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
const source: components["schemas"]["OnlineSource"] = {
  id: "source",
  url: "https://example.org/show.m3u8",
  title: "Episode",
  summary: null,
  kind: "episode",
  seriesTitle: null,
  seasonNumber: 1,
  episodeNumber: 2,
  episodes: [],
  availability: "external_player",
  checkedAt: 1,
  mediaUrl: null,
  hasVideo: null,
  detail: "HLS",
};
const playback = {
  id: "session",
  streamUrl: "/api/v1/online/playback/session/index.m3u8",
  castToken: "cast_key",
  hls: true,
  position: 42,
  expiresAt: Date.now() + 600000,
};
let dispose: (() => void) | undefined;
const tick = () => vi.advanceTimersByTimeAsync(0);
beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "canPlayType").mockReturnValue("probably");
  vi.spyOn(client, "POST").mockResolvedValue({ data: playback, response: new Response() } as never);
  vi.spyOn(client, "PATCH").mockResolvedValue({
    response: new Response(null, { status: 204 }),
  } as never);
  vi.spyOn(client, "DELETE").mockResolvedValue({
    response: new Response(null, { status: 204 }),
  } as never);
});
afterEach(async () => {
  dispose?.();
  dispose = undefined;
  await tick();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.useRealTimers();
});
it("restores saved position, waits for real playing, persists progress and releases on close", async () => {
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose: () => {} }),
    document.body,
  );
  await tick();
  const video = document.querySelector("video")!;
  Object.defineProperty(video, "duration", { value: 120, configurable: true });
  video.dispatchEvent(new Event("loadedmetadata"));
  expect(video.currentTime).toBe(42);
  expect(document.body.textContent).not.toContain("Playing");
  video.dispatchEvent(new Event("playing"));
  await tick();
  expect(document.body.textContent).toContain("Playing");
  expect(client.PATCH).toHaveBeenCalledWith(
    "/api/v1/online/playback/{id}",
    expect.objectContaining({
      body: { position: 42, duration: 120, ended: false, heartbeatOnly: false },
    }),
  );
  dispose();
  dispose = undefined;
  await tick();
  expect(video.hasAttribute("src")).toBe(false);
  expect(client.DELETE).toHaveBeenCalledWith(
    "/api/v1/online/playback/{id}",
    expect.objectContaining({ params: { path: { id: "session" } } }),
  );
});
it("clears buffered media when the authenticated heartbeat is rejected", async () => {
  vi.mocked(client.PATCH).mockResolvedValue({
    error: { error: { message: "Access revoked" } },
    response: new Response(null, { status: 403 }),
  } as never);
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose: () => {} }),
    document.body,
  );
  await tick();
  const video = document.querySelector("video")!;
  Object.defineProperty(video, "duration", { value: 120, configurable: true });
  video.dispatchEvent(new Event("loadedmetadata"));
  await vi.advanceTimersByTimeAsync(10000);
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("Access revoked");
  expect(video.hasAttribute("src")).toBe(false);
});
it("keeps playing when saving the position times out", async () => {
  vi.mocked(client.PATCH).mockRejectedValue(new DOMException("signal timed out", "TimeoutError"));
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose: () => {} }),
    document.body,
  );
  await tick();
  const video = document.querySelector("video")!;
  Object.defineProperty(video, "duration", { value: 120, configurable: true });
  video.dispatchEvent(new Event("loadedmetadata"));
  await vi.advanceTimersByTimeAsync(10000);
  expect(client.PATCH).toHaveBeenCalled();
  expect(document.querySelector('[role="alert"]')).toBeNull();
  expect(video.hasAttribute("src")).toBe(true);
});
it("releases a late created session after the player was closed", async () => {
  let finish!: (value: unknown) => void;
  vi.mocked(client.POST).mockImplementation(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }) as never,
  );
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose: () => {} }),
    document.body,
  );
  await tick();
  dispose();
  dispose = undefined;
  finish({ data: playback, response: new Response() });
  await tick();
  expect(client.DELETE).toHaveBeenCalled();
});
it("lists online history with a resume action", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: [{ source, position: 42, duration: 120, updatedAt: 1 }],
    response: new Response(),
  } as never);
  const play = vi.fn();
  dispose = render(() => createComponent(OnlineHistory, { onPlay: play }), document.body);
  await tick();
  const button = document.querySelector("button")!;
  expect(button.textContent).toContain("0:42");
  button.click();
  expect(play).toHaveBeenCalledWith(source);
});

it("keeps an idle ready session alive without claiming the user has watched it", async () => {
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose: () => {} }),
    document.body,
  );
  await tick();
  const video = document.querySelector("video")!;
  Object.defineProperty(video, "duration", { value: 120, configurable: true });
  video.dispatchEvent(new Event("loadedmetadata"));
  await vi.advanceTimersByTimeAsync(10000);
  expect(client.PATCH).toHaveBeenCalledWith(
    "/api/v1/online/playback/{id}",
    expect.objectContaining({ body: expect.objectContaining({ heartbeatOnly: true }) }),
  );
  expect(document.body.textContent).not.toContain("Playing");
});

it("preserves completion when a final heartbeat or close follows ended", async () => {
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose: () => {} }),
    document.body,
  );
  await tick();
  const video = document.querySelector("video")!;
  Object.defineProperty(video, "duration", { value: 120, configurable: true });
  video.dispatchEvent(new Event("loadedmetadata"));
  video.dispatchEvent(new Event("playing"));
  await tick();
  video.currentTime = 120;
  video.dispatchEvent(new Event("ended"));
  await tick();
  await vi.advanceTimersByTimeAsync(10000);
  dispose();
  dispose = undefined;
  await tick();
  expect(client.PATCH).toHaveBeenLastCalledWith(
    "/api/v1/online/playback/{id}",
    expect.objectContaining({
      body: expect.objectContaining({ ended: true, heartbeatOnly: false }),
    }),
  );
});

it("uses Hls.js with the local authenticated relay when native HLS is unavailable", async () => {
  vi.mocked(HTMLMediaElement.prototype.canPlayType).mockReturnValue("");
  hlsMock.load.mockClear();
  hlsMock.attach.mockClear();
  hlsMock.destroy.mockClear();
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose: () => {} }),
    document.body,
  );
  await vi.waitFor(() => expect(hlsMock.load).toHaveBeenCalledWith(playback.streamUrl));
  expect(hlsMock.attach).toHaveBeenCalledWith(document.querySelector("video"));
  dispose();
  dispose = undefined;
  await tick();
  expect(hlsMock.destroy).toHaveBeenCalled();
});

it("skips what is not music once and offers the song's karaoke versions", async () => {
  vi.mocked(client.POST).mockResolvedValue({
    data: {
      ...playback,
      position: 0,
      skip: [{ startMs: 0, endMs: 23000 }],
      song: { key: "youtube:Sj_9CiNkkn4", title: "Waterloo", artist: "ABBA" },
    },
    response: new Response(),
  } as never);
  const version = { url: "https://www.youtube.com/watch?v=wphW2H4ucg4", title: "Waterloo Karaoke" };
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => ({
    data: path.endsWith("/versions") ? [version] : undefined,
    response: new Response(),
  })) as never);
  const onPlay = vi.fn();
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose: () => {}, onPlay }),
    document.body,
  );
  await tick();
  const video = document.querySelector("video")!;
  Object.defineProperty(video, "duration", { value: 120, configurable: true });
  video.dispatchEvent(new Event("loadedmetadata"));
  video.currentTime = 0.2;
  video.dispatchEvent(new Event("timeupdate"));
  expect(video.currentTime).toBe(23);
  video.currentTime = 2;
  video.dispatchEvent(new Event("timeupdate"));
  expect(video.currentTime).toBe(2);
  expect(document.body.textContent).toContain("Skip parts without music");

  const press = (text: string) =>
    [...document.querySelectorAll("button")].find((b) => b.textContent?.includes(text))!.click();
  press("Karaoke versions");
  await tick();
  press("Waterloo Karaoke");
  expect(onPlay).toHaveBeenCalledWith(version.url, version.title);
});

it("is driven by a remote in TV mode", async () => {
  const play = vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
  const onClose = vi.fn();
  const underneath = vi.fn();
  window.addEventListener("keydown", underneath);
  const button = document.body.appendChild(document.createElement("button"));
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose, tv: true }),
    document.body.appendChild(document.createElement("div")),
  );
  await tick();
  const video = document.querySelector("video")!;
  Object.defineProperty(video, "duration", { value: 120, configurable: true });
  video.dispatchEvent(new Event("loadedmetadata"));
  expect(play, "starts by itself").toHaveBeenCalledTimes(1);
  expect(video.controls).toBe(false);

  const press = (key: string) =>
    button.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  press("ArrowRight");
  expect(video.currentTime).toBe(52);
  press("ArrowLeft");
  expect(video.currentTime).toBe(42);
  press("Enter");
  expect(play).toHaveBeenCalledTimes(2);
  // A video that is no song has only ambient light to choose.
  press("ArrowDown");
  const headings = [...document.querySelectorAll(".mbl-tv-tracks-heading")];
  expect(headings.map((h) => h.textContent)).toEqual(["Ambient light"]);
  press("ArrowDown");
  press("Enter");
  expect(document.querySelector("[data-testid=ambient]")).not.toBeNull();
  press("ArrowDown");
  press("Escape");
  expect(document.querySelector(".mbl-tv-tracks")).toBeNull();
  expect(onClose).not.toHaveBeenCalled();
  press("Escape");
  expect(onClose).toHaveBeenCalledTimes(1);
  expect(underneath, "the page under the video").not.toHaveBeenCalled();

  dispose?.();
  dispose = undefined;
  press("Enter");
  expect(underneath).toHaveBeenCalledTimes(1);
  window.removeEventListener("keydown", underneath);
});

it("offers other uploads of a YouTube video that does not start", async () => {
  vi.mocked(client.POST).mockResolvedValue({
    error: { error: { message: "The site refused to play this video right now." } },
    response: new Response(null, { status: 503 }),
  } as never);
  const upload = { url: "https://www.youtube.com/watch?v=bbbbbbbbbbb", title: "The same song" };
  const get = vi
    .spyOn(client, "GET")
    .mockResolvedValue({ data: [upload], response: new Response() } as never);
  const onPlay = vi.fn();
  const video = { ...source, url: "https://www.youtube.com/watch?v=aaaaaaaaaaa", title: "A song" };
  dispose = render(
    () => createComponent(OnlinePlayer, { source: video, onClose: () => {}, onPlay }),
    document.body,
  );
  await tick();
  const button = (text: string) =>
    [...document.querySelectorAll("button")].find((b) => b.textContent?.includes(text));
  button("Find another upload")!.click();
  await tick();
  expect(get).toHaveBeenCalledWith("/api/v1/online/other-uploads", {
    params: { query: { url: video.url, title: "A song" } },
  });
  button("The same song")!.click();
  expect(onPlay).toHaveBeenCalledWith(upload.url, upload.title);
});
it("sends the song's lyrics to the TV as subtitles, only when they are timed", async () => {
  const { castManager } = await import("../utils/cast");
  const cast = vi.spyOn(castManager, "requestCastSession").mockResolvedValue(undefined as never);
  vi.spyOn(castManager, "subscribe").mockImplementation(((
    listen: (state: { isCasting: boolean; isAvailable: boolean }) => void,
  ) => {
    listen({ isCasting: false, isAvailable: true });
    return () => {};
  }) as never);
  vi.mocked(client.POST).mockResolvedValue({
    data: { ...playback, song: { key: "youtube:aaaaaaaaaaa", title: "A song", artist: "Someone" } },
    response: new Response(),
  } as never);
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path.endsWith("/lyrics")
      ? {
          data: {
            itemId: 0,
            synced: true,
            source: "lrclib",
            offsetMs: 0,
            lines: [{ startMs: 1000, text: "La la" }],
          },
          response: new Response(),
        }
      : { error: {}, response: new Response(null, { status: 404 }) }) as never);
  const fetched = vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response("WEBVTT"));
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose: () => {} }),
    document.body,
  );
  await tick();
  await tick();
  const castButton = () =>
    [...document.querySelectorAll("button")].find((b) => b.textContent === "Cast to TV")!;
  castButton().click();
  await tick();
  await tick();
  const track = "/api/v1/online/playback/session/subtitles/lyrics.vtt";
  // With the key of this video, never the account's own sign-in.
  expect(cast.mock.calls[0][0]).toMatchObject({
    contentId: `${playback.streamUrl}?token=cast_key`,
    subtitles: [{ index: 0, url: `${track}?token=cast_key` }],
    subtitleIndex: 0,
  });

  fetched.mockResolvedValue(new Response(null, { status: 404 }));
  castButton().click();
  await tick();
  await tick();
  expect(cast.mock.calls[1][0]).toMatchObject({ subtitles: [], subtitleIndex: null });
});
it("gives the TV a smaller picture of its own and ends it with the cast", async () => {
  const { castManager } = await import("../utils/cast");
  let tell: (state: { isCasting: boolean; isAvailable: boolean }) => void = () => {};
  vi.spyOn(castManager, "subscribe").mockImplementation(((listen: typeof tell) => {
    tell = listen;
    listen({ isCasting: false, isAvailable: true });
    return () => {};
  }) as never);
  const hub = { profile: "nest-hub", maxHeight: 720, source: "receiver-probe" as const };
  const asked: unknown[] = [];
  vi.spyOn(castManager, "requestCastSession").mockImplementation(async (_media, _el, prepare) => {
    asked.push(await prepare!(hub));
    return true;
  });
  const start = (height: number, id: string, castToken: string) =>
    vi.mocked(client.POST).mockResolvedValueOnce({
      data: {
        ...playback,
        id,
        castToken,
        height,
        streamUrl: `/api/v1/online/playback/${id}/index.m3u8`,
      },
      response: new Response(),
    } as never);
  const ended = vi.mocked(client.DELETE);
  start(1080, "session", "cast_key");
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose: () => {} }),
    document.body,
  );
  await tick();
  start(720, "small", "cast_small");
  [...document.querySelectorAll("button")].find((b) => b.textContent === "Cast to TV")!.click();
  await tick();
  await tick();
  expect(vi.mocked(client.POST)).toHaveBeenLastCalledWith(
    "/api/v1/online/playback",
    expect.objectContaining({ body: expect.objectContaining({ profile: "nest-hub" }) }),
  );
  expect(asked[0]).toMatchObject({
    contentId: "/api/v1/online/playback/small/index.m3u8?token=cast_small",
  });
  tell({ isCasting: true, isAvailable: true });
  ended.mockClear();
  tell({ isCasting: false, isAvailable: true });
  expect(ended.mock.calls.map((c) => (c[1] as never as { params: object }).params)).toEqual([
    { path: { id: "small" } },
  ]);
});
