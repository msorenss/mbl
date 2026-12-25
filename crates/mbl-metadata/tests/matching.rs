#![allow(clippy::unwrap_used)]

use std::path::Path;

use camino::Utf8PathBuf;
use mbl_core::events::EventBus;
use mbl_core::{ItemId, LibraryId, LibraryKind, MediaKind, time::now_ms};
use mbl_db::repo::libraries::LibrariesRepo;
use mbl_db::repo::media::{self, NewItem, NewPart, VersionSummary};
use mbl_db::{Db, DbOptions};
use mbl_metadata::{Matcher, TmdbClient, TmdbConfig};
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct Env {
    db: Db,
    dir: tempfile::TempDir,
    lib: LibraryId,
}

async fn env(kind: LibraryKind) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let db_path = Utf8PathBuf::from_path_buf(dir.path().join("mbl.db")).unwrap();
    let db = Db::connect(&db_path, &DbOptions::default()).await.unwrap();
    let root = dir.path().join("media");
    std::fs::create_dir_all(&root).unwrap();
    let lib = LibrariesRepo::new(db.clone())
        .insert("Lib", kind, &[root.to_str().unwrap().to_owned()], now_ms())
        .await
        .unwrap();
    Env { db, dir, lib }
}

fn item<'a>(
    lib: LibraryId,
    kind: MediaKind,
    parent: Option<ItemId>,
    title: &'a str,
) -> NewItem<'a> {
    NewItem {
        library_id: lib,
        kind: Some(kind),
        parent_id: parent,
        title,
        sort_title: title,
        year: None,
        idx: None,
        parent_idx: None,
        originally_available_at: None,
        tmdb_id: None,
        tvdb_id: None,
        imdb_id: None,
        duration_ms: None,
    }
}

/// Create an item with one file at `rel` (relative to the media root).
async fn with_file(e: &Env, new: NewItem<'_>, rel: &str) -> ItemId {
    let file = e.dir.path().join("media").join(rel);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"video").unwrap();
    let mut tx = e.db.write.begin().await.unwrap();
    let id = media::insert_item(&mut tx, &new, now_ms()).await.unwrap();
    let v = media::insert_version(&mut tx, id, &VersionSummary::default()).await.unwrap();
    media::insert_part(
        &mut tx,
        &NewPart {
            version_id: v,
            path: file.to_str().unwrap(),
            size: 5,
            mtime: 0,
            quick_hash: None,
            duration_ms: None,
            probe: "{}",
            chapters: "[]",
            part_index: 0,
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    id
}

async fn client(server: &MockServer) -> TmdbClient {
    let mut config = TmdbConfig::new("test-key", "en-US");
    config.base_url = server.uri();
    TmdbClient::new(config).unwrap()
}

fn heat_details() -> serde_json::Value {
    json!({
        "id": 949, "title": "Heat", "original_title": "Heat",
        "overview": "Obsessive master thief Neil McCauley...", "tagline": "A Los Angeles Crime Saga",
        "release_date": "1995-12-15", "vote_average": 7.9,
        "genres": [{ "id": 80, "name": "Crime" }, { "id": 18, "name": "Drama" }],
        "production_companies": [{ "name": "Regency Enterprises" }],
        "poster_path": "/heat.jpg", "backdrop_path": "/heat-bg.jpg", "imdb_id": "tt0113277",
        "credits": {
            "cast": [
                { "id": 1158, "name": "Al Pacino", "character": "Vincent Hanna", "profile_path": "/al.jpg" },
                { "id": 380, "name": "Robert De Niro", "character": "Neil McCauley" }
            ],
            "crew": [
                { "id": 638, "name": "Michael Mann", "job": "Director" },
                { "id": 9, "name": "Someone", "job": "Gaffer" }
            ]
        }
    })
}

async fn row(db: &Db, id: ItemId) -> (String, Option<String>, Option<i64>, Option<f64>, i64) {
    sqlx::query_as("SELECT title, summary, tmdb_id, match_confidence, needs_review FROM media_items WHERE id = ?")
        .bind(id)
        .fetch_one(&db.read)
        .await
        .unwrap()
}

#[tokio::test]
async fn movie_is_matched_via_search() {
    let e = env(LibraryKind::Movie).await;
    let mut new = item(e.lib, MediaKind::Movie, None, "Heat");
    new.year = Some(1995);
    let id = with_file(&e, new, "Heat (1995)/Heat (1995).mkv").await;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search/movie"))
        .and(query_param("query", "Heat"))
        .and(query_param("year", "1995"))
        .and(query_param("api_key", "test-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "results": [
            { "id": 1, "title": "Heat Wave", "release_date": "2022-01-01" },
            { "id": 949, "title": "Heat", "original_title": "Heat", "release_date": "1995-12-15" }
        ]})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/movie/949"))
        .respond_with(ResponseTemplate::new(200).set_body_json(heat_details()))
        .expect(1)
        .mount(&server)
        .await;

    let matcher = Matcher::new(e.db.clone(), Some(client(&server).await), EventBus::default());
    matcher.match_item(id).await.unwrap();

    let (title, summary, tmdb, confidence, review) = row(&e.db, id).await;
    assert_eq!(title, "Heat");
    assert!(summary.unwrap().starts_with("Obsessive"));
    assert_eq!(tmdb, Some(949));
    assert!(confidence.unwrap() > 0.95);
    assert_eq!(review, 0);

    let people: Vec<(String, String)> = sqlx::query_as(
        "SELECT p.name, ip.role FROM item_people ip JOIN people p ON p.id = ip.person_id WHERE ip.item_id = ? ORDER BY ip.ord",
    )
    .bind(id)
    .fetch_all(&e.db.read)
    .await
    .unwrap();
    assert_eq!(people.len(), 3, "two actors + director, gaffer ignored: {people:?}");
    let genres: Vec<String> = sqlx::query_scalar(
        "SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id WHERE it.item_id = ? AND t.kind = 'genre' ORDER BY t.name",
    )
    .bind(id)
    .fetch_all(&e.db.read)
    .await
    .unwrap();
    assert_eq!(genres, ["Crime", "Drama"]);
    let poster: String = sqlx::query_scalar(
        "SELECT source_url FROM artwork WHERE item_id = ? AND kind = 'poster' AND selected = 1",
    )
    .bind(id)
    .fetch_one(&e.db.read)
    .await
    .unwrap();
    assert_eq!(poster, "https://image.tmdb.org/t/p/original/heat.jpg");
}

