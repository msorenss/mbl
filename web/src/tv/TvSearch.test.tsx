import { createStore } from "solid-js/store";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import TvSearch from "./TvSearch";

const mocks = vi.hoisted(() => ({ router: [] as unknown[], playItem: vi.fn(), save: vi.fn() }));
vi.mock("@solidjs/router", () => ({ useSearchParams: () => mocks.router }));
vi.mock("./TvShell", () => ({ useTv: () => ({ screenReady: () => {} }) }));
vi.mock("../context/PlayerContext", () => ({
  usePlayer: () => ({ playItem: mocks.playItem }),
}));
vi.mock("../context/ThemeContext", () => ({
  useTheme: () => ({
    locale: () => "en",
    hiddenSearchSources: () => [],
    setHiddenSearchSources: mocks.save,
  }),
}));
vi.mock("../components/OnlinePlayer", () => ({
  OnlinePlayer: (props: { lyrics?: string; source: { url: string }; onClose: () => void }) => (
    <button
      type="button"
      data-testid="video"
      data-url={props.source.url}
      data-lyrics={props.lyrics}
      onClick={() => props.onClose()}
    />
  ),
}));

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const key = (k: string) => document.querySelector<HTMLElement>(`[data-tv-key="${k}"]`);
const player = () => document.querySelector<HTMLElement>('[data-testid="video"]');
let dispose: () => void;
let places: { id: string; available: boolean }[];

beforeEach(() => {
  const [params, setParams] = createStore<Record<string, string | undefined>>({});
  // The router's own takes options too, which a store would read as a path.
  mocks.router = [params, (next: Record<string, string | undefined>) => setParams(next)];
  places = ["karaokeUsdb", "webtv"].map((id) => ({ id, available: true }));
  vi.spyOn(client, "GET").mockImplementation(((path: string) => {
    const answers: Record<string, unknown> = {
      "/api/v1/search": [],
      "/api/v1/search/sources": places,
      "/api/v1/karaoke/search": {
        results: [{ source: "usdb", title: "Made Up", artist: "Nobody", backing: false }],
      },
      "/api/v1/karaoke/search/videos": [
        { url: "https://www.youtube.com/watch?v=AAAAAAAAAAA", title: "Best", songKey: "x" },
        { url: "https://www.youtube.com/watch?v=BBBBBBBBBBB", title: "Next", songKey: "y" },
      ],
      "/api/v1/online/search": {
        results: [
          { id: "w", url: "https://example.org/w", title: "Web", availability: "unchecked" },
        ],
        indexed: [],
      },
    };
    return Promise.resolve({ data: answers[path] });
  }) as never);
});
afterEach(() => {
  dispose();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

async function searchFor(...letters: string[]) {
  dispose = render(() => <TvSearch />, document.body);
  await tick();
  for (const letter of letters) key(`key-${letter}`)?.click();
  key("key-search")?.click();
  await tick();
}

it("plays what karaoke and WebTV find, and returns to the pressed one", async () => {
  await searchFor("A", "B");
  key("web-w")?.click();
  await tick();
  expect(player()?.dataset).toMatchObject({ url: "https://example.org/w", lyrics: "off" });
  player()?.click();
  await tick();
  expect(player()).toBeNull();
  expect(document.activeElement).toBe(key("web-w"));

  // A song without a video gets the best one, with its lyrics.
  key("usdb-0")?.click();
  await tick();
  expect(player()?.dataset.url).toBe("https://www.youtube.com/watch?v=AAAAAAAAAAA");
  expect(player()?.dataset.lyrics).toBeUndefined();
});

it("has a switch for each place, and none when only the libraries can be searched", async () => {
  await searchFor("A", "B");
  expect(key("place-webtv")?.getAttribute("aria-pressed")).toBe("true");
  key("place-webtv")?.click();
  expect(mocks.save).toHaveBeenCalledWith(["webtv"]);
  dispose();
  document.body.innerHTML = "";
  places = [];
  await searchFor("A", "B");
  expect(key("place-webtv")).toBeNull();
  expect(key("key-search")).toBeNull();
});
