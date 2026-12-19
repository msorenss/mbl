import { describe, expect, it } from "vitest";
import { readSignal, reverbImpulse } from "./karaokeVoice";

describe("karaoke voices", () => {
  it("reads only the signals it knows", () => {
    expect(readSignal({ kind: "sdp", sdp: { type: "offer", sdp: "v=0" } })).toEqual({
      kind: "sdp",
      sdp: { type: "offer", sdp: "v=0" },
    });
    expect(readSignal({ kind: "ice", candidate: { candidate: "a" } })?.kind).toBe("ice");
    expect(readSignal({ kind: "bye" })).toEqual({ kind: "bye" });
    expect(readSignal({ kind: "sdp", sdp: { type: "rollback" } })).toBeNull();
    expect(readSignal("offer")).toBeNull();
    expect(readSignal(null)).toBeNull();
  });

  it("makes a reverb that fades out", () => {
    const [left, right] = reverbImpulse(1000, 1, 3, () => 1);
    expect(left.length).toBe(1000);
    expect(right.length).toBe(1000);
    expect(left[0]).toBeCloseTo(1);
    expect(Math.abs(left[500])).toBeLessThan(0.2);
    expect(Math.abs(left[999])).toBeLessThan(1e-6);
  });
});
