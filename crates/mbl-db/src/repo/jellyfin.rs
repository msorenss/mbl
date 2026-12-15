//! Queries for the Jellyfin-compatible API: items across libraries with Jellyfin's filters,
//! favourites and "next up". Access rules are the same as for the web app
//! ([`ItemFilter`]: libraries, age ceiling, shows/seasons without files hidden).

use mbl_core::{ItemId, LibraryId, MediaKind, Result};
use serde::Serialize;
use sqlx::{QueryBuilder, Sqlite};

use super::items::{ItemFilter, push_available_series};
use crate::Db;

/// One item with what a Jellyfin `BaseItemDto` needs (no people or streams).
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct JfItem {
    pub id: i64,
    pub library_id: i64,
    pub kind: MediaKind,
    pub parent_id: Option<i64>,
    pub title: String,
    pub sort_title: String,
    pub original_title: Option<String>,
    pub year: Option<i64>,
    pub idx: Option<i64>,
    pub parent_idx: Option<i64>,
    pub rating: Option<f64>,
    pub duration_ms: Option<i64>,
    pub added_at: i64,
    pub summary: Option<String>,
    pub tagline: Option<String>,
    pub content_rating: Option<String>,
    pub air_date: Option<String>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub status: Option<String>,
    pub parent_title: Option<String>,
    pub parent_kind: Option<MediaKind>,
    pub grandparent_id: Option<i64>,
    pub grandparent_title: Option<String>,
    /// Primary picture: the item's poster (an episode's still first), else its season's or
    /// show's poster.
    pub primary_id: Option<i64>,
    pub primary_hash: Option<String>,
    pub primary_owner: Option<i64>,
    pub backdrop_id: Option<i64>,
    pub backdrop_owner: Option<i64>,
    pub thumb_id: Option<i64>,
    pub logo_id: Option<i64>,
    pub banner_id: Option<i64>,
    pub view_offset_ms: i64,
    pub view_count: i64,
    pub last_viewed_at: Option<i64>,
    pub favorite: bool,
    pub child_count: i64,
    /// Shows and seasons: episodes not watched yet.
    pub unplayed_count: i64,
}

const ART: &str = "ORDER BY selected DESC, local_hash IS NULL, id LIMIT 1";

fn select(filter: &ItemFilter) -> QueryBuilder<Sqlite> {
    select_after("", filter)
}

/// The item select, preceded by `prefix` (e.g. `SELECT COUNT(*) FROM (`).
fn select_after(prefix: &str, filter: &ItemFilter) -> QueryBuilder<Sqlite> {
    let art = |kind: &str, owner: &str| {
        format!("(SELECT id FROM artwork WHERE item_id = {owner} AND kind = '{kind}' {ART})")
    };
    let thumb_ep = format!("CASE WHEN i.kind = 'episode' THEN {} END", art("thumb", "i.id"));
    let mut qb = QueryBuilder::new(format!(
        "{prefix}SELECT i.id, i.library_id, i.kind, i.parent_id, i.title, i.sort_title, \
         i.original_title, i.year, i.idx, i.parent_idx, i.rating, i.duration_ms, i.added_at, \
         i.summary, i.tagline, i.content_rating, i.originally_available_at AS air_date, \
         i.tmdb_id, i.imdb_id, i.status, \
         p.title AS parent_title, p.kind AS parent_kind, p.parent_id AS grandparent_id, \
         g.title AS grandparent_title, \
         pa.id AS primary_id, pa.local_hash AS primary_hash, pa.item_id AS primary_owner, \
         ba.id AS backdrop_id, ba.item_id AS backdrop_owner, \
         {thumb} AS thumb_id, {logo} AS logo_id, {banner} AS banner_id, \
         COALESCE(w.view_offset_ms, 0) AS view_offset_ms, \
         COALESCE(w.view_count, 0) AS view_count, w.last_viewed_at, \
         (f.item_id IS NOT NULL) AS favorite, \
         (SELECT COUNT(*) FROM media_items c WHERE c.parent_id = i.id AND c.kind != 'extra') \
           AS child_count, \
         CASE WHEN i.kind IN ('show', 'season') THEN \
           (SELECT COUNT(*) FROM media_items e LEFT JOIN watch_state ew \
              ON ew.item_id = e.id AND ew.user_id = {user} \
            WHERE e.kind = 'episode' AND COALESCE(ew.view_count, 0) = 0 \
              AND (e.parent_id = i.id OR e.parent_id IN \
                   (SELECT s.id FROM media_items s WHERE s.parent_id = i.id)) \
              AND EXISTS (SELECT 1 FROM media_parts mp WHERE mp.missing_since IS NULL \
                AND mp.version_id IN (SELECT v.id FROM media_versions v WHERE v.item_id = e.id \
                  UNION ALL SELECT iv.version_id FROM item_versions iv WHERE iv.item_id = e.id))) \
         ELSE 0 END AS unplayed_count \
         FROM media_items i \
         LEFT JOIN media_items p ON p.id = i.parent_id \
         LEFT JOIN media_items g ON g.id = p.parent_id \
         LEFT JOIN artwork pa ON pa.id = COALESCE({thumb_ep}, {poster}, {poster_p}, {poster_g}) \
         LEFT JOIN artwork ba ON ba.id = COALESCE({bd}, {bd_p}, {bd_g}) \
         LEFT JOIN watch_state w ON w.item_id = i.id AND w.user_id = {user} \
         LEFT JOIN favorites f ON f.item_id = i.id AND f.user_id = {user} \
         WHERE 1 = 1",
        thumb = art("thumb", "i.id"),
        logo = art("logo", "i.id"),
        banner = art("banner", "i.id"),
        poster = art("poster", "i.id"),
        poster_p = art("poster", "i.parent_id"),
        poster_g = art("poster", "p.parent_id"),
        bd = art("backdrop", "i.id"),
        bd_p = art("backdrop", "i.parent_id"),
        bd_g = art("backdrop", "p.parent_id"),
        // The user id is an integer we own, not input; inlined so the text can be reused.
        user = filter.user_id.0,
    ));
    filter.push_acl(&mut qb);
    push_available_series(&mut qb);
    qb
}

