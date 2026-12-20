import { describe, expect, it } from "vitest";
import { followSong } from "./backingTrack";

describe("followSong", () => {
  it("leaves a backing that is with the song alone", () => {
    expect(followSong(10.01, 10, 1)).toEqual({ seek: false, rate: 1 });
  });
  it("slows a backing that is a little ahead and hurries one behind", () => {
    expect(followSong(10.1, 10, 1).rate).toBeLessThan(1);
    expect(followSong(9.9, 10, 1.5).rate).toBeGreaterThan(1.5);
  });
  it("jumps when they are far apart", () => {
    expect(followSong(12, 10, 1)).toEqual({ seek: true, rate: 1 });
  });
});
