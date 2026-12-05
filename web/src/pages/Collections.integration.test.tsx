import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import Collections from "./Collections";

vi.mock("@solidjs/router", () => ({
  A: (props: { href: string; children: string }) => <a href={props.href}>{props.children}</a>,
  useSearchParams: () => [{}],
}));
const player = vi.hoisted(() => ({ playQueue: vi.fn(), addToQueue: vi.fn() }));
vi.mock("../context/PlayerContext", () => ({ usePlayer: () => player }));
vi.mock("../context/AuthContext", () => ({
  useAuth: () => ({ user: () => ({ id: 1, isAdmin: true }) }),
}));
let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  player.playQueue.mockReset();
  player.addToQueue.mockReset();
});
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
it("shows failed collection mutations instead of claiming they succeeded", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({ data: [], response: new Response() } as never);
  vi.spyOn(client, "POST").mockResolvedValue({
    error: { error: { message: "Forbidden" } },
    response: new Response(null, { status: 403 }),
  } as never);
  dispose = render(() => createComponent(Collections, {}), document.body);
  await tick();
  const input = document.querySelector("input") as HTMLInputElement;
  input.value = "My collection";
  input.dispatchEvent(new Event("input", { bubbles: true }));
  document
    .querySelector("form")
    ?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  await tick();
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("failed");
  expect(input.value).toBe("My collection");
});

it("moves items, sends the whole order and plays the list as a queue", async () => {
  const film = (id: number, title: string, kind = "movie") => ({ id, title, kind });
  const details: Record<number, unknown> = {
    1: film(1, "Alpha"),
    2: film(2, "Beta"),
    3: film(3, "Some Show", "show"),
  };
  vi.spyOn(client, "GET").mockImplementation(async (path: string, options?: unknown) => {
    const id = (options as { params?: { path?: { id?: number } } })?.params?.path?.id;
    const data =
      path === "/api/v1/collections"
        ? [{ id: 9, name: "Picks", itemCount: 3 }]
        : path === "/api/v1/collections/{id}/items"
          ? [1, 2, 3]
          : path === "/api/v1/items/{id}"
            ? details[id ?? 0]
            : [];
    return { data, response: new Response() } as never;
  });
  const put = vi
    .spyOn(client, "PUT")
    .mockResolvedValue({ response: new Response(null, { status: 204 }) } as never);
  dispose = render(() => createComponent(Collections, {}), document.body);
  await tick();
  [...document.querySelectorAll("button")].find((b) => b.textContent?.includes("Picks"))?.click();
  await vi.waitFor(() => expect(document.body.textContent).toContain("Some Show"));

  document.querySelector<HTMLButtonElement>('[aria-label="Move Alpha down"]')?.click();
  await tick();
  expect(put).toHaveBeenCalledWith("/api/v1/collections/{id}/order", {
    params: { path: { id: 9 } },
    body: { itemIds: [2, 1, 3] },
  });
  const links = [...document.querySelectorAll("a")].map((a) => a.textContent);
  expect(links).toEqual(["Beta", "Alpha", "Some Show"]);
  expect(document.querySelector<HTMLButtonElement>('[aria-label="Move Beta up"]')?.disabled).toBe(
    true,
  );

  [...document.querySelectorAll("button")]
    .find((b) => b.textContent?.includes("Play all"))
    ?.click();
  // The show is not something to play, so the queue holds the two films in the new order.
  expect(player.playQueue).toHaveBeenCalledWith([
    { itemId: 2, initialStartMs: 0, title: "Beta" },
    { itemId: 1, initialStartMs: 0, title: "Alpha" },
  ]);
  expect(document.querySelector('[aria-label="Add Some Show to the queue"]')).toBeNull();
  document.querySelector<HTMLButtonElement>('[aria-label="Add Alpha to the queue"]')?.click();
  expect(player.addToQueue).toHaveBeenCalledWith({ itemId: 1, initialStartMs: 0, title: "Alpha" });
});
