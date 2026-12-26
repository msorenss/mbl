# Official YouTube channels (MBL plugin)

Finds full episodes that broadcasters upload to their own YouTube channels and lists
them in WebTV → By series. By itself this plugin only finds them, and each episode opens on
YouTube ("Plays on YouTube"). With YouTube turned on in MBL (**Administration → Plugins → Enable
YouTube**) or the [yt-dlp extractor](../ytdlp-extractor/README.md) they play in MBL.

Trusted channels: a built-in list (KBS WORLD TV, KBS Drama, MBC DRAMA, MBCentertainment,
JTBC Drama, ABS-CBN Entertainment), any channel IDs you add under **Extra channel IDs**,
and, unless you turn it off, channels YouTube marks as verified. Uploads from other
channels are ignored.

The plugin reads YouTube's public search, playlist and video pages (the data YouTube
embeds in the HTML; no JavaScript runs). It sends YouTube's "reject all" consent cookie
and no account data. It only calls `www.youtube.com`.

Long playlists: YouTube's page holds the first 100 videos. From 0.2.0 the plugin asks
YouTube's own page API (`youtubei/v1/browse`, the request the page itself makes) for the
continuation pages, up to 15 more, so every episode of a long playlist is found.

Build: `plugins/package.sh youtube-official` (needs the `wasm32-unknown-unknown` target).
