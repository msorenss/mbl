import { createComponent, createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import { ItemDetail } from "./ItemDetail";

const state = vi.hoisted(() => ({
  id: "1",
  revision: (): number => 0,
  play: vi.fn(),
  navigate: vi.fn(),
}));
vi.mock("@solidjs/router", () => ({
  useParams: () => ({
    get id() {
      return state.id;
    },
  }),
  useNavigate: () => state.navigate,
}));
vi.mock("../context/PlayerContext", () => ({
  usePlayer: () => ({ playItem: state.play, playbackRevision: () => state.revision() }),
}));
vi.mock("../context/ToastContext", () => ({ useToast: () => ({ showToast: vi.fn() }) }));
vi.mock("../context/ThemeContext", () => ({
  useTheme: () => ({
    subtitleStyle: () => ({ size: "md", background: "dim", color: "white" }),
    setSubtitleStyle: vi.fn(),
  }),
}));
vi.mock("../context/AuthContext", () => ({
  useAuth: () => ({ user: () => ({ isAdmin: false }) }),
}));
vi.mock("../i18n", () => ({ useI18n: () => ({ t: (s: string) => s }) }));
vi.mock("../api/deviceProfile", () => ({
  getDeviceProfileInput: () => ({
    name: "chrome",
    browserCodecs: { mp4: ["ac3"], webm: [], hls: [] },
  }),
}));
let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  state.play.mockClear();
  state.navigate.mockClear();
  state.revision = () => 0;
});
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
it("opens seasons instead of playing their nonexistent media and reloads watch state after stop", async () => {
  const [revision, setRevision] = createSignal(0);
  state.revision = revision;
  const get = vi.spyOn(client, "GET").mockImplementation(async (path: string) => {
    if (path.endsWith("/children"))
      return {
        data: [{ id: 2, kind: "season", title: "Season 2", idx: 2, viewOffsetMs: 0 }],
        response: new Response(),
      } as never;
    if (path.endsWith("playback-preview")) return { response: new Response() } as never;
    if (path.endsWith("/next-episode"))
      return { response: new Response(null, { status: 204 }) } as never;
    return {
      data: {
        id: 1,
        kind: "show",
        title: "Dark Matter",
        versions: [],
        artwork: [],
        watch: { viewOffsetMs: 0, viewCount: 0 },
        genres: [],
        studios: [],
        people: [],
        tags: [],
        viewOffsetMs: 0,
      },
      response: new Response(),
    } as never;
  });
  dispose = render(() => createComponent(ItemDetail, {}), document.body);
  await tick();
  expect(get).not.toHaveBeenCalledWith("/api/v1/items/{id}/playback-preview", expect.anything());
  expect(document.body.textContent).toContain("seasons");
  expect(document.querySelector('a[href="/item/2"]')).toBeTruthy();
  const season = [...document.querySelectorAll("button")].find(
    (b) => b.textContent?.trim() === "Season 2",
  );
  expect(season).toBeTruthy();
  season?.click();
  expect(state.navigate).toHaveBeenCalledWith("/item/2");
  expect(state.play).not.toHaveBeenCalled();
  const before = get.mock.calls.filter((c) => c[0] === "/api/v1/items/{id}").length;
  setRevision(1);
  await tick();
  expect(get.mock.calls.filter((c) => c[0] === "/api/v1/items/{id}").length).toBe(before + 1);
});

it("plays the next episode straight from the show page", async () => {
  vi.spyOn(client, "GET").mockImplementation(async (path: string) => {
    if (path.endsWith("/children"))
      return {
        data: [{ id: 2, kind: "season", title: "Season 2", idx: 2, viewOffsetMs: 0 }],
        response: new Response(),
      } as never;
    if (path.endsWith("/next-episode"))
      return {
        data: {
          episode: { id: 9, kind: "episode", title: "How to Build the Box", idx: 9, parentIdx: 2 },
          startMs: 342000,
        },
        response: new Response(),
      } as never;
    return {
      data: {
        id: 1,
        kind: "show",
        title: "Dark Matter",
        versions: [],
        artwork: [],
        watch: { viewOffsetMs: 0, viewCount: 0 },
        genres: [],
        studios: [],
        people: [],
        tags: [],
        viewOffsetMs: 0,
      },
      response: new Response(),
    } as never;
  });
  dispose = render(() => createComponent(ItemDetail, {}), document.body);
  await tick();
  await tick();
  const play = [...document.querySelectorAll("button")].find((b) =>
    b.textContent?.includes("S2E9"),
  ) as HTMLButtonElement;
  expect(play).toBeTruthy();
  expect(play.disabled).toBe(false);
  expect(play.textContent).toContain("resume");
  play.click();
  expect(state.play).toHaveBeenCalledWith(
    expect.objectContaining({
      itemId: 9,
      initialStartMs: 342000,
      autoplayNext: true,
      title: "How to Build the Box",
      subtitle: "Dark Matter · S2E9",
    }),
  );
  const cast = [...document.querySelectorAll("button")].find((b) =>
    b.textContent?.includes("Cast to TV"),
  ) as HTMLButtonElement;
  expect(cast.disabled).toBe(false);
});

