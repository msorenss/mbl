import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../../api/client";
import type { MicChoice } from "../../utils/microphones";
import type { KaraokeSong } from "./KaraokeNotes";
import LocalSingers, { type CarriedSinger } from "./LocalSingers";

/** What each pretend microphone hears (MIDI), and the ones that are open. */
const heard: Record<string, number | null> = {};
const open = new Map<string, { onEnded: () => void }>();
let refuse: string | null = null;

vi.mock("../../utils/singerMic", () => ({
  SingerMic: class {
    latencyMs = 0;
    opened: unknown = null;
    onEnded = () => {};
    key = "";
    async start(choice: MicChoice) {
      this.stop();
      if (refuse) throw new DOMException("no", refuse);
      // The default is the first device, as in a browser.
      const id = choice.deviceId || "a";
      const track = { label: `Mic ${id.toUpperCase()}`, getSettings: () => ({ deviceId: id }) };
      this.opened = {
        stream: { getAudioTracks: () => [track], getTracks: () => [track] },
        fellBack: false,
        used: choice,
      };
      this.key = `${id}|${choice.side}`;
      open.set(this.key, this);
      return true;
    }
    read() {
      return { midi: open.get(this.key) === (this as unknown) ? (heard[this.key] ?? null) : null };
    }
    stop() {
      if (open.get(this.key) === (this as unknown)) open.delete(this.key);
      this.opened = null;
    }
  },
}));

type Link = {
  ref: { memberId: string };
  sent: Record<string, unknown>[];
  left: boolean;
  closed: boolean;
};
const links = vi.hoisted(() => [] as unknown[]) as Link[];
vi.mock("../../utils/karaokeRoom", async (original) => ({
  ...(await original<typeof import("../../utils/karaokeRoom")>()),
  KaraokeRoomClient: class {
    sent: unknown[] = [];
    left = false;
    closed = false;
    ref: unknown;
    constructor(ref: unknown) {
      this.ref = ref;
      links.push(this as never);
    }
    send(message: unknown) {
      this.sent.push(message);
    }
    async leave() {
      this.left = true;
    }
    close() {
      this.closed = true;
    }
  },
}));

const song = (): KaraokeSong =>
  ({
    minPitch: 0,
    maxPitch: 0,
    voices: ["Ann", "Bo"].map((name) => ({
      name,
      lines: [
        {
          startMs: 0,
          endMs: 10_000,
          notes: [{ startMs: 0, durationMs: 10_000, pitch: 0, kind: "normal", text: "la" }],
        },
      ],
    })),
  }) as unknown as KaraokeSong;

let frame: (() => void) | undefined;
let dispose: (() => void) | undefined;
let clock = 0;
let now = 0;
let devices: unknown[] = [];
let joined = 0;

beforeEach(() => {
  localStorage.clear();
  for (const key of Object.keys(heard)) delete heard[key];
  open.clear();
  links.length = 0;
  refuse = null;
  clock = 1000;
  now = 10_000;
  joined = 0;
  devices = ["a", "b"].map((id) => ({
    kind: "audioinput",
    deviceId: id,
    label: `Mic ${id.toUpperCase()}`,
  }));
  vi.stubGlobal("isSecureContext", true);
  vi.stubGlobal("requestAnimationFrame", (next: () => void) => {
    frame = next;
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", () => {
    frame = undefined;
  });
  vi.spyOn(performance, "now").mockImplementation(() => now);
  Object.defineProperty(navigator, "mediaDevices", {
    configurable: true,
    value: { enumerateDevices: async () => devices, getUserMedia: async () => ({}) },
  });
  vi.spyOn(client, "POST").mockImplementation((async () => {
    joined += 1;
    return { data: { memberId: `m${joined}`, room: {} } };
  }) as never);
});
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const button = (text: string) =>
  [...document.querySelectorAll("button")].filter((b) => b.textContent?.includes(text));
const add = async () => {
  button("Add a singer")[0]?.click();
  await flush();
  await flush();
};
const sing = (frames: number) => {
  for (let n = 0; n < frames; n++) {
    clock += 50;
    now += 50;
    frame?.();
  }
};
const points = (link: Link) =>
  link.sent.filter((m) => m.type === "score").reduce((_, m) => Number(m.score), 0);
const field = <T extends HTMLElement>(name: string, index: number) =>
  document.querySelectorAll<T>(`[name="${name}"]`)[index];
const choose = (name: string, index: number, value: string) => {
  const el = field<HTMLSelectElement>(name, index);
  el.value = value;
  el.dispatchEvent(new Event("change", { bubbles: true }));
};
const show = (props: Partial<Parameters<typeof LocalSingers>[0]> = {}) => {
  dispose = render(
    () => <LocalSingers code="ABCDE" song={song()} clock={() => clock} playing {...props} />,
    document.body.appendChild(document.createElement("div")),
  );
};

it("gives each singer their own name and the points of their own microphone", async () => {
  show();
  await flush();
  await add();
  await add();
  expect(links.map((l) => l.ref.memberId)).toEqual(["m1", "m2"]);
  const name = field<HTMLInputElement>("singer", 1);
  name.value = "Bo";
  name.dispatchEvent(new Event("change", { bubbles: true }));
  expect(links[0].sent[0]).toMatchObject({ type: "singer", singing: true, voice: 0 });
  expect(links[1].sent.at(-1)).toMatchObject({ type: "singer", name: "Bo", singing: true });
  expect(links[0].sent[0].name).not.toBe(links[1].sent[0].name);

  heard["a|both"] = 60;
  heard["b|both"] = 66;
  sing(60);
  expect(points(links[0])).toBeGreaterThan(1000);
  expect(points(links[1])).toBe(0);
});

