# MBL – Media Box Lounge

MBL is a free, open-source media server that you run yourself, on a Raspberry Pi 5, a Linux computer or a
Windows PC. Films, series, music, books and photos open in a web browser, on the TV too, and everyone at
home gets their own account. It is also made for karaoke: the TV shows the words and the notes, and phones
are the microphones.

## Where to start

1. [Install MBL](installation/index.md) and follow the [quick start](quickstart.md).
2. Add your folders under [Libraries](libraries.md). MBL reads the layout Kodi, Jellyfin and Plex use, so you
   can run it beside a server you already have.
3. Put it on the TV with [TV mode](tv-mode.md) or [Chromecast](chromecast.md).
4. For karaoke, read [Music, photos & media breadth](media-breadth.md). Phone browsers only allow the
   microphone over HTTPS, so set up [HTTPS](tls-certificates.md) as well.
5. To reach MBL from outside, use Tailscale: [Remote access](remote-access.md).

## Good to know first

- MBL is young. The first release came in October 2026, and new ones come often. Keep your own copies of
  what matters, and see [Backups](backups.md) for MBL's own.
- The web app is the way in today. Apps for Android, Android TV, Meta Quest and Windows are being tested and
  cannot be downloaded publicly yet.
- MBL is AI-assisted: much of the code and this handbook is written with the help of AI tools.

## What MBL is made of

| Program | What it does |
| --- | --- |
| `mbl-server` | The server: libraries, accounts, streaming, the web app and the APIs |
| `mbl-worker` | Optional. Lets another computer, for example a gaming PC, convert video |
| `mbl-node` | Optional. Shares a library that lives on another machine |
| `mbl-tray` | The icon in the notification area, on Windows and Linux desktops |
| `mbl-tv` | Opens [TV mode](tv-mode.md) full screen on a computer connected to the TV. Comes with the Windows and Linux packages |

## Help

- Questions and ideas: [Discussions](https://github.com/msorenss/mbl/discussions)
- Something is wrong: [Troubleshooting](troubleshooting.md), then
  [report it](https://github.com/msorenss/mbl/issues/new/choose)
- A security problem: [how to report it privately](https://github.com/msorenss/mbl/security/policy)
