import { createComponent, createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import WebTv from "./WebTv";

type Params = Record<string, string | undefined>;
const setParams = vi.hoisted(() => vi.fn());
const address = vi.hoisted(() => ({ params: {} as Record<string, string | undefined> }));
vi.mock("@solidjs/router", () => ({ useSearchParams: () => [address.params, setParams] }));

vi.mock("../components/OnlinePlayer", () => ({
  OnlinePlayer: (props: { source: { title: string }; onClose: () => void }) => (
    <button type="button" data-testid="player" onClick={() => props.onClose()}>
      {props.source.title}
    </button>
  ),
}));

vi.mock("../context/AuthContext", () => ({
  useAuth: () => ({ user: () => ({ isAdmin: true }) }),
}));

vi.mock("../context/ThemeContext", () => ({
  useTheme: () => ({ locale: () => "en" }),
}));

vi.mock("../components/OnlineSearch", () => ({
  OnlineSearch: (props: { admin?: boolean }) => (
    <div data-testid="online-search">OnlineSearch embedded admin={String(props.admin)}</div>
  ),
}));

vi.mock("../components/KaraokeBook", () => ({
  KaraokeBook: (props: { onSingVideo: (url: string, title: string) => void }) => (
    <div data-testid="karaoke-book">
      <input data-testid="filter" />
      <button type="button" onClick={() => props.onSingVideo("https://example.org/v", "A – B")}>
        Play video
      </button>
    </div>
  ),
}));

vi.mock("../components/OnlineSeries", () => ({
  OnlineSeries: () => <div data-testid="online-series">OnlineSeries embedded</div>,
}));

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  address.params = {};
});

it("opens on series search and switches to the web search", () => {
  dispose = render(() => createComponent(WebTv, {}), document.body);

  expect(document.querySelector("h1")?.textContent).toBe("WebTV");
  expect(document.querySelector('[data-testid="online-series"]')).not.toBeNull();
  const web = [...document.querySelectorAll("button")].find((b) => b.textContent === "Web search");
  web?.click();
  expect(document.querySelector('[data-testid="online-series"]')).toBeNull();
  expect(document.querySelector('[data-testid="online-search"]')?.textContent).toContain(
    "admin=true",
  );
});

it("has a tab of its own for karaoke, kept in the address", () => {
  dispose = render(() => createComponent(WebTv, {}), document.body);
  const tab = [...document.querySelectorAll("button")].find((b) => b.textContent === "Karaoke");
  tab?.click();
  expect(document.querySelector('[data-testid="karaoke-book"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="online-series"]')).toBeNull();
  expect(setParams).toHaveBeenLastCalledWith({
    tab: "karaoke",
    play: undefined,
    title: undefined,
  });
});

it("plays a karaoke video in its tab and returns to the same list when it closes", () => {
  const [params, change] = createSignal<Params>({ tab: "karaoke" });
  address.params = new Proxy({}, { get: (_, key) => params()[String(key)] });
  setParams.mockImplementation((next: Params) => change({ ...params(), ...next }));
  dispose = render(() => createComponent(WebTv, {}), document.body);
  const book = document.querySelector('[data-testid="karaoke-book"]') as HTMLElement;
  const filter = document.querySelector('[data-testid="filter"]') as HTMLInputElement;
  filter.value = "abba";
  const button = book.querySelector("button") as HTMLButtonElement;
  button.focus();
  button.click();

  const player = document.querySelector('[data-testid="player"]') as HTMLButtonElement;
  expect(player.textContent).toBe("A – B");
  expect(document.querySelector('[data-testid="online-search"]')).toBeNull();
  expect(book.closest<HTMLElement>('[style*="display: none"]')).not.toBeNull();

  player.click();
  expect(document.querySelector('[data-testid="player"]')).toBeNull();
  expect(document.querySelector('[data-testid="filter"]')).toBe(filter);
  expect(filter.value).toBe("abba");
  expect(book.closest('[style*="display: none"]')).toBeNull();
  expect(document.activeElement).toBe(button);
});
