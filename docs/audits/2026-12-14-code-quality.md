# Code quality audit — 2026-12-14 (v2.6.0)

A read-through of how well the code is written: structure, safety, error handling,
readability, tests and tooling. It is not a security audit (see
[2026-12-10-security-audit.md](2026-12-10-security-audit.md)) and not a feature review.
The report itself changed nothing; the quick wins at the end were done the same day (see
*Done 2026-12-14*).

**Method.** The figures were measured on `b3fcc1d` (release v2.6.0) with scripts. Test
modules (`#[cfg(test)]`, `tests/`) are counted apart from production code. In addition,
the central parts were read directly: playback, the scanner, OIDC, SQL building, routes and
MCP tools, and the web player and settings pages. Rust tests were counted, not run; the
whole suite last passed on 2026-12-13 (887 passed, 1 skipped).

## Summary

**Overall: good, clearly above average for a project of this size, with a few structural
debts that grow with every feature.**

| Area | Grade | In one line |
|---|---|---|
| Safety (panics, unsafe, SQL) | **A** | Practically no `unwrap` in production code; `unsafe` is denied and confined to FFI; all SQL is bound. |
| Error handling | **B+** | One error type, clear messages, mapped to HTTP status codes. Some swallowed errors. |
| Tests | **A−** | 888 Rust tests, 106 integration test files, real FFmpeg in tests, CI on three platforms. Some crates are thin. |
| Tooling and CI | **A** | fmt, clippy `-D warnings`, cargo-deny, sqlx offline check, OpenAPI and token checks, bundle budget. |
| Readability | **B** | Good comments explaining *why*; but long functions and very large files in the busiest areas. |
| Structure and naming | **C+** | Repository modules named after milestones (`m5`…`m10`); a large service layer without sub-grouping; one 4,000-line player component. |
| Web client | **B** | Strict TypeScript, no `any`, generated API types; but huge components and inline styles everywhere. |
| Documentation | **B−** | Handbook and module docs are good; `AGENTS.md` (337 KB) has become too large to be useful as a handoff. |

The code is careful about the things that hurt most (panics, injection, unsafe), and the
test and CI setup is solid. The debts are about *size and organisation*: several files and
functions have grown past what one person can hold in their head, and some module names
describe when code was written rather than what it does.

## Figures

| | |
|---|---|
| Rust | 160,600 lines in 494 files, 31 crates; 32,200 of them in `tests/` |
| Rust functions (production) | 4,188; 86 longer than 100 lines, 18 longer than 200 |
| Database | 45 migrations |
| Web (TypeScript/TSX) | 136,200 lines incl. ~67,000 lines of translation tables; 121 test files |
| Dependencies | 613 crates in `Cargo.lock`; the web app has 7 runtime and 8 dev dependencies |
| Module docs (`//!`) | 338 of 382 source files |

## Strengths

1. **Panic-free production code.** `clippy::unwrap_used` and `expect_used` are workspace
   lints and CI denies warnings. Outside tests there are 5 `unwrap()` and 12 `expect()`, and
   all of them are in examples or on static regexes. `release` builds use `panic = "abort"`,
   so this discipline matters, and it holds.
2. **`unsafe` is denied workspace-wide** (`unsafe_code = "deny"`) and allowed only in the
   11 files that talk to C or Windows: the Hailo runtime, Windows service/tray/throttle and
   a few platform calls. That is where it belongs.
3. **SQL is always bound.** There is no `format!` into `sqlx::query`. Dynamic queries use
   `QueryBuilder` with `push_bind`. The only formatted SQL fragments are `ORDER BY`
   columns, and those come from `match` on enums
   (`items.rs::SortField`, `jellyfin.rs::JfSort`, `smart.rs::SmartSort`), never from input.
   Access rules (`ItemFilter::push_acl`) are written once and reused by browse, Jellyfin,
   smart lists and statistics.
4. **Comments explain decisions, not syntax.** Examples are the HLS remux note in
   `playback::start_hls_session` and the HTTP/2 `Host` note in `http_base.rs`. Pitfalls found
   in production (FFmpeg quirks, Hailo behaviour) are written where the next person will
   trip over them.
5. **Tests that test the real thing.** Integration tests start the whole server, use real
   FFmpeg output, fake external services on localhost (TMDB, Trakt, OIDC with real ES256
   signatures, SMTP, MQTT) and check end-to-end behaviour, not mocks of the code itself.
