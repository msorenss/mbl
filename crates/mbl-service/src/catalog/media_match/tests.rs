#![allow(clippy::unwrap_used)]

use mbl_core::MediaKind;
use mbl_db::DbOptions;
use mbl_db::repo::media::{self, NewItem, NewPart, VersionSummary};

use super::*;

/// A server of its own, with a library to put things in.
struct Server {
    db: Db,
    service: MediaMatchService,
    _dir: tempfile::TempDir,
}

/// A file: its contents (0 for one without a hash) and its length in milliseconds.
type File = (u8, i64);

impl Server {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = camino::Utf8Path::from_path(dir.path()).unwrap().join("mbl.db");
        let db = Db::connect(&path, &DbOptions::default()).await.unwrap();
        sqlx::query(
            "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'L', 'mixed', 0)",
        )
        .execute(&db.write)
        .await
        .unwrap();
        Self { service: MediaMatchService::new(db.clone()), db, _dir: dir }
    }

    async fn item(&self, kind: MediaKind, parent: Option<ItemId>, title: &str) -> ItemId {
        let have = sqlx::query_scalar(
            "SELECT id FROM media_items WHERE kind = ? AND parent_id IS ? AND title = ?",
        )
        .bind(kind)
        .bind(parent)
        .bind(title)
        .fetch_optional(&self.db.read)
        .await
        .unwrap();
        if let Some(id) = have {
            return id;
        }
        let mut conn = self.db.write.acquire().await.unwrap();
        let item = NewItem {
            library_id: mbl_core::LibraryId(1),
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
        };
        media::insert_item(&mut conn, &item, 0).await.unwrap()
    }

    async fn set(&self, item: ItemId, column: &'static str, value: &str) {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE media_items SET {column} = ? WHERE id = ?"
        )))
        .bind(value)
        .bind(item)
        .execute(&self.db.write)
        .await
        .unwrap();
    }

    /// One version of an item, in one or more files.
    async fn version(&self, item: ItemId, files: &[File]) -> Vec<PartId> {
        let mut conn = self.db.write.acquire().await.unwrap();
        let version =
            media::insert_version(&mut conn, item, &VersionSummary::default()).await.unwrap();
        let mut out = Vec::new();
        for (at, (content, ms)) in files.iter().enumerate() {
            let hash = [*content; 8];
            let part = NewPart {
                version_id: version,
                path: &format!("/media/{}/{at}", version.0),
                size: 1_000 + i64::from(*content),
                mtime: 0,
                quick_hash: (*content > 0).then_some(hash.as_slice()),
                duration_ms: Some(*ms),
                probe: "{}",
                chapters: "[]",
                part_index: i64::try_from(at).unwrap(),
            };
            out.push(media::insert_part(&mut conn, &part).await.unwrap());
        }
        out
    }

    async fn track(&self, artist: &str, album: &str, title: &str, file: File) -> ItemId {
        let artist = self.item(MediaKind::Artist, None, artist).await;
        let album = self.item(MediaKind::Album, Some(artist), album).await;
        let track = self.item(MediaKind::Track, Some(album), title).await;
        self.version(track, &[file]).await;
        track
    }

    async fn film(&self, title: &str, year: &str, file: File) -> ItemId {
        let film = self.item(MediaKind::Movie, None, title).await;
        self.set(film, "year", year).await;
        self.version(film, &[file]).await;
        film
    }

    /// An episode without a file.
    async fn bare_episode(&self, show: &str, season: i64, number: i64) -> ItemId {
        let show = self.item(MediaKind::Show, None, show).await;
        let folder = self.item(MediaKind::Season, Some(show), &format!("Season {season}")).await;
        let episode =
            self.item(MediaKind::Episode, Some(folder), &format!("Episode {number}")).await;
        self.set(folder, "idx", &season.to_string()).await;
        self.set(episode, "idx", &number.to_string()).await;
        episode
    }

    async fn episode(&self, show: &str, season: i64, number: i64, file: File) -> ItemId {
        let episode = self.bare_episode(show, season, number).await;
        self.version(episode, &[file]).await;
        episode
    }

    async fn show_of(&self, episode: ItemId) -> ItemId {
        sqlx::query_scalar(
            "SELECT s.parent_id FROM media_items e JOIN media_items s ON s.id = e.parent_id
             WHERE e.id = ?",
        )
        .bind(episode)
        .fetch_one(&self.db.read)
        .await
        .unwrap()
    }

    /// Looks for `item` of `other` here, with its first file.
    async fn find(&self, other: &Server, item: ItemId) -> MediaMatch {
        let key = other.service.key_of(item).await.unwrap();
        self.service.find(&key, key.files.first()).await.unwrap()
    }

    async fn parts(&self, item: ItemId) -> Vec<PartId> {
        let files = repo::files(&self.db, Some(&[item])).await.unwrap();
        files.into_iter().map(|f| f.id).collect()
    }

    /// `item` for certain, with its only file.
    async fn sure(&self, item: ItemId) -> MediaMatch {
        MediaMatch::Sure { item, part: self.parts(item).await.first().copied() }
    }
}

