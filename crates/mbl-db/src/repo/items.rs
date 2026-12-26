//! Read models for browsing: lists, details, children, search and hubs.
//!
//! Every query takes an [`ItemFilter`] so library ACLs are applied in one place. List queries
//! with user-chosen sorting and filters are built at runtime; fixed-shape lookups use macros.

use mbl_core::video_layout::{Projection, StereoMode};
use mbl_core::{
    Actor, ArtworkId, Cursor, ItemId, LibraryAccess, LibraryId, MediaKind, Paginated, PartId,
    Result, StreamKind, UserId, VersionId,
};
use serde::Serialize;
use sqlx::{QueryBuilder, Sqlite};
use utoipa::ToSchema;

use crate::Db;

/// Filter shared collection/playlist membership through the same ACL and rating policy as browse.
/// A top-level title with its TMDB ID, for comparing a library with TMDB.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TmdbTitle {
    pub id: i64,
    pub title: String,
    pub year: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub content_rating: Option<String>,
}

/// Top-level movies or shows of a library (`kind` is `movie` or `show`). Access to the library
/// is checked by the caller; age limits with [`ItemFilter::allows_rating`].
pub async fn top_level_with_tmdb(
    db: &Db,
    library: LibraryId,
    kind: &str,
) -> Result<Vec<TmdbTitle>> {
    Ok(sqlx::query_as(
        "SELECT id, title, year, tmdb_id, content_rating FROM media_items \
         WHERE library_id = ? AND kind = ? AND parent_id IS NULL ORDER BY sort_title, id",
    )
    .bind(library.0)
    .bind(kind)
    .fetch_all(&db.read)
    .await?)
}

/// Season and episode numbers of a show's episodes (multi-episode files count each episode).
pub async fn episode_numbers(db: &Db, show: ItemId) -> Result<Vec<(i64, i64)>> {
    Ok(sqlx::query_as(
        "SELECT COALESCE(e.parent_idx, s.idx, 0), e.idx FROM media_items e \
         LEFT JOIN media_items s ON s.id = e.parent_id AND s.kind = 'season' \
         WHERE e.kind = 'episode' AND e.idx IS NOT NULL \
           AND (e.parent_id = ? OR s.parent_id = ?)",
    )
    .bind(show.0)
    .bind(show.0)
    .fetch_all(&db.read)
    .await?)
}

/// An item's title, without access checks (for notifications about an item already chosen).
pub async fn title_of(db: &Db, id: ItemId) -> Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT title FROM media_items WHERE id = ?")
        .bind(id.0)
        .fetch_optional(&db.read)
        .await?)
}

pub async fn visible_ids(db: &Db, actor: &Actor, ids: &[ItemId]) -> Result<Vec<ItemId>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let filter = ItemFilter::for_user(actor);
    // Bind in chunks to keep comfortably below SQLite's parameter limit.
    let mut visible = std::collections::HashSet::new();
    for chunk in ids.chunks(500) {
        let mut qb = QueryBuilder::<Sqlite>::new("SELECT i.id FROM media_items i WHERE i.id IN (");
        let mut values = qb.separated(", ");
        for id in chunk {
            values.push_bind(id.0);
        }
        qb.push(")");
        filter.push_acl(&mut qb);
        push_available_series(&mut qb);
        visible.extend(qb.build_query_scalar::<i64>().fetch_all(&db.read).await?);
    }
    Ok(ids.iter().copied().filter(|id| visible.contains(&id.0)).collect())
}

pub const MAX_LIMIT: u32 = 200;

/// Which libraries an actor may read, plus whose watch state to join.
#[derive(Debug, Clone)]
pub struct ItemFilter {
    pub user_id: UserId,
    libraries: Option<Vec<LibraryId>>,
    pub content_rating_ceiling: Option<String>,
}

impl ItemFilter {
    pub fn for_user(actor: &Actor) -> Self {
        let libraries = match &actor.library_access {
            LibraryAccess::All => None,
            LibraryAccess::Only(ids) => Some(ids.clone()),
        };
        Self {
            user_id: actor.user_id,
            libraries,
            content_rating_ceiling: actor.content_rating_ceiling.clone(),
        }
    }

    /// Every library and age rating, for server-side work such as virtual channels (watch
    /// state and own ratings join no one).
    pub fn everything() -> Self {
        Self { user_id: UserId(0), libraries: None, content_rating_ceiling: None }
    }

    pub fn allows(&self, library: LibraryId) -> bool {
        self.libraries.as_ref().is_none_or(|ids| ids.contains(&library))
    }

    pub fn allows_rating(&self, rating: Option<&str>) -> bool {
        let Some(ceiling) = &self.content_rating_ceiling else {
            return true;
        };
        mbl_core::actor::allows_content_rating(ceiling, rating)
    }

