//! Smart lists: rules that fill a collection, playlist or virtual channel by themselves.
//!
//! The rules are stored as JSON in `collections.smart_filter` / `playlists.smart_filter` and
//! evaluated for each viewer through the same library ACL and age-rating policy as browsing, so
//! "unwatched" means unwatched by whoever looks and nobody sees titles they may not see.

pub use mbl_core::smart::{DEFAULT_LIMIT, MAX_LIMIT, SmartRules, SmartSort, WatchedRule};
use mbl_core::{ItemId, Result};
use sqlx::{QueryBuilder, Sqlite};

use super::items::{ItemFilter, push_available_series};
use crate::Db;

fn push_genre_match(qb: &mut QueryBuilder<Sqlite>, genres: &[String]) {
    qb.push(
        "EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON t.id = it.tag_id \
         WHERE t.kind = 'genre' AND it.item_id IN (i.id, i.parent_id, \
         (SELECT p.parent_id FROM media_items p WHERE p.id = i.parent_id)) AND LOWER(t.name) IN (",
    );
    let mut sep = qb.separated(", ");
    for g in genres {
        sep.push_bind(g.to_lowercase());
    }
    qb.push("))");
}

/// The episodes under a show, with their watch state for the viewer, as a subquery body.
const SHOW_EPISODES: &str = "SELECT e.id FROM media_items s JOIN media_items e ON e.parent_id = s.id \
     WHERE s.parent_id = i.id AND s.kind = 'season' AND e.kind = 'episode'";

