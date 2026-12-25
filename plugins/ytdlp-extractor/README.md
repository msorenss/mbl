# yt-dlp extractor (MBL plugin)

An **external** MBL plugin that turns YouTube video pages into streams MBL can play,
using [yt-dlp](https://github.com/yt-dlp/yt-dlp). With it, the official YouTube
episodes that **Official YouTube channels** finds get a **Play** button in
WebTV → By series instead of "Open on the site".

There are two ways to run it:

- **In MBL, without Docker:** **Administration → Plugins → Enable YouTube**. MBL downloads
  yt-dlp, Python and Deno (the versions in `programs.json`) and runs `server.py` itself.
- **In this container**, which you build and run yourself, as below. It is more shut in and has
  the source of PO tokens; the way in MBL has none.

## What it does

- Answers `online.resolve` for YouTube video addresses only (`youtube.com/watch`,
  `youtu.be`, shorts). Its manifest declares
  `extracts = ["www.youtube.com", "m.youtube.com", "youtube.com", "youtu.be"]`, so MBL
  asks it for any YouTube link, whichever provider found the link.
- Gives up to three streams, at most **Highest picture height** (1080 by default):
  1. With MBL 1.6.0 or later, YouTube's best **H.264 video with its AAC audio** as
     separate streams. MBL fetches them piece by piece, combines them without
     re-encoding and relays the result, so 720p and 1080p play, also away from home.
  2. HLS with picture and sound when YouTube offers it (H.264 first), also relayed.
  3. The **360p MP4** with picture and sound. Your browser plays it straight from
     YouTube; it is tied to the address that fetched it, so it plays at home but
     probably not away.

  MBL verifies each before playing. MBL 1.5.0 gets only the last two.
- For music videos, says which parts are not music (a scene, speech), so MBL 2.13 and
  later can skip them. They come from [SponsorBlock](https://sponsor.ajay.app/)
  (data licensed CC BY-NC-SA 4.0), which gets the first four characters of the video
  id's hash, not the video. Turn it off with the plugin setting **Skip parts without music**.
- Searches YouTube by words for MBL's karaoke search (MBL 3.1 and later, plugin 0.6.0): it reads
  YouTube's list of results only.
- Never downloads videos, keeps answers for 30 minutes, runs at most two
  extractions at a time and needs the token on every call.

YouTube refuses some stream addresses (HTTP 403), more often after many
requests from one address, unless the request carries a PO token. The compose
file therefore also runs `bgutil-ytdlp-pot-provider` (container `mbl-ytdlp-pot`,
not reachable from outside), which makes PO tokens for yt-dlp. The extractor
fetches a piece of each stream before handing it to MBL (waiting up to five
seconds, since YouTube refuses new addresses at first), tries other YouTube
clients, and starts with the one that worked last (for an hour; the container's
log says which: `YouTube client in use: web_embedded`);
episodes that still fail show an error instead of a broken player.

### When YouTube asks for a sign-in

(Without the container, choose the file under **Videos that need a sign-in…** in MBL instead of
step 3.)

YouTube refuses some videos without an account: those with an age limit, and any
video when it suspects a robot ("Sign in to confirm you're not a bot"). MBL says so
when it happens. You can give the plugin an account's cookies:

1. Use an account made for this, not your own: YouTube may limit or close an account
   that is used this way, and the file works like its password.
2. Sign in to YouTube in a private browser window, open
   `https://www.youtube.com/robots.txt` in the same tab, export the cookies for
   `youtube.com` as `cookies.txt` (Netscape format) with a browser extension you
   trust, then close the window so that YouTube does not renew them.
3. Save the file as `cookies/cookies.txt` next to `docker-compose.yml`. On Linux the
   container's user must be able to read it: `chmod 644 cookies/cookies.txt`.

No restart is needed. The cookies are used only for videos that ask for a sign-in,
stay in this folder and are sent to YouTube alone; MBL never sees them. When YouTube no
longer takes them, MBL says so and you export them again. Delete the file to stop using
the account. If you added the plugin before 0.5.0, get the new `docker-compose.yml` too.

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
`docker compose build --pull --no-cache && docker compose up -d`.

A new MBL does not update this container. When MBL knows a newer version of the plugin,
**Administration → Plugins** says so and gives the commands; the token and cookies are kept.

## Develop

`python3 -m unittest test_server` runs the tests with a stand-in for yt-dlp.

Respect the terms of the sites you use it with; it is meant for broadcasters' own
free uploads.
