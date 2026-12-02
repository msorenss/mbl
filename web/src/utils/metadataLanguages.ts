/** TMDB metadata languages offered in Server settings (the UI languages MBL has, plus a few). */
export const METADATA_LANGUAGES = [
  "en-US",
  "sv-SE",
  "nb-NO",
  "da-DK",
  "fi-FI",
  "de-DE",
  "fr-FR",
  "es-ES",
  "pt-BR",
  "it-IT",
  "nl-NL",
  "pl-PL",
  "tr-TR",
  "ru-RU",
  "uk-UA",
  "ar-SA",
  "hi-IN",
  "zh-CN",
  "ja-JP",
  "ko-KR",
  "id-ID",
  "vi-VN",
  "tl-PH",
] as const;

/** Options named in the viewer's language (`Swedish (Sweden)`); an unlisted saved tag is kept. */
export function metadataLanguageOptions(current: string, locale: string) {
  let names: Intl.DisplayNames | undefined;
  try {
    names = new Intl.DisplayNames([locale, "en"], { type: "language" });
  } catch {
    names = undefined;
  }
  const codes: string[] = [...METADATA_LANGUAGES];
  if (current && !codes.includes(current)) codes.push(current);
  return codes.map((code) => ({ code, label: names?.of(code) ?? code }));
}

/** A language code (`ko`) as a name in the viewer's language. */
export function languageName(code: string, locale: string): string {
  try {
    return new Intl.DisplayNames([locale, "en"], { type: "language" }).of(code) ?? code;
  } catch {
    return code;
  }
}