/// Titles that match `rules`, in the rules' order, as `filter`'s viewer may see them.
pub async fn smart_ids(db: &Db, filter: &ItemFilter, rules: &SmartRules) -> Result<Vec<ItemId>> {
    let mut qb = QueryBuilder::<Sqlite>::new(
        "SELECT i.id FROM media_items i \
         LEFT JOIN watch_state w ON w.item_id = i.id AND w.user_id = ",
    );
    qb.push_bind(filter.user_id.0);
    qb.push(" LEFT JOIN user_ratings ur ON ur.item_id = i.id AND ur.user_id = ");
    qb.push_bind(filter.user_id.0);
    qb.push(" WHERE 1 = 1");
    filter.push_acl(&mut qb);
    push_available_series(&mut qb);
    if rules.kinds.is_empty() {
        qb.push(" AND i.kind IN ('movie', 'show')");
    } else {
        qb.push(" AND i.kind IN (");
        let mut sep = qb.separated(", ");
        for kind in &rules.kinds {
            sep.push_bind(*kind);
        }
        qb.push(")");
    }
    if !rules.library_ids.is_empty() {
        qb.push(" AND i.library_id IN (");
        let mut sep = qb.separated(", ");
        for id in &rules.library_ids {
            sep.push_bind(id.0);
        }
        qb.push(")");
    }
    if !rules.genres.is_empty() {
        qb.push(" AND ");
        push_genre_match(&mut qb, &rules.genres);
    }
    if !rules.exclude_genres.is_empty() {
        qb.push(" AND NOT ");
        push_genre_match(&mut qb, &rules.exclude_genres);
    }
    if let Some(from) = rules.year_from {
        qb.push(" AND i.year >= ").push_bind(from);
    }
    if let Some(to) = rules.year_to {
        qb.push(" AND i.year <= ").push_bind(to);
    }
    if let Some(min) = rules.min_rating {
        qb.push(" AND i.rating >= ").push_bind(min);
    }
    if let Some(min) = rules.min_my_rating {
        qb.push(" AND ur.rating >= ").push_bind(min);
    }
    if let Some(days) = rules.added_within_days {
        let since = mbl_core::time::now_ms() - i64::from(days) * 86_400_000;
        qb.push(" AND i.added_at >= ").push_bind(since);
    }
    if let Some(text) = &rules.title_contains {
        let escaped = text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        qb.push(" AND i.title LIKE ")
            .push_bind(format!("%{escaped}%"))
            .push(" ESCAPE '\\' COLLATE NOCASE");
    }
    if !rules.content_ratings.is_empty() {
        qb.push(" AND UPPER(TRIM(i.content_rating)) IN (");
        let mut sep = qb.separated(", ");
        for r in &rules.content_ratings {
            sep.push_bind(r.to_uppercase());
        }
        qb.push(")");
    }
    if let Some(watched) = rules.watched {
        // A show counts by its episodes: unwatched when none is seen, watched when all are.
        let seen = |qb: &mut QueryBuilder<Sqlite>, negate: bool| {
            qb.push(if negate { "NOT EXISTS (" } else { "EXISTS (" });
            qb.push(SHOW_EPISODES);
            qb.push(" AND ");
            qb.push(if negate { "" } else { "NOT " });
            qb.push(
                "EXISTS (SELECT 1 FROM watch_state ws WHERE ws.item_id = e.id AND ws.user_id = ",
            );
            qb.push_bind(filter.user_id.0);
            qb.push(" AND ws.view_count > 0))");
        };
        match watched {
            WatchedRule::Unwatched => {
                qb.push(" AND ((i.kind != 'show' AND COALESCE(w.view_count, 0) = 0) OR (i.kind = 'show' AND NOT EXISTS (");
                qb.push(SHOW_EPISODES);
                qb.push(" AND EXISTS (SELECT 1 FROM watch_state ws WHERE ws.item_id = e.id AND ws.user_id = ");
                qb.push_bind(filter.user_id.0);
                qb.push(" AND ws.view_count > 0))))");
            }
            WatchedRule::Watched => {
                qb.push(" AND ((i.kind != 'show' AND COALESCE(w.view_count, 0) > 0) OR (i.kind = 'show' AND ");
                // Every episode seen: no episode without a view.
                seen(&mut qb, true);
                qb.push("))");
            }
            WatchedRule::InProgress => {
                qb.push(" AND ((i.kind != 'show' AND COALESCE(w.view_offset_ms, 0) > 0 AND COALESCE(w.view_count, 0) = 0) OR (i.kind = 'show' AND ");
                // Some episode unseen and some seen.
                seen(&mut qb, false);
                qb.push(" AND EXISTS (");
                qb.push(SHOW_EPISODES);
                qb.push(" AND EXISTS (SELECT 1 FROM watch_state ws WHERE ws.item_id = e.id AND ws.user_id = ");
                qb.push_bind(filter.user_id.0);
                qb.push(" AND ws.view_count > 0))))");
            }
        }
    }
    let order = match rules.sort {
        SmartSort::AddedDesc => "i.added_at DESC, i.id DESC",
        SmartSort::Title => "i.sort_title COLLATE NOCASE ASC, i.id ASC",
        SmartSort::YearDesc => "i.year IS NULL, i.year DESC, i.sort_title COLLATE NOCASE ASC",
        SmartSort::YearAsc => "i.year IS NULL, i.year ASC, i.sort_title COLLATE NOCASE ASC",
        SmartSort::RatingDesc => "i.rating IS NULL, i.rating DESC, i.sort_title COLLATE NOCASE ASC",
        SmartSort::Episode => {
            "COALESCE((SELECT sh.sort_title FROM media_items se JOIN media_items sh ON sh.id = se.parent_id \
             WHERE se.id = i.parent_id), i.sort_title) COLLATE NOCASE ASC, \
             COALESCE(i.parent_idx, 0) ASC, COALESCE(i.idx, 0) ASC, i.sort_title COLLATE NOCASE ASC"
        }
    };
    qb.push(format!(" ORDER BY {order} LIMIT "));
    qb.push_bind(i64::from(rules.limit()));
    let ids: Vec<i64> = qb.build_query_scalar().fetch_all(&db.read).await?;
    Ok(ids.into_iter().map(ItemId).collect())
}
