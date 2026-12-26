# Quick Start Guide

When MBL is installed and running, open it in a web browser. On the same computer that is:

```
http://localhost:8420
```

From another device, use the server's name or address instead of `localhost`.

## 1. The setup wizard

The first visit opens a wizard with four steps:

1. **Create the administrator.** Choose a user name and a password.
2. **Add your first library.** Give it a name, choose what it contains and pick the folders on the
   server. MBL needs permission to read them; if it says that a path is not readable, see
   [Troubleshooting](troubleshooting.md#4-library-folder-access--permissions-path-is-not-readable).
3. **Metadata.** Descriptions and posters for films and series come from TMDB and need a free API key.
   You can add it later under **Administration → Server settings → Libraries & metadata**. Without one, MBL
   uses file names, embedded tags and NFO files.
4. **All set.** MBL starts the first scan. Titles appear while it works.

## 2. More libraries

Open **Libraries** and choose **Add library**. See [Libraries and scanning](libraries.md) for the
kinds, how to name files, and when MBL looks for new ones.

## 3. Watch and listen

Play in the browser, or:

- **Install the web app:** on a phone or tablet, use the browser's *Add to Home screen* / *Install* to get MBL as an app. Most browsers only offer this over [HTTPS](tls-certificates.md).
- **On the TV:** open [TV mode](tv-mode.md) in the TV's browser, or press the Cast button in the player or **Cast to TV** on a title page (see [Chromecast](chromecast.md)).
- **DLNA / UPnP players:** turn on **DLNA for TVs** under **Administration → Network & remote access → TVs & Cast** and choose libraries; smart TVs on the home network can then browse and play them.
- **Jellyfin apps:** an administrator can turn on support for them, see [Jellyfin apps](jellyfin-apps.md).
- **Subsonic clients:** Symfonium, DSub or Feishin can browse music at `http://<server-ip>:8420/rest/` with your user name and password (plain-password or "legacy" sign-in in the app); playback through them is not there yet.

## Next steps

- With a graphics card in the server, look under **Administration → Hardware & transcoding** that it passed the self-test. Before version 3.2.1 you have to press **Run self-test** there first, see [Hardware acceleration](hardware-acceleration.md).
- Invite people from **Users** with a one-time link, or add managed profiles with a PIN and an age limit.
- Set up [HTTPS](tls-certificates.md) if phones are to be microphones for karaoke.
- Turn on the [AI assistant](assistant.md) and the [watch companion](ai-companion.md), if you want them.
- Check [database maintenance](backups.md#scheduled-maintenance); it runs nightly and keeps automatic backups.
