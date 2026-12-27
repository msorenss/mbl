# Cameras from Frigate

MBL can show the cameras of a [Frigate](https://frigate.video) recorder: how it looks now, what the cameras
saw and what they recorded. MBL stands between the apps and Frigate. Apps never get Frigate's address or
password, and MBL changes nothing in Frigate.

## Setting it up

You need Frigate 0.13 or later.

1. In Frigate, make an account with the role **viewer**. MBL needs no more than that.
2. In MBL, open **Cameras** in the menu and press **Connect Frigate**, or go to **Server settings → Integrations → Cameras (Frigate)**.
3. Enter Frigate's address, for example `http://192.168.1.10:8971`, and the account.
4. Press **Test connection**. It shows Frigate's version, the cameras and whether the live streams can be reached.
5. Choose the accounts that may see the cameras. Administrators always may.
6. Turn on **Show the cameras in MBL** and save.

**Cameras** then comes in the menu, also in TV mode, for the chosen accounts only. Administrators always have it in the web app's menu. It can be
the page MBL opens on (**Edit menu → Start page**).

### Which address

| Port | What it is |
| --- | --- |
| 8971 | Frigate with sign-in. Use this one. |
| 5000 | Frigate without sign-in. It works too: leave the user name empty. Everyone who reaches this port can change Frigate's settings, so keep it inside your network. |
| 8554 | The live streams (RTSP). MBL uses this port at the same host unless you enter another address. |

If Frigate uses HTTPS with a certificate it made itself, tick **Accept a certificate that Frigate made itself**.

## Live pictures

MBL fetches a camera's stream from Frigate's restream (go2rtc) and repackages it without re-encoding the picture, so it
costs little even on a Raspberry Pi. Everyone who watches the same camera shares one stream, and it stops
about half a minute after the last one left. A live picture is some seconds behind.

A camera has a live picture when it has a stream in Frigate's `go2rtc` settings. Without one, or when the stream cannot be
reached, MBL shows still pictures. A browser that cannot play the camera's format (often H.265) gets still pictures too; use
H.264 in the camera to avoid that.

When the live streams need a user name of their own (`rtsp` → `username` and `password` in go2rtc), enter them under
**User name for the live streams**. **Test connection** checks that the streams' address answers, not the password: open a
camera to see that it works. Apps never get the password, but while a camera is being watched, other programs on the
MBL server can see it in the list of running programs.

## Events and recordings

**Events** lists what Frigate saw, with a picture, and plays the recording when there is one. **Recordings** lists the days and
hours that have been recorded. What there is to see depends on how long Frigate keeps it. TV mode shows the cameras, the
latest events and the recordings.

The player shows what time it was, beside the position in the video and when you point at the seek bar. Frigate can leave
out times when nothing moved, so an hour may be a much shorter video: the clock then jumps, and a white mark in the seek bar shows
where. The time is in your device's time zone and can be a second or two off the clock in the camera's own picture. When Frigate
does not say when a recording was made, only the position is shown.

## Who sees what

Taking an account off the list, or signing it out, ends what it is watching. Camera pictures are not stored by MBL, and
the cameras are not offered to AI tools over MCP. Outside your home the cameras are reached like the rest of MBL, so
[remote access](remote-access.md) and strong passwords matter more with cameras on.
