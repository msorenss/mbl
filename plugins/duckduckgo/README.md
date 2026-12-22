# DuckDuckGo search

WebTV's DuckDuckGo search as a plugin, so that a change to DuckDuckGo's results page can be
answered without a new MBL release.

MBL has the same search built in and needs no plugin for it. While this plugin runs, MBL asks it
instead; if it breaks or is paused, MBL uses its own again. The page is read by one shared file,
`crates/mbl-service/src/addons/online/duckduckgo.rs`, built into both.

To publish a fix: change that file, raise `version` in `mbl-plugin.toml` and `Cargo.toml`, and
merge to `main`. Version 0.1.0 is the same as what MBL 2.12.0 has built in. Servers whose MBL is
built with the signing key install a newer version by themselves (`TAKEOVERS` in
`plugin_admin.rs`), unless an administrator has removed the plugin.