#[tokio::test]
async fn low_confidence_needs_review_and_locked_fields_survive() {
    let e = env(LibraryKind::Movie).await;
    let mut new = item(e.lib, MediaKind::Movie, None, "Big Test");
    new.year = Some(2020);
    let id = with_file(&e, new, "Big Test (2020)/Big Test (2020).mkv").await;
    sqlx::query("UPDATE media_items SET locked_fields = '[\"title\"]' WHERE id = ?")
        .bind(id)
        .execute(&e.db.write)
        .await
        .unwrap();

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search/movie"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "results": [
            { "id": 5, "title": "Totally Unrelated", "release_date": "1980-01-01" }
        ]})))
        .mount(&server)
        .await;

    let matcher = Matcher::new(e.db.clone(), Some(client(&server).await), EventBus::default());
    matcher.match_item(id).await.unwrap();
    let (title, _, tmdb, confidence, review) = row(&e.db, id).await;
    assert_eq!(title, "Big Test");
    assert_eq!(tmdb, None);
    assert!(confidence.unwrap() < 0.85);
    assert_eq!(review, 1);
}

#[tokio::test]
async fn nfo_id_skips_search_and_nfo_values_win() {
    let e = env(LibraryKind::Movie).await;
    let id =
        with_file(&e, item(e.lib, MediaKind::Movie, None, "heat"), "Heat (1995)/Heat (1995).mkv")
            .await;
    let dir = e.dir.path().join("media/Heat (1995)");
    std::fs::write(
        dir.join("Heat (1995).nfo"),
        "<movie><title>Heat (Director's Cut)</title><uniqueid type=\"tmdb\">949</uniqueid></movie>",
    )
    .unwrap();
    std::fs::write(dir.join("poster.jpg"), b"jpg").unwrap();

    let server = MockServer::start().await;
    Mock::given(path("/search/movie"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(path("/movie/949"))
        .respond_with(ResponseTemplate::new(200).set_body_json(heat_details()))
        .expect(1)
        .mount(&server)
        .await;

    let matcher = Matcher::new(e.db.clone(), Some(client(&server).await), EventBus::default());
    matcher.match_item(id).await.unwrap();
    let (title, summary, tmdb, confidence, _) = row(&e.db, id).await;
    assert_eq!(title, "Heat (Director's Cut)", "NFO title beats TMDB");
    assert!(summary.is_some(), "TMDB fills fields the NFO lacks");
    assert_eq!((tmdb, confidence), (Some(949), Some(1.0)));
    let posters: Vec<String> = sqlx::query_scalar(
        "SELECT source_url FROM artwork WHERE item_id = ? AND kind = 'poster' ORDER BY id",
    )
    .bind(id)
    .fetch_all(&e.db.read)
    .await
    .unwrap();
    assert!(posters[0].starts_with("file:") && posters[0].ends_with("poster.jpg"), "{posters:?}");
    assert_eq!(posters.len(), 2);
}

#[tokio::test]
async fn without_api_key_only_local_metadata_is_used() {
    let e = env(LibraryKind::Movie).await;
    let id =
        with_file(&e, item(e.lib, MediaKind::Movie, None, "Heat"), "Heat (1995)/movie.mkv").await;
    std::fs::write(
        e.dir.path().join("media/Heat (1995)/movie.nfo"),
        "<movie><title>Heat</title><plot>Local plot</plot><genre>Crime</genre></movie>",
    )
    .unwrap();
    Matcher::new(e.db.clone(), None, EventBus::default()).match_item(id).await.unwrap();
    let (_, summary, tmdb, confidence, review) = row(&e.db, id).await;
    assert_eq!(summary.as_deref(), Some("Local plot"));
    assert_eq!((tmdb, confidence, review), (None, None, 0));
}

#[tokio::test]
async fn show_and_episodes_are_matched() {
    let e = env(LibraryKind::Show).await;
    let show =
        with_file(&e, item(e.lib, MediaKind::Show, None, "Test Show"), "Test Show/show.keep").await;
    let mut tx = e.db.write.begin().await.unwrap();
    let mut season = item(e.lib, MediaKind::Season, Some(show), "Season 1");
    season.idx = Some(1);
    let season_id = media::insert_item(&mut tx, &season, now_ms()).await.unwrap();
    let mut ep = item(e.lib, MediaKind::Episode, Some(season_id), "Episode 1");
    ep.idx = Some(1);
    let ep_id = media::insert_item(&mut tx, &ep, now_ms()).await.unwrap();
    tx.commit().await.unwrap();

    let server = MockServer::start().await;
    Mock::given(path("/search/tv"))
        .and(query_param("query", "Test Show"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "results": [
            { "id": 77, "name": "Test Show", "first_air_date": "2019-02-01" }
        ]})))
        .mount(&server)
        .await;
    Mock::given(path("/tv/77"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 77, "name": "Test Show", "overview": "A show.", "first_air_date": "2019-02-01",
            "genres": [{ "name": "Comedy" }], "networks": [{ "name": "MBL TV" }],
            "external_ids": { "imdb_id": "tt7777", "tvdb_id": 7777 }
        })))
        .mount(&server)
        .await;
    Mock::given(path("/tv/77/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "overview": "First season.", "poster_path": "/s1.jpg",
            "episodes": [{ "episode_number": 1, "name": "Pilot", "overview": "It begins.", "air_date": "2019-02-01", "still_path": "/e1.jpg" }]
        })))
        .mount(&server)
        .await;

    let matcher = Matcher::new(e.db.clone(), Some(client(&server).await), EventBus::default());
    matcher.match_item(show).await.unwrap();

    let (_, summary, tmdb, _, _) = row(&e.db, show).await;
    assert_eq!((summary.as_deref(), tmdb), (Some("A show."), Some(77)));
    let tvdb: Option<i64> = sqlx::query_scalar("SELECT tvdb_id FROM media_items WHERE id = ?")
        .bind(show)
        .fetch_one(&e.db.read)
        .await
        .unwrap();
    assert_eq!(tvdb, Some(7777));
    let (title, summary, _, _, _) = row(&e.db, ep_id).await;
    assert_eq!((title.as_str(), summary.as_deref()), ("Pilot", Some("It begins.")));
    let still: String =
        sqlx::query_scalar("SELECT source_url FROM artwork WHERE item_id = ? AND kind = 'thumb'")
            .bind(ep_id)
            .fetch_one(&e.db.read)
            .await
            .unwrap();
    assert!(still.ends_with("/e1.jpg"));
}

