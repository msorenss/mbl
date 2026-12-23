import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import type { components } from "../api/schema";
import Spotify, { countFor, otherAddress } from "./Spotify";

vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));
const params: Record<string, string | undefined> = {};
vi.mock("@solidjs/router", () => ({
  A: (props: { href: string; children: unknown }) => (
    <a href={props.href}>{props.children as string}</a>
  ),
  useSearchParams: () => [params, vi.fn()],
}));

// Made-up songs.
type Song = components["schemas"]["SpotifySong"];
const songs: Song[] = [
  { title: "Blue Door", artists: ["Nobody"], track: { itemId: 1, title: "Blue Door", same: true } },
  { title: "Blue Door", artists: ["Nobody"], track: { itemId: 1, title: "Blue Door", same: true } },
  {
    title: "Red Window",
    artists: ["Nobody", "Guest"],
    track: { itemId: 2, title: "Red Window (Live)", same: false },
    karaoke: { songKey: "youtube:abc", title: "Red Window", notes: true, same: true },
  },
  { title: "Gone", artists: ["Nobody"] },
];

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  for (const key of Object.keys(params)) delete params[key];
  vi.restoreAllMocks();
});
const flush = async () => {
  for (let i = 0; i < 4; i++) await new Promise((resolve) => setTimeout(resolve, 0));
};
const button = (text: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === text) as HTMLButtonElement;

/** Answers GET by path; `status` may override the connection. */
function answer(status: object, rest: Record<string, unknown> = {}) {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => ({
    data:
      path === "/api/v1/users/me/spotify"
        ? {
            available: true,
            connected: false,
            canControl: false,
            browserPlayer: false,
            canPlayHere: false,
            addressOk: true,
            redirectUri: `${window.location.origin}/api/v1/spotify/callback`,
            ...status,
          }
        : rest[path],
  })) as never);
}

it("counts each of MBL's songs once and other versions only when asked", () => {
  expect(countFor(songs, "playlist", false)).toBe(1);
  expect(countFor(songs, "playlist", true)).toBe(2);
  expect(countFor(songs, "karaokeList", false)).toBe(1);
});

it("knows when Spotify would send the browser to another address", () => {
  const back = "https://mbl.example.com/api/v1/spotify/callback";
  expect(otherAddress(back, "https://mbl.example.com")).toBeUndefined();
  expect(otherAddress(back, "http://192.168.1.5:8420")).toBe("https://mbl.example.com");
  expect(otherAddress("nonsense", "https://mbl.example.com")).toBeUndefined();
});

it("explains a refused sign-in and offers to connect only over https", async () => {
  params.problem = "notListed";
  answer({});
  dispose = render(() => <Spotify />, document.body);
  await flush();
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("User Management");
  expect(button("Connect Spotify")).toBeTruthy();
  dispose();
  document.body.innerHTML = "";
  delete params.problem;
  answer({ addressOk: false });
  dispose = render(() => <Spotify />, document.body);
  await flush();
  expect(button("Connect Spotify")).toBeFalsy();
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("https");
});

it("makes a karaoke list of what MBL has", async () => {
  params.list = "party1";
  answer(
    { connected: true, name: "Anna" },
    {
      "/api/v1/users/me/spotify/playlists": [],
      "/api/v1/users/me/spotify/playlists/{id}": {
        id: "party1",
        name: "Party",
        songs,
        total: 4,
        sweeping: false,
      },
    },
  );
  const post = vi.spyOn(client, "POST").mockResolvedValue({
    data: { target: "karaokeList", id: 5, name: "Party", added: 1, leftOut: 3 },
  } as never);
  dispose = render(() => <Spotify />, document.body);
  await flush();
  expect(document.body.textContent).toContain("4 songs: MBL can play 1 and sing 1");
  expect(document.querySelectorAll("tbody tr")).toHaveLength(4);
  button("Make a karaoke list").click();
  await flush();
  expect(post).toHaveBeenCalledWith("/api/v1/users/me/spotify/playlists/{id}/import", {
    params: { path: { id: "party1" } },
    body: { target: "karaokeList", name: "Party", otherVersions: false },
  });
  const status = document.querySelector('[role="status"]');
  expect(status?.textContent).toContain("Made a list with 1 songs; 3 left out.");
  expect(status?.querySelector("a")?.getAttribute("href")).toBe("/karaoke?list=lists");
});