6. **A strong CI gate.** It runs on Linux, Windows and ARM64 with nextest, `cargo deny`,
   `sqlx prepare --check`, OpenAPI drift, design-token drift, the plugin schema, Biome, web
   tests and a bundle-size budget. The release workflow refuses to publish unless CI on the
   exact commit is green.
7. **Generated contracts.** OpenAPI is generated from the code. The web app's API types are
   generated from it, so a route change that breaks the web fails `tsc`. This caught a real
   name collision during the OIDC work.
8. **The web client is type-safe.** TypeScript 6 runs in strict mode (the default; checked),
   with `noUnusedLocals`/`Parameters`, 2 `as any` and no `@ts-ignore`. There is no
   `innerHTML`, and EPUB chapters render in a sandboxed `iframe`.

## Findings

Ordered by how much they cost over time. Each has a suggested fix; none is urgent.

### 1. Repository modules named after milestones — high cost, cheap fix

`mbl-db/src/repo/` has `m5.rs`, `m6.rs`, `m7.rs`, `m8.rs`, `m9.rs` and `m10.rs` (4,600
lines together) next to well-named modules like `items.rs`, `oidc.rs` and `trakt.rs`. Each
`mN` is a grab-bag of whatever that milestone needed:

- `m7.rs` holds collections, playlists, field locks, track details, photo EXIF, webhooks,
  media requests and more.
- `m6.rs` holds invitations, PINs, TOTP, remote policy and the actor lookup.

To find "where are invitations stored" you need the project's history. New code keeps
landing there because the functions it needs already live there (the OIDC work used
`m6::register_with_invite`).

**Fix:** split by subject into `collections.rs`, `playlists.rs`, `webhooks.rs`,
`requests.rs`, `invites.rs`, `profiles.rs`, `remote_policy.rs`, `livetv.rs`, `workers.rs`
and so on. Re-export from `m6` etc. for one release if needed. This is mechanical, purely a
move, and needs no change in behaviour.

### 2. Very long functions in the busiest code — high cost

There are 18 functions over 200 lines. The worst are in the code that changes most often:

| Function | Lines |
|---|---|
| `mbl-mcp/tools/players.rs::execute` (+ `definitions` 359) | 459 |
| `mbl-service/playback.rs::start_hls_session` (15 parameters) | 442 |
| `mbl-mcp/tools/media.rs::execute` | 328 |
| `mbl-scanner/lib.rs::scan_folders` | 315 |
| `mbl-api/routes/subsonic.rs::subsonic_handler` | 267 |
| `mbl-service/playback.rs::start` | 246 |

`start_hls_session` takes 15 arguments, several of them booleans (`generated_playlist`,
`allow_adaptive`, `wait_for_ready`), and builds the video operation, audio operation,
bounds and ladder in one body. The MCP `execute` functions are one large `match` over tool
names with each tool's body inline.

**Fix:**
- For playback, pass a `HlsRequest` struct instead of 15 arguments, and move the
  `video_op`/`audio_op`/`ladder` derivations into small pure functions. Those can then be
  unit-tested without starting FFmpeg, which today needs integration tests.
- For MCP, give each tool its own function (`fn play_on_player(args, ctx)`) and keep
  `execute` as a dispatch table. 19 `#[allow(clippy::too_many_arguments)]` mark the same
  pattern elsewhere (most in `m5.rs`/`m9.rs`).

### 3. Very large files — medium cost

These are past the size where one person can review them in one sitting:

- **Rust:** `hailo/runtime.rs` (2,117 lines), `service/playback.rs` (1,972), `livetv.rs`
  (1,679), `companion.rs` (1,609), `transcode/session.rs` (1,538).
- **Web:** `Player.tsx` (3,954 lines, 65 signals), `LiveTv.tsx` (2,702), `ItemDetail.tsx`
  (1,490), `Layout.tsx` (1,448).

`Player.tsx` holds HLS setup, error recovery, Cast, tracks, quality, statistics, the
companion, X-Ray, the sleep timer, Up Next and keyboard handling. Most of these are already
partly in `utils/`. The component still wires everything, so a change to one feature risks
the others.

**Fix:** split the player along the lines already visible. Make `usePlayerSession` (start,
renegotiate, stop, heartbeat), `useHls` (load and recovery) and `useCastBridge` hooks, and
turn the overlays (statistics, X-Ray, Up Next, sleep timer) into components that receive
signals. For `LiveTv.tsx`, one file per tab.