it("does not offer a microphone that is in use, but the other side of a pair", async () => {
  devices = [
    {
      kind: "audioinput",
      deviceId: "a",
      label: "Mic A",
      getCapabilities: () => ({ channelCount: { max: 2 } }),
    },
  ];
  show();
  await flush();
  await add();
  // One singer has the whole pair: nobody else can have a side of it.
  expect(button("Add a singer")).toHaveLength(0);
  const options = (i: number) =>
    [...field<HTMLSelectElement>("microphone", i).options].map((o) => o.textContent);
  expect(options(0)).toEqual(["Mic A", "Mic A (left side)", "Mic A (right side)"]);
  choose("microphone", 0, "1");
  await flush();
  await add();
  expect(options(1)).toEqual(["Mic A (right side)"]);
  expect(options(0)).toEqual(["Mic A (left side)"]);
  expect([...open.keys()]).toEqual(["a|left", "a|right"]);
});

it("tells the room when a microphone is pulled out, and the others go on", async () => {
  show();
  await flush();
  await add();
  await add();
  heard["a|both"] = 60;
  heard["b|both"] = 60;
  sing(20);
  open.get("a|both")?.onEnded();
  expect(links[0].sent.at(-1)).toMatchObject({ type: "singer", singing: false });
  expect(document.body.textContent).toContain("Mic A was disconnected.");
  const before = [points(links[0]), points(links[1])];
  sing(60);
  expect(points(links[0])).toBe(before[0]);
  expect(points(links[1])).toBeGreaterThan(before[1]);
});

it("leaves the room for a singer who is removed, and for all when the room closes", async () => {
  show();
  await flush();
  await add();
  await add();
  button("Remove")[0].click();
  expect(links[0].left).toBe(true);
  expect(links[1].left).toBe(false);
  expect([...open.keys()]).toEqual(["b|both"]);
  dispose?.();
  dispose = undefined;
  expect(links[1].left).toBe(true);
  expect(open.size).toBe(0);
});

it("takes four singers", async () => {
  devices = ["a", "b", "c", "d", "e"].map((id) => ({
    kind: "audioinput",
    deviceId: id,
    label: `Mic ${id.toUpperCase()}`,
  }));
  show();
  await flush();
  for (let n = 0; n < 6; n++) await add();
  expect(links).toHaveLength(4);
  expect(button("Add a singer")).toHaveLength(0);
});

it("adds nobody when the microphone is refused, and says why", async () => {
  refuse = "NotAllowedError";
  show();
  await flush();
  await add();
  expect(joined).toBe(0);
  expect(document.body.textContent).toContain("not allowed");
  expect(button("Add a singer")).toHaveLength(1);
});

it("starts the points over at another level or part, for that singer only", async () => {
  show();
  await flush();
  await add();
  await add();
  heard["a|both"] = 60;
  heard["b|both"] = 60;
  sing(60);
  const other = points(links[1]);
  choose("level", 0, "easy");
  expect(links[0].sent.at(-2)).toMatchObject({ type: "singer", level: "easy", singing: true });
  expect(links[0].sent.at(-1)).toEqual({ type: "score", score: 0 });
  choose("part", 0, "1");
  expect(links[0].sent.at(-2)).toMatchObject({ type: "singer", voice: 1, level: "easy" });
  expect(points(links[1])).toBe(other);
});

it("goes on to the next song with the same members", async () => {
  let singers: CarriedSinger[] = [];
  const [carrying, setCarrying] = createSignal(false);
  show({ onSingers: (list) => (singers = list), carrying });
  await flush();
  await add();
  await add();
  choose("level", 1, "hard");
  const name = field<HTMLInputElement>("singer", 0);
  name.value = "Ann";
  name.dispatchEvent(new Event("change", { bubbles: true }));
  setCarrying(true);
  dispose?.();
  expect(links.map((l) => [l.left, l.closed])).toEqual([
    [false, true],
    [false, true],
  ]);
  expect(singers.map((s) => [s.memberId, s.name, s.level, s.mic.deviceId])).toEqual([
    ["m1", "Ann", "normal", "a"],
    ["m2", expect.any(String), "hard", "b"],
  ]);

  show({ carried: singers });
  await flush();
  await flush();
  expect(joined).toBe(2);
  expect(links.slice(2).map((l) => l.ref.memberId)).toEqual(["m1", "m2"]);
  expect(links[2].sent[0]).toMatchObject({ type: "singer", name: "Ann", singing: true });
  expect(links[3].sent[0]).toMatchObject({ type: "singer", level: "hard", singing: true });
  heard["b|both"] = 60;
  sing(30);
  expect(points(links[3])).toBeGreaterThan(0);
});

it("starts the points over with the next song's notes in the same player", async () => {
  const [notes, setNotes] = createSignal<KaraokeSong | null>(song());
  const [subject, setSubject] = createSignal("1");
  dispose = render(
    () => (
      <LocalSingers code="ABCDE" song={notes()} subject={subject()} clock={() => clock} playing />
    ),
    document.body.appendChild(document.createElement("div")),
  );
  await flush();
  await add();
  heard["a|both"] = 60;
  sing(60);
  const before = points(links[0]);
  expect(before).toBeGreaterThan(1000);
  // The same song with its timing changed keeps them.
  setNotes(song());
  sing(20);
  expect(points(links[0])).toBeGreaterThanOrEqual(before);
  setSubject("2");
  setNotes(null);
  sing(20);
  expect(document.body.textContent).toContain("no notes");
  clock = 0;
  setNotes(song());
  sing(20);
  expect(points(links[0])).toBeLessThan(before);
  expect(points(links[0])).toBeGreaterThan(0);
});
