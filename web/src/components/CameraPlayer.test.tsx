import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { CameraPlayer, type CameraVideo } from "./CameraPlayer";

type Handler = (event: string, data: Record<string, unknown>) => void;
const hls = vi.hoisted(() => ({
  handlers: {} as Record<string, unknown>,
  sources: [] as string[],
}));
vi.mock("hls.js", () => ({
  default: class {
    static isSupported = () => true;
    static Events = { MANIFEST_PARSED: "parsed", ERROR: "error" };
    static ErrorTypes = { NETWORK_ERROR: "networkError" };
    on(name: string, handler: unknown) {
      hls.handlers[name] = handler;
    }
    loadSource(url: string) {
      hls.sources.push(new URL(url).pathname);
    }
    attachMedia() {}
    destroy() {}
  },
}));

vi.mock("../i18n", () => ({ useI18n: () => ({ t: (s: string) => s }) }));
vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "sv" }) }));

const viewing = (id: string, live = true) => ({
  data: { viewingId: id, streamUrl: `/api/v1/stream/cameras/${id}/index.m3u8`, live },
});
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const press = (key: string) => {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  document.body.dispatchEvent(event);
  return event;
};
const failure = (type: string) => (hls.handlers.error as Handler)("error", { fatal: true, type });
const video = () => document.querySelector("video") as HTMLVideoElement;
const still = () => document.querySelector("img.camera-video");
let dispose: (() => void) | undefined;
let stopped: ReturnType<typeof vi.spyOn>;
let onClose: ReturnType<typeof vi.fn>;

const show = async (more: Partial<CameraVideo>, tv = false) => {
  const host = document.body.appendChild(document.createElement("div"));
  onClose = vi.fn();
  dispose = render(
    () =>
      createComponent(CameraPlayer, {
        tv,
        onClose: onClose as () => void,
        video: { title: "Yard", open: async () => viewing("one"), ...more },
      }),
    host,
  );
  await settle();
};

beforeEach(() => {
  hls.sources.length = 0;
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue(undefined);
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  stopped = vi.spyOn(client, "DELETE").mockResolvedValue({} as never);
});
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

it("lets the camera go when it is closed", async () => {
  await show({ camera: "Yard" });
  expect(hls.sources).toEqual(["/api/v1/stream/cameras/one/index.m3u8"]);
  expect(press("Escape").defaultPrevented).toBe(true);
  expect(onClose).toHaveBeenCalledOnce();
  dispose?.();
  dispose = undefined;
  expect(stopped).toHaveBeenCalledWith("/api/v1/cameras/viewings/{viewing}", {
    params: { path: { viewing: "one" } },
  });
});

it("lets go of a camera that opened after the player was closed", async () => {
  let answer: (value: ReturnType<typeof viewing>) => void = () => {};
  await show({ camera: "Yard", open: () => new Promise((resolve) => (answer = resolve)) });
  dispose?.();
  dispose = undefined;
  answer(viewing("late"));
  await settle();
  expect(stopped).toHaveBeenCalledOnce();
  expect(hls.sources).toEqual([]);
});

it("shows stills when the browser cannot show the format, without asking again", async () => {
  const open = vi.fn(async () => viewing("one"));
  await show({ camera: "Yard", open });
  failure("mediaError");
  expect(open).toHaveBeenCalledOnce();
  expect(still()?.getAttribute("src")).toContain("/api/v1/cameras/Yard/still");
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("still pictures");
});

it("shows stills at once for a camera without a live stream", async () => {
  const open = vi.fn(async () => viewing("one"));
  await show({ camera: "Shed", stills: true, open });
  expect(open).not.toHaveBeenCalled();
  expect(still()).not.toBeNull();
  expect(document.querySelector('[role="alert"]')).toBeNull();
});

it("opens a live picture that was lost once more, then shows stills", async () => {
  const open = vi.fn(async () => viewing(`n${open.mock.calls.length}`));
  await show({ camera: "Yard", open });
  failure("networkError");
  await settle();
  expect(hls.sources).toHaveLength(2);
  expect(still()).toBeNull();
  failure("networkError");
  expect(open).toHaveBeenCalledTimes(2);
  expect(still()).not.toBeNull();
});

