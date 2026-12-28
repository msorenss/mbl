import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import type { KaraokeRecording } from "../utils/karaokeRecordings";
import KaraokeRecordings from "./KaraokeRecordings";

const recording = (id: number, extra: Partial<KaraokeRecording> = {}): KaraokeRecording => ({
  id,
  itemId: 7,
  title: `Tune ${id}`,
  artist: "Nobody",
  startMs: 0,
  durationMs: 65_000,
  sizeBytes: 1_000_000,
  mimeType: "audio/webm",
  withMusic: true,
  key: 0,
  createdAt: 1_760_000_000_000,
  shared: false,
  mine: true,
  ownerName: "Anna",
  ...extra,
});

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === text);
const open = async (admin = false) => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string, options: never) => {
    if (path.endsWith("/settings")) return { data: { limitMb: 500 } };
    const { scope } = (options as { params: { query: { scope: string } } }).params.query;
    const recordings =
      scope === "mine"
        ? [recording(1)]
        : [recording(2, { mine: false, ownerName: "Bo", shared: true })];
    return { data: { recordings, usedBytes: 1_000_000, maxBytes: 500_000_000 } };
  }) as never);
  dispose = render(
    () => <KaraokeRecordings admin={admin} />,
    document.body.appendChild(document.createElement("div")),
  );
  await flush();
};

it("lists the account's recordings to hear, share and delete", async () => {
  await open();
  expect(document.body.textContent).toContain("Nobody – Tune 1");
  expect(document.body.textContent).toContain("1:05");
  expect(document.body.textContent).toContain("1.0 MB / 500.0 MB");
  expect(document.querySelector("select")).toBeNull();
  button("Listen")?.click();
  // jsdom plays nothing, so the copy every browser plays is asked for.
  expect(document.querySelector("audio")?.getAttribute("src")).toBe(
    "/api/v1/karaoke/recordings/1/audio?format=m4a",
  );
  expect(document.querySelector("a")?.getAttribute("href")).toBe(
    "/api/v1/karaoke/recordings/1/audio?download=1&format=m4a",
  );

  const patch = vi.spyOn(client, "PATCH").mockResolvedValue({ data: recording(1) } as never);
  document.querySelector<HTMLInputElement>("input[type=checkbox]")?.click();
  await flush();
  expect(patch.mock.calls[0]?.[1]).toMatchObject({ body: { shared: true } });

  const remove = vi.spyOn(client, "DELETE").mockResolvedValue({} as never);
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
  button("Delete")?.click();
  expect(remove).not.toHaveBeenCalled();
  confirm.mockReturnValue(true);
  button("Delete")?.click();
  await flush();
  expect(remove).toHaveBeenCalledTimes(1);
});

it("shows others' shared recordings without the owner's buttons", async () => {
  await open();
  button("Shared on this server")?.click();
  await flush();
  expect(document.body.textContent).toContain("Bo · ");
  expect(document.querySelector("input[type=checkbox]")).toBeNull();
  expect(button("Delete")).toBeUndefined();
});

it("lets an administrator set the space", async () => {
  await open(true);
  const put = vi.spyOn(client, "PUT").mockResolvedValue({ data: { limitMb: 0 } } as never);
  const select = document.querySelector("select") as HTMLSelectElement;
  expect(select.value).toBe("500");
  select.value = "0";
  select.dispatchEvent(new Event("change", { bubbles: true }));
  await flush();
  expect(put.mock.calls[0]?.[1]).toEqual({ body: { limitMb: 0 } });
});

it("plays a voice on its own over the song, in the key it was sung in", async () => {
  await open();
  dispose?.();
  document.body.innerHTML = "";
  vi.mocked(client.GET).mockResolvedValue({
    data: {
      recordings: [recording(3, { withMusic: false, key: -3, startMs: 10_000 })],
      usedBytes: 0,
      maxBytes: 1,
    },
  } as never);
  const post = vi.spyOn(client, "POST").mockResolvedValue({ data: { state: "ready" } } as never);
  const play = vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
  dispose = render(
    () => <KaraokeRecordings />,
    document.body.appendChild(document.createElement("div")),
  );
  await flush();
  button("Listen")?.click();
  await flush();
  await flush();
  expect(post.mock.calls[0]).toMatchObject([
    "/api/v1/items/{id}/karaoke/key",
    { params: { path: { id: 7 }, query: { semitones: -3, track: "song" } } },
  ]);
  const song = document.querySelector<HTMLAudioElement>("audio[data-song]");
  const voice = document.querySelector<HTMLAudioElement>("audio[controls]");
  expect(song?.getAttribute("src")).toBe(
    "/api/v1/items/7/karaoke/key/audio?semitones=-3&track=song",
  );
  if (!song || !voice) throw new Error("no sound");
  // The song starts where the singer did, and stops with the voice.
  Object.defineProperty(voice, "paused", { configurable: true, value: false });
  voice.currentTime = 2;
  voice.dispatchEvent(new Event("playing"));
  expect(song.currentTime).toBe(12);
  expect(play).toHaveBeenCalled();

  // Without the song the voice is still heard.
  song.dispatchEvent(new Event("error"));
  await flush();
  expect(document.body.textContent).toContain("you hear only the voice");
  expect(document.querySelector("audio[controls]")).not.toBeNull();
});
