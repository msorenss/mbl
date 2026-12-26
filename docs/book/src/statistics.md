# Statistics

**Statistics** in the menu shows what has been played:

- totals: plays, time watched, titles and people;
- plays per day, by time of day and by day of the week;
- the most watched titles (a series counts its episodes together, music its artist) and, for admins, the most active people;
- devices (browser and system, a Jellyfin app's device name, `MCP` for agents), the playback method (direct play, direct stream, transcode) with the reasons for converting, and whether people watched at home or over the internet;
- the latest plays.

What is played in WebTV (YouTube too) counts as well, and is listed with the site it came from. MBL keeps the title and the site, not the address. WebTV plays from before version 2.13.1 were not kept, so they are missing.

Choose the last 7, 30, 90 or 365 days. Admins see everyone or pick one person; everyone else sees only their own plays.

A play is counted once it has really started and is written when it stops. **Played** is the time it was actually playing (from the player's progress reports), not how long the player was open. Plays from before version 2.3.0 have no device or played time, and history imported from Plex or Jellyfin is not counted.

The same numbers are in `GET /api/v1/stats?days=&userId=&utcOffsetMinutes=` and the MCP tool `get_statistics`.