/// Where items are looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Every library the viewer may see.
    Everywhere,
    Library(LibraryId),
    Item(ItemId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JfSort {
    Name,
    Added,
    Premiere,
    Year,
    Rating,
    Runtime,
    Played,
    PlayCount,
    Random,
    /// Season/episode/track order.
    Index,
}

/// Jellyfin's `GET /Items` filters that MBL can answer.
#[derive(Debug, Clone, Default)]
pub struct JfQuery {
    pub scope: Option<Scope>,
    /// Search below `scope` at any depth (otherwise only its direct children).
    pub recursive: bool,
    pub kinds: Vec<MediaKind>,
    pub exclude_kinds: Vec<MediaKind>,
    pub ids: Vec<ItemId>,
    pub search: Option<String>,
    pub played: Option<bool>,
    pub resumable: bool,
    pub favorite: Option<bool>,
    pub genres: Vec<String>,
    pub years: Vec<i64>,
    pub person: Option<i64>,
    pub name_starts_with: Option<String>,
    pub sort: Vec<(JfSort, bool)>,
    pub start: u32,
    pub limit: Option<u32>,
}

/// The most items one call returns (Jellyfin clients page with `Limit`).
pub const MAX_PAGE: u32 = 500;

fn push_where(qb: &mut QueryBuilder<Sqlite>, q: &JfQuery) {
    match q.scope.unwrap_or(Scope::Everywhere) {
        Scope::Everywhere => {
            if !q.recursive {
                qb.push(" AND i.parent_id IS NULL");
            }
        }
        Scope::Library(library) => {
            qb.push(" AND i.library_id = ").push_bind(library.0);
            if !q.recursive {
                qb.push(" AND i.parent_id IS NULL");
            }
        }
        Scope::Item(parent) => {
            if q.recursive {
                qb.push(" AND (i.parent_id = ")
                    .push_bind(parent.0)
                    .push(" OR p.parent_id = ")
                    .push_bind(parent.0)
                    .push(")");
            } else {
                qb.push(" AND i.parent_id = ").push_bind(parent.0);
            }
        }
    }
    if q.kinds.is_empty() {
        qb.push(" AND i.kind NOT IN ('extra', 'collection')");
    } else {
        qb.push(" AND i.kind IN (");
        let mut sep = qb.separated(", ");
        for kind in &q.kinds {
            sep.push_bind(*kind);
        }
        qb.push(")");
    }
    if !q.exclude_kinds.is_empty() {
        qb.push(" AND i.kind NOT IN (");
        let mut sep = qb.separated(", ");
        for kind in &q.exclude_kinds {
            sep.push_bind(*kind);
        }
        qb.push(")");
    }
    if !q.ids.is_empty() {
        qb.push(" AND i.id IN (");
        let mut sep = qb.separated(", ");
        for id in &q.ids {
            sep.push_bind(id.0);
        }
        qb.push(")");
    }
    if let Some(term) = q.search.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        let like = format!("%{}%", escape_like(term));
        qb.push(" AND (i.title LIKE ")
            .push_bind(like.clone())
            .push(" ESCAPE '\\' OR i.original_title LIKE ")
            .push_bind(like)
            .push(" ESCAPE '\\')");
    }
    if let Some(prefix) = q.name_starts_with.as_deref().filter(|t| !t.is_empty()) {
        qb.push(" AND i.sort_title LIKE ")
            .push_bind(format!("{}%", escape_like(prefix)))
            .push(" ESCAPE '\\'");
    }
    match q.played {
        Some(true) => {
            qb.push(" AND COALESCE(w.view_count, 0) > 0");
        }
        Some(false) => {
            qb.push(" AND COALESCE(w.view_count, 0) = 0");
        }
        None => {}
    }
    if q.resumable {
        qb.push(" AND COALESCE(w.view_offset_ms, 0) > 0");
    }
    match q.favorite {
        Some(true) => {
            qb.push(" AND f.item_id IS NOT NULL");
        }
        Some(false) => {
            qb.push(" AND f.item_id IS NULL");
        }
        None => {}
    }
    for genre in &q.genres {
        qb.push(
            " AND EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON t.id = it.tag_id \
             WHERE it.item_id = i.id AND t.kind = 'genre' AND t.name = ",
        )
        .push_bind(genre.clone())
        .push(" COLLATE NOCASE)");
    }
    if !q.years.is_empty() {
        qb.push(" AND i.year IN (");
        let mut sep = qb.separated(", ");
        for year in &q.years {
            sep.push_bind(*year);
        }
        qb.push(")");
    }
    if let Some(person) = q.person {
        qb.push(
            " AND EXISTS (SELECT 1 FROM item_people ip WHERE ip.item_id = i.id AND ip.person_id = ",
        )
        .push_bind(person)
        .push(")");
    }
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

fn push_order(qb: &mut QueryBuilder<Sqlite>, sort: &[(JfSort, bool)]) {
    qb.push(" ORDER BY ");
    for (sort, descending) in sort {
        let column = match sort {
            JfSort::Name => "i.sort_title COLLATE NOCASE",
            JfSort::Added => "i.added_at",
            JfSort::Premiere => "COALESCE(i.originally_available_at, i.year)",
            JfSort::Year => "i.year",
            JfSort::Rating => "i.rating",
            JfSort::Runtime => "i.duration_ms",
            JfSort::Played => "w.last_viewed_at",
            JfSort::PlayCount => "COALESCE(w.view_count, 0)",
            JfSort::Random => "random()",
            JfSort::Index => "i.parent_idx, i.idx",
        };
        if *sort == JfSort::Index {
            let dir = if *descending { " DESC" } else { "" };
            qb.push(format!("i.parent_idx{dir}, i.idx{dir}, "));
            continue;
        }
        qb.push(column);
        qb.push(if *descending { " DESC, " } else { ", " });
    }
    qb.push("i.sort_title COLLATE NOCASE, i.id");
}

/// One page of items and how many match in total.
pub async fn query(db: &Db, filter: &ItemFilter, q: &JfQuery) -> Result<(Vec<JfItem>, i64)> {
    let mut count = select_after("SELECT COUNT(*) FROM (", filter);
    push_where(&mut count, q);
    count.push(")");
    let total: i64 = count.build_query_scalar().fetch_one(&db.read).await?;

    let mut qb = select(filter);
    push_where(&mut qb, q);
    push_order(&mut qb, &q.sort);
    let limit = q.limit.unwrap_or(MAX_PAGE).min(MAX_PAGE);
    qb.push(" LIMIT ").push_bind(i64::from(limit)).push(" OFFSET ").push_bind(i64::from(q.start));
    let rows = qb.build_query_as::<JfItem>().fetch_all(&db.read).await?;
    Ok((rows, total))
}

/// Items by id, in the order asked, leaving out those the viewer may not see.
pub async fn by_ids(db: &Db, filter: &ItemFilter, ids: &[ItemId]) -> Result<Vec<JfItem>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut qb = select(filter);
    qb.push(" AND i.id IN (");
    let mut sep = qb.separated(", ");
    for id in ids {
        sep.push_bind(id.0);
    }
    qb.push(")");
    let rows = qb.build_query_as::<JfItem>().fetch_all(&db.read).await?;
    Ok(ids.iter().filter_map(|id| rows.iter().find(|r| r.id == id.0).cloned()).collect())
}

