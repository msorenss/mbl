# Migrating from Plex & Jellyfin

MBL can take over what you have watched, how many times, and where you stopped, from Plex or Jellyfin. You give it an exported JSON file; it does not connect to the other server.

You do not have to choose between them: MBL reads the same folder layout, so it can run beside the server you have.

The easiest way is [the account page](#import-from-the-web-account-page). The formats below are the same for the page, the REST API and the MCP tools `import_plex_history` and `import_jellyfin_history`.

## Migrating from Plex

Export your watch history from Plex as JSON in this form and send it to:

```bash
POST /api/v1/import/plex
```

Payload structure:

```json
{
  "items": [
    {
      "title": "Inception",
      "year": 2010,
      "tmdbId": 27205,
      "imdbId": "tt1375666",
      "viewCount": 3,
      "viewOffsetMs": 4500000,
      "lastViewedAt": 1700000000000
    }
  ]
}
```

- MBL matches titles by their TMDB, IMDb or TVDB id first.
- Without an id it compares the title and the year.
- Imported plays are marked as imported and are not counted in the [statistics](statistics.md).

## Migrating from Jellyfin

Jellyfin user data can be exported using the Jellyfin REST API (`/Users/{userId}/Items`):

```bash
POST /api/v1/import/jellyfin
```

Payload structure:

```json
{
  "items": [
    {
      "name": "Interstellar",
      "productionYear": 2014,
      "played": true,
      "playCount": 2,
      "playbackPositionTicks": 36000000000,
      "lastPlayedDate": "2026-10-25T14:30:00Z",
      "providerIds": {
        "Imdb": "tt0816692",
        "Tmdb": "157336"
      }
    }
  ]
}
```

Positions are in Jellyfin's ticks (10,000 ticks are 1 ms); MBL converts them.

## Import from the web account page

Open **Account & security → Ratings & history → Import watch history**. Choose Plex or Jellyfin,
then select a JSON file smaller than 1 MB containing an `items` array in the
format shown on the page. The importer matches your existing library and updates
the signed-in account's watch state. The result lists matched and unmatched titles.
If the server rejects the import, the selected file remains available for retry.