const SONG: i64 = 200_000;
const FILM: i64 = 6_000_000;

async fn two() -> (Server, Server) {
    let (from, to) = tokio::join!(Server::new(), Server::new());
    // Other ids on the other server, so that a mixed-up id is noticed.
    for n in 0..5 {
        to.track("Filler", "Filler", &format!("Filler {n}"), (200 + n, 1_000)).await;
    }
    (from, to)
}

#[tokio::test]
async fn the_same_file_is_found_under_any_name() {
    let (from, to) = two().await;
    let song = from.track("Nobody", "Blue", "Blue Door", (1, SONG)).await;
    let renamed = to.track("Unknown Artist", "Unknown Album", "track01", (1, SONG)).await;
    to.track("Nobody", "Blue", "Blue Door", (2, SONG)).await;
    assert_eq!(to.find(&from, song).await, to.sure(renamed).await);
}

#[tokio::test]
async fn files_without_a_hash_are_never_the_same_file() {
    let (from, to) = two().await;
    // Both 1,000 bytes and without a hash.
    let recording = from.film("News", "2026", (0, FILM)).await;
    let other = to.film("Weather", "2026", (0, FILM)).await;
    let key = from.service.key_of(recording).await.unwrap();
    assert_eq!(key.files[0].quick_hash, "");
    assert_eq!(to.find(&from, recording).await, MediaMatch::None);
    // An empty hash in the database is none either.
    sqlx::query("UPDATE media_parts SET quick_hash = x''").execute(&to.db.write).await.unwrap();
    assert_eq!(to.find(&from, recording).await, MediaMatch::None);
    // Its name and length can still find it, and then its file by length.
    to.set(other, "title", "News").await;
    assert_eq!(to.find(&from, recording).await, to.sure(other).await);
    // A hash that is none does no harm.
    for quick_hash in ["", "0", "zzzzzzzzzzzzzzzz", "+000000000000001", "åäöåäöåä"] {
        let file = FileKey { size: 1_000, quick_hash: quick_hash.into(), duration_ms: None };
        let key =
            MediaKey { kind: "movie".into(), files: vec![file.clone()], ..Default::default() };
        assert_eq!(to.service.find(&key, Some(&file)).await.unwrap(), MediaMatch::None);
    }
}

#[tokio::test]
async fn another_encoding_of_the_same_song() {
    let (from, to) = two().await;
    let song = from.track("Nobody", "Blue", "Blue Door", (1, SONG)).await;
    let near = to.track("Nobody", "Blue", "Blue Door", (2, SONG + 60)).await;
    assert_eq!(to.find(&from, song).await, to.sure(near).await);

    // The song is right within two seconds, but its file would not keep time with the voices.
    let slow = from.track("Nobody", "Red", "Red Door", (3, SONG)).await;
    let here = to.track("Nobody", "Red", "Red Door", (4, SONG + 1_900)).await;
    assert_eq!(to.find(&from, slow).await, MediaMatch::Sure { item: here, part: None });

    // Further apart it is only a suggestion.
    let long = from.track("Nobody", "Green", "Green Door", (5, SONG)).await;
    let here = to.track("Nobody", "Green", "Green Door", (6, SONG + 2_100)).await;
    assert_eq!(to.find(&from, long).await, MediaMatch::Unsure(vec![here]));
}

