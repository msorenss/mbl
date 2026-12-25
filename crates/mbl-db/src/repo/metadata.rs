//! Reading and writing item metadata (matching results, people, tags, artwork URLs).

use mbl_core::{Error, ItemId, LibraryId, MediaKind, Result};
use sqlx::SqliteConnection;

use crate::Db;

#[derive(Debug, Clone)]
pub struct MatchTarget {
    pub id: ItemId,
    pub library_id: LibraryId,
    pub kind: MediaKind,
    pub parent_id: Option<ItemId>,
    pub title: String,
    pub year: Option<i64>,
    pub idx: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub locked_fields: String,
}

/// Field values to write; `None` leaves the current value untouched.
#[derive(Debug, Clone, Default)]
pub struct MetadataUpdate {
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub summary: Option<String>,
    pub tagline: Option<String>,
    pub year: Option<i64>,
    pub originally_available_at: Option<String>,
    pub content_rating: Option<String>,
    pub studio: Option<String>,
    pub rating: Option<f64>,
    pub tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub match_confidence: Option<f64>,
    pub needs_review: Option<bool>,
}

impl MetadataUpdate {
    /// Drop fields the user locked (`locked_fields` is a JSON array of field names).
    pub fn without_locked(mut self, locked_json: &str) -> Self {
        let locked: Vec<String> = serde_json::from_str(locked_json).unwrap_or_default();
        let is = |f: &str| locked.iter().any(|l| l == f);
        if is("title") {
            self.title = None;
        }
        if is("original_title") {
            self.original_title = None;
        }
        if is("summary") {
            self.summary = None;
        }
        if is("tagline") {
            self.tagline = None;
        }
        if is("year") {
            self.year = None;
        }
        if is("originally_available_at") {
            self.originally_available_at = None;
        }
        if is("content_rating") {
            self.content_rating = None;
        }
        if is("studio") {
            self.studio = None;
        }
        self
    }
}

#[derive(Debug, Clone)]
pub struct PersonCredit {
    pub name: String,
    pub tmdb_id: Option<i64>,
    pub thumb_url: Option<String>,
    pub role: String,
    pub character: Option<String>,
}

/// Whether `field` is in a `locked_fields` JSON array.
/// Give a show's seasons and episodes the show's age rating, so search, Continue
/// Watching and direct links apply the same age limit as the show. Children whose
/// administrator locked `content_rating` keep their own. Does nothing while the
/// show has no rating.
pub async fn inherit_content_rating(conn: &mut SqliteConnection, show: ItemId) -> Result<u64> {
    let done = sqlx::query(
        r#"UPDATE media_items
              SET content_rating = (SELECT s.content_rating FROM media_items s WHERE s.id = ?1)
            WHERE (parent_id = ?1
                   OR parent_id IN (SELECT id FROM media_items WHERE parent_id = ?1))
              AND locked_fields NOT LIKE '%"content_rating"%'
              AND EXISTS (SELECT 1 FROM media_items s
                           WHERE s.id = ?1 AND TRIM(COALESCE(s.content_rating, '')) != '')"#,
    )
    .bind(show)
    .execute(&mut *conn)
    .await?;
    Ok(done.rows_affected())
}

pub fn is_locked(locked_json: &str, field: &str) -> bool {
    serde_json::from_str::<Vec<String>>(locked_json).unwrap_or_default().iter().any(|l| l == field)
}

/// Fields an administrator can edit, with the current lock list.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct EditableRow {
    pub kind: MediaKind,
    pub title: String,
    pub sort_title: String,
    pub original_title: Option<String>,
    pub year: Option<i64>,
    pub summary: Option<String>,
    pub tagline: Option<String>,
    pub content_rating: Option<String>,
    pub studio: Option<String>,
    pub tmdb_id: Option<i64>,
    pub locked_fields: String,
}

