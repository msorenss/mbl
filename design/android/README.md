# What the Android apps take from here

Everything in this folder and in `design/icons/` is generated, except this file, `phrases.txt`
and `own-phrases.json`. CI fails when it does not match its sources. MBL-Android copies the files
from a tagged MBL release.

| File | Made from | By |
|---|---|---|
| `MblTokens.kt` | `design/tokens.json` | `cargo xtask tokens` |
| `mbl-ui-locales.json` | the web app's translations of the lines in `phrases.txt` | `pnpm -C web design:export` |
| `drawable/ic_mbl_*.xml`, `../icons/*.svg` | `web/src/components/ui/AppIcon.tsx` | the same |

- `MblTokens.kt` keeps the names MBL-Android's own generator used and adds the colours on
  accents (`AccentAmberOn`), sizes, spacing, radii and motion
  (`DurationFastMs`, `EaseStandard`; nothing outside the object). It needs Compose's `animation-core`.
- `mbl-ui-locales.json` has the shape `MblLocales` reads: `locales` as `[code, name]`, English
  first, and `phrases` as English text → one text per other language, in that order.
- To add a text, write its English as a line in `phrases.txt` and export. The export stops when the
  web app has no translation; then give all 22 in `own-phrases.json`.
- A value inside a text is written `{0}`, `{1}`, as in the web app. The app looks the whole line up
  and fills the values in afterwards, by number, since a language can change their order.
- The drawables are white, to be tinted.