#[tokio::test]
async fn responses_are_cached_on_disk() {
    let server = MockServer::start().await;
    Mock::given(path("/search/movie"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "results": [] })))
        .expect(1)
        .mount(&server)
        .await;
    let cache = tempfile::tempdir().unwrap();
    let mut config = TmdbConfig::new("k", "en-US");
    config.base_url = server.uri();
    config.cache_dir = Some(cache.path().to_path_buf());
    let c = TmdbClient::new(config).unwrap();
    assert!(c.search_movie("Nothing", None).await.unwrap().is_empty());
    assert!(c.search_movie("Nothing", None).await.unwrap().is_empty());
    assert!(std::fs::read_dir(cache.path()).unwrap().count() == 1);
    assert!(!Path::new(cache.path()).join("missing").exists());
}

#[tokio::test]
async fn bad_api_key_is_an_external_error() {
    let server = MockServer::start().await;
    Mock::given(path("/search/movie"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let err = client(&server).await.search_movie("x", None).await.unwrap_err();
    assert!(matches!(err, mbl_core::Error::External(_)), "{err:?}");
}

async fn content_rating(db: &Db, id: ItemId) -> Option<String> {
    sqlx::query_scalar("SELECT content_rating FROM media_items WHERE id = ?")
        .bind(id)
        .fetch_one(&db.read)
        .await
        .unwrap()
}

fn heat_with_certifications() -> serde_json::Value {
    let mut details = heat_details();
    details["release_dates"] = json!({ "results": [
        { "iso_3166_1": "SE", "release_dates": [{ "certification": "15", "type": 3 }] },
        { "iso_3166_1": "US", "release_dates": [
            { "certification": "", "type": 1 },
            { "certification": "NR", "type": 5 },
            { "certification": "R", "type": 3 }
        ] }
    ]});
    details
}

#[tokio::test]
async fn movie_gets_the_certification_for_the_chosen_country() {
    for (country, want) in [("US", "R"), ("SE", "15"), ("FR", "R")] {
        let e = env(LibraryKind::Movie).await;
        let mut new = item(e.lib, MediaKind::Movie, None, "Heat");
        new.tmdb_id = Some(949);
        let id = with_file(&e, new, "Heat (1995)/Heat (1995).mkv").await;
        let server = MockServer::start().await;
        Mock::given(path("/movie/949"))
            .and(query_param("append_to_response", "credits,release_dates,keywords,videos,images"))
            .respond_with(ResponseTemplate::new(200).set_body_json(heat_with_certifications()))
            .expect(1)
            .mount(&server)
            .await;
        let mut config = TmdbConfig::new("test-key", "en-US");
        config.base_url = server.uri();
        config.certification_country = country.into();
        let matcher =
            Matcher::new(e.db.clone(), Some(TmdbClient::new(config).unwrap()), EventBus::default());
        matcher.match_item(id).await.unwrap();
        assert_eq!(content_rating(&e.db, id).await.as_deref(), Some(want), "country {country}");
    }
}

#[tokio::test]
async fn locked_certification_is_kept() {
    let e = env(LibraryKind::Movie).await;
    let mut new = item(e.lib, MediaKind::Movie, None, "Heat");
    new.tmdb_id = Some(949);
    let id = with_file(&e, new, "Heat (1995)/Heat (1995).mkv").await;
    sqlx::query(
        "UPDATE media_items SET content_rating = 'PG', locked_fields = '[\"content_rating\"]' WHERE id = ?",
    )
    .bind(id)
    .execute(&e.db.write)
    .await
    .unwrap();
    let server = MockServer::start().await;
    Mock::given(path("/movie/949"))
        .respond_with(ResponseTemplate::new(200).set_body_json(heat_with_certifications()))
        .mount(&server)
        .await;
    let matcher = Matcher::new(e.db.clone(), Some(client(&server).await), EventBus::default());
    matcher.match_item(id).await.unwrap();
    assert_eq!(content_rating(&e.db, id).await.as_deref(), Some("PG"));
}

#[tokio::test]
async fn show_rating_reaches_seasons_and_episodes() {
    let e = env(LibraryKind::Show).await;
    let show =
        with_file(&e, item(e.lib, MediaKind::Show, None, "Test Show"), "Test Show/show.keep").await;
    let mut tx = e.db.write.begin().await.unwrap();
    let mut season = item(e.lib, MediaKind::Season, Some(show), "Season 1");
    season.idx = Some(1);
    let season_id = media::insert_item(&mut tx, &season, now_ms()).await.unwrap();
    let mut ep = item(e.lib, MediaKind::Episode, Some(season_id), "Episode 1");
    ep.idx = Some(1);
    let ep_id = media::insert_item(&mut tx, &ep, now_ms()).await.unwrap();
    let mut locked = item(e.lib, MediaKind::Episode, Some(season_id), "Episode 2");
    locked.idx = Some(2);
    let locked_id = media::insert_item(&mut tx, &locked, now_ms()).await.unwrap();
    tx.commit().await.unwrap();
    sqlx::query(
        "UPDATE media_items SET content_rating = 'TV-PG', locked_fields = '[\"content_rating\"]' WHERE id = ?",
    )
    .bind(locked_id)
    .execute(&e.db.write)
    .await
    .unwrap();

    let server = MockServer::start().await;
    Mock::given(path("/tv/77"))
        .and(query_param(
            "append_to_response",
            "credits,external_ids,content_ratings,keywords,videos,images",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 77, "name": "Test Show", "first_air_date": "2019-02-01",
            "content_ratings": { "results": [
                { "iso_3166_1": "DE", "rating": "16" },
                { "iso_3166_1": "US", "rating": "TV-MA" }
            ] }
        })))
        .mount(&server)
        .await;
    Mock::given(path("/tv/77/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "episodes": [] })))
        .mount(&server)
        .await;
    sqlx::query("UPDATE media_items SET tmdb_id = 77 WHERE id = ?")
        .bind(show)
        .execute(&e.db.write)
        .await
        .unwrap();

    let matcher = Matcher::new(e.db.clone(), Some(client(&server).await), EventBus::default());
    matcher.match_item(show).await.unwrap();
    for id in [show, season_id, ep_id] {
        assert_eq!(content_rating(&e.db, id).await.as_deref(), Some("TV-MA"));
    }
    assert_eq!(content_rating(&e.db, locked_id).await.as_deref(), Some("TV-PG"));

    // An episode found by a later scan starts with the season's rating.
    let mut tx = e.db.write.begin().await.unwrap();
    let mut later = item(e.lib, MediaKind::Episode, Some(season_id), "Episode 3");
    later.idx = Some(3);
    let later_id = media::insert_item(&mut tx, &later, now_ms()).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(content_rating(&e.db, later_id).await.as_deref(), Some("TV-MA"));
}

#[tokio::test]
async fn nfo_certification_uses_the_country_setting() {
    let e = env(LibraryKind::Movie).await;
    let id =
        with_file(&e, item(e.lib, MediaKind::Movie, None, "Heat"), "Heat (1995)/Heat (1995).mkv")
            .await;
    std::fs::write(
        e.dir.path().join("media/Heat (1995)/Heat (1995).nfo"),
        "<movie><title>Heat</title><mpaa>US:Rated R / SE:15</mpaa></movie>",
    )
    .unwrap();
    let matcher = Matcher::new(e.db.clone(), None, EventBus::default());
    matcher.match_item(id).await.unwrap();
    assert_eq!(content_rating(&e.db, id).await.as_deref(), Some("R"));

    mbl_db::repo::settings::SettingsRepo::new(e.db.clone())
        .set("metadata_certification_country", "se")
        .await
        .unwrap();
    matcher.match_item(id).await.unwrap();
    assert_eq!(content_rating(&e.db, id).await.as_deref(), Some("15"));
}

async fn tags(db: &Db, id: ItemId, kind: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id
         WHERE it.item_id = ? AND t.kind = ? ORDER BY t.name",
    )
    .bind(id)
    .bind(kind)
    .fetch_all(&db.read)
    .await
    .unwrap()
}

#[tokio::test]
async fn full_nfo_fields_are_stored() {
    let e = env(LibraryKind::Movie).await;
    let id =
        with_file(&e, item(e.lib, MediaKind::Movie, None, "Heat"), "Heat (1995)/Heat.mkv").await;
    std::fs::write(
        e.dir.path().join("media/Heat (1995)/Heat.nfo"),
        r#"<movie><title>Heat</title><plot>Local plot</plot>
            <ratings><rating name="imdb" max="10"><value>8.3</value><votes>712345</votes></rating>
              <rating name="tomatometerallcritics" max="100"><value>83</value></rating></ratings>
            <tag>heist</tag><studio>Warner Bros.</studio><studio>Regency</studio>
            <country>United States of America</country>
            <set><name>Michael Mann Collection</name></set>
            <trailer>https://www.youtube.com/watch?v=0xbBLiYCIo8</trailer>
            <lockdata>true</lockdata></movie>"#,
    )
    .unwrap();
    Matcher::new(e.db.clone(), None, EventBus::default()).match_item(id).await.unwrap();

    let ratings = mbl_db::repo::metadata::ratings(&e.db, id).await.unwrap();
    let got: Vec<(&str, f64, &str)> =
        ratings.iter().map(|r| (r.source.as_str(), r.value, r.provider.as_str())).collect();
    assert_eq!(got, [("imdb", 8.3, "nfo"), ("rt_critics", 83.0, "nfo")]);
    assert_eq!(tags(&e.db, id, "tag").await, ["heist"]);
    assert_eq!(tags(&e.db, id, "studio").await, ["Regency", "Warner Bros."]);
    assert_eq!(tags(&e.db, id, "country").await, ["United States of America"]);
    let (trailer, locked): (Option<String>, String) =
        sqlx::query_as("SELECT trailer_url, locked_fields FROM media_items WHERE id = ?")
            .bind(id)
            .fetch_one(&e.db.read)
            .await
            .unwrap();
    assert_eq!(trailer.as_deref(), Some("https://www.youtube.com/watch?v=0xbBLiYCIo8"));
    assert!(locked.contains("\"title\"") && locked.contains("\"summary\""), "{locked}");
    let collection: (String, String) = sqlx::query_as(
        "SELECT c.name, c.auto_source FROM collections c
         JOIN collection_items ci ON ci.collection_id = c.id WHERE ci.item_id = ?",
    )
    .bind(id)
    .fetch_one(&e.db.read)
    .await
    .unwrap();
    assert_eq!(collection, ("Michael Mann Collection".into(), "nfo".into()));

    // Matching again (the NFO changed its set) moves the title to the new collection only.
    std::fs::write(
        e.dir.path().join("media/Heat (1995)/Heat.nfo"),
        "<movie><title>Heat</title><set>Crime Classics</set></movie>",
    )
    .unwrap();
    Matcher::new(e.db.clone(), None, EventBus::default()).match_item(id).await.unwrap();
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT c.name FROM collections c JOIN collection_items ci ON ci.collection_id = c.id
         WHERE ci.item_id = ?",
    )
    .bind(id)
    .fetch_all(&e.db.read)
    .await
    .unwrap();
    assert_eq!(names, ["Crime Classics"]);
}

