import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import WebTv from "./WebTv";

const setParams = vi.hoisted(() => vi.fn());
vi.mock("@solidjs/router", () => ({ useSearchParams: () => [{}, setParams] }));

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
  KaraokeBook: () => <div data-testid="karaoke-book">KaraokeBook embedded</div>,
}));

vi.mock("../components/OnlineSeries", () => ({
  OnlineSeries: () => <div data-testid="online-series">OnlineSeries embedded</div>,
}));

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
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
