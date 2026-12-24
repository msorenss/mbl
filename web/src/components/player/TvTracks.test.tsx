import { expect, it, vi } from "vitest";
import { firstTvRow, tvActionRows, tvActions } from "./TvTracks";

it("lists the player's marked buttons for the remote, without the disabled ones", () => {
  document.body.innerHTML = `
    <button data-tv-action=""> Open karaoke room </button>
    <button>Other</button>
    <button data-tv-action="" disabled>Next singer</button>`;
  const buttons = tvActions(document.body);
  expect(tvActionRows(buttons)).toEqual([
    { kind: "action", index: 0, label: "Open karaoke room", selected: false },
  ]);
  const clicked = vi.fn();
  buttons[0].addEventListener("click", clicked);
  buttons[0].click();
  expect(clicked).toHaveBeenCalled();
});

it("keeps closing the room last, and does not start on it", () => {
  document.body.innerHTML = `
    <button data-tv-action="last">Close room</button>
    <button data-tv-action="">Play next: Song</button>`;
  const buttons = tvActions(document.body);
  expect(buttons.map((b) => b.textContent)).toEqual(["Play next: Song", "Close room"]);
  expect(firstTvRow(buttons, 4)).toBe(0);
  expect(firstTvRow(buttons.slice(1), 4)).toBe(4);
  expect(firstTvRow([], -1)).toBe(0);
});
