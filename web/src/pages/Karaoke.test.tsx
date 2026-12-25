import { createComponent, createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import { forgetRoomWish, takeRoomWish } from "../utils/karaokeRoom";
import Karaoke from "./Karaoke";

type Params = Record<string, string | undefined>;
const setParams = vi.hoisted(() => vi.fn());
const navigate = vi.hoisted(() => vi.fn());
const address = vi.hoisted(() => ({ params: {} as Record<string, string | undefined> }));
vi.mock("@solidjs/router", () => ({
  useSearchParams: () => [address.params, setParams],
  useNavigate: () => navigate,
}));

vi.mock("../components/OnlinePlayer", () => ({
  OnlinePlayer: (props: { source: { title: string }; onClose: () => void }) => (
    <button type="button" data-testid="player" onClick={() => props.onClose()}>
      {props.source.title}
    </button>
  ),
}));

vi.mock("../context/AuthContext", () => ({
  useAuth: () => ({ user: () => ({ isAdmin: false }) }),
}));

vi.mock("../context/ThemeContext", () => ({
  useTheme: () => ({ locale: () => "en" }),
}));

vi.mock("../context/PlayerContext", () => ({ usePlayer: () => ({ playItem: vi.fn() }) }));

vi.mock("../components/KaraokeBook", () => ({
  KaraokeBook: (props: {
    onSing: () => void;
    onSingVideo: (url: string, title: string) => void;
  }) => (
    <div data-testid="karaoke-book">
      <input data-testid="filter" />
      <button
        type="button"
        onClick={() => {
          props.onSing();
          props.onSingVideo("https://example.org/v", "A – B");
        }}
      >
        Play video
      </button>
    </div>
  ),
}));

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.resetAllMocks();
  address.params = {};
  forgetRoomWish();
});

/** The page with an address bar that `setParams` changes. */
function open(start: Params = {}) {
  const [params, change] = createSignal<Params>(start);
  address.params = new Proxy({}, { get: (_, key) => params()[String(key)] });
  setParams.mockImplementation((next: Params) => change({ ...params(), ...next }));
  dispose = render(() => createComponent(Karaoke, {}), document.body);
}

const button = (name: string) =>
  [...document.querySelectorAll("button")].find((b) => b.textContent === name);

it("opens on the song book and keeps USDB's lists for administrators", () => {
  open();
  expect(document.querySelector("h1")?.textContent).toBe("Karaoke");
  expect(document.querySelector('[data-testid="karaoke-book"]')).not.toBeNull();
  expect(button("Rooms")).toBeDefined();
  expect(button("USDB lists")).toBeUndefined();
});

it("joins a room by its code", () => {
  open({ list: "rooms" });
  const input = document.querySelector('input[aria-label="Room code"]') as HTMLInputElement;
  expect(button("Join")?.disabled).toBe(true);
  input.value = "abcde";
  input.dispatchEvent(new InputEvent("input", { bubbles: true }));
  button("Join")?.click();
  expect(navigate).toHaveBeenCalledWith(expect.stringMatching(/^\/karaoke\/abcde$/i));
});

it("opens a room with the next song chosen, unless that is cancelled", () => {
  open({ list: "rooms" });
  button("Choose a song")?.click();
  expect(document.querySelector('[role="status"]')?.textContent).toContain("Choose the first song");
  button("Cancel")?.click();
  expect(document.querySelector('[role="status"]')).toBeNull();
  button("Play video")?.click();
  expect(takeRoomWish()).toBe(false);

  document.querySelector<HTMLButtonElement>('[data-testid="player"]')?.click();
  button("Rooms")?.click();
  button("Choose a song")?.click();
  button("Play video")?.click();
  expect(takeRoomWish()).toBe(true);
  expect(takeRoomWish(), "only the next player").toBe(false);
});

it("plays a video and returns to the same list when it closes", () => {
  open();
  const book = document.querySelector('[data-testid="karaoke-book"]') as HTMLElement;
  const filter = document.querySelector('[data-testid="filter"]') as HTMLInputElement;
  filter.value = "abba";
  const play = book.querySelector("button") as HTMLButtonElement;
  play.focus();
  play.click();

  const player = document.querySelector('[data-testid="player"]') as HTMLButtonElement;
  expect(player.textContent).toBe("A – B");
  expect(book.closest<HTMLElement>('[style*="display: none"]')).not.toBeNull();

  player.click();
  expect(document.querySelector('[data-testid="player"]')).toBeNull();
  expect(document.querySelector('[data-testid="filter"]')).toBe(filter);
  expect(filter.value).toBe("abba");
  expect(book.closest('[style*="display: none"]')).toBeNull();
  expect(document.activeElement).toBe(play);
});