pub async fn editable(db: &Db, id: ItemId) -> Result<Option<EditableRow>> {
    Ok(sqlx::query_as(
        "SELECT kind, title, sort_title, original_title, year, summary, tagline, content_rating,
                studio, tmdb_id, locked_fields
         FROM media_items WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&db.read)
    .await?)
}

pub async fn genres(db: &Db, id: ItemId) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id
         WHERE it.item_id = ? AND t.kind = 'genre' ORDER BY t.name COLLATE NOCASE",
    )
    .bind(id)
    .fetch_all(&db.read)
    .await?)
}

/// Write an edited row as is (all editable columns), optionally the genres, and the locks.
pub async fn save_edit(
    db: &Db,
    id: ItemId,
    row: &EditableRow,
    genres: Option<&[String]>,
    now: i64,
) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query(
        "UPDATE media_items SET title = ?, sort_title = ?, original_title = ?, year = ?,
             summary = ?, tagline = ?, content_rating = ?, studio = ?, locked_fields = ?,
             updated_at = ?
         WHERE id = ?",
    )
    .bind(&row.title)
    .bind(&row.sort_title)
    .bind(&row.original_title)
    .bind(row.year)
    .bind(&row.summary)
    .bind(&row.tagline)
    .bind(&row.content_rating)
    .bind(&row.studio)
    .bind(&row.locked_fields)
    .bind(now)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if let Some(genres) = genres {
        replace_tags(&mut tx, id, "genre", genres).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Point an item at another TMDB entry before re-matching it.
pub async fn set_tmdb_id(db: &Db, id: ItemId, tmdb_id: i64, now: i64) -> Result<()> {
    sqlx::query(
        "UPDATE media_items SET tmdb_id = ?, imdb_id = NULL, tvdb_id = NULL, needs_review = 0,
             match_confidence = 1.0, updated_at = ? WHERE id = ?",
    )
    .bind(tmdb_id)
    .bind(now)
    .bind(id)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// Replace the remote artwork of one kind with a single chosen URL and lock that kind.
pub async fn choose_artwork(
    db: &Db,
    id: ItemId,
    kind: &str,
    url: &str,
    locked_json: &str,
) -> Result<()> {
    let mut tx = db.write.begin().await?;
    replace_artwork_urls(&mut tx, id, kind, &[url.to_owned()]).await?;
    sqlx::query("UPDATE media_items SET locked_fields = ? WHERE id = ?")
        .bind(locked_json)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Remote URLs of the current artwork of one kind, selected first.
pub async fn artwork_urls(db: &Db, id: ItemId, kind: &str) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT source_url FROM artwork WHERE item_id = ? AND kind = ? AND source_url IS NOT NULL
         ORDER BY selected DESC, id",
    )
    .bind(id)
    .bind(kind)
    .fetch_all(&db.read)
    .await?)
}

pub async fn match_target(db: &Db, id: ItemId) -> Result<Option<MatchTarget>> {
    Ok(sqlx::query_as!(
        MatchTarget,
        r#"SELECT id AS "id: ItemId", library_id AS "library_id: LibraryId", kind AS "kind: MediaKind",
                  parent_id AS "parent_id: ItemId", title, year, idx, tmdb_id, tvdb_id, imdb_id,
                  locked_fields
           FROM media_items WHERE id = ?"#,
        id
    )
    .fetch_optional(&db.read)
    .await?)
}

pub async fn children(db: &Db, parent: ItemId) -> Result<Vec<MatchTarget>> {
    Ok(sqlx::query_as!(
        MatchTarget,
        r#"SELECT id AS "id: ItemId", library_id AS "library_id: LibraryId", kind AS "kind: MediaKind",
                  parent_id AS "parent_id: ItemId", title, year, idx, tmdb_id, tvdb_id, imdb_id,
                  locked_fields
           FROM media_items WHERE parent_id = ? ORDER BY idx"#,
        parent
    )
    .fetch_all(&db.read)
    .await?)
}