    pub(crate) fn push_acl(&self, qb: &mut QueryBuilder<Sqlite>) {
        if let Some(ids) = &self.libraries {
            qb.push(" AND i.library_id IN (");
            let mut sep = qb.separated(", ");
            sep.push_bind(-1_i64);
            for id in ids {
                sep.push_bind(id.0);
            }
            qb.push(")");
        }
        if let Some(ceiling) = &self.content_rating_ceiling {
            // Labels are compared the way `content_rating_level` normalizes them, with
            // the label lists taken from the same table, so browse and detail agree.
            const KEY: &str = "UPPER(REPLACE(REPLACE(REPLACE(TRIM(i.content_rating), '-', ''), '_', ''), ' ', ''))";
            const UNRATED: &str = "(i.content_rating IS NULL OR TRIM(i.content_rating) = '')";
            let max_lvl = mbl_core::actor::content_rating_level(ceiling);
            let (prefix, keys) = match max_lvl {
                // Only explicitly rated all-ages titles.
                0 => (
                    format!(" AND NOT {UNRATED} AND {KEY} IN ("),
                    mbl_core::actor::rating_keys_where(|l| l == 0),
                ),
                // Unknown non-empty labels have level 2, so an allow-list is needed here.
                1 => (
                    format!(" AND ({UNRATED} OR {KEY} IN ("),
                    mbl_core::actor::rating_keys_where(|l| l <= 1),
                ),
                2 | 3 => (
                    format!(" AND ({UNRATED} OR {KEY} NOT IN ("),
                    mbl_core::actor::rating_keys_where(|l| l > max_lvl),
                ),
                _ => return,
            };
            qb.push(prefix);
            let mut sep = qb.separated(", ");
            for key in keys {
                sep.push_bind(key);
            }
            qb.push(if max_lvl == 0 { ")" } else { "))" });
        }
    }
}

/// Compact item for grids and rows.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ItemSummary {
    pub id: ItemId,
    pub library_id: LibraryId,
    pub kind: MediaKind,
    pub parent_id: Option<ItemId>,
    pub title: String,
    pub year: Option<i64>,
    pub idx: Option<i64>,
    pub parent_idx: Option<i64>,
    pub rating: Option<f64>,
    pub duration_ms: Option<i64>,
    pub added_at: i64,
    pub poster_id: Option<ArtworkId>,
    pub poster_hash: Option<String>,
    pub poster_blurhash: Option<String>,
    /// Wide artwork: the item's backdrop, or its season's or show's.
    pub backdrop_id: Option<ArtworkId>,
    pub view_offset_ms: i64,
    pub view_count: i64,
    /// The viewer's own rating, 1–10.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[sqlx(default)]
    pub my_rating: Option<i64>,
    /// The item's own still (`thumb` artwork), for episodes: a picture from the episode.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[sqlx(default)]
    pub thumb_id: Option<ArtworkId>,
    /// Episodes only: the overview, for the episode list.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[sqlx(default)]
    pub summary: Option<String>,
    /// Episodes only: when it first aired (`YYYY-MM-DD`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[sqlx(default)]
    pub air_date: Option<String>,
    /// Episodes only: the IMDb rating (0–10), from IMDb's datasets or an episode NFO.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[sqlx(default)]
    pub imdb_rating: Option<f64>,
}

// An episode or season without its own artwork uses its season's or show's.
const SUMMARY: &str = "SELECT i.id, i.library_id, i.kind, i.parent_id, i.title, i.year, i.idx, \
    i.parent_idx, i.rating, i.duration_ms, i.added_at, a.id AS poster_id, \
    a.local_hash AS poster_hash, a.blurhash AS poster_blurhash, \
    COALESCE( \
      (SELECT id FROM artwork WHERE item_id = i.id AND kind = 'backdrop' \
        ORDER BY selected DESC, local_hash IS NULL, id LIMIT 1), \
      (SELECT id FROM artwork WHERE item_id = i.parent_id AND kind = 'backdrop' \
        ORDER BY selected DESC, local_hash IS NULL, id LIMIT 1), \
      (SELECT id FROM artwork WHERE kind = 'backdrop' AND item_id = \
        (SELECT p.parent_id FROM media_items p WHERE p.id = i.parent_id) \
        ORDER BY selected DESC, local_hash IS NULL, id LIMIT 1)) AS backdrop_id, \
    (SELECT id FROM artwork WHERE item_id = i.id AND kind = 'thumb' \
      ORDER BY selected DESC, local_hash IS NULL, id LIMIT 1) AS thumb_id, \
    CASE WHEN i.kind = 'episode' THEN i.summary END AS summary, \
    CASE WHEN i.kind = 'episode' THEN i.originally_available_at END AS air_date, \
    CASE WHEN i.kind = 'episode' THEN (SELECT value * 10.0 / max FROM item_ratings \
      WHERE item_id = i.id AND source = 'imdb' AND max > 0) END AS imdb_rating, \
    COALESCE(w.view_offset_ms, 0) AS view_offset_ms, COALESCE(w.view_count, 0) AS view_count, \
    ur.rating AS my_rating \
    FROM media_items i \
    LEFT JOIN artwork a ON a.id = COALESCE( \
      (SELECT id FROM artwork WHERE item_id = i.id AND kind = 'poster' \
        ORDER BY selected DESC, local_hash IS NULL, id LIMIT 1), \
      (SELECT id FROM artwork WHERE item_id = i.parent_id AND kind = 'poster' \
        ORDER BY selected DESC, local_hash IS NULL, id LIMIT 1), \
      (SELECT id FROM artwork WHERE kind = 'poster' AND item_id = \
        (SELECT p.parent_id FROM media_items p WHERE p.id = i.parent_id) \
        ORDER BY selected DESC, local_hash IS NULL, id LIMIT 1)) \
    LEFT JOIN user_ratings ur ON ur.item_id = i.id AND ur.user_id = ";

/// Follows [`SUMMARY`] and its user id; is followed by the user id again.
const SUMMARY_WATCH: &str = " LEFT JOIN watch_state w ON w.item_id = i.id AND w.user_id = ";

fn summary_query(filter: &ItemFilter) -> QueryBuilder<Sqlite> {
    let mut qb = QueryBuilder::new(SUMMARY);
    qb.push_bind(filter.user_id.0).push(SUMMARY_WATCH).push_bind(filter.user_id.0);
    qb.push(" WHERE 1 = 1");
    filter.push_acl(&mut qb);
    push_available_series(&mut qb);
    qb
}

