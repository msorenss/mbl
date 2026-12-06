import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import LinkedContinueWatching from "./LinkedContinueWatching";
import LinkedServerTokens from "./LinkedServerTokens";

vi.mock("@solidjs/router", () => ({ A: (p: { children: unknown }) => p.children }));

let dispose: (() => void) | undefined;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

it("shows what was started on a linked server and links to it there", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: [
      {
        serverId: "s1",
        serverName: "Windows",
        url: "http://pc:8420",
        error: null,
        items: [
          {
            id: 4,
            title: "Pilot",
            kind: "episode",
            idx: 1,
            parentIdx: 2,
            durationMs: 1000,
            viewOffsetMs: 250,
          },
          { id: 5, title: "Heat", kind: "movie", year: 1995, durationMs: null, viewOffsetMs: 10 },
        ],
      },
      { serverId: "s2", serverName: "Empty", url: "http://x", error: "down", items: [] },
    ],
    response: new Response(),
  } as never);
  dispose = render(() => createComponent(LinkedContinueWatching, {}), document.body);
  await tick();
  const text = document.body.textContent ?? "";
  expect(text).toContain("Continue watching on Windows");
  expect(text).not.toContain("Empty");
  const card = document.querySelector<HTMLAnchorElement>('[data-item="4"]');
  expect(card?.getAttribute("href")).toBe("http://pc:8420/item/4");
  expect(card?.textContent).toContain("S2 · E1");
  expect(card?.querySelector('[role="progressbar"]')?.getAttribute("aria-valuenow")).toBe("25");
  expect(document.querySelector('[data-item="5"]')?.textContent).toContain("1995");
});

it("saves an own token on a linked server and makes one for the other way", async () => {
  let connected = false;
  vi.spyOn(client, "GET").mockImplementation((async () => ({
    data: [{ id: "s1", name: "Windows", url: "http://pc:8420", hasOwnToken: connected }],
    response: new Response(),
  })) as never);
  const put = vi.spyOn(client, "PUT").mockImplementation((async () => {
    connected = true;
    return { response: new Response(null, { status: 204 }) };
  }) as never);
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue({ data: { token: "mbl_new" }, response: new Response() } as never);
  dispose = render(() => createComponent(LinkedServerTokens, {}), document.body);
  await tick();
  const input = document.querySelector<HTMLInputElement>('[aria-label="Token on Windows"]');
  if (!input) throw new Error("no input");
  input.value = "mbl_mine";
  input.dispatchEvent(new InputEvent("input", { bubbles: true }));
  [...document.querySelectorAll("button")].find((b) => b.textContent === "Save")?.click();
  await tick();
  await tick();
  expect(put.mock.calls[0][1]).toMatchObject({
    params: { path: { id: "s1" } },
    body: { token: "mbl_mine" },
  });
  expect(document.body.textContent).toContain("Connected");
  [...document.querySelectorAll("button")].find((b) => b.textContent === "Make a token")?.click();
  await tick();
  expect(post.mock.calls[0][1]).toMatchObject({ body: { scopes: ["read", "playback"] } });
  expect(document.querySelector('[data-testid="made-token"]')?.textContent).toBe("mbl_new");
});
