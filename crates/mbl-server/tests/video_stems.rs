#![allow(clippy::unwrap_used)]

//! Karaoke K7 Y5: voice separation for a video from a site. Off until an admin turns it on;
//! asking needs the extractor plugin; a separated video gives notes from its voice and a
//! backing track.

mod common;

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use common::TestApp;
use mbl_ai::stems::{StemModel, X_OUT_LEN, XT_OUT_LEN};
use serde_json::json;

const KEY: &str = "youtube:Sj_9CiNkkn4";

/// A stand-in network, so the engine counts as installed.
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

#[tokio::test]
async fn a_video_is_separated_only_when_turned_on_and_then_sings_from_its_voice() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    sqlx::query(
        "INSERT INTO online_songs (key, title, artist, duration_ms, updated_at)
         VALUES (?, 'Waterloo', 'ABBA', 166000, 1)",
    )
    .bind(KEY)
    .execute(&db.write)
    .await
    .unwrap();
    let stems = format!("/api/v1/online/songs/{KEY}/karaoke/stems");

    // Off by default, and no engine yet.
    let setting = app.call(Method::GET, "/api/v1/karaoke/video-stems", Some(&anna), None).await;
    assert_eq!(setting.status, StatusCode::OK);
    assert_eq!(setting.body["enabled"], false);
    let status = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!(status.status, StatusCode::OK, "{}", status.body);
    assert_eq!(status.body["state"], "none");
    assert_eq!(status.body["songKey"], KEY);
    assert_eq!(status.body["canSeparate"], false);

    // The button for a karaoke file says what is missing.
    let make = format!("/api/v1/online/songs/{KEY}/karaoke/make");
    sqlx::query(
        "INSERT INTO online_lyrics_cache (song_key, provider, synced, lyrics, fetched_at)
         VALUES (?, 'lrclib', 1, ?, ?)",
    )
    .bind(KEY)
    .bind("[re:MBL words]\n[00:01.00]la la\n[00:04.00]la\n")
    .bind(mbl_core::time::now_ms())
    .execute(&db.write)
    .await
    .unwrap();
    let lyrics_setting = app.call(Method::GET, "/api/v1/system/lyrics", Some(&admin), None).await;
    let mut lyrics_on = lyrics_setting.body.clone();
    lyrics_on["enabled"] = json!(true);
    app.call(Method::PUT, "/api/v1/system/lyrics", Some(&admin), Some(lyrics_on)).await;
    let refused = app.call(Method::POST, &make, Some(&anna), None).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let missing = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(missing.status, StatusCode::ACCEPTED, "{}", missing.body);
    assert_eq!(missing.body, json!({ "state": "failed", "reason": "notInstalled" }));

    services.stems.use_model(Arc::new(MixIsVocals));
    let missing = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(missing.body, json!({ "state": "failed", "reason": "videosOff" }));
    let off = app.call(Method::POST, &stems, Some(&admin), None).await;
    assert_eq!(off.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", off.body);
    assert!(off.body.to_string().contains("Turn on"), "{}", off.body);

    // Only admins turn it on; then admins may separate, but not other viewers.
    let body = json!({ "enabled": true });
    let refused =
        app.call(Method::PUT, "/api/v1/karaoke/video-stems", Some(&anna), Some(body.clone())).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let on = app.call(Method::PUT, "/api/v1/karaoke/video-stems", Some(&admin), Some(body)).await;
    assert_eq!(on.body["enabled"], true, "{}", on.body);
    assert_eq!(on.body["engineInstalled"], true);
    let status = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!(status.body["canSeparate"], true);
    let status = app.call(Method::GET, &stems, Some(&anna), None).await;
    assert_eq!(status.body["canSeparate"], false);
    let not_admin = app.call(Method::POST, &stems, Some(&anna), None).await;
    assert_eq!(not_admin.status, StatusCode::FORBIDDEN);

    // Without the yt-dlp plugin there is no sound to fetch.
    let no_plugin = app.call(Method::POST, &stems, Some(&admin), None).await;
    assert_eq!(no_plugin.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", no_plugin.body);
    assert!(no_plugin.body.to_string().contains("yt-dlp"), "{}", no_plugin.body);

    // Nothing separated: no notes, no backing.
    let notes = app
        .call(Method::GET, &format!("/api/v1/online/songs/{KEY}/karaoke"), Some(&anna), None)
        .await;
    assert_eq!(notes.status, StatusCode::NOT_FOUND);
    let backing = format!("/api/v1/online/songs/{KEY}/karaoke/backing");
    assert_eq!(
        app.call(Method::GET, &backing, Some(&anna), None).await.status,
        StatusCode::NOT_FOUND
    );

    // As a finished separation leaves it.
    let file = mbl_db::repo::maintenance::db_file(&db).await.unwrap().unwrap();
    let dir = std::path::Path::new(&file).parent().unwrap().join("stems/youtube/Sj_9CiNkkn4");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("backing.m4a"), b"not really aac").unwrap();
    let stored = json!({
        "version": 1, "path": KEY, "size": 0, "modifiedMs": 0, "engine": "stand-in",
        "notes": [
            { "startMs": 1000, "durationMs": 400, "midi": 60 },
            { "startMs": 1500, "durationMs": 400, "midi": 64 },
            { "startMs": 4000, "durationMs": 600, "midi": 67 }
        ]
    });
    std::fs::write(dir.join("melody.json"), stored.to_string()).unwrap();

    let status = app.call(Method::GET, &stems, Some(&anna), None).await;
    assert_eq!(status.body["state"], "ready", "{}", status.body);
    assert_eq!(status.body["notes"], 3);
    let notes = app
        .call(Method::GET, &format!("/api/v1/online/songs/{KEY}/karaoke"), Some(&anna), None)
        .await;
    assert_eq!(notes.status, StatusCode::OK, "{}", notes.body);
    assert_eq!(notes.body["fromVocals"], true);
    assert_eq!(notes.body["songKey"], KEY);
    let lines = notes.body["voices"][0]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2, "a pause starts a line: {lines:?}");
    let got = app.call(Method::GET, &backing, Some(&anna), None).await;
    assert_eq!(got.status, StatusCode::OK);
    // The voice is there: the karaoke file is made at once.
    let lyrics = format!("/api/v1/online/songs/{KEY}/lyrics");
    let before = app.call(Method::GET, &lyrics, Some(&admin), None).await;
    assert_eq!(before.body["canMakeKaraoke"], true, "{}", before.body);
    let file = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(file.body, json!({ "state": "ready" }));
    let sung = app
        .call(Method::GET, &format!("/api/v1/online/songs/{KEY}/karaoke"), Some(&anna), None)
        .await;
    assert_eq!(sung.body["madeWithAi"], true, "{}", sung.body);
    // Asking again keeps the result.
    let again = app.call(Method::POST, &stems, Some(&admin), None).await;
    assert_eq!(again.status, StatusCode::ACCEPTED, "{}", again.body);
    assert_eq!(again.body["state"], "ready");
}

