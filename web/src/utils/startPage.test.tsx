import { createRoot, createSignal } from "solid-js";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useStartPage } from "./startPage";

const mocks = vi.hoisted(() => ({
  user: (() => undefined) as () => { id: number } | undefined,
  page: (() => undefined) as () => string | undefined,
  path: (() => "/") as () => string,
  navigate: vi.fn(),
}));
vi.mock("@solidjs/router", () => ({
  useLocation: () => ({
    get pathname() {
      return mocks.path();
    },
    search: "",
  }),
  useNavigate: () => mocks.navigate,
}));
vi.mock("../context/AuthContext", () => ({ useAuth: () => ({ user: () => mocks.user() }) }));
vi.mock("../context/ThemeContext", () => ({
  useTheme: () => ({ startPage: () => mocks.page() }),
}));

const [user, setUser] = createSignal<{ id: number }>();
const [page, setPage] = createSignal<string>();
const [path, setPath] = createSignal("/");
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
let dispose: () => void;
let ready: () => boolean;
const open = async (home = "/", pathFor = (p: string): string | undefined => p) => {
  dispose = createRoot((end) => {
    ready = useStartPage(home, pathFor);
    return end;
  });
  await tick();
};
beforeEach(() => {
  mocks.user = user;
  mocks.page = page;
  mocks.path = path;
  mocks.navigate.mockImplementation((to: string) => setPath(to));
  setPath("/");
  setUser({ id: 1 });
  setPage(undefined);
});
afterEach(() => {
  dispose();
  sessionStorage.clear();
  mocks.navigate.mockReset();
});

it("holds Home back, opens on the chosen page once, and again for another person", async () => {
  await open();
  // Home is not loaded only to be left again.
  expect(ready()).toBe(false);
  expect(mocks.navigate).not.toHaveBeenCalled();
  setPage("/webtv");
  await tick();
  expect(mocks.navigate).toHaveBeenCalledWith("/webtv", { replace: true });
  expect(ready()).toBe(true);
  // Home from the menu, or a reload there, stays Home.
  setPath("/");
  await tick();
  expect(ready()).toBe(true);
  dispose();
  await open();
  expect(ready()).toBe(true);
  expect(mocks.navigate).toHaveBeenCalledTimes(1);

  setPage(undefined);
  setUser({ id: 2 });
  await tick();
  expect(ready()).toBe(false);
  setPage("/karaoke");
  await tick();
  expect(mocks.navigate).toHaveBeenLastCalledWith("/karaoke", { replace: true });
});

it("leaves links to other pages alone, also when Home is chosen afterwards", async () => {
  setPath("/item/5");
  await open();
  expect(ready()).toBe(true);
  setPage("/webtv");
  await tick();
  setPath("/");
  await tick();
  expect(ready()).toBe(true);
  expect(mocks.navigate).not.toHaveBeenCalled();
});

it.each([["/admin"], ["//example.org"], ["/"]])("shows Home for %s", async (start) => {
  setPage(start);
  await open();
  expect(mocks.navigate).not.toHaveBeenCalled();
  expect(ready()).toBe(true);
});

it("shows the TV's Home for a page TV mode does not have", async () => {
  setPath("/tv/");
  setPage("/livetv");
  await open("/tv", (p) => (p === "/webtv" ? "/tv/webtv" : undefined));
  expect(mocks.navigate).not.toHaveBeenCalled();
  expect(ready()).toBe(true);
});
