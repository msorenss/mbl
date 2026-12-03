> **Archived 2026-12-03.** Kept as history; open items moved to [the backlog](../backlog.md).

# Plan: richer metadata (ratings, full NFO, local artwork, more TMDB fields)

Status: decided 2026-12-01 (see §7). Phase 1 shipped in 1.5.0. Phases 2–5 are done (2026-12-02/03, in 1.6.0); personal ratings and Trakt sync follow.

## 1. What exists today (audit)

| Area | Where | What it does | Gaps |
|---|---|---|---|
| Agent chain | `mbl-metadata/src/worker.rs` (`Matcher`) | Local NFO → TMDB. `MetadataBundle::or` keeps the NFO value and fills gaps from TMDB. Locked fields are never overwritten. | Only films and shows. Episodes and seasons only get TMDB data. |
| NFO | `mbl-metadata/src/nfo.rs` | Reads `<stem>.nfo`/`movie.nfo` and `tvshow.nfo` (up to two folders above an episode): title, original title, plot/outline, tagline, year/premiered, one `<rating>`, the first `<studio>`, genres, `uniqueid` (tmdb/imdb/tvdb), actors/directors/writers. | It never reads episode NFOs (`<episodedetails>`, files with several episodes) or `season.nfo`. It also ignores `<mpaa>`/`<certification>`, `<ratings>` (several sources), `<userrating>`, `<tag>`, `<set>` (collection), `<country>`, `<trailer>`, `<runtime>`, `<thumb>`/`<fanart>` URLs, every studio after the first, and Jellyfin's `<lockdata>`. Edits to an `.nfo` file do not start a new match. |
| Local artwork | `nfo::find_local_artwork` | `poster`/`folder`/`cover`, `fanart`/`backdrop`/`background`, `<stem>-poster`/`<stem>-fanart` for films and shows. Local images come before TMDB's. | Season posters (`season01-poster.jpg`, `season-specials-poster.jpg`, `poster.jpg` in the season folder) are not read, nor are episode thumbs (`<stem>-thumb.jpg`). Logo, clearlogo, banner and landscape images are not read either. |
| TMDB | `mbl-metadata/src/tmdb.rs` | `/movie/{id}?append_to_response=credits` and `/tv/{id}?…credits,external_ids`, plus seasons and episodes. It stores `vote_average` as `rating`, and the first production company or network as `studio`. | **The language is fixed at `en-US`** (`TmdbConfig::new(key, "en-US")` in `get_tmdb`). It fetches no certification (`release_dates`/`content_ratings`), keywords, videos (trailers), collection membership (only read for "What's missing?"), countries, original language, status or logos. Episodes get no guest stars or director. |
| Database | `media_items` (0001) | It has `content_rating`, `studio`, `rating`, `audience_rating`, `tmdb_id`, `tvdb_id`, `imdb_id` and `locked_fields`. Tags live in `tags(kind,name)`/`item_tags`, and only `genre` is used. | `content_rating` is only set by hand in the metadata editor. `audience_rating` is never written. There is nowhere to store ratings from several sources. |
| Editor | `mbl-service/src/metadata_edit.rs`, `MetadataEditor.tsx` | Edits and locks text fields, genres and content rating, matches on a TMDB id and chooses artwork. | It cannot edit tags, collections or ratings. |
| Title page | `web/src/pages/ItemDetail.tsx` | Shows the year, runtime, `contentRating` badge, `★ rating`, technical badges, genres, people and the tagline. | It shows one unlabelled rating, with no studio, trailer, collection or tags. |
| Docs | `docs/book/src/libraries.md` | Describes TMDB/MusicBrainz, merging and artwork choice. | NFO and local artwork are hardly described. |

### Finding: age limits do not work on automatically matched titles

