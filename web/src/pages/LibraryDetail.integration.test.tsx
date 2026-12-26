import { createComponent, createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { ThemeProvider } from "../context/ThemeContext";
import { LibraryDetail } from "./LibraryDetail";

const route = vi.hoisted(() => ({ id: (): string => "1" }));
vi.mock("@solidjs/router", () => ({
  useNavigate: () => vi.fn(),
  useParams: () => ({
    get id() {
      return route.id();
    },
  }),
}));
vi.mock("../context/AuthContext", () => ({
  useAuth: () => ({ user: () => ({ isAdmin: false }) }),
}));
vi.mock("../context/ToastContext", () => ({ useToast: () => ({ showToast: vi.fn() }) }));
vi.mock("../context/PlayerContext", () => ({ usePlayer: () => ({ playQueue: vi.fn() }) }));
vi.mock("../i18n", () => ({ useI18n: () => ({ t: (s: string) => s }) }));
vi.mock("@tanstack/solid-virtual", () => ({
  createVirtualizer: () => ({ getVirtualItems: () => [], getTotalSize: () => 0 }),
}));
let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  localStorage.clear();
});
const page = () =>
  createComponent(ThemeProvider, {
    get children() {
      return createComponent(LibraryDetail, {});
    },
  });
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
it("loads the next page and reloads library metadata after route changes", async () => {
  const [id, setId] = createSignal("1");
  route.id = id;
  const get = vi.spyOn(client, "GET").mockImplementation(async (path, options) => {
    if (path === "/api/v1/libraries/{id}")
      return {
        data: { id: Number(id()), name: `Library ${id()}`, kind: "movie" },
        response: new Response(),
      } as never;
    const cursor = (options as { params?: { query?: { cursor?: string } } })?.params?.query?.cursor;
    return {
      data: { items: [], nextCursor: cursor ? null : "page-two" },
      response: new Response(),
    } as never;
  });
  dispose = render(page, document.body);
  await tick();
  const more = [...document.querySelectorAll("button")].find((b) =>
    b.textContent?.includes("Load more"),
  );
  expect(more).toBeTruthy();
  more?.click();
  await tick();
  expect(get).toHaveBeenCalledWith(
    "/api/v1/libraries/{id}/items",
    expect.objectContaining({
      params: expect.objectContaining({ query: expect.objectContaining({ cursor: "page-two" }) }),
    }),
  );
  setId("2");
  await tick();
  expect(document.body.textContent).toContain("Library 2");
  expect(get).toHaveBeenCalledWith(
    "/api/v1/libraries/{id}/items",
    expect.objectContaining({
      params: expect.objectContaining({
        path: { id: 2 },
        query: expect.objectContaining({ cursor: undefined }),
      }),
    }),
  );
});

it("sorts by the names the server knows and saves the choice for this library", async () => {
  route.id = () => "1";
  const get = vi.spyOn(client, "GET").mockImplementation((async (path: string) => ({
    data:
      path === "/api/v1/libraries/{id}"
        ? { id: 1, name: "Films", kind: "movie" }
        : { items: [], nextCursor: null },
    response: new Response(),
  })) as never);
  const patch = vi
    .spyOn(client, "PATCH")
    .mockResolvedValue({ data: {}, response: new Response() } as never);
  dispose = render(page, document.body);
  await tick();
  const select = [...document.querySelectorAll("select")].find((s) =>
    s.textContent?.includes("Date added"),
  ) as HTMLSelectElement;
  // The words of the API's SortField.
  expect([...select.options].map((o) => o.value)).toEqual([
    "title",
    "added",
    "year",
    "rating",
    "myrating",
  ]);
  select.value = "added";
  select.dispatchEvent(new Event("change", { bubbles: true }));
  await tick();
  expect(get).toHaveBeenLastCalledWith(
    "/api/v1/libraries/{id}/items",
    expect.objectContaining({
      params: expect.objectContaining({
        query: expect.objectContaining({ sort: "added", order: "desc" }),
      }),
    }),
  );
  expect(patch).toHaveBeenCalledWith("/api/v1/users/me/preferences", {
    body: { librarySort: { 1: { field: "added", order: "desc" } } },
  });

  // Another library keeps its own order; coming back finds this one's.
  dispose();
  route.id = () => "2";
  dispose = render(page, document.body);
  await tick();
  expect(document.querySelector("select")?.value).toBe("title");
  dispose();
  route.id = () => "1";
  dispose = render(page, document.body);
  await tick();
  expect(document.querySelector("select")?.value).toBe("added");
});

it("keeps the list while more is fetched, with the button after it", async () => {
  route.id = () => "1";
  let next: (value: unknown) => void = () => {};
  vi.spyOn(client, "GET").mockImplementation((async (path: string, options: unknown) => {
    if (path === "/api/v1/libraries/{id}")
      return { data: { id: 1, name: "Films", kind: "movie" }, response: new Response() };
    const cursor = (options as { params?: { query?: { cursor?: string } } })?.params?.query?.cursor;
    if (cursor) return new Promise((resolve) => (next = resolve));
    return {
      data: { items: [{ id: 1, kind: "movie", title: "One" }], nextCursor: "page-two" },
      response: new Response(),
    };
  }) as never);
  dispose = render(page, document.body);
  await tick();
  const button = () =>
    [...document.querySelectorAll("button")].find((b) => /Load more|Loading/.test(b.textContent!));
  const heading = document.querySelector("h1")!;
  expect(heading.compareDocumentPosition(button()!)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  expect(document.body.textContent).toContain("1+ item in library");
  button()?.click();
  await tick();
  expect(button()?.disabled).toBe(true);
  expect(document.body.textContent).not.toContain("Loading items...");
  next({
    data: { items: [{ id: 2, kind: "movie", title: "Two" }], nextCursor: null },
    response: new Response(),
  });
  await tick();
  expect(document.body.textContent).toContain("2 items in library");
  expect(button()).toBeUndefined();
});
