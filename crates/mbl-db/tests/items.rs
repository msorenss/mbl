#![allow(clippy::unwrap_used)]

use camino::Utf8PathBuf;
use mbl_core::{Actor, ItemId, LibraryAccess, LibraryId, MediaKind, UserId};
use mbl_db::repo::items::{self, ItemFilter, ListQuery, SortField, SortOrder};
use mbl_db::{Db, DbOptions};

struct Fixture {
    db: Db,
    _dir: tempfile::TempDir,
    movies: LibraryId,
    shows: LibraryId,
    heat: ItemId,
    ep: Vec<ItemId>,
}

async fn exec(db: &Db, sql: &str) -> i64 {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&db.write)
        .await
        .unwrap()
        .last_insert_rowid()
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let path = Utf8PathBuf::from_path_buf(dir.path().join("t.db")).unwrap();
    let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
    exec(&db, "INSERT INTO users (id, username, display_name, password_hash, created_at) VALUES (1, 'u', 'u', 'x', 0)").await;
    let movies =
        exec(&db, "INSERT INTO libraries (name, kind, created_at) VALUES ('Movies', 'movie', 0)")
            .await;
    let shows =
        exec(&db, "INSERT INTO libraries (name, kind, created_at) VALUES ('Shows', 'show', 0)")
            .await;

    let mut ids = Vec::new();
    for (title, year, added, rating) in
        [("Heat", 1995, 30, 8.3), ("Alien", 1979, 10, 8.5), ("The Matrix", 1999, 20, 8.7)]
    {
        let sort = title.trim_start_matches("The ").to_lowercase();
        ids.push(exec(&db, &format!(
            "INSERT INTO media_items (library_id, kind, title, sort_title, year, rating, added_at, updated_at)
             VALUES ({movies}, 'movie', '{title}', '{sort}', {year}, {rating}, {added}, 0)"
        )).await);
    }
    let heat = ids[0];
    exec(&db, "INSERT INTO tags (id, kind, name) VALUES (1, 'genre', 'Crime')").await;
    exec(&db, &format!("INSERT INTO item_tags (item_id, tag_id) VALUES ({heat}, 1)")).await;
    exec(&db, "INSERT INTO people (id, name) VALUES (1, 'Al Pacino')").await;
    exec(&db, &format!("INSERT INTO item_people (item_id, person_id, role, character, ord) VALUES ({heat}, 1, 'actor', 'Vincent Hanna', 0)")).await;
    exec(&db, &format!("INSERT INTO artwork (item_id, kind, local_hash, blurhash, palette, selected) VALUES ({heat}, 'poster', 'abc', 'LKO2', '[\"#112233\"]', 1)")).await;
    let v = exec(&db, &format!("INSERT INTO media_versions (item_id, container, width, height, video_codec) VALUES ({heat}, 'mkv', 1920, 1080, 'h264')")).await;
    let p = exec(&db, &format!("INSERT INTO media_parts (version_id, path, size, mtime, probe) VALUES ({v}, '/m/heat.mkv', 100, 0, '{{}}')")).await;
    exec(&db, &format!("INSERT INTO streams (part_id, idx, kind, codec, language) VALUES ({p}, 0, 'video', 'h264', NULL), ({p}, 1, 'audio', 'aac', 'eng')")).await;

    let show = exec(&db, &format!("INSERT INTO media_items (library_id, kind, title, sort_title, added_at, updated_at) VALUES ({shows}, 'show', 'Severance', 'severance', 40, 0)")).await;
    let season = exec(&db, &format!("INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, idx, added_at, updated_at) VALUES ({shows}, 'season', {show}, 'Season 1', 'season 1', 1, 40, 0)")).await;
    let mut ep = Vec::new();
    for n in 1..=3 {
        ep.push(ItemId(exec(&db, &format!("INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, idx, parent_idx, added_at, updated_at) VALUES ({shows}, 'episode', {season}, 'Episode {n}', 'episode {n}', {n}, 1, 40, 0)")).await));
        let version = exec(
            &db,
            &format!("INSERT INTO media_versions (item_id) VALUES ({})", ep.last().unwrap().0),
        )
        .await;
        exec(&db, &format!("INSERT INTO media_parts (version_id, path, size, mtime, probe) VALUES ({version}, '/s/episode{n}.mkv', 100, 0, '{{}}')")).await;
    }
    // Episode 1 watched, Heat half-way.
    exec(&db, &format!("INSERT INTO watch_state (user_id, item_id, view_count, last_viewed_at) VALUES (1, {}, 1, 100)", ep[0].0)).await;
    exec(&db, &format!("INSERT INTO watch_state (user_id, item_id, view_offset_ms, last_viewed_at) VALUES (1, {heat}, 60000, 200)")).await;

    Fixture {
        db,
        _dir: dir,
        movies: LibraryId(movies),
        shows: LibraryId(shows),
        heat: ItemId(heat),
        ep,
    }
}