`allows_content_rating` lets **titles without a rating** through when the profile's limit is PG or higher. The matcher never sets `content_rating` (`store` passes `content_rating: None`). So a managed profile with a PG or PG-13 limit sees every R-rated film unless an administrator has set the rating by hand. Among Swedish ratings, `content_rating_level` knows `7` and `15`, puts `11` at the fallback level 2 (which happens to fit), and also gives `Btl` (all ages) level 2. FSK and the British `12A` are not known either. This is a 1.4.6 bug fix in its own right (phase 1).

## 2. Phase 1 — certifications (done; in 1.5.0)

- TMDB: add `release_dates` (films) and `content_ratings` (shows) to `append_to_response`. Choose the certification for the setting `metadata_certification_country` (default `US`), falling back to `US`. For films, prefer type 3 (theatrical), then 4/5 (digital/physical).
- NFO: `<mpaa>` and `<certification>` (Kodi writes for example `Rated R` or `US:R / SE:15`). Pick the configured country, otherwise the first value, and strip the `Rated ` prefix.
- `content_rating_level`: add Swedish (`Btl`→0, `7`→1, `11`→2, `15`→3), German FSK (`FSK 0/6/12/16/18`), British (`U`, `PG`, `12A`, `15`, `18`), Nordic and the common `TV-*` forms. Tests per country.
- `store()` writes `content_rating` unless the field is locked. Episodes and seasons inherit the show's rating where they have none of their own.
- Consequence: after the next metadata refresh, some titles **disappear** for limited profiles. That is the purpose, but it goes in the CHANGELOG. To fill existing libraries, an administrator presses **Refresh TMDB**. No migration is needed.

## 3. Phase 2 — full Kodi/Jellyfin NFO (done 2026-12-02)

- Root elements: `<movie>`, `<tvshow>`, `<season>` (`season.nfo` in the season folder) and `<episodedetails>`. Several `<episodedetails>` in one file belong to multi-episode files and are matched on `<season>`/`<episode>`.
- New fields: `<ratings><rating name="imdb|tomatometer|metacritic|themoviedb|trakt" max="10" default="true"><value/><votes/></rating></ratings>` (stored in the new rating table, see §5), `<userrating>`, `<tag>` (tag kind `tag`), `<set><name/><overview/></set>` (creates or joins a collection), every `<studio>`, `<country>`, `<trailer>` (only `http(s)` and `plugin://…youtube…?video_id=` are converted to a YouTube link), `<runtime>`, `<dateadded>`, `<thumb aspect="poster|banner|clearlogo|landscape">` and `<fanart><thumb>` URLs (only `https` is downloaded, through the existing artwork fetch), and `<lockdata>true</lockdata>`, which locks every field the NFO sets.
- Priority: NFO wins over online sources (as today) per field, and online sources fill the gaps. A per-library setting `metadata_nfo_mode` would be `prefer` (default), `only` (no online calls, for people who manage metadata in tinyMediaManager or Kodi) or `ignore`. See §7.
- Changes: the scanner already sees files. A changed or new `.nfo` (mtime compared with `metadata_refreshed_at`) queues `metadata.match` for that item. Limits: 1 MiB per NFO, no DTD or entities (quick-xml does not expand them, and a test checks that), and non-XML NFOs (an IMDb link) give the IMDb id.
- **Not** included unless chosen: writing NFO files back (§7).

## 4. Phase 3 — local artwork (done 2026-12-02)

- Seasons: `seasonNN-poster.*`, `season-specials-poster.*` and `season-all-poster.*` in the show folder; `poster.*`/`folder.*` in the season folder.
- Episodes: `<stem>-thumb.*`, then `<stem>.jpg`.
- New kinds alongside poster/backdrop/thumb: `logo` (`logo.png`, `clearlogo.png`), `banner` and `landscape` (`landscape.*`, `thumb.*` in the film/show folder). The web uses `logo` in the hero instead of the title text when it exists.
- Order: local images first, then TMDB, as today. Locks (`poster`, `backdrop`) apply as before. Only files under the library root are read (the same root check as playback). Node libraries are skipped.

