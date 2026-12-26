# Libraries and scanning

A library is a name, a kind and one or more folders. The kinds are movies, TV shows,
music, audiobooks, books and comics, photos, and home videos. Create one under **Libraries → Add library**; the
folder picker browses the server's file system. The MBL service needs read access to the folders (see
[Troubleshooting](troubleshooting.md#4-library-folder-access--permissions-path-is-not-readable)).

> **Photos and home videos:** the list in the web app does not have these two kinds yet, and **Other / Mixed** there is
> refused by the server. Until that is mended, create such a library with the REST API: `POST /api/v1/libraries` with
> `{"name": "Photos", "kind": "photo", "paths": ["/srv/photos"]}` (or `"homevideo"`), signed in as an administrator.

## Scanning

A scan walks the folders, probes new and changed files with ffprobe and writes
them to the library. Unchanged files are not probed again; renamed files keep
their title and watch history, and files that disappear are marked missing
instead of being removed. When a library folder cannot be read at all, nothing
in it is marked missing.

**Server settings → Libraries & metadata → Library scanning & automation**:

- **Scan when changes are detected** watches the folders and scans the changed folder
  shortly after a change.
- **Periodic auto-scan interval**: every 15 minutes, 30 minutes, 1, 6 or 24 hours, or off.
- **Automatically query metadata for items without metadata** looks titles without metadata up in TMDB or
  MusicBrainz after each scan.

The library page shows **Last scanned** and the progress of a running scan,
and **Refresh TMDB** fetches metadata and artwork again. After a scan, background
jobs prepare seek previews, extract subtitles and detect intros and credits;
they step aside while someone is watching.

## Naming TV shows

Episodes are found from names like `Show Name/Season 1/Show.Name.S01E02.mkv`,
`Show Name - 1x02 - Title.mkv` or a dated `Show.2024.05.01.mkv`. Release tags
in file names (resolution, source, codec, group, and quality names such as
`WEBDL-1080p`, `Bluray-2160p` or `HDTV-720p`) are not part of the title. A file
with several episodes (`S01E05E06` or `S01E05-E06`) becomes one entry per
episode that shares the file.

## One show across folders

The same show in different folders, or in several library folders, is one show
in MBL. Shows are matched:

- by their TMDB id once metadata has been fetched,
- by name, with case, punctuation and spaces ignored (`Rings of Power`,
  `rings.of.power`), together with the year when both have one,
- by the name the scanner first saw, so a show that TMDB renamed (for example
  to its full title) still collects new episodes.

Duplicates already in a library, for example from an earlier version, are
merged after the next scan or metadata match: seasons, episodes, files and
watch history move to the oldest show, and an episode that exists in both keeps
both files as versions.

## Metadata and age ratings

Films and shows are matched against TMDB (an API key under **Server
settings**). Fields an administrator edited under **Edit metadata** are locked
and never overwritten.

**Server settings → Libraries & metadata → Metadata language** chooses the language of titles, plots
and episode names (English by default). Text nobody translated on TMDB comes in
English instead of staying empty. Logos and trailers in that language come
first. After changing it, press **Refresh TMDB** on each library.

From TMDB MBL also takes keywords (shown as tags), every studio and network,
production countries, the status (`Released`, `Ended`, `Returning Series`), the
original language, a trailer (YouTube or Vimeo, shown as **Trailer** on the
title page), the collection a film belongs to (kept as an automatic collection
that refreshes update) and, for episodes, guest stars, director and writers.
**Edit metadata** can change tags and the trailer link; edited values are
locked like other fields.

### Local trailers

A trailer file next to a film plays in MBL's own player with **▶ Trailer** on
the film's page. MBL finds it as `<film file name>-trailer.<ext>` (for example
`Heat (1995)-trailer.mkv` next to `Heat (1995).mkv`), as `trailer.<ext>` in the
film's folder, or in a `Trailers` folder inside it. When a folder holds several
films, a bare `trailer.<ext>` is left alone because MBL cannot tell whose it is.
Other extras with the same naming (`-featurette`, `-behindthescenes`,
`-deleted`, `-interview`, `-scene`, `-short`, or folders such as `Featurettes`)
are kept with their film too and are listed under **Extras** on the film's page,
grouped as trailers, featurettes, behind the scenes, deleted scenes, interviews,
scenes, shorts and other extras; each plays in MBL's player. Extras are not titles
of their own: they are not listed in the library or in Continue Watching.

