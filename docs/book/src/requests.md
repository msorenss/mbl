# Requests, Radarr, Sonarr & Lidarr

**Requests** lets anyone ask for a film, show, artist or album. Search TMDB
(films and shows) or Lidarr (music), pick the result and send the request.
Administrators see all requests and can approve them, mark them available or
turn them down.

## Connecting Radarr, Sonarr and Lidarr

Under **Administration → Server settings → Integrations**, administrators enter the address and API key of Radarr
(films), Sonarr (shows) and Lidarr (music), with the quality profile, root
folder and, for Lidarr, the metadata profile. **Test** checks the connection.

When a request is approved, MBL adds the title to the matching service. If that
fails, the request keeps its status and the reason is shown; **Send to Radarr**
(or Sonarr/Lidarr) tries again. An album is added with its artist set to
monitor nothing else. Requests are marked available when the title shows up in
a library (music by artist and album name).

Administrators also get an **Open in Radarr** (or Sonarr) button on title pages
and requests, which opens the title in that service.

## Storage check

**Storage check** (Server settings → Integrations) counts the library files and how many
are hardlinked elsewhere, for example from a download folder. Deleting a
hardlinked file from a library frees no space until the other link is removed.
