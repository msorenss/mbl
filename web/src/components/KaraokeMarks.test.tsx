import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { KaraokeBadges, type SongMarks, useSongMarks, youtubeVideoId } from "./KaraokeMarks";

vi.mock("../context/ThemeContext", () => ({ useTheme: () => ({ locale: () => "en" }) }));

const marks = (over: Partial<SongMarks> = {}): SongMarks => ({
  url: "https://www.youtube.com/watch?v=Sj_9CiNkkn4",
  songKey: "youtube:Sj_9CiNkkn4",
  known: true,
  title: "Waterloo",
  artist: "ABBA",
  karaokeFile: false,
  lyrics: false,
  syncedLyrics: false,
  voiceSeparated: false,
  bestScore: null,
  usdbFile: false,
  ...over,
});
let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

it("reads a YouTube video id from the addresses the server reads", () => {
  expect(youtubeVideoId("https://www.youtube.com/watch?v=Sj_9CiNkkn4&t=5")).toBe("Sj_9CiNkkn4");
  expect(youtubeVideoId("https://youtu.be/Sj_9CiNkkn4?si=x")).toBe("Sj_9CiNkkn4");
  expect(youtubeVideoId("https://m.youtube.com/shorts/Sj_9CiNkkn4")).toBe("Sj_9CiNkkn4");
  expect(youtubeVideoId("https://music.youtube.com/watch?v=Sj_9CiNkkn4")).toBe("Sj_9CiNkkn4");
  expect(youtubeVideoId("https://www.youtube.com/watch?v=short")).toBeUndefined();
  expect(youtubeVideoId("https://example.com/watch?v=Sj_9CiNkkn4")).toBeUndefined();
  expect(youtubeVideoId("not a url")).toBeUndefined();
});

it("shows what a video can do for karaoke", () => {
  dispose = render(
    () => (
      <KaraokeBadges
        marks={marks({ karaokeFile: true, syncedLyrics: true, lyrics: true, bestScore: 8123 })}
      />
    ),
    document.body,
  );
  const items = [...document.querySelectorAll("li")].map((li) => li.textContent);
  expect(items).toEqual(["Karaoke file", "Synced lyrics", "Best score 8123"]);
});

it("says where a karaoke file came from and the edition it names", () => {
  dispose = render(
    () => (
      <KaraokeBadges
        marks={marks({
          karaokeFile: true,
          notes: { source: "usdb", usdbId: 1234, edition: "SingStar 80s" },
        })}
      />
    ),
    document.body,
  );
  const items = [...document.querySelectorAll("li")].map((li) => li.textContent);
  expect(items).toEqual(["USDB", "SingStar 80s"]);
});

it("says USDB has a file only when MBL has none of its own, and nothing without marks", () => {
  dispose = render(
    () => (
      <>
        <KaraokeBadges marks={marks({ usdbFile: true, voiceSeparated: true })} />
        <KaraokeBadges />
      </>
    ),
    document.body,
  );
  const items = [...document.querySelectorAll("li")].map((li) => li.textContent);
  expect(items).toEqual(["USDB has a file", "Backing track"]);
  expect(document.querySelectorAll("ul")).toHaveLength(1);
});

it("looks up only videos it has not asked about, and finds marks by video id", async () => {
  const post = vi.spyOn(client, "POST").mockResolvedValue({
    data: { songs: [marks({ karaokeFile: true })] },
    response: new Response(),
  } as never);
  let api: ReturnType<typeof useSongMarks> | undefined;
  dispose = render(() => {
    api = useSongMarks();
    return null;
  }, document.body);
  if (!api) throw new Error("not mounted");
  await api.lookup([
    "https://www.youtube.com/watch?v=Sj_9CiNkkn4",
    "https://example.org/page",
    "https://www.youtube.com/watch?v=Sj_9CiNkkn4",
  ]);
  expect(post).toHaveBeenCalledTimes(1);
  expect(post).toHaveBeenCalledWith("/api/v1/online/songs/lookup", {
    body: { urls: ["https://www.youtube.com/watch?v=Sj_9CiNkkn4"] },
  });
  expect(api.marksFor("https://youtu.be/Sj_9CiNkkn4")?.karaokeFile).toBe(true);
  expect(api.marksFor("https://www.youtube.com/watch?v=AAAAAAAAAAA")).toBeUndefined();
  await api.lookup(["https://youtu.be/Sj_9CiNkkn4"]);
  expect(post).toHaveBeenCalledTimes(1);
  // A new search forgets the marks.
  api.reset();
  expect(api.marksFor("https://youtu.be/Sj_9CiNkkn4")).toBeUndefined();
  await flush();
});
