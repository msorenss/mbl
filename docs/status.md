# Who does what right now

Several sessions work on MBL at the same time, on different machines. This page is the shared state, so that a session that was offline can catch up without having received any message. Open work is in [backlog.md](backlog.md), what each version holds in [CHANGELOG.md](../CHANGELOG.md).

This repository is public. Write only the state of the work here: no names of people, places or networks, no addresses, and nothing about anyone's library or cameras.

_Last changed: 2026-12-31, by Server._

## State

| | |
|---|---|
| Latest release | `v3.6.1` (2026-12-30) |
| Next version | `3.6.2`: storage nodes, transcoding on them and linked servers are on `main`; Tailscale is being tested; not released |
| Next free migration | `0077` |
| Next free ADR, routes, MCP tools | see the folders; no numbers are reserved |
| Locked | the karaoke and lyrics API as of `v3.6.1`: add fields, do not change or remove any, because the apps are being built on it |

## Who does what

| Session | Owns | Doing now | Branch |
|---|---|---|---|
| Server | server, web, releases of this repository; keeps this page | e-mail: setting it up, reset links, clearer errors; tried with a real account. Next: Tailscale and Funnel for real | `fix/email`, pull request |
| Android | the apps for phone, TV and Quest (MBL-Android) | the apps' part of 3.6.1: one karaoke button at a time, new texts, `placedMs` | local in MBL-Android |
| Pi A | trials and parts for the Raspberry Pi with an NPU | nothing in progress | none |
| Pi B | trials and parts for the second Raspberry Pi | nothing in progress | none |

## Rules

1. Read this page from `origin/main` before starting (`git fetch`, then `git show origin/main:docs/status.md`).
2. Only Server changes it on `main`. Others tell Server what they start and finish, or change their own row in their own pull request.
3. A migration number is taken when it stands here, not when the file is written. Ask Server for one.
4. Two sessions never change the same files at the same time. Say which area you take.
5. Messages are for questions and for what is urgent. What others must know later goes here.
6. A branch being ready is not a yes to push, merge, tag or try something on a user's machine. That is the user's decision.

## Before a pull request

Quick checks first, so that a small fault does not cost a second full run:

1. `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo xtask openapi-check`, `tokens --check`, `plugin-schema`, `mcp-parity`; in `web/`: `npx tsc -b`, `npx biome check .`, `node scripts/design-export.mjs --check` (new texts change `design/`).
2. Then the full test suite and the web tests.

## Before a merge that is to be released, and before a tag

New security advisories can stop a commit that was green the day before; `v3.6.1` was stopped by one. If the pull request's checks are more than a few hours old, run its `lint` job again. It holds `cargo-deny`, which reads the advisories of that moment. `release.yml` needs green CI on the exact commit on `main`.
