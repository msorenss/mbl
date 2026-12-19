#![allow(clippy::unwrap_used)]
//! An artist and its albums matched against fake MusicBrainz, Cover Art Archive, Wikidata and
//! Wikipedia servers.

use camino::Utf8PathBuf;
use mbl_core::events::EventBus;
use mbl_core::{ItemId, LibraryId, LibraryKind, MediaKind, time::now_ms};
use mbl_db::repo::libraries::LibrariesRepo;
use mbl_db::repo::media::{self, NewItem};
use mbl_db::repo::music_info;
use mbl_db::{Db, DbOptions};
use mbl_metadata::Matcher;
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ARTIST: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const OTHER_ARTIST: &str = "aaaaaaaa-0000-4000-8000-000000000002";
const ALBUM: &str = "bbbbbbbb-0000-4000-8000-000000000001";
const SINGLE: &str = "bbbbbbbb-0000-4000-8000-000000000009";
const TAGGED: &str = "bbbbbbbb-0000-4000-8000-000000000002";

async fn add(
    db: &Db,
    lib: LibraryId,
    kind: MediaKind,
    parent: Option<ItemId>,
    title: &str,
    year: Option<i32>,
) -> ItemId {
    let mut tx = db.write.begin().await.unwrap();
    let id = media::insert_item(
        &mut tx,
        &NewItem {
            library_id: lib,
            kind: Some(kind),
            parent_id: parent,
            title,
            sort_title: title,
            year,
            idx: None,
            parent_idx: None,
            originally_available_at: None,
            tmdb_id: None,
            tvdb_id: None,
            imdb_id: None,
            duration_ms: None,
        },
        now_ms(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    id
}

async fn json_at(server: &MockServer, p: &str, body: serde_json::Value) {
    Mock::given(method("GET"))
        .and(path(p))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

async fn posters(db: &Db, item: ItemId) -> Vec<String> {
    sqlx::query_scalar("SELECT source_url FROM artwork WHERE item_id = ? AND kind = 'poster'")
        .bind(item)
        .fetch_all(&db.read)
        .await
        .unwrap()
}

async fn genres(db: &Db, item: ItemId) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT t.name FROM item_tags it JOIN tags t ON t.id = it.tag_id \
         WHERE it.item_id = ? AND t.kind = 'genre' ORDER BY t.name",
    )
    .bind(item)
    .fetch_all(&db.read)
    .await
    .unwrap()
}

async fn field(db: &Db, item: ItemId, column: &str) -> Option<String> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT CAST({column} AS TEXT) FROM media_items WHERE id = ?"
    )))
    .bind(item)
    .fetch_one(&db.read)
    .await
    .unwrap()
}

