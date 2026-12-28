import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import type { components } from "../api/schema";
import { OnlinePlayer } from "./OnlinePlayer";

const audio = vi.hoisted(() => ({ graph: {}, cut: vi.fn(), backing: vi.fn(), made: vi.fn() }));
vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
vi.mock("../utils/audioGraph", async (original) => ({
  ...(await original<typeof import("../utils/audioGraph")>()),
  audioGraph: () => {
    audio.made();
    return audio.graph;
  },
  existingAudioGraph: () => (audio.made.mock.calls.length ? audio.graph : null),
  wakeAudioGraph: () => {},
  closeAudioGraph: () => {},
}));
vi.mock("../utils/backingTrack", () => ({ setBackingTrack: audio.backing }));
vi.mock("../utils/vocalCut", async (original) => ({
  ...(await original<typeof import("../utils/vocalCut")>()),
  setVocalCut: audio.cut,
}));

const source = {
  id: "source",
  url: "https://example.org/song",
  title: "Song",
  kind: "video",
  episodes: [],
  availability: "external_player",
  checkedAt: 1,
} as unknown as components["schemas"]["OnlineSource"];

let dispose: (() => void) | undefined;
let separated = false;
let streamUrl = "";
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const vocals = () => document.querySelector<HTMLSelectElement>('select[aria-label="Vocals"]');
const choose = async (value: string) => {
  const select = vocals()!;
  select.value = value;
  select.dispatchEvent(new Event("change", { bubbles: true }));
  await tick();
};
const open = async (song: object | null = { key: "youtube:abc", title: "Song" }) => {
  vi.spyOn(client, "POST").mockResolvedValue({
    data: {
      id: "session",
      streamUrl,
      castToken: "cast_key",
      hls: false,
      position: 0,
      expiresAt: Date.now() + 600000,
      song,
    },
    response: new Response(),
  } as never);
  dispose = render(
    () => createComponent(OnlinePlayer, { source, onClose: () => {} }),
    document.body,
  );
  await tick();
  await tick();
};

beforeEach(() => {
  separated = false;
  streamUrl = "/api/v1/online/playback/session/stream";
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  vi.spyOn(HTMLMediaElement.prototype, "load").mockImplementation(() => {});
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path.endsWith("/karaoke/stems")
      ? { data: { state: separated ? "ready" : "none", canSeparate: false } }
      : { error: {}, response: new Response(null, { status: 404 }) }) as never);
  const gone = { response: new Response(null, { status: 204 }) } as never;
  vi.spyOn(client, "PATCH").mockResolvedValue(gone);
  vi.spyOn(client, "DELETE").mockResolvedValue(gone);
});
afterEach(async () => {
  dispose?.();
  dispose = undefined;
  await tick();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  for (const mock of [audio.cut, audio.backing, audio.made]) mock.mockClear();
});

it("makes the singer of a karaoke video quieter without a separated voice", async () => {
  await open();
  expect([...vocals()!.options].map((o) => o.value)).toEqual(["normal", "quieter", "off"]);
  // The video's own sound is left alone until something is chosen.
  expect(audio.made).not.toHaveBeenCalled();
  await choose("quieter");
  expect(audio.cut).toHaveBeenLastCalledWith(audio.graph, "quieter");
  await choose("off");
  expect(audio.cut).toHaveBeenLastCalledWith(audio.graph, "off");
  expect(audio.backing).toHaveBeenLastCalledWith(audio.graph, expect.anything(), null);
  await choose("normal");
  expect(audio.cut).toHaveBeenLastCalledWith(audio.graph, "normal");
});

it("plays a separated backing track uncut, and cuts the video again after it", async () => {
  separated = true;
  await open();
  expect([...vocals()!.options].map((o) => o.value)).toContain("backing");
  await choose("backing");
  expect(audio.backing).toHaveBeenLastCalledWith(
    audio.graph,
    expect.anything(),
    "/api/v1/online/songs/youtube%3Aabc/karaoke/backing",
  );
  expect(audio.cut).toHaveBeenLastCalledWith(audio.graph, "normal");
  await choose("off");
  expect(audio.backing).toHaveBeenLastCalledWith(audio.graph, expect.anything(), null);
  expect(audio.cut).toHaveBeenLastCalledWith(audio.graph, "off");
});

it("offers no vocals for a stream from another site or a video that is no song", async () => {
  streamUrl = "https://other.example/video.mp4";
  await open();
  expect(vocals()).toBeNull();
  dispose?.();
  document.body.innerHTML = "";
  streamUrl = "/api/v1/online/playback/session/stream";
  await open(null);
  expect(vocals()).toBeNull();
});
