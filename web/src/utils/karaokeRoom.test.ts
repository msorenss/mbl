import { describe, expect, it } from "vitest";
import {
  cleanCode,
  joinLink,
  type KaraokeMember,
  leaderboard,
  roomPositionMs,
} from "./karaokeRoom";

const member = (name: string, score: number, singing = false): KaraokeMember => ({
  id: name,
  name,
  score,
  singing,
  isHost: false,
  connected: true,
  voice: 0,
});

describe("karaoke rooms", () => {
  it("moves the song on from the host's report while it plays", () => {
    const clock = { itemId: 1, positionMs: 10_000, playing: true, atMs: 1_000 };
    expect(roomPositionMs(clock, 3_500)).toBe(12_500);
    expect(roomPositionMs({ ...clock, playing: false }, 3_500)).toBe(10_000);
    // A clock that is a little behind never moves the song backwards.
    expect(roomPositionMs(clock, 900)).toBe(10_000);
  });

  it("puts singers first, highest score first", () => {
    const order = leaderboard([
      member("Bo", 0),
      member("Ann", 3_000, true),
      member("Cy", 7_500),
      member("Dee", 0, true),
    ]).map((m) => m.name);
    expect(order).toEqual(["Cy", "Ann", "Dee", "Bo"]);
  });

  it("cleans typed codes and makes the join link", () => {
    expect(cleanCode(" ab-c2 d ")).toBe("ABC2D");
    expect(joinLink("AB C", "https://mbl.local")).toBe("https://mbl.local/karaoke/AB%20C");
  });
});
