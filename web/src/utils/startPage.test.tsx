import { createRoot, createSignal } from "solid-js";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useStartPage } from "./startPage";

const mocks = vi.hoisted(() => ({
  user: (() => undefined) as () => { id: number } | undefined,
  page: (() => undefined) as () => string | undefined,
  location: { pathname: "/", search: "" },
  navigate: vi.fn(),
}));
vi.mock("@solidjs/router", () => ({
  useLocation: () => mocks.location,
  useNavigate: () => mocks.navigate,
}));
vi.mock("../context/AuthContext", () => ({ useAuth: () => ({ user: () => mocks.user() }) }));
vi.mock("../context/ThemeContext", () => ({
  useTheme: () => ({ startPage: () => mocks.page() }),
}));

const [user, setUser] = createSignal<{ id: number }>();
const [page, setPage] = createSignal<string>();
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
let dispose: () => void;
const open = async (home = "/", pathFor = (p: string): string | undefined => p) => {
  dispose = createRoot((end) => {
    useStartPage(home, pathFor);
    return end;
  });
  await tick();
};
beforeEach(() => {
  mocks.user = user;
  mocks.page = page;
  mocks.location = { pathname: "/", search: "" };
  setUser({ id: 1 });
  setPage(undefined);
});
afterEach(() => {
  dispose();
  sessionStorage.clear();
  mocks.navigate.mockClear();
});

it("opens on the chosen page once, and again for another person", async () => {
  await open();
  expect(mocks.navigate).not.toHaveBeenCalled();
  setPage("/webtv");
  await tick();
  expect(mocks.navigate).toHaveBeenCalledWith("/webtv", { replace: true });
  // Home from the menu, or a reload there, stays Home.
  dispose();
  await open();
  expect(mocks.navigate).toHaveBeenCalledTimes(1);
  setPage(undefined);
  setUser({ id: 2 });
  await tick();
  expect(mocks.navigate).toHaveBeenCalledTimes(1);
  setPage("/karaoke");
  await tick();
  expect(mocks.navigate).toHaveBeenLastCalledWith("/karaoke", { replace: true });
});

it("leaves links to other pages alone, also when Home is chosen afterwards", async () => {
  mocks.location = { pathname: "/item/5", search: "" };
  setPage("/webtv");
  await open();
  dispose();
  mocks.location = { pathname: "/", search: "" };
  await open();
  expect(mocks.navigate).not.toHaveBeenCalled();
});

it.each([["/admin"], ["//example.org"], ["/"]])("stays on Home for %s", async (start) => {
  setPage(start);
  await open();
  expect(mocks.navigate).not.toHaveBeenCalled();
});

it("stays on the TV's Home for a page TV mode does not have", async () => {
  mocks.location = { pathname: "/tv/", search: "" };
  setPage("/livetv");
  await open("/tv", (p) => (p === "/webtv" ? "/tv/webtv" : undefined));
  expect(mocks.navigate).not.toHaveBeenCalled();
});
