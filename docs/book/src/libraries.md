# Libraries and scanning

A library is a name, a kind (movies, TV shows, music or photos) and one or more
folders. Create one under **Libraries**; the folder picker browses the server's
file system. The MBL service needs read access to the folders (see
[Troubleshooting](troubleshooting.md#4-library-folder-access--permissions-path-is-not-readable)).

## Scanning

A scan walks the folders, probes new and changed files with ffprobe and writes
them to the library. Unchanged files are not probed again; renamed files keep
their title and watch history, and files that disappear are marked missing
instead of being removed. When a library folder cannot be read at all, nothing
in it is marked missing.

**Server settings → Library scanning & automation**:

- **Scan when files change** watches the folders and scans the changed folder
  shortly after a change.
- **Periodic scan** every 15 minutes, 30 minutes, 1, 6 or 24 hours, or off.
- **Fetch missing metadata** queues a TMDB/MusicBrainz match for new titles
  without metadata after each scan.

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

## Artwork

Posters and backdrops come from TMDB (films and shows) or MusicBrainz and the
Cover Art Archive (music). An episode without its own artwork uses its season's
or show's. A title with no artwork at all shows a picture from the video. An
administrator can choose another image under **Edit metadata → Artwork**.

## Missing episodes and films

**Check for missing episodes** on a show page and **What's missing?** on a
library page compare with TMDB, see
[Music, Photos & Media Breadth](media-breadth.md#missing-episodes-movies-and-storage).
