//! Subtitles generated from a film's speech: a real film where "someone speaks" from 2 to 4 s of
//! every 6 s, and a stand-in recognizer that says which stretch it heard.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

#[derive(Debug, Default)]
struct CountingRecognizer {
    heard: AtomicUsize,
}

#[async_trait::async_trait]
impl mbl_ai::SpeechRecognizer for CountingRecognizer {
    fn name(&self) -> String {
        "test-whisper".into()
    }
    fn uses_gpu(&self) -> bool {
        false
    }
    async fn transcribe(&self, pcm: &[f32], language: Option<&str>) -> Option<String> {
        assert_eq!(language, Some("sv"));
        // About 2.3 s of 16 kHz audio per stretch.
        assert!((25_000..45_000).contains(&pcm.len()), "{} samples", pcm.len());
        let n = self.heard.fetch_add(1, Ordering::SeqCst);
        // Whisper's usual words for silence are dropped.
        Some(if n == 3 { "[Music]".into() } else { format!("Line {n}") })
    }
}

fn cue_starts(srt: &str) -> Vec<i64> {
    srt.lines()
        .filter_map(|l| l.split_once(" --> ").map(|(a, _)| a.trim().to_owned()))
        .map(|t| {
            let (clock, ms) = t.split_once(',').unwrap();
            let parts: Vec<i64> = clock.split(':').map(|p| p.parse().unwrap()).collect();
            parts.iter().fold(0, |acc, p| acc * 60 + p) * 1000 + ms.parse::<i64>().unwrap()
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn subtitles_are_generated_from_the_speech_and_added_as_a_track() {
    let (app, db, _services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let fixture = common::seed_playback_fixtures(&app, &db, &admin).await;
    let member = app.create_user(&admin, "viewer").await;

    let movies = std::path::Path::new(&app.media_dir("Movies")).to_owned();
    let movie = movies.join("Heat (1995).mp4");
    let made = std::process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i"])
        .arg("color=c=black:s=64x36:d=30")
        .args(["-f", "lavfi", "-i"])
        .arg("aevalsrc='if(between(mod(t,6),2,4),0.5*sin(2*PI*600*t),0.002*sin(2*PI*90*t))':s=16000:d=30")
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"])
        .arg(&movie)
        .status()
        .expect("ffmpeg runs");
    assert!(made.success());
    sqlx::query(
        "INSERT INTO streams (part_id, idx, kind, codec, language, is_default) VALUES (?, 1, 'audio', 'aac', 'swe', 1)",
    )
    .bind(fixture.movie_part_id)
    .execute(&db.write)
    .await
    .unwrap();

    // An optimised copy beside the film does not take the track from the original.
    common::add_optimized_copy(&app, &db, fixture.movie_id).await;

    let path = format!("/api/v1/items/{}/subtitles/generate", fixture.movie_id);
    // Without a recognizer the server says what is missing.
    mbl_ai::set_engines(mbl_ai::Engines { describer: None, detector: None, recognizer: None });
    let none = app.call(Method::POST, &path, Some(&admin), Some(json!({"language": "sv"}))).await;
    assert_eq!(none.status, StatusCode::SERVICE_UNAVAILABLE, "{}", none.body);

    let recognizer = Arc::new(CountingRecognizer::default());
    mbl_ai::set_engines(mbl_ai::Engines {
        describer: None,
        detector: None,
        recognizer: Some(recognizer.clone()),
    });
    // Admins only; a language is needed.
    let refused =
        app.call(Method::POST, &path, Some(&member), Some(json!({"language": "sv"}))).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let bad =
        app.call(Method::POST, &path, Some(&admin), Some(json!({"language": "svenska"}))).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    let started =
        app.call(Method::POST, &path, Some(&admin), Some(json!({"language": "sv"}))).await;
    assert_eq!(started.status, StatusCode::ACCEPTED, "{}", started.body);
    assert_eq!(started.body["state"], "running");
    assert_eq!(started.body["engine"], "test-whisper");

    let mut status = started.body;
    for _ in 0..300 {
        if status["state"] != "running" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        status = app.call(Method::GET, &path, Some(&admin), None).await.body;
    }
    assert_eq!(status["state"], "done", "{status}");
    assert_eq!(status["fileName"], "Heat (1995).sv.whisper.srt");
    // Five stretches of speech in 30 s; the "[Music]" one gives no cue.
    assert_eq!(recognizer.heard.load(Ordering::SeqCst), 5);
    assert_eq!(status["cues"], 4);
    assert_eq!(status["partId"], fixture.movie_part_id);

    let srt = std::fs::read_to_string(movies.join("Heat (1995).sv.whisper.srt")).unwrap();
    let starts = cue_starts(&srt);
    assert_eq!(starts.len(), 4, "{srt}");
    for (start, expected) in starts.iter().zip([2_000, 8_000, 14_000, 26_000]) {
        assert!((start - expected).abs() <= 300, "cue at {start} ms, expected ~{expected}\n{srt}");
    }
    assert!(srt.contains("Line 0") && srt.contains("Line 4") && !srt.contains("Music"));

    // The new track plays like any other subtitle.
    let index = status["streamIndex"].as_u64().unwrap();
    let vtt = app
        .call(
            Method::GET,
            &format!("/api/v1/stream/subtitles/{}/{index}.vtt", fixture.movie_part_id),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(vtt.status, StatusCode::OK);
    assert!(vtt.body.as_str().unwrap_or_default().contains("Line 2"));
    let title: Option<String> =
        sqlx::query_scalar("SELECT title FROM streams WHERE part_id = ? AND idx = ?")
            .bind(fixture.movie_part_id)
            .bind(index as i64)
            .fetch_one(&db.read)
            .await
            .unwrap();
    assert_eq!(title.as_deref(), Some("Whisper"));

    // Made again: the same track and file, not a second one.
    let again = app.call(Method::POST, &path, Some(&admin), Some(json!({"language": "sv"}))).await;
    assert_eq!(again.status, StatusCode::ACCEPTED);
    let mut status = again.body;
    for _ in 0..300 {
        if status["state"] != "running" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        status = app.call(Method::GET, &path, Some(&admin), None).await.body;
    }
    assert_eq!(status["state"], "done", "{status}");
    assert_eq!(status["streamIndex"].as_u64(), Some(index));
    let tracks: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM streams WHERE part_id = ? AND kind = 'subtitle' AND title = 'Whisper'",
    )
    .bind(fixture.movie_part_id)
    .fetch_one(&db.read)
    .await
    .unwrap();
    assert_eq!(tracks, 1);

    // Nothing runs now, so there is nothing to stop.
    let stop = app.call(Method::DELETE, &path, Some(&admin), None).await;
    assert_eq!(stop.status, StatusCode::CONFLICT);
}
