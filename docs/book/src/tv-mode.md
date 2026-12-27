# TV mode

MBL has a 10-foot interface for the TV: big type, one highlighted item at a time and nothing
that needs a mouse. It is part of the web app, so it works in any modern browser on or next to
a TV: Chromium on a Raspberry Pi, the browser of a smart TV or Android TV box, and the Windows
app.

## Opening it

- In a browser: go to `http://<server>:8420/tv`, or choose **TV mode** in the user menu
  (top right). Sign in first if asked; the browser remembers it.
- **Leave TV mode** at the right of the top bar goes back to the normal web app.

## Using the remote

| Key | In the menus | While playing |
|---|---|---|
| Arrows | Move to the next item in that direction | Left/right: 10 s back/forward; up/down: audio and subtitle tracks, and for music the visualiser |
| OK / Enter | Open or press the highlighted item | Pause / play |
| Back (Esc, Backspace, the remote's Back) | Previous screen | Close the player |
| Play/Pause, ⏩, ⏪ media keys | | Pause/play, forward, back |

While playing, **Up** or **Down** (or the remote's subtitle, audio or menu key) opens a list of
audio tracks (when there is more than one) and subtitles. The arrows move in it, OK chooses and
Back closes it. Use the TV's own volume buttons for volume.

The top bar has **Home**, one entry per library (photo libraries are left out), **Karaoke**,
**WebTV**, **Search** and **Settings**. Settings switches profile (a PIN is typed on on-screen digits), sets the subtitle
size and turns night mode (even sound) on or off. Search has a letter grid for remotes without a keyboard, and
looks in [karaoke and WebTV too](online-discovery.md#search-everywhere) when you press **Search**. A show's page starts the
next episode to watch; Back returns to the card you came from.

The entries follow the order chosen with **Edit menu** in the web app, and Karaoke, WebTV and Search can be
hidden there. A library has a row of ways to sort it above its titles; press one again to turn the
order around. MBL remembers it for each library.

**Karaoke** has the song book, your karaoke lists, what was sung and top lists. OK sings the
highlighted song; with **Open a room** pressed first, a karaoke room opens with it and shows its
code for the phones. While a song plays, **Up** or **Down** also lists the room, its next song,
singing for points and the voice. Karaoke lists are made on the ordinary Karaoke page or in the
apps.

**Search** on the Karaoke screen filters the song book as you type. Choose **USDB**, **Songs with
lyrics**, **YouTube** or **Everywhere** above the letters and press **Search** to look there too.
OK on a song without a video shows videos to choose from; Back returns to the results.

**Cameras** is there for accounts that may see [the home's cameras](cameras.md): OK opens a camera, or plays what it
saw. **Recordings** under the cameras has every recorded hour: choose a camera and a day, and OK on an hour plays it. OK pauses, **Left** and **Right** move ten seconds in a recording, and Back closes it.

**WebTV** searches the web: write with the letters or a keyboard and press **Search**. OK plays a
video at once; MBL looks for its stream and says so when there is none. Pages that need a sign-in
are left out, since a TV cannot open them. Before a search the screen lists what you played, and
OK goes on from where you were. Back closes the video and returns to its card. Lyrics are off to
begin with; **Up** or **Down** turns them on. Searching by series is on the ordinary WebTV page. Your last searches
and saved videos are there too; **Up** or **Down** while a video plays has **Save video**.

Samsung (Tizen) and LG (webOS) send their own code for Back; both are understood.

## A dedicated TV box: `mbl-tv`

`mbl-tv` opens TV mode full screen in Chromium, Chrome or Edge, without any browser controls. It comes with the
Windows packages and, since 3.3.0, with the Linux ones. The browser itself is not included. Without `mbl-tv`, start the
browser with `chromium --kiosk http://<server>:8420/tv`.

```bash
mbl-tv --server http://192.168.1.20:8420
```

- Without `--server` it tries `http://mbl.local:8420` and `http://127.0.0.1:8420` (for up to a
  minute, so it can start before the server at boot).
- `--browser <program>` picks the browser; `--window` opens a window instead of full screen;
  `--print-config` shows what it would start.
- The browser keeps its own profile (sign-in included) in `~/.local/state/mbl-tv/browser`, or
  the folder given with `--profile-dir`.

### Raspberry Pi without a desktop

On Raspberry Pi OS Lite there is no desktop for a browser window. `cage` is a small kiosk
compositor that shows exactly one program full screen:

```bash
sudo apt install chromium cage
```

```bash
cage -s -- mbl-tv
```

To start it at boot, turn on the unit that comes with the `mbl` package. It is off until you do, and it takes over
the screen from the text login:

```bash
sudo systemctl enable --now mbl-tv.service
```

Sign in once with a keyboard (or use **Sign in with another device** and approve it from your
phone); the sign-in is kept in the TV profile.

## Limits

- Playback is the browser's: HDR is shown as SDR and surround sound is converted where the
  browser cannot pass it through. MBL converts what the browser cannot play.
- HDMI-CEC works when the TV or the Pi turns the remote's buttons into key presses (most do
  for arrows, OK and Back).
