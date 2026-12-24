import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { KaraokeSong } from "./KaraokeNotes";
import KaraokeSinger from "./KaraokeSinger";

vi.mock("../../utils/pitch", async (original) => ({
  ...(await original<typeof import("../../utils/pitch")>()),
  // Whoever sings here always sings middle C.
  detectPitch: () => ({ hz: 261.63, clarity: 1 }),
}));

const song = (pitch: number): KaraokeSong =>
  ({
    minPitch: pitch,
    maxPitch: pitch,
    voices: [
      {
        lines: [
          {
            startMs: 0,
            endMs: 10_000,
            notes: [{ startMs: 0, durationMs: 10_000, pitch, kind: "normal", text: "la" }],
          },
        ],
      },
    ],
  }) as unknown as KaraokeSong;

let frame: (() => void) | undefined;
let dispose: (() => void) | undefined;
beforeEach(() => {
  vi.stubGlobal("isSecureContext", true);
  vi.stubGlobal("requestAnimationFrame", (next: () => void) => {
    frame = next;
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", () => {
    frame = undefined;
  });
  vi.stubGlobal(
    "AudioContext",
    class {
      sampleRate = 48_000;
      createAnalyser = () => ({ fftSize: 2048, getFloatTimeDomainData() {} });
      createMediaStreamSource = () => ({ connect() {} });
      close = async () => {};
    },
  );
  const track = { stop() {}, getSettings: () => ({}) };
  Object.defineProperty(navigator, "mediaDevices", {
    configurable: true,
    value: {
      getUserMedia: async () => ({ getTracks: () => [track], getAudioTracks: () => [track] }),
    },
  });
});
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.unstubAllGlobals();
});

it("starts the points over with a new song's notes, but not with the same song's", async () => {
  const [notes, setNotes] = createSignal(song(0));
  const [subject, setSubject] = createSignal("7");
  let clock = 1000;
  const onScore = vi.fn();
  dispose = render(
    () => (
      <KaraokeSinger
        song={notes()}
        subject={subject()}
        timeMs={0}
        clock={() => clock}
        playing
        remoteSound
        onScore={onScore}
      />
    ),
    document.body.appendChild(document.createElement("div")),
  );
  const points = () =>
    Number(document.querySelector(".mbl-karaoke-score")?.textContent?.replace(/\D/g, ""));
  const sing = (frames: number) => {
    for (let n = 0; n < frames; n++) {
      clock += 50;
      frame?.();
    }
  };
  document.querySelector("button")?.click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  sing(40);
  const before = points();
  expect(before).toBeGreaterThan(1000);

  setNotes(song(0));
  expect(points()).toBe(before);

  // The next song, half an octave away: nothing more is right.
  setSubject("8");
  setNotes(song(6));
  expect(points()).toBe(0);
  expect(onScore).toHaveBeenLastCalledWith(0);
  clock = 1000;
  sing(40);
  expect(points()).toBe(0);
});