fn push_episode_has_file(qb: &mut QueryBuilder<Sqlite>, item_id: &'static str) {
    qb.push(
        "EXISTS (SELECT 1 FROM media_parts p WHERE p.missing_since IS NULL
        AND p.version_id IN (SELECT v.id FROM media_versions v WHERE v.item_id = ",
    )
    .push(item_id)
    .push(" UNION ALL SELECT iv.version_id FROM item_versions iv WHERE iv.item_id = ")
    .push(item_id)
    .push("))");
}

pub(crate) fn push_available_series(qb: &mut QueryBuilder<Sqlite>) {
    qb.push(" AND (i.kind != 'episode' OR ");
    push_episode_has_file(qb, "i.id");
    qb.push(
        ") AND (i.kind != 'season' OR EXISTS (
            SELECT 1 FROM media_items e
            WHERE e.parent_id = i.id AND e.kind = 'episode' AND ",
    );
    push_episode_has_file(qb, "e.id");
    qb.push(
        ")) AND (i.kind != 'show' OR EXISTS (
            SELECT 1 FROM media_items s JOIN media_items e ON e.parent_id = s.id
            WHERE s.parent_id = i.id AND s.kind = 'season' AND e.kind = 'episode' AND ",
    );
    push_episode_has_file(qb, "e.id");
    qb.push("))");
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, serde::Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SortField {
    #[default]
    Title,
    Added,
    Year,
    Rating,
    /// The viewer's own rating (unrated last).
    MyRating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SortOrder {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    /// Defaults to top-level items (no parent).
    pub kind: Option<MediaKind>,
    pub sort: SortField,
    pub order: Option<SortOrder>,
    pub genre: Option<String>,
    pub year: Option<i64>,
    pub unwatched: bool,
    /// Only titles the viewer rated at least this (1–10).
    pub min_my_rating: Option<i64>,
    /// Only folders and titles with a file that is there; no books.
    pub playable: bool,
    pub cursor: Option<Cursor>,
    pub limit: u32,
}

/// Folders, and titles with at least one file that is not missing.
const PLAYABLE: &str = " AND i.kind NOT IN ('book', 'collection') \
    AND (i.kind IN ('show', 'season', 'artist', 'album', 'audiobook') OR EXISTS ( \
        SELECT 1 FROM media_versions v JOIN media_parts p ON p.version_id = v.id \
        WHERE p.missing_since IS NULL AND (v.item_id = i.id \
            OR v.id IN (SELECT version_id FROM item_versions WHERE item_id = i.id))))";

/// One page of a library. Cursors are opaque offsets.
pub async fn list(
    db: &Db,
    filter: &ItemFilter,
    library: LibraryId,
    q: &ListQuery,
) -> Result<Paginated<ItemSummary>> {
    let limit = q.limit.clamp(1, MAX_LIMIT);
    let offset = match &q.cursor {
        Some(c) => {
            c.0.parse::<u32>().map_err(|_| mbl_core::Error::Validation("invalid cursor".into()))?
        }
        None => 0,
    };
    let mut qb = summary_query(filter);
    qb.push(" AND i.library_id = ").push_bind(library.0);
    match q.kind {
        Some(kind) => {
            qb.push(" AND i.kind = ").push_bind(kind);
        }
        None => {
            qb.push(" AND i.parent_id IS NULL AND i.kind != 'extra'");
        }
    }
    if let Some(genre) = &q.genre {
        qb.push(
            " AND EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON t.id = it.tag_id \
             WHERE it.item_id = i.id AND t.kind = 'genre' AND t.name = ",
        )
        .push_bind(genre.clone())
        .push(" COLLATE NOCASE)");
    }
    if let Some(year) = q.year {
        qb.push(" AND i.year = ").push_bind(year);
    }
    if q.playable {
        qb.push(PLAYABLE);
    }
    if q.unwatched {
        qb.push(" AND COALESCE(w.view_count, 0) = 0");
    }
    if let Some(min) = q.min_my_rating {
        qb.push(" AND ur.rating >= ").push_bind(min);
    }
    let (column, default_order) = match q.sort {
        SortField::Title => ("i.sort_title COLLATE NOCASE", SortOrder::Asc),
        SortField::Added => ("i.added_at", SortOrder::Desc),
        // Titles without a year or a rating come last, whichever way the list is turned.
        SortField::Year => ("i.year IS NULL, i.year", SortOrder::Desc),
        SortField::Rating => ("i.rating IS NULL, i.rating", SortOrder::Desc),
        SortField::MyRating => ("ur.rating IS NULL, ur.rating", SortOrder::Desc),
    };
    let dir = match q.order.unwrap_or(default_order) {
        SortOrder::Asc => "ASC",
        SortOrder::Desc => "DESC",
    };
    qb.push(format!(" ORDER BY {column} {dir}, i.id {dir} LIMIT "));
    qb.push_bind(i64::from(limit) + 1).push(" OFFSET ").push_bind(i64::from(offset));

    let mut items: Vec<ItemSummary> = qb.build_query_as().fetch_all(&db.read).await?;
    let next_cursor = (items.len() > limit as usize).then(|| {
        items.truncate(limit as usize);
        Cursor((offset + limit).to_string())
    });
    Ok(Paginated { items, next_cursor, total: None })
}

/// Number of top-level items `list` returns for `library` with only `playable` set.
pub async fn count_playable_top_level(
    db: &Db,
    filter: &ItemFilter,
    library: LibraryId,
) -> Result<u32> {
    let mut qb = QueryBuilder::new("SELECT COUNT(*) FROM media_items i WHERE 1 = 1");
    filter.push_acl(&mut qb);
    push_available_series(&mut qb);
    qb.push(" AND i.library_id = ").push_bind(library.0);
    qb.push(" AND i.parent_id IS NULL AND i.kind != 'extra'");
    qb.push(PLAYABLE);
    let count: i64 = qb.build_query_scalar().fetch_one(&db.read).await?;
    Ok(u32::try_from(count).unwrap_or(u32::MAX))
}

/// Seasons of a show, episodes of a season, albums of an artist, tracks of an album.
pub async fn children(db: &Db, filter: &ItemFilter, parent: ItemId) -> Result<Vec<ItemSummary>> {
    let mut qb = summary_query(filter);
    qb.push(" AND i.parent_id = ").push_bind(parent.0);
    qb.push(" AND i.kind != 'extra' ORDER BY i.idx IS NULL, i.idx, i.sort_title, i.id");
    Ok(qb.build_query_as().fetch_all(&db.read).await?)
}

/// Full-text search over titles; returns at most `limit` hits per kind in rank order.
pub async fn search(
    db: &Db,
    filter: &ItemFilter,
    query: &str,
    limit_per_kind: usize,
) -> Result<Vec<ItemSummary>> {
    let Some(fts) = fts_query(query) else { return Ok(Vec::new()) };
    let ranked: Vec<i64> = sqlx::query_scalar!(
        r#"SELECT rowid AS "id!: i64" FROM items_fts WHERE items_fts MATCH ? ORDER BY rank LIMIT 500"#,
        fts
    )
    .fetch_all(&db.read)
    .await?;
    if ranked.is_empty() {
        return Ok(Vec::new());
    }
    let mut qb = summary_query(filter);
    qb.push(" AND i.kind != 'extra' AND i.id IN (");
    let mut sep = qb.separated(", ");
    for id in &ranked {
        sep.push_bind(*id);
    }
    qb.push(")");
    let mut hits: Vec<ItemSummary> = qb.build_query_as().fetch_all(&db.read).await?;
    let pos: std::collections::HashMap<i64, usize> =
        ranked.iter().enumerate().map(|(n, id)| (*id, n)).collect();
    hits.sort_by_key(|h| pos.get(&h.id.0).copied().unwrap_or(usize::MAX));
    let mut per_kind: std::collections::HashMap<MediaKind, usize> = Default::default();
    Ok(hits
        .into_iter()
        .filter(|h| {
            let n = per_kind.entry(h.kind).or_default();
            *n += 1;
            *n <= limit_per_kind
        })
        .collect())
}

/// A title a person appears in or worked on.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonCredit {
    pub person: String,
    /// "actor", "director", "writer"…
    pub role: String,
    pub character: Option<String>,
    pub item: ItemSummary,
}

/// Titles credited to people whose name contains `name` (case-insensitive), exact name
/// matches first, at most `limit`. Only items the filter allows.
pub async fn by_person(
    db: &Db,
    filter: &ItemFilter,
    name: &str,
    limit: usize,
) -> Result<Vec<PersonCredit>> {
    let escaped = name.trim().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    let credits: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT ip.item_id, p.name, ip.role, ip.character FROM item_people ip
         JOIN people p ON p.id = ip.person_id
         WHERE p.name LIKE ? ESCAPE '\\'
         ORDER BY lower(p.name) = lower(?) DESC, p.name, ip.ord IS NULL, ip.ord
         LIMIT 500",
    )
    .bind(format!("%{escaped}%"))
    .bind(name.trim())
    .fetch_all(&db.read)
    .await?;
    if credits.is_empty() {
        return Ok(Vec::new());
    }
    let mut qb = summary_query(filter);
    qb.push(" AND i.kind != 'extra' AND i.id IN (");
    let mut sep = qb.separated(", ");
    for (id, ..) in &credits {
        sep.push_bind(*id);
    }
    qb.push(")");
    let found: Vec<ItemSummary> = qb.build_query_as().fetch_all(&db.read).await?;
    let by_id: std::collections::HashMap<i64, ItemSummary> =
        found.into_iter().map(|i| (i.id.0, i)).collect();
    let mut seen = std::collections::HashSet::new();
    Ok(credits
        .into_iter()
        .filter_map(|(id, person, role, character)| {
            let item = by_id.get(&id)?.clone();
            seen.insert(id).then_some(PersonCredit { person, role, character, item })
        })
        .take(limit)
        .collect())
}

/// Each whitespace-separated word becomes a quoted prefix term, so user input can't inject
/// FTS5 syntax.
fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split_whitespace()
        .map(|w| w.replace('"', ""))
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// Items with a saved position, most recent first.
pub async fn continue_watching(
    db: &Db,
    filter: &ItemFilter,
    limit: u32,
) -> Result<Vec<ItemSummary>> {
    let mut qb = summary_query(filter);
    qb.push(" AND w.view_offset_ms > 0 AND i.kind IN ('movie', 'episode')");
    qb.push(" ORDER BY w.last_viewed_at DESC LIMIT ").push_bind(i64::from(limit));
    Ok(qb.build_query_as().fetch_all(&db.read).await?)
}

/// Episodes of a show (through its seasons) or of a season, in watching order, with the
/// user's watch state. Only episodes with a file the user may see.
pub async fn episodes_in_order(
    db: &Db,
    filter: &ItemFilter,
    parent: ItemId,
) -> Result<Vec<ItemSummary>> {
    let mut qb = summary_query(filter);
    qb.push(" AND i.kind = 'episode' AND (i.parent_id = ")
        .push_bind(parent.0)
        .push(
            " OR i.parent_id IN (SELECT s.id FROM media_items s WHERE s.kind = 'season' \
             AND s.parent_id = ",
        )
        .push_bind(parent.0)
        .push("))");
    qb.push(" ORDER BY COALESCE(i.parent_idx, 0), COALESCE(i.idx, 0), i.id");
    Ok(qb.build_query_as().fetch_all(&db.read).await?)
}

/// Summaries of `ids` the viewer may see (any order; missing ids left out).
pub async fn summaries_by_id(
    db: &Db,
    filter: &ItemFilter,
    ids: &[ItemId],
) -> Result<Vec<ItemSummary>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut qb = summary_query(filter);
    qb.push(" AND i.id IN (");
    let mut list = qb.separated(", ");
    for id in ids.iter().take(500) {
        list.push_bind(id.0);
    }
    qb.push(")");
    Ok(qb.build_query_as().fetch_all(&db.read).await?)
}