#[tokio::test]
async fn nfo_modes_only_and_ignore() {
    let e = env(LibraryKind::Movie).await;
    let id =
        with_file(&e, item(e.lib, MediaKind::Movie, None, "Heat"), "Heat (1995)/movie.mkv").await;
    std::fs::write(
        e.dir.path().join("media/Heat (1995)/movie.nfo"),
        "<movie><title>Heat</title><plot>Local plot</plot><uniqueid type=\"tmdb\">949</uniqueid></movie>",
    )
    .unwrap();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/movie/949"))
        .respond_with(ResponseTemplate::new(200).set_body_json(heat_details()))
        .mount(&server)
        .await;
    let repo = LibrariesRepo::new(e.db.clone());
    let matcher = Matcher::new(e.db.clone(), Some(client(&server).await), EventBus::default());

    // `only`: TMDB is never asked.
    repo.set_nfo_mode(e.lib, mbl_db::repo::metadata::NfoMode::Only).await.unwrap();
    matcher.match_item(id).await.unwrap();
    assert!(server.received_requests().await.unwrap().is_empty());
    let (_, summary, _, _, _) = row(&e.db, id).await;
    assert_eq!(summary.as_deref(), Some("Local plot"));

    // `ignore`: the NFO is not read, so TMDB is searched by the file's title.
    Mock::given(path("/search/movie"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "results": [
            { "id": 949, "title": "Heat", "release_date": "1995-12-15" }
        ]})))
        .mount(&server)
        .await;
    repo.set_nfo_mode(e.lib, mbl_db::repo::metadata::NfoMode::Ignore).await.unwrap();
    assert_eq!(
        repo.get(e.lib).await.unwrap().unwrap().nfo_mode,
        mbl_db::repo::metadata::NfoMode::Ignore
    );
    matcher.match_item(id).await.unwrap();
    let (_, summary, tmdb, _, _) = row(&e.db, id).await;
    assert_eq!(
        (summary.as_deref(), tmdb),
        (Some("Obsessive master thief Neil McCauley..."), Some(949))
    );
}

