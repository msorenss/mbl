# Plan: one design across web, Android phone, Android tablet and Android TV

Status: proposal of 2026-12-08, written after the GUI polish on branch
`claude/gui-polish` (settings in groups, admin pages by subject, shared page
building blocks, one type scale, switches, tables as cards on phones). The
Android client lives in its own repository (MBL-Android, Kotlin, Jetpack
Compose, Media3). The Windows app wraps this web client in WebView2, so it
follows the web automatically. This document covers what the Android apps need
to look and behave the same.

## 1. Goal

A person who knows MBL in the browser should feel at home on a phone, a tablet
and a TV, and the other way round:

- the same colours, themes, accent colours, type scale, corner radii and motion;
- the same names for the same places (Home, Libraries, Search, Live TV, WebTV,
  Collections & playlists, Account & security, and the admin areas);
- the same building blocks (page header, card, empty state, status label,
  switch, list rows, poster and landscape cards, the player controls);
- the same writing rules (sentence case, no decorative emoji, the same words in
  all 22 languages).

What may differ is the layout, which follows the device: bottom bar on phones,
a rail on tablets, a top bar with D-pad focus on TV.

## 2. One source of truth: `design/tokens.json`

All visual values already come from `design/tokens.json` (W3C Design Tokens
format). `cargo xtask tokens` generates `web/src/styles/tokens.css` and
`crates/mbl-ui-kit/ui/theme.slint`, and `--check` stops drift in CI.

**Step 1 (in this repository), built 2026-12-24:** `cargo xtask tokens` also writes
`design/android/MblTokens.kt`, in MBL-Android's own package
(`se.mbl.android.core.designsystem`) and with the flat names its generator already used, so the
file takes that one's place:

```kotlin
object MblTokens {
    val ThemeDarkBgBase = Color(0xFF0C0E14)
    val AccentAmberBase = Color(0xFFF59E0B)
    val AccentAmberOn = Color(0xFF0C0E14) // text on the accent
    val FontSizeMd = 15.sp
    val Space4 = 16.dp
    val RadiusMd = 10.dp
    const val DurationFastMs = 150
    val EaseStandard = CubicBezierEasing(0.2f, 0f, 0f, 1f)
    // …
}
```

`design/android/README.md` lists every file the apps take.

**Step 2 (in MBL-Android):** a Gradle task copies `MblTokens.kt` from a tagged
MBL release into `core/designsystem`. CI in MBL-Android fails
when the copy differs from the pinned version, the same way `tokens --check`
works here. A change to a colour is then one edit in `tokens.json`, one MBL
release and one bump in the Android repository.

## 3. Tokens in Compose

| Token | Compose | Note |
|---|---|---|
| `bg-base` | `colorScheme.background` | App background |
| `bg-surface` | `colorScheme.surface`, `surfaceContainer` | Bars, sheets, cards (`.mbl-card-section`) |
| `bg-card` | `surfaceContainerHigh` | Poster and list cards |
| `bg-overlay` | `surfaceContainerHighest` | Menus, dialogs |
| `bg-surface-hover` | Pressed/focused container | On TV it is the focus background |
| `text-primary` / `-secondary` / `-muted` | `onSurface` / `onSurfaceVariant` / a custom `muted` | Keep three levels; Material only has two |
| `border` | `outlineVariant` | 1 dp hairlines, like the web |
| accent `base` / `hover` / `light` / `on` | `primary` / pressed primary / `primaryContainer` / `onPrimary` | The accent is the user's choice, see §5. `on` is the text colour on the accent (dark, white on indigo) chosen for WCAG contrast; never put white on amber |
| `success` / `warning` / `danger` / `info` | custom `MblColors` in a `CompositionLocal` | Used by `StatusPill`, results and alerts |
| `fontSize.*` | `TextStyle(fontSize = n.sp)` | Map to `MaterialTheme.typography` in §4 |
| `spacing.*` | `n.dp` | Same steps (4, 8, 12, 16, 20, 24 …) |
| `radius.*` | `MaterialTheme.shapes` small/medium/large/extraLarge | 6 / 10 / 16 / 24 dp |
| `motion.*` | `tween(ms, easing = CubicBezierEasing(…))` | standard 0.2,0,0,1; decelerate 0,0,0,1; accelerate 0.3,0,1,1 |
| `elevation.*` | Mostly unused | Compose surfaces use tonal colour; keep shadows for the player overlay only |

