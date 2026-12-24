import { describe, expect, it } from "vitest";
import {
  androidAppLink,
  cleanCode,
  joinLink,
  type KaraokeMember,
  type KaraokeRoom,
  leaderboard,
  memberColour,
  onAndroid,
  queuedMembers,
  queuePlace,
  roomPositionMs,
  SINGER_COLOURS,
  singerColour,
} from "./karaokeRoom";

const member = (name: string, score: number, singing = false): KaraokeMember => ({
  id: name,
  name,
  score,
  singing,
  isHost: false,
  connected: true,
  voice: 0,
  colour: 0,
  guest: false,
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
    expect(joinLink("AB C", "https://mbl.local")).toBe("https://mbl.local/sing/AB%20C");
  });

  it("gives each colour number one of eight distinct colours", () => {
    expect(new Set(SINGER_COLOURS).size).toBe(8);
    expect(singerColour(0)).toBe(SINGER_COLOURS[0]);
    expect(singerColour(9)).toBe(SINGER_COLOURS[1]);
  });

  it("lists the queue in order and finds a member's place", () => {
    const room = {
      queue: ["Bo", "Ann", "gone"],
      members: [member("Ann", 0), member("Bo", 0), member("Cy", 0)],
    } as unknown as KaraokeRoom;
    expect(queuedMembers(room).map((m) => m.name)).toEqual(["Bo", "Ann"]);
    expect(queuePlace(room, "Ann")).toBe(1);
    expect(queuePlace(room, "Cy")).toBe(-1);
    expect(queuePlace(room, undefined)).toBe(-1);
  });
});

describe("following a room", () => {
  it("links to the follow view and keeps a device's choice", async () => {
    const {
      joinLink: link,
      initialJoinMode,
      saveJoinMode,
      clockText,
    } = await import("./karaokeRoom");
    expect(link("ABCDE", "https://mbl.local", "follow")).toBe(
      "https://mbl.local/sing/ABCDE?mode=follow",
    );
    expect(link("ABCDE", "https://mbl.local", "sing")).toBe("https://mbl.local/sing/ABCDE");
    const store = new Map<string, string>();
    const storage = {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => void store.set(k, v),
    };
    expect(initialJoinMode("", storage)).toBe("sing");
    saveJoinMode("follow", storage);
    expect(initialJoinMode("", storage)).toBe("follow");
    expect(initialJoinMode("?mode=sing", storage)).toBe("sing");
    expect(initialJoinMode("?mode=follow", { getItem: () => null })).toBe("follow");
    expect(clockText(65_400)).toBe("1:05");
    expect(clockText(-3)).toBe("0:00");
  });
});

describe("teams", () => {
  it("shows a singer in their team's colour, else in their own", () => {
    expect(memberColour({ colour: 5, team: 1 })).toBe(singerColour(1));
    expect(memberColour({ colour: 5, team: 0 })).toBe(singerColour(0));
    expect(memberColour({ colour: 5 })).toBe(singerColour(5));
  });
});

describe("androidAppLink", () => {
  it("hands the join link to the MBL app", () => {
    expect(androidAppLink("https://mbl.example.net/sing/D823V")).toBe(
      "intent://mbl.example.net/sing/D823V#Intent;scheme=https;package=se.mbl.android;end",
    );
  });
  it("keeps the port, a sub-path and the mode", () => {
    expect(androidAppLink("http://192.168.1.5:8420/mbl/sing/AB12?mode=follow")).toBe(
      "intent://192.168.1.5:8420/mbl/sing/AB12?mode=follow#Intent;scheme=http;package=se.mbl.android;end",
    );
  });
});

describe("onAndroid", () => {
  it("is true for an Android phone", () => {
    expect(
      onAndroid("Mozilla/5.0 (Linux; Android 15; Pixel 8) AppleWebKit/537.36 Chrome/131 Mobile"),
    ).toBe(true);
  });
  it("is false for an iPhone, a desktop and the Quest", () => {
    expect(onAndroid("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)")).toBe(false);
    expect(onAndroid("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131")).toBe(false);
    expect(
      onAndroid("Mozilla/5.0 (X11; Linux x86_64; Quest 3) OculusBrowser/36.0 Chrome/130 VR"),
    ).toBe(false);
  });
});
