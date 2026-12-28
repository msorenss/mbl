import { createRoot, createSignal } from "solid-js";
import { afterEach, expect, it, vi } from "vitest";
import type { WatchGroup } from "../../utils/syncPlay";
import { useWatchTogether } from "./useWatchTogether";

const fake = vi.hoisted(() => ({
  last: null as null | {
    handlers: { onState: (g: unknown) => void; onLeft: (reason: string) => void };
    send: ReturnType<typeof vi.fn>;
    close: ReturnType<typeof vi.fn>;
  },
}));

vi.mock("../../utils/syncPlay", async (original) => {
  const actual = await original<typeof import("../../utils/syncPlay")>();
  class FakeTogether {
    clock = { serverNow: () => Date.now() };
    send = vi.fn();
    close = vi.fn();
    handlers: { onState: (g: unknown) => void; onLeft: (reason: string) => void };
    constructor(_ref: unknown, handlers: FakeTogether["handlers"]) {
      this.handlers = handlers;
      fake.last = this;
    }
  }
  return { ...actual, WatchTogether: FakeTogether };
});

afterEach(() => {
  fake.last = null;
  vi.useRealTimers();
});

const ref = { groupId: "g1", memberId: "m1" } as never;
const group = (patch: Partial<WatchGroup>): WatchGroup =>
  ({
    at: Date.now() - 1000,
    finished: false,
    hostName: "Host",
    hostUserId: 1,
    id: "g1",
    index: 0,
    itemId: 7,
    itemTitle: "Film",
    members: [],
    positionMs: 30_000,
    state: "paused",
    ...patch,
  }) as WatchGroup;
const video = () =>
  ({
    currentTime: 10,
    paused: false,
    seeking: false,
    readyState: 4,
    playbackRate: 1,
    buffered: { length: 0, start: () => 0, end: () => 0 },
    pause: vi.fn(),
    play: vi.fn(() => Promise.resolve()),
  }) as unknown as HTMLVideoElement & { pause: ReturnType<typeof vi.fn> };

const hook = (opts: { ref?: never; casting?: boolean; onPlayNext?: (n: unknown) => void } = {}) => {
  const vid = video();
  let dispose = () => {};
  const [casting, setCasting] = createSignal(opts.casting ?? false);
  const h = createRoot((d) => {
    dispose = d;
    return useWatchTogether({
      ref: "ref" in opts ? opts.ref : ref,
      video: () => vid,
      isCasting: casting,
      mediaItemId: () => 7,
      onPlayNext: opts.onPlayNext,
    });
  });
  return { h, vid, dispose, setCasting };
};

it("does nothing without a group", () => {
  const { h, dispose } = hook({ ref: undefined });
  expect(fake.last).toBeNull();
  expect(h.active()).toBe(false);
  expect(h.inGroup()).toBe(false);
  h.send({ type: "play" });
  h.follow();
  dispose();
});

it("pauses and moves to the group's position, and marks the seek as its own", () => {
  const { h, vid, dispose } = hook();
  fake.last?.handlers.onState(group({ state: "paused", positionMs: 30_000 }));
  expect(h.group()?.state).toBe("paused");
  expect(vid.pause).toHaveBeenCalled();
  expect(vid.currentTime).toBe(30);
  expect(h.recentOwnSeek()).toBe(true);
  dispose();
});

it("hands over to the next title when the group moves on", () => {
  const onPlayNext = vi.fn();
  const { dispose } = hook({ onPlayNext });
  fake.last?.handlers.onState(group({ itemId: 8, itemTitle: "Next", positionMs: 0 }));
  expect(onPlayNext).toHaveBeenCalledWith(
    expect.objectContaining({ itemId: 8, title: "Next", watchGroup: ref }),
  );
  dispose();
});

it("sends while in the group, not while casting, and leaving closes the membership", () => {
  const { h, dispose, setCasting } = hook();
  const conn = fake.last;
  h.send({ type: "play" });
  expect(conn?.send).toHaveBeenCalledWith({ type: "play" });
  setCasting(true);
  expect(h.active()).toBe(true);
  expect(h.inGroup()).toBe(false);
  h.leave();
  expect(conn?.close).toHaveBeenCalledWith(true);
  expect(h.active()).toBe(false);
  expect(h.group()).toBeNull();
  dispose();
});

it("shows why the group ended", () => {
  const { h, dispose } = hook();
  fake.last?.handlers.onLeft("The host ended the group.");
  expect(h.notice()).toBe("The host ended the group.");
  expect(h.active()).toBe(false);
  dispose();
});

it("keeps the membership when the player is replaced by the next title", () => {
  const { dispose } = hook();
  const conn = fake.last;
  dispose();
  expect(conn?.close).toHaveBeenCalledWith(false);
});

it("says once that it has caught up when the group marked it as catching up", () => {
  const { vid, dispose } = hook();
  const conn = fake.last;
  const member = (lagging: boolean) => ({
    id: "m1",
    name: "Me",
    isHost: false,
    connected: true,
    ready: false,
    buffering: false,
    lagging,
  });
  // The group plays from 30 s since one second ago; this player is in step.
  const playing = group({ state: "playing", positionMs: 30_000, members: [member(true)] });
  vid.currentTime = 31;
  fake.last?.handlers.onState(playing);
  expect(conn?.send).toHaveBeenCalledWith(expect.objectContaining({ type: "ready", itemId: 7 }));
  conn?.send.mockClear();
  fake.last?.handlers.onState({ ...playing });
  expect(conn?.send).not.toHaveBeenCalled();
  // Not marked as catching up: nothing to say.
  fake.last?.handlers.onState(
    group({
      state: "playing",
      positionMs: 30_000,
      at: Date.now() - 1000,
      members: [member(false)],
    }),
  );
  expect(conn?.send).not.toHaveBeenCalled();
  dispose();
});

it("starts after a slow seek instead of chasing the group with new ones", () => {
  vi.useFakeTimers();
  const { h, vid, dispose } = hook();
  Object.assign(vid, { paused: true, currentTime: 0 });
  let at = 0;
  const seeks: number[] = [];
  Object.defineProperty(vid, "currentTime", {
    get: () => at,
    set: (to: number) => {
      at = to;
      seeks.push(to);
      Object.assign(vid, { seeking: true, readyState: 1 });
    },
  });
  fake.last?.handlers.onState(group({ state: "playing", positionMs: 30_000 }));
  expect(seeks).toHaveLength(1);
  // Loading took longer than the group stands still for: it is two seconds further on.
  vi.advanceTimersByTime(2000);
  Object.assign(vid, { seeking: false, readyState: 4 });
  h.follow();
  expect(vid.play).toHaveBeenCalled();
  expect(seeks).toHaveLength(1);
  dispose();
});
