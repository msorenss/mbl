# Quick Start Guide

Once MBL is installed and running, open your modern web browser to:

```
http://localhost:8420
```

## Step 1: Initial Administrator Account Setup

On first launch, you are greeted by the Setup Wizard:
1. Enter your preferred administrator **Username** and secure **Password**.
2. Optionally configure server display name and regional language settings.
3. Submit to initialize the cryptographic master key and create your initial admin token.

## Step 2: Creating Your First Library

1. Navigate to **Libraries** (`/libraries`) in the sidebar or press `Ctrl+K` and type `New Library`.
2. Enter a library name, e.g. `Movies` or `TV Shows`.
3. Select the library kind (`movie`, `show`, `music`, `photos`).
4. Select or enter the filesystem directory containing your media.
5. Click **Create & Scan**.

MBL immediately launches background filesystem indexing, metadata matching, and artwork fetching.

## Step 3: Client Playback

You can stream directly in your browser, or:
- **Install the web app:** on a phone or tablet, use the browser's *Add to Home screen* / *Install* to get MBL as an app.
- **Cast to a TV:** press the Cast button in the player or **Cast to TV** on a title page (see [Chromecast](chromecast.md)).
- **Subsonic clients:** Symfonium, DSub or Feishin can browse music at `http://<server-ip>:8420/rest/` with your user name and password (plain-password or "legacy" sign-in in the app); playback through them is not there yet.
- **DLNA / UPnP Players:** Turn on **DLNA for TVs** in server settings and choose libraries; smart TVs on the home network can then browse and play them.

## Next steps

- Add the TMDB API key under **Server settings** for posters and descriptions.
- Invite people from **Users** with a one-time link, or add managed profiles with a PIN and an age limit.
- Turn on the [AI assistant](assistant.md) and the [watch companion](ai-companion.md).
- Check [database maintenance](backups.md#scheduled-maintenance); it runs nightly and keeps automatic backups.
