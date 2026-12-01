//! Reading and writing item metadata (matching results, people, tags, artwork URLs).

use mbl_core::{ItemId, LibraryId, MediaKind, Result};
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

/// Top-level items of a library that have no metadata.
pub async fn top_level_items_without_metadata(db: &Db, library: LibraryId) -> Result<Vec<ItemId>> {
    Ok(sqlx::query_scalar(
        r#"SELECT id FROM media_items
           WHERE library_id = ? AND parent_id IS NULL
             AND (metadata_refreshed_at IS NULL OR (summary IS NULL AND tmdb_id IS NULL AND musicbrainz_id IS NULL))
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