#[tokio::test]
async fn two_editions_of_one_album() {
    let (from, to) = two().await;
    let song = from.track("Nobody", "Blue", "Blue Door", (1, SONG)).await;
    let deluxe = to.track("Nobody", "Blue (Deluxe)", "Blue Door", (2, SONG)).await;
    // The only one there is.
    assert_eq!(to.find(&from, song).await, to.sure(deluxe).await);
    // The album of that name.
    let plain = to.track("Nobody", "Blue", "Blue Door", (3, SONG)).await;
    assert_eq!(to.find(&from, song).await, to.sure(plain).await);
    // Neither album is the one.
    let third = from.track("Nobody", "Best Of", "Blue Door", (4, SONG)).await;
    assert_eq!(to.find(&from, third).await, MediaMatch::Unsure(vec![deluxe, plain]));
}

#[tokio::test]
async fn a_live_version_is_another_song() {
    let (from, to) = two().await;
    let song = from.track("Nobody", "Blue", "Blue Door", (1, SONG)).await;
    to.track("Nobody", "Blue", "Blue Door (Live)", (2, SONG)).await;
    assert_eq!(to.find(&from, song).await, MediaMatch::None);
    // Only the album says that it is live.
    let live = to.track("Nobody", "Live in Lund", "Blue Door", (3, SONG)).await;
    assert_eq!(to.find(&from, song).await, MediaMatch::Unsure(vec![live]));
    // A new master may keep other time.
    let red = from.track("Nobody", "Red", "Red Door", (4, SONG)).await;
    let master = to.track("Nobody", "Red", "Red Door (2011 Remaster)", (5, SONG)).await;
    assert_eq!(to.find(&from, red).await, MediaMatch::Unsure(vec![master]));
}

#[tokio::test]
async fn capitals_accents_and_guests() {
    let (from, to) = two().await;
    let song =
        from.track("Béla & The Nobodies", "Blå", "Älska Mig (feat. Someone)", (1, SONG)).await;
    let here = to.track("BELA AND THE NOBODIES", "bla", "a\u{308}lska mig", (2, SONG)).await;
    assert_eq!(to.find(&from, song).await, to.sure(here).await);
    // One of two singers alone may be another recording.
    let duet = from.track("Salt & Sand", "Two", "Sea", (3, SONG)).await;
    let alone = to.track("Sand", "One", "Sea", (4, SONG)).await;
    assert_eq!(to.find(&from, duet).await, MediaMatch::Unsure(vec![alone]));
}

#[tokio::test]
async fn a_collection_does_not_say_who_sings() {
    let (from, to) = two().await;
    let song = from.track("Various Artists", "Hits 1", "Home", (1, SONG)).await;
    let other = to.track("Various Artists", "Hits 2", "Home", (2, SONG)).await;
    assert_eq!(to.find(&from, song).await, MediaMatch::Unsure(vec![other]));
    let same = to.track("Various Artists", "Hits 1", "Home", (3, SONG)).await;
    assert_eq!(to.find(&from, song).await, to.sure(same).await);
}

