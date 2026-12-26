import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import client from "../api/client";
import type { components } from "../api/schema";
import { OnlineSearch } from "./OnlineSearch";

vi.mock("./OnlineHistory", () => ({ OnlineHistory: () => <p>History</p> }));
vi.mock("./OnlinePlayer", () => ({
  OnlinePlayer: (props: { source: { url: string }; save: { saved: boolean; toggle(): void } }) => (
    <button type="button" data-player={props.source.url} onClick={() => props.save.toggle()}>
      {props.save.saved ? "Player: saved" : "Player: not saved"}
    </button>
  ),
}));
vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));

type Source = components["schemas"]["OnlineSource"];
const source = (id: string): Source => ({
  id,
  url: `https://example.org/${id}`,
  title: `${id} title`,
  kind: "video",
  episodes: [],
  availability: "unchecked",
  detail: "",
  canPlay: true,
});
let saved: { source: Source; savedAt: number }[];
let searches: { query: string; searchedAt: number }[];
let refuse: boolean;
let dispose: () => void;
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === text);
const ok = (data?: unknown) => ({ data, response: new Response() }) as never;

beforeEach(async () => {
  saved = [{ source: source("old"), savedAt: 1 }];
  searches = [{ query: "Big Buck Bunny", searchedAt: 1 }];
  refuse = false;
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    if (path === "/api/v1/online/saved") return ok([...saved]);
    if (path === "/api/v1/online/searches") return ok([...searches]);
    if (path === "/api/v1/online/search")
      return ok({ query: "q", provider: "Test", results: [source("new")], indexed: [] });
    return ok([]);
  }) as never);
  vi.spyOn(client, "POST").mockImplementation((async (path: string, options: never) => {
    if (path !== "/api/v1/online/saved") return ok([]);
    if (refuse)
      return { error: { error: { message: "Your list is full." } }, response: new Response() };
    const { url } = (options as { body: { url: string } }).body;
    return ok({ source: { ...source("new"), url }, savedAt: 2 });
  }) as never);
  vi.spyOn(client, "DELETE").mockImplementation((async () => ok()) as never);
  dispose = render(() => createComponent(OnlineSearch, {}), document.body);
  await tick();
});
afterEach(() => {
  dispose();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

it("searches again with one press, and comes back to the lists when the field is emptied", async () => {
  expect(document.body.textContent).toContain("History");
  button("Big Buck Bunny")?.click();
  await tick();
  expect(client.GET).toHaveBeenCalledWith(
    "/api/v1/online/search",
    expect.objectContaining({ params: { query: { q: "Big Buck Bunny" } } }),
  );
  expect(document.body.textContent).toContain("new title");
  expect(document.body.textContent).not.toContain("History");
  const field = document.getElementById("online-query") as HTMLInputElement;
  expect(field.value).toBe("Big Buck Bunny");
  field.value = "";
  field.dispatchEvent(new Event("input", { bubbles: true }));
  await tick();
  expect(document.body.textContent).not.toContain("new title");
  expect(document.body.textContent).toContain("History");

  button("Clear searches")?.click();
  await tick();
  expect(client.DELETE).toHaveBeenCalledWith("/api/v1/online/searches");
  expect(button("Big Buck Bunny")).toBeUndefined();
});

it("saves a result, shows it in the player and removes it again", async () => {
  button("Big Buck Bunny")?.click();
  await tick();
  button("Save video")?.click();
  await tick();
  expect(client.POST).toHaveBeenCalledWith("/api/v1/online/saved", {
    body: { url: "https://example.org/new", title: "new title" },
  });
  expect(button("Remove from saved")).toBeDefined();
  document.querySelector<HTMLButtonElement>("article button")?.click();
  await tick();
  expect(button("Player: saved")).toBeDefined();
  button("Player: saved")?.click();
  await tick();
  expect(client.DELETE).toHaveBeenCalledWith("/api/v1/online/saved/{id}", {
    params: { path: { id: "new" } },
  });
  expect(button("Player: not saved")).toBeDefined();
  expect(button("Save video")).toBeDefined();
});

it("plays and removes a saved video, and says why one could not be saved", async () => {
  button("old title")?.click();
  await tick();
  expect(document.querySelector("[data-player='https://example.org/old']")).not.toBeNull();
  document.querySelector<HTMLButtonElement>("[aria-label='Remove from saved: old title']")?.click();
  await tick();
  expect(button("old title")).toBeUndefined();
  refuse = true;
  button("Player: not saved")?.click();
  await tick();
  expect(document.querySelector("[role=alert]")?.textContent).toBe("Your list is full.");
});
