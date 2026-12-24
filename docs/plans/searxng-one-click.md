# SearXNG with one click, without Docker

**Status:** built 2026-12-24 on branch `feat/searxng-one-click` for MBL 3.0.

WebTV's web search is best with SearXNG, which until now meant Docker and commands to copy. The
goal is the same as for YouTube ([plan](youtube-one-click.md)): one button, on Linux and Windows.
Off until an administrator turns it on. The container stays supported.

## What was checked (2026-12-24)

| Question | Answer |
|---|---|
| Does SearXNG run on Windows? | It is not supported by its makers, but it does. Only `searx/valkeydb.py` imports something Windows lacks (`pwd`, for a message about a database MBL does not use); the start script gives it an empty one. SearXNG itself is unchanged. |
| Its packages | 36 packages, all as ready-made wheels for the three kinds of computer: 24 MB on Windows, 37–38 MB on Linux. Nothing is compiled, and pip is not needed: a wheel is a zip file. |
| A web server | Werkzeug comes with Flask. It serves one household's searches on this computer only. |
| Time and memory on a Windows PC | Starts in 3 s, about 100 MB of memory, 122–188 results in 0.8–1.4 s. |
| Licence | AGPL-3.0, like MBL's. MBL downloads it from its makers and runs it unchanged. |

## How it works

- **Three folders** in `<data>/searxng/`, each named by its checksum: Python, SearXNG, packages.
- **`plugins/searxng/serve.py`** starts it. Only `/search` and `/healthz` answer, and only when the
  address begins with a secret that is new at every start, so web pages and other programs on the
  computer cannot use it.
- **The rest is YouTube's way:** started again when it stops, ended with MBL, limited rights in
  MBL's Windows service (the two are shut out of each other's folders), a signed list (`searxng-programs.json`) for updates. The common parts are
  `addons/local_programs.rs` and `addons/local_process.rs`.
- **WebTV's search** puts its address in the place of `searxngUrl` while it runs
  (`OwnSearxng::over`), unless another provider is chosen.

## Limits

- Python is downloaded once for YouTube and once for SearXNG. Sharing it would tie the two
  together when one is updated or removed.
- GitHub makes SearXNG's archive on request. If GitHub changes how it packs them, the checksum no
  longer matches and the download is refused until the list is updated.

No migration: the state is the setting `searxng_managed` and `<data>/searxng/current.json`.