#[tokio::test]
async fn ids_elsewhere_go_before_names() {
    let (from, to) = two().await;
    let id = "0a1b2c3d-0000-4000-8000-000000000001";
    let song = from.track("Nobody", "Blue", "Blue Door", (1, SONG)).await;
    from.set(song, "musicbrainz_id", id).await;
    to.track("Nobody", "Blue", "Blue Door", (2, SONG)).await;
    let translated = to.track("誰でもない", "青", "青い扉", (3, SONG + 500)).await;
    to.set(translated, "musicbrainz_id", &id.to_uppercase()).await;
    assert_eq!(to.find(&from, song).await, to.sure(translated).await);

    // The id with another length, and no name to help.
    let film = from.film("Dagen", "2020", (4, FILM)).await;
    from.set(film, "tmdb_id", "77").await;
    let longer = to.film("The Day", "2020", (5, FILM + 600_000)).await;
    to.set(longer, "tmdb_id", "77").await;
    assert_eq!(to.find(&from, film).await, MediaMatch::Unsure(vec![longer]));

    // The name agrees and the id does not.
    let film = from.film("Night", "2020", (6, FILM)).await;
    from.set(film, "tmdb_id", "78").await;
    let wrong = to.film("Night", "2020", (7, FILM)).await;
    to.set(wrong, "tmdb_id", "79").await;
    assert_eq!(to.find(&from, film).await, MediaMatch::Unsure(vec![wrong]));
}

#[tokio::test]
async fn a_film_in_two_versions() {
    let (from, to) = two().await;
    let film = from.film("Night", "2020", (1, FILM)).await;
    let longer = from.version(film, &[(2, FILM + 900_000)]).await;
    let here = to.film("Night", "2020", (3, FILM + 900_300)).await;
    let short = to.version(here, &[(4, FILM + 200)]).await;
    let key = from.service.key_of(film).await.unwrap();
    assert_eq!(key.files.len(), 2);
    let index = to.service.index().await.unwrap();
    let part = |file: &FileKey| match index.find(&key, Some(file)) {
        MediaMatch::Sure { item, part } if item == here => part,
        other => panic!("{other:?}"),
    };
    assert_eq!(part(&key.files[0]), short.first().copied());
    assert_eq!(part(&key.files[1]), to.parts(here).await.first().copied());
    assert_eq!(index.find(&key, None), MediaMatch::Sure { item: here, part: None });
    // Only one of the versions is here: the other's subtitles have nowhere to go.
    let mut only_long = key.clone();
    only_long.files = vec![FileKey { duration_ms: Some(FILM - 60_000), ..Default::default() }];
    assert_eq!(
        index.find(&only_long, only_long.files.first()),
        MediaMatch::Sure { item: here, part: None }
    );
    assert_eq!(longer.len(), 1);
}

#[tokio::test]
async fn films_need_the_year_and_the_length() {
    let (from, to) = two().await;
    let film = from.film("Night", "2020", (1, FILM)).await;
    let remake = to.film("Night", "1950", (2, FILM)).await;
    assert_eq!(to.find(&from, film).await, MediaMatch::Unsure(vec![remake]));
    // Metadata in another language keeps the original title.
    let other = from.film("Solaris", "1972", (3, FILM)).await;
    let translated = to.film("Solaris – planeten", "1972", (4, FILM)).await;
    to.set(translated, "original_title", "Solaris").await;
    assert_eq!(to.find(&from, other).await, to.sure(translated).await);
    // In two files here and one there.
    let long = from.film("Long", "2000", (5, 2 * FILM)).await;
    let halves = to.item(MediaKind::Movie, None, "Long").await;
    to.set(halves, "year", "2000").await;
    to.version(halves, &[(6, FILM), (7, FILM)]).await;
    assert_eq!(to.find(&from, long).await, MediaMatch::Sure { item: halves, part: None });
}

#[tokio::test]
async fn the_same_episode_number_in_two_shows() {
    let (from, to) = two().await;
    let episode = from.episode("The Crew", 1, 2, (1, FILM)).await;
    let other = to.episode("The Cast", 1, 2, (2, FILM)).await;
    assert_eq!(to.find(&from, episode).await, MediaMatch::None);
    let same = to.episode("the crew", 1, 2, (3, FILM)).await;
    to.episode("the crew", 1, 3, (4, FILM)).await;
    to.episode("the crew", 2, 2, (5, FILM)).await;
    assert_eq!(to.find(&from, episode).await, to.sure(same).await);

    // Two shows with one name: the year or the length has to say which.
    from.set(from.show_of(episode).await, "year", "2004").await;
    to.set(to.show_of(same).await, "year", "1978").await;
    assert_eq!(to.find(&from, episode).await, MediaMatch::Unsure(vec![same]));

    // The show's id finds it under another name, also in another cut.
    from.set(from.show_of(episode).await, "tvdb_id", "5").await;
    to.set(to.show_of(other).await, "tvdb_id", "5").await;
    assert_eq!(to.find(&from, episode).await, to.sure(other).await);
    to.set(to.show_of(same).await, "tvdb_id", "6").await;
    assert_eq!(to.find(&from, episode).await, to.sure(other).await);
}