fn user(access: LibraryAccess) -> ItemFilter {
    ItemFilter::for_user(&Actor {
        user_id: UserId(1),
        is_admin: false,
        library_access: access,
        is_managed: false,
        content_rating_ceiling: None,
    })
}

fn titles(items: &[items::ItemSummary]) -> Vec<&str> {
    items.iter().map(|i| i.title.as_str()).collect()
}

#[tokio::test]
async fn list_sorts_filters_and_paginates() {
    let f = fixture().await;
    let all = user(LibraryAccess::All);
    let q = ListQuery { limit: 2, ..Default::default() };
    let page = items::list(&f.db, &all, f.movies, &q).await.unwrap();
    assert_eq!(titles(&page.items), ["Alien", "Heat"]);
    let next = ListQuery { cursor: page.next_cursor.clone(), ..q };
    let page2 = items::list(&f.db, &all, f.movies, &next).await.unwrap();
    assert_eq!(titles(&page2.items), ["The Matrix"]);
    assert!(page2.next_cursor.is_none());

    let by_year = ListQuery {
        sort: SortField::Year,
        order: Some(SortOrder::Asc),
        limit: 10,
        ..Default::default()
    };
    assert_eq!(
        titles(&items::list(&f.db, &all, f.movies, &by_year).await.unwrap().items),
        ["Alien", "Heat", "The Matrix"]
    );
    // A title without a year or a rating comes last, whichever way the list is turned, also
    // when it is read in pages.
    sqlx::query("UPDATE media_items SET year = NULL, rating = NULL WHERE title = 'Heat'")
        .execute(&f.db.write)
        .await
        .unwrap();
    sqlx::query("UPDATE media_items SET rating = 7.5 WHERE title IN ('Alien', 'The Matrix')")
        .execute(&f.db.write)
        .await
        .unwrap();
    for sort in [SortField::Year, SortField::Rating] {
        for order in [SortOrder::Asc, SortOrder::Desc] {
            let mut q = ListQuery { sort, order: Some(order), limit: 2, ..Default::default() };
            let first = items::list(&f.db, &all, f.movies, &q).await.unwrap();
            assert!(!titles(&first.items).contains(&"Heat"), "{sort:?} {order:?}");
            q.cursor = first.next_cursor;
            let last = items::list(&f.db, &all, f.movies, &q).await.unwrap();
            assert_eq!(titles(&last.items), ["Heat"], "{sort:?} {order:?}");
        }
    }

    let crime = ListQuery { genre: Some("crime".into()), limit: 10, ..Default::default() };
    let hits = items::list(&f.db, &all, f.movies, &crime).await.unwrap().items;
    assert_eq!(titles(&hits), ["Heat"]);
    assert_eq!(hits[0].poster_hash.as_deref(), Some("abc"));
    assert_eq!(hits[0].view_offset_ms, 60000);

    let unwatched = ListQuery {
        kind: Some(MediaKind::Episode),
        unwatched: true,
        limit: 10,
        ..Default::default()
    };
    assert_eq!(
        titles(&items::list(&f.db, &all, f.shows, &unwatched).await.unwrap().items),
        ["Episode 2", "Episode 3"]
    );
}