/// The parts of an audiobook in listening order.
pub async fn audiobook_parts_in_order(
    db: &Db,
    filter: &ItemFilter,
    book: ItemId,
) -> Result<Vec<ItemSummary>> {
    let mut qb = summary_query(filter);
    qb.push(" AND i.kind = 'track' AND i.parent_id = ").push_bind(book.0);
    qb.push(" ORDER BY COALESCE(i.parent_idx, 0), COALESCE(i.idx, 0), i.sort_title, i.id");
    Ok(qb.build_query_as().fetch_all(&db.read).await?)
}

/// The first unwatched episode of every show the user has watched something of.
pub async fn up_next(db: &Db, filter: &ItemFilter, limit: u32) -> Result<Vec<ItemSummary>> {
    let mut qb = QueryBuilder::new(
        "WITH completed AS (
            SELECT s.parent_id AS show_id, COALESCE(s.idx, 0) AS season_idx,
                   COALESCE(e.idx, 0) AS episode_idx, e.id,
                   MAX(COALESCE(w.last_viewed_at, 0)) OVER (PARTITION BY s.parent_id) AS show_last,
                   ROW_NUMBER() OVER (PARTITION BY s.parent_id
                       ORDER BY COALESCE(s.idx, 0) DESC, COALESCE(e.idx, 0) DESC, e.id DESC) AS rn
            FROM watch_state w
            JOIN media_items e ON e.id = w.item_id AND e.kind = 'episode'
            JOIN media_items s ON s.id = e.parent_id AND s.kind = 'season'
            WHERE w.view_count > 0 AND w.user_id = ",
    );
    qb.push_bind(filter.user_id.0).push(
        "), candidates AS (
            SELECT i.id, c.show_last, COALESCE(w.view_offset_ms, 0) AS offset_ms,
                   ROW_NUMBER() OVER (PARTITION BY c.show_id
                       ORDER BY COALESCE(s.idx, 0), COALESCE(i.idx, 0), i.id) AS rn
            FROM completed c
            JOIN media_items s ON s.parent_id = c.show_id AND s.kind = 'season'
            JOIN media_items i ON i.parent_id = s.id AND i.kind = 'episode'
            LEFT JOIN watch_state w ON w.item_id = i.id AND w.user_id = ",
    );
    qb.push_bind(filter.user_id.0).push(
        " WHERE c.rn = 1 AND COALESCE(w.view_count, 0) = 0
          AND (COALESCE(s.idx, 0), COALESCE(i.idx, 0), i.id) > (c.season_idx, c.episode_idx, c.id)",
    );
    filter.push_acl(&mut qb);
    qb.push(" AND ");
    push_episode_has_file(&mut qb, "i.id");
    qb.push(") ")
        .push(SUMMARY)
        .push_bind(filter.user_id.0)
        .push(SUMMARY_WATCH)
        .push_bind(filter.user_id.0)
        .push(
            " JOIN candidates n ON n.id = i.id AND n.rn = 1 AND n.offset_ms = 0
          ORDER BY n.show_last DESC, i.id DESC LIMIT ",
        )
        .push_bind(i64::from(limit));
    Ok(qb.build_query_as().fetch_all(&db.read).await?)
}

