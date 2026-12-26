# MBL's web app

The interface of MBL for browsers, phones and [TV mode](../docs/book/src/tv-mode.md): SolidJS, TypeScript, Kobalte and hls.js,
built with Vite and checked with Biome. `cargo build` puts the finished `dist` folder into the server program, so
the web app has to be built first for a release build.

## Developing

You need Node.js and [pnpm](https://pnpm.io), and an MBL server to talk to.

```sh
pnpm install
pnpm dev
```

Open <http://localhost:3000>. API calls go to the server at `http://localhost:8420`; set `MBL_API` for another
address and `MBL_DEV_PORT` for another port.

| Command | What it does |
|---|---|
| `pnpm lint` / `pnpm lint:fix` | Checks, or corrects, formatting and common mistakes |
| `pnpm test` | Runs the tests |
| `pnpm build` | Checks the types and builds to `dist` |
| `pnpm bundle:check` | Checks that the first download stays within its size budget |
| `pnpm gen:api` | Makes `src/api/schema.d.ts` from `docs/openapi.json` |
| `pnpm design:export` | Writes the texts and icons the native apps use to `design/` |

`just web-check` in the root of the repository runs lint, tests, build and the size check.

## Where things are

| Folder | Contents |
|---|---|
| `src/pages` | One file per page; `src/pages/admin` is the administration |
| `src/components` | Shared parts; `ui` has the building blocks, `player` the player |
| `src/tv` | TV mode |
| `src/i18n` | Texts and translations |
| `src/utils` | Logic without an interface, with its tests |
| `cast-receiver` | MBL's own [Google Cast receiver](../docs/cast-receiver.md) |

Every text a person can read needs a translation; a test stops texts that are missing one.