/// Top-level items (movies, shows, artists) of a library.
pub async fn top_level_items(db: &Db, library: LibraryId) -> Result<Vec<ItemId>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT id AS "id: ItemId" FROM media_items
           WHERE library_id = ? AND parent_id IS NULL ORDER BY id"#,
        library
    )
    .fetch_all(&db.read)
    .await?)
}

/// Top-level items of a library that have no metadata (or, for artists, an album without).
pub async fn top_level_items_without_metadata(db: &Db, library: LibraryId) -> Result<Vec<ItemId>> {
    Ok(sqlx::query_scalar(
        r#"SELECT id FROM media_items
           WHERE library_id = ? AND parent_id IS NULL
             AND (metadata_refreshed_at IS NULL OR (summary IS NULL AND tmdb_id IS NULL AND musicbrainz_id IS NULL)
                  -- An artist with an album that was never looked up (added later).
                  OR (kind = 'artist' AND EXISTS (
                        SELECT 1 FROM media_items a
                         WHERE a.parent_id = media_items.id AND a.kind = 'album'
                           AND a.metadata_refreshed_at IS NULL)))
           ORDER BY id"#,
    )
    .bind(library)
    .fetch_all(&db.read)
    .await?)
}

/// Path of the first media file under an item (or its first descendant with a file).
pub async fn first_file(db: &Db, id: ItemId) -> Result<Option<String>> {
    Ok(sqlx::query_scalar!(
        r#"WITH RECURSIVE tree(id) AS (
               SELECT ?1 UNION ALL SELECT m.id FROM media_items m JOIN tree t ON m.parent_id = t.id)
           SELECT p.path FROM media_parts p
           JOIN item_versions iv ON iv.version_id = p.version_id
           WHERE iv.item_id IN (SELECT id FROM tree)
           ORDER BY p.path LIMIT 1"#,
        id
    )
    .fetch_optional(&db.read)
    .await?)
}