/// Started films and episodes, most recent first ("Continue watching").
pub async fn resume(
    db: &Db,
    filter: &ItemFilter,
    library: Option<LibraryId>,
    kinds: &[MediaKind],
    limit: u32,
) -> Result<Vec<JfItem>> {
    let mut qb = select(filter);
    qb.push(" AND COALESCE(w.view_offset_ms, 0) > 0");
    if let Some(library) = library {
        qb.push(" AND i.library_id = ").push_bind(library.0);
    }
    qb.push(" AND i.kind IN (");
    let mut sep = qb.separated(", ");
    let default = [MediaKind::Movie, MediaKind::Episode];
    for kind in if kinds.is_empty() { &default[..] } else { kinds } {
        sep.push_bind(*kind);
    }
    qb.push(") ORDER BY w.last_viewed_at DESC LIMIT ").push_bind(i64::from(limit.min(MAX_PAGE)));
    Ok(qb.build_query_as::<JfItem>().fetch_all(&db.read).await?)
}

/// Recently added titles: films, shows by their newest episode, albums.
pub async fn latest(
    db: &Db,
    filter: &ItemFilter,
    library: Option<LibraryId>,
    kinds: &[MediaKind],
    played: Option<bool>,
    limit: u32,
) -> Result<Vec<JfItem>> {
    let mut qb = select(filter);
    if let Some(library) = library {
        qb.push(" AND i.library_id = ").push_bind(library.0);
    }
    qb.push(" AND i.kind IN (");
    let mut sep = qb.separated(", ");
    let default = [MediaKind::Movie, MediaKind::Episode, MediaKind::Album, MediaKind::Photo];
    for kind in if kinds.is_empty() { &default[..] } else { kinds } {
        sep.push_bind(*kind);
    }
    qb.push(")");
    match played {
        Some(true) => {
            qb.push(" AND COALESCE(w.view_count, 0) > 0");
        }
        Some(false) => {
            qb.push(" AND COALESCE(w.view_count, 0) = 0");
        }
        None => {}
    }
    qb.push(" ORDER BY i.added_at DESC, i.id DESC LIMIT ")
        .push_bind(i64::from(limit.min(MAX_PAGE)));
    Ok(qb.build_query_as::<JfItem>().fetch_all(&db.read).await?)
}