#[tokio::test]
async fn episodes_without_numbers_go_by_their_date() {
    let (from, to) = two().await;
    let mut ids = Vec::new();
    for (server, day) in [(&from, "2026-12-24"), (&to, "2026-12-23"), (&to, "2026-12-24")] {
        let show = server.item(MediaKind::Show, None, "Daily").await;
        let season = server.item(MediaKind::Season, Some(show), "Season 2026").await;
        server.set(season, "idx", "2026").await;
        let episode = server.item(MediaKind::Episode, Some(season), day).await;
        server.version(episode, &[(10 + ids.len() as u8, FILM)]).await;
        ids.push(episode);
    }
    assert_eq!(to.find(&from, ids[0]).await, to.sure(ids[2]).await);
}

#[tokio::test]
async fn a_file_with_two_episodes() {
    let (from, to) = two().await;
    let mut ids = Vec::new();
    for server in [&from, &to] {
        let first = server.episode("Crew", 1, 1, (1, FILM)).await;
        let second = server.bare_episode("Crew", 1, 2).await;
        sqlx::query(
            "INSERT INTO item_versions (item_id, version_id)
             SELECT ?, id FROM media_versions WHERE item_id = ?",
        )
        .bind(second)
        .bind(first)
        .execute(&server.db.write)
        .await
        .unwrap();
        ids.push((first, second));
    }
    assert_eq!(to.find(&from, ids[0].0).await, to.sure(ids[1].0).await);
    assert_eq!(to.find(&from, ids[0].1).await, to.sure(ids[1].1).await);
}

#[tokio::test]
async fn nothing_is_found() {
    let (from, to) = two().await;
    let song = from.track("Nobody", "Blue", "Blue Door", (1, SONG)).await;
    assert_eq!(to.find(&from, song).await, MediaMatch::None);
    // Somebody else's, one whose file is gone, one MBL made itself and one without a file.
    to.track("Somebody", "Blue", "Blue Door", (2, SONG)).await;
    let gone = to.track("Nobody", "Blue", "Blue Door", (1, SONG)).await;
    sqlx::query(
        "UPDATE media_parts SET missing_since = 1 WHERE version_id IN
         (SELECT id FROM media_versions WHERE item_id = ?)",
    )
    .bind(gone)
    .execute(&to.db.write)
    .await
    .unwrap();
    assert_eq!(to.find(&from, song).await, MediaMatch::None);
    sqlx::query("UPDATE media_parts SET missing_since = NULL").execute(&to.db.write).await.unwrap();
    assert_eq!(to.find(&from, song).await, to.sure(gone).await);
    sqlx::query("UPDATE media_versions SET is_optimized = 1").execute(&to.db.write).await.unwrap();
    assert_eq!(to.find(&from, song).await, MediaMatch::None);

    let empty = MediaKey::default();
    assert_eq!(to.service.find(&empty, None).await.unwrap(), MediaMatch::None);
    for kind in ["track", "movie", "episode", "online", "photo"] {
        let key = MediaKey { kind: kind.into(), ..Default::default() };
        assert_eq!(to.service.find(&key, None).await.unwrap(), MediaMatch::None);
    }
    let artist = from.item(MediaKind::Artist, None, "Nobody").await;
    assert!(matches!(from.service.key_of(artist).await, Err(Error::NotFound)));
}