#[tokio::test]
async fn detail_includes_versions_people_artwork_and_watch_state() {
    let f = fixture().await;
    let d = items::detail(&f.db, &user(LibraryAccess::All), f.heat).await.unwrap().unwrap();
    assert_eq!(d.genres, ["Crime"]);
    assert_eq!(d.people[0].character.as_deref(), Some("Vincent Hanna"));
    assert_eq!(d.artwork[0].palette, ["#112233"]);
    assert_eq!(d.versions[0].parts[0].streams.len(), 2);
    assert_eq!(d.watch.view_offset_ms, 60000);
}

#[tokio::test]
async fn library_acl_hides_items_everywhere() {
    let f = fixture().await;
    let shows_only = user(LibraryAccess::Only(vec![f.shows]));
    assert!(items::detail(&f.db, &shows_only, f.heat).await.unwrap().is_none());
    assert!(items::search(&f.db, &shows_only, "heat", 10).await.unwrap().is_empty());
    assert!(items::continue_watching(&f.db, &shows_only, 20).await.unwrap().is_empty());
    assert!(
        items::list(&f.db, &shows_only, f.movies, &ListQuery { limit: 10, ..Default::default() })
            .await
            .unwrap()
            .items
            .is_empty()
    );
}

#[tokio::test]
async fn search_and_hubs() {
    let f = fixture().await;
    let all = user(LibraryAccess::All);
    assert_eq!(titles(&items::search(&f.db, &all, "matr", 10).await.unwrap()), ["The Matrix"]);
    assert_eq!(items::search(&f.db, &all, "episode", 2).await.unwrap().len(), 2);
    assert_eq!(titles(&items::continue_watching(&f.db, &all, 20).await.unwrap()), ["Heat"]);
    let next = items::up_next(&f.db, &all, 20).await.unwrap();
    assert_eq!(next.iter().map(|i| i.id).collect::<Vec<_>>(), [f.ep[1]]);
    assert_eq!(
        titles(&items::recently_added(&f.db, &all, f.movies, 2).await.unwrap()),
        ["Heat", "The Matrix"]
    );
}

#[tokio::test]
async fn series_browse_and_up_next_require_available_video() {
    let f = fixture().await;
    let all = user(LibraryAccess::All);
    // Episode 3 shares episode 2's file, as with an S01E02E03 release.
    exec(&f.db, &format!("DELETE FROM media_versions WHERE item_id = {}", f.ep[2].0)).await;
    exec(&f.db, &format!("INSERT INTO item_versions (item_id, version_id) SELECT {}, id FROM media_versions WHERE item_id = {}", f.ep[2].0, f.ep[1].0)).await;
    exec(
        &f.db,
        &format!("UPDATE watch_state SET item_id = {} WHERE item_id = {}", f.ep[1].0, f.ep[0].0),
    )
    .await;
    let next = items::up_next(&f.db, &all, 20).await.unwrap();
    assert_eq!(next.iter().map(|i| i.id).collect::<Vec<_>>(), [f.ep[2]]);

    exec(&f.db, "UPDATE media_parts SET missing_since = 300 WHERE path LIKE '/s/%'").await;
    assert!(items::up_next(&f.db, &all, 20).await.unwrap().is_empty());
    assert!(items::recently_added(&f.db, &all, f.shows, 20).await.unwrap().is_empty());
    assert!(items::search(&f.db, &all, "severance", 10).await.unwrap().is_empty());
    assert!(
        items::list(&f.db, &all, f.shows, &ListQuery::default()).await.unwrap().items.is_empty()
    );
}

