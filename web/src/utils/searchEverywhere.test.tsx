import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { useSearchEverywhere } from "./searchEverywhere";

const [hidden, setHidden] = createSignal<string[] | undefined>([]);
vi.mock("../context/ThemeContext", () => ({
  useTheme: () => ({
    locale: () => "en",
    hiddenSearchSources: () => hidden(),
    setHiddenSearchSources: (ids: string[]) => setHidden(ids),
  }),
}));

let search: ReturnType<typeof useSearchEverywhere>;
let dispose: () => void;
let get: ReturnType<typeof vi.spyOn>;
let web: () => Promise<unknown>;
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const asked = () =>
  get.mock.calls
    .map(([path, o]: unknown[]) => {
      const q = (o as { params?: { query: { q: string; source?: string } } })?.params?.query;
      return q && `${q.source ?? path}: ${q.q}`;
    })
    .filter(Boolean);
const video = { url: "https://example.org/a", title: "A", availability: "unchecked" };

beforeEach(async () => {
  setHidden([]);
  web = () => Promise.resolve({ data: { results: [video], indexed: [video] } });
  get = vi.spyOn(client, "GET").mockImplementation(((path: string) => {
    if (path === "/api/v1/search/sources")
      return Promise.resolve({
        data: [
          { id: "karaokeLibrary", available: true },
          { id: "karaokeUsdb", available: false },
          { id: "karaokeYoutube", available: true },
          { id: "fromALaterVersion", available: true },
          { id: "webtv", available: true },
        ],
      });
    if (path === "/api/v1/online/search") return web();
    return Promise.resolve({ data: { results: [{ title: "Song" }] } });
  }) as never);
  dispose = render(() => {
    search = useSearchEverywhere();
    return null;
  }, document.body);
  await flush();
});
afterEach(() => {
  dispose();
  vi.restoreAllMocks();
});

it("asks the open places that are on, once each", async () => {
  expect(search.places()).toEqual(["karaokeLibrary", "karaokeYoutube", "webtv"]);
  search.run("  made   up ");
  expect(search.found().map((f) => f.id)).toEqual(["karaokeLibrary", "karaokeYoutube", "webtv"]);
  expect(search.found()[2].webtv?.videos).toBeUndefined();
  await flush();
  expect(asked()).toEqual([
    "library: made up",
    "youtube: made up",
    "/api/v1/online/search: made up",
  ]);
  expect(search.found()[0].karaoke?.hits).toHaveLength(1);
  expect(search.found()[2].webtv?.videos).toHaveLength(1);
});

it("remembers a place that is turned off, and asks it when it is turned on again", async () => {
  setHidden(["later"]);
  search.toggle("webtv");
  expect(hidden()).toEqual(["later", "webtv"]);
  search.run("abba");
  await flush();
  expect(asked()).not.toContain("/api/v1/online/search: abba");
  search.toggle("webtv");
  await flush();
  expect(hidden()).toEqual(["later"]);
  expect(asked()).toEqual(["library: abba", "youtube: abba", "/api/v1/online/search: abba"]);
  expect(search.found().map((f) => f.id)).toEqual(["karaokeLibrary", "karaokeYoutube", "webtv"]);
});

it("asks nobody before the account's choice is known, or for a single letter", async () => {
  search.run("a");
  setHidden(undefined);
  expect(search.places()).toEqual([]);
  search.run("abba");
  await flush();
  expect(asked()).toEqual([]);
});

it("drops an answer to an older search, and says when WebTV fails", async () => {
  let late = (_: unknown) => {};
  web = () =>
    new Promise((resolve) => {
      late = resolve;
    });
  search.run("old");
  web = () => Promise.resolve({ error: { message: "No engine" } });
  search.run("new");
  await flush();
  late({ data: { results: [video], indexed: [] } });
  await flush();
  expect(search.found()[2].webtv?.videos).toEqual([]);
  expect(search.found()[2].webtv?.warning).toBeTruthy();
});
