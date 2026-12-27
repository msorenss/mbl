#![allow(clippy::unwrap_used)]

//! Karaoke in another key: made by FFmpeg when somebody asks, and played with byte ranges.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use mbl_db::repo::access;
#[cfg(unix)]
use mbl_service::karaoke_key::{KaraokeKeyService, KeyState, KeyTrack};
use serde_json::json;

struct Song {
    app: TestApp,
    db: mbl_db::Db,
    // These two are for the test with a stand-in FFmpeg, a shell script.
    #[cfg_attr(not(unix), expect(dead_code))]
    services: mbl_service::Services,
    admin: String,
    /// Has the music library.
    singer: String,
    /// Has not.
    outsider: String,
    track: i64,
    #[cfg_attr(not(unix), expect(dead_code))]
    path: PathBuf,
}

/// A track of `seconds` with one tone, in a library of its own.
async fn song(seconds: u32) -> Song {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let singer = app.create_user(&admin, "singer").await;
    let outsider = app.create_user(&admin, "outsider").await;
    let music = app.media_dir("Music");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [music] })),
        )
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let other = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Films", "kind": "movie", "paths": [app.media_dir("Films")] })),
        )
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    for (name, library) in [("singer", lib), ("outsider", other)] {
        let user: i64 = sqlx::query_scalar("SELECT id FROM users WHERE username = ?")
            .bind(name)
            .fetch_one(&db.read)
            .await
            .unwrap();
        access::grant_library_access(&db, mbl_core::UserId(user), mbl_core::LibraryId(library))
            .await
            .unwrap();
    }
    let path = Path::new(&music).join("tune.flac");
    let made = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("sine=frequency=440:duration={seconds}"))
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success());
    let insert = "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, duration_ms, added_at, updated_at)
         VALUES (?, ?, ?, ?, lower(?), ?, 100, 100) RETURNING id";
    let mut parent: Option<i64> = None;
    for (kind, title) in [("artist", "Band"), ("album", "Album"), ("track", "Tune")] {
        let id: i64 = sqlx::query_scalar(insert)
            .bind(lib)
            .bind(kind)
            .bind(parent)
            .bind(title)
            .bind(title)
            .bind(i64::from(seconds) * 1000)
            .fetch_one(&db.write)
            .await
            .unwrap();
        parent = Some(id);
    }
    let track = parent.unwrap();
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container, audio_codec) VALUES (?, 'flac', 'flac') RETURNING id",
    )
    .bind(track)
    .fetch_one(&db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, part_index, probe)
         VALUES (?, ?, 64, 1, 5000, 0, '{}')",
    )
    .bind(version)
    .bind(path.to_str().unwrap())
    .execute(&db.write)
    .await
    .unwrap();
    Song { app, db, services, admin, singer, outsider, track, path }
}

#[tokio::test]
async fn a_track_is_made_in_another_key_and_played() {
    let Song { app, db, admin, singer, outsider, track, .. } = song(5).await;
    let ask = format!("/api/v1/items/{track}/karaoke/key?semitones=-3&track=song");
    let audio = format!("/api/v1/items/{track}/karaoke/key/audio?semitones=-3&track=song");

    // Not made yet, and nobody without the library learns that the song is there.
    let res = app.call(Method::GET, &audio, Some(&singer), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    for (method, path) in [(Method::POST, &ask), (Method::GET, &audio)] {
        let res = app.call(method.clone(), path, Some(&outsider), None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{:?}", res.body);
        let res = app.call(method, path, None, None).await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    }
    for semitones in [0, 7, -7] {
        let path = format!("/api/v1/items/{track}/karaoke/key?semitones={semitones}&track=song");
        let res = app.call(Method::POST, &path, Some(&singer), None).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{semitones}: {:?}", res.body);
    }
    // No separated voice, so no backing track.
    let backing = format!("/api/v1/items/{track}/karaoke/key?semitones=2&track=backing");
    let res = app.call(Method::POST, &backing, Some(&singer), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    let res = app.call(Method::POST, &ask, Some(&singer), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body, json!({ "state": "making" }));
    let mut state = res.body;
    for _ in 0..300 {
        if state["state"] != "making" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        state = app.call(Method::POST, &ask, Some(&singer), None).await.body;
    }
    assert_eq!(state, json!({ "state": "ready" }));

    let req = Request::builder()
        .uri(&audio)
        .header(header::AUTHORIZATION, format!("Bearer {singer}"))
        .header(header::RANGE, "bytes=0-99")
        .body(Body::empty())
        .unwrap();
    let res = app.send(req).await;
    assert_eq!(res.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers[header::CONTENT_LENGTH], "100");
    let res = app.call(Method::GET, &audio, Some(&outsider), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // A song of twenty minutes is refused.
    sqlx::query("UPDATE media_items SET duration_ms = 1200000 WHERE id = ?")
        .bind(track)
        .execute(&db.write)
        .await
        .unwrap();
    let res = app.call(Method::POST, &ask, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", res.body);
}

/// Asking many times starts FFmpeg once, a changed song is made anew, and a failure is told.
#[cfg(unix)]
#[tokio::test]
async fn one_file_is_made_once() {
    use std::os::unix::fs::PermissionsExt;
    // The app keeps the folder with the database.
    let Song { app: _app, services, track, path, .. } = song(1).await;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let program = dir.path().join("ffmpeg");
    let write = |text: String| {
        std::fs::write(&program, text).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let note =
        format!("case \"$*\" in *-filters*) exit 0;; esac\necho run >> '{}'\n", log.display());
    write(format!("#!/bin/sh\n{note}sleep 0.3\nfor last; do :; done\necho sound > \"$last\"\n"));
    let keys = KaraokeKeyService::new(
        services.stems.clone(),
        services.online.clone(),
        program.clone(),
        dir.path(),
    );
    let actor = mbl_core::Actor::admin(mbl_core::UserId(1));
    let item = mbl_core::ItemId(track);
    let ask = |semitones| keys.status(&actor, item, KeyTrack::Song, semitones);
    let runs = || std::fs::read_to_string(&log).unwrap_or_default().lines().count();
    let ready = async |semitones| {
        for _ in 0..100 {
            let status = ask(semitones).await.unwrap();
            if status.state != KeyState::Making {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never done");
    };

    let (one, two) = tokio::join!(ask(2), ask(2));
    assert_eq!((one.unwrap().state, two.unwrap().state), (KeyState::Making, KeyState::Making));
    assert_eq!(ready(2).await.state, KeyState::Ready);
    assert_eq!(ready(2).await.state, KeyState::Ready);
    assert_eq!(runs(), 1);
    keys.audio(&actor, item, KeyTrack::Song, 2).await.unwrap();

    // The song's file is another one now.
    std::fs::write(&path, b"another recording").unwrap();
    assert!(keys.audio(&actor, item, KeyTrack::Song, 2).await.is_err());
    assert_eq!(ready(2).await.state, KeyState::Ready);
    assert_eq!(runs(), 2);

    write(format!("#!/bin/sh\n{note}echo 'no room left' >&2\nexit 1\n"));
    let failed = ready(3).await;
    assert_eq!((failed.state, failed.error.as_deref()), (KeyState::Failed, Some("no room left")));
    assert_eq!(runs(), 3);
}