/// Karaoke K7 Y7b: a karaoke file made for another recording is moved onto the video's own
/// voice, once, and an admin's own setting is never overruled by that.
#[tokio::test]
async fn a_karaoke_files_timing_is_found_from_the_separated_voice() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    sqlx::query("INSERT INTO online_songs (key, title, updated_at) VALUES (?, 'Song', 1)")
        .bind(KEY)
        .execute(&db.write)
        .await
        .unwrap();
    // One beat is 100 ms. A tune with no two bars alike.
    let tune: Vec<(u64, u64, i32)> =
        (0..90u64).map(|i| (i * 6 + i * i % 5, 4, (i * i * 7 % 13) as i32)).collect();
    let file = |shift: u64| {
        let notes: String = tune.iter().map(|(b, l, p)| format!(": {b} {l} {p} la\n")).collect();
        format!("#TITLE:Song\n#ARTIST:X\n#BPM:150\n#GAP:{}\n{notes}E\n", 1_000 + shift)
    };
    let upload = format!("/api/v1/online/songs/{KEY}/karaoke/file");
    let lyrics = format!("/api/v1/online/songs/{KEY}/lyrics");
    let offset = format!("{lyrics}/offset");
    let save = async |text: String, query: &str| {
        let request = axum::http::Request::builder()
            .method(Method::POST)
            .uri(format!("{upload}{query}"))
            .header("authorization", format!("Bearer {admin}"))
            .header("content-type", "text/plain")
            .body(axum::body::Body::from(text))
            .unwrap();
        app.send(request).await.status
    };
    assert_eq!(save(file(0), "").await, StatusCode::OK);
    let before = app.call(Method::GET, &lyrics, Some(&anna), None).await;
    assert_eq!((&before.body["offsetMs"], &before.body["offsetAuto"]), (&json!(0), &json!(false)));
    let too_early = app.call(Method::POST, &offset, Some(&admin), None).await;
    assert_eq!(too_early.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(too_early.body.to_string().contains("Separate"), "{}", too_early.body);

    // The voice in the video comes 4.2 s after the file's notes.
    let db_file = mbl_db::repo::maintenance::db_file(&db).await.unwrap().unwrap();
    let dir = std::path::Path::new(&db_file).parent().unwrap().join("stems/youtube/Sj_9CiNkkn4");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("backing.m4a"), b"not really aac").unwrap();
    let voice: Vec<_> = tune
        .iter()
        .map(|(b, l, p)| json!({ "startMs": 5_200 + b * 100, "durationMs": l * 100, "midi": p + 60 }))
        .collect();
    let stored = json!({ "version": 2, "path": KEY, "size": 0, "modifiedMs": 0,
        "engine": "stand-in", "notes": voice });
    std::fs::write(dir.join("melody.json"), stored.to_string()).unwrap();

    let found = app.call(Method::GET, &lyrics, Some(&anna), None).await;
    assert_eq!(found.body["offsetMs"], 4_200, "{}", found.body);
    assert_eq!(found.body["offsetAuto"], true);
    assert_eq!(found.body["lines"][0]["startMs"], 5_200);
    let notes = app
        .call(Method::GET, &format!("/api/v1/online/songs/{KEY}/karaoke"), Some(&anna), None)
        .await;
    assert_eq!(notes.body["voices"][0]["lines"][0]["startMs"], 5_200, "{}", notes.body);

    // An admin's own setting stays, "on time" too, until they ask MBL again.
    let set = app.call(Method::PUT, &offset, Some(&admin), Some(json!({"offsetMs": 0}))).await;
    assert_eq!(set.status, StatusCode::OK);
    let kept = app.call(Method::GET, &lyrics, Some(&anna), None).await;
    assert_eq!((&kept.body["offsetMs"], &kept.body["offsetAuto"]), (&json!(0), &json!(false)));
    let refused = app.call(Method::POST, &offset, Some(&anna), None).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let again = app.call(Method::POST, &offset, Some(&admin), None).await;
    assert_eq!(again.body["offsetMs"], 4_200, "{}", again.body);

    // Another file gets its own timing.
    assert_eq!(save(file(3_000), "?replace=true").await, StatusCode::OK);
    let other = app.call(Method::GET, &lyrics, Some(&anna), None).await;
    assert_eq!(other.body["offsetMs"], 1_200, "{}", other.body);
}

