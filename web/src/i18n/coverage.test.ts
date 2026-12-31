import { beforeAll, expect, it } from "vitest";
// @ts-expect-error -- plain ESM script without type declarations
import { extractUiStrings } from "../../scripts/i18n-extract.mjs";
import { loadLocaleTables, translations } from "./index";

beforeAll(() => loadLocaleTables());

import { lookupExtendedPhrase, NON_EN_LOCALES } from "./phraseEngine";

/** Names, code and developer messages that stay as they are in every language. */
const KEEP_ENGLISH = new Set([
  "MDBList",
  "X-Ray",
  "themoviedb.org ↗",
  "Brave Search API",
  "Trakt",
  "Spotify",
  "Authelia",
  "Authentik",
  "Google",
  "Kanidm",
  "Keycloak",
  "Pocket ID",
  "Microsoft Entra ID",
  // A language tag shown when no language name is available.
  "en-US",
  "DuckDuckGo",
  "Piper",
  // Model names on the Hardware page.
  "Whisper Base",
  "Whisper Small",
  "qwen2.5vl:7b",
  // The start of an MBL API token, as a placeholder.
  "mbl_…",
  // An example sender address in the email settings.
  "mbl@example.com",
  // Each language's own name in the subtitle language list.
  "Dansk",
  "Deutsch",
  "Español",
  "Français",
  "Italiano",
  "Nederlands",
  "Norsk",
  "Polski",
  "Português",
  "Suomi",
  "Svenska",
  "Türkçe",
  "*.ts.net",
  "-----BEGIN PRIVATE KEY-----",
  "Amazon Prime Video",
  "Apple TV+",
  "AsianWiki",
  "BiliBili",
  "Chromecast",
  "Crunchyroll",
  "Ctrl+K",
  "DRM,",
  "Dailymotion",
  "Disney+",
  "GitHub ↗",
  "Gmail",
  "Google Antigravity",
  "HBO Max",
  "HMAC).",
  "Hailo",
  "HailoRT",
  "Hermes Agent",
  "Hulu",
  "IMDb",
  "Internet Archive",
  "Jellyfin",
  "Lidarr",
  "Max",
  "Media Box Lounge",
  "MyDramaList",
  "Mwmbl",
  "NVIDIA,",
  "Netflix",
  "OpenClaw",
  "Paramount+",
  "Peacock",
  "Plex",
  "Pluto TV",
  "Prime Video",
  "Radarr",
  "Rakuten Viki",
  "Raspberry Pi, Debian, Ubuntu",
  "Sonarr",
  "Reddit",
  "Rotten Tomatoes",
  "SearXNG",
  "Single’s Inferno",
  "SkyShowtime",
  "Soompi",
  "Tailscale",
  "Tubi",
  "ch)",
  "Viaplay",
  "Vimeo",
  "WeTV",
  "Wikipedia",
  "X-MBL-Signature",
  "Yahoo",
  "YouTube",
  "[metadata.tmdb]",
  "[redacted URL]",
  "admin@example.com",
  "mbl-node pair --server",
  "mbl-node run",
  "mbl-worker pair --server",
  "mbl.sidebarMode",
  "rtsp://192.168.1.10:8554",
  "sha256=",
  "themoviedb.org/settings/api",
  "useAuth must be used within AuthProvider",
  "usePlayer must be used within a PlayerProvider",
  "useTheme must be used within a ThemeProvider",
  "useToast must be used within ToastProvider",
  "useTv must be used inside TvShell",
]);

/** Templates that are log lines or protocol values, not UI text. */
const isDeveloperTemplate = (t: string) =>
  /^(\[|%c|Bearer )/.test(t) || /^\{0\}$/.test(t) || t.startsWith("· {0}");

const primary = (phrase: string, loc: string): string | undefined => {
  const dict = (translations as unknown as Record<string, Record<string, string>>)[loc];
  if (phrase in dict) return dict[phrase];
  const en = translations.en as Record<string, string>;
  for (const [key, value] of Object.entries(en))
    if (value === phrase || value.toLowerCase() === phrase.toLowerCase()) return dict[key];
  return undefined;
};

it("translates every visible UI string completely in all 22 languages", () => {
  const { strings, templates } = extractUiStrings() as { strings: string[]; templates: string[] };
  const texts = [
    ...strings.filter((s) => !KEEP_ENGLISH.has(s)),
    // Fill placeholders with neutral values so the pattern table is exercised.
    ...templates
      .filter((t) => !isDeveloperTemplate(t))
      .map((t) => t.replace(/\{(\d+)\}/g, (_, n: string) => `X${n}`)),
  ];
  const missing: string[] = [];
  for (const text of texts) {
    const gaps = NON_EN_LOCALES.filter((loc) => !lookupExtendedPhrase(text, loc, primary));
    if (gaps.length) missing.push(`${text}  [${gaps.join(",")}]`);
  }
  expect(missing).toEqual([]);
}, 120_000);

/** Texts with a word that is the same in every language: file names, addresses, technical terms. */
const KEEPS_A_WORD =
  /https?|\.(toml|txt|hef|crt|org|com|tv)|tailnet|whisper\.cpp|items array|e\.g\. alice|qwen|mbl::|scopes read/;

it("does not leave English words in a translated text", () => {
  // A pattern such as "Open {0}" also takes "Open karaoke room", and keeps the rest in English.
  // Russian and Japanese share no words with English, so a word left in both was not translated.
  const { strings } = extractUiStrings() as { strings: string[] };
  const half = strings.filter((text) => {
    if (KEEP_ENGLISH.has(text) || KEEPS_A_WORD.test(text)) return false;
    const words = new Set(text.match(/\b[a-z]{4,}\b/g));
    return (["ru", "ja"] as const).every((loc) =>
      lookupExtendedPhrase(text, loc, primary)
        ?.match(/[A-Za-z]+/g)
        ?.some((word) => words.has(word)),
    );
  });
  expect(half).toEqual([]);
}, 120_000);

it("never returns a half-translated sentence", () => {
  // Word-by-word composition is only used when every word is known.
  expect(lookupExtendedPhrase("Could not load the frobnicator", "sv", primary)).toBeUndefined();
  expect(lookupExtendedPhrase("Playback started", "sv", primary)).toBe("Uppspelning startad");
  expect(lookupExtendedPhrase("Certificate issued for mbl.example.com.", "sv", primary)).toBe(
    "Certifikat utfärdat för mbl.example.com.",
  );
});
