import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { connectMediaSession, setMediaSessionInfo, setMediaSessionPosition } from "./mediaSession";

class FakeMetadata {
  init: MediaMetadataInit;
  constructor(init: MediaMetadataInit) {
    this.init = init;
  }
}

function fakeSession() {
  const handlers = new Map<string, MediaSessionActionHandler | null>();
  return {
    handlers,
    metadata: null as unknown,
    playbackState: "none" as MediaSessionPlaybackState,
    setActionHandler: vi.fn((action: string, handler: MediaSessionActionHandler | null) => {
      if (action === "skipad") throw new TypeError("unknown action");
      handlers.set(action, handler);
    }),
    setPositionState: vi.fn(),
  };
}

describe("mediaSession", () => {
  let media: ReturnType<typeof fakeSession>;

  beforeEach(() => {
    media = fakeSession();
    Object.defineProperty(navigator, "mediaSession", { value: media, configurable: true });
    vi.stubGlobal("MediaMetadata", FakeMetadata);
  });

  afterEach(() => {
    Reflect.deleteProperty(navigator, "mediaSession");
    vi.unstubAllGlobals();
  });

  it("shows title, subtitle and artwork", () => {
    setMediaSessionInfo({
      title: "Film",
      subtitle: "S1 · E2",
      artworkUrl: "/api/v1/images/7?w=480",
    });
    const init = (media.metadata as FakeMetadata).init;
    expect(init.title).toBe("Film");
    expect(init.artist).toBe("S1 · E2");
    expect(init.artwork).toEqual([{ src: "/api/v1/images/7?w=480", sizes: "480x720" }]);
  });

  it("routes system actions to the player and clears them on disconnect", () => {
    const controls = {
      play: vi.fn(),
      pause: vi.fn(),
      seekBy: vi.fn(),
      seekTo: vi.fn(),
      next: vi.fn(),
    };
    const disconnect = connectMediaSession(controls);
    const call = (action: string, details: Partial<MediaSessionActionDetails> = {}) =>
      media.handlers.get(action)?.({ action, ...details } as MediaSessionActionDetails);

    call("play");
    call("pause");
    call("seekbackward");
    call("seekforward", { seekOffset: 30 });
    call("seekto", { seekTime: 95 });
    call("nexttrack");
    expect(controls.play).toHaveBeenCalledOnce();
    expect(controls.pause).toHaveBeenCalledOnce();
    expect(controls.seekBy.mock.calls).toEqual([[-10], [30]]);
    expect(controls.seekTo).toHaveBeenCalledWith(95);
    expect(controls.next).toHaveBeenCalledOnce();
    expect(media.handlers.get("previoustrack")).toBeNull();

    disconnect();
    expect([...media.handlers.values()].every((h) => h === null)).toBe(true);
    expect(media.metadata).toBeNull();
  });

  it("reports position only once the duration is known", () => {
    setMediaSessionPosition(Number.NaN, 0, 1, true);
    expect(media.setPositionState).not.toHaveBeenCalled();
    expect(media.playbackState).toBe("playing");

    setMediaSessionPosition(100, 120, 1, false);
    expect(media.setPositionState).toHaveBeenCalledWith({
      duration: 100,
      playbackRate: 1,
      position: 100,
    });
    expect(media.playbackState).toBe("paused");
  });

  it("does nothing where the API is missing", () => {
    Reflect.deleteProperty(navigator, "mediaSession");
    expect(() => {
      setMediaSessionInfo({ title: "x" });
      connectMediaSession({ play() {}, pause() {}, seekBy() {}, seekTo() {} })();
      setMediaSessionPosition(1, 0, 1, true);
    }).not.toThrow();
  });
});
