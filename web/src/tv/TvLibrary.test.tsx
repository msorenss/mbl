import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { ThemeProvider } from "../context/ThemeContext";
import TvLibrary from "./TvLibrary";

vi.mock("@solidjs/router", () => ({ useParams: () => ({ id: "7" }) }));
vi.mock("../i18n", () => ({ useI18n: () => ({ t: (s: string) => s }) }));
vi.mock("./TvCard", () => ({ TvCard: () => null }));
vi.mock("./TvShell", () => ({
  useTv: () => ({ screenReady: () => {}, libraries: () => [{ id: 7, name: "Films" }] }),
}));

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const key = (k: string) => document.querySelector<HTMLButtonElement>(`[data-tv-key="${k}"]`);
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  localStorage.clear();
  vi.restoreAllMocks();
});

it("sorts a library with the remote and turns the order around on a second press", async () => {
  const get = vi
    .spyOn(client, "GET")
    .mockResolvedValue({ data: { items: [], nextCursor: null } } as never);
  const patch = vi.spyOn(client, "PATCH").mockResolvedValue({ data: {} } as never);
  const last = () =>
    (get.mock.lastCall?.[1] as { params?: { query?: unknown } } | undefined)?.params?.query;
  dispose = render(
    () =>
      createComponent(ThemeProvider, {
        get children() {
          return createComponent(TvLibrary, {});
        },
      }),
    document.body,
  );
  await tick();
  expect(last()).toMatchObject({ sort: "title", order: "asc" });
  key("sort-added")?.click();
  await tick();
  expect(last()).toMatchObject({ sort: "added", order: "desc" });
  expect(key("sort-added")?.getAttribute("aria-pressed")).toBe("true");
  key("sort-added")?.click();
  await tick();
  expect(last()).toMatchObject({ sort: "added", order: "asc" });
  expect(patch).toHaveBeenLastCalledWith("/api/v1/users/me/preferences", {
    body: { librarySort: { 7: { field: "added", order: "asc" } } },
  });
});