/// For each show the viewer has watched something of: the first unwatched episode after
/// the last watched one (Jellyfin's "Next up"), most recently watched show first.
pub async fn next_up(
    db: &Db,
    filter: &ItemFilter,
    show: Option<ItemId>,
    limit: u32,
) -> Result<Vec<JfItem>> {
    // The last watched episode per show, by when it was watched.
    let mut shows = QueryBuilder::<Sqlite>::new(
        "SELECT s.parent_id AS show_id, MAX(w.last_viewed_at) AS at \
         FROM watch_state w JOIN media_items e ON e.id = w.item_id AND e.kind = 'episode' \
         JOIN media_items s ON s.id = e.parent_id \
         WHERE w.view_count > 0 AND w.user_id = ",
    );
    shows.push_bind(filter.user_id.0);
    if let Some(show) = show {
        shows.push(" AND s.parent_id = ").push_bind(show.0);
    }
    shows
        .push(" GROUP BY s.parent_id ORDER BY at DESC LIMIT ")
        .push_bind(i64::from(limit.min(100)));
    let found: Vec<(i64, Option<i64>)> = shows.build_query_as().fetch_all(&db.read).await?;

    let mut out = Vec::new();
    for (show_id, _) in found {
        // Episodes in order; the next one after the furthest watched that is unwatched.
        let mut qb = select(filter);
        qb.push(" AND i.kind = 'episode' AND p.parent_id = ")
            .push_bind(show_id)
            .push(" AND COALESCE(p.idx, 1) != 0 ORDER BY p.idx, i.idx, i.id");
        let episodes = qb.build_query_as::<JfItem>().fetch_all(&db.read).await?;
        let last = episodes.iter().rposition(|e| e.view_count > 0);
        let next = match last {
            Some(i) => episodes[i + 1..].iter().find(|e| e.view_count == 0),
            None => None,
        };
        if let Some(next) = next {
            out.push(next.clone());
        }
    }
    Ok(out)
}

