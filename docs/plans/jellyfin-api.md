# A Jellyfin-compatible API (3.0, item 1)

Decided by the user 2026-12-10: the first item of the 3.0 list. Goal: Jellyfin's
third-party clients (Infuse, Swiftfin, Findroid, Streamyfin, Kodi's Jellyfin add-on,
Jellyfin's own apps) can sign in to MBL and browse, play and keep watch state, so MBL
gets iOS, tvOS, Kodi and more without apps of its own.

Reference: Jellyfin's OpenAPI description (`https://api.jellyfin.org/openapi/`,
version 12.4.0 when this was written). It is not checked in; fetch it when a field is
unclear. Fields a client's generated SDK treats as non-null (from that file) are always
sent, e.g. `BaseItemDto.Id/Type/MediaType`, `UserItemDataDto.PlaybackPositionTicks/
PlayCount/IsFavorite/Played/Key/ItemId`, every boolean in `UserPolicy` and
`UserConfiguration`, `BaseItemDtoQueryResult.Items/TotalRecordCount/StartIndex`, and the
booleans of `MediaSourceInfo` and `MediaStream`.

## Principles

- **A translation layer, not a second server.** Every call goes through MBL's services
  with the caller's `Actor`: the same library access, age limits, watch state and
  playback sessions as the web app. Nothing Jellyfin-specific is stored except what MBL
  has no place for yet (favourites).
- **Off by default.** It is one more sign-in surface. Setting `jellyfin_api_enabled`
  (Server settings → Integrations); when off every Jellyfin path answers 404 and UDP
  discovery does not answer.
- **Same sign-in rules.** `AuthenticateByName` goes through `login_explained` and the
  login limiter. Jellyfin has no two-factor field, so an account with 2FA (TOTP or email
  codes) signs in with Quick Connect, which MBL already has: the client shows a code,
  the user approves it in MBL's web app (**Sign in a device**). Admins on WAN still need
  2FA, so they too use Quick Connect from away.
- **Tokens are MBL sessions.** The token a client gets is an ordinary MBL session token
  (listed and revocable under Account → Signed-in devices), read from `Authorization:
  MediaBrowser … Token="…"`, `X-Emby-Authorization`, `X-Emby-Token`,
  `X-MediaBrowser-Token` or the `api_key`/`ApiKey` query parameter (streams and
  images, which players fetch without headers).
- **Paths.** Jellyfin's paths are served at the root (`/System/Info/Public`, `/Items`,
  …; they start with a capital letter, MBL's own paths never do) and under `/jellyfin/`
  for clients that want a base path. Jellyfin matches paths without regard to case, so
  the layer lowercases the path before routing.
- **Ids.** Jellyfin ids are GUIDs. MBL's integer ids are packed into one: `6d626c` +
  a kind byte + four zero bytes + the id as 8 bytes, written as 32 hex digits (Jellyfin's
  `N` format; dashed input is accepted). Kinds: item, library (view), user, person,
  genre, session. The server id is MBL's existing 32-hex `server_id`.
- **Honest version.** `/System/Info/Public` says `ProductName: "Jellyfin Server"` (some
  clients check it) with `ServerName` from MBL and a Jellyfin version the layer was
  checked against; the server's name and the handbook say it is MBL.

## Phases

