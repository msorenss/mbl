import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../../api/client";
import type { KaraokeMember, KaraokeRoom } from "../../utils/karaokeRoom";
import KaraokeHost, { VoiceLevels } from "./KaraokeHost";

type Handlers = { onRoom: (room: KaraokeRoom) => void };
const link = vi.hoisted(() => ({ send: vi.fn(), handlers: undefined as unknown }));
vi.mock("../../utils/karaokeRoom", async (original) => ({
  ...(await original<typeof import("../../utils/karaokeRoom")>()),
  KaraokeRoomClient: class {
    constructor(_ref: unknown, handlers: unknown) {
      link.handlers = handlers;
    }
    send = link.send;
    close() {}
    async leave() {}
  },
}));

afterEach(() => {
  document.body.innerHTML = "";
});

const member = (id: string, name: string, score = 0) =>
  ({ id, name, score, colour: 0, singing: true, isHost: false }) as KaraokeMember;

it("has a volume per singer on the TV, and keeps the slider when scores arrive", () => {
  const [members, setMembers] = createSignal([member("a", "Ann"), member("b", "Bo")]);
  const [levels, setLevels] = createSignal<Record<string, number>>({});
  const onLevel = vi.fn((id: string, level: number) =>
    setLevels((all) => ({ ...all, [id]: level })),
  );
  const host = document.body.appendChild(document.createElement("div"));
  const dispose = render(
    () => <VoiceLevels members={members()} voices={["b"]} levels={levels()} onLevel={onLevel} />,
    host,
  );
  const sliders = () => [...host.querySelectorAll("input")];
  expect(sliders()).toHaveLength(1);
  const slider = sliders()[0];
  expect(slider.getAttribute("aria-label")).toBe("Volume for Bo");
  expect(slider.value).toBe("1");
  slider.value = "0.5";
  slider.dispatchEvent(new InputEvent("input", { bubbles: true }));
  expect(onLevel).toHaveBeenCalledWith("b", 0.5);

  // Every score brings new member objects; the slider in the hand is the same element.
  setMembers([member("a", "Ann", 10), member("b", "Bo", 500)]);
  expect(sliders()[0]).toBe(slider);
  expect(slider.value).toBe("0.5");
  dispose();
});

it("tells the room the key of the song it is on, and names who cannot follow it", async () => {
  const room = (itemId: number, key?: number, members: KaraokeMember[] = []) =>
    ({
      code: "ABCDE",
      title: "Song",
      clock: { itemId, positionMs: 0, playing: true, atMs: 0 },
      members: [{ ...member("tv", "TV"), isHost: true, singing: false }, ...members],
      queue: [],
      songs: [],
      guests: false,
      result: null,
      maxTeams: 4,
      hasLevels: true,
      maxKey: 6,
      key,
    }) as unknown as KaraokeRoom;
  vi.spyOn(client, "GET").mockResolvedValue({ data: [] } as never);
  vi.spyOn(client, "POST").mockImplementation((async (path: string) =>
    path === "/api/v1/karaoke/rooms" ? { data: { room: room(5), memberId: "tv" } } : {}) as never);
  const [key, setKey] = createSignal(0);
  const host = document.body.appendChild(document.createElement("div"));
  const dispose = render(
    () => <KaraokeHost itemId={5} clock={() => 0} playing keyShift={key()} onClose={() => {}} />,
    host,
  );
  await vi.waitFor(() => expect(link.handlers).toBeDefined());
  const answer = (next: KaraokeRoom) => (link.handlers as Handlers).onRoom(next);
  const keys = () =>
    link.send.mock.calls.map(([m]) => m).filter((m: { type: string }) => m.type === "key");

  answer(room(5));
  expect(keys()).toEqual([]);
  setKey(-3);
  expect(keys()).toEqual([{ type: "key", semitones: -3 }]);
  // Said again while the room has another, and no more once it is right.
  answer(room(5));
  answer(room(5, -3));
  expect(keys()).toHaveLength(2);
  // The room is still on the song before this one.
  answer(room(4));
  expect(keys()).toHaveLength(2);

  const warning = () => host.textContent?.includes("cannot follow a changed key");
  const quiet = { ...member("b", "Bo"), singing: false };
  answer(room(5, -3, [{ ...member("a", "Ann"), followsKey: true }, quiet]));
  expect(warning()).toBe(false);
  // Named before the key is changed too.
  setKey(0);
  answer(room(5, 0, [{ ...quiet, score: 100 }]));
  expect(host.textContent).toContain("Bo's app cannot follow a changed key");
  dispose();
  vi.restoreAllMocks();
});