it("shows the title logo instead of the title text, and the text when it fails", async () => {
  vi.spyOn(client, "GET").mockImplementation(async (path: string) => {
    if (path.endsWith("/children")) return { data: [], response: new Response() } as never;
    if (path.endsWith("/next-episode"))
      return { response: new Response(null, { status: 204 }) } as never;
    return {
      data: {
        id: 1,
        kind: "show",
        title: "Dark Matter",
        versions: [],
        artwork: [{ id: 41, kind: "logo", selected: true, palette: [] }],
        watch: { viewOffsetMs: 0, viewCount: 0 },
        genres: [],
        studios: [],
        people: [],
        tags: [],
        viewOffsetMs: 0,
      },
      response: new Response(),
    } as never;
  });
  dispose = render(() => createComponent(ItemDetail, {}), document.body);
  await tick();
  await tick();
  const heading = document.querySelector("h1") as HTMLHeadingElement;
  const logo = heading.querySelector("img") as HTMLImageElement;
  expect(logo.getAttribute("src")).toBe("/api/v1/images/41?w=640");
  expect(logo.alt).toBe("Dark Matter");
  logo.dispatchEvent(new Event("error"));
  await tick();
  expect(heading.querySelector("img")).toBeNull();
  expect(heading.textContent).toBe("Dark Matter");
});

it("shows the trailer and the title's facts", async () => {
  vi.spyOn(client, "GET").mockImplementation(async (path: string) => {
    if (path.endsWith("/children")) return { data: [], response: new Response() } as never;
    if (path.endsWith("/next-episode"))
      return { response: new Response(null, { status: 204 }) } as never;
    return {
      data: {
        id: 1,
        kind: "movie",
        title: "Heat",
        versions: [],
        artwork: [],
        watch: { viewOffsetMs: 0, viewCount: 0 },
        genres: [],
        studios: ["Warner Bros.", "Regency"],
        countries: ["United States of America"],
        people: [],
        tags: ["heist"],
        keywords: ["los angeles"],
        status: "Released",
        trailerUrl: "https://www.youtube.com/watch?v=0xbBLiYCIo8",
        ratings: [],
        collections: [],
        viewOffsetMs: 0,
      },
      response: new Response(),
    } as never;
  });
  dispose = render(() => createComponent(ItemDetail, {}), document.body);
  await tick();
  await tick();
  const trailer = [...document.querySelectorAll("a")].find((a) =>
    a.textContent?.includes("Trailer"),
  ) as HTMLAnchorElement;
  expect(trailer.href).toBe("https://www.youtube.com/watch?v=0xbBLiYCIo8");
  expect(trailer.rel).toBe("noopener noreferrer");
  const facts = document.querySelector("dl")?.textContent ?? "";
  expect(facts).toContain("Released");
  expect(facts).toContain("Warner Bros., Regency");
  expect(facts).toContain("United States of America");
  const tags = [...document.querySelectorAll('[aria-label="Tags"] li')].map((li) => li.textContent);
  expect(tags).toEqual(["heist", "los angeles"]);
});

it("offers no Cast to TV in the Windows app, which cannot cast", async () => {
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 Edg/131.0 MBLWindows/0.1.0");
  vi.spyOn(client, "GET").mockImplementation(async (path: string) => {
    if (path.endsWith("/children")) return { data: [], response: new Response() } as never;
    if (path.endsWith("/next-episode"))
      return { response: new Response(null, { status: 204 }) } as never;
    return {
      data: {
        id: 1,
        kind: "show",
        title: "Dark Matter",
        versions: [],
        artwork: [],
        watch: { viewOffsetMs: 0, viewCount: 0 },
        genres: [],
        studios: [],
        people: [],
        tags: [],
        viewOffsetMs: 0,
      },
      response: new Response(),
    } as never;
  });
  dispose = render(() => createComponent(ItemDetail, {}), document.body);
  await tick();
  await tick();
  expect(document.body.textContent).toContain("Dark Matter");
  expect(document.body.textContent).not.toContain("Cast to TV");
});

it("says before playback what another computer has or does, and asks for the chosen quality", async () => {
  const film = {
    id: 1,
    kind: "movie",
    title: "Heat",
    versions: [{ id: 3, parts: [{ id: 5, streams: [] }] }],
    artwork: [],
    watch: { viewOffsetMs: 0, viewCount: 0 },
    genres: [],
    studios: [],
    people: [],
    tags: [],
    viewOffsetMs: 0,
  };
  const get = vi.spyOn(client, "GET").mockImplementation(async (path: string, init?: unknown) => {
    const query = (init as { params?: { query?: { max_bitrate?: number } } })?.params?.query;
    const data = path.endsWith("playback-preview")
      ? {
          method: query?.max_bitrate ? "transcode" : "directPlay",
          reasons: [],
          remoteLibrary: true,
          remoteTranscoding: !!query?.max_bitrate,
        }
      : path === "/api/v1/items/{id}"
        ? film
        : undefined;
    return { data, response: new Response() } as never;
  });
  dispose = render(() => createComponent(ItemDetail, {}), document.body);
  await tick();
  await tick();
  expect(document.body.textContent).toContain("Remote library");
  expect(document.body.textContent).not.toContain("Remote transcoding");
  const quality = document.querySelector<HTMLSelectElement>("#quality-select");
  if (!quality) throw new Error("no quality menu");
  quality.value = "4000000";
  quality.dispatchEvent(new Event("change", { bubbles: true }));
  await tick();
  await tick();
  expect(get).toHaveBeenCalledWith("/api/v1/items/{id}/playback-preview", expect.anything());
  expect(document.body.textContent).toContain("Remote transcoding");
});
