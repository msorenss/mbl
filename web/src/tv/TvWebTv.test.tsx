import { createComponent } from "solid-js";
import { createStore } from "solid-js/store";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import type { components } from "../api/schema";
import { playableSources } from "../utils/onlineSources";
import TvWebTv from "./TvWebTv";

type Source = components["schemas"]["OnlineSource"];
type Params = Record<string, string | undefined>;
const mocks = vi.hoisted(() => ({
  router: [] as unknown[],
  screenReady: vi.fn(),
}));
vi.mock("@solidjs/router", () => ({ useSearchParams: () => mocks.router }));
vi.mock("./TvShell", () => ({ useTv: () => ({ screenReady: mocks.screenReady }) }));
vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
vi.mock("../components/OnlinePlayer", () => ({
  OnlinePlayer: (props: {
    tv?: boolean;
    lyrics?: string;
    source: Source;
    onClose: () => void;
    onSaved: () => void;
  }) => (
    <button
      type="button"
      data-testid="video"
      data-url={props.source.url}
      data-lyrics={props.lyrics}
      onClick={() => {
        props.onClose();
        props.onSaved();
      }}
    >
      {props.source.title}
    </button>
  ),
}));

const source = (id: string, more: Partial<Source> = {}): Source => ({
  id,
  url: `https://www.example.org/${id}`,
  title: `Title ${id}`,
  kind: "page",
  availability: "unchecked",
  detail: "",
  episodes: [],
  canPlay: false,
  ...more,
});
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const key = (k: string) => document.querySelector<HTMLElement>(`[data-tv-key="${k}"]`);
const player = () => document.querySelector<HTMLElement>('[data-testid="video"]');
let dispose: (() => void) | undefined;
let history: unknown;
let found: unknown;
let get: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  const [params, setParams] = createStore<Params>({});
  mocks.router = [params, (next: Params) => setParams(next)];
  history = {
    data: [{ source: source("old"), position: 30, duration: 120, updatedAt: 1 }],
  };
  found = {
    data: {
      query: "",
      provider: "",
      results: [
        source("a", {
          canPlay: true,
          channel: "A channel",
          durationMs: 169000,
          thumbnail: "/api/v1/online/thumbnails/a",
        }),
        source("b"),
        source("locked", { availability: "restricted" }),
      ],
      indexed: [],
    },
  };
  get = vi
    .spyOn(client, "GET")
    .mockImplementation((async (path: string) =>
      path === "/api/v1/online/history" ? history : found) as never);
});
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  mocks.screenReady.mockClear();
});
const mount = async () => {
  dispose = render(() => createComponent(TvWebTv, {}), document.body);
  await tick();
};
const searchFor = async (letters: string) => {
  for (const letter of letters) key(`key-${letter}`)?.click();
  key("key-search")?.focus();
  key("key-search")?.click();
  await tick();
};

it("searches with the letters, moves on to the first video and plays it with one press", async () => {
  await mount();
  await searchFor("ABBA");
  expect(get).toHaveBeenCalledWith(
    "/api/v1/online/search",
    expect.objectContaining({ params: { query: { q: "abba" } } }),
  );
  const first = key("hit-a");
  expect(document.activeElement).toBe(first);
  expect(first?.textContent).toContain("2:49");
  expect(first?.textContent).toContain("A channel");
  expect(first?.querySelector("img")?.getAttribute("src")).toBe("/api/v1/online/thumbnails/a");
  // Without a picture the card names the site; what needs a sign-in is not offered.
  expect(key("hit-b")?.textContent).toContain("example.org");
  expect(key("hit-locked")).toBeNull();

  key("hit-b")?.focus();
  key("hit-b")?.click();
  await tick();
  expect(player()?.dataset.url).toBe("https://www.example.org/b");
  expect(player()?.dataset.lyrics).toBe("off");
  expect(document.activeElement).toBe(document.body);
  // Back closes it, and the remote is on the card again.
  player()?.click();
  await tick();
  expect(player()).toBeNull();
  expect(document.activeElement).toBe(key("hit-b"));
});

it("goes on with what was played and shows how far it was watched", async () => {
  await mount();
  const card = key("recent-old");
  expect(card?.querySelector<HTMLElement>(".tv-progress span")?.style.width).toBe("25%");
  card?.focus();
  card?.click();
  await tick();
  expect(player()?.textContent).toBe("Title old");
  // The list is read again afterwards, with new cards.
  player()?.click();
  await tick();
  await tick();
  expect(document.activeElement).toBe(key("recent-old"));
  await searchFor("AB");
  expect(key("recent-old")).toBeNull();
  key("key-clear")?.click();
  expect(key("recent-old")).not.toBeNull();
});

it("leaves the remote where it moved while the search ran", async () => {
  await mount();
  let answer: (value: unknown) => void = () => {};
  found = new Promise((resolve) => {
    answer = resolve;
  });
  await searchFor("AB");
  expect(document.querySelector('[role="status"]')?.textContent).toBe("Searching…");
  key("key-Q")?.focus();
  answer({ data: { results: [source("a")], indexed: [] } });
  await tick();
  expect(key("hit-a")).not.toBeNull();
  expect(document.activeElement).toBe(key("key-Q"));
});

it("says why when WebTV is off, and when nothing was found", async () => {
  history = { error: { error: { message: "WebTV is turned off" } } };
  await mount();
  expect(document.querySelector('[role="alert"]')).not.toBeNull();
  found = { data: { results: [], indexed: [] } };
  await searchFor("AB");
  expect(document.querySelector('[role="alert"]')).toBeNull();
  expect(document.body.textContent).toContain("No results found");
});

it("lists each playable address once, the ones MBL surely can play first", () => {
  const twice = source("a");
  expect(
    playableSources({
      results: [twice, source("x", { url: "file:///etc/passwd" })],
      indexed: [
        twice,
        source("gone", { availability: "unavailable" }),
        source("c", { canPlay: true }),
      ],
    }).map((s) => s.id),
  ).toEqual(["c", "a"]);
});

it("offers saved videos and earlier searches to the remote", async () => {
  const lists: Record<string, unknown> = {
    "/api/v1/online/history": history,
    "/api/v1/online/saved": { data: [{ source: source("kept"), savedAt: 1 }] },
    "/api/v1/online/searches": { data: [{ query: "abba", searchedAt: 1 }] },
  };
  get.mockImplementation((async (path: string) => lists[path] ?? found) as never);
  await mount();
  key("saved-kept")?.focus();
  key("saved-kept")?.click();
  await tick();
  expect(player()?.dataset.url).toBe("https://www.example.org/kept");
  player()?.click();
  await tick();
  expect(document.activeElement).toBe(key("saved-kept"));
  // The pressed button goes away; the remote ends on the first video.
  key("search-abba")?.focus();
  key("search-abba")?.click();
  await tick();
  expect(get).toHaveBeenCalledWith(
    "/api/v1/online/search",
    expect.objectContaining({ params: { query: { q: "abba" } } }),
  );
  expect(document.activeElement).toBe(key("hit-a"));
});
