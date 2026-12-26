import { createComponent } from "solid-js";
import { createStore } from "solid-js/store";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import type { CameraVideo } from "../components/CameraPlayer";
import { hourOf } from "../utils/cameras";
import Cameras from "./Cameras";

const mocks = vi.hoisted(() => ({
  router: [] as unknown[],
  admin: false,
  navigate: vi.fn(),
  played: undefined as CameraVideo | undefined,
}));
vi.mock("@solidjs/router", () => ({
  useNavigate: () => mocks.navigate,
  useSearchParams: () => mocks.router,
}));
vi.mock("../context/AuthContext", () => ({
  useAuth: () => ({ user: () => ({ id: 1, isAdmin: mocks.admin }) }),
}));
vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
vi.mock("../components/CameraPlayer", () => ({
  CameraPlayer: (props: { video: CameraVideo }) => {
    mocks.played = props.video;
    return <div data-testid="player">{props.video.title}</div>;
  },
}));

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const event = (n: number, more = {}) => ({
  id: `e${n}`,
  camera: "Yard",
  label: "person",
  subLabel: null,
  start: 1_766_700_000_000 - n,
  end: null,
  score: 0.9,
  hasClip: true,
  ...more,
});
let answers: Record<string, unknown>;
let get: ReturnType<typeof vi.spyOn>;
let post: ReturnType<typeof vi.spyOn>;
let dispose: (() => void) | undefined;
const buttons = () => [...document.querySelectorAll<HTMLButtonElement>("button")];
const button = (text: string) => buttons().find((b) => b.textContent?.includes(text));
const show = async (tab?: string) => {
  const [params, setParams] = createStore<Record<string, string | undefined>>({ tab });
  mocks.router = [params, setParams];
  const host = document.body.appendChild(document.createElement("div"));
  dispose = render(() => createComponent(Cameras, {}), host);
  await settle();
};

beforeEach(() => {
  mocks.played = undefined;
  mocks.admin = false;
  const camera = { width: 640, height: 360, live: true, smallLive: true };
  answers = {
    "/api/v1/cameras": {
      data: {
        available: true,
        problem: null,
        cameras: [
          { ...camera, id: "Yard", name: "The yard" },
          { ...camera, id: "Door", name: "Door" },
        ],
      },
    },
    "/api/v1/cameras/events": { data: [event(0), event(1, { hasClip: false, label: "red_fox" })] },
    "/api/v1/cameras/{id}/recordings": {
      data: [
        { day: "2026-12-26", hours: [{ hour: 7, events: 3 }] },
        { day: "2026-12-25", hours: [] },
      ],
    },
  };
  get = vi
    .spyOn(client, "GET")
    .mockImplementation((async (path: string) => answers[path]) as never);
  post = vi.spyOn(client, "POST").mockResolvedValue({ data: {} } as never);
});
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

it("shows every camera and opens one live", async () => {
  await show();
  expect(document.querySelectorAll(".camera-card img")).toHaveLength(2);
  button("The yard")?.click();
  expect(mocks.played?.camera).toBe("Yard");
  await mocks.played?.open();
  expect(post).toHaveBeenCalledWith("/api/v1/cameras/{id}/live", {
    params: { path: { id: "Yard" }, query: {} },
  });
});

it("says so when the cameras are not for this account, or Frigate is away", async () => {
  answers["/api/v1/cameras"] = { data: { available: false, cameras: [], problem: null } };
  await show();
  expect(document.body.textContent).toContain("No cameras for this account");
  dispose?.();
  document.body.innerHTML = "";
  answers["/api/v1/cameras"] = {
    data: { available: true, cameras: [], problem: "Frigate does not answer" },
  };
  await show();
  expect(document.querySelector('[role="alert"]')?.textContent).toBe("Frigate does not answer");
});

it("lists what was seen, a page at a time, and plays what has a recording", async () => {
  answers["/api/v1/cameras/events"] = { data: Array.from({ length: 30 }, (_, n) => event(n)) };
  await show("events");
  expect(document.querySelectorAll(".camera-card")).toHaveLength(30);
  answers["/api/v1/cameras/events"] = { data: [event(30, { hasClip: false, label: "red_fox" })] };
  button("Show more")?.click();
  await settle();
  expect(get).toHaveBeenLastCalledWith("/api/v1/cameras/events", {
    params: {
      query: { camera: undefined, label: undefined, before: event(29).start, limit: 30 },
    },
  });
  expect(document.querySelectorAll(".camera-card")).toHaveLength(31);
  expect(button("Show more")).toBeUndefined();
  expect(button("Red fox")?.disabled).toBe(true);
  button("Person")?.click();
  expect(mocks.played?.title).toBe("Person · The yard");
});

it("plays an hour of what was recorded", async () => {
  await show("recordings");
  const hour = document.querySelector<HTMLButtonElement>(".camera-hours button");
  expect(hour?.querySelector("small")?.textContent).toBe("3");
  hour?.click();
  await mocks.played?.open();
  const { start, end } = hourOf("2026-12-26", 7);
  expect(new Date(start).getHours()).toBe(7);
  expect(end - start).toBe(3_600_000);
  expect(post).toHaveBeenCalledWith("/api/v1/cameras/{id}/recordings/play", {
    params: { path: { id: "Yard" } },
    body: { start, end },
  });
});

it("takes an administrator to the settings when Frigate is not connected", async () => {
  answers["/api/v1/cameras"] = { data: { available: false, problem: null, cameras: [] } };
  await show();
  expect(button("Connect Frigate")).toBeUndefined();
  expect(document.body.textContent).toContain("No cameras for this account");
  dispose?.();
  mocks.admin = true;
  await show();
  button("Connect Frigate")?.click();
  expect(mocks.navigate).toHaveBeenCalledWith("/admin/settings?section=integrations");
});
