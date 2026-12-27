import { expect, it } from "vitest";
import { hits, KaraokeScorer, rating, shownPitch, storedLevel, storeLevel } from "./karaokeScore";

type Kind = "normal" | "golden" | "freestyle" | "rap" | "rapGolden";
const note = (startMs: number, durationMs: number, pitch: number, kind: Kind = "normal") => ({
  startMs,
  durationMs,
  pitch,
  text: "la",
  kind,
});

// Two lines: a 1 s note at C4 and a golden 1 s note at E4; then a rap and a freestyle note.
const voice = {
  name: null,
  lines: [
    { startMs: 0, endMs: 2000, notes: [note(0, 1000, 0), note(1000, 1000, 4, "golden")] },
    {
      startMs: 3000,
      endMs: 5000,
      notes: [note(3000, 1000, 0, "rap"), note(4000, 1000, 7, "freestyle")],
    },
  ],
} as never;

/** Sings `midi` every 50 ms from `from` to `to`. */
function sing(scorer: KaraokeScorer, from: number, to: number, midi: number | null) {
  for (let ms = from; ms < to; ms += 50) scorer.add(ms, midi, 50);
}

it("counts the right note in any octave, one semitone either way", () => {
  expect(hits(note(0, 1, 0), 60)).toBe(true);
  expect(hits(note(0, 1, 0), 48)).toBe(true);
  expect(hits(note(0, 1, 0), 61)).toBe(true);
  expect(hits(note(0, 1, 0), 62)).toBe(false);
  expect(hits(note(0, 1, 0), null)).toBe(false);
  expect(hits(note(0, 1, 5, "rap"), 70)).toBe(true);
  expect(hits(note(0, 1, 5, "freestyle"), 65)).toBe(false);
});

it("gives 10 000 for a perfect song and nothing for silence", () => {
  const scorer = new KaraokeScorer(voice);
  expect(scorer.score()).toBe(0);
  sing(scorer, 0, 1000, 72);
  sing(scorer, 1000, 2000, 64);
  sing(scorer, 3000, 4000, 50);
  sing(scorer, 4000, 5000, null);
  expect(scorer.score()).toBe(10_000);
  scorer.reset();
  sing(scorer, 0, 5000, null);
  expect(scorer.score()).toBe(0);
});

it("weighs golden notes double and pays line bonuses for most of a line", () => {
  const scorer = new KaraokeScorer(voice);
  // Only the golden note: weight 2000 of 4000 → 4 500, plus half of line one (no bonus).
  sing(scorer, 1000, 2000, 64);
  expect(scorer.score()).toBe(4500);
  // Also the plain note: line one is whole → its bonus (500).
  sing(scorer, 0, 1000, 60);
  expect(scorer.score()).toBe(7250);
  // Wrong pitch never counts, and a note cannot be scored twice.
  sing(scorer, 0, 1000, 66);
  sing(scorer, 0, 1000, 60);
  expect(scorer.score()).toBe(7250);
  expect(scorer.noteAt(4500)).toBeNull();
});

it("words for a score and drawing a voice next to the bars", () => {
  expect(rating(9500)).toBe("Superstar!");
  expect(rating(100)).toBe("Keep practising");
  expect(shownPitch(48, 64)).toBe(60);
  expect(shownPitch(77, 64)).toBe(65);
});

it("is stricter or kinder by the singer's level", () => {
  const c = note(0, 1, 0);
  expect(hits(c, 62, "easy")).toBe(true);
  expect(hits(c, 63, "easy")).toBe(false);
  expect(hits(c, 61, "normal")).toBe(true);
  expect(hits(c, 62, "normal")).toBe(false);
  expect(hits(c, 60.4, "hard")).toBe(true);
  expect(hits(c, 60.6, "hard")).toBe(false);
  for (const level of ["easy", "normal", "hard"] as const)
    expect(hits(note(0, 1, 5, "rap"), 70, level)).toBe(true);
  const [easy, hard] = [new KaraokeScorer(voice, "easy"), new KaraokeScorer(voice, "hard")];
  for (const scorer of [easy, hard]) sing(scorer, 0, 1000, 62);
  expect(easy.score()).toBeGreaterThan(0);
  expect(hard.score()).toBe(0);
});

it("keeps the level on this device, and normal when nothing usable is kept", () => {
  localStorage.clear();
  expect(storedLevel()).toBe("normal");
  storeLevel("hard");
  expect(storedLevel()).toBe("hard");
  localStorage.setItem("mbl.karaoke.level", "impossible");
  expect(storedLevel()).toBe("normal");
  localStorage.clear();
});
