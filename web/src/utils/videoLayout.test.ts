import { describe, expect, it } from "vitest";
import { layoutBadges } from "./videoLayout";

describe("layoutBadges", () => {
  it("names 3D packings and 180°/360° video", () => {
    expect(layoutBadges({ stereoMode: "half_sbs", projection: "flat" })).toEqual(["3D Half-SBS"]);
    expect(layoutBadges({ stereoMode: "sbs", projection: "equirect_180" })).toEqual([
      "180°",
      "3D SBS",
    ]);
    expect(layoutBadges({ stereoMode: "mono", projection: "equirect_360" })).toEqual(["360°"]);
    expect(layoutBadges({ stereoMode: "ou" })).toEqual(["3D OU"]);
  });

  it("shows nothing for ordinary video or an older server", () => {
    expect(layoutBadges({ stereoMode: "mono", projection: "flat" })).toEqual([]);
    expect(layoutBadges({})).toEqual([]);
    expect(layoutBadges(undefined)).toEqual([]);
  });
});