#[tokio::test]
async fn episode_and_season_nfos_win_over_tmdb_and_work_without_it() {
    let e = env(LibraryKind::Show).await;
    let show =
        with_file(&e, item(e.lib, MediaKind::Show, None, "Test Show"), "Test Show/show.keep").await;
    let mut season = item(e.lib, MediaKind::Season, Some(show), "Season 1");
    season.idx = Some(1);
    let mut tx = e.db.write.begin().await.unwrap();
    let season_id = media::insert_item(&mut tx, &season, now_ms()).await.unwrap();
    tx.commit().await.unwrap();
    let mut first = item(e.lib, MediaKind::Episode, Some(season_id), "Episode 1");
    first.idx = Some(1);
    let ep1 = with_file(&e, first, "Test Show/Season 1/Test Show S01E01-E02.mkv").await;
    let mut second = item(e.lib, MediaKind::Episode, Some(season_id), "Episode 2");
    second.idx = Some(2);
    let ep2 = with_file(&e, second, "Test Show/Season 1/Test Show S01E02.mkv").await;
    std::fs::write(
        e.dir.path().join("media/Test Show/Season 1/season.nfo"),
        "<season><plot>The local season.</plot></season>",
    )
    .unwrap();
    // One file holding episodes 1 and 2: each episode takes its own block.
    std::fs::write(
        e.dir.path().join("media/Test Show/Season 1/Test Show S01E01-E02.nfo"),
        "<episodedetails><title>Local One</title><season>1</season><episode>1</episode></episodedetails>\n\
         <episodedetails><title>Local Two</title><season>1</season><episode>2</episode></episodedetails>",
    )
    .unwrap();
    std::fs::write(
        e.dir.path().join("media/Test Show/Season 1/Test Show S01E02.nfo"),
        "<episodedetails><plot>Local plot two.</plot><tag>finale</tag></episodedetails>",
    )
    .unwrap();

    // Without TMDB the local files are used on their own.
    Matcher::new(e.db.clone(), None, EventBus::default()).match_item(show).await.unwrap();
    let (title, _, _, _, _) = row(&e.db, ep1).await;
    assert_eq!(title, "Local One");
    let (_, summary, _, _, _) = row(&e.db, season_id).await;
    assert_eq!(summary.as_deref(), Some("The local season."));

    // With TMDB, local values still win field by field; TMDB fills the rest.
    let server = MockServer::start().await;
    Mock::given(path("/search/tv"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "results": [
            { "id": 77, "name": "Test Show", "first_air_date": "2019-02-01" }
        ]})))
        .mount(&server)
        .await;
    Mock::given(path("/tv/77"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 77, "name": "Test Show", "overview": "A show.", "first_air_date": "2019-02-01"
        })))
        .mount(&server)
        .await;
    Mock::given(path("/tv/77/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "overview": "TMDB season.",
            "episodes": [
                { "episode_number": 1, "name": "Pilot", "overview": "It begins." },
                { "episode_number": 2, "name": "Second", "overview": "TMDB two." }
            ]
        })))
        .mount(&server)
        .await;
    Matcher::new(e.db.clone(), Some(client(&server).await), EventBus::default())
        .match_item(show)
        .await
        .unwrap();
    let (title, summary, _, _, _) = row(&e.db, ep1).await;
    assert_eq!((title.as_str(), summary.as_deref()), ("Local One", Some("It begins.")));
    let (title, summary, _, _, _) = row(&e.db, ep2).await;
    assert_eq!((title.as_str(), summary.as_deref()), ("Second", Some("Local plot two.")));
    assert_eq!(tags(&e.db, ep2, "tag").await, ["finale"]);
    let (_, summary, _, _, _) = row(&e.db, season_id).await;
    assert_eq!(summary.as_deref(), Some("The local season."));
}