#[tokio::test]
async fn artists_and_albums_get_musicbrainz_details_covers_and_a_biography() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = Utf8PathBuf::from_path_buf(dir.path().join("mbl.db")).unwrap();
    let db = Db::connect(&db_path, &DbOptions::default()).await.unwrap();
    let lib = LibrariesRepo::new(db.clone())
        .insert("Music", LibraryKind::Music, &[dir.path().to_str().unwrap().to_owned()], now_ms())
        .await
        .unwrap();

    let artist = add(&db, lib, MediaKind::Artist, None, "Duis", None).await;
    let album = add(&db, lib, MediaKind::Album, Some(artist), "Duis", Some(2010)).await;
    // Picard wrote its release group id; it has a cover from the files.
    let tagged = add(&db, lib, MediaKind::Album, Some(artist), "Second", None).await;
    sqlx::query("UPDATE media_items SET musicbrainz_id = ? WHERE id = ?")
        .bind(TAGGED)
        .bind(tagged)
        .execute(&db.write)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO artwork (item_id, kind, source_url, selected) VALUES (?, 'poster', 'file:/c.jpg', 1)",
    )
    .bind(tagged)
    .execute(&db.write)
    .await
    .unwrap();
    // The administrator locked the album's label.
    sqlx::query(
        "UPDATE media_items SET studio = 'Own label', locked_fields = '[\"studio\"]' WHERE id = ?",
    )
    .bind(tagged)
    .execute(&db.write)
    .await
    .unwrap();
    let various = add(&db, lib, MediaKind::Artist, None, "Various Artists", None).await;

    let server = MockServer::start().await;
    let base = server.uri();
    // MusicBrainz sheds search load with 503 and Retry-After: MBL waits and asks again.
    Mock::given(method("GET"))
        .and(path("/ws/2/artist"))
        .respond_with(ResponseTemplate::new(503).insert_header("Retry-After", "1"))
        .up_to_n_times(1)
        .with_priority(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/ws/2/artist"))
        .and(query_param("query", "artist:\"Duis\""))
        .and(query_param("fmt", "json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "artists": [
            { "id": OTHER_ARTIST, "name": "Duist", "score": 100 },
            { "id": ARTIST, "name": "duis", "score": 96 }
        ]})))
        .expect(1)
        .mount(&server)
        .await;
    json_at(
        &server,
        &format!("/ws/2/artist/{ARTIST}"),
        json!({
            "id": ARTIST, "name": "Duis", "type": "Person", "country": "SE",
            "life-span": { "begin": "1981-04-02", "end": null },
            "genres": [{ "name": "ambient", "count": 2 }, { "name": "electronic", "count": 7 }],
            "relations": [
                { "type": "wikidata", "url": { "resource": "https://www.wikidata.org/wiki/Q42" } }
            ]
        }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/ws/2/release-group"))
        .and(query_param("query", format!("releasegroup:\"Duis\" AND arid:{ARTIST}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "release-groups": [
            { "id": SINGLE, "title": "Duis", "primary-type": "Single",
              "first-release-date": "2009-01-01", "score": 100 },
            { "id": ALBUM, "title": "Duis", "primary-type": "Album",
              "first-release-date": "2010-03-01", "score": 100 },
            { "id": "bbbbbbbb-0000-4000-8000-000000000003", "title": "Duis Remixed",
              "primary-type": "Album", "first-release-date": "2010-01-01", "score": 90 }
        ]})))
        .mount(&server)
        .await;
    json_at(
        &server,
        &format!("/ws/2/release-group/{ALBUM}"),
        json!({
            "id": ALBUM, "title": "Duis", "genres": [{ "name": "idm", "count": 3 }]
        }),
    )
    .await;
    json_at(
        &server,
        &format!("/ws/2/release-group/{TAGGED}"),
        json!({
            "id": TAGGED, "title": "Second", "primary-type": "EP", "secondary-types": ["Live"],
            "first-release-date": "2012", "genres": []
        }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/ws/2/release"))
        .and(query_param("release-group", ALBUM))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "releases": [
            { "status": "Bootleg", "date": "2009", "label-info": [{ "label": { "name": "Bootleg Co" } }] },
            { "status": "Official", "date": "2010-03-01",
              "label-info": [{ "label": { "name": "[no label]" } }, { "label": { "name": "Duis Records" } }] }
        ]})))
        .mount(&server)
        .await;
    // The label is locked on the tagged album: its releases are never asked for.
    Mock::given(method("GET"))
        .and(path("/ws/2/release"))
        .and(query_param("release-group", TAGGED))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "releases": [] })))
        .expect(0)
        .mount(&server)
        .await;
    json_at(
        &server,
        &format!("/caa/release-group/{ALBUM}"),
        json!({ "images": [
            { "front": false, "image": "http://archive.org/back.jpg" },
            { "front": true, "image": "http://archive.org/front.jpg",
              "thumbnails": { "500": "http://archive.org/front-500.jpg" } }
        ]}),
    )
    .await;
    json_at(
        &server,
        "/wd/wiki/Special:EntityData/Q42.json",
        json!({ "entities": { "Q42": {
            "claims": { "P18": [{ "mainsnak": { "datavalue": { "value": "Duis live.jpg" } } }] },
            "sitelinks": { "enwiki": { "title": "Duis Musician" } }
        }}}),
    )
    .await;
    json_at(
        &server,
        "/en/api/rest_v1/page/summary/Duis_Musician",
        json!({
            "type": "standard",
            "extract": "Duis is a Swedish electronic musician.",
            "content_urls": { "desktop": { "page": "https://en.wikipedia.org/wiki/Duis_Musician" } }
        }),
    )
    .await;

    let settings = mbl_db::repo::settings::SettingsRepo::new(db.clone());
    for (key, url) in [
        ("musicbrainz_base_url", format!("{base}/ws/2")),
        ("coverart_base_url", format!("{base}/caa")),
        ("wikidata_base_url", format!("{base}/wd")),
        ("wikipedia_base_url", format!("{base}/{{lang}}")),
        ("commons_base_url", "https://commons.example".to_owned()),
    ] {
        settings.set(key, &url).await.unwrap();
    }

    let matcher = Matcher::new(db.clone(), None, EventBus::default());
    matcher.match_item(artist).await.unwrap();
    matcher.match_item(various).await.unwrap();

    // The artist: id, type, country, years, genres, picture and biography with its source.
    let info = music_info::get(&db, artist).await.unwrap().unwrap();
    assert_eq!(info.musicbrainz_id.as_deref(), Some(ARTIST));
    assert_eq!(info.kind.as_deref(), Some("Person"));
    assert_eq!(info.country.as_deref(), Some("SE"));
    assert_eq!(info.begin_date.as_deref(), Some("1981-04-02"));
    assert_eq!(info.end_date, None);
    assert_eq!(info.bio_url.as_deref(), Some("https://en.wikipedia.org/wiki/Duis_Musician"));
    assert_eq!(
        field(&db, artist, "summary").await.as_deref(),
        Some("Duis is a Swedish electronic musician.")
    );
    assert_eq!(genres(&db, artist).await, ["Ambient", "Electronic"]);
    assert_eq!(
        posters(&db, artist).await,
        ["https://commons.example/wiki/Special:FilePath/Duis_live.jpg?width=600"]
    );

    // The searched album: the album (not the single of the same name), its first official
    // label, first release date, genres and the front cover over https; the tags' year stays.
    let info = music_info::get(&db, album).await.unwrap().unwrap();
    assert_eq!(info.musicbrainz_id.as_deref(), Some(ALBUM));
    assert_eq!(info.kind.as_deref(), Some("Album"));
    assert_eq!(field(&db, album, "studio").await.as_deref(), Some("Duis Records"));
    assert_eq!(field(&db, album, "originally_available_at").await.as_deref(), Some("2010-03-01"));
    assert_eq!(field(&db, album, "year").await.as_deref(), Some("2010"));
    assert_eq!(genres(&db, album).await, ["Idm"]);
    assert_eq!(posters(&db, album).await, ["https://archive.org/front-500.jpg"]);

    // The tagged album: found by its id, the year filled in, its own cover and locked label
    // kept.
    let info = music_info::get(&db, tagged).await.unwrap().unwrap();
    assert_eq!(info.kind.as_deref(), Some("EP"));
    assert_eq!(info.secondary_types.as_deref(), Some("Live"));
    assert_eq!(field(&db, tagged, "year").await.as_deref(), Some("2012"));
    assert_eq!(field(&db, tagged, "studio").await.as_deref(), Some("Own label"));
    assert_eq!(posters(&db, tagged).await, ["file:/c.jpg"]);

    // "Various Artists" is not looked up, but counts as checked.
    assert!(music_info::get(&db, various).await.unwrap().is_none());
    assert!(field(&db, various, "metadata_refreshed_at").await.is_some());

    // The item page carries the details.
    let detail =
        mbl_db::repo::items::detail(&db, &mbl_db::repo::items::ItemFilter::everything(), album)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(detail.music.and_then(|m| m.kind).as_deref(), Some("Album"));
}

#[tokio::test]
async fn libraries_that_use_only_local_files_stay_offline() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = Utf8PathBuf::from_path_buf(dir.path().join("mbl.db")).unwrap();
    let db = Db::connect(&db_path, &DbOptions::default()).await.unwrap();
    let lib = LibrariesRepo::new(db.clone())
        .insert("Music", LibraryKind::Music, &[dir.path().to_str().unwrap().to_owned()], now_ms())
        .await
        .unwrap();
    sqlx::query("UPDATE libraries SET settings = '{\"nfoMode\":\"only\"}' WHERE id = ?")
        .bind(lib)
        .execute(&db.write)
        .await
        .unwrap();
    let artist = add(&db, lib, MediaKind::Artist, None, "Duis", None).await;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    mbl_db::repo::settings::SettingsRepo::new(db.clone())
        .set("musicbrainz_base_url", &server.uri())
        .await
        .unwrap();
    Matcher::new(db.clone(), None, EventBus::default()).match_item(artist).await.unwrap();
    assert!(music_info::get(&db, artist).await.unwrap().is_none());
    assert!(field(&db, artist, "metadata_refreshed_at").await.is_some());
}
