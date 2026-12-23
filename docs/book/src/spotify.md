# Playlists from Spotify

MBL can read your own playlists and liked songs on Spotify, compare them with the music it has,
and make an MBL **playlist** or a **karaoke list** of the songs that are there. It also shows
which songs MBL lacks.

The sound always comes from MBL. Spotify's rules do not let other programs show lyrics, run
karaoke or draw a visualiser over Spotify's music, so MBL does not play it. With your own copy of
a song everything works: lyrics, karaoke, visualiser and radio.

## Set it up (an administrator, once)

1. Open MBL over **https**. Spotify only sends people back to an https address (or to
   `http://127.0.0.1:<port>` on the server itself). See [HTTPS, TLS & Certificates](tls-certificates.md).
2. In MBL, open **Server settings → Integrations → Spotify** and copy the **Redirect URI**.
3. On [Spotify's developer page](https://developer.spotify.com/dashboard), create an app: any name
   without "Spotify" in it, **Web API**, and the redirect URI from step 2. The app's owner needs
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
   videos from the song book, is found in **WebTV → Karaoke**, and can be put in a karaoke room's
   queue (at most 200 songs).

Songs are recognised by title, artist and length. Remasters and guest singers are looked past;
a live recording, a remix or a clearly different length counts as another version and is only
taken when you tick **Also use other versions**. The list is a copy: songs you add on Spotify
later do not follow, so make a new one.

## Good to know

- Spotify shows apps the songs only of playlists you made (or share in). For someone else's
  playlist, copy its songs to one of your own in Spotify first.
- The connection lasts six months; then Spotify asks you to approve it again.
- MBL stores only the sign-in and your Spotify name. Playlists and songs are kept in memory for
  five minutes, are not sent to any other service and are not given to the AI assistant.
  **Disconnect** deletes the sign-in at once; the lists you made in MBL stay. You can also remove
  the app under your account on spotify.com.
- Managed (child) profiles cannot connect Spotify.

| What you see | What to do |
|---|---|
| Spotify refused this account | The app's owner adds you under **User Management** (step 4) |
| Spotify says *INVALID_CLIENT: Invalid redirect URI* | The redirect URI in the app differs from the one MBL shows |
| Open MBL at this address to connect | MBL has a public address; connect from there |
| Too many requests | Spotify limits how often an app may ask; wait and try again |
