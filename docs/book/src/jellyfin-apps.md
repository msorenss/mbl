# Jellyfin apps

MBL can answer the way a Jellyfin server does, so apps made for Jellyfin can use it:
Infuse, Swiftfin (iPhone, iPad, Apple TV), Findroid and Streamyfin (Android, iPhone) and
others. They sign in with an MBL account and see the same libraries, age limits and watch
state as the web app; what you watch in one shows up as resumable in the other.

Films, series, music (artists, albums, lyrics, instant mixes), photos, collections and
playlists are available. Playlists can be made and changed from the app; collections are
made in MBL's web app (an administrator can also change them from an app).

## Turning it on

The Jellyfin API is off until an administrator turns it on: **Administration → Server
settings → Integrations → Jellyfin apps → Let Jellyfin apps connect**. While it is off,
nothing answers on Jellyfin's addresses.

## Connecting an app

1. In the app, add a server and enter MBL's address, for example
   `http://192.168.1.20:8420` (or your HTTPS address). Some apps find MBL by themselves
   on the home network (UDP port 7359).
2. Sign in with your MBL username and password.

Accounts with two-step sign-in (an authenticator app or email codes) cannot type their
code in a Jellyfin app. Use the app's **Quick Connect** instead: it shows six digits;
open **Sign in a device** in MBL's web app (on a device that is already signed in) and
enter them. Administrators signing in from outside the home network always need this.

Each app's sign-in is an ordinary MBL session: you can see and end it under
**Account → Sign-in & security → Signed-in devices**.

## Playback

The app tells MBL which files it can play itself. When it can, MBL sends the file as it
is (subtitles inside the file are shown by the app). Otherwise MBL converts it as it does
for the web app and the app plays HLS; subtitles are then offered as WebVTT. Resume
points, watched marks and favourites are saved to your MBL account.

## Which apps

The Jellyfin-compatible API is new. The table says how far each app has been checked.

| App | Platforms | Checked |
|---|---|---|
| Findroid | Android | Its calls answered (read from its source code) |
| Streamyfin | Android, iPhone | Its calls answered (read from its source code) |
| Swiftfin | iPhone, iPad, Apple TV | Its viewing calls answered (read from its source code) |
| Infuse | iPhone, iPad, Apple TV, Mac | Not yet |
| Jellyfin for Kodi | Kodi | Not yet |

None of them has been tried against a real MBL server yet. If an app does not work,
the diagnostic log (**Administration → Diagnostic logs**) shows the requests it made.

## Notes

- The server reports itself as a Jellyfin server (some apps check this), with the
  Jellyfin version MBL's layer was checked against; its name ends in "(MBL)". Administration (libraries, users, plugins) stays in MBL's
  web app; Jellyfin's admin screens in an app do nothing.
- Jellyfin's web client is not part of MBL.
- Live TV, remote control of other devices and trick-play thumbnails are not offered
  through Jellyfin apps; use MBL's web app for them.
