import { afterEach, describe, expect, it } from "vitest";
import { ambientMode, glowStrength, loudness, setAmbientMode } from "./ambient";

afterEach(() => localStorage.clear());

describe("ambient light", () => {
  it("is off until it is chosen, and remembers the choice", () => {
    expect(ambientMode()).toBe("off");
    setAmbientMode("sound");
    expect(ambientMode()).toBe("sound");
    localStorage.setItem("mbl.ambient", "something else");
    expect(ambientMode()).toBe("off");
  });

  it("gets stronger with the sound, in small steps, and stays between half and full", () => {
    const louder = glowStrength(0.5, 1);
    expect(louder).toBeGreaterThan(0.5);
    expect(louder).toBeLessThan(0.75);
    let strength = 0.5;
    for (let i = 0; i < 100; i++) strength = glowStrength(strength, 1);
    expect(strength).toBeCloseTo(1, 2);
    for (let i = 0; i < 100; i++) strength = glowStrength(strength, 0);
    expect(strength).toBeCloseTo(0.5, 2);
  });

  it("measures loudness from the low bins", () => {
    expect(loudness(new Uint8Array(1024))).toBe(0);
    expect(loudness(new Uint8Array(1024).fill(255))).toBe(1);
    expect(loudness(new Uint8Array(1024).fill(255, 0, 128))).toBe(1);
  });
});