## 5. Phase 4 — ratings from several sources (done 2026-12-02 with MDBList)

### Sources

| Source | Gives | Key | Limits and terms (check before release) |
|---|---|---|---|
| **MDBList** (`api.mdblist.com`) | IMDb, TMDB, Trakt, Letterboxd, Rotten Tomatoes critics (Tomatometer) **and** audience (Popcornmeter), Metacritic, Roger Ebert, MyAnimeList in one call per IMDb/TMDB id | `mdblist_api_key` (free account) | About 1,000 calls/day free (third-party information). Built on scraped figures: personal use, and the terms must be read before MBL ships it. |
| **OMDb** (`omdbapi.com`) | IMDb rating and votes, Rotten Tomatoes critics, Metacritic. **No** audience score. | `omdb_api_key` | 1,000 calls/day free, more through Patreon. Commercial use and display rules are unclear and need checking on omdbapi.com. |
| **Trakt** (`api.trakt.tv`) | Trakt's own score (0–100) and votes | `trakt_client_id` | Free client id, attribution required. |
| TMDB | `vote_average`/`vote_count` | existing key | Already fetched. Stored as source `tmdb`. |
| NFO `<ratings>` | Whatever the file has | — | Local, no limit. |

Rotten Tomatoes has no open official API (licensing through Fandango). MBL only shows figures from the sources above, does not scrape rottentomatoes.com, and uses no Rotten Tomatoes or IMDb logos (they are trademarks). Labels are text plus neutral icons, and the source is shown on hover.

### Design

- Migration `0025_item_ratings.sql`: `item_ratings(item_id, source, value REAL, max REAL, votes INTEGER, url TEXT, provider TEXT, fetched_at INTEGER, PRIMARY KEY(item_id, source))`, which cascades with the item. Sources: `imdb`, `tmdb`, `trakt`, `letterboxd`, `rt_critics`, `rt_audience`, `metacritic`, `metacritic_user`, `nfo:<name>`.
- Interface: `RatingsProvider::ratings(ids: ExternalIds { imdb, tmdb, kind }) -> Vec<ExternalRating { source, value, max, votes, url }>`. This is the same shape as the `metadata.ratings` capability in `docs/archive/plugins-and-webdrama.md`, so a provider can later move into a plugin The user decided (plugin plan, choice 7): build it in first, then move it into a plugin later.
- `mbl-metadata::ratings`: one `RatingsProvider` per source with a configurable base URL (for tests), looked up only by IMDb/TMDB id (never by name, so there are no false matches), with a 10 s timeout.
- `mbl-service::ratings::RatingsService`: keys in `settings` as with OpenSubtitles (never returned, `clear…` removes them). Routes `GET/PUT /api/v1/system/ratings` and `POST …/test`. MCP: an EXCLUSIONS entry for the settings, since keys do not belong with agents. The ratings themselves go into `get_item` through `ItemDetail`.
- Job `metadata.ratings` (Idle priority, yields to playback): runs after `metadata.match`, then again after 1 day, 7 days and every 30 days (≥1 year since release: every 90 days). A daily budget per provider (counter in `settings`, default 900 of 1,000) means a large library is filled over several days instead of hitting 429. A 429 pauses that provider until midnight UTC.
- `ItemDetail.ratings: Vec<ExternalRating { source, value, max, votes, url }>`. The old `rating` field remains (TMDB/NFO).
- Web: a row under the title, `IMDb 8.3 · Tomatometer 87 % · Popcorn 94 % · Metacritic 76 · Trakt 82 %`, where each label links to the source page when there is a URL. A setting for which sources are shown, and their order, lives on the Server settings page. Sorting and filtering by Tomatometer and IMDb in the library comes later.

## 6. Phase 5 — other gaps (TMDB) (done; local `<stem>-trailer.*` files not yet)

