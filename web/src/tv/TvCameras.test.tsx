import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import type { CameraVideo } from "../components/CameraPlayer";
import { hourOf } from "../utils/cameras";
import TvCameras from "./TvCameras";

const mocks = vi.hoisted(() => ({
  played: undefined as CameraVideo | undefined,
  close: undefined as (() => void) | undefined,
}));
vi.mock("../i18n", () => ({ useI18n: () => ({ t: (s: string) => s }) }));
vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
vi.mock("./TvShell", () => ({ useTv: () => ({ screenReady: () => {} }) }));
vi.mock("../components/CameraPlayer", () => ({
  CameraPlayer: (props: { video: CameraVideo; onClose: () => void }) => {
    mocks.played = props.video;
    mocks.close = props.onClose;
    return null;
  },
}));

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const key = (k: string) => document.querySelector<HTMLButtonElement>(`[data-tv-key="${k}"]`);
const recorded: Record<string, unknown> = {
  Yard: {
    data: [
      { day: "2026-12-26", hours: [{ hour: 7, events: 3 }] },
      { day: "2026-12-25", hours: [{ hour: 22, events: 0 }] },
    ],
  },
  Door: { data: [{ day: "2026-12-25", hours: [{ hour: 5, events: 0 }] }] },
  Shed: { data: [] },
};
let get: ReturnType<typeof vi.spyOn>;
let post: ReturnType<typeof vi.spyOn>;
let dispose: (() => void) | undefined;

beforeEach(async () => {
  mocks.played = undefined;
  const camera = { width: 640, height: 360, live: true, smallLive: true };
  const cameras = ["Yard", "Door", "Shed", "Gate"].map((id) => ({ ...camera, id, name: id }));
  const event = { camera: "Yard", label: "person", subLabel: null, end: null, score: 0.9 };
  get = vi.spyOn(client, "GET").mockImplementation((async (
    path: string,
    options?: { params: { path: { id: string } } },
  ) => {
    if (path === "/api/v1/cameras") return { data: { available: true, problem: null, cameras } };
    if (path === "/api/v1/cameras/events")
      return {
        data: [
          { ...event, id: "e1", start: 2, hasClip: true },
          { ...event, id: "e2", start: 1, hasClip: false },
        ],
      };
    return recorded[options?.params.path.id ?? ""];
  }) as never);
  post = vi.spyOn(client, "POST").mockResolvedValue({ data: {} } as never);
  dispose = render(() => createComponent(TvCameras, {}), document.body);
  await settle();
});
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const asked = () =>
  get.mock.calls.filter(([path]: unknown[]) => path === "/api/v1/cameras/{id}/recordings").length;

it("shows what was seen first, and asks for recordings only when they are chosen", async () => {
  expect(key("event-e1")).not.toBeNull();
  expect(key("event-e2")).toBeNull();
  expect(asked()).toBe(0);
  key("view-recordings")?.click();
  await settle();
  expect(asked()).toBe(1);
  expect(key("event-e1")).toBeNull();
  expect(key("view-recordings")?.getAttribute("aria-pressed")).toBe("true");
});

it("plays a recorded hour and goes back to it", async () => {
  key("view-recordings")?.click();
  await settle();
  const hour = key("hour-7");
  expect(hour?.querySelector("small")?.textContent).toBe("3");
  hour?.focus();
  hour?.click();
  expect(document.activeElement).not.toBe(hour);
  await mocks.played?.open();
  expect(post).toHaveBeenCalledWith("/api/v1/cameras/{id}/recordings/play", {
    params: { path: { id: "Yard" } },
    body: hourOf("2026-12-26", 7),
  });
  mocks.close?.();
  expect(document.activeElement).toBe(hour);
});

it("keeps the day for the next camera when that one has it", async () => {
  key("view-recordings")?.click();
  await settle();
  key("day-2026-12-25")?.click();
  expect(key("hour-22")).not.toBeNull();
  key("recorded-Door")?.click();
  await settle();
  expect(key("day-2026-12-25")?.getAttribute("aria-pressed")).toBe("true");
  expect(key("hour-5")).not.toBeNull();
});

it("says when a camera recorded nothing, or does not answer", async () => {
  key("view-recordings")?.click();
  await settle();
  key("recorded-Shed")?.click();
  await settle();
  expect(document.body.textContent).toContain("Nothing recorded");
  key("recorded-Gate")?.click();
  await settle();
  expect(document.querySelector('[role="alert"]')?.textContent).toBe("The camera does not answer.");
});
