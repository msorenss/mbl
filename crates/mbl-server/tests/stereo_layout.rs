#![allow(clippy::unwrap_used)]
//! Quest Q-S2–Q-S4: the stereo 3D and 180°/360° layout of a video, read from real files'
//! metadata or names, reported on the title and in the playback answer, and kept when the
//! server converts the video.
mod common;
use axum::http::{Method, StatusCode};
use common::{TestApp, seed_playback_fixtures};
use mbl_probe::FfTools;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Write a two-colour test picture: red for the left eye, blue for the right one, packed
/// side by side (`hstack`) or over-under (`vstack`), each eye `w`×`h`.
async fn make_file(
    tools: &FfTools,
    path: &Path,
    stack: &str,
    eye: (u32, u32),
    codec: &str,
    tag: Option<&str>,
) {
    let (w, h) = eye;
    let graph = format!(
        "color=c=red:s={w}x{h}:r=10:d=2[l];color=c=blue:s={w}x{h}:r=10:d=2[r];[l][r]{stack}=inputs=2,format=yuv420p[v]"
    );
    let mut cmd = tokio::process::Command::new(&tools.ffmpeg);
    cmd.args(["-nostdin", "-v", "error", "-y", "-filter_complex", &graph, "-map", "[v]"])
        .args(["-c:v", codec, "-g", "10", "-threads", "1"]);
    if let Some(tag) = tag {
        cmd.args(["-metadata:s:v:0", &format!("stereo_mode={tag}")]);
    }
    let output = cmd.args(["-f", "matroska"]).arg(path).output().await.unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

/// Point the seeded film at `path` with a fresh probe and no seeded streams.
async fn use_file(db: &mbl_db::Db, tools: &FfTools, path: &Path, part: i64) {
    let info = tools.probe(path, Duration::from_secs(15)).await.unwrap();
    sqlx::query("UPDATE media_parts SET path=?, probe=?, duration_ms=? WHERE id=?")
        .bind(path.to_str().unwrap())
        .bind(serde_json::to_string(&info).unwrap())
        .bind(info.duration_ms as i64)
        .bind(part)
        .execute(&db.write)
        .await
        .unwrap();
    sqlx::query("DELETE FROM streams WHERE part_id=?").bind(part).execute(&db.write).await.unwrap();
}

async fn play(app: &TestApp, admin: &str, item: i64) -> Value {
    play_with(app, admin, json!({ "itemId": item, "profile": "chrome", "startMs": 0 })).await
}

async fn play_with(app: &TestApp, admin: &str, request: Value) -> Value {
    let response = app.call(Method::POST, "/api/v1/playback", Some(admin), Some(request)).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    response.body
}

async fn stop(app: &TestApp, admin: &str, response: &Value) {
    let id = response["sessionId"].as_str().unwrap();
    app.call(Method::POST, &format!("/api/v1/playback/{id}/stop"), Some(admin), None).await;
}

async fn version_layout(app: &TestApp, admin: &str, item: i64) -> (Value, Value) {
    let detail = app.call(Method::GET, &format!("/api/v1/items/{item}"), Some(admin), None).await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.body);
    let version = &detail.body["versions"][0];
    (version["stereoMode"].clone(), version["projection"].clone())
}

/// The first frame of a converted stream (its init segment and first fragment), as RGB rows.
async fn first_frame(tools: &FfTools, init: PathBuf, fragment: PathBuf) -> (u32, u32, Vec<u8>) {
    let mut bytes = tokio::fs::read(init).await.unwrap();
    bytes.extend(tokio::fs::read(fragment).await.unwrap());
    let dir = tempfile::tempdir().unwrap();
    let joined = dir.path().join("first.mp4");
    tokio::fs::write(&joined, bytes).await.unwrap();
    let info = tools.probe(&joined, Duration::from_secs(15)).await.unwrap();
    let video = info.primary_video().unwrap();
    let (w, h) = (video.width.unwrap(), video.height.unwrap());
    let output = tokio::process::Command::new(&tools.ffmpeg)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(&joined)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .output()
        .await
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    (w, h, output.stdout)
}

fn pixel(frame: &(u32, u32, Vec<u8>), x: u32, y: u32) -> (u8, u8, u8) {
    let at = ((y * frame.0 + x) * 3) as usize;
    (frame.2[at], frame.2[at + 1], frame.2[at + 2])
}

fn is_red((r, g, b): (u8, u8, u8)) -> bool {
    r > 180 && g < 80 && b < 80
}

fn is_blue((r, g, b): (u8, u8, u8)) -> bool {
    b > 180 && r < 80 && g < 80
}

