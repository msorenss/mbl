# Spotify

MBL can read your own playlists and liked songs on Spotify, compare them with the music it has,
and make an MBL **playlist** or a **karaoke list** of the songs that are there. It also shows
which songs MBL lacks. With Spotify Premium, MBL is also a **remote** for what you play on Spotify.

The lists play MBL's own music. Spotify's rules do not let other programs show lyrics, run
karaoke or draw a visualiser over Spotify's music, so MBL does not play it. With your own copy of
a song everything works: lyrics, karaoke, visualiser and radio.

## Set it up (an administrator, once)

1. Open MBL over **https**. Spotify only sends people back to an https address (or to
   `http://127.0.0.1:<port>` on the server itself). See [HTTPS, TLS & Certificates](tls-certificates.md).
2. In MBL, open **Server settings → Integrations → Spotify** and copy the **Redirect URI**.
3. On [Spotify's developer page](https://developer.spotify.com/dashboard), create an app: any name
   without "Spotify" in it, **Web API** (and **Web Playback SDK** if people shall be able to play in
   the browser), and the redirect URI from step 2. The app's owner needs
   Spotify Premium.
4. In the app's **User Management**, add each person who will connect: the name and email of their
   Spotify account. Spotify allows five at most for an app like this.
5. Copy the app's **Client ID** into MBL and save. No client secret is needed.

Changing or removing the client ID disconnects everyone. If MBL's address changes, change the
redirect URI in the Spotify app too; it must be exactly the same.

## Make a list

1. Go to **Collections & playlists**, choose **Playlists** and then **From Spotify**
   (or open `/spotify`), and press **Connect Spotify**.
2. Open one of your playlists or your liked songs. Each song says whether MBL has it, has another
   version of it, or lacks it, and whether it can be sung: **Karaoke** has notes and gives points,
   **Lyrics only** has timed lyrics.
3. Press **Make a playlist** or **Make a karaoke list**. The karaoke list takes library tracks and
   videos from the song book, is found in **Karaoke → My lists**, and can be put in a karaoke room's
   queue (at most 200 songs).

Songs are recognised by title, artist and length. Remasters and guest singers are looked past;
a live recording, a remix or a clearly different length counts as another version and is only
taken when you tick **Also use other versions**. The list is a copy: songs you add on Spotify
later do not follow, so make a new one.

## Control what Spotify plays

The Spotify page shows the song that plays on your account and on which device, with previous,
play and pause, next, volume and a choice of device: any phone, computer, TV or speaker where
Spotify is open. **Play on Spotify** in one of your playlists starts it there. The page is also
linked from **Remote control**.

- It needs **Spotify Premium**. Without it the song is shown, but Spotify refuses the buttons.
- The sound goes from Spotify straight to the device, never through MBL.
- If you connected before MBL had the remote, press **Connect Spotify** once more to allow it.
- Buttons Spotify does not accept right now are greyed out. Some devices take no commands from
  other programs, and on some the volume can only be set on the device.
- The progress bar only shows; to move within a song, use Spotify.

## Play in the browser

An administrator can turn on **Let people play Spotify in the browser** under **Server settings →
Integrations → Spotify**. The Spotify page then has **Play in this browser**, which makes the
browser one more device named *MBL*. People who connected earlier press **Connect Spotify** once
more.

It is off from the start for a reason: the sound comes through Spotify's own program, which then
runs inside MBL's page and could also reach that person's sign-in to MBL. It is loaded only when
someone presses the button. Leave it off if you would rather use Spotify's app and the remote.

- It needs Spotify Premium, MBL over https and a browser that can play protected music, such as
  Chrome, Edge, Firefox or Safari.
- The music plays until you leave the page or press **Stop playing here**. It pauses when MBL
  plays something else.
- Lyrics, karaoke and the visualiser do not work with it, by Spotify's rules.

## Good to know

- Some playlists are closed to other programs, such as those Spotify makes for you. Copy the songs
  to a playlist of your own in Spotify first.
- The connection lasts six months; then Spotify asks you to approve it again.
- MBL stores only the sign-in and your Spotify name. Playlists and songs are kept in memory for
  five minutes, what plays is not kept at all, and none of it is sent to any other service or given
  to the AI assistant.
  **Disconnect** deletes the sign-in at once; the lists you made in MBL stay. You can also remove
  the app under your account on spotify.com.
- Managed (child) profiles cannot connect Spotify.

| What you see | What to do |
|---|---|
| Spotify refused this account | The app's owner adds you under **User Management** (step 4) |
| Spotify says *INVALID_CLIENT: Invalid redirect URI* | The redirect URI in the app differs from the one MBL shows |
| Open MBL at this address to connect | MBL has a public address; connect from there |
| Spotify is not open anywhere | Start Spotify on the phone, computer or speaker, then choose it in the list |
| Spotify's player could not be loaded | An ad blocker or a filter in the network stops `sdk.scdn.co` |
| Too many requests | Spotify limits how often an app may ask; wait and try again |
