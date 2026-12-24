# MBL's plugins

Each folder is one plugin. A merge to `main` that touches `plugins/` publishes the WASM plugins
to <https://msorenss.github.io/mbl/plugins/manifest.json> (`build-repository.py`, run by the
Pages workflow), apart from MBL's releases. How to write one: the handbook's
[Writing plugins](../docs/book/src/plugins.md).

Raise `version` in `mbl-plugin.toml` for every change, and set `min_mbl` when the plugin needs
something new in MBL. The five newest versions stay in the repository, so an older MBL still
finds one it can run.

## YouTube's programs

`ytdlp-extractor/programs.json` lists the yt-dlp, Python and Deno that MBL downloads when YouTube
is turned on. The Pages workflow publishes it as `youtube-programs.json` with its signature, and
servers offer the update within a day. When yt-dlp has a new release:

```bash
plugins/update-programs.py
```

Try it on a server built from the branch before it is merged. A change to `server.py` itself needs
a new MBL, since it is compiled in.

## SearXNG's programs

`searxng/` is not a plugin: it is what MBL needs to run [SearXNG](https://github.com/searxng/searxng)
itself. `programs.json` lists SearXNG, its Python packages and Python, and is published as
`searxng-programs.json` like YouTube's list. For a newer SearXNG:

```bash
plugins/update-searxng.py
```

Try it on a server built from the branch before it is merged. SearXNG has no releases, so the list
takes its newest commit. `serve.py` and `settings.yml` are compiled into MBL. SearXNG is under
AGPL-3.0, like MBL, and is used unchanged.

## Signing

`signing.pub` is the public key MBL is built with (made 2026-12-22, ID D7769D64A1A9E687). MBL
refuses its own repository unless it is signed with that key.

Making a key (keep a copy of the secret file somewhere safe, never in the repository):

```bash
minisign -G -W -f -p plugins/signing.pub -s ~/mbl-plugin-signing.key
```

```bash
gh secret set MINISIGN_SECRET_KEY < ~/mbl-plugin-signing.key
```

Set the secret **before** `signing.pub` reaches `main`: the publishing job stops without it.
Without the secret key no plugin can be updated until a new MBL release carries a new public key.
