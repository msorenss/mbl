import { createRoot, createSignal } from "solid-js";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { createSpotifyPlayer } from "../utils/spotifyPlayer";

interface Options {
  name: string;
  getOAuthToken: (cb: (token: string) => void) => void;
}

/** A stand-in for Spotify's player: what MBL told it, and a way to raise its events. */
class FakePlayer {
  static last: FakePlayer;
  calls: string[] = [];
  listeners: Record<string, (e: unknown) => void> = {};
  options: Options;
  constructor(options: Options) {
    this.options = options;
    FakePlayer.last = this;
  }
  addListener(event: string, cb: (e: unknown) => void) {
    this.listeners[event] = cb;
  }
  async connect() {
    this.calls.push("connect");
    return true;
  }
  disconnect() {
    this.calls.push("disconnect");
  }
  async activateElement() {
    this.calls.push("activate");
  }
  async pause() {
    this.calls.push("pause");
  }
  async resume() {
    this.calls.push("resume");
  }
}

const scripts = () => document.querySelectorAll('script[src*="sdk.scdn.co"]');
const [occupied, setOccupied] = createSignal(false);
const ready = vi.fn();
const change = vi.fn();
let dispose: (() => void) | undefined;
const make = () =>
  createRoot((d) => {
    dispose = d;
    return createSpotifyPlayer({ occupied, onReady: ready, onChange: change });
  });
const settle = () => new Promise((r) => setTimeout(r, 0));

beforeEach(() => {
  setOccupied(false);
  vi.spyOn(client, "POST").mockResolvedValue({
    data: { token: "made-up", expiresAt: 1 },
    response: { ok: true, status: 200 },
  } as never);
});
afterEach(() => {
  dispose?.();
  dispose = undefined;
  delete window.Spotify;
  for (const s of scripts()) s.remove();
  vi.restoreAllMocks();
  ready.mockClear();
  change.mockClear();
});

it("loads Spotify's script only after a press, and says when it cannot", async () => {
  const here = make();
  expect(scripts()).toHaveLength(0);
  const started = here.start();
  expect(scripts()).toHaveLength(1);
  scripts()[0].dispatchEvent(new Event("error"));
  await started;
  expect(here.state()).toBe("off");
  expect(here.error()).toContain("ad blocker");
  expect(scripts()).toHaveLength(0);
  // A new press tries again.
  const again = here.start();
  window.Spotify = { Player: FakePlayer as never };
  window.onSpotifyWebPlaybackSDKReady?.();
  await again;
  expect(FakePlayer.last.calls).toEqual(["activate", "connect"]);
});

it("becomes a device with the person's token, and stops with the page", async () => {
  window.Spotify = { Player: FakePlayer as never };
  const here = make();
  await here.start();
  const player = FakePlayer.last;
  const token = vi.fn();
  player.options.getOAuthToken(token);
  await settle();
  expect(token).toHaveBeenCalledWith("made-up");
  player.listeners.ready({ device_id: "web1" });
  expect(here.state()).toBe("on");
  expect(ready).toHaveBeenCalledWith("web1");
  player.listeners.player_state_changed({ paused: false });
  player.listeners.player_state_changed({ paused: false });
  expect(change).toHaveBeenCalledTimes(1);
  dispose?.();
  dispose = undefined;
  expect(player.calls).toContain("disconnect");
});

it("never sounds together with MBL's own player", async () => {
  window.Spotify = { Player: FakePlayer as never };
  const here = make();
  await here.start();
  const player = FakePlayer.last;
  player.listeners.ready({ device_id: "web1" });
  setOccupied(true);
  expect(player.calls.filter((c) => c === "pause")).toHaveLength(1);
  player.listeners.player_state_changed({ paused: false });
  expect(player.calls.filter((c) => c === "pause")).toHaveLength(2);
  expect(here.error()).toContain("paused because MBL plays");
  // Other sound on the page, too.
  setOccupied(false);
  const audio = document.createElement("audio");
  document.body.append(audio);
  audio.dispatchEvent(new Event("play"));
  expect(player.calls.filter((c) => c === "pause")).toHaveLength(3);
  audio.remove();
});

it("asks for one more press when the browser holds the sound back, and explains an ending", async () => {
  window.Spotify = { Player: FakePlayer as never };
  const here = make();
  await here.start();
  const player = FakePlayer.last;
  player.listeners.autoplay_failed({});
  expect(here.needsPress()).toBe(true);
  here.press();
  expect(player.calls).toContain("resume");
  player.listeners.account_error({ message: "no" });
  expect(here.state()).toBe("off");
  expect(here.error()).toContain("Premium");
});

it("says each time that the browser cannot play, also when the connection fails first", async () => {
  window.Spotify = { Player: FakePlayer as never };
  const refused = vi.spyOn(FakePlayer.prototype, "connect").mockResolvedValue(false);
  const here = make();
  const started = here.start();
  await settle();
  FakePlayer.last.listeners.initialization_error({ message: "no" });
  await started;
  expect(here.error()).toBe("This browser cannot play Spotify.");
  await here.start();
  expect(here.error()).toBe("This browser cannot play Spotify.");
  expect(refused).toHaveBeenCalledTimes(1);
});
