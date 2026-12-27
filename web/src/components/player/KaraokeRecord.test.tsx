import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../../api/client";
import { musicDelay, recordingType } from "../../utils/karaokeRecorder";
import LyricsPanel from "../LyricsPanel";
import KaraokeRecord from "./KaraokeRecord";

/** A browser's recorder that hands over what it "heard" when it stops. */
class FakeRecorder {
  static isTypeSupported = (type: string) => type === "audio/mp4";
  state = "inactive";
  mimeType: string;
  ondataavailable: ((e: { data: Blob }) => void) | null = null;
  onstop: (() => void) | null = null;
  constructor(_stream: MediaStream, options: { mimeType: string }) {
    this.mimeType = options.mimeType;
  }
  start() {
    this.state = "recording";
  }
  pause() {
    this.state = "paused";
  }
  resume() {
    this.state = "recording";
  }
  stop() {
    this.state = "inactive";
    this.ondataavailable?.({ data: new Blob(["la la"], { type: this.mimeType }) });
    this.onstop?.();
  }
}

const track = { stop: vi.fn(), getSettings: () => ({}) };
let now = 0;
let dispose: (() => void) | undefined;
let post: ReturnType<typeof vi.spyOn>;
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.includes(text));

beforeEach(() => {
  now = 0;
  track.stop.mockReset();
  vi.stubGlobal("MediaRecorder", FakeRecorder);
  vi.stubGlobal("isSecureContext", true);
  vi.spyOn(performance, "now").mockImplementation(() => now);
  Object.defineProperty(navigator, "mediaDevices", {
    configurable: true,
    value: {
      getUserMedia: vi.fn(async () => ({
        getTracks: () => [track],
        getAudioTracks: () => [track],
      })),
    },
  });
  vi.spyOn(client, "GET").mockResolvedValue({ data: { maxBytes: 1000 } } as never);
  post = vi.spyOn(client, "POST").mockResolvedValue({ data: { id: 1 } } as never) as never;
});
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});
const show = (ui: () => unknown) => {
  dispose = render(ui as never, document.body.appendChild(document.createElement("div")));
};

it("listens only after a press, leaves out pauses and saves what was sung", async () => {
  const [playing, setPlaying] = createSignal(true);
  show(() => <KaraokeRecord itemId={7} clock={() => 61_000.4} playing={playing()} score={4200} />);
  await flush();
  expect(navigator.mediaDevices.getUserMedia).not.toHaveBeenCalled();
  button("Record")?.click();
  await flush();
  expect(navigator.mediaDevices.getUserMedia).toHaveBeenCalledTimes(1);
  now = 5000;
  setPlaying(false);
  now = 60_000;
  setPlaying(true);
  now = 62_000;
  button("Stop and save")?.click();
  await flush();
  expect(track.stop).toHaveBeenCalled();
  const [path, options] = post.mock.calls[0] as unknown as [string, never];
  expect(path).toBe("/api/v1/karaoke/recordings");
  expect(options).toMatchObject({
    params: {
      query: {
        itemId: 7,
        startMs: 61_000,
        durationMs: 7000,
        withMusic: false,
        key: 0,
        score: 4200,
      },
    },
    headers: { "Content-Type": "audio/mp4" },
  });
  expect(document.body.textContent).toContain("Saved.");
});

it("keeps a recording that could not be sent, and says why", async () => {
  post.mockResolvedValueOnce({
    error: { error: { code: "recordings_full", message: "full" } },
  } as never);
  show(() => <KaraokeRecord itemId={0} songKey="youtube:abcdefghijk" clock={() => 0} />);
  await flush();
  button("Record")?.click();
  await flush();
  now = 9000;
  button("Stop and save")?.click();
  await flush();
  expect(document.querySelector("[role=alert]")?.textContent).toContain("no room left");
  button("Try again")?.click();
  await flush();
  expect(post).toHaveBeenCalledTimes(2);
  expect((post.mock.calls[1] as never[])[1]).toMatchObject({
    params: { query: { songKey: "youtube:abcdefghijk" } },
  });
  expect(document.body.textContent).toContain("Saved.");
  expect(button("Try again")).toBeUndefined();
});

it("ends a recording of the voice alone when the key changes, under the key it was sung in", async () => {
  const [key, setKey] = createSignal(-3);
  show(() => <KaraokeRecord itemId={7} clock={() => 0} playing keyShift={key()} />);
  await flush();
  button("Record")?.click();
  await flush();
  now = 9000;
  setKey(-2);
  await flush();
  expect(post).toHaveBeenCalledTimes(1);
  expect((post.mock.calls[0] as never[])[1]).toMatchObject({ params: { query: { key: -3 } } });
});

it("saves what was sung when the player goes on to the next song", async () => {
  show(() => <KaraokeRecord itemId={7} clock={() => 0} playing />);
  await flush();
  button("Record")?.click();
  await flush();
  now = 9000;
  dispose?.();
  dispose = undefined;
  await flush();
  expect(track.stop).toHaveBeenCalled();
  expect(post).toHaveBeenCalledTimes(1);
});

it("saves under its own song when a room goes on to the next one in the same view", async () => {
  const lines = [
    { startMs: 0, text: "la" },
    { startMs: 5000, text: "lo" },
  ];
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    if (path.includes("lyrics")) return { data: { synced: true, source: "lrc", lines } };
    if (path.includes("recordings")) return { data: { maxBytes: 1000 } };
    return { data: undefined };
  }) as never);
  const settle = async () => {
    for (let n = 0; n < 8; n++) await flush();
  };
  const [item, setItem] = createSignal(7);
  const [clock, setClock] = createSignal(3000);
  show(() => (
    <LyricsPanel
      itemId={item()}
      timeMs={clock()}
      mode="karaoke"
      clock={clock}
      playing
      remoteSound
    />
  ));
  await settle();
  button("Record")?.click();
  await settle();
  now = 9000;
  setClock(0);
  setItem(8);
  await settle();
  expect(track.stop).toHaveBeenCalled();
  expect(post).toHaveBeenCalledTimes(1);
  expect((post.mock.calls[0] as never[])[1]).toMatchObject({
    params: { query: { itemId: 7, startMs: 3000, durationMs: 9000 } },
  });
  // The next song can be recorded too.
  expect(button("Record")).toBeDefined();
});

it("is not offered when recordings are off or the browser cannot record", async () => {
  vi.mocked(client.GET).mockResolvedValue({ data: { maxBytes: 0 } } as never);
  show(() => <KaraokeRecord itemId={7} clock={() => 0} />);
  await flush();
  expect(button("Record")).toBeUndefined();
  vi.stubGlobal("MediaRecorder", undefined);
  expect(recordingType()).toBeNull();
});

it("holds the music back as long as the voice is late", () => {
  expect(musicDelay(0.02, 0.01, 120)).toBeCloseTo(0.15);
  expect(musicDelay(0, 0, -200)).toBe(0);
  expect(musicDelay(0.5, 0.5, 600)).toBe(1);
  expect(musicDelay(Number.NaN, 0, 0)).toBe(0);
});
