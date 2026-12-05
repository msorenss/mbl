import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import DeleteMedia from "./DeleteMedia";

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === text);

const plan = (blocked?: string) => ({
  itemId: 7,
  title: "Season 2",
  kind: "season",
  items: 3,
  files: ["/media/Dark/Season 2/E01.mkv", "/media/Dark/Season 2/E02.mkv"],
  fileCount: 5,
  bytes: 3 * 1024 ** 3,
  folders: ["/media/Dark/Season 2"],
  ...(blocked ? { blocked } : {}),
});

it("shows what goes and deletes only after Delete is pressed", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: plan(),
    response: new Response(),
  } as never);
  const del = vi.spyOn(client, "DELETE").mockResolvedValue({
    data: { items: 5, files: 5, bytes: 3 * 1024 ** 3, unmonitored: false },
    response: new Response(),
  } as never);
  const onDeleted = vi.fn();
  dispose = render(
    () => createComponent(DeleteMedia, { itemId: 7, title: "Season 2", onDeleted }),
    document.body,
  );
  button("Delete…")?.click();
  await tick();
  const text = document.body.textContent ?? "";
  expect(text).toContain("This deletes 5 files (3.0 GB).");
  expect(text).toContain("3 entries are removed from the library.");
  expect(text).toContain("/media/Dark/Season 2/E01.mkv");
  expect(text).toContain("…and 3 more.");
  expect(del).not.toHaveBeenCalled();

  button("Delete")?.click();
  await tick();
  expect(del).toHaveBeenCalledWith("/api/v1/items/{id}", {
    params: { path: { id: 7 }, query: { unmonitor: false } },
  });
  // More entries went than planned: the show and season were left empty.
  expect(onDeleted).toHaveBeenCalledWith(
    { items: 5, files: 5, bytes: 3 * 1024 ** 3, unmonitored: false },
    true,
  );
});

it("explains a refusal and offers no Delete", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: plan("The files are on a storage node; delete them there."),
    response: new Response(),
  } as never);
  const del = vi.spyOn(client, "DELETE");
  dispose = render(
    () => createComponent(DeleteMedia, { itemId: 7, title: "Season 2", onDeleted: vi.fn() }),
    document.body,
  );
  button("Delete…")?.click();
  await tick();
  expect(document.body.textContent).toContain("storage node");
  expect(button("Delete")?.disabled).toBe(true);
  expect(del).not.toHaveBeenCalled();
});

it("offers to stop Sonarr monitoring the season and sends the choice", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { ...plan(), downloadService: { service: "sonarr", title: "Dark", scope: "season" } },
    response: new Response(),
  } as never);
  const del = vi.spyOn(client, "DELETE").mockResolvedValue({
    data: { items: 3, files: 5, bytes: 10, unmonitored: true },
    response: new Response(),
  } as never);
  dispose = render(
    () => createComponent(DeleteMedia, { itemId: 7, title: "Season 2", onDeleted: vi.fn() }),
    document.body,
  );
  button("Delete…")?.click();
  await tick();
  expect(document.body.textContent).toContain("Also stop monitoring this season in Sonarr");
  const box = document.querySelector<HTMLInputElement>('input[type="checkbox"]');
  expect(box?.checked).toBe(true);
  button("Delete")?.click();
  await tick();
  expect(del).toHaveBeenCalledWith("/api/v1/items/{id}", {
    params: { path: { id: 7 }, query: { unmonitor: true } },
  });
});
