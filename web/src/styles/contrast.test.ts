// @ts-expect-error The app has no types for Node; only this test reads files.
import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

// Text in the theme's colours must reach WCAG AA (4.5:1) on every page colour, also on a tint
// of the colour itself. The shares are read from index.css, the colours from the design tokens.
const tokens: unknown = JSON.parse(readFileSync("../design/tokens.json", "utf8"));
const css = readFileSync("src/index.css", "utf8");

const rgb = (hex: string) => [1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16));
const mix = (a: number[], b: number[], share: number) =>
  a.map((x, i) => x * share + b[i] * (1 - share));
const light = (c: number[]) => {
  const [r, g, b] = c
    .map((x) => x / 255)
    .map((x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const contrast = (a: number[], b: number[]) => {
  const [low, high] = [light(a), light(b)].sort((x, y) => x - y);
  return (high + 0.05) / (low + 0.05);
};
/** How much of the colour is in `--<name>-text` in the first rule after `selector`. */
const share = (selector: string, name: string) => {
  const at = css.indexOf(selector);
  if (at < 0) return 1;
  const found = css
    .slice(at, css.indexOf("}", at))
    .match(new RegExp(`--${name}-text: color-mix\\([^;]*?(\\d+)%`));
  return found ? Number(found[1]) / 100 : 1;
};

type Group = Record<string, Record<string, { $value: string }>>;
const find = (key: string, at: unknown = tokens): Group | undefined => {
  if (typeof at !== "object" || at === null) return undefined;
  if (key in at) return (at as Record<string, Group>)[key];
  for (const value of Object.values(at)) {
    const got = find(key, value);
    if (got) return got;
  }
  return undefined;
};
const accents = find("accent") as Group;
const semantic = find("semantic") as Group;
const themes = Object.entries({
  dark: ["#0c0e14", "#141721", "#181b26", "#1e2333"],
  oled: ["#000000", "#08090d", "#0b0d13", "#141824"],
});
const text = rgb("#f8fafc");

it("reads the colours", () => {
  expect(Object.keys(accents)).toHaveLength(6);
  expect(Object.keys(semantic)).toHaveLength(4);
  expect(share('[data-accent="indigo"]', "accent")).toBeLessThan(1);
  expect(share('[data-theme="oled"],', "danger")).toBeLessThan(1);
});

for (const [theme, pages] of themes)
  it(`accents and states can be read as text in the ${theme} theme`, () => {
    const colours: [string, string, number][] = [
      ...Object.entries(accents).map(([name, c]): [string, string, number] => [
        name,
        c.base.$value,
        share(`[data-accent="${name}"]`, "accent"),
      ]),
      ...Object.entries(semantic).map(([name, c]): [string, string, number] => [
        name,
        c.base.$value,
        share('[data-theme="oled"],', name),
      ]),
    ];
    for (const [name, value, part] of colours)
      for (const page of pages) {
        const tint = mix(rgb(value), rgb(page), 0.16);
        expect(
          contrast(mix(rgb(value), text, part), tint),
          `${name} on ${page}`,
        ).toBeGreaterThanOrEqual(4.5);
      }
  });

it("text on an accent can be read", () => {
  for (const [name, c] of Object.entries(accents))
    expect(contrast(rgb(c.on.$value), rgb(c.base.$value)), name).toBeGreaterThanOrEqual(4.5);
});
