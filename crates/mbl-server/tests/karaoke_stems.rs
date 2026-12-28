#![allow(clippy::unwrap_used)]

//! Karaoke K6 with a stand-in for HTDemucs: a network that calls the whole mix "vocals", so
//! the melody is the tones FFmpeg made and the backing is (almost) silent.

mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use mbl_ai::stems::{StemModel, X_OUT_LEN, XT_OUT_LEN};
use serde_json::json;

/// Says everything is the voice, like Spleeter would with a song without instruments.
struct AllVoice;

impl mbl_ai::spleeter::MaskModel for AllVoice {
    fn name(&self) -> String {
        "stand-in(spleeter)".into()
    }
    fn run(&self, sizes: Vec<f32>) -> Result<(Vec<f32>, Vec<f32>), String> {
        let nothing = vec![0.0; sizes.len()];
        Ok((sizes, nothing))
    }
}

/// Gives the spectrogram back as the vocals and nothing else.
struct MixIsVocals;

impl StemModel for MixIsVocals {
    fn name(&self) -> String {
        "stand-in".into()
    }
    fn uses_gpu(&self) -> bool {
        false
    }
    fn run(&self, x: Vec<f32>, _xt: Vec<f32>) -> Result<(Vec<f32>, Vec<f32>), String> {
        let mut x_out = vec![0.0; X_OUT_LEN - x.len()];
        x_out.extend_from_slice(&x);
        Ok((x_out, vec![0.0; XT_OUT_LEN]))
    }
}

async fn insert_item(
    db: &mbl_db::Db,
    lib: i64,
    kind: &str,
    parent: Option<i64>,
    title: &str,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, duration_ms, added_at, updated_at)
         VALUES (?, ?, ?, ?, lower(?), 5000, 100, 100) RETURNING id",
    )
    .bind(lib)
    .bind(kind)
    .bind(parent)
    .bind(title)
    .bind(title)
    .fetch_one(&db.write)
    .await
    .unwrap()
}

async fn add_file(db: &mbl_db::Db, item: i64, path: &std::path::Path) {
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container, audio_codec) VALUES (?, 'flac', 'flac') RETURNING id",
    )
    .bind(item)
    .fetch_one(&db.write)
    .await
    .unwrap();
    let probe = json!({
        "container": "flac", "durationMs": 5_000, "size": 64,
        "streams": [{ "index": 0, "kind": "audio", "codec": "flac", "default": true,
                      "forced": false, "channels": 2, "interlaced": false }],
        "chapters": []
    });
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, probe, part_index)
         VALUES (?, ?, 64, 1, 5000, ?, 0)",
    )
    .bind(version)
    .bind(path.to_str().unwrap())
    .bind(probe.to_string())
    .execute(&db.write)
    .await
    .unwrap();
}