### 4. `mbl-service` is a flat list of 70 modules — medium cost

`mbl-service/src` has about 70 files side by side (`arr.rs`, `cache_sweep.rs`, `dlna.rs`,
`hailo_models.rs`, `trakt.rs`, `voices.rs` …). `Services` in `lib.rs` has 56 public fields.
`Services::new` wires them all by hand (85 `.clone()` calls). It works, but it gives no
hint of which services depend on which, and every service can reach every other.

**Fix:** group into folders by area, as `online/` and `oidc/` already are. Candidates:

- `accounts/` (auth, users, password, email, oidc, friends)
- `media/` (items, libraries, deletion, metadata_edit, missing)
- `playback/`
- `integrations/` (arr, trakt, tmdb_account, mdblist, webhooks, dlna)
- `ai/`
- `livetv/`

No API change is needed.

### 5. Routes and MCP tools sometimes skip the service layer — medium cost

28 files in `mbl-api` and 10 in `mbl-mcp` use `mbl_db` directly. Most uses are DTO
conversions (fine). Some are real queries, though:

- the Jellyfin layer calls `repo::jellyfin`, `m5::MarkersRepo` and `media::part_chapters`;
- `extract.rs` reads `admin_lan_only` from settings;
- MCP `users.rs`, `libraries.rs` and `settings.rs` read repositories.

Access rules then live in two places. The ACL filter is applied correctly today because
`ItemFilter::for_user` is used, but a future route could forget it.

**Fix:** a rule of thumb in `AGENTS.md` that routes and tools call `Services` only. Move the
Jellyfin queries behind a `JellyfinService`, and the remaining reads behind existing
services.

### 6. Blocking file I/O on async threads — low to medium cost

There are 176 uses of `std::fs` in production code. Most are at start-up, in tests or inside
`spawn_blocking` (57 call sites use it). Some run inside async request paths, for example
`transcode/session.rs`: `create_dir_all`, `read_dir` and `remove_file` while starting or
cleaning a session. They are on a tmpfs on the Pi, so in practice they are fast. On the
Windows server's disk, or with an SD card under load (the stall seen on 2026-11-21), they
block a Tokio worker thread.

**Fix:** use `tokio::fs` or one `spawn_blocking` per batch in `session.rs` and the
maintenance/cache sweep paths. Add `clippy::disallowed_methods` for `std::fs::*` in the
crates that are async-only, with an allow where it is deliberate.

### 7. Swallowed errors — low cost each, adds up

There are 241 `let _ = …` and 20 `.ok();` in production code. Most are deliberate and fine:

- best-effort cleanup (`remove_file` of temp files);
- `JoinHandle`s at shutdown (`app.rs:456–461`);
- sending on a channel whose receiver may be gone.

Looked at one by one, almost all are deliberate:

- The `.ok()` in `mbl-mcp/tools/settings.rs` are optional parts of a status answer.
- Most of the 35 in `mbl-hailo/runtime.rs` release C handles on error paths.
- Most of the 12 in `ai_engines.rs` remove temporary files.

Four hid failures someone would want to know about:

- `app.rs:132`: `let _ = settings_repo.set("tmdb_api_key", cfg)`. If this fails, the key
  from the config file is silently not stored.
- The NPU idle-release thread: if it could not start, models would stay loaded on the
  board forever without a word.
- Marking an unpacked program (`whisper-cli`) executable.
- Choosing a freshly pulled Ollama model for scene descriptions.

**Fix:** `if let Err(e) = … { tracing::warn!(…) }` for the ones that are not cleanup. Since
clippy has no lint for `let _ =` on a `Result`, a short grep in review is enough.

### 8. Web: inline styles everywhere — low to medium cost

There are 1,927 `style={{ … }}` blocks in the web client. The design system (tokens,
`.mbl-*` classes, `PageHeader`, `EmptyState`, `StatusPill`, `.mbl-table` from 2.1.0) exists,
but most pages still repeat the same label, field and card styles inline. For example,
`Invite.tsx` writes the same label style twice in 30 lines.

The cost is consistency: the 2.1.0 polish had to convert tables by script, and a theme
change needs edits in hundreds of places.

**Fix:** create `Field` (label + input + help) and `Stack`/`Row` components with the token
spacing, and convert page by page as pages are touched, not as a big-bang change.

### 9. Silent `catch` in the web client — low cost

