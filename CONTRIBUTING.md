# Contributing

Thanks for helping build MBL!

- **Questions and ideas:** [Discussions](https://github.com/msorenss/mbl/discussions).
- **Something is wrong:** [report it](https://github.com/msorenss/mbl/issues/new/choose).
- **A security problem:** do not open an issue; see [SECURITY.md](SECURITY.md).

## Workflow
1. Pick something from the [issues](https://github.com/msorenss/mbl/issues) or the [backlog](docs/backlog.md). For anything larger than a small fix, ask in Discussions first, so that nobody does the same work twice.
2. Keep each change focused on one thing, in a branch of its own.
3. Run `just check` before pushing. CI runs `just ci`.
4. Open a pull request against `main`.

How to build MBL is in the [README](README.md) under *Build it yourself* and, for the web app, in [web/README.md](web/README.md).

## Commits
- Use [Conventional Commits](https://www.conventionalcommits.org/), for example `feat(scanner): find dated episodes`.
- Every commit must carry a DCO sign-off (`git commit -s`) certifying that you have the right to submit the work under the project license ([developercertificate.org](https://developercertificate.org/)).

## Code style
- Run `cargo fmt` and `cargo clippy -- -D warnings`.
- Library code has no `unwrap`/`expect`, uses `thiserror` errors, and logs with `tracing`.
- Every change needs tests.
- A change to the HTTP API also needs a new `docs/openapi.json` and new web types, see [AGENTS.md](AGENTS.md) §3.
- Never change a database migration that has been released.

## Texts
Documentation and texts in the program are in plain English. Write down only what has been tried, and say so when something has not been. A user-visible change gets a line in [CHANGELOG.md](CHANGELOG.md), and the handbook in `docs/book/src` is corrected in the same pull request.

## AI tools
MBL is AI-assisted, and you may use such tools too. You are responsible for what you send in: read it, understand it and test it.

## Architecture decisions
Larger decisions are recorded as ADRs in [docs/adr](docs/adr) using the template in [IMPLEMENTATION.md](IMPLEMENTATION.md), Appendix D.