async fn artwork(db: &Db, id: ItemId, kind: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT source_url FROM artwork WHERE item_id = ? AND kind = ? ORDER BY id")
        .bind(id)
        .bind(kind)
        .fetch_all(&db.read)
        .await
        .unwrap()
}

#[tokio::test]
async fn local_season_posters_episode_thumbs_and_logos_come_first() {
    let e = env(LibraryKind::Show).await;
    let show =
        with_file(&e, item(e.lib, MediaKind::Show, None, "Test Show"), "Test Show/show.keep").await;
    let mut season = item(e.lib, MediaKind::Season, Some(show), "Season 1");
    season.idx = Some(1);
    let mut tx = e.db.write.begin().await.unwrap();
    let season_id = media::insert_item(&mut tx, &season, now_ms()).await.unwrap();
    tx.commit().await.unwrap();
    let mut first = item(e.lib, MediaKind::Episode, Some(season_id), "Episode 1");
    first.idx = Some(1);
    let ep1 = with_file(&e, first, "Test Show/Season 1/Test Show S01E01.mkv").await;
    let media = e.dir.path().join("media/Test Show");
    for f in ["clearlogo.png", "banner.jpg", "season01-poster.jpg"] {
        std::fs::write(media.join(f), b"x").unwrap();
    }
    std::fs::write(media.join("Season 1/Test Show S01E01-thumb.jpg"), b"x").unwrap();

    let server = MockServer::start().await;
    Mock::given(path("/search/tv"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "results": [
            { "id": 77, "name": "Test Show", "first_air_date": "2019-02-01" }
        ]})))
        .mount(&server)
        .await;
    Mock::given(path("/tv/77"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 77, "name": "Test Show", "overview": "A show.", "first_air_date": "2019-02-01"
        })))
        .mount(&server)
        .await;
    Mock::given(path("/tv/77/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "poster_path": "/s1.jpg",
            "episodes": [{ "episode_number": 1, "name": "Pilot", "still_path": "/e1.jpg" }]
        })))
        .mount(&server)
        .await;
    Matcher::new(e.db.clone(), Some(client(&server).await), EventBus::default())
        .match_item(show)
        .await
        .unwrap();

    let logos = artwork(&e.db, show, "logo").await;
    assert!(logos.len() == 1 && logos[0].ends_with("clearlogo.png"), "{logos:?}");
    assert_eq!(artwork(&e.db, show, "banner").await.len(), 1);
    let posters = artwork(&e.db, season_id, "poster").await;
    assert!(
        posters[0].ends_with("season01-poster.jpg") && posters[1].ends_with("/s1.jpg"),
        "{posters:?}"
    );
    let thumbs = artwork(&e.db, ep1, "thumb").await;
    assert!(
        thumbs[0].ends_with("S01E01-thumb.jpg") && thumbs[1].ends_with("/e1.jpg"),
        "{thumbs:?}"
    );
    let selected: String = sqlx::query_scalar(
        "SELECT source_url FROM artwork WHERE item_id = ? AND kind = 'thumb' AND selected = 1",
    )
    .bind(ep1)
    .fetch_one(&e.db.read)
    .await
    .unwrap();
    assert!(selected.starts_with("file:"), "the local still is chosen");
}

#[tokio::test]
async fn tmdb_details_language_fallback_and_episode_credits() {
    let e = env(LibraryKind::Movie).await;
    let id =
        with_file(&e, item(e.lib, MediaKind::Movie, None, "Heat"), "Heat (1995)/movie.mkv").await;
    sqlx::query("UPDATE media_items SET tmdb_id = 949 WHERE id = ?")
        .bind(id)
        .execute(&e.db.write)
        .await
        .unwrap();
    let server = MockServer::start().await;
    let mut swedish = heat_details();
    swedish["overview"] = json!("");
    swedish["title"] = json!("Heat");
    swedish["keywords"] = json!({"keywords": [{"name": "heist"}, {"name": "los angeles"}]});
    swedish["videos"] = json!({"results": [
        {"site": "YouTube", "key": "enTrailer01", "type": "Trailer", "iso_639_1": "en", "official": true},
        {"site": "YouTube", "key": "teaser00001", "type": "Teaser", "iso_639_1": "sv", "official": true},
        {"site": "YouTube", "key": "svTrailer01", "type": "Trailer", "iso_639_1": "sv", "official": false}
    ]});
    swedish["images"] = json!({"logos": [
        {"file_path": "/en-logo.png", "iso_639_1": "en", "vote_average": 5.0},
        {"file_path": "/sv-logo.png", "iso_639_1": "sv", "vote_average": 1.0}
    ]});
    swedish["belongs_to_collection"] = json!({"id": 1001, "name": "Heat Collection"});
    swedish["production_countries"] =
        json!([{"iso_3166_1": "US", "name": "United States of America"}]);
    swedish["status"] = json!("Released");
    swedish["original_language"] = json!("en");
    Mock::given(path("/movie/949"))
        .and(query_param("language", "sv-SE"))
        .respond_with(ResponseTemplate::new(200).set_body_json(swedish))
        .mount(&server)
        .await;
    Mock::given(path("/movie/949"))
        .and(query_param("language", "en-US"))
        .respond_with(ResponseTemplate::new(200).set_body_json(heat_details()))
        .expect(1)
        .mount(&server)
        .await;
    let mut config = TmdbConfig::new("test-key", "sv-SE");
    config.base_url = server.uri();
    let matcher =
        Matcher::new(e.db.clone(), Some(TmdbClient::new(config).unwrap()), EventBus::default());
    matcher.match_item(id).await.unwrap();

    let (_, summary, _, _, _) = row(&e.db, id).await;
    assert_eq!(
        summary.as_deref(),
        Some("Obsessive master thief Neil McCauley..."),
        "English fallback"
    );
    assert_eq!(tags(&e.db, id, "keyword").await, ["heist", "los angeles"]);
    assert_eq!(tags(&e.db, id, "country").await, ["United States of America"]);
    let (trailer, status, lang): (Option<String>, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT trailer_url, status, original_language FROM media_items WHERE id = ?",
    )
    .bind(id)
    .fetch_one(&e.db.read)
    .await
    .unwrap();
    assert_eq!(trailer.as_deref(), Some("https://www.youtube.com/watch?v=svTrailer01"));
    assert_eq!((status.as_deref(), lang.as_deref()), (Some("Released"), Some("en")));
    let logos = artwork(&e.db, id, "logo").await;
    assert!(logos[0].ends_with("/sv-logo.png") && logos[1].ends_with("/en-logo.png"), "{logos:?}");
    let collection: (String, String, i64) = sqlx::query_as(
        "SELECT c.name, c.auto_source, c.tmdb_id FROM collections c
         JOIN collection_items ci ON ci.collection_id = c.id WHERE ci.item_id = ?",
    )
    .bind(id)
    .fetch_one(&e.db.read)
    .await
    .unwrap();
    assert_eq!(collection, ("Heat Collection".into(), "tmdb".into(), 1001));
}