pub async fn apply(
    conn: &mut SqliteConnection,
    id: ItemId,
    u: &MetadataUpdate,
    now: i64,
) -> Result<()> {
    let sort = u.title.as_deref().map(sort_title);
    sqlx::query!(
        r#"UPDATE media_items SET
             title = COALESCE(?, title),
             sort_title = COALESCE(?, sort_title),
             original_title = COALESCE(?, original_title),
             summary = COALESCE(?, summary),
             tagline = COALESCE(?, tagline),
             year = COALESCE(?, year),
             originally_available_at = COALESCE(?, originally_available_at),
             content_rating = COALESCE(?, content_rating),
             studio = COALESCE(?, studio),
             rating = COALESCE(?, rating),
             tmdb_id = COALESCE(?, tmdb_id),
             tvdb_id = COALESCE(?, tvdb_id),
             imdb_id = COALESCE(?, imdb_id),
             match_confidence = COALESCE(?, match_confidence),
             needs_review = COALESCE(?, needs_review),
             metadata_refreshed_at = ?,
             updated_at = ?
           WHERE id = ?"#,
        u.title,
        sort,
        u.original_title,
        u.summary,
        u.tagline,
        u.year,
        u.originally_available_at,
        u.content_rating,
        u.studio,
        u.rating,
        u.tmdb_id,
        u.tvdb_id,
        u.imdb_id,
        u.match_confidence,
        u.needs_review,
        now,
        now,
        id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub fn sort_title(title: &str) -> String {
    let lower = title.trim().to_lowercase();
    ["the ", "a ", "an "]
        .iter()
        .find_map(|a| lower.strip_prefix(a).filter(|r| !r.is_empty()).map(str::to_owned))
        .unwrap_or(lower)
}

pub async fn replace_people(
    conn: &mut SqliteConnection,
    item: ItemId,
    people: &[PersonCredit],
) -> Result<()> {
    sqlx::query!("DELETE FROM item_people WHERE item_id = ?", item).execute(&mut *conn).await?;
    for (ord, p) in people.iter().enumerate() {
        let existing = match p.tmdb_id {
            Some(t) => {
                sqlx::query_scalar!(r#"SELECT id AS "id!" FROM people WHERE tmdb_id = ?"#, t)
                    .fetch_optional(&mut *conn)
                    .await?
            }
            None => {
                sqlx::query_scalar!(
                    r#"SELECT id AS "id!" FROM people WHERE tmdb_id IS NULL AND name = ?"#,
                    p.name
                )
                .fetch_optional(&mut *conn)
                .await?
            }
        };
        let person_id = match existing {
            Some(id) => {
                sqlx::query!(
                    "UPDATE people SET name = ?, thumb_url = COALESCE(?, thumb_url) WHERE id = ?",
                    p.name,
                    p.thumb_url,
                    id
                )
                .execute(&mut *conn)
                .await?;
                id
            }
            None => sqlx::query_scalar!(
                r#"INSERT INTO people (name, tmdb_id, thumb_url) VALUES (?, ?, ?) RETURNING id AS "id!""#,
                p.name,
                p.tmdb_id,
                p.thumb_url
            )
            .fetch_one(&mut *conn)
            .await?,
        };
        let ord = i64::try_from(ord).unwrap_or(i64::MAX);
        sqlx::query!(
            "INSERT OR IGNORE INTO item_people (item_id, person_id, role, character, ord) VALUES (?, ?, ?, ?, ?)",
            item,
            person_id,
            p.role,
            p.character,
            ord
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

pub async fn replace_tags(
    conn: &mut SqliteConnection,
    item: ItemId,
    kind: &str,
    names: &[String],
) -> Result<()> {
    sqlx::query!(
        "DELETE FROM item_tags WHERE item_id = ? AND tag_id IN (SELECT id FROM tags WHERE kind = ?)",
        item,
        kind
    )
    .execute(&mut *conn)
    .await?;
    for name in names {
        sqlx::query!("INSERT OR IGNORE INTO tags (kind, name) VALUES (?, ?)", kind, name)
            .execute(&mut *conn)
            .await?;
        sqlx::query!(
            "INSERT OR IGNORE INTO item_tags (item_id, tag_id) SELECT ?, id FROM tags WHERE kind = ? AND name = ?",
            item,
            kind,
            name
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Replace remote artwork of one kind (local files and downloads are handled in M1.8).
/// The first URL becomes the selected one.
pub async fn replace_artwork_urls(
    conn: &mut SqliteConnection,
    item: ItemId,
    kind: &str,
    urls: &[String],
) -> Result<()> {
    sqlx::query!("DELETE FROM artwork WHERE item_id = ? AND kind = ?", item, kind)
        .execute(&mut *conn)
        .await?;
    for (i, url) in urls.iter().enumerate() {
        let selected = i == 0;
        sqlx::query!(
            "INSERT INTO artwork (item_id, kind, source_url, selected) VALUES (?, ?, ?, ?)",
            item,
            kind,
            url,
            selected
        )
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// A rating from one source, as stored in `item_ratings`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ItemRating {
    /// `imdb`, `tmdb`, `trakt`, `letterboxd`, `rt_critics`, `rt_audience`, `metacritic`,
    /// `metacritic_user` or `nfo:<name>`.
    pub source: String,
    pub value: f64,
    pub max: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub votes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Who delivered it (`nfo`, `mdblist`, ...).
    pub provider: String,
}

/// Replaces the ratings one provider gave for an item.
pub async fn replace_ratings(
    conn: &mut SqliteConnection,
    item: ItemId,
    provider: &str,
    ratings: &[ItemRating],
    now: i64,
) -> Result<()> {
    sqlx::query("DELETE FROM item_ratings WHERE item_id = ? AND provider = ?")
        .bind(item)
        .bind(provider)
        .execute(&mut *conn)
        .await?;
    for r in ratings {
        sqlx::query(
            "INSERT INTO item_ratings (item_id, source, value, max, votes, url, provider, fetched_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(item_id, source) DO UPDATE SET value = excluded.value, max = excluded.max,
               votes = excluded.votes, url = excluded.url, provider = excluded.provider,
               fetched_at = excluded.fetched_at",
        )
        .bind(item)
        .bind(&r.source)
        .bind(r.value)
        .bind(r.max)
        .bind(r.votes)
        .bind(&r.url)
        .bind(provider)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// An item's ratings from every source.
pub async fn ratings(db: &Db, item: ItemId) -> Result<Vec<ItemRating>> {
    type Row = (String, f64, f64, Option<i64>, Option<String>, String);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT source, value, max, votes, url, provider FROM item_ratings WHERE item_id = ?
         ORDER BY CASE source WHEN 'imdb' THEN 0 WHEN 'rt_critics' THEN 1 WHEN 'rt_audience' THEN 2
           WHEN 'metacritic' THEN 3 WHEN 'tmdb' THEN 4 WHEN 'trakt' THEN 5 ELSE 6 END, source",
    )
    .bind(item)
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(source, value, max, votes, url, provider)| ItemRating {
            source,
            value,
            max,
            votes,
            url,
            provider,
        })
        .collect())
}

/// Sets (or, with `None`, keeps) the trailer link.
pub async fn set_trailer(conn: &mut SqliteConnection, item: ItemId, url: &str) -> Result<()> {
    sqlx::query("UPDATE media_items SET trailer_url = ? WHERE id = ?")
        .bind(url)
        .bind(item)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Puts an item in the collection MBL keeps for `(source, name)`, creating it when needed,
/// and takes it out of other collections from the same source.
pub async fn join_auto_collection(
    conn: &mut SqliteConnection,
    item: ItemId,
    source: &str,
    name: &str,
    overview: Option<&str>,
    tmdb_id: Option<i64>,
    now: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO collections (name, overview, auto_source, tmdb_id, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(auto_source, name) WHERE auto_source IS NOT NULL DO UPDATE SET
           overview = COALESCE(excluded.overview, collections.overview),
           tmdb_id = COALESCE(excluded.tmdb_id, collections.tmdb_id),
           updated_at = excluded.updated_at",
    )
    .bind(name)
    .bind(overview)
    .bind(source)
    .bind(tmdb_id)
    .bind(now)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let id: i64 =
        sqlx::query_scalar("SELECT id FROM collections WHERE auto_source = ? AND name = ?")
            .bind(source)
            .bind(name)
            .fetch_one(&mut *conn)
            .await?;
    sqlx::query(
        "DELETE FROM collection_items WHERE item_id = ? AND collection_id != ?
           AND collection_id IN (SELECT id FROM collections WHERE auto_source = ?)",
    )
    .bind(item)
    .bind(id)
    .bind(source)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT OR IGNORE INTO collection_items (collection_id, item_id, sort_order)
         VALUES (?, ?, (SELECT COUNT(*) FROM collection_items WHERE collection_id = ?))",
    )
    .bind(id)
    .bind(item)
    .bind(id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Adds fields to an item's locked list (an NFO with `<lockdata>true</lockdata>`).
pub async fn add_locks(conn: &mut SqliteConnection, item: ItemId, fields: &[String]) -> Result<()> {
    if fields.is_empty() {
        return Ok(());
    }
    let current: String = sqlx::query_scalar("SELECT locked_fields FROM media_items WHERE id = ?")
        .bind(item)
        .fetch_one(&mut *conn)
        .await?;
    let mut locked: Vec<String> = serde_json::from_str(&current).unwrap_or_default();
    for f in fields {
        if !locked.contains(f) {
            locked.push(f.clone());
        }
    }
    sqlx::query("UPDATE media_items SET locked_fields = ? WHERE id = ?")
        .bind(serde_json::to_string(&locked).map_err(Error::internal)?)
        .bind(item)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// How a library uses local NFO files: `prefer` (NFO first, online sources fill gaps),
/// `only` (no online lookups) or `ignore`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum NfoMode {
    #[default]
    Prefer,
    Only,
    Ignore,
}

/// The NFO mode of the library an item belongs to.
pub async fn nfo_mode(db: &Db, item: ItemId) -> Result<NfoMode> {
    let settings: Option<String> = sqlx::query_scalar(
        "SELECT l.settings FROM libraries l JOIN media_items m ON m.library_id = l.id WHERE m.id = ?",
    )
    .bind(item)
    .fetch_optional(&db.read)
    .await?;
    Ok(settings
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| serde_json::from_value(v.get("nfoMode")?.clone()).ok())
        .unwrap_or_default())
}

/// Whether the item's library takes anime metadata from AniList.
pub async fn anime_metadata(db: &Db, item: ItemId) -> Result<bool> {
    library_setting(db, item, "animeMetadata").await
}

/// Whether the item's library fills gaps in its series from TVmaze.
pub async fn tvmaze_metadata(db: &Db, item: ItemId) -> Result<bool> {
    library_setting(db, item, "tvmazeMetadata").await
}

async fn library_setting(db: &Db, item: ItemId, name: &str) -> Result<bool> {
    let settings: Option<String> = sqlx::query_scalar(
        "SELECT l.settings FROM libraries l JOIN media_items m ON m.library_id = l.id WHERE m.id = ?",
    )
    .bind(item)
    .fetch_optional(&db.read)
    .await?;
    Ok(settings
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get(name)?.as_bool())
        .unwrap_or(false))
}

/// A series' episode order (`absolute`, `dvd`, a TMDB group id), `None` for aired.
pub async fn episode_order(db: &Db, item: ItemId) -> Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT episode_order FROM media_items WHERE id = ?")
        .bind(item)
        .fetch_optional(&db.read)
        .await?
        .flatten())
}

pub async fn set_episode_order(db: &Db, item: ItemId, order: Option<&str>) -> Result<()> {
    sqlx::query("UPDATE media_items SET episode_order = ? WHERE id = ?")
        .bind(order)
        .bind(item)
        .execute(&db.write)
        .await?;
    Ok(())
}

/// The AniList id stored for an item, if any.
pub async fn anilist_id(db: &Db, item: ItemId) -> Result<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT anilist_id FROM media_items WHERE id = ?")
        .bind(item)
        .fetch_optional(&db.read)
        .await?
        .flatten())
}

pub async fn set_anilist_id(db: &Db, item: ItemId, id: i64) -> Result<()> {
    sqlx::query("UPDATE media_items SET anilist_id = ? WHERE id = ?")
        .bind(id)
        .bind(item)
        .execute(&db.write)
        .await?;
    Ok(())
}

/// When metadata was last stored for an item (ms).
pub async fn refreshed_at(db: &Db, item: ItemId) -> Result<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT metadata_refreshed_at FROM media_items WHERE id = ?")
        .bind(item)
        .fetch_optional(&db.read)
        .await?
        .flatten())
}

/// Every media file of a library with its top-level item and when that item's metadata was
/// last stored: `(item, refreshed_at, path)`.
pub async fn files_by_top_item(
    db: &Db,
    library: LibraryId,
) -> Result<Vec<(ItemId, Option<i64>, String)>> {
    let rows: Vec<(i64, Option<i64>, String)> = sqlx::query_as(
        "WITH RECURSIVE tree(top, id) AS (
             SELECT id, id FROM media_items WHERE library_id = ? AND parent_id IS NULL
             UNION ALL SELECT t.top, m.id FROM media_items m JOIN tree t ON m.parent_id = t.id)
         SELECT t.top, top.metadata_refreshed_at, p.path FROM tree t
         JOIN media_items top ON top.id = t.top
         JOIN item_versions iv ON iv.item_id = t.id
         JOIN media_parts p ON p.version_id = iv.version_id
         ORDER BY t.top",
    )
    .bind(library)
    .fetch_all(&db.read)
    .await?;
    Ok(rows.into_iter().map(|(top, at, path)| (ItemId(top), at, path)).collect())
}

/// A film or show whose ratings are due from a provider.
#[derive(Debug, Clone, PartialEq)]
pub struct RatingTarget {
    pub id: ItemId,
    pub kind: MediaKind,
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<i64>,
}

/// Films and shows with an IMDb or TMDB id whose ratings from `provider` are due: never
/// checked, or checked longer ago than the schedule for their age (released in the last
/// 60 days: daily; in the last year: monthly; older: every 90 days). Oldest checks first.
pub async fn ratings_due(
    db: &Db,
    provider: &str,
    now: i64,
    limit: i64,
) -> Result<Vec<RatingTarget>> {
    const DAY: i64 = 86_400_000;
    let rows: Vec<(i64, String, Option<String>, Option<i64>)> = sqlx::query_as(
        "SELECT m.id, m.kind, m.imdb_id, m.tmdb_id FROM media_items m
         LEFT JOIN rating_checks c ON c.item_id = m.id AND c.provider = ?1
         WHERE m.parent_id IS NULL AND m.kind IN ('movie', 'show')
           AND (m.imdb_id IS NOT NULL OR m.tmdb_id IS NOT NULL)
           AND (c.checked_at IS NULL OR c.checked_at < ?2 - CASE
                 WHEN COALESCE(julianday('now') - julianday(m.originally_available_at), 9999) < 60
                   THEN ?3
                 WHEN COALESCE(julianday('now') - julianday(m.originally_available_at), 9999) < 365
                   THEN ?4
                 ELSE ?5 END)
         ORDER BY c.checked_at IS NOT NULL, c.checked_at, m.id
         LIMIT ?6",
    )
    .bind(provider)
    .bind(now)
    .bind(DAY)
    .bind(30 * DAY)
    .bind(90 * DAY)
    .bind(limit)
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, kind, imdb_id, tmdb_id)| {
            let kind = match kind.as_str() {
                "movie" => MediaKind::Movie,
                "show" => MediaKind::Show,
                _ => return None,
            };
            Some(RatingTarget { id: ItemId(id), kind, imdb_id, tmdb_id })
        })
        .collect())
}