/// A tune of chords as an M4A file, `lead` seconds in and `up` semitones higher.
fn write_music(path: &std::path::Path, lead: f32, up: i32) {
    const RATE: f32 = 11_025.0;
    let mut state = 7u32;
    let mut sound = vec![0u8; (lead * RATE) as usize * 4];
    for _ in 0..90 {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let root = 48 + ((state >> 16) % 12) as i32 + up;
        let third = if state >> 28 & 1 == 0 { 3 } else { 4 };
        for i in 0..(0.5 * RATE) as usize {
            let t = i as f32 / RATE;
            let sum: f32 = [root, root + third, root + 7]
                .iter()
                .map(|n| {
                    let hz = 440.0 * ((*n as f32 - 69.0) / 12.0).exp2();
                    (std::f32::consts::TAU * hz * t).sin()
                })
                .sum();
            sound.extend_from_slice(&(sum * 0.2).to_le_bytes());
        }
    }
    let raw = path.with_extension("raw");
    std::fs::write(&raw, sound).unwrap();
    let status = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "f32le", "-ar", "11025", "-ac", "1", "-i"])
        .arg(&raw)
        .args(["-ar", "44100", "-ac", "2", "-c:a", "aac"])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

/// Karaoke K7 Y7d: an instrumental version borrows the original's karaoke file, moved and
/// transposed to where its music is.
#[tokio::test]
async fn a_karaoke_version_borrows_the_originals_notes_where_its_music_is() {
    const VERSION: &str = "youtube:wphW2H4ucg4";
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    for (key, title, of) in
        [(KEY, "Waterloo", None), (VERSION, "Waterloo (Karaoke Version)", Some(KEY))]
    {
        sqlx::query(
            "INSERT INTO online_songs (key, title, artist, version_of, updated_at)
             VALUES (?, ?, 'ABBA', ?, 1)",
        )
        .bind(key)
        .bind(title)
        .bind(of)
        .execute(&db.write)
        .await
        .unwrap();
    }
    let file = "#TITLE:Waterloo\n#ARTIST:ABBA\n#BPM:300\n#GAP:1000\n: 0 4 5 My\n: 4 4 7  my\nE\n";
    let request = axum::http::Request::builder()
        .method(Method::POST)
        .uri(format!("/api/v1/online/songs/{KEY}/karaoke/file"))
        .header("authorization", format!("Bearer {admin}"))
        .header("content-type", "text/plain")
        .body(axum::body::Body::from(file))
        .unwrap();
    assert_eq!(app.send(request).await.status, StatusCode::OK);

    // Without the sound of both, the words come as they are.
    let lyrics = format!("/api/v1/online/songs/{VERSION}/lyrics");
    let plain = app.call(Method::GET, &lyrics, Some(&admin), None).await;
    assert_eq!(plain.body["lines"][0]["startMs"], 1_000, "{}", plain.body);
    assert_eq!(plain.body["timingPending"], false);

    let db_file = mbl_db::repo::maintenance::db_file(&db).await.unwrap().unwrap();
    let stems = std::path::Path::new(&db_file).parent().unwrap().join("stems/youtube");
    for (key, lead, up) in [(KEY, 0.0, 0), (VERSION, 4.0, -1)] {
        let dir = stems.join(key.trim_start_matches("youtube:"));
        std::fs::create_dir_all(&dir).unwrap();
        write_music(&dir.join("backing.m4a"), lead, up);
        let stored = json!({ "version": 2, "path": key, "size": 0, "modifiedMs": 0,
            "engine": "stand-in", "notes": [] });
        std::fs::write(dir.join("melody.json"), stored.to_string()).unwrap();
    }
    let mut found = app.call(Method::GET, &lyrics, Some(&admin), None).await;
    assert_eq!(found.body["timingPending"], true, "looked for in the background");
    for _ in 0..600 {
        if found.body["timingPending"] == false {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        found = app.call(Method::GET, &lyrics, Some(&admin), None).await;
    }
    assert_eq!(found.body["offsetAuto"], true, "{}", found.body);
    let offset = found.body["offsetMs"].as_i64().unwrap();
    assert!((3_900..=4_100).contains(&offset), "{offset}");
    assert_eq!(found.body["lines"][0]["startMs"], 1_000 + offset);
    assert_eq!(found.body["songKey"], VERSION);
    let notes = app
        .call(Method::GET, &format!("/api/v1/online/songs/{VERSION}/karaoke"), Some(&admin), None)
        .await;
    let first = &notes.body["voices"][0]["lines"][0]["notes"][0];
    assert_eq!(first["startMs"], 1_000 + offset, "{}", notes.body);
    assert_eq!(first["pitch"], 4, "a semitone lower, as the version is played");
}

/// Karaoke K7 Y7e: admins see what separated videos take, remove them and set a limit; a
/// change to one setting leaves the others.
#[tokio::test]
async fn separated_videos_are_listed_and_removed() {
    let (app, db, _services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    sqlx::query(
        "INSERT INTO online_songs (key, title, artist, updated_at)
         VALUES (?, 'Waterloo', 'ABBA', 4000000000000)",
    )
    .bind(KEY)
    .execute(&db.write)
    .await
    .unwrap();
    let db_file = mbl_db::repo::maintenance::db_file(&db).await.unwrap().unwrap();
    let dir = std::path::Path::new(&db_file).parent().unwrap().join("stems/youtube/Sj_9CiNkkn4");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("backing.m4a"), [0; 1000]).unwrap();
    std::fs::write(dir.join("melody.json"), [0; 24]).unwrap();

    let list = "/api/v1/karaoke/video-stems/videos";
    let one = format!("{list}/{KEY}");
    assert_eq!(app.call(Method::GET, list, Some(&anna), None).await.status, StatusCode::FORBIDDEN);
    let found = app.call(Method::GET, list, Some(&admin), None).await;
    assert_eq!(found.body["totalBytes"], 1_024, "{}", found.body);
    assert_eq!(found.body["videos"][0]["artist"], "ABBA");
    assert_eq!(found.body["videos"][0]["lastPlayedAtMs"], 4_000_000_000_000_i64);

    let setting = "/api/v1/karaoke/video-stems";
    let put = async |body| app.call(Method::PUT, setting, Some(&admin), Some(body)).await;
    let on = put(json!({ "enabled": true, "ahead": true })).await;
    assert_eq!((&on.body["ahead"], &on.body["limitGb"]), (&json!(true), &json!(10)));
    let limit = put(json!({ "limitGb": 5 })).await;
    assert_eq!(limit.body["enabled"], true, "{}", limit.body);
    assert_eq!((&limit.body["ahead"], &limit.body["limitGb"]), (&json!(true), &json!(5)));

    let refused = app.call(Method::DELETE, &one, Some(&anna), None).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let gone = app.call(Method::DELETE, &one, Some(&admin), None).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    assert!(!dir.exists());
    let again = app.call(Method::DELETE, &one, Some(&admin), None).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    let odd = format!("{list}/youtube:..%2F..%2Fx");
    let odd = app.call(Method::DELETE, &odd, Some(&admin), None).await;
    assert_eq!(odd.status, StatusCode::NOT_FOUND);
}

/// A made-up song: its lines as timed lyrics, `late` ms after where the voice sings them, and
/// the notes of the voice.
fn made_up(late: u64) -> (String, Vec<serde_json::Value>) {
    let (mut text, mut notes, mut at) = (String::new(), Vec::new(), 12_000u64);
    let mut state = 11u64;
    for _ in 0..30 {
        let ms = at + late;
        let stamp = format!("[{:02}:{:02}.{:02}]", ms / 60_000, ms / 1000 % 60, ms % 1000 / 10);
        text.push_str(&format!("{stamp}la la la la la\n"));
        for _ in 0..5 {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
            let (length, midi) = (250 + state / 97 % 20 * 10, 57 + state / 1_009 % 8);
            notes.push(json!({ "startMs": at, "durationMs": length, "midi": midi }));
            at += length + 40;
        }
        at += 500 + state / 7 % 220 * 10;
    }
    (text, notes)
}

/// Lyrics for a recording with another intro, or of another length, are placed on the video's
/// voice when somebody asks for a karaoke file.
#[tokio::test]
async fn the_words_are_placed_on_the_videos_voice_before_a_file_is_made() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    let (right, voice) = made_up(0);
    let (late, _) = made_up(8_000);
    // The words of each line come in somewhere in its phrase, never at the same place.
    let uneven: String = voice
        .iter()
        .step_by(5)
        .zip(0..)
        .map(|(first, i)| first["startMs"].as_u64().unwrap() + 200 + i * 7 % 5 * 450)
        .map(|ms| {
            let (minutes, secs, rest) = (ms / 60_000, ms / 1000 % 60, ms % 1000 / 10);
            format!("[{minutes:02}:{secs:02}.{rest:02}]la la la la la\n")
        })
        .collect();
    // LRCLIB knows the song in two lengths; only one is as long as the video.
    let hit = |secs: u32, text: &str| json!({ "trackName": "Tune", "artistName": "Band", "duration": secs, "syncedLyrics": text });
    let wrong = "[00:20.00]na na na na na\n".repeat(30);
    let answer = json!([hit(240, &wrong), hit(166, &right)]);
    let router = axum::Router::new()
        .route("/api/search", axum::routing::get(move || async move { axum::Json(answer) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let lrclib = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    for (key, value) in [("lyrics_online_enabled", "true"), ("lyrics_lrclib_url", &lrclib)] {
        mbl_db::repo::settings::SettingsRepo::new(db.clone()).set(key, value).await.unwrap();
    }

    let db_file = mbl_db::repo::maintenance::db_file(&db).await.unwrap().unwrap();
    let stems = std::path::Path::new(&db_file).parent().unwrap().join("stems/youtube");
    let now = mbl_core::time::now_ms() / 1000;
    for (id, title, kept) in [
        ("Sj_9CiNkkn4", "Tune", &late),
        ("wphW2H4ucg4", "Tune", &wrong),
        ("aaaaaaaaaaa", "Other", &wrong),
        ("bbbbbbbbbbb", "Third", &uneven),
    ] {
        let key = format!("youtube:{id}");
        sqlx::query(
            "INSERT INTO online_songs (key, title, artist, duration_ms, updated_at)
             VALUES (?, ?, 'Band', 166000, 1)",
        )
        .bind(&key)
        .bind(title)
        .execute(&db.write)
        .await
        .unwrap();
        mbl_db::repo::online_songs::save_cached(&db, &key, Some("lrclib"), true, kept, now)
            .await
            .unwrap();
        let dir = stems.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("backing.m4a"), b"not really aac").unwrap();
        let stored = json!({ "version": 2, "path": key, "size": 0, "modifiedMs": 0,
            "engine": "stand-in", "notes": voice });
        std::fs::write(dir.join("melody.json"), stored.to_string()).unwrap();
    }
    let url = |id: &str, what: &str| format!("/api/v1/online/songs/youtube:{id}/{what}");

    // Another intro: the words are moved, and the file made from them there.
    let make = url("Sj_9CiNkkn4", "karaoke/make");
    let made = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(made.body, json!({ "state": "ready" }));
    let lyrics = app.call(Method::GET, &url("Sj_9CiNkkn4", "lyrics"), Some(&admin), None).await;
    assert_eq!(lyrics.body["offsetAuto"], true, "{}", lyrics.body);
    let offset = lyrics.body["offsetMs"].as_i64().unwrap();
    assert!((-8_100..=-7_900).contains(&offset), "{offset}");
    let song = app.call(Method::GET, &url("Sj_9CiNkkn4", "karaoke"), Some(&admin), None).await;
    assert_eq!(song.body["madeWithAi"], true, "{}", song.body);
    assert_eq!(song.body["voices"][0]["lines"][0]["startMs"], 12_000);

    // Another recording's words: those for one as long as the video take their place.
    let find = url("wphW2H4ucg4", "lyrics/offset");
    let found = app.call(Method::POST, &find, Some(&admin), None).await;
    assert_eq!((found.status, &found.body["offsetMs"]), (StatusCode::OK, &json!(0)));
    let make = url("wphW2H4ucg4", "karaoke/make");
    let made = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(made.body, json!({ "state": "ready" }));

    // Lines that start in the middle of the singing: not trusted, until somebody has heard it.
    let make = url("bbbbbbbbbbb", "karaoke/make");
    let made = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(made.body, json!({ "state": "failed", "reason": "wordsDoNotFit" }));
    let offset = url("bbbbbbbbbbb", "lyrics/offset");
    let body = json!({ "offsetMs": -200 });
    let set = app.call(Method::PUT, &offset, Some(&admin), Some(body)).await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let made = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(made.body, json!({ "state": "ready" }));
    let lyrics = app.call(Method::GET, &url("bbbbbbbbbbb", "lyrics"), Some(&admin), None).await;
    assert_eq!(lyrics.body["offsetMs"], -200, "left where it was set: {}", lyrics.body);
    assert_eq!(lyrics.body["placedMs"], -200, "which is on time from now on");
    // Moved a little, the file is made again and what was on time stays so.
    let body = json!({ "offsetMs": -300 });
    app.call(Method::PUT, &offset, Some(&admin), Some(body)).await;
    let song = app.call(Method::GET, &url("bbbbbbbbbbb", "karaoke"), Some(&admin), None).await;
    assert_eq!(song.body["madeWithAi"], true, "{}", song.body);
    let lyrics = app.call(Method::GET, &url("bbbbbbbbbbb", "lyrics"), Some(&admin), None).await;
    let shown = (&lyrics.body["offsetMs"], &lyrics.body["placedMs"]);
    assert_eq!(shown, (&json!(-300), &json!(-200)), "{}", lyrics.body);

    // Nothing that fits: the words stay as they were, and it is told.
    let make = url("aaaaaaaaaaa", "karaoke/make");
    let made = app.call(Method::POST, &make, Some(&admin), None).await;
    assert_eq!(made.body, json!({ "state": "failed", "reason": "wordsDoNotFit" }));
    let lyrics = app.call(Method::GET, &url("aaaaaaaaaaa", "lyrics"), Some(&admin), None).await;
    assert_eq!((&lyrics.body["offsetMs"], &lyrics.body["offsetAuto"]), (&json!(0), &json!(false)));
    let find = url("aaaaaaaaaaa", "lyrics/offset");
    let found = app.call(Method::POST, &find, Some(&admin), None).await;
    assert_eq!(found.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", found.body);
}