- **J1 — sign-in and browsing.** `System/Info/Public`, `System/Info`, `System/Ping`,
  `Branding/Configuration`, `Users/AuthenticateByName`, `Users/Public` (empty: no user
  list before sign-in), `Users/Me`, `Users/{id}`, `QuickConnect/Enabled|Initiate|
  Connect`, `Users/AuthenticateWithQuickConnect`, `Sessions/Logout`,
  `Sessions/Capabilities[/Full]`, `UserViews` (`Users/{id}/Views`), `Items` /
  `Users/{id}/Items` with the common filters (`ParentId`, `IncludeItemTypes`,
  `Recursive`, `SortBy`, `SortOrder`, `StartIndex`, `Limit`, `SearchTerm`, `Ids`,
  `Filters=IsPlayed|IsUnplayed|IsResumable|IsFavorite`, `IsPlayed`, `Genres`, `Years`,
  `PersonIds`), `Items/{id}` (`Users/{id}/Items/{id}`), `Items/Resume`
  (`Users/{id}/Items/Resume`), `Items/Latest` (`Users/{id}/Items/Latest`),
  `Shows/NextUp`, `Shows/{id}/Seasons`, `Shows/{id}/Episodes`, `Items/{id}/Similar`,
  `Search/Hints`, `Genres`, `Persons`, `Items/{id}/Images/{type}[/{index}]`,
  `Persons/{name}/Images/Primary`, `DisplayPreferences/{id}`, empty answers for
  intros, theme media, special features. UDP discovery on port 7359 ("who is
  JellyfinServer?").
- **J2 — playback and watch state.** `Items/{id}/PlaybackInfo` (device profile →
  MBL's playback decision: direct play, or HLS from an MBL session as
  `TranscodingUrl`), `Videos/{id}/stream[.{container}]` with Range, `Videos/{id}/
  master.m3u8`, subtitles `Videos/{id}/{source}/Subtitles/{index}/Stream.{srt|vtt}`,
  `Sessions/Playing`, `…/Progress`, `…/Stopped`, `…/Ping` (MBL progress and stop),
  `UserPlayedItems/{id}` (`Users/{id}/PlayedItems/{id}`) POST/DELETE,
  `UserFavoriteItems/{id}` (new table `favorites`), user data in every item.
- **J3 — music, photos, lists, socket.** `Audio/{id}/universal|stream`, artists and
  albums (`Artists`, `Artists/AlbumArtists`), photos, collections (`BoxSet`) and
  playlists, `Items/{id}/Lyrics`, a `/socket` WebSocket that answers `KeepAlive` and
  `ForceKeepAlive` (clients reconnect without it).
- **J4 — real clients.** Try Swiftfin, Findroid, Streamyfin, Infuse and the Kodi add-on
  against the Pi; fix what they need; a compatibility table in the handbook.

## Status (2026-12-10)

- **J1 and J2 built** on branch `claude/jellyfin-api`: `mbl-api::jellyfin` (`mod.rs`
  routing and parameters, `ids.rs`, `auth.rs`, `system.rs`, `dto.rs`, `items.rs`,
  `images.rs`, `playback.rs`), `mbl-db::repo::jellyfin` (one query builder for every
  item list, ACL through `ItemFilter`), migration 0039 (`favorites`), UDP discovery in
  `mbl-server::jellyfin_discovery`, setting `jellyfinApiEnabled` in Server settings →
  Integrations. Media sources use the id kind `Part` (6).
- `PlaybackInfo` turns the app's `DirectPlayProfiles` into an MBL overlay on
  `android-exoplayer` (codec conditions are not read: the app is trusted about what it
  decodes) and runs MBL's decision. Direct play gets `DirectStreamUrl`; otherwise an MBL
  HLS session starts and `TranscodingUrl` is `/Videos/{id}/hls/{session}/master.m3u8`
  (MBL's playlist with relative rendition paths). `PlaySessionId` is the MBL session, so
  `Sessions/Playing/Progress|Stopped` go to MBL's progress/stop; without a session
  (direct play) the position goes straight to watch state.
- Tried against a throwaway server with real files (Dark Matter MKV, h264/eac3): sign-in,
  views, series, episodes, `PlaybackInfo` direct (`mkv`) and HLS, Range on the stream,
  WebVTT subtitles, progress → resume list. Not tried: a real Jellyfin app, UDP discovery
  from another machine (the throwaway server listened on 127.0.0.1, where discovery is
  off), images of titles without artwork (404; apps only ask for images listed in
  `ImageTags`).

- **J3 built** (same branch): `music.rs` (`/Artists`, `/Artists/AlbumArtists`,
  `/Artists/{name}`, `/Audio/{id}/Lyrics` as `LyricDto`, `InstantMix` = the artist's
  tracks shuffled; `ArtistIds`/`AlbumArtistIds`/`AlbumIds` scope `/Items`), `lists.rs`
  (collections as `BoxSet`, playlists, virtual views "Collections"/"Playlists" with id
  kind `View` 9 when the user has any; `/Playlists` create/items/add/remove, where
  `PlaylistItemId` is the title's id because MBL removes from a playlist by title;
  `/Collections` changes need an admin), `socket.rs` (`/socket`, also lower-case:
  `ForceKeepAlive` 60 s, answers `KeepAlive`, closes after 120 s of silence), photos
  (`Primary` of a photo = the file made smaller via `ImageService::photo_file`, cached by
  path, size and mtime). Id kinds 7 collection, 8 playlist, 9 view.
- **J4, client code read** (2026-12-10, the apps themselves not run): Findroid
  (`JellyfinRepositoryImpl.kt`) always streams `/Videos/{id}/stream?static=true&
  mediaSourceId=` and only reads `MediaSources` from `PlaybackInfo` (protocol `File`);
  Streamyfin (`@jellyfin/sdk` calls in about 100 files) and Swiftfin (`Paths.*`). Added
  for them (`extra.rs`): `/MediaSegments/{id}` (MBL's intro/credits markers and chapter
  names as `Intro`/`Outro`), `/Items/Suggestions`, `/UserItems/{id}/UserData` (GET/POST),
  `/Items/{id}/Download`, `/QuickConnect/Authorize`, `/GetUtcTime`, `/Sessions` (empty),
  `/Users/Configuration`, `/Devices/Options`, `/Localization/Cultures|ParentalRatings|
  Countries`, `/Library/MediaFolders`, `/Playback/BitrateTest` (≤ 10 MB),
  `/Videos/{id}/AdditionalParts`, `/Items/{id}/Images`, `/Studios`, `/Shows/Upcoming`,
  theme songs/videos and every `/LiveTv/*` GET as empty answers (users get
  `EnableLiveTvAccess: false`). Not added: Jellyfin's admin calls (users, plugins, tasks,
  backups, metadata editing, deleting items), remote control of other sessions, trickplay
  tiles (`Trickplay` is not in the item, so apps do not ask), user pictures.
- **J4, left for the user:** try Findroid, Streamyfin, Swiftfin, Infuse and the Kodi
  add-on against the Pi and note what breaks.

## Not planned

Jellyfin's admin API (libraries, users, plugins, scheduled tasks), Live TV, SyncPlay
(its own 3.0 item), and Jellyfin's web client. Admin work stays in MBL's web app.