#[tokio::test]
async fn episodes_show_the_show_artwork_when_they_have_none() {
    let f = fixture().await;
    let all = user(LibraryAccess::All);
    let show_id: i64 = sqlx::query_scalar("SELECT id FROM media_items WHERE kind = 'show'")
        .fetch_one(&f.db.read)
        .await
        .unwrap();
    let poster = exec(&f.db, &format!("INSERT INTO artwork (item_id, kind, local_hash, selected) VALUES ({show_id}, 'poster', 'p1', 1)")).await;
    let backdrop = exec(&f.db, &format!("INSERT INTO artwork (item_id, kind, local_hash, selected) VALUES ({show_id}, 'backdrop', 'b1', 1)")).await;

    let next = items::up_next(&f.db, &all, 20).await.unwrap();
    assert_eq!(next[0].poster_id.map(|a| a.0), Some(poster));
    assert_eq!(next[0].backdrop_id.map(|a| a.0), Some(backdrop));

    // An episode's own still wins over the show's backdrop.
    let still = exec(&f.db, &format!("INSERT INTO artwork (item_id, kind, local_hash, selected) VALUES ({}, 'backdrop', 'e2', 1)", f.ep[1].0)).await;
    let next = items::up_next(&f.db, &all, 20).await.unwrap();
    assert_eq!(next[0].backdrop_id.map(|a| a.0), Some(still));
    assert_eq!(next[0].poster_id.map(|a| a.0), Some(poster));
}

#[tokio::test]
async fn episodes_carry_their_still_overview_air_date_and_the_show_artwork() {
    let f = fixture().await;
    let all = user(LibraryAccess::All);
    let (show_id, season_id): (i64, i64) = sqlx::query_as(
        "SELECT s.id, se.id FROM media_items s JOIN media_items se ON se.parent_id = s.id \
         WHERE s.kind = 'show' AND se.kind = 'season' LIMIT 1",
    )
    .fetch_one(&f.db.read)
    .await
    .unwrap();
    let ep = f.ep[0].0;
    exec(&f.db, &format!("UPDATE media_items SET summary = 'Mark wakes up.', originally_available_at = '2022-02-18' WHERE id = {ep}")).await;
    exec(&f.db, &format!("UPDATE media_items SET summary = 'A show.' WHERE id = {show_id}")).await;
    let poster = exec(&f.db, &format!("INSERT INTO artwork (item_id, kind, local_hash, selected) VALUES ({show_id}, 'poster', 'p1', 1)")).await;
    let backdrop = exec(&f.db, &format!("INSERT INTO artwork (item_id, kind, local_hash, selected) VALUES ({show_id}, 'backdrop', 'b1', 1)")).await;
    let season_poster = exec(&f.db, &format!("INSERT INTO artwork (item_id, kind, local_hash, selected) VALUES ({season_id}, 'poster', 's1', 1)")).await;
    let still = exec(&f.db, &format!("INSERT INTO artwork (item_id, kind, local_hash, selected) VALUES ({ep}, 'thumb', 't1', 1)")).await;

    let children = items::children(&f.db, &all, mbl_core::ItemId(season_id)).await.unwrap();
    let row = children.iter().find(|c| c.id.0 == ep).unwrap();
    assert_eq!(row.thumb_id.map(|a| a.0), Some(still));
    assert_eq!(row.summary.as_deref(), Some("Mark wakes up."));
    assert_eq!(row.air_date.as_deref(), Some("2022-02-18"));
    // Only episodes carry the overview in lists.
    let shows = items::list(&f.db, &all, f.shows, &ListQuery::default()).await.unwrap();
    assert!(shows.items.iter().all(|s| s.summary.is_none() && s.air_date.is_none()));

    // The episode page gets the season's poster (nearest) and the show's backdrop.
    let detail = items::detail(&f.db, &all, mbl_core::ItemId(ep)).await.unwrap().unwrap();
    let inherited: Vec<(String, i64)> =
        detail.inherited_artwork.iter().map(|a| (a.kind.clone(), a.id.0)).collect();
    assert_eq!(
        inherited,
        vec![("poster".to_owned(), season_poster), ("backdrop".to_owned(), backdrop)]
    );
    assert!(detail.artwork.iter().all(|a| a.kind == "thumb"));
    // A show has no parent to inherit from.
    let show = items::detail(&f.db, &all, mbl_core::ItemId(show_id)).await.unwrap().unwrap();
    assert!(show.inherited_artwork.is_empty());
    assert!(show.artwork.iter().any(|a| a.id.0 == poster));
}