/// Records that `provider` answered for `item` (with or without ratings).
pub async fn mark_rating_checked(
    conn: &mut SqliteConnection,
    item: ItemId,
    provider: &str,
    now: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO rating_checks (item_id, provider, checked_at) VALUES (?, ?, ?)
         ON CONFLICT(item_id, provider) DO UPDATE SET checked_at = excluded.checked_at",
    )
    .bind(item)
    .bind(provider)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Sets a title's status (`Ended`, `Released`, ...) and original language when given.
pub async fn set_details(
    conn: &mut SqliteConnection,
    item: ItemId,
    status: Option<&str>,
    original_language: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "UPDATE media_items SET status = COALESCE(?, status),
           original_language = COALESCE(?, original_language) WHERE id = ?",
    )
    .bind(status)
    .bind(original_language)
    .bind(item)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// An item's free tags and trailer link.
pub async fn tags_and_trailer(db: &Db, id: ItemId) -> Result<(Vec<String>, Option<String>)> {
    let tags = sqlx::query_scalar(
        "SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id
         WHERE it.item_id = ? AND t.kind = 'tag' ORDER BY t.name COLLATE NOCASE",
    )
    .bind(id)
    .fetch_all(&db.read)
    .await?;
    let trailer = sqlx::query_scalar("SELECT trailer_url FROM media_items WHERE id = ?")
        .bind(id)
        .fetch_one(&db.read)
        .await?;
    Ok((tags, trailer))
}

/// Saves edited tags and the trailer link (`Some(None)` removes it).
pub async fn save_tags_and_trailer(
    db: &Db,
    id: ItemId,
    tags: Option<&[String]>,
    trailer: Option<Option<String>>,
) -> Result<()> {
    let mut tx = db.write.begin().await?;
    if let Some(tags) = tags {
        replace_tags(&mut tx, id, "tag", tags).await?;
    }
    if let Some(trailer) = trailer {
        sqlx::query("UPDATE media_items SET trailer_url = ? WHERE id = ?")
            .bind(trailer)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
