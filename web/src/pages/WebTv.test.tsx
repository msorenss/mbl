import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import WebTv from "./WebTv";

vi.mock("@solidjs/router", () => ({ useSearchParams: () => [{}] }));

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