pub async fn set_favorite(db: &Db, user: i64, item: ItemId, favorite: bool) -> Result<()> {
    if favorite {
        sqlx::query(
            "INSERT INTO favorites (user_id, item_id, created_at) VALUES (?, ?, ?) \
             ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(item.0)
        .bind(mbl_core::time::now_ms())
        .execute(&db.write)
        .await?;
    } else {
        sqlx::query("DELETE FROM favorites WHERE user_id = ? AND item_id = ?")
            .bind(user)
            .bind(item.0)
            .execute(&db.write)
            .await?;
    }
    Ok(())
}

/// Genres used by items the viewer may see, with how many items have each.
/// The names of these genres (tags of kind genre); unknown ids are left out.
pub async fn genre_names(db: &Db, ids: &[i64]) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for id in ids {
        let name: Option<String> =
            sqlx::query_scalar("SELECT name FROM tags WHERE id = ? AND kind = 'genre'")
                .bind(id)
                .fetch_optional(&db.read)
                .await?;
        names.extend(name);
    }
    Ok(names)
}

pub async fn genres(
    db: &Db,
    filter: &ItemFilter,
    library: Option<LibraryId>,
    kinds: &[MediaKind],
) -> Result<Vec<(i64, String, i64)>> {
    let mut qb = QueryBuilder::<Sqlite>::new(
        "SELECT t.id, t.name, COUNT(DISTINCT i.id) FROM item_tags it \
         JOIN tags t ON t.id = it.tag_id AND t.kind = 'genre' \
         JOIN media_items i ON i.id = it.item_id \
         LEFT JOIN media_items p ON p.id = i.parent_id WHERE 1 = 1",
    );
    filter.push_acl(&mut qb);
    if let Some(library) = library {
        qb.push(" AND i.library_id = ").push_bind(library.0);
    }
    if !kinds.is_empty() {
        qb.push(" AND i.kind IN (");
        let mut sep = qb.separated(", ");
        for kind in kinds {
            sep.push_bind(*kind);
        }
        qb.push(")");
    }
    qb.push(" GROUP BY t.id ORDER BY t.name COLLATE NOCASE");
    Ok(qb.build_query_as().fetch_all(&db.read).await?)
}

/// A person by id, if credited in a library the viewer may see.
pub async fn person(
    db: &Db,
    filter: &ItemFilter,
    person: i64,
) -> Result<Option<(i64, String, bool)>> {
    let mut qb = QueryBuilder::<Sqlite>::new(
        "SELECT p.id, p.name, (p.thumb_url LIKE 'https://image.tmdb.org/t/p/%') FROM people p \
         WHERE p.id = ",
    );
    qb.push_bind(person);
    qb.push(
        " AND EXISTS (SELECT 1 FROM item_people ip JOIN media_items i ON i.id = ip.item_id \
         WHERE ip.person_id = p.id",
    );
    filter.push_acl(&mut qb);
    qb.push(")");
    Ok(qb.build_query_as().fetch_optional(&db.read).await?)
}

/// People credited in libraries the viewer may see, matching a name.
pub async fn people(
    db: &Db,
    filter: &ItemFilter,
    search: Option<&str>,
    limit: u32,
) -> Result<Vec<(i64, String, bool)>> {
    let mut qb = QueryBuilder::<Sqlite>::new(
        "SELECT p.id, p.name, (p.thumb_url LIKE 'https://image.tmdb.org/t/p/%') FROM people p \
         WHERE EXISTS (SELECT 1 FROM item_people ip JOIN media_items i ON i.id = ip.item_id \
         WHERE ip.person_id = p.id",
    );
    filter.push_acl(&mut qb);
    qb.push(")");
    if let Some(term) = search.map(str::trim).filter(|t| !t.is_empty()) {
        qb.push(" AND p.name LIKE ")
            .push_bind(format!("%{}%", escape_like(term)))
            .push(" ESCAPE '\\'");
    }
    qb.push(" ORDER BY p.name COLLATE NOCASE LIMIT ").push_bind(i64::from(limit.min(MAX_PAGE)));
    Ok(qb.build_query_as().fetch_all(&db.read).await?)
}
