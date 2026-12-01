/** Countries TMDB has age ratings for that MBL's age limits understand (US first). */
export const CERTIFICATION_COUNTRIES = [
  "US",
  "GB",
  "SE",
  "NO",
  "DK",
  "FI",
  "DE",
  "AT",
  "NL",
  "FR",
  "ES",
  "IT",
  "PT",
  "IE",
  "CA",
  "AU",
  "NZ",
] as const;

export interface CountryOption {
  code: string;
  label: string;
}

/** Options with country names in the user's language; an unlisted saved code is kept. */
export function certificationCountryOptions(current: string, locale: string): CountryOption[] {
  let names: Intl.DisplayNames | undefined;
  try {
    names = new Intl.DisplayNames([locale, "en"], { type: "region" });
  } catch {
    names = undefined;
  }
  const codes: string[] = [...CERTIFICATION_COUNTRIES];
  if (current && !codes.includes(current)) codes.push(current);
  return codes.map((code) => {
    const name = names?.of(code);
    return { code, label: name && name !== code ? `${name} (${code})` : code };
  });
}