/// Browse (SQL) and detail (Rust) must agree on every known and unknown label.
#[tokio::test]
async fn age_limits_in_browse_match_the_rating_table() {
    let f = fixture().await;
    let mut labels: Vec<Option<String>> =
        mbl_core::actor::RATING_LEVELS.iter().map(|(key, _)| Some((*key).to_owned())).collect();
    labels.extend(
        [
            None,
            Some(""),
            Some(" "),
            Some("PG-13"),
            Some("TV-MA"),
            Some("Btl"),
            Some("FSK 16"),
            Some("odd"),
        ]
        .into_iter()
        .map(|l| l.map(str::to_owned)),
    );
    let mut expected_titles = Vec::new();
    for (n, label) in labels.iter().enumerate() {
        let title = format!("Rated {n:03}");
        sqlx::query(
            "INSERT INTO media_items (library_id, kind, title, sort_title, content_rating, added_at, updated_at)
             VALUES (?, 'movie', ?, ?, ?, 0, 0)",
        )
        .bind(f.movies)
        .bind(&title)
        .bind(title.to_lowercase())
        .bind(label)
        .execute(&f.db.write)
        .await
        .unwrap();
        expected_titles.push((title, label.clone()));
    }
    for ceiling in ["G", "PG", "PG-13", "R", "NC-17"] {
        let filter = ItemFilter::for_user(&Actor {
            user_id: UserId(1),
            is_admin: false,
            library_access: LibraryAccess::All,
            is_managed: true,
            content_rating_ceiling: Some(ceiling.into()),
        });
        let q = ListQuery { limit: 500, ..Default::default() };
        let shown = items::list(&f.db, &filter, f.movies, &q).await.unwrap().items;
        let shown: Vec<&str> =
            titles(&shown).into_iter().filter(|t| t.starts_with("Rated ")).collect();
        let want: Vec<&str> = expected_titles
            .iter()
            .filter(|(_, label)| filter.allows_rating(label.as_deref()))
            .map(|(t, _)| t.as_str())
            .collect();
        assert_eq!(shown, want, "ceiling {ceiling}");
    }
}

#[tokio::test]
async fn own_ratings_sort_filter_and_stay_private() {
    let f = fixture().await;
    let all = user(LibraryAccess::All);
    let alien: i64 = sqlx::query_scalar("SELECT id FROM media_items WHERE title = 'Alien'")
        .fetch_one(&f.db.read)
        .await
        .unwrap();
    items::set_my_rating(&f.db, UserId(1), f.heat, Some(9), 1).await.unwrap();
    items::set_my_rating(&f.db, UserId(1), ItemId(alien), Some(6), 1).await.unwrap();

    let by_mine = ListQuery { sort: SortField::MyRating, limit: 10, ..Default::default() };
    let listed = items::list(&f.db, &all, f.movies, &by_mine).await.unwrap().items;
    assert_eq!(titles(&listed), ["Heat", "Alien", "The Matrix"], "unrated last");
    assert_eq!(listed[0].my_rating, Some(9));
    let ascending = ListQuery { order: Some(SortOrder::Asc), ..by_mine.clone() };
    let listed = items::list(&f.db, &all, f.movies, &ascending).await.unwrap().items;
    assert_eq!(titles(&listed), ["Alien", "Heat", "The Matrix"], "unrated last either way");
    let good = ListQuery { min_my_rating: Some(8), limit: 10, ..Default::default() };
    assert_eq!(titles(&items::list(&f.db, &all, f.movies, &good).await.unwrap().items), ["Heat"]);
    let detail = items::detail(&f.db, &all, f.heat).await.unwrap().unwrap();
    assert_eq!(detail.my_rating, Some(9));

    // Another user sees no rating; removing it clears it.
    let other = ItemFilter::for_user(&Actor {
        user_id: UserId(2),
        is_admin: false,
        library_access: LibraryAccess::All,
        is_managed: false,
        content_rating_ceiling: None,
    });
    assert_eq!(items::detail(&f.db, &other, f.heat).await.unwrap().unwrap().my_rating, None);
    items::set_my_rating(&f.db, UserId(1), f.heat, None, 2).await.unwrap();
    assert_eq!(items::detail(&f.db, &all, f.heat).await.unwrap().unwrap().my_rating, None);
}
