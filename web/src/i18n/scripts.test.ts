import { beforeAll, expect, it } from "vitest";
import type { AppLocale } from "../context/ThemeContext";
import {
  COMPLETE_SENTENCES_22,
  COMPOSITIONAL_GLOSSARY_22,
  FOR_EXAMPLE_PREFIX_22,
  MORE_SENTENCES_22,
} from "./allUiStrings";
import { loadLocaleTables, SUPPORTED_LOCALES, translations } from "./index";
import { NON_EN_LOCALES } from "./phraseEngine";
import { UI_PATTERNS_22, UI_PHRASES_22 } from "./uiPhrases";

beforeAll(() => loadLocaleTables());

/** Letters that only some languages are written with. */
const SCRIPTS: [string, RegExp, AppLocale[]][] = [
  ["Korean", /\p{Script=Hangul}/u, ["ko"]],
  ["Japanese", /[\p{Script=Hiragana}\p{Script=Katakana}]/u, ["ja"]],
  ["Chinese", /\p{Script=Han}/u, ["zh", "ja", "ko"]],
  ["Cyrillic", /\p{Script=Cyrillic}/u, ["ru", "uk"]],
  ["Arabic", /\p{Script=Arabic}/u, ["ar"]],
  ["Hindi", /\p{Script=Devanagari}/u, ["hi"]],
];

it("writes every language with its own letters", () => {
  const wrong: string[] = [];
  let checked = 0;
  const check = (key: string, locale: AppLocale, text: string) => {
    checked += 1;
    for (const [script, letters, locales] of SCRIPTS) {
      if (letters.test(text) && !locales.includes(locale)) {
        wrong.push(`${locale}, ${key}: ${script} letters in "${text}"`);
      }
    }
  };
  for (const { code } of SUPPORTED_LOCALES) {
    for (const [key, text] of Object.entries(translations[code])) check(key, code, text);
  }
  const rows = [
    COMPLETE_SENTENCES_22,
    MORE_SENTENCES_22,
    COMPOSITIONAL_GLOSSARY_22,
    UI_PHRASES_22,
    UI_PATTERNS_22,
    { "for example": FOR_EXAMPLE_PREFIX_22 },
  ].flatMap((table) => Object.entries(table));
  for (const [key, row] of rows) {
    NON_EN_LOCALES.forEach((locale, i) => {
      check(key, locale, row[i] ?? "");
    });
  }
  expect(wrong).toEqual([]);
  expect(checked).toBeGreaterThan(50_000);
});
