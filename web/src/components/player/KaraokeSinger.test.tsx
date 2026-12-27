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

it("starts the points over at another level, and tells the room which one", async () => {
  localStorage.clear();
  let clock = 1000;
  const onSinging = vi.fn();
  dispose = render(
    () => (
      <KaraokeSinger
        // Two semitones above what is sung: right on easy only.
        song={song(2)}
        timeMs={0}
        clock={() => clock}
        playing
        onSinging={onSinging}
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
  expect(onSinging).toHaveBeenLastCalledWith(true, 0, "normal");
  sing(40);
  expect(points()).toBe(0);
  const level = document.querySelector<HTMLSelectElement>('select[name="level"]');
  if (!level) throw new Error("no level");
  level.value = "easy";
  level.dispatchEvent(new Event("change", { bubbles: true }));
  expect(onSinging).toHaveBeenLastCalledWith(true, 0, "easy");
  sing(40);
  expect(points()).toBeGreaterThan(1000);
  level.value = "hard";
  level.dispatchEvent(new Event("change", { bubbles: true }));
  expect(points()).toBe(0);
  expect(localStorage.getItem("mbl.karaoke.level")).toBe("hard");
  localStorage.clear();
});

/** Two microphones beside the default; `ask` answers for the browser. */
function twoMicrophones(ask: (audio: MediaTrackConstraints) => Promise<unknown>) {
  const device = (deviceId: string, label: string) => ({ kind: "audioinput", deviceId, label });
  Object.defineProperty(navigator, "mediaDevices", {
    configurable: true,
    value: {
      enumerateDevices: async () => [device("a", "Mic A"), device("b", "Mic B")],
      getUserMedia: ({ audio }: { audio: MediaTrackConstraints }) => ask(audio),
    },
  });
}
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const wanted = (audio: MediaTrackConstraints) =>
  (audio.deviceId as { exact: string } | undefined)?.exact ?? "";
const show = () => {
  dispose = render(
    () => <KaraokeSinger song={song(0)} timeMs={0} playing />,
    document.body.appendChild(document.createElement("div")),
  );
};

it("changes microphone twice quickly and goes on singing in the last one", async () => {
  localStorage.clear();
  const open: Record<string, { stop: ReturnType<typeof vi.fn> }> = {};
  const late: (() => void)[] = [];
  twoMicrophones((audio) => {
    const id = wanted(audio);
    const track = { stop: vi.fn(), getSettings: () => ({}) };
    open[id] = track;
    const stream = { getTracks: () => [track], getAudioTracks: () => [track] };
    // The first one asked for answers last.
    return id === "a"
      ? new Promise((resolve) => late.push(() => resolve(stream)))
      : Promise.resolve(stream);
  });
  show();
  await flush();
  document.querySelector("button")?.click();
  await flush();
  const select = document.querySelector<HTMLSelectElement>('select[name="microphone"]');
  if (!select) throw new Error("no microphones");
  expect([...select.options].map((o) => o.textContent)).toEqual([
    "Default microphone",
    "Mic A",
    "Mic B",
  ]);
  for (const value of ["1", "2"]) {
    select.value = value;
    select.dispatchEvent(new Event("change", { bubbles: true }));
  }
  await flush();
  for (const answer of late) answer();
  await flush();
  expect(document.querySelector(".mbl-karaoke-score")).not.toBeNull();
  expect(open.a.stop).toHaveBeenCalled();
  expect(open.b.stop).not.toHaveBeenCalled();
  expect(open[""].stop).toHaveBeenCalled();
  expect(JSON.parse(localStorage.getItem("mbl.karaoke.mic") ?? "{}").deviceId).toBe("b");
  // The next time it is the one shown.
  dispose?.();
  show();
  await flush();
  expect(document.querySelector<HTMLSelectElement>('select[name="microphone"]')?.value).toBe("2");
  localStorage.clear();
});

it("says so when the chosen microphone is missing, and when it is pulled out", async () => {
  localStorage.setItem(
    "mbl.karaoke.mic",
    JSON.stringify({ deviceId: "gone", label: "Party mic", side: "both" }),
  );
  const track = { stop() {}, getSettings: () => ({}), onended: null as (() => void) | null };
  twoMicrophones(async (audio) => {
    if (wanted(audio)) throw new DOMException("gone", "OverconstrainedError");
    return { getTracks: () => [track], getAudioTracks: () => [track] };
  });
  show();
  document.querySelector("button")?.click();
  await flush();
  const problem = () => document.querySelector(".mbl-karaoke-problem")?.textContent;
  expect(problem()).toBe("Party mic is not connected. The default microphone is used.");
  expect(document.querySelector(".mbl-karaoke-score")).not.toBeNull();
  track.onended?.();
  expect(problem()).toBe("The microphone was disconnected.");
  expect(document.querySelector(".mbl-karaoke-score")).toBeNull();
  localStorage.clear();
});

it("takes the key off the voice: three semitones lower is on the note in a song played so", async () => {
  // The note is D sharp; the singer sings the C three semitones below it.
  const [key, setKey] = createSignal(0);
  let clock = 1000;
  dispose = render(
    () => (
      <KaraokeSinger
        song={song(3)}
        timeMs={clock}
        clock={() => clock}
        playing
        remoteSound
        keyShift={key()}
      />
    ),
    document.body.appendChild(document.createElement("div")),
  );
  document.querySelector<HTMLButtonElement>("button")?.click();
  await vi.waitFor(() => expect(frame).toBeDefined());
  const sing = () => {
    for (let n = 0; n < 40; n++) {
      clock += 50;
      frame?.();
    }
    return Number(document.querySelector(".mbl-karaoke-score")?.textContent?.replace(/\D/g, ""));
  };
  expect(sing()).toBe(0);
  setKey(-3);
  expect(sing()).toBeGreaterThan(0);
});
