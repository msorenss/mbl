import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import {
  createSpotifyRemote,
  nextReadIn,
  positionAt,
  type SpotifyState,
} from "../utils/spotifyRemote";
import SpotifyRemote from "./SpotifyRemote";

vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));

// A made-up song.
const playing: SpotifyState = {
  playing: true,
  progressMs: 5_000,
  device: {
    id: "d1",
    name: "Kitchen",
    kind: "speaker",
    active: true,
    restricted: false,
    volume: 40,
  },
  item: { title: "Blue Door", by: ["Nobody"], durationMs: 200_000 },
  controls: { play: false, pause: true, next: true, previous: false },
};
const nothing: SpotifyState = {
  playing: false,
  progressMs: 0,
  controls: { play: false, pause: false, next: false, previous: false },
};

let dispose: (() => void) | undefined;
let now: SpotifyState;
beforeEach(() => {
  vi.useFakeTimers();
  now = playing;
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => ({
    data: path.endsWith("/devices")
      ? [playing.device, { ...playing.device, id: "d2", name: "Phone", active: false }]
      : now,
    response: { ok: true, status: 200 },
  })) as never);
});
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const settle = () => vi.advanceTimersByTimeAsync(1);
function show() {
  const [on, setOn] = createSignal(true);
  dispose = render(() => {
    // Made once: a call in the property would make a new remote at every read.
    const remote = createSpotifyRemote(on);
    return <SpotifyRemote remote={remote} />;
  }, document.body);
  return setOn;
}
const press = (label: string) =>
  document.querySelector(`button[aria-label="${label}"]`) as HTMLButtonElement;

it("follows a playing song without passing its end, and reads again when it is over", () => {
  expect(positionAt(playing, 3_000)).toBe(8_000);
  expect(positionAt(playing, 500_000)).toBe(200_000);
  expect(positionAt({ ...playing, playing: false }, 3_000)).toBe(5_000);
  expect(nextReadIn(playing)).toBe(5_000);
  expect(nextReadIn({ ...playing, progressMs: 199_000 })).toBe(1_600);
  expect(nextReadIn(nothing)).toBe(5_000);
});

it("shows the song and sends a press, then reads what became of it", async () => {
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue({ response: { ok: true, status: 204 } } as never);
  show();
  await settle();
  expect(document.body.textContent).toContain("Blue Door");
  expect(press("Previous").disabled).toBe(true);
  now = { ...playing, playing: false, controls: { ...playing.controls, play: true, pause: false } };
  press("Pause").click();
  await vi.advanceTimersByTimeAsync(700);
  expect(post).toHaveBeenCalledWith("/api/v1/users/me/spotify/player", {
    body: { action: "pause" },
  });
  expect(press("Play").disabled).toBe(false);
  const select = document.querySelector("select") as HTMLSelectElement;
  expect(select.value).toBe("d1");
  select.value = "d2";
  select.dispatchEvent(new Event("change", { bubbles: true }));
  await settle();
  expect(post).toHaveBeenLastCalledWith("/api/v1/users/me/spotify/player", {
    body: { action: "transfer", deviceId: "d2", play: false },
  });
});

it("says why Spotify refused, and what to do when nothing plays", async () => {
  now = nothing;
  show();
  await settle();
  expect(document.body.textContent).toContain("Nothing plays on Spotify right now");
  expect(press("Next")).toBeNull();
  vi.spyOn(client, "POST").mockResolvedValue({
    error: { error: { code: "conflict", message: "Spotify does not allow that right now" } },
    response: { ok: false, status: 409 },
  } as never);
  const select = document.querySelector("select") as HTMLSelectElement;
  select.value = "d2";
  select.dispatchEvent(new Event("change", { bubbles: true }));
  await settle();
  // It stays while what plays is read again.
  await vi.advanceTimersByTimeAsync(12_000);
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("Spotify");
});

it("asks Spotify nothing once it is turned off", async () => {
  const off = show();
  await settle();
  const get = vi.mocked(client.GET);
  off(false);
  get.mockClear();
  await vi.advanceTimersByTimeAsync(20_000);
  expect(get).not.toHaveBeenCalled();
});