#[tokio::test]
async fn stereo_and_spherical_layouts_are_reported_and_kept_when_converting() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;
    let tools = FfTools::locate("", "").await.unwrap();
    let movies = PathBuf::from(app.media_dir("Movies"));

    // Half side by side from Matroska's stereo_mode, in MPEG-2 so Chrome needs a conversion:
    // each eye 160×180 squeezed into a 320×180 (16:9) picture.
    let sbs = movies.join("Heat (1995).mkv");
    make_file(&tools, &sbs, "hstack", (160, 180), "mpeg2video", Some("left_right")).await;
    use_file(&db, &tools, &sbs, seeded.movie_part_id).await;
    assert_eq!(
        version_layout(&app, &admin, seeded.movie_id).await,
        (json!("half_sbs"), json!("flat"))
    );
    let response = play(&app, &admin, seeded.movie_id).await;
    assert_eq!(response["method"], "transcode", "{response}");
    assert_eq!(
        (response["stereoMode"].as_str(), response["projection"].as_str()),
        (Some("half_sbs"), Some("flat"))
    );
    // The converted picture keeps its shape and each eye stays in its own half.
    let session = services.stream.hls_session(response["sessionId"].as_str().unwrap()).unwrap();
    let init = session.request_init("0").await.unwrap();
    let fragment = session.request_segment("0", 0).await.unwrap();
    let frame = first_frame(&tools, init, fragment).await;
    let (w, h) = (frame.0, frame.1);
    assert!((f64::from(w) / f64::from(h) - 16.0 / 9.0).abs() < 0.05, "{w}×{h}");
    assert!(is_red(pixel(&frame, w / 4, h / 2)), "left eye {:?}", pixel(&frame, w / 4, h / 2));
    assert!(
        is_blue(pixel(&frame, w * 3 / 4, h / 2)),
        "right eye {:?}",
        pixel(&frame, w * 3 / 4, h / 2)
    );
    stop(&app, &admin, &response).await;

    // Full side by side (two 640×360 eyes) at a bit rate that needs it shrunk to 854 px: sent
    // as half SBS, no taller than the source, so 640×360 (each eye 320×360, shown at 640×360)
    // instead of 854×240 (each eye 427×240).
    let full = movies.join("Heat.1995.3D.FSBS.mkv");
    make_file(&tools, &full, "hstack", (640, 360), "mpeg2video", None).await;
    use_file(&db, &tools, &full, seeded.movie_part_id).await;
    assert_eq!(version_layout(&app, &admin, seeded.movie_id).await.0, json!("sbs"));
    let response = play_with(
        &app,
        &admin,
        json!({ "itemId": seeded.movie_id, "profile": "chrome", "startMs": 0, "maxBitrate": 800_000 }),
    )
    .await;
    assert_eq!(response["method"], "transcode", "{response}");
    assert_eq!(response["stereoMode"], "half_sbs");
    let session = services.stream.hls_session(response["sessionId"].as_str().unwrap()).unwrap();
    let init = session.request_init("0").await.unwrap();
    let fragment = session.request_segment("0", 0).await.unwrap();
    let frame = first_frame(&tools, init, fragment).await;
    assert_eq!((frame.0, frame.1), (640, 360));
    assert!(is_red(pixel(&frame, 160, 180)) && is_blue(pixel(&frame, 480, 180)));
    let master = tokio::fs::read_to_string(session.dir.join("master.m3u8")).await.unwrap();
    assert!(master.contains("RESOLUTION=640x360"), "{master}");
    stop(&app, &admin, &response).await;

    // Full over-under from the file name alone (no metadata), played directly: each eye keeps
    // its 16:9 shape, so the picture is 320×360.
    let ou = movies.join("Heat.1995.3D.OU.mkv");
    make_file(&tools, &ou, "vstack", (320, 180), "libx264", None).await;
    use_file(&db, &tools, &ou, seeded.movie_part_id).await;
    let response = play(&app, &admin, seeded.movie_id).await;
    assert_ne!(response["method"], "transcode", "{response}");
    assert_eq!(response["stereoMode"], "ou");
    stop(&app, &admin, &response).await;

    // A 360° video named so, and the same picture with no tags at all.
    let dive = movies.join("Reef_dive_360.mkv");
    make_file(&tools, &dive, "hstack", (160, 160), "libx264", None).await;
    use_file(&db, &tools, &dive, seeded.movie_part_id).await;
    assert_eq!(
        version_layout(&app, &admin, seeded.movie_id).await,
        (json!("mono"), json!("equirect_360"))
    );
    let plain = movies.join("Heat (1995).mkv");
    make_file(&tools, &plain, "hstack", (160, 180), "libx264", None).await;
    use_file(&db, &tools, &plain, seeded.movie_part_id).await;
    let response = play(&app, &admin, seeded.movie_id).await;
    assert_eq!(
        (response["stereoMode"].as_str(), response["projection"].as_str()),
        (Some("mono"), Some("flat"))
    );
    stop(&app, &admin, &response).await;
}