#[tokio::test]
async fn an_online_song_goes_by_its_key() {
    let (from, to) = two().await;
    let song = mbl_core::online::OnlineSong {
        key: "youtube:Sj_9CiNkkn4".into(),
        title: "Blue Door".into(),
        artist: Some("Nobody".into()),
        album: None,
        duration_ms: Some(200_000),
        version_of: None,
    };
    online_songs::save_song(&from.db, &song, 0).await.unwrap();
    let mut key = from.service.key_of_song(&song.key).await.unwrap();
    assert_eq!((key.kind.as_str(), key.duration_ms), ("online", Some(SONG)));
    // It has never been played there.
    let found = MediaMatch::Online { song_key: song.key.clone() };
    assert_eq!(to.service.find(&key, None).await.unwrap(), found);
    assert_eq!(to.service.index().await.unwrap().find(&key, None), found);
    key.song_key = Some("youtube:../../etc".into());
    assert_eq!(to.service.find(&key, None).await.unwrap(), MediaMatch::None);
    let missing = to.service.key_of_song(&song.key).await;
    assert!(matches!(missing, Err(Error::NotFound)));
}

#[tokio::test]
async fn the_key_holds_no_ids_or_paths_and_reads_other_versions() {
    let from = Server::new().await;
    let song = from.track("Nobody", "Blue", "Blue Door", (171, SONG)).await;
    let key = from.service.key_of(song).await.unwrap();
    let json = serde_json::to_value(&key).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "kind": "track", "title": "Blue Door", "artist": "Nobody", "album": "Blue",
            "durationMs": SONG,
            "files": [{"size": 1171, "quickHash": "abababababababab", "durationMs": SONG}],
        })
    );
    assert_eq!(serde_json::from_value::<MediaKey>(json).unwrap(), key);

    // Written flat beside `ref`, with a field from a later version.
    #[derive(Serialize, Deserialize)]
    struct Line {
        r#ref: String,
        #[serde(flatten)]
        key: MediaKey,
    }
    let text = r#"{"ref":"a","kind":"track","later":[1],"files":[{"size":3,"later":1}]}"#;
    let line: Line = serde_json::from_str(text).unwrap();
    assert_eq!((line.r#ref.as_str(), line.key.kind.as_str()), ("a", "track"));
    assert_eq!(line.key.files, [FileKey { size: 3, ..Default::default() }]);
}

/// Many at a time: the library is read once, and each key is then only looked up.
#[tokio::test]
async fn thousands_of_keys_are_quick() {
    let server = Server::new().await;
    let artist = server.item(MediaKind::Artist, None, "Nobody").await;
    let album = server.item(MediaKind::Album, Some(artist), "Blue").await;
    let mut tx = server.db.write.begin().await.unwrap();
    for sql in [
        "INSERT INTO media_items (id, library_id, kind, parent_id, title, sort_title, added_at, updated_at)
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
         SELECT 1000 + i, 1, 'track', ?, 'Song number ' || i, '', 0, 0 FROM n",
        "INSERT INTO media_versions (id, item_id)
         SELECT id, id FROM media_items WHERE kind = 'track' AND parent_id = ?",
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, probe)
         SELECT v.id, v.id, v.id, 0, 100000 + v.id, '{}' FROM media_versions v
         JOIN media_items i ON i.id = v.item_id WHERE i.parent_id = ?",
    ] {
        sqlx::query(sql).bind(album).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    let ids: Vec<ItemId> = (1001..=6000).map(ItemId).collect();
    let started = std::time::Instant::now();
    let keys = server.service.keys_of(&ids).await.unwrap();
    let index = server.service.index().await.unwrap();
    assert_eq!(keys.len(), 5000);
    for (id, key) in &keys {
        let found = index.find(key, key.files.first());
        assert!(matches!(found, MediaMatch::Sure { item, part: Some(_) } if item == *id));
    }
    let took = started.elapsed();
    println!("5000 keys described and found in {took:?}");
    assert!(took.as_secs() < 20, "{took:?}");
}