### Editions

Several files of the same film (a theatrical cut and a director's cut, say) are
versions of one title. Name each with `{edition-<name>}`, for example
`Blade Runner (1982) {edition-Final Cut}.mkv`. The version picker on the film's
page shows the edition name before the resolution, and a film with only one,
named edition shows it under the title.

### Theme songs and backdrop videos

MBL reads the layout Kodi, Jellyfin and Plex use, in film and series folders:

- `theme.mp3` (or `.flac`, `.m4a`, `.ogg`, `.opus` …) next to the film or in the series' folder, and any audio file in a `theme-music/` folder there, is a **theme song**;
- video files in a `backdrops/` folder are **backdrop videos**.

The title page then shows **Play theme song** and **Play backdrop video**. Turned on, the theme song fades in quietly when the page opens, and a backdrop video replaces the backdrop picture (muted, looping). Each choice is kept in the browser, and nothing plays while you watch something. Jellyfin apps get them as theme songs and theme videos.

### Episode order

Some series are numbered differently on disc, on streaming services or by fans (anime is often numbered 1–500 straight through). **Edit metadata → Episode order** on a series (admins) chooses how your files are read:

- **As aired** – TMDB's seasons (the default);
- **Absolute numbering** – season 1 holds every episode in order, so `S01E140` is the 140th episode;
- **DVD order** – TMDB's DVD order when it has one;
- any other order TMDB lists for the series (digital, story arc, production …), with its number of seasons and episodes.

Your files keep their names and numbers; the order only says which episode each number means, so titles, descriptions and pictures come from the right ones. Saving matches the series' episodes again. Without a TMDB key only *As aired* is offered. `GET`/`PUT /api/v1/items/{id}/episode-order`.

### Anime metadata from AniList

**Libraries → Edit → Anime metadata from AniList** makes MBL look up each film and series on [AniList](https://anilist.co) (no key needed) by its title and year. It fills in what TMDB left empty (title, original title, description, year, genres, poster, banner) and adds AniList's score next to the other ratings. A title is only used when it matches exactly and the year is at most one off; the AniList id is kept, and an NFO with `<uniqueid type="anilist">` names it directly. AniDB is not used: its API needs a registered client and bans addresses that ask too often.

### Series data from TVmaze

**Libraries → Edit → Series data from TVmaze** fills in what TMDB and your NFO files left empty for series and episodes (titles, descriptions, dates, genres, network, pictures) and adds TVmaze's score, which links to the series there. No key is needed, so it also works without TMDB. It is off until you turn it on, as it sends your series' titles, or their TheTVDB and IMDb ids, to [TVmaze](https://www.tvmaze.com). The texts are in English.

A series is found by its id, else by exactly the same title with the year at most one off; without a year only when there is just one with that title. An episode's data is left out when TMDB and TVmaze disagree about its date, as they then count the episodes differently. A library set to use only its NFO files looks nothing up. TVmaze's data is licensed [CC BY-SA](https://creativecommons.org/licenses/by-sa/4.0/).

### Local NFO files

Kodi, Jellyfin, Emby and tinyMediaManager write `.nfo` files next to the media.
MBL reads them and their values win over TMDB field by field; TMDB fills the
rest. Where MBL looks:

| Title | File |
|---|---|
| Film | `<file name>.nfo` or `movie.nfo` in the film's folder |
| Show | `tvshow.nfo` in the show folder (or one or two levels above an episode) |
| Season | `season.nfo` in the season folder |
| Episode | `<file name>.nfo` (`<episodedetails>`); a file holding several episodes has one block per episode, matched on `<season>` and `<episode>` |

MBL reads the title, original title, plot, tagline, year and dates, age rating
(`<mpaa>`, `<certification>`), the main `<rating>` and every source in
`<ratings>` (IMDb, TMDB, Rotten Tomatoes, Metacritic, Trakt, …), genres, tags,
every studio, countries, the collection (`<set>`), a trailer (`http(s)` links,
and Kodi's YouTube plugin links as YouTube links), cast and crew, the IDs in
`<uniqueid>`, and poster and fanart addresses (only `https`). With
`<lockdata>true</lockdata>` every field the file sets is locked, as if an
administrator had edited it. An `.nfo` that is only an IMDb or TMDB link gives
the title's ID. Files larger than 1 MiB are skipped, and entities and DTDs in
the XML are never expanded.

Each library chooses how its NFO files are used (**Libraries → Edit → Local NFO
files**): *Use them first* (the default), *Use only them*, which never asks
TMDB (for people who keep their metadata in tinyMediaManager or Kodi), or
*Ignore them*. Changing it refreshes the library's metadata. When a scan finds
an `.nfo` newer than a title's metadata, that title is matched again. MBL does
not write NFO files.

Each film and show gets an **age rating**, which is what the age limits on
profiles check. It comes from the NFO's `<mpaa>` or `<certification>` (Kodi
writes for example `Rated R` or `US:R / SE:15`) or from TMDB. **Server
settings → Age-rating country** chooses whose rating is used (the United
States by default); when that country has none, the US rating is used.
Seasons and episodes get their show's rating unless an administrator set their
own. US, Swedish (`Btl`, `7`, `11`, `15`), German (`FSK 0`–`FSK 18`), British
(`U`, `PG`, `12A`, `15`, `18`) and plain age numbers are understood; other labels
count as roughly "12".

### Ratings from IMDb, Rotten Tomatoes and others

Title pages show ratings from the sources in a title's NFO and, with a free
[MDBList](https://mdblist.com) API key (**Server settings → Libraries & metadata → Ratings**), from
IMDb, Rotten Tomatoes (critics and audience), Metacritic, Letterboxd, Trakt and
TMDB. Each rating links to the source's page. MBL asks MDBList for films and
shows by their IMDb or TMDB id only (never by name), up to 200 titles per
request, in the background once an hour: new titles first, then again daily
while a title is less than 60 days old, monthly in its first year and every 90
days after that. **Requests per day** (900 by default; a free key allows about
1,000) keeps MBL within the key's limit, and when MDBList says the day's limit is
used up, fetching pauses until MDBList resets it. **Shown on title pages**
chooses which sources appear and in which order. The key is never shown again
after saving. MBL does not use Rotten Tomatoes' or IMDb's logos, only their
names.

Rating plugins (for example **OMDb ratings** from the plugin catalogue) are
asked on the same schedule; their ratings are kept apart from MDBList's.

**IMDb ratings for episodes** (same page) is off by default. When on, MBL reads
IMDb's public datasets once a week (about 60 MB, read and dropped, nothing
kept), finds the episodes of your shows that have an IMDb id, and stores each
episode's IMDb rating and votes; episode rows show **IMDb 8.6**. IMDb allows
the datasets for personal, non-commercial use only.

### Your own ratings

Under the title on a film, show, season or episode page, **Your rating** sets
your own rating in half stars (1–10); **Remove** clears it. Ratings are
private to each user and profile. Libraries can be sorted by **My rating**
(titles you have not rated come last), and the API filters with
`minMyRating`. Assistants and other MCP clients see your rating through
`get_item` and can sort by it.

### Trakt

Your own ratings can sync with [Trakt](https://trakt.tv) both ways:

1. An administrator creates an app on trakt.tv (**Settings → Your API Apps →
   New application**, redirect URI `urn:ietf:wg:oauth:2.0:oob`) and enters its
   client ID and secret under **Server settings → Users & sign-in → Trakt**. The secret is never
   shown again.
2. Each person opens **Account → Ratings & history → Trakt → Connect Trakt**, opens the link and
   enters the code shown. Managed profiles cannot connect.

MBL then syncs every hour (**Sync now** does it at once): films and shows by
their TMDB or IMDb id, and episodes by their show and number. When both sides
differ, the newer rating wins; a rating removed in MBL is removed on Trakt;
titles that are not in your library are left alone on Trakt. Season ratings
stay in MBL. Tokens are stored on the server and renewed before they run out;
**Disconnect** revokes them. Trakt allows one write a second, and free Trakt
accounts have limits on some features (Trakt VIP raises them).

Watch history syncs too, unless you untick **Also sync watch history**:
watched films and episodes go both ways, a title unwatched on one side is
unwatched on the other, and a place to resume saved on Trakt (from another
app) becomes your place in MBL. **Scrobble while playing** tells Trakt what you
play as you play it (start, pause and stop; stopping after 80 % counts as
watched).

### TMDB account

**Account → Ratings & history → TMDB → Connect TMDB** (needs the server's TMDB key): approve MBL on
themoviedb.org in the tab that opens, then press **I approved it**. Your own
ratings of films, shows and episodes then stay the same in MBL and on TMDB,
every hour or with **Sync now**: a change on either side wins over the value
both had last time, and a removal is removed on the other side. TMDB rates in
whole points, so half stars are rounded. **Disconnect** ends the session on
TMDB.

### MDBList account

**Account → Ratings & history → MDBList** takes your own MDBList API key (not the server's) and
sends your ratings and watch history there every hour, and scrobbles while you
play. Each can be turned off. MBL only sends: it does not read your MDBList
lists or ratings back.

Titles matched before 1.5.0 have no age rating yet. Press **Refresh TMDB** on
each library once so profiles with an age limit see the right titles.

## Artwork

Posters and backdrops come from TMDB (films and shows) or MusicBrainz and the
Cover Art Archive (music). Images next to the media come first:

| Image | File |
|---|---|
| Poster | `poster`, `folder`, `cover` or `<file name>-poster` in the film's or show's folder |
| Backdrop | `fanart`, `backdrop`, `background` or `<file name>-fanart` |
| Title logo | `clearlogo` or `logo` (shown instead of the title text on the title page) |
| Banner | `banner` |
| Landscape | `landscape` or `thumb` |
| Season poster | `season01-poster` (`season-specials-poster` for specials) in the show folder, `poster` or `folder` in the season folder, then `season-all-poster` |
| Episode still | `<file name>-thumb`, then an image with the episode file's own name |

Each may be `.jpg`, `.jpeg`, `.png` or `.webp`. An image that is a link pointing
outside its folder is skipped. An episode without its own artwork uses its season's
or show's. A title with no artwork at all shows a picture from the video. An
administrator can choose another image under **Edit metadata → Artwork**.

Photos of the cast come from TMDB. MBL fetches each one once, at a smaller size,
and serves it from its own cache (`GET /api/v1/people/{id}/photo`), so apps and
browsers do not contact TMDB and only people who can see the title get the
photo.

## Missing episodes and films

With a TMDB API key, a season page lists aired episodes the library lacks as
grey **Missing** rows among the others (title, air date and overview from TMDB),
and a show page shows how many episodes each season lacks and wholly missing
seasons as grey rows. Specials and episodes that have not aired yet are left
out. TMDB's answers are kept for 12 hours.

**Check for missing episodes** on a show page and **What's missing?** on a
library page compare with TMDB, see
[Music, Photos & Media Breadth](media-breadth.md#missing-episodes-movies-and-storage).

## Collections and playlists

**Collections** (made by admins, seen by everyone who may see their titles) and
**playlists** (your own, optionally shared) are under **Collections & playlists**.
**▶ Play all** plays a list in its order and goes on through it; **Add all to queue**
and **+ Queue** on a row add to what is playing. Shows, seasons and albums in a list
are links only, not queued. The owner of a playlist, and admins for collections,
change the order with the **↑**/**↓** arrows once every item is loaded. Titles a
viewer may not see (another library or a higher age rating) are not shown to them
and keep their place when they reorder the rest.

## Deleting media to free space

An administrator can delete a film, a show, a season or an episode from disk with
**Delete…** on its page. MBL first shows what would go: the number of files and
how much space they take, the files themselves and any folders removed whole,
and how many entries leave the library. Nothing is deleted until you press
**Delete**, and it cannot be undone.

- When every media file in the title's folder belongs to what you delete (a film
  in its own folder, a whole season or show), the whole folder goes, with its NFO
  files, artwork and subtitles.
- Otherwise only the media files go, with their downloaded subtitles and their own
  `<name>.nfo` and `<name>-thumb.jpg` and the like. Files of other titles in the
  folder stay.
- Folders left empty are removed, never the library folder itself. A season or
  show with nothing left leaves the library too.
- Only files inside the library's folders are touched; links are removed but not
  followed. Titles on a storage node and DVR recordings (deleted under Live TV)
  cannot be deleted here.

When Radarr or Sonarr has the title (matched by TMDB or TVDB id), the dialog
offers to stop monitoring it there too: the film, the whole show, only that season
or only that episode. If the service does not answer, nothing is deleted. A title
the service does not know is deleted as usual; stop monitoring it there yourself
if another download service manages it.