#[tokio::test]
async fn separated_vocals_give_karaoke_notes_and_a_backing_track() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let guest = app.create_user(&admin, "guest").await;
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

    // A3 for a second, E4 for a second, a rest, then A4: stereo, 44.1 kHz.
    let path = std::path::Path::new(&music).join("tune.flac");
    let expr = "0.4*sin(2*PI*220*t)*between(t\\,0.5\\,1.5)+0.4*sin(2*PI*330*t)*between(t\\,1.5\\,2.5)+0.4*sin(2*PI*440*t)*between(t\\,3.5\\,4.5)";
    let status = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("aevalsrc={expr}|{expr}:s=44100:d=5"))
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    // Made-up lines: the first two notes are one line, the last another.
    std::fs::write(path.with_extension("lrc"), "[00:00.40]la la\n[00:03.30]la\n").unwrap();
    let artist = insert_item(&db, lib, "artist", None, "Band").await;
    let album = insert_item(&db, lib, "album", Some(artist), "Album").await;
    let track = insert_item(&db, lib, "track", Some(album), "Tune").await;
    add_file(&db, track, &path).await;
    let stems = format!("/api/v1/items/{track}/karaoke/stems");

    // Nothing installed: nothing to do, no notes.
    let res = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["state"], "none");
    assert_eq!(res.body["engineInstalled"], false);
    assert_eq!(res.body["canSeparate"], false);
    let res = app.call(Method::POST, &stems, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", res.body);
    let res =
        app.call(Method::GET, &format!("/api/v1/items/{track}/karaoke"), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    services.stems.use_model(Arc::new(MixIsVocals));
    let res = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!(res.body["canSeparate"], true, "{:?}", res.body);
    // Only admins start one.
    let res = app.call(Method::GET, &stems, Some(&guest), None).await;
    assert_eq!(res.body["canSeparate"], false, "{:?}", res.body);
    let res = app.call(Method::POST, &stems, Some(&guest), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::POST, &stems, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{:?}", res.body);
    assert_eq!(res.body["state"], "queued");
    // A film is not a song.
    let film = insert_item(&db, lib, "movie", None, "Film").await;
    let res = app
        .call(Method::POST, &format!("/api/v1/items/{film}/karaoke/stems"), Some(&admin), None)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // What the job does.
    services.stems.run(mbl_core::ItemId(track), None, Arc::new(|| false)).await.unwrap();
    let res = app.call(Method::GET, &stems, Some(&guest), None).await;
    assert_eq!(res.body["state"], "ready", "{:?}", res.body);
    assert_eq!(res.body["notes"], 3);

    let res =
        app.call(Method::GET, &format!("/api/v1/items/{track}/karaoke"), Some(&guest), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["fromVocals"], true);
    let lines = res.body["voices"][0]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2, "{lines:?}");
    let pitches: Vec<i64> = lines
        .iter()
        .flat_map(|l| l["notes"].as_array().unwrap())
        .map(|n| n["pitch"].as_i64().unwrap())
        .collect();
    // UltraStar pitch: MIDI - 60 (A3 = 57, E4 = 64, A4 = 69).
    assert_eq!(pitches, vec![-3, 4, 9]);
    let first = &lines[0]["notes"][0];
    assert!(first["startMs"].as_u64().unwrap().abs_diff(500) <= 60, "{first:?}");

    // The backing: an MP4 with byte ranges, for people who may see the title.
    let backing = format!("/api/v1/items/{track}/karaoke/backing");
    let req = Request::builder()
        .uri(&backing)
        .header(header::AUTHORIZATION, format!("Bearer {guest}"))
        .header(header::RANGE, "bytes=0-99")
        .body(Body::empty())
        .unwrap();
    let res = app.send(req).await;
    assert_eq!(res.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers[header::CONTENT_LENGTH], "100");
    let res = app.call(Method::GET, &backing, None, None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);

    // The fast model joins: it is now the one in use, and the finished song stays.
    let models = "/api/v1/karaoke/stem-models";
    services.stems.use_fast_model(Arc::new(AllVoice));
    let res = app.call(Method::GET, models, Some(&guest), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::GET, models, Some(&admin), None).await;
    assert_eq!(res.body["inUse"], "fast", "{:?}", res.body);
    assert_eq!(res.body["models"][0]["measured"], false);
    let res = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!((&res.body["model"], &res.body["canImprove"]), (&json!("best"), &json!(false)));
    // Made again with the other model when asked, and the earlier result plays meanwhile.
    let fast = format!("{stems}?model=fast");
    let res = app.call(Method::POST, &fast, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{:?}", res.body);
    assert_eq!((&res.body["state"], &res.body["model"]), (&json!("queued"), &json!("best")));
    let item = mbl_core::ItemId(track);
    let model = Some(mbl_service::stems::StemModelId::Fast);
    services.stems.run(item, model, Arc::new(|| false)).await.unwrap();
    let res = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!(res.body["state"], "ready", "{:?}", res.body);
    assert_eq!((&res.body["model"], &res.body["canImprove"]), (&json!("fast"), &json!(true)));
    assert_eq!(res.body["notes"], 3);
    let res = app.call(Method::GET, &stems, Some(&guest), None).await;
    assert_eq!(res.body["canImprove"], false);
    let res = app.call(Method::POST, &format!("{stems}?model=x"), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    // The administrator chooses, and can time a model.
    let best = json!({ "model": "best" });
    let res = app.call(Method::PUT, models, Some(&guest), Some(best.clone())).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::PUT, models, Some(&admin), Some(best)).await;
    assert_eq!(res.body["inUse"], "best", "{:?}", res.body);
    let res = app.call(Method::POST, &format!("{models}/fast/measure"), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["models"][0]["measured"], true);

    // A changed file is not covered any more.
    std::fs::write(&path, b"changed").unwrap();
    let res = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!(res.body["state"], "none", "{:?}", res.body);
    let res = app.call(Method::GET, &backing, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

/// A server with one song of three tones and timed lyrics, and a stand-in voice model.
async fn one_song() -> (TestApp, mbl_db::Db, mbl_service::Services, String, i64, std::path::PathBuf)
{
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let music = app.media_dir("Music");
    let library = json!({ "name": "Music", "kind": "music", "paths": [music] });
    let res = app.call(Method::POST, "/api/v1/libraries", Some(&admin), Some(library)).await;
    let lib = res.body["id"].as_i64().unwrap();
    let path = std::path::Path::new(&music).join("tune.flac");
    let expr = "0.4*sin(2*PI*220*t)*between(t\\,0.5\\,1.5)+0.4*sin(2*PI*330*t)*between(t\\,1.5\\,2.5)+0.4*sin(2*PI*440*t)*between(t\\,3.5\\,4.5)";
    let status = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("aevalsrc={expr}|{expr}:s=44100:d=5"))
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    // Made-up lines: the first two notes are one line, the last another.
    std::fs::write(path.with_extension("lrc"), "[00:00.40]la la\n[00:03.30]la\n").unwrap();
    let artist = insert_item(&db, lib, "artist", None, "Band").await;
    let album = insert_item(&db, lib, "album", Some(artist), "Album").await;
    let track = insert_item(&db, lib, "track", Some(album), "Tune").await;
    add_file(&db, track, &path).await;
    services.stems.use_fast_model(Arc::new(AllVoice));
    (app, db, services, admin, track, path)
}

#[tokio::test]
async fn a_song_without_a_karaoke_file_gets_one_made_from_its_voice() {
    let (app, db, services, admin, track, path) = one_song().await;
    let guest = app.create_user(&admin, "guest").await;
    let setting = "/api/v1/karaoke/made";
    let song = format!("/api/v1/items/{track}/karaoke");
    let lyrics = format!("/api/v1/items/{track}/lyrics");
    let made = format!("/api/v1/items/{track}/karaoke/made");
    let jobs = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM jobs WHERE kind = 'karaoke.made'")
            .fetch_one(&db.read)
            .await
            .unwrap()
    };

    // Off from the start: nothing is asked for. Only admins turn it on.
    let res = app.call(Method::GET, setting, Some(&admin), None).await;
    assert_eq!(res.body, json!({ "enabled": false, "engineInstalled": true, "songs": 0 }));
    let res = app.call(Method::GET, &song, Some(&guest), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(jobs().await, 0);
    let on = json!({ "enabled": true });
    let res = app.call(Method::PUT, setting, Some(&guest), Some(on.clone())).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::PUT, setting, Some(&admin), Some(on)).await;
    assert_eq!(res.body["enabled"], true, "{:?}", res.body);

    // Opened in karaoke: the voice is asked for once.
    for _ in 0..2 {
        let res = app.call(Method::GET, &song, Some(&guest), None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(jobs().await, 1);
    services.stems.run(mbl_core::ItemId(track), None, Arc::new(|| false)).await.unwrap();

    let res = app.call(Method::GET, &song, Some(&guest), None).await;
    assert_eq!(res.body["madeWithAi"], true, "{:?}", res.body);
    assert_eq!(res.body["noPoints"], true);
    assert_eq!(res.body["fromVocals"], false);
    let words: Vec<&str> = res.body["voices"][0]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|l| l["notes"].as_array().unwrap())
        .map(|n| n["text"].as_str().unwrap().trim())
        .collect();
    assert_eq!(words, ["la", "la", "la"]);
    let first = res.body.clone();
    let res = app.call(Method::GET, &song, Some(&admin), None).await;
    assert_eq!(res.body, first, "the same notes for everyone");
    let res = app.call(Method::GET, &lyrics, Some(&guest), None).await;
    assert_eq!(res.body["madeWithAi"], true, "{:?}", res.body);
    assert_ne!(res.body["source"], "ultraStar");
    let res = app.call(Method::GET, setting, Some(&admin), None).await;
    assert_eq!(res.body["songs"], 1);

    // The words moved: the file is made again to fit.
    let offset = format!("{lyrics}/offset");
    let res = app.call(Method::PUT, &offset, Some(&admin), Some(json!({ "offsetMs": 200 }))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    let from = || async {
        sqlx::query_scalar::<_, String>("SELECT made_from FROM karaoke_made")
            .fetch_one(&db.read)
            .await
            .unwrap()
    };
    let before = from().await;
    let res = app.call(Method::GET, &song, Some(&guest), None).await;
    assert_eq!(res.body["madeWithAi"], true, "{:?}", res.body);
    assert_ne!(from().await, before);

    // Wrong: an admin takes it away for everyone, and it stays away until they ask for it.
    let res = app.call(Method::DELETE, &made, Some(&guest), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::DELETE, &made, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{:?}", res.body);
    let res = app.call(Method::DELETE, &made, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = app.call(Method::GET, &song, Some(&guest), None).await;
    assert_eq!(res.body["fromVocals"], true, "{:?}", res.body);
    assert!(res.body.get("madeWithAi").is_none());
    let res = app.call(Method::GET, &lyrics, Some(&admin), None).await;
    assert_eq!(res.body["madeRejected"], true, "{:?}", res.body);
    // Also after an update with a better method.
    let older = || async {
        sqlx::query("UPDATE karaoke_made SET method = method - 1").execute(&db.write).await.unwrap()
    };
    older().await;
    let res = app.call(Method::GET, &song, Some(&guest), None).await;
    assert!(res.body.get("madeWithAi").is_none(), "{:?}", res.body);
    let res = app.call(Method::GET, &lyrics, Some(&admin), None).await;
    assert_eq!(res.body["madeRejected"], true, "{:?}", res.body);
    let res = app.call(Method::POST, &made, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = app.call(Method::GET, &song, Some(&guest), None).await;
    assert_eq!(res.body["madeWithAi"], true, "{:?}", res.body);

    // One made with an older method is made again.
    older().await;
    let method = || async {
        sqlx::query_scalar::<_, i64>("SELECT method FROM karaoke_made")
            .fetch_one(&db.read)
            .await
            .unwrap()
    };
    let old = method().await;
    app.call(Method::GET, &song, Some(&guest), None).await;
    assert_eq!(method().await, old + 1);

    // A file somebody made takes its place by itself.
    let txt = "#TITLE:Tune\n#ARTIST:Band\n#MP3:tune.flac\n#BPM:300\n#GAP:500\n: 0 10 5 Do\nE\n";
    std::fs::write(path.with_extension("txt"), txt).unwrap();
    let res = app.call(Method::GET, &song, Some(&guest), None).await;
    assert!(res.body.get("madeWithAi").is_none(), "{:?}", res.body);
    assert_eq!(res.body["voices"][0]["lines"][0]["notes"][0]["text"], "Do");
    let res = app.call(Method::GET, setting, Some(&admin), None).await;
    assert_eq!(res.body["songs"], 0);
}

/// Asks for the state of an asked-for karaoke file until the work has ended.
async fn when_done(app: &TestApp, token: &str, make: &str) -> serde_json::Value {
    for _ in 0..100 {
        let res = app.call(Method::GET, make, Some(token), None).await;
        assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
        if res.body["state"] == "ready" || res.body["state"] == "failed" {
            return res.body;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the karaoke file never came");
}

#[tokio::test]
async fn an_admin_has_a_karaoke_file_made_with_the_switch_off() {
    let (app, db, services, admin, track, path) = one_song().await;
    let guest = app.create_user(&admin, "guest").await;
    let song = format!("/api/v1/items/{track}/karaoke");
    let lyrics = format!("/api/v1/items/{track}/lyrics");
    let make = format!("{song}/make");
    let made = format!("{song}/made");
    let stem_jobs = || async {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM jobs WHERE kind = 'karaoke.stems'")
            .fetch_one(&db.read)
            .await
            .unwrap()
    };

    // Only an admin is offered it.
    let res = app.call(Method::GET, &lyrics, Some(&admin), None).await;
    assert_eq!(res.body["canMakeKaraoke"], true, "{:?}", res.body);
    let res = app.call(Method::GET, &lyrics, Some(&guest), None).await;
    assert!(res.body.get("canMakeKaraoke").is_none(), "{:?}", res.body);
    let res = app.call(Method::POST, &make, Some(&guest), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::GET, &make, Some(&guest), None).await;
    assert_eq!(res.body, json!({ "state": "none" }));
    let res = app.call(Method::POST, "/api/v1/items/99999/karaoke/make", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // Pressed twice: the voice is separated once, and then the file is made.
    for _ in 0..2 {
        let res = app.call(Method::POST, &make, Some(&admin), None).await;
        assert_eq!(res.status, StatusCode::ACCEPTED, "{:?}", res.body);
        assert_eq!(res.body, json!({ "state": "queued" }));
    }
    assert_eq!(stem_jobs().await, 1);
    services.stems.run(mbl_core::ItemId(track), None, Arc::new(|| false)).await.unwrap();
    assert_eq!(when_done(&app, &admin, &make).await, json!({ "state": "ready" }));

    // Everyone sings from it, though MBL makes none by itself.
    let res = app.call(Method::GET, "/api/v1/karaoke/made", Some(&admin), None).await;
    assert_eq!((&res.body["enabled"], &res.body["songs"]), (&json!(false), &json!(1)));
    let res = app.call(Method::GET, &song, Some(&guest), None).await;
    assert_eq!(res.body["madeWithAi"], true, "{:?}", res.body);
    let res = app.call(Method::GET, &lyrics, Some(&admin), None).await;
    assert_eq!(res.body["madeWithAi"], true, "{:?}", res.body);
    assert!(res.body.get("canMakeKaraoke").is_none());
    let res = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(res.body, json!({ "state": "ready" }));

    // Taken away, it is not offered but can be asked for; the voice is there already.
    let res = app.call(Method::DELETE, &made, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let res = app.call(Method::GET, &lyrics, Some(&admin), None).await;
    assert_eq!(res.body["madeRejected"], true, "{:?}", res.body);
    assert!(res.body.get("canMakeKaraoke").is_none());
    let res = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(res.body, json!({ "state": "ready" }));
    assert_eq!(stem_jobs().await, 1);

    // Words that are not sung there, and then none with times.
    app.call(Method::DELETE, &made, Some(&admin), None).await;
    let other = "[00:00.10]one two three four five six seven\n[00:04.80]eight nine ten eleven\n";
    std::fs::write(path.with_extension("lrc"), other).unwrap();
    let res = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(res.body, json!({ "state": "failed", "reason": "wordsDoNotFit" }));
    let res = app.call(Method::GET, &lyrics, Some(&admin), None).await;
    assert_eq!(res.body["canMakeKaraoke"], true, "it can be tried again: {:?}", res.body);
    std::fs::write(path.with_extension("lrc"), "one two three\n").unwrap();
    let res = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(res.body, json!({ "state": "failed", "reason": "noTimedLyrics" }));
    let res = app.call(Method::GET, &lyrics, Some(&admin), None).await;
    assert!(res.body.get("canMakeKaraoke").is_none(), "{:?}", res.body);
}
