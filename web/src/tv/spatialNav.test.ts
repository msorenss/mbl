import { describe, expect, it } from "vitest";
import { directionFor, isBack, nearest } from "./spatialNav";

const box = (left: number, top: number, w = 100, h = 150) => ({
  left,
  top,
  right: left + w,
  bottom: top + h,
});

describe("spatial navigation", () => {
  // Two rows of three cards, 120 px apart sideways and 200 px apart vertically.
  const grid = [box(0, 0), box(120, 0), box(240, 0), box(0, 200), box(120, 200), box(240, 200)];

  it("moves to the neighbour in the direction pressed", () => {
    const from = grid[1];
    const others = grid.filter((b) => b !== from);
    const pick = (dir: "up" | "down" | "left" | "right") => {
      const i = nearest(from, others, dir);
      return i === null ? null : others[i];
    };
    expect(pick("right")).toBe(grid[2]);
    expect(pick("left")).toBe(grid[0]);
    expect(pick("down")).toBe(grid[4]);
    expect(pick("up")).toBeNull();
  });

  it("prefers staying in the row over a closer card diagonally", () => {
    const from = box(0, 0);
    const sameRowFar = box(400, 0);
    const diagonalNear = box(120, 160);
    expect(nearest(from, [diagonalNear, sameRowFar], "right")).toBe(1);
  });

  it("goes from a wide top bar down to the card under it", () => {
    const tab = box(300, 0, 80, 30);
    const cards = [box(0, 100), box(280, 100), box(560, 100)];
    expect(nearest(tab, cards, "down")).toBe(1);
  });

  it("reads remote keys", () => {
    expect(directionFor({ key: "ArrowDown", keyCode: 40 })).toBe("down");
    expect(directionFor({ key: "Left", keyCode: 37 })).toBe("left");
    expect(directionFor({ key: "Enter", keyCode: 13 })).toBeNull();
    expect(isBack({ key: "Escape", keyCode: 27 })).toBe(true);
    expect(isBack({ key: "Unidentified", keyCode: 10009 })).toBe(true); // Samsung
    expect(isBack({ key: "Unidentified", keyCode: 461 })).toBe(true); // LG
    expect(isBack({ key: "Enter", keyCode: 13 })).toBe(false);
  });
});
