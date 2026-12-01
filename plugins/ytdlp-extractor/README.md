# yt-dlp extractor (MBL plugin)

An **external** MBL plugin that turns YouTube video pages into streams MBL can play,
using [yt-dlp](https://github.com/yt-dlp/yt-dlp). With it, the official YouTube
episodes that **Official YouTube channels** finds get a **Play** button in
WebTV → By series instead of "Open on the site".

MBL never downloads or starts yt-dlp. You build and run this container yourself.

## What it does

- Answers `online.resolve` for YouTube video addresses only (`youtube.com/watch`,
  `youtu.be`, shorts). Its manifest declares
  `extracts = ["www.youtube.com", "m.youtube.com", "youtube.com", "youtu.be"]`, so MBL
  asks it for any YouTube link, whichever provider found the link.
- Gives up to three streams: HLS with picture and sound when YouTube offers it
  (H.264 first, at most **Highest picture height**, 1080 by default), then an MP4
  with picture and sound. MBL verifies each before playing; HLS is relayed through
  MBL, so it also plays away from home.
- In December 2026 YouTube only gives yt-dlp's default clients a **360p MP4** with
  sound; higher qualities come as separate video and audio, which MBL cannot
  combine yet. The MP4 is played straight from YouTube by your browser and is tied
  to the address that fetched it, so it plays at home but probably not away.
- Never downloads videos, keeps answers for 30 minutes, runs at most two
  extractions at a time and needs the token on every call.

YouTube refuses some stream addresses (HTTP 403), more often after many
requests from one address, unless the request carries a PO token. The compose
file therefore also runs `bgutil-ytdlp-pot-provider` (container `mbl-ytdlp-pot`,
not reachable from outside), which makes PO tokens for yt-dlp. The extractor
checks each address before handing it to MBL and tries other YouTube clients;
episodes that still fail show an error instead of a broken player.

YouTube's stream addresses are tied to the address that asked for them. Run the
container on the same machine (or network) as MBL.

## Install

```bash
cd plugins/ytdlp-extractor
echo "MBL_PLUGIN_TOKEN=$(openssl rand -hex 32)" > .env
docker compose up -d --build
```

Then in MBL: **Administration → Plugins → Add external plugin**

- Manifest: the contents of `mbl-plugin.toml`
- Base URL: `http://127.0.0.1:8790`
- Token: the value in `.env`

Approve it. YouTube links found by any provider now show **Play**.

Update yt-dlp now and then, because YouTube changes often:
`docker compose build --pull && docker compose up -d`.

## Develop

`python3 -m unittest test_server` runs the tests with a stand-in for yt-dlp.

Respect the terms of the sites you use it with; it is meant for broadcasters' own
free uploads.