#[tokio::test]
async fn episodes_get_guest_stars_and_crew() {
    let e = env(LibraryKind::Show).await;
    let show =
        with_file(&e, item(e.lib, MediaKind::Show, None, "Test Show"), "Test Show/show.keep").await;
    let mut season = item(e.lib, MediaKind::Season, Some(show), "Season 1");
    season.idx = Some(1);
    let mut tx = e.db.write.begin().await.unwrap();
    let season_id = media::insert_item(&mut tx, &season, now_ms()).await.unwrap();
    let mut ep = item(e.lib, MediaKind::Episode, Some(season_id), "Episode 1");
    ep.idx = Some(1);
    let ep_id = media::insert_item(&mut tx, &ep, now_ms()).await.unwrap();
    tx.commit().await.unwrap();
    sqlx::query("UPDATE media_items SET tmdb_id = 77 WHERE id = ?")
        .bind(show)
        .execute(&e.db.write)
        .await
        .unwrap();
    let server = MockServer::start().await;
    Mock::given(path("/tv/77"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 77, "name": "Test Show", "overview": "A show.", "status": "Ended"
        })))
        .mount(&server)
        .await;
    Mock::given(path("/tv/77/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "overview": "First season.",
            "episodes": [{ "episode_number": 1, "name": "Pilot", "overview": "It begins.",
                "guest_stars": [{ "id": 5, "name": "Guest Person", "character": "Visitor" }],
                "crew": [{ "id": 6, "name": "Ep Director", "job": "Director" },
                         { "id": 7, "name": "Grip", "job": "Key Grip" }] }]
        })))
        .mount(&server)
        .await;
    Matcher::new(e.db.clone(), Some(client(&server).await), EventBus::default())
        .match_item(show)
        .await
        .unwrap();
    let people: Vec<(String, String)> = sqlx::query_as(
        "SELECT p.name, ip.role FROM item_people ip JOIN people p ON p.id = ip.person_id
         WHERE ip.item_id = ? ORDER BY p.name",
    )
    .bind(ep_id)
    .fetch_all(&e.db.read)
    .await
    .unwrap();
    assert_eq!(
        people,
        [
            ("Ep Director".to_string(), "director".to_string()),
            ("Guest Person".into(), "actor".into())
        ]
    );
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM media_items WHERE id = ?")
        .bind(show)
        .fetch_one(&e.db.read)
        .await
        .unwrap();
    assert_eq!(status.as_deref(), Some("Ended"));
}

#[tokio::test]
async fn a_dvd_order_maps_the_files_onto_the_aired_episodes() {
    let e = env(LibraryKind::Show).await;
    let show =
        with_file(&e, item(e.lib, MediaKind::Show, None, "Test Show"), "Test Show/show.keep").await;
    let mut tx = e.db.write.begin().await.unwrap();
    let mut season = item(e.lib, MediaKind::Season, Some(show), "Season 1");
    season.idx = Some(1);
    let season_id = media::insert_item(&mut tx, &season, now_ms()).await.unwrap();
    let mut eps = Vec::new();
    for n in 1..=3 {
        let mut ep = item(e.lib, MediaKind::Episode, Some(season_id), "Episode");
        ep.idx = Some(n);
        eps.push(media::insert_item(&mut tx, &ep, now_ms()).await.unwrap());
    }
    tx.commit().await.unwrap();
    sqlx::query("UPDATE media_items SET tmdb_id = 77 WHERE id = ?")
        .bind(show)
        .execute(&e.db.write)
        .await
        .unwrap();
    mbl_db::repo::metadata::set_episode_order(&e.db, show, Some("dvd")).await.unwrap();

    let server = MockServer::start().await;
    Mock::given(path("/tv/77"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 77, "name": "Test Show", "first_air_date": "2019-02-01"
        })))
        .mount(&server)
        .await;
    Mock::given(path("/tv/77/episode_groups"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "results": [
            { "id": "5acf93e60e0a26346d0000ce", "name": "DVD Order", "type": 3,
              "episode_count": 3, "group_count": 1 }
        ]})))
        .mount(&server)
        .await;
    Mock::given(path("/tv/episode_group/5acf93e60e0a26346d0000ce"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "groups": [
            { "name": "Volume 1", "order": 1, "episodes": [
                { "order": 0, "season_number": 1, "episode_number": 2 },
                { "order": 1, "season_number": 1, "episode_number": 1 },
                { "order": 2, "season_number": 2, "episode_number": 1 }
            ]}
        ]})))
        .mount(&server)
        .await;
    Mock::given(path("/tv/77/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "episodes": [
            { "episode_number": 1, "name": "Aired first" },
            { "episode_number": 2, "name": "Pilot" }
        ]})))
        .mount(&server)
        .await;
    Mock::given(path("/tv/77/season/2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "episodes": [
            { "episode_number": 1, "name": "Next season" }
        ]})))
        .mount(&server)
        .await;

    let matcher = Matcher::new(e.db.clone(), Some(client(&server).await), EventBus::default());
    matcher.match_item(show).await.unwrap();

    let mut titles = Vec::new();
    for id in &eps {
        titles.push(row(&e.db, *id).await.0);
    }
    assert_eq!(titles, ["Pilot", "Aired first", "Next season"]);
}

