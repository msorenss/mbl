import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import WebTv from "./WebTv";

const setParams = vi.hoisted(() => vi.fn());
const address = vi.hoisted(() => ({ params: {} as Record<string, string | undefined> }));
vi.mock("@solidjs/router", () => ({
  useSearchParams: () => [address.params, setParams],
  Navigate: (props: { href: string }) => <a href={props.href}>moved</a>,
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

it("sends old karaoke links to the Karaoke page, with their list or video", () => {
  address.params = { tab: "karaoke", list: "lists" };
  dispose = render(() => createComponent(WebTv, {}), document.body);
  expect(document.querySelector("a")?.getAttribute("href")).toBe("/karaoke?list=lists");
  expect(document.querySelector("h1")).toBeNull();
  dispose();
  address.params = { tab: "karaoke", play: "https://example.org/v?a=1", title: "A – B" };
  dispose = render(() => createComponent(WebTv, {}), document.body);
  const url = new URL(
    document.querySelector("a")?.getAttribute("href") ?? "",
    "https://mbl.example",
  );
  expect(url.pathname).toBe("/karaoke");
  expect(Object.fromEntries(url.searchParams)).toEqual({
    play: "https://example.org/v?a=1",
    title: "A – B",
  });
});
