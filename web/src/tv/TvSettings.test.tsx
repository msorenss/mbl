import { createComponent, createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import TvSettings from "./TvSettings";

const mocks = vi.hoisted(() => ({
  switchProfile: vi.fn(),
  refresh: vi.fn(),
  navigate: vi.fn(),
  setSubtitleStyle: vi.fn(),
  setNightMode: vi.fn(),
}));
vi.mock("@solidjs/router", () => ({ useNavigate: () => mocks.navigate }));
vi.mock("./TvShell", () => ({
  useTv: () => ({ screenReady: () => {}, libraries: () => [], refresh: mocks.refresh }),
}));
vi.mock("../context/AuthContext", () => ({
  useAuth: () => ({ user: () => ({ id: 1 }), switchProfile: mocks.switchProfile }),
}));
vi.mock("../context/ThemeContext", () => {
  const [style, setStyle] = createSignal({ size: "md", background: "dim", color: "white" });
  return {
    useTheme: () => ({
      subtitleStyle: style,
      setSubtitleStyle: (s: never) => {
        mocks.setSubtitleStyle(s);
        setStyle(s);
      },
      nightMode: () => false,
      setNightMode: mocks.setNightMode,
    }),
  };
});

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const key = (k: string) => document.querySelector<HTMLButtonElement>(`[data-tv-key="${k}"]`);
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  for (const m of Object.values(mocks)) m.mockReset();
});

it("switches to a profile with a PIN typed on the on-screen digits", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: [
      {
        id: 1,
        username: "marcus",
        displayName: "Marcus",
        isAdmin: true,
        hasPin: false,
        isManaged: false,
      },
      { id: 2, username: "kid", displayName: "Kid", isAdmin: false, hasPin: true, isManaged: true },
    ],
    response: new Response(),
  } as never);
  mocks.switchProfile.mockResolvedValueOnce("Wrong PIN").mockResolvedValueOnce(null);
  dispose = render(() => createComponent(TvSettings, {}), document.body);
  await tick();
  expect(key("profile-1")?.getAttribute("aria-pressed")).toBe("true");
  key("profile-2")?.click();
  await tick();
  for (const d of ["1", "2", "3", "4"]) key(`digit-${d}`)?.click();
  expect(document.querySelector(".tv-pin-dots")?.textContent).toBe("••••");
  key("digit-ok")?.click();
  await tick();
  expect(mocks.switchProfile).toHaveBeenLastCalledWith(2, "1234");
  expect(document.body.textContent).toContain("Wrong PIN");
  key("digit-9")?.click();
  key("digit-ok")?.click();
  await tick();
  await tick();
  expect(mocks.switchProfile).toHaveBeenLastCalledWith(2, "9");
  expect(mocks.refresh).toHaveBeenCalled();
  expect(mocks.navigate).toHaveBeenCalledWith("/tv", { replace: true });
});

it("changes subtitle size and night mode", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({ data: [], response: new Response() } as never);
  dispose = render(() => createComponent(TvSettings, {}), document.body);
  await tick();
  key("size-xl")?.click();
  expect(mocks.setSubtitleStyle).toHaveBeenCalledWith(expect.objectContaining({ size: "xl" }));
  expect(key("size-xl")?.getAttribute("aria-pressed")).toBe("true");
  key("night")?.click();
  expect(mocks.setNightMode).toHaveBeenCalledWith(true);
});