There are 111 `catch {}` / `.catch(() => undefined)`. Many are correct: optional browser
APIs, closing an `AudioContext`, best-effort clipboard and `localStorage` (all of
`speech.ts`'s are of this kind). In `cast.ts`, however, four hid real Cast failures:

- a remote command that failed or could not be read;
- the player registry's unregister call;
- ending the Cast session;
- an exception in another page's Cast SDK callback.

**Fix:** record them in `castDiagnostics`, the Cast log that is already shown in the
player's statistics.

### 10. Translation by phrase lookup — a design to keep an eye on

The web app is written in English. Other languages come from phrase tables:

- `uiPhrases.ts` alone is 45,700 lines;
- translation runs at runtime, including through a `MutationObserver` over the DOM
  (`localizeDomSubtree`);
- a coverage test forces every new string into 22 languages.

It works, and the coverage test keeps it honest. The trade-offs:

- Translations are matched on exact English text, so fixing a typo or a comma orphans 22
  translations.
- Strings built from template literals need patterns.
- The tables cost about 36 KB gzip of the initial JS.

**Consider:** keep the approach, since it is consistent and fully tested. But have the
`i18n-extract` script report "translation exists for a string that no longer appears", so
orphans are found, and leave the phrase-table files out of normal review diffs.

### 11. `AGENTS.md` is 337 KB — documentation

The handoff log has grown to 1,574 lines and 337 KB. It is loaded into every agent session,
which costs context and time on every task. Most of it is history that `git log`,
`CHANGELOG.md` and `IMPLEMENTATION.md` already hold. `IMPLEMENTATION.md` (141 KB) and
`PLAN.md` (110 KB) have the same problem to a lesser degree.

**Fix:**
- Keep sections 1–4 (status, documents, machine rules, release checklist) plus the last
  ~10 log entries in `AGENTS.md`.
- Move older entries to `docs/archive/agents-log-<year>.md`.
- The pitfalls worth keeping can go into a short "Known pitfalls" section (Hailo DKMS, SD
  stalls, `let _` on settings, migrations never edited, FFmpeg quirks).

### 12. Thin test coverage in a few crates

Most crates are well covered. A few have very few or no tests of their own:

| Crate | Tests |
|---|---|
| `mbl-cli` | 0 |
| `mbl-worker` | 1 |
| `mbl-node` | 2 |
| `mbl-images` | 4 |
| `mbl-books` | 6 |
| `mbl-hailo` | 7 |
| `mbl-tray` | 8 |

`mbl-worker` and `mbl-node` are exercised through server integration tests
(`worker_offload.rs`), and `mbl-hailo` needs hardware. `mbl-books` parses untrusted files
(EPUB/CBZ/PDF) and deserves parser tests with odd archives: zip bombs, missing OPF,
path tricks.

The `fuzz/` targets exist but CI does not run them. A short nightly fuzz job (5 minutes per
target) would keep them alive.

### Smaller notes

- **Casts:** there are 292 `as i64`/`as u64`/`as u32` casts in production code. Most are on
  values known to fit (milliseconds, counts). Where the values come from outside (file
  sizes, durations from ffprobe, plugin input), `try_from` or `saturating_*` would make the
  intent explicit. The most are in `livetv.rs` (20), `intelligence.rs` (19) and `m9.rs`
  (16).
- **MCP parity check:** `cargo xtask mcp-parity` is not in CI (only `openapi-check` is),
  yet `AGENTS.md` makes parity a rule. Adding the step costs seconds.
- **`mbl-core::plugin_api`** is 1,118 lines of protocol types in the core crate that every
  crate depends on. It could be its own crate (`mbl-plugin-api`), so plugin authors depend
  on that crate alone.
- **Dead and historical code:** the M6/M8 notes mention a Windows worker tray that does not
  exist, and `item_metadata_locks` (m7) is noted as unused. A pass with
  `cargo udeps`/`cargo machete` and a check for unused tables would trim this.

## Suggested order

If you want to act on this, in order of value per hour:

1. Add `mcp-parity` to CI and log the swallowed errors in `app.rs` and the Hailo and AI
   paths (finding 7). About an hour.
2. Trim `AGENTS.md` (finding 11). About an hour; it saves context on every future task.
3. Split `repo/m5…m10` by subject (finding 1). Mechanical; half a day.
4. `HlsRequest` and smaller pure functions in `playback.rs`, and one function per MCP tool
   (finding 2). A day; makes the most-changed code testable in pieces.
5. Split `Player.tsx` into hooks and overlay components (finding 3). One to two days, best
   done together with the next player feature.
6. Group `mbl-service` into folders, and keep routes on the service layer (findings 4–5).
   Ongoing, as code is touched.
7. `Field`/`Stack` components to replace inline styles (finding 8). Ongoing.

## Done 2026-12-14

The quick wins, all in one commit:

- **MCP parity in CI.** `cargo xtask mcp-parity` now runs in the lint job (finding 7,
  smaller notes).
- **Swallowed server errors are logged** (finding 7):
  - the TMDB key from `mbl.toml` (`app.rs`);
  - the NPU idle-release thread (`mbl::npu`);
  - executable bits on unpacked AI programs and the pulled scene model (`mbl::ai`).
- **Cast failures are recorded** in `castDiagnostics` (finding 9):
  - failed and unreadable remote commands;
  - unregister errors;
  - ending the session;
  - a foreign SDK callback.

  The records come only on failure paths, so normal Cast attempts log exactly what they did
  before. All 92 earlier Cast web tests pass unchanged, and a new test checks the
  remote-command records.
- **`AGENTS.md` cut from 337 KB to about 50 KB** (finding 11). The status section is
  current again, and the log before release 2.0.0 is moved unchanged to
  `docs/archive/agents-log-2026.md`. A new *Known pitfalls* section collects what still
  matters, with Cast first.

Later the same day: **`repo/m5`–`m10` split into 25 modules by subject** (finding 1),
paths only, no change in SQL or behaviour.

Steps 4–7 of the suggested order, the same evening, one commit each on
`claude/audit-refactor`. All are refactors: same SQL, FFmpeg arguments and page output,
checked against the tests that existed before.

- **`playback.rs`** (finding 2): `start_hls_session` takes one `HlsRequest` instead of
  14 arguments. The ladder, segment plan, codec announcement and master variants are pure
  functions with 10 unit tests of their own; the 32 playback and stream tests with real
  FFmpeg pass unchanged.
- **One function per MCP tool** (finding 2): each tool file's `execute` only dispatches.
  `required_str`/`required_i64` name the missing argument. MCP parity unchanged.
- **`Player.tsx`** (finding 3), 3,954 → 3,468 lines: statistics, Up next, "still
  watching?", the sleep guard and the TV track list are their own components and hook in
  `components/player/`. The session, HLS and Cast code stays in `Player.tsx` for now: it
  shares the video element and session state, and the Cast path needs a real receiver to
  check after a move.
- **`mbl-service` in eight folders** (finding 4): `accounts`, `catalog`, `streaming`,
  `integrations`, `ai`, `tv`, `addons`, `server`. `lib.rs` re-exports every module at its
  old path, so no caller changed.
- **Service layer** (finding 5): a `JellyfinService` holds every Jellyfin query and builds
  the viewer's filter itself. `admin_lan_only`, the admin user list's 2FA/email,
  "sign out everywhere", backups, the storage node's file for a title and the hardlink
  check's file list moved into existing services. Left: settings-only admin routes
  (`tls.rs`, `system.rs`) and the MCP job-queue reads. The rule of thumb is in
  `AGENTS.md`.
- **`Stack`, `Row` and `Field`** (finding 8) in `components/ui/Layout.tsx`, on the
  spacing tokens. 73 inline flex layouts whose gap is a token step were converted by
  script, and the Invite form uses `Field`. 1,852 inline styles remain; convert them as
  pages are touched.

None of this changes speed; it makes later work, performance work included, land in one
place.

Then **blocking file I/O** (finding 6), at the user's choice:

- `transcode/session.rs`: clearing segments on a restart, writing the playlists of a new
  session, and the disk quota's directory walk and played-segment removal run on a
  blocking thread, one batch each. `temp_usage_bytes` is async (Live TV's quota check
  awaits it).
- `mbl-service`: the fallback copy of a whole film for an optimized version, WebTV's
  combined segments (up to 24 MiB each), plugin staging cleanup, the NPU models' free-space
  check, Hailo-Ollama's packaged catalogue and the pruning of automatic backups. Deletion
  and the cache sweep already ran on blocking threads.
- `mbl-transcode/clippy.toml` forbids `std::fs` file calls; helpers that run in
  `spawn_blocking`, start-up and tests carry `#[allow(clippy::disallowed_methods)]`, and so
  does the upload rename that is done under the job lock on purpose. The lint found one
  call while this was being written. `mbl-service` has no such rule: most of its file work
  is already in blocking helpers, so the rule would be mostly exceptions.

Then the rest of **finding 3**, also at the user's choice:

- `LiveTv.tsx` (2,703 lines) is a 350-line shell and one file per tab in `pages/livetv/`
  (`GuideTab`, `SourcesTab`, `RecordingsTab`, `VirtualTab`, `shared.ts`). The shell keeps
  the live stream and its lease, the channel list and watching a channel. Each tab loads its
  data when it opens rather than all at page open.
- `Player.tsx`, 3,468 → 3,267 lines: watch-together (`useWatchTogether`, which had no
  player test and now has five), night-mode audio (`useNightAudio`) and the hls.js setup
  (`createHls`) are their own modules.
- **Left in `Player.tsx` on purpose:** starting, renegotiating and stopping the session,
  progress, `onMount` and Cast (`startReceiverPlayback`). About 650 lines share some twenty
  `let` variables (the confirmed session, the stop promise, the request counter, buffering
  and autoplay flags); a hook would have to pass all of them in and out, and the Cast path
  can only be checked against a real receiver. Splitting them is worth it together with the
  next change to that code, with a Cast test on the TV.
- Tried in a browser against the test server: resuming through hls.js, a seek, night mode,
  the statistics and stopping; all Live TV tabs open.

Then the rest of **finding 2**, the three long functions left:

- `scan_folders` (315 lines) reads as its steps: `walk_roots`, `sort_found`, `pair_moves`,
  `record_moves_and_missing`, `import_files`, `queue_follow_up`. The comparison with the
  catalogue and the move detection are pure functions with unit tests.
- `PlaybackService::start`, 246 → 173 lines: the start position, the adaptive-streaming rule,
  the track lists and the content type are pure functions; `register_session` and
  `abandon_start` replace two copies of the shutdown cleanup.
- `subsonic_handler` is one function per action. **Splitting it found a security hole:**
  token sign-in (`t`/`s`) accepted any 32-character token for a known user name, admins
  included, and every Subsonic sign-in saw all libraries with no age limit, sign-in limit or
  two-step check. Fixed in the same commit: the password is checked with Argon2 (a token
  answers code 41, since MBL keeps only hashes), the account's own permissions apply,
  accounts with two-step sign-in are refused and admins sign in only at home or over
  Tailscale. The API turned out to be browsing only (no `stream`), and XML answers carry no
  content; the handbook said "full compatibility" and now says what is there.

Last, **finding 12** and the **smaller notes**:

- `mbl-books` has `tests/odd_files.rs` (missing EPUB parts, manifest entries leaving the
  archive, odd percent signs, 200,000-deep XML, entries inflating past the read limit,
  damaged comics, odd PDFs). They found three faults, fixed: an href like `%aé` panicked
  (`percent_decode` sliced the string by bytes), a PDF full of `/Type /Pages` without `>>`
  took quadratic time (86 s for 3 MB, now 0.5 s), and an odd number of hex digits in a PDF
  string gave a control character.
- The fuzz targets had not built for some time: `fuzz/` sat under the workspace without
  being a member, and two targets had drifted. `fuzz/` is now its own workspace (lockfile
  from the main one), `fuzz_books` is new, and `.github/workflows/fuzz.yml` runs every
  target for five minutes each night, keeping the corpus. Built and smoke-tested here; the
  workflow itself has not run yet.
- Casts on values from outside (an HDHomeRun's tuner count, `sidx` timescales, Live TV
  columns that could be negative) are checked conversions now. Casts on values MBL computes
  itself are left alone.
- `mbl-db`'s `field_locks` module was never called and is gone; the `item_metadata_locks`
  table stays until a migration drops it.
- **Not done, on purpose:** moving `plugin_api` into its own crate. It uses `mbl-core`'s
  error type, so it would need its own and touch 18 files, and the reason given (plugin
  authors depending on that crate alone) does not hold: the plugins in `plugins/` depend on
  no MBL crate and follow `docs/plugins/plugin-api.json`. `cargo machete`/`udeps` was not run
  (not installed here).
- **Finding 10:** `node scripts/i18n-extract.mjs --orphans` lists translations in
  `uiPhrases.ts` whose English text appears nowhere in the web sources or the Rust code (as
  the lookup does, it ignores case and reads "…" as "..."; patterns count when each piece
  between holes is found); `--remove-orphans` removes them. It found 58, all text that had
  been reworded later, and they are gone (1,500 lines). The coverage test still passes.