/// Newest top-level items of one library.
pub async fn recently_added(
    db: &Db,
    filter: &ItemFilter,
    library: LibraryId,
    limit: u32,
) -> Result<Vec<ItemSummary>> {
    let mut qb = summary_query(filter);
    qb.push(" AND i.library_id = ").push_bind(library.0);
    qb.push(" AND i.parent_id IS NULL AND i.kind != 'extra'");
    qb.push(" ORDER BY i.added_at DESC, i.id DESC LIMIT ").push_bind(i64::from(limit));
    Ok(qb.build_query_as().fetch_all(&db.read).await?)
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetail {
    pub id: ItemId,
    pub library_id: LibraryId,
    pub kind: MediaKind,
    pub parent_id: Option<ItemId>,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i64>,
    pub idx: Option<i64>,
    pub parent_idx: Option<i64>,
    pub originally_available_at: Option<String>,
    pub summary: Option<String>,
    pub tagline: Option<String>,
    pub content_rating: Option<String>,
    pub studio: Option<String>,
    pub rating: Option<f64>,
    pub duration_ms: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub needs_review: bool,
    pub added_at: i64,
    pub genres: Vec<String>,
    /// Free tags (NFO `<tag>`).
    pub tags: Vec<String>,
    /// Every studio or network.
    pub studios: Vec<String>,
    pub countries: Vec<String>,
    /// Ratings from named sources (NFO, MDBList); `rating` stays the main one.
    pub ratings: Vec<super::metadata::ItemRating>,
    /// A trailer page (YouTube/Vimeo).
    pub trailer_url: Option<String>,
    /// Local extras next to the title (`Movie-trailer.mkv`, `Trailers/…`), trailers first.
    pub extras: Vec<ExtraLink>,
    /// TMDB keywords.
    pub keywords: Vec<String>,
    /// `Ended`, `Returning Series`, `Released`, ...
    pub status: Option<String>,
    /// ISO 639-1, e.g. `ko`.
    pub original_language: Option<String>,
    /// Collections the title is in.
    pub collections: Vec<CollectionLink>,
    /// Books and audiobooks: who wrote it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    /// Audiobooks: who reads it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub narrators: Vec<String>,
    /// Books and audiobooks: the series it belongs to (its number is `index`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    /// Artists and albums: what MusicBrainz says (type, country, years, biography source).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<super::music_info::MusicInfo>,
    /// The viewer's own rating, 1–10.
    pub my_rating: Option<i64>,
    pub people: Vec<Credit>,
    pub artwork: Vec<ArtworkInfo>,
    /// A season's or episode's poster and backdrop from its season or show, for the kinds
    /// it has none of itself (the item's own `artwork` is what the editor changes).
    pub inherited_artwork: Vec<ArtworkInfo>,
    pub versions: Vec<Version>,
    pub watch: WatchState,
}

/// A local extra (an item of kind `extra`) that can be played like any title.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExtraLink {
    pub id: ItemId,
    pub title: String,
    /// `trailer`, `featurette`, `behindthescenes`, `deletedscene`, `interview`, `scene`,
    /// `short`, `other`, `theme` (a theme song) or `backdrop` (a backdrop video).
    pub kind: String,
    pub duration_ms: Option<i64>,
    /// The file, for `/api/v1/stream/direct/{partId}` (theme songs, backdrop videos).
    pub part_id: PartId,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CollectionLink {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Credit {
    /// The person; their photo is `GET /api/v1/people/{id}/photo` when [`Self::photo`] is set.
    pub id: i64,
    pub name: String,
    pub role: String,
    pub character: Option<String>,
    /// The photo's original address (TMDB, full size). Prefer [`Self::photo`].
    pub thumb_url: Option<String>,
    /// Whether MBL serves a photo of this person (sized, cached, signed-in only).
    pub photo: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkInfo {
    pub id: ArtworkId,
    pub kind: String,
    /// Content hash once downloaded; pass as `?v=` for immutable caching.
    pub hash: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub blurhash: Option<String>,
    pub palette: Vec<String>,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub id: VersionId,
    pub edition: Option<String>,
    pub container: Option<String>,
    pub bitrate: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub video_codec: Option<String>,
    pub hdr: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<i64>,
    /// How a 3D picture is packed (from the file's metadata or name); absent without video.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stereo_mode: Option<StereoMode>,
    /// Flat, or 180°/360° equirectangular; absent without video.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection: Option<Projection>,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub id: PartId,
    pub size: i64,
    pub duration_ms: Option<i64>,
    pub part_index: i64,
    pub missing: bool,
    pub streams: Vec<Stream>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Stream {
    pub idx: i64,
    pub kind: StreamKind,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub hdr: Option<String>,
    pub channels: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchState {
    pub view_offset_ms: i64,
    pub view_count: i64,
    pub last_viewed_at: Option<i64>,
}

/// Item with versions, people, genres, artwork and the user's watch state. `None` when the
/// item does not exist or is outside the filter.
pub async fn detail(db: &Db, filter: &ItemFilter, id: ItemId) -> Result<Option<ItemDetail>> {
    let Some(i) = sqlx::query!(
        r#"SELECT id AS "id: ItemId", library_id AS "library_id: LibraryId",
                  kind AS "kind: MediaKind", parent_id AS "parent_id: ItemId", title,
                  original_title, year, idx, parent_idx, originally_available_at, summary,
                  tagline, content_rating, studio, rating, duration_ms, tmdb_id, imdb_id,
                  needs_review AS "needs_review: bool", added_at
           FROM media_items WHERE id = ?"#,
        id
    )
    .fetch_optional(&db.read)
    .await?
    else {
        return Ok(None);
    };
    if !filter.allows(i.library_id) || !filter.allows_rating(i.content_rating.as_deref()) {
        return Ok(None);
    }

    let genres = sqlx::query_scalar!(
        "SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id
         WHERE it.item_id = ? AND t.kind = 'genre' ORDER BY t.name",
        id
    )
    .fetch_all(&db.read)
    .await?;

    let tags_of = |kind: &'static str| {
        sqlx::query_scalar::<_, String>(
            "SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id
             WHERE it.item_id = ? AND t.kind = ? ORDER BY t.name",
        )
        .bind(id)
        .bind(kind)
        .fetch_all(&db.read)
    };
    let keywords = tags_of("keyword").await?;
    let (status, original_language): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT status, original_language FROM media_items WHERE id = ?")
            .bind(id)
            .fetch_one(&db.read)
            .await?;
    let collections: Vec<CollectionLink> = sqlx::query_as::<_, (i64, String)>(
        "SELECT c.id, c.name FROM collections c JOIN collection_items ci ON ci.collection_id = c.id
         WHERE ci.item_id = ? ORDER BY c.name",
    )
    .bind(id)
    .fetch_all(&db.read)
    .await?
    .into_iter()
    .map(|(id, name)| CollectionLink { id, name })
    .collect();
    let my_rating: Option<i64> =
        sqlx::query_scalar("SELECT rating FROM user_ratings WHERE user_id = ? AND item_id = ?")
            .bind(filter.user_id)
            .bind(id)
            .fetch_optional(&db.read)
            .await?;
    let (tags, studios, countries) =
        (tags_of("tag").await?, tags_of("studio").await?, tags_of("country").await?);
    let (authors, narrators, series) =
        (tags_of("author").await?, tags_of("narrator").await?, tags_of("series").await?);
    let ratings = super::metadata::ratings(db, id).await?;
    let music = if matches!(i.kind, MediaKind::Artist | MediaKind::Album) {
        super::music_info::get(db, id).await?
    } else {
        None
    };
    let trailer_url: Option<String> =
        sqlx::query_scalar("SELECT trailer_url FROM media_items WHERE id = ?")
            .bind(id)
            .fetch_one(&db.read)
            .await?;
    let extras: Vec<ExtraLink> =
        sqlx::query_as::<_, (i64, String, Option<String>, Option<i64>, i64)>(
            "SELECT i.id, i.title, i.extra_kind, i.duration_ms,
                (SELECT p.id FROM media_versions v JOIN media_parts p ON p.version_id = v.id
                 WHERE v.item_id = i.id AND p.missing_since IS NULL ORDER BY p.id LIMIT 1) AS part
             FROM media_items i
             WHERE i.parent_id = ? AND i.kind = 'extra' AND part IS NOT NULL
             ORDER BY i.extra_kind IS NOT 'trailer', i.sort_title, i.id",
        )
        .bind(id)
        .fetch_all(&db.read)
        .await?
        .into_iter()
        .map(|(id, title, kind, duration_ms, part)| ExtraLink {
            id: ItemId(id),
            title,
            kind: kind.unwrap_or_else(|| "other".into()),
            duration_ms,
            part_id: PartId(part),
        })
        .collect();

    let people = sqlx::query_as!(
        Credit,
        r#"SELECT p.id AS "id!: i64", p.name, ip.role, ip.character, p.thumb_url,
                (p.thumb_url LIKE 'https://image.tmdb.org/t/p/%') AS "photo!: bool"
         FROM item_people ip
         JOIN people p ON p.id = ip.person_id WHERE ip.item_id = ?
         ORDER BY ip.role, ip.ord IS NULL, ip.ord, p.name"#,
        id
    )
    .fetch_all(&db.read)
    .await?;

    let artwork: Vec<ArtworkInfo> = sqlx::query!(
        r#"SELECT id AS "id: ArtworkId", kind, local_hash, width, height, blurhash, palette,
                  selected AS "selected: bool"
           FROM artwork WHERE item_id = ? ORDER BY kind, selected DESC, id"#,
        id
    )
    .fetch_all(&db.read)
    .await?
    .into_iter()
    .map(|a| ArtworkInfo {
        id: a.id,
        kind: a.kind,
        hash: a.local_hash,
        width: a.width,
        height: a.height,
        blurhash: a.blurhash,
        palette: a.palette.as_deref().map(parse_palette).unwrap_or_default(),
        selected: a.selected,
    })
    .collect();

    let mut versions: Vec<Version> = sqlx::query!(
        r#"SELECT v.id AS "id: VersionId", v.edition, v.container, v.bitrate, v.width, v.height,
                  v.video_codec, v.hdr, v.audio_codec, v.audio_channels
           FROM media_versions v WHERE v.item_id = ?1
              OR v.id IN (SELECT version_id FROM item_versions WHERE item_id = ?1)
           ORDER BY v.id"#,
        id
    )
    .fetch_all(&db.read)
    .await?
    .into_iter()
    .map(|v| Version {
        id: v.id,
        edition: v.edition,
        container: v.container,
        bitrate: v.bitrate,
        width: v.width,
        height: v.height,
        video_codec: v.video_codec,
        hdr: v.hdr,
        audio_codec: v.audio_codec,
        audio_channels: v.audio_channels,
        stereo_mode: None,
        projection: None,
        parts: Vec::new(),
    })
    .collect();

    for version in &mut versions {
        let first: Option<(String, String)> = sqlx::query_as(
            "SELECT path, probe FROM media_parts WHERE version_id = ?
             ORDER BY part_index, id LIMIT 1",
        )
        .bind(version.id)
        .fetch_optional(&db.read)
        .await?;
        let layout = first.and_then(|(path, probe)| {
            let info: mbl_probe::MediaInfo = serde_json::from_str(&probe).ok()?;
            Some(info.primary_video()?.layout(&path))
        });
        if let Some((stereo, projection)) = layout {
            version.stereo_mode = Some(stereo);
            version.projection = Some(projection);
        }
    }

    for version in &mut versions {
        let parts = sqlx::query!(
            r#"SELECT id AS "id: PartId", size, duration_ms, part_index, missing_since
               FROM media_parts WHERE version_id = ? ORDER BY part_index, id"#,
            version.id
        )
        .fetch_all(&db.read)
        .await?;
        for p in parts {
            let streams = sqlx::query_as!(
                Stream,
                r#"SELECT idx, kind AS "kind: StreamKind", codec, language, title,
                          is_default AS "is_default: bool", is_forced AS "is_forced: bool",
                          width, height, hdr, channels
                   FROM streams WHERE part_id = ? ORDER BY idx"#,
                p.id
            )
            .fetch_all(&db.read)
            .await?;
            version.parts.push(Part {
                id: p.id,
                size: p.size,
                duration_ms: p.duration_ms,
                part_index: p.part_index,
                missing: p.missing_since.is_some(),
                streams,
            });
        }
    }

    let watch = sqlx::query_as!(
        WatchState,
        "SELECT view_offset_ms, view_count, last_viewed_at FROM watch_state
         WHERE user_id = ? AND item_id = ?",
        filter.user_id,
        id
    )
    .fetch_optional(&db.read)
    .await?
    .unwrap_or_default();

    Ok(Some(ItemDetail {
        id: i.id,
        library_id: i.library_id,
        kind: i.kind,
        parent_id: i.parent_id,
        title: i.title,
        original_title: i.original_title,
        year: i.year,
        idx: i.idx,
        parent_idx: i.parent_idx,
        originally_available_at: i.originally_available_at,
        summary: i.summary,
        tagline: i.tagline,
        content_rating: i.content_rating,
        studio: i.studio,
        rating: i.rating,
        duration_ms: i.duration_ms,
        tmdb_id: i.tmdb_id,
        imdb_id: i.imdb_id,
        needs_review: i.needs_review,
        added_at: i.added_at,
        genres,
        tags,
        studios,
        countries,
        ratings,
        trailer_url,
        extras,
        keywords,
        status,
        original_language,
        collections,
        authors,
        narrators,
        series: series.into_iter().next(),
        music,
        my_rating,
        people,
        inherited_artwork: inherited_artwork(db, i.parent_id, &artwork).await?,
        artwork,
        versions,
        watch,
    }))
}

type ArtworkRow = (i64, Option<String>, Option<i64>, Option<i64>, Option<String>, Option<String>);

/// The nearest ancestor's poster and backdrop for the kinds `own` lacks.
async fn inherited_artwork(
    db: &Db,
    parent: Option<ItemId>,
    own: &[ArtworkInfo],
) -> Result<Vec<ArtworkInfo>> {
    let Some(parent) = parent else { return Ok(Vec::new()) };
    let grandparent: Option<i64> =
        sqlx::query_scalar("SELECT parent_id FROM media_items WHERE id = ?")
            .bind(parent)
            .fetch_optional(&db.read)
            .await?
            .flatten();
    let mut found = Vec::new();
    for kind in ["poster", "backdrop"] {
        if own.iter().any(|a| a.kind == kind) {
            continue;
        }
        let row: Option<ArtworkRow> = sqlx::query_as(
            "SELECT id, local_hash, width, height, blurhash, palette FROM artwork
                 WHERE kind = ? AND item_id IN (?, ?)
                 ORDER BY item_id = ? DESC, selected DESC, local_hash IS NULL, id LIMIT 1",
        )
        .bind(kind)
        .bind(parent)
        .bind(grandparent.unwrap_or(-1))
        .bind(parent)
        .fetch_optional(&db.read)
        .await?;
        if let Some((id, hash, width, height, blurhash, palette)) = row {
            found.push(ArtworkInfo {
                id: ArtworkId(id),
                kind: kind.to_owned(),
                hash,
                width,
                height,
                blurhash,
                palette: palette.as_deref().map(parse_palette).unwrap_or_default(),
                selected: true,
            });
        }
    }
    Ok(found)
}

fn parse_palette(raw: &str) -> Vec<String> {
    if let Ok(arr) = serde_json::from_str::<Vec<String>>(raw) {
        return arr;
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw)
        && let Some(obj) = val.as_object()
    {
        let mut out = Vec::with_capacity(2);
        if let Some(d) = obj.get("dominant").and_then(|v| v.as_str()) {
            out.push(d.to_owned());
        }
        if let Some(v) = obj.get("vibrant").and_then(|v| v.as_str()) {
            out.push(v.to_owned());
        }
        return out;
    }
    Vec::new()
}

/// Raw lyrics stored from the track's tags at scan time (no ACL check; callers must authorize).
pub async fn embedded_lyrics(db: &Db, id: ItemId) -> Result<Option<String>> {
    let lyrics: Option<Option<String>> =
        sqlx::query_scalar("SELECT lyrics FROM media_items WHERE id = ?")
            .bind(id)
            .fetch_optional(&db.read)
            .await?;
    Ok(lyrics.flatten())
}

/// Sets (1–10) or, with `None`, removes a user's own rating.
pub async fn set_my_rating(
    db: &Db,
    user: mbl_core::UserId,
    item: ItemId,
    rating: Option<i64>,
    now: i64,
) -> Result<()> {
    match rating {
        Some(rating) => {
            sqlx::query(
                "INSERT INTO user_ratings (user_id, item_id, rating, rated_at) VALUES (?, ?, ?, ?)
                 ON CONFLICT(user_id, item_id) DO UPDATE SET rating = excluded.rating,
                   rated_at = excluded.rated_at",
            )
            .bind(user)
            .bind(item)
            .bind(rating)
            .bind(now)
            .execute(&db.write)
            .await?;
            sqlx::query("DELETE FROM user_rating_removals WHERE user_id = ? AND item_id = ?")
                .bind(user)
                .bind(item)
                .execute(&db.write)
                .await?;
        }
        None => {
            let removed = sqlx::query("DELETE FROM user_ratings WHERE user_id = ? AND item_id = ?")
                .bind(user)
                .bind(item)
                .execute(&db.write)
                .await?
                .rows_affected();
            // Remembered so a sync removes it on Trakt too.
            if removed > 0 {
                sqlx::query(
                    "INSERT INTO user_rating_removals (user_id, item_id, removed_at) VALUES (?, ?, ?)
                     ON CONFLICT(user_id, item_id) DO UPDATE SET removed_at = excluded.removed_at",
                )
                .bind(user)
                .bind(item)
                .bind(now)
                .execute(&db.write)
                .await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts_query_quotes_terms() {
        assert_eq!(fts_query("the  mat\"rix").as_deref(), Some("\"the\"* \"matrix\"*"));
        assert_eq!(fts_query("  "), None);
        assert_eq!(fts_query("OR NEAR(").as_deref(), Some("\"OR\"* \"NEAR(\"*"));
    }

    #[test]
    fn parses_object_and_array_palettes() {
        assert_eq!(
            parse_palette(r##"{"dominant":"#141414","vibrant":"#dc1e1e"}"##),
            vec!["#141414".to_string(), "#dc1e1e".to_string()]
        );
        assert_eq!(
            parse_palette(r##"["#112233","#445566"]"##),
            vec!["#112233".to_string(), "#445566".to_string()]
        );
    }
}