Do not let Material 3's dynamic colour (Material You) replace these: MBL looks
the same on every device. Leave `dynamicColor = false`.

## 4. Type scale

The web now uses one scale for page titles (`--font-size-2xl`, 28 px, 800 weight,
22 px on narrow screens) and fixed sizes for card headings (18 px, 700),
body (13–15 px) and labels (12 px). Font: Inter on all platforms (ship it as a
font resource; Android's default Roboto changes the look noticeably).

| Role | Web | Phone/tablet (Compose) | TV (px at 1920, see below) |
|---|---|---|---|
| Page title | 28 px / 800 (22 px on phones) | `headlineMedium` 22 sp / ExtraBold; tablet 28 sp | 36 px |
| Card / section heading | 18 px / 700 | `titleMedium` 18 sp / Bold | 24 px |
| Body | 15 px | `bodyLarge` 15 sp | `tv-body` 24 px |
| Secondary text | 13 px | `bodyMedium` 13 sp | 18 px |
| Label, table header | 12 px / 700 uppercase | `labelSmall` 12 sp / Bold | 16 px |
| Hero title | 48 px | `displaySmall` 36 sp | 48 px |

The TV column is the web's TV mode, which scales from `100vw / 80`: pixels on a 1920 px
screen (24 px body), not sp. Android TV is 960 dp wide, so 24 px there is 12 sp. The apps
keep the TV sizes they had.

## 5. Themes, accent and language follow the account

The web keeps theme (`dark`, `oled`, `light`, `high-contrast`), accent (amber,
indigo, emerald, rose, cyan, violet), language and subtitle style in
`GET/PATCH /api/v1/users/me/preferences`. The apps read them at sign-in and on
profile switch, apply them at once, and write changes back with the same
fields. Then a person who picks violet in the browser sees violet on the phone
and the TV.

- `dark` is the default everywhere; `oled` is the natural default on TV.
- `high-contrast` must exist on Android too (it is part of the web's WCAG 2.2 AA
  goal).
- The system's light/dark setting is only used when the account has never
  chosen a theme.

## 6. Building blocks: web → Compose

Each web block gets one Compose function in `core/design/components/`, with the
same name where possible, so a design discussion can name one thing.

| Web (`web/src/components/ui`, `index.css`) | Compose | Phone / tablet | TV |
|---|---|---|---|
| `PageHeader` (title, one line of help, actions) | `MblPageHeader(title, intro, actions)` | Title in the top app bar; actions as icon buttons or an overflow menu | Title above the content, actions as the first focus row |
| `.mbl-card-section` + `.mbl-card-head` | `MblCard(title, subtitle, trailing) { … }` | Full-width card, 16 dp padding, radius md | Focusable card; focus = accent ring, shadow and 1.06 scale |
| `EmptyState` (title, text, action; also loading) | `MblEmptyState(title, text, loading, action)` | Centred in the list area | Same, text 24 px |
| `StatusPill` (neutral, ok, accent, warn, danger) | `MblStatusPill(tone, text)` | `AssistChip`-shaped, 12 sp bold | 16 px |
| `.mbl-switch` (on/off settings) | Material `Switch` in a `ListItem` row | Whole row toggles | Whole row is one focus target; OK toggles |
| `.mbl-table` (cards on phones) | `LazyColumn` of `MblCard`s on phones; a two-pane list on tablets | The web's phone layout *is* the design: title line, then "label … value" rows, actions at the bottom | Not used: admin tables are not on TV |
| `Dialog` | `AlertDialog` / `ModalBottomSheet` | Bottom sheet for choices, dialog for confirms | Full-screen dialog with focus on the safe choice |
| Toast | `SnackbarHost` | Bottom, above the nav bar | Top-right, 5 s, never steals focus |
| `SettingsSections` (groups in `?section=`) | `ListDetailPaneScaffold` | Phone: list of groups → group page | Left column of groups, right column of settings |
| `PosterCard`, `LandscapeCard`, `HubRow`, `Hero` | `MblPosterCard`, `MblLandscapeCard`, `MblHubRow`, `MblHero` | 2:3 posters, 16:9 for continue watching and episodes | Same ratios, larger, with focus scale |
| `EpisodeRow` (still, number, title, air date, ratings, progress, overview) | `MblEpisodeRow` | Full row | Row with still on the left, focus highlights the row |
| `AppIcon` (26 SVG icons) | Vector drawables | Generated from the same SVG paths (§8) | Same |
| `.mbl-stats` / `.mbl-stat` (admin overview) | `MblStat(label, value, detail)` | Two columns | Not on TV |

Shape rules shared by all: cards radius md (10 dp), dialogs radius lg (16 dp),
pills fully rounded, 1 dp borders in `border`, no drop shadows on cards.

## 7. Layout per device

The information architecture is the web's (`components/Layout.tsx`): three
groups.

- **Explore:** Home, Libraries, Search, Live TV, WebTV
- **Personal:** Collections & playlists, Scene search, Movie night, Requests,
  Remote control, Account & security
- **Admin:** Overview, Server settings, Users, Live TV & DVR, Plugins, AI,
  Hardware & transcoding, Network & remote access, Logs

The web lets each person reorder and hide entries (`navOrder`, `hiddenNav` in
preferences). The apps should use the same order and hidden list, so the menu
matches everywhere.

### Phone (compact width, < 600 dp)

- Bottom bar with Home, Libraries, Search, Live TV and **More**, exactly like
  the web below 768 px. More opens the rest of Explore, Personal and (for admins)
  Admin as a list.
- Page title in a top app bar that collapses on scroll; actions on the right.
- Lists and tables become cards (the web's `.mbl-table` phone layout).
- Settings: list of groups → one group per screen.
- Admin on the phone: Overview, Users and the On/Off switches are worth having
  natively; the rest can open the web page in a Custom Tab until it is built.

### Tablet (medium/expanded width, ≥ 600 dp)

- `NavigationSuiteScaffold` gives a navigation rail, like the web's 769–1080 px
  rail; at ≥ 840 dp a permanent drawer with the three groups and their headings.
- Settings and admin pages use two panes: the group list on the left
  (the web's `mbl-settings-nav`), the group on the right.
- Grids use the web's minimum widths: posters 150 dp, cards 280 dp, link cards
  220 dp; let `LazyVerticalGrid(GridCells.Adaptive(…))` fill the width.
- Content width is capped at 1200 dp like `.mbl-page`, centred.

### TV (Compose for TV, Android TV / Google TV)

Follow the web's TV mode (`web/src/tv/`, ADR 0008), which was designed for the
same remote:

- A top bar (Home, the libraries except photos, Search, Settings) instead of a
  side menu; no admin pages on TV.
- Focus is the only cursor: the focused card scales to 1.06, gets an accent
  ring and a shadow; buttons and tabs fill with the accent; motion 120–150 ms.
- Back always goes one step back; Back on Home leaves the app, as Android TV expects.
- Overscan safe area: 48 dp left/right, 27 dp top/bottom.
- Rows: continue watching and up next in 16:9, libraries in 2:3, the same order
  as `GET /hubs/home`.
- Search with a letter grid (as `TvSearch`) plus voice search through the
  system.
- Settings on TV: profile switch with PIN digits, subtitle size, night mode
  (as `TvSettings`), plus theme and accent.
- Player: the same controls as the web TV mode (OK = play/pause, left/right =
  seek, up/down = tracks), frame-rate matching, and the **Stats for nerds**
  panel with the same rows as the web (§9).

## 8. Words, languages and icons

- **Sentence case** for every title, label and button ("Create user", "Run
  self-test"). Proper names keep their capitals (Cast, TMDB, Live TV, Wake-on-LAN).
- **No decorative emoji.** Use the shared icons. Symbols such as ★ ✓ ▶ are fine.
- **Same words in all 22 languages.** `pnpm -C web design:export` writes
  `design/android/mbl-ui-locales.json`, the file the apps look their texts up in, from the web's
  own tables. It holds the lines of `design/android/phrases.txt`; texts only the apps have are
  translated in `own-phrases.json`. Values are `{0}`, `{1}` and are filled in after the lookup.
  Arabic gets RTL layouts.
- **Icons:** the 26 icons in `AppIcon.tsx` are SVG paths on a 24×24 grid with a
  1.85 stroke. The same export writes them to `design/icons/*.svg` and as
  vector drawables, so both apps draw the same icons.

## 9. The player

The player is where people spend the most time, so it should feel identical:

- Controls in the same order: play/pause, ±10 s, the position bar with trickplay
  previews, time, then audio, subtitles, quality, Cast, chat, fullscreen.
- Settings sheet with the same groups: audio track, quality cap, audio sync,
  subtitle style (size, font, colour, background, match to speech).
- **Stats for nerds** with the web's rows: frame rate shown, decoded/dropped
  frames, stream level (resolution, bitrate, codecs), network estimate, source
  file, what the server sends (`TranscodeDiagnostics.videoOutput`/`audioOutput`).
  On Android, Media3's `DecoderCounters` and `AnalyticsListener` give the frame
  numbers.
- Skip intro/credits, Up Next in the last 30 s, sleep timer, X-Ray: same
  placement and wording.

## 10. Accessibility

- Contrast: the token colours meet WCAG AA on their backgrounds in the dark,
  light and high-contrast themes; keep them, do not tint text with the accent.
- Touch targets ≥ 48 dp (the web uses 44 px).
- Every icon button has a content description taken from the same phrase table.
- Respect the system font size up to 200 % on phones; on TV, the user's subtitle
  size setting.
- Reduced motion: when the system's animator scale is 0, skip the focus scale
  and page transitions (the web follows `prefers-reduced-motion`).

## 11. Order of work

| Step | Where | Result |
|---|---|---|
| D0 | MBL | **Built** (3.0): `MblTokens.kt`, icons, and the apps' texts in 22 languages, all checked in CI. |
| D1 | MBL-Android | `core/design`: `MblTheme` (4 themes × 6 accents), Inter, shapes, `MblColors`; follows `/users/me/preferences`. |
| D2 | MBL-Android | The building blocks of §6 with previews in all themes, and screenshot tests (Paparazzi or Roborazzi) per block. |
| D3 | MBL-Android | Phone and tablet screens moved onto the blocks: nav groups and order from preferences, settings as list-detail, lists as cards. |
| D4 | MBL-Android | `app-tv` on the same theme and blocks, with the TV rules of §7 and the player of §9. |
| D5 | Both | A short design checklist in each pull request template: tokens only (no hard-coded colours or sizes), sentence case, no emoji, phrase added in all languages, checked on phone/tablet/TV sizes. |

## 12. What not to copy

- Hover-only effects: Android has none; use pressed and focused states.
- The web's command palette (Ctrl+K): on Android use the search screen.
- Admin pages on TV.
- Inline styles from older web pages: copy the tokens and the building blocks,
  not one-off pixel values from a page that has not been moved onto them yet.
