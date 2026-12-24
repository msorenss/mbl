import { createSignal } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import type { KaraokeMember, KaraokeResult, KaraokeRoom } from "../../utils/karaokeRoom";
import { TeamBoard, TeamPicker, TeamSetup } from "./KaraokeTeams";
import KaraokeWinner from "./KaraokeWinner";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
});
const show = (ui: () => unknown) => {
  const host = document.body.appendChild(document.createElement("div"));
  dispose = render(ui as never, host);
  return host;
};

const member = (id: string, team?: number, isHost = false) =>
  ({ id, name: id, team, isHost, score: 0, colour: 0 }) as KaraokeMember;
const room = (extra: Partial<KaraokeRoom> = {}) =>
  ({
    maxTeams: 4,
    members: [member("TV", undefined, true), member("Anna", 1), member("Bo")],
    teams: [
      { id: 0, score: 3000, singers: 1 },
      { id: 1, score: 5000, singers: 1 },
    ],
    ...extra,
  }) as KaraokeRoom;
const button = (host: Element, text: string) =>
  [...host.querySelectorAll("button")].find((b) => b.textContent?.includes(text));

it("lets the host set the number of teams and move singers", () => {
  const onCount = vi.fn();
  const onMove = vi.fn();
  const [r, setRoom] = createSignal(room());
  const host = show(() => <TeamSetup room={r()} onCount={onCount} onMove={onMove} />);
  expect(button(host, "2")?.getAttribute("aria-pressed")).toBe("true");
  button(host, "4")?.click();
  button(host, "No teams")?.click();
  expect(onCount.mock.calls).toEqual([[4], [0]]);

  // Anna is in the last of two teams and goes to the first; Bo has none yet.
  const anna = button(host, "Anna");
  anna?.click();
  button(host, "Bo")?.click();
  expect(onMove.mock.calls).toEqual([
    ["Anna", 0],
    ["Bo", 0],
  ]);
  expect(button(host, "TV")).toBeUndefined();
  // A score brings a new room; a remote's focus stays on the same button.
  setRoom(room({ members: [member("TV", undefined, true), member("Anna", 0), member("Bo")] }));
  expect(button(host, "Anna")).toBe(anna);
  expect(anna?.textContent).toContain("Red team");
});

it("shows nothing about teams on a server without them, or before they are on", () => {
  const old = room({ maxTeams: undefined, teams: undefined });
  const host = show(() => (
    <>
      <TeamSetup room={old} onCount={() => {}} onMove={() => {}} />
      <TeamPicker room={old} me="Anna" onTeam={() => {}} />
      <TeamBoard room={old} me="Anna" />
    </>
  ));
  expect(host.textContent).toBe("");
});

it("lets a singer choose a team, and ranks the teams", () => {
  const onTeam = vi.fn();
  const host = show(() => (
    <>
      <TeamPicker room={room()} me="Anna" onTeam={onTeam} />
      <TeamBoard room={room()} me="Anna" />
    </>
  ));
  const [red, blue] = host.querySelectorAll("input");
  expect(blue.checked).toBe(true);
  red.click();
  expect(onTeam).toHaveBeenCalledWith(0);
  const rows = [...host.querySelectorAll("li")];
  expect(rows.map((li) => li.querySelector("span")?.textContent)).toEqual([
    "Blue team",
    "Red team",
  ]);
  expect(rows[0].getAttribute("data-me")).toBe("true");
});

it("calls out the winning team, a draw, or the singer when only one team sang", () => {
  const result = (scores: number[]) =>
    ({
      id: 1,
      title: "Song",
      newRecord: false,
      ranking: [{ memberId: "a", name: "Anna", colour: 0, score: 9000 }],
      teams: scores.map((score, id) => ({ id, score, singers: 1 })),
    }) as unknown as KaraokeResult;
  const [current, setCurrent] = createSignal(result([6000, 5000]));
  const host = show(() => <KaraokeWinner result={current()} onClose={() => {}} />);
  const headline = () => host.querySelector("h2")?.textContent;
  expect(headline()).toContain("Red team wins!");
  setCurrent(result([5000, 5000]));
  expect(headline()).toContain("It's a draw!");
  setCurrent(result([5000]));
  expect(headline()).toContain("Anna wins!");
});