1. **Metadata language**: the setting `metadata_language` (for example `sv-SE`) with English fallback for empty overviews (a second call only when the overview is empty). Images: `include_image_language=<lang>,en,null`.
2. **Keywords** → tag kind `keyword` (filterable, used in smart collections).
3. **Trailers**: `videos` (YouTube/Vimeo, type Trailer, the right language first) → `item_trailers` or the JSON column `trailers`. The title page gets a **Trailer** button that opens the link (no embedded player, since that would mean external script/CSP). Local `<stem>-trailer.*` files are played in MBL's own player.
4. **Collections**: `belongs_to_collection` → automatic collection (`collections.tmdb_id`, migration) with poster and overview. The existing "What's missing?" view already reads the same data.
5. **Studios/networks/countries**: all of them as tag kinds `studio`, `network` and `country` instead of only the first studio. `studio` stays the first one, for compatibility.
6. **Show status and original language** (`Ended`, `Returning Series`) on the title page.
7. **Episode credits**: guest stars and the episode's director/writer from `season` (`credits` per episode).
8. **Logo**: TMDB `images.logos` → artwork `logo` (together with phase 3).

The editor gets tags, collections, trailer URL and content rating with country.

## 7. Open choices for the user

1. **Rating source**: MDBList (recommended: the only one with the Rotten Tomatoes audience score; one call gives everything), OMDb, Trakt, or several with priority?
2. **NFO priority**: NFO wins (as today) with a per-library choice of `prefer`/`only`/`ignore`, or should online sources win?
3. **Certification country**: Sweden (Btl/7/11/15) with US fallback, or US first?
4. **Metadata language**: Swedish with English fallback, or keep English?
5. **Write NFO files back** (Kodi/Jellyfin compatibility, needs write access to the media folders): yes/no/later?
6. **Order**: phase 1 (certifications) as a 1.4.6 bug fix right away, then 2 → 3 → 4 → 5 in 1.5.0?

### Decisions (2026-12-01)

1. MDBList as the rating source (built in first, plugin later).
2. NFO priority per library: `prefer` (default) / `only` / `ignore`.
3. US certifications first; the country is configurable (`metadata_certification_country`, default `US`).
4. English metadata by default; the language is configurable (`metadata_language`, default `en-US`).
5. Writing NFO files back: later.
6. Phase 1 was planned as a 1.4.6 bug fix; on 2026-12-01 the user moved it into 1.5.0 together with phases 2–5.

### Added 2026-12-02: personal ratings and sync (after phase 4) — done 2026-12-03 (Trakt; TMDB account sync not built)

The user asked for personal ratings, possibly sent to metadata services. Decided: after
phase 4, in two parts.

1. **Personal ratings in MBL**: each user/profile rates films, shows and episodes (1–10);
   a private `user_ratings` table (not `item_ratings`), shown on the title page next to the
   source ratings, usable for sorting, filters and smart collections; NFO `<userrating>` as
   a starting value.
2. **Sync, opt-in per user**: **Trakt** first (open API, device-code sign-in, ratings and
   later watched history both ways); **TMDB** through the user's own TMDB account as an
   option. Not IMDb or Rotten Tomatoes (no API for submitting ratings; MBL does not sign in
   to websites for the user); Letterboxd waits for API access. Tokens are stored like API
   keys (never returned); conflicts need a rule (the newest rating wins).

## 8. Common rules for implementation

- AGENTS.md §3: test flags, the Pi disk, OpenAPI → `docs/openapi.json` → `pnpm -C web gen:api` → `cargo xtask openapi-check`, MCP parity/EXCLUSIONS, and a new web text row in `uiPhrases.ts` for all 22 languages.
- Tests run only against fake servers (wiremock-like axum stubs as in `tests/subtitle_search.rs`). NFO fixtures for Kodi, Jellyfin and tinyMediaManager. A migration test with existing data.
- Docs: `docs/book/src/libraries.md` gets the NFO/local artwork naming, rating sources with terms, and certification and age limits.
