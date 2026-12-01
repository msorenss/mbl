# Official YouTube channels (MBL plugin)

Finds full episodes that broadcasters upload to their own YouTube channels and lists
them in WebTV → By series. MBL cannot play YouTube itself, so each episode opens on
YouTube ("Plays on YouTube").

Trusted channels: a built-in list (KBS WORLD TV, KBS Drama, MBC DRAMA, MBCentertainment,
JTBC Drama, ABS-CBN Entertainment), any channel IDs you add under **Extra channel IDs**,
and, unless you turn it off, channels YouTube marks as verified. Uploads from other
channels are ignored.

The plugin reads YouTube's public search, playlist and video pages (the data YouTube
embeds in the HTML; no JavaScript runs). It sends YouTube's "reject all" consent cookie
and no account data. It only calls `www.youtube.com`.

Build: `plugins/package.sh youtube-official` (needs the `wasm32-unknown-unknown` target).