it("says why a recording does not play", async () => {
  await show({ open: async () => ({ error: { error: { message: "not found" } } }) });
  expect(document.querySelector('[role="alert"]')?.textContent).toBeTruthy();
  expect(still()).toBeNull();
});

it("is worked with a remote, and nothing under it hears the keys", async () => {
  await show({}, true);
  const below = vi.fn();
  window.addEventListener("keydown", below);
  let paused = false;
  Object.defineProperty(video(), "paused", { get: () => paused });
  video().dispatchEvent(new Event("playing"));
  press("Enter");
  expect(video().pause).toHaveBeenCalled();
  paused = true;
  vi.mocked(video().play).mockClear();
  press("Enter");
  expect(video().play).toHaveBeenCalledOnce();
  video().currentTime = 30;
  press("ArrowLeft");
  expect(video().currentTime).toBe(20);
  press("ArrowRight");
  expect(video().currentTime).toBe(30);
  press("ArrowDown");
  expect(below).not.toHaveBeenCalled();
  press("Backspace");
  expect(onClose).toHaveBeenCalledOnce();
  window.removeEventListener("keydown", below);
});

const start = new Date(2026, 11, 26, 7, 0).getTime();
const parts = [
  { position: 0, start, duration: 60_000 },
  { position: 60_000, start: start + 20 * 60_000, duration: 60_000 },
];
const recording = async () => {
  const { data } = viewing("one", false);
  return { data: { ...data, parts } };
};
const clock = () => document.querySelector(".camera-clock")?.textContent;
const goTo = (seconds: number) => {
  Object.defineProperty(video(), "duration", { configurable: true, value: 120 });
  video().currentTime = seconds;
  video().dispatchEvent(new Event("timeupdate"));
};

it("shows what time it was in a recording, and where the time jumps", async () => {
  await show({ open: recording });
  expect(video().controls).toBe(false);
  goTo(59);
  expect(clock()).toBe("07:00:59");
  expect(document.querySelector(".camera-position")?.textContent).toBe("0:59 / 2:00");
  goTo(60);
  expect(clock()).toBe("07:20:00");
  const gaps = document.querySelectorAll<HTMLElement>(".camera-gap");
  expect([...gaps].map((gap) => gap.style.left)).toEqual(["50%"]);

  const seek = document.querySelector<HTMLInputElement>(".camera-seek input");
  expect(seek?.getAttribute("aria-valuetext")).toBe("07:20:00");
  if (!seek) return;
  seek.value = "90";
  seek.dispatchEvent(new InputEvent("input", { bubbles: true }));
  expect(video().currentTime).toBe(90);
});

it("has a volume of its own, that goes with the sound button", async () => {
  await show({ open: recording });
  const volume = document.querySelector<HTMLInputElement>(".camera-volume");
  const turn = (to: string) => {
    if (volume) volume.value = to;
    volume?.dispatchEvent(new InputEvent("input", { bubbles: true }));
    video().dispatchEvent(new Event("volumechange"));
  };
  const button = (label: string) =>
    document.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
  expect(volume?.getAttribute("aria-label")).toBe("Volume");
  turn("0.4");
  expect([video().volume, video().muted]).toEqual([0.4, false]);
  expect(volume?.getAttribute("aria-valuetext")).toBe("40 %");
  button("Turn the sound off")?.click();
  video().dispatchEvent(new Event("volumechange"));
  expect(volume?.value).toBe("0");
  button("Turn the sound on")?.click();
  video().dispatchEvent(new Event("volumechange"));
  expect(volume?.value).toBe("0.4");
  // Turned all the way down, the button brings the sound back.
  turn("0");
  expect(video().muted).toBe(true);
  button("Turn the sound on")?.click();
  expect([video().volume, video().muted]).toEqual([1, false]);
});

it("shows the clock in TV mode too, where the remote seeks", async () => {
  await show({ open: recording }, true);
  goTo(55);
  video().dispatchEvent(new Event("playing"));
  expect(clock()).toBe("07:00:55");
  press("ArrowRight");
  video().dispatchEvent(new Event("seeking"));
  expect(clock()).toBe("07:20:05");
  expect(document.querySelectorAll(".camera-timeline button, .camera-volume")).toHaveLength(0);
});

it("keeps the browser's own controls when the times are not known", async () => {
  await show({ open: async () => viewing("one", false) });
  expect(video().controls).toBe(true);
  expect(clock()).toBeUndefined();
});