#[tokio::test]
async fn anime_libraries_get_anilist_text_and_score() {
    let e = env(LibraryKind::Movie).await;
    let film = with_file(
        &e,
        item(e.lib, MediaKind::Movie, None, "Spirited Away"),
        "Spirited Away (2001)/film.mkv",
    )
    .await;
    sqlx::query("UPDATE media_items SET year = 2001 WHERE id = ?")
        .bind(film)
        .execute(&e.db.write)
        .await
        .unwrap();
    LibrariesRepo::new(e.db.clone()).set_anime_metadata(e.lib, true).await.unwrap();

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "Page": {
            "media": [
                { "id": 1, "title": { "english": "Spirited Away 2" }, "seasonYear": 2001 },
                { "id": 199, "title": { "romaji": "Sen to Chihiro no Kamikakushi",
                    "english": "Spirited Away", "native": "千と千尋の神隠し" },
                  "description": "A girl<br>in a <i>spirit</i> world.", "genres": ["Fantasy"],
                  "seasonYear": 2001, "averageScore": 86, "popularity": 300000,
                  "coverImage": { "extraLarge": "https://img.anili.st/cover.jpg" },
                  "format": "MOVIE" }
            ]
        }}})))
        .mount(&server)
        .await;
    mbl_db::repo::settings::SettingsRepo::new(e.db.clone())
        .set("anilist_base_url", &server.uri())
        .await
        .unwrap();

    let matcher = Matcher::new(e.db.clone(), None, EventBus::default());
    matcher.match_item(film).await.unwrap();

    let (_, summary, _, _, _) = row(&e.db, film).await;
    assert_eq!(summary.as_deref(), Some("A girl\nin a spirit world."));
    let anilist: Option<i64> =
        sqlx::query_scalar("SELECT anilist_id FROM media_items WHERE id = ?")
            .bind(film)
            .fetch_one(&e.db.read)
            .await
            .unwrap();
    assert_eq!(anilist, Some(199));
    let score: (f64, f64) = sqlx::query_as(
        "SELECT value, max FROM item_ratings WHERE item_id = ? AND source = 'anilist'",
    )
    .bind(film)
    .fetch_one(&e.db.read)
    .await
    .unwrap();
    assert_eq!(score, (86.0, 100.0));
}

#[tokio::test]
async fn tvmaze_fills_a_series_and_its_episodes_only_when_it_is_turned_on() {
    let e = env(LibraryKind::Show).await;
    let mut tx = e.db.write.begin().await.unwrap();
    let show = item(e.lib, MediaKind::Show, None, "Bron");
    let show = media::insert_item(&mut tx, &show, now_ms()).await.unwrap();
    let mut s1 = item(e.lib, MediaKind::Season, Some(show), "Season 1");
    s1.idx = Some(1);
    let s1 = media::insert_item(&mut tx, &s1, now_ms()).await.unwrap();
    tx.commit().await.unwrap();
    let mut ep = item(e.lib, MediaKind::Episode, Some(s1), "Episode 1");
    ep.idx = Some(1);
    let ep = with_file(&e, ep, "Bron/Season 1/Bron S01E01.mkv").await;

    let server = MockServer::start().await;
    let bron = json!({
        "id": 1910, "url": "https://www.tvmaze.com/shows/1910/bron-broen", "name": "Bron",
        "genres": ["Crime"], "status": "Ended", "premiered": "2011-09-28",
        "rating": { "average": 8.3 }, "network": { "name": "SVT1" },
        "externals": { "thetvdb": 252019, "imdb": "tt1733785" },
        "summary": "<p>A body on the <b>bridge</b>.</p>"
    });
    Mock::given(method("GET"))
        .and(path("/search/shows"))
        .and(query_param("q", "Bron"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!([{ "score": 1, "show": bron }])),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/shows/1910/episodes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "season": 1, "number": 1, "name": "Avsnitt 1", "airdate": "2011-09-28",
              "summary": "<p>It begins.</p>", "rating": { "average": 7.9 } },
            { "season": 1, "number": null, "name": "A special" }
        ])))
        .expect(1)
        .mount(&server)
        .await;
    mbl_db::repo::settings::SettingsRepo::new(e.db.clone())
        .set("tvmaze_base_url", &server.uri())
        .await
        .unwrap();
    let matcher = Matcher::new(e.db.clone(), None, EventBus::default());
    let libraries = LibrariesRepo::new(e.db.clone());

    matcher.match_item(show).await.unwrap();
    assert_eq!(row(&e.db, show).await.1, None, "nothing is asked while it is off");
    libraries.set_tvmaze_metadata(e.lib, true).await.unwrap();
    // A library that uses only its NFO files looks nothing up.
    let mode = mbl_db::repo::metadata::NfoMode::Only;
    libraries.set_nfo_mode(e.lib, mode).await.unwrap();
    matcher.match_item(show).await.unwrap();
    assert_eq!(row(&e.db, show).await.1, None);

    libraries.set_nfo_mode(e.lib, Default::default()).await.unwrap();
    matcher.match_item(show).await.unwrap();
    assert_eq!(row(&e.db, show).await.1.as_deref(), Some("A body on the bridge."));
    let (title, summary, ..) = row(&e.db, ep).await;
    assert_eq!((title.as_str(), summary.as_deref()), ("Avsnitt 1", Some("It begins.")));
    let score: (f64, f64, String) = sqlx::query_as(
        "SELECT value, max, url FROM item_ratings WHERE item_id = ? AND source = 'tvmaze'",
    )
    .bind(show)
    .fetch_one(&e.db.read)
    .await
    .unwrap();
    assert_eq!(score, (8.3, 10.0, "https://www.tvmaze.com/shows/1910/bron-broen".into()));
}
