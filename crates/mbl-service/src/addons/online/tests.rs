#![allow(clippy::unwrap_used)]
use std::collections::HashMap;
use std::sync::{
    Mutex as StdMutex, OnceLock,
    atomic::{AtomicUsize, Ordering},
};

use async_trait::async_trait;
use mbl_core::online::OnlineAvailability;
use serde_json::json;

use super::http::{OnlineHttp, public_ip};
use super::*;

#[derive(Debug, Clone)]
struct Reply {
    status: u16,
    kind: String,
    body: Vec<u8>,
}
#[derive(Debug, Default)]
struct FakeHttp {
    replies: StdMutex<HashMap<String, Reply>>,
    calls: AtomicUsize,
    /// Headers of the last `fetch_with`.
    headers: StdMutex<Vec<(String, String)>>,
}
impl FakeHttp {
    fn set(&self, url: &str, status: u16, kind: &str, body: Vec<u8>) {
        self.replies.lock().unwrap().insert(url.into(), Reply { status, kind: kind.into(), body });
    }
    fn search(&self, hits: serde_json::Value) {
        self.set(
            SEARCH_URL,
            200,
            "application/json",
            json!({"results":hits}).to_string().into_bytes(),
        );
    }
}
#[async_trait]
impl OnlineHttp for FakeHttp {
    async fn fetch_with(
        &self,
        url: Url,
        limit: usize,
        headers: &[(&'static str, String)],
    ) -> Result<Fetched> {
        *self.headers.lock().unwrap() =
            headers.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
        let range = headers.iter().find(|(k, _)| *k == "Range").and_then(|(_, v)| {
            let (from, to) = v.strip_prefix("bytes=")?.split_once('-')?;
            Some((from.parse::<usize>().ok()?, to.parse::<usize>().ok()?))
        });
        let mut reply = self.fetch(url, usize::MAX, false).await?;
        if let Some((from, to)) = range {
            reply.status = 206;
            // Like a server: a range past the end gives what there is.
            let to = to.min(reply.body.len().saturating_sub(1));
            reply.body = reply.body.get(from..=to).unwrap_or_default().to_vec();
        }
        if reply.body.len() > limit {
            return Err(Error::Unavailable("Source exceeds transfer limit".into()));
        }
        Ok(reply)
    }

    async fn fetch(&self, url: Url, limit: usize, _prefix: bool) -> Result<Fetched> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let key = if url.host_str() == Some("api.mwmbl.org") { SEARCH_URL } else { url.as_str() };
        let reply = self
            .replies
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .ok_or_else(|| Error::Unavailable("Missing fixture".into()))?;
        Ok(Fetched {
            url,
            status: reply.status,
            content_type: reply.kind,
            body: reply.body.into_iter().take(limit).collect(),
        })
    }
}
async fn fixture() -> (tempfile::TempDir, OnlineService, Arc<FakeHttp>, Actor) {
    let dir = tempfile::tempdir().unwrap();
    let path = camino::Utf8PathBuf::from_path_buf(dir.path().join("online.db")).unwrap();
    let db = Db::connect(&path, &mbl_db::DbOptions::default()).await.unwrap();
    let user_id = mbl_db::repo::users::UsersRepo::new(db.clone())
        .insert(
            &mbl_db::repo::users::NewUser {
                username: "viewer",
                display_name: "Viewer",
                password_hash: "unused",
                is_admin: false,
            },
            mbl_core::time::now_ms(),
        )
        .await
        .unwrap();
    let mut service =
        OnlineService::new(db).with_tools(Some(mbl_probe::FfTools::locate("", "").await.unwrap()));
    // Mwmbl only: `auto` would try a SearXNG on this machine first.
    service
        .plugins
        .update_config("webdrama", true, json!({"searchProvider": "mwmbl"}))
        .await
        .unwrap();
    let http = Arc::new(FakeHttp::default());
    service.http = http.clone();
    (dir, service, http, Actor::user(user_id))
}
fn clip() -> Vec<u8> {
    static VIDEO: OnceLock<Vec<u8>> = OnceLock::new();
    VIDEO
        .get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("clip.mp4");
            let status = std::process::Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-y",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=c=blue:s=64x64:r=2",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=24000",
                    "-t",
                    "1",
                    "-c:v",
                    "libx264",
                    "-c:a",
                    "aac",
                    "-threads",
                    "1",
                    "-pix_fmt",
                    "yuv420p",
                    "-movflags",
                    "+faststart",
                ])
                .arg(&path)
                .status()
                .unwrap();
            assert!(status.success());
            std::fs::read(path).unwrap()
        })
        .clone()
}

#[test]
fn blocks_private_reserved_credential_and_non_http_source_urls() {
    for url in [
        "file:///etc/passwd",
        "ftp://example.org/a",
        "http://localhost/a",
        "http://localhost./a",
        "http://127.1/a",
        "http://2130706433/a",
        "http://169.254.169.254/a",
        "http://100.64.0.1/a",
        "http://192.168.1.1/a",
        "http://[::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://[2002:7f00:1::]/",
        "https://user:password@example.org/",
        "http://example.org:8000/a",
    ] {
        assert!(public_url(url).is_err(), "{url}");
    }
    for ip in [
        "0.0.0.0",
        "10.0.0.1",
        "172.16.0.1",
        "192.0.0.8",
        "192.0.2.1",
        "198.18.0.1",
        "198.51.100.2",
        "203.0.113.1",
        "224.0.0.1",
        "240.0.0.1",
        "fc00::1",
        "fe80::1",
        "2001:db8::1",
        "2001:0:1::1",
        "64:ff9b::a00:1",
    ] {
        assert!(!public_ip(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["8.8.8.8", "1.1.1.1", "2001:4860:4860::8888"] {
        assert!(public_ip(ip.parse().unwrap()));
    }
    assert_eq!(
        public_url("https://example.org/show#episode").unwrap().as_str(),
        "https://example.org/show"
    );
}

#[tokio::test]
async fn public_fetch_rejects_private_literal_before_networking() {
    for url in ["http://127.0.0.1/", "http://[::1]/"] {
        assert!(matches!(
            PublicHttp.fetch(Url::parse(url).unwrap(), 1024, false).await,
            Err(Error::Validation(_))
        ));
    }
}

#[tokio::test]
async fn search_deduplicates_unsafe_urls_caches_and_limits_external_requests() {
    let (_dir, service, http, actor) = fixture().await;
    http.search(json!([
        {"url":"https://example.org/show#one","title":"Show\u{202e}","content":"Stream page"},
        {"url":"https://example.org/show#two","title":"Duplicate"},
        {"url":"http://127.0.0.1/private","title":"Private"},
        {"url":"javascript:alert(1)","title":"Script"}
    ]));
    let first = service.search(&actor, "Some show").await.unwrap();
    assert_eq!(first.results.len(), 1);
    assert_eq!(first.results[0].title, "Show");
    assert_eq!(first.results[0].availability, Availability::Unchecked);
    assert_eq!(first.results[0].media_url, None);
    service.search(&actor, "Some show").await.unwrap();
    assert_eq!(http.calls.load(Ordering::SeqCst), 1);
    assert!(matches!(service.search(&actor, "Another show").await, Err(Error::RateLimited { .. })));
    assert!(matches!(service.search(&actor, " ").await, Err(Error::Validation(_))));
    assert!(matches!(service.search(&actor, &"x".repeat(161)).await, Err(Error::Validation(_))));
}

#[tokio::test]
async fn results_carry_length_channel_date_and_a_picture_served_by_mbl() {
    let (_dir, service, http, actor) = fixture().await;
    http.search(json!([
        {"url":"https://videos.example.org/show","title":"Show one","content":"",
         "length":"3:45","author":"A channel","publishedDate":"2024-05-01T00:00:00",
         "thumbnail":"//img.example.org/a.png"},
        {"url":"https://www.youtube.com/watch?v=Sj_9CiNkkn4","title":"Show two"},
        {"url":"https://example.org/plain","title":"Show three","length":null,"author":null,
         "publishedDate":null,"thumbnail":"http://192.168.1.1/a.png"}
    ]));
    let found = service.search(&actor, "show").await.unwrap().results;
    let one = found.iter().find(|s| s.title == "Show one").unwrap();
    assert_eq!(one.duration_ms, Some(225_000));
    assert_eq!(one.channel.as_deref(), Some("A channel"));
    assert_eq!(one.published_at, Some(1_714_521_600_000));
    let key = one.thumbnail.as_deref().unwrap().strip_prefix("/api/v1/online/thumbnails/").unwrap();
    // The address of the picture itself is never given out.
    assert!(!serde_json::to_string(one).unwrap().contains("img.example.org"));
    let two = found.iter().find(|s| s.title == "Show two").unwrap();
    assert_eq!(two.thumbnail.as_deref(), Some("/api/v1/online/thumbnails/yt-Sj_9CiNkkn4"));
    assert!(!two.can_play, "no plugin plays YouTube here");
    let three = found.iter().find(|s| s.title == "Show three").unwrap();
    assert!(three.thumbnail.is_none() && three.duration_ms.is_none() && three.channel.is_none());

    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(960, 540).write_to(&mut png, image::ImageFormat::Png).unwrap();
    http.set("https://img.example.org/a.png", 200, "image/png", png.into_inner());
    let calls = http.calls.load(Ordering::SeqCst);
    let small = service.thumbnail(&actor, key).await.unwrap();
    assert_eq!(image::load_from_memory(&small).unwrap().width(), 480);
    service.thumbnail(&actor, key).await.unwrap();
    assert_eq!(http.calls.load(Ordering::SeqCst), calls + 1, "kept for the next app");

    // What is not a picture, is unknown, or tries to be another address gives nothing.
    http.set(
        "https://i.ytimg.com/vi/Sj_9CiNkkn4/mqdefault.jpg",
        200,
        "image/jpeg",
        b"<html>".to_vec(),
    );
    for bad in ["yt-Sj_9CiNkkn4", "yt-../../../../x", "unknown", ""] {
        assert!(matches!(service.thumbnail(&actor, bad).await, Err(Error::NotFound)), "{bad}");
    }
    let mut child = actor.clone();
    child.is_managed = true;
    assert!(matches!(service.thumbnail(&child, key).await, Err(Error::Forbidden)));

    // A check keeps what the search said.
    http.set("https://videos.example.org/show", 200, "video/mp4", clip());
    let checked = service.inspect(&actor, "https://videos.example.org/show").await.unwrap();
    assert_eq!(checked.duration_ms, Some(225_000));
    assert!(checked.can_play && checked.thumbnail.is_some());
}

#[tokio::test]
async fn restrictions_and_disabled_plugin_apply_before_network_or_cache() {
    let (_dir, service, http, actor) = fixture().await;
    http.search(json!([]));
    service.search(&actor, "A show").await.unwrap();
    let mut restricted = actor.clone();
    restricted.is_managed = true;
    assert!(matches!(service.search(&restricted, "A show").await, Err(Error::Forbidden)));
    assert!(matches!(
        service.inspect(&restricted, "https://example.org/show").await,
        Err(Error::Forbidden)
    ));
    restricted.is_managed = false;
    restricted.library_access = LibraryAccess::Only(vec![]);
    assert!(matches!(service.search(&restricted, "A show").await, Err(Error::Forbidden)));
    restricted.library_access = LibraryAccess::All;
    restricted.content_rating_ceiling = Some("PG".into());
    assert!(matches!(service.search(&restricted, "A show").await, Err(Error::Forbidden)));
    service.plugins.update_config("webdrama", false, json!({})).await.unwrap();
    assert!(matches!(service.search(&actor, "A show").await, Err(Error::Unavailable(_))));
    assert!(matches!(
        service.inspect(&actor, "https://example.org/show").await,
        Err(Error::Unavailable(_))
    ));
    assert_eq!(http.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn structured_series_metadata_preserves_seasons_orders_episodes_and_ignores_private_links() {
    let mut result = source("https://example.org/show");
    let html = r#"<title>Fallback</title><script type='application/ld+json'>{"@type":"TVSeries","name":"Fixture series","containsSeason":[{"@type":"TVSeason","seasonNumber":2,"episode":[{"@type":"TVEpisode","name":"Second","episodeNumber":2,"url":"/s2e2"},{"@type":"TVEpisode","name":"First","episodeNumber":1,"url":"/s2e1"},{"@type":"TVEpisode","name":"Bad","url":"http://127.0.0.1/private"}]}]}</script>"#;
    let base = Url::parse(&result.url).unwrap();
    assert!(metadata::extract(&mut result, &base, html).is_none());
    assert_eq!(result.kind, "series");
    assert_eq!(result.series_title.as_deref(), Some("Fixture series"));
    assert_eq!(result.episodes.len(), 2);
    assert_eq!(result.episodes[0].episode_number, Some(1));
    assert_eq!(result.episodes[0].season_number, Some(2));
    assert_eq!(result.episodes[0].url, "https://example.org/s2e1");
}

#[tokio::test]
async fn inspect_indexes_real_episode_metadata_and_decodes_a_media_sample() {
    let (_dir, service, http, actor) = fixture().await;
    http.set("https://example.org/episode",200,"text/html",br#"<script type="application/ld+json">{"@type":"TVEpisode","name":"Fixture episode","episodeNumber":3,"partOfSeason":{"seasonNumber":2},"partOfSeries":{"name":"Fixture show"},"associatedMedia":{"@type":"VideoObject","contentUrl":"/clip.mp4"}}</script>"#.to_vec());
    http.set("https://example.org/clip.mp4", 206, "video/mp4", clip());
    let result = service.inspect(&actor, "https://example.org/episode").await.unwrap();
    assert_eq!(result.availability, OnlineAvailability::MediaDetected);
    assert_eq!(result.has_video, Some(true));
    assert_eq!(result.series_title.as_deref(), Some("Fixture show"));
    assert_eq!(result.season_number, Some(2));
    assert_eq!(result.episode_number, Some(3));
    assert_eq!(result.media_url.as_deref(), Some("https://example.org/clip.mp4"));
    assert_eq!(
        service.repo.get(actor.user_id, &result.id).await.unwrap().unwrap().title,
        "Fixture episode"
    );
    http.search(json!([]));
    let search = service.search(&actor, "Fixture show").await.unwrap();
    assert_eq!(search.indexed.len(), 1);
    http.set("https://example.org/episode", 403, "text/html", b"Sign in".to_vec());
    let failed = service.inspect(&actor, "https://example.org/episode").await.unwrap();
    assert_eq!(failed.availability, Availability::Restricted);
    assert!(failed.media_url.is_none());
    assert!(
        service.repo.get(actor.user_id, &result.id).await.unwrap().unwrap().media_url.is_none()
    );
}

#[tokio::test]
async fn a_saved_video_keeps_what_the_search_said_about_it() {
    let (_dir, service, http, actor) = fixture().await;
    http.search(json!([{"url":"https://example.org/film","title":"A film","content":""}]));
    let found = service.search(&actor, "film").await.unwrap().results.remove(0);
    let hit = Hit {
        duration_ms: Some(60_000),
        channel: Some("The channel".into()),
        thumbnail: Some("https://example.org/film.jpg".into()),
        ..serde_json::from_value(json!({"url":found.url,"title":found.title})).unwrap()
    };
    service.remember_details(&found.id, &hit).await;
    let saved = service.save_video(&actor, &found.url, Some(&found.title)).await.unwrap();
    assert_eq!(saved.source.id, found.id);
    // After a restart the server has forgotten the search, but not what was saved.
    let later = OnlineService { details: Default::default(), ..service.clone() };
    let videos = later.saved_videos(&actor).await.unwrap();
    assert_eq!(videos.len(), 1);
    let source = &videos[0].source;
    assert_eq!((source.title.as_str(), source.duration_ms), ("A film", Some(60_000)));
    assert_eq!(source.channel.as_deref(), Some("The channel"));
    let picture = format!("/api/v1/online/thumbnails/{}", source.id);
    assert_eq!(source.thumbnail.as_deref(), Some(picture.as_str()));
    assert_eq!(source.availability, Availability::Unchecked);
}

#[tokio::test]
async fn a_long_file_with_its_index_last_is_checked_with_the_index() {
    let (dir, service, http, actor) = fixture().await;
    let path = dir.path().join("late.mp4");
    // Noise without loss, so that the index lands well past the first part.
    let status = std::process::Command::new("ffmpeg")
        .args(["-nostdin", "-y", "-v", "error", "-f", "lavfi", "-i"])
        .arg("color=c=gray:s=640x360:r=10,noise=alls=100:allf=t")
        .args(["-t", "3", "-c:v", "libx264", "-preset", "ultrafast", "-qp", "0"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    let film = std::fs::read(path).unwrap();
    assert!(film.len() > MAX_SAMPLE + 1024 * 1024, "{}", film.len());
    http.set("https://example.org/late.mp4", 206, "video/mp4", film.clone());
    let result = service.inspect(&actor, "https://example.org/late.mp4").await.unwrap();
    assert_eq!(result.availability, Availability::MediaDetected, "{}", result.detail);
    assert_eq!(result.has_video, Some(true));
    assert_eq!(http.calls.load(Ordering::SeqCst), 2);

    // Cut before its index: still not claimed to be playable.
    let cut = film[..MAX_SAMPLE + 1000].to_vec();
    http.set("https://example.org/cut.mp4", 206, "video/mp4", cut);
    let result = service.inspect(&actor, "https://example.org/cut.mp4").await.unwrap();
    assert_eq!(result.availability, Availability::Unknown);
}

#[tokio::test]
async fn pages_hls_restricted_and_invalid_media_never_claim_verified_playback() {
    let (_dir, service, http, actor) = fixture().await;
    for (path, code, kind, body, status) in [
        ("/article", 200, "text/html", b"<title>News</title>".to_vec(), Availability::ExternalPage),
        (
            "/stream",
            200,
            "application/vnd.apple.mpegurl",
            b"#EXTM3U\nhttp://127.0.0.1/private\n".to_vec(),
            Availability::ExternalPlayer,
        ),
        ("/denied", 403, "text/html", b"Blocked".to_vec(), Availability::Restricted),
        ("/missing", 404, "text/html", b"Missing".to_vec(), Availability::Unavailable),
        ("/broken", 200, "video/mp4", b"Not media".to_vec(), Availability::Unknown),
    ] {
        let url = format!("https://example.org{path}");
        http.set(&url, code, kind, body);
        let result = service.inspect(&actor, &url).await.unwrap();
        assert_eq!(result.availability, status);
        assert!(result.media_url.is_none());
    }
    assert_eq!(http.calls.load(Ordering::SeqCst), 5);
}

#[tokio::test]
async fn decoder_cannot_follow_manifest_file_references() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private.ts");
    std::fs::write(&path, clip()).unwrap();
    let playlist = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n{}\n#EXT-X-ENDLIST\n",
        path.display()
    );
    let tools = mbl_probe::FfTools::locate("", "").await.unwrap();
    assert!(probe::media_sample(playlist.as_bytes(), Some(&tools)).await.is_err());
    assert!(probe::media_sample(b"not a video", Some(&tools)).await.is_err());
}

#[tokio::test]
async fn stale_verification_and_busy_checks_do_not_offer_old_playback() {
    let (_dir, service, http, actor) = fixture().await;
    let mut old = source("https://example.org/old");
    old.availability = Availability::MediaDetected;
    old.media_url = Some("https://example.org/old.mp4".into());
    old.checked_at = Some(mbl_core::time::now_ms() - 600_000);
    let stale = fresh(old);
    assert_eq!(stale.availability, Availability::Unchecked);
    assert!(stale.media_url.is_none());
    let _busy = service.inspections.acquire_many(2).await.unwrap();
    assert!(matches!(
        service.inspect(&actor, "https://example.org/new").await,
        Err(Error::RateLimited { .. })
    ));
    assert_eq!(http.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_check_waits_for_its_turn() {
    let (_dir, service, _http, actor) = fixture().await;
    let busy = service.inspections.clone().acquire_many_owned(2).await.unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        drop(busy);
    });
    let checked = service.inspect(&actor, "https://example.org/new").await;
    assert!(!matches!(checked, Err(Error::RateLimited { .. })), "{checked:?}");
}

#[test]
fn the_log_names_only_the_host_of_an_address() {
    for url in [
        "https://r1.googlevideo.com/videoplayback?ip=203.0.113.7&sig=abc",
        "https://r1.googlevideo.com/api/manifest/hls/ip/203.0.113.7/sig/abc",
        "https://user:secret@r1.googlevideo.com/",
    ] {
        assert_eq!(host_of(url), "r1.googlevideo.com");
    }
    assert_eq!(host_of("abba waterloo"), "(no address)");
}

#[tokio::test]
async fn inspected_metadata_and_signed_urls_are_private_to_the_inspecting_user() {
    let (dir, service, http, actor) = fixture().await;
    let path = camino::Utf8PathBuf::from_path_buf(dir.path().join("online.db")).unwrap();
    let db = Db::connect(&path, &mbl_db::DbOptions::default()).await.unwrap();
    let other_id = mbl_db::repo::users::UsersRepo::new(db.clone())
        .insert(
            &mbl_db::repo::users::NewUser {
                username: "other",
                display_name: "Other",
                password_hash: "unused",
                is_admin: false,
            },
            mbl_core::time::now_ms(),
        )
        .await
        .unwrap();
    let other = Actor::user(other_id);
    let signed = "https://example.org/episode?token=private-access";
    http.set(signed, 200, "text/html", b"<title>Private episode</title>".to_vec());
    let checked = service.inspect(&actor, signed).await.unwrap();
    assert!(service.repo.get(other.user_id, &checked.id).await.unwrap().is_none());
    http.search(json!([]));
    assert_eq!(service.search(&actor, "Private episode").await.unwrap().indexed.len(), 1);
    assert!(service.search(&other, "Private episode").await.unwrap().indexed.is_empty());
    http.set(signed, 200, "text/html", b"<title>Second viewer metadata</title>".to_vec());
    service.inspect(&other, signed).await.unwrap();
    assert_eq!(
        service.repo.get(actor.user_id, &checked.id).await.unwrap().unwrap().title,
        "Private episode"
    );
    assert_eq!(
        service.repo.get(other.user_id, &checked.id).await.unwrap().unwrap().title,
        "Second viewer metadata"
    );
    mbl_db::repo::users::UsersRepo::new(db).delete(actor.user_id).await.unwrap();
    assert!(service.repo.get(actor.user_id, &checked.id).await.unwrap().is_none());
    assert!(service.repo.get(other.user_id, &checked.id).await.unwrap().is_some());
}

#[tokio::test]
async fn source_checks_honor_configured_tools_and_never_fallback_to_path() {
    let (dir, mut service, http, actor) = fixture().await;
    let url = "https://example.org/direct.mp4";
    http.set(url, 200, "video/mp4", clip());
    service = service.with_tools(None);
    assert_eq!(service.inspect(&actor, url).await.unwrap().availability, Availability::Unknown);
    service = service.with_tools(Some(mbl_probe::FfTools {
        ffprobe: dir.path().join("missing-probe"),
        ffmpeg: dir.path().join("missing-decoder"),
    }));
    let result = service.inspect(&actor, url).await.unwrap();
    assert_eq!(result.availability, Availability::Unknown);
    assert!(result.media_url.is_none());
}

#[tokio::test]
async fn searxng_uses_json_streaming_query_and_configuration_scopes_cache() {
    let (_dir, service, http, actor) = fixture().await;
    http.search(json!([{"url":"https://example.org/old","title":"Old"}]));
    service.search(&actor, "Some show").await.unwrap();
    service
        .plugins
        .update_config(
            "webdrama",
            true,
            json!({"searchProvider":"searxng","searxngUrl":"https://search.example.org/base"}),
        )
        .await
        .unwrap();
    *service.last_search.lock().await = None;
    let mut endpoint = Url::parse("https://search.example.org/base/search").unwrap();
    endpoint
        .query_pairs_mut()
        .append_pair("q", "Some show watch online")
        .append_pair("format", "json")
        .append_pair("categories", "general,videos");
    http.set(endpoint.as_str(),200,"application/json",json!({"results":[{"url":"https://example.org/watch","title":"Some show watch episodes","content":"Streaming"}]}).to_string().into_bytes());
    let result = service.search(&actor, "Some show").await.unwrap();
    assert_eq!(result.provider, "SearXNG");
    assert_eq!(result.results[0].url, "https://example.org/watch");
    assert_eq!(result.results[0].availability, Availability::Unchecked);
    assert_eq!(http.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn own_index_survives_provider_failure_and_normalizes_title_punctuation() {
    let (_dir, service, http, actor) = fixture().await;
    http.set(
        "https://example.org/show",
        200,
        "text/html",
        b"<title>Single's Inferno</title>".to_vec(),
    );
    service.inspect(&actor, "https://example.org/show").await.unwrap();
    http.set(SEARCH_URL, 503, "text/html", vec![]);
    let result = service.search(&actor, "Singles Inferno").await.unwrap();
    assert!(result.warning.is_some());
    assert_eq!(result.indexed.len(), 1);
    assert!(result.results.is_empty());
    assert!(matches!(
        service.search(&actor, "Unindexed show").await,
        Err(Error::RateLimited { .. })
    ));
}

#[tokio::test]
async fn viewing_signals_rank_above_recaps_without_approving_playback() {
    let (_dir, service, http, actor) = fixture().await;
    http.search(json!([
      {"url":"https://example.org/news","title":"Some show news recap"},
      {"url":"https://example.org/watch","title":"Some show watch episodes"}
    ]));
    let result = service.search(&actor, "Some show").await.unwrap();
    assert_eq!(result.results[0].url, "https://example.org/watch");
    assert!(result.results.iter().all(|s| s.availability == Availability::Unchecked));
}

#[tokio::test]
async fn invalid_provider_configuration_is_rejected_before_persistence() {
    let (_dir, service, _http, _actor) = fixture().await;
    for settings in [
        json!({"searchProvider":"unknown"}),
        json!({"searchProvider":"searxng","searxngUrl":"http://example.org"}),
        json!({"searchProvider":"searxng","searxngUrl":"http://user:pw@127.0.0.1:8888"}),
        json!({"searchProvider":"auto","searxngUrl":"ftp://127.0.0.1"}),
        json!({"searchProvider":"searxng","searxngUrl":"https://example.org/?token=secret"}),
    ] {
        assert!(matches!(
            service.plugins.update_config("webdrama", true, settings).await,
            Err(Error::Validation(_))
        ));
    }
    assert_eq!(
        service.plugins.get_config("webdrama").await.unwrap().settings,
        json!({"searchProvider": "mwmbl"})
    );
}

#[test]
fn episode_main_entity_wins_over_trailer_and_related_episode_media() {
    let mut result = source("https://example.org/episode");
    let base = Url::parse(&result.url).unwrap();
    let html = r##"<script type="application/ld+json">{"@graph":[{"@type":"VideoObject","name":"Trailer","contentUrl":"/trailer.mp4"},{"@type":"WebPage","mainEntity":{"@type":"TVEpisode","name":"Correct episode","url":"/episode","episodeNumber":4,"hasPart":{"@type":"TVEpisode","name":"Other episode","contentUrl":"/other.mp4"},"associatedMedia":{"@type":"VideoObject","contentUrl":"/correct.mp4"}}}]}</script>"##;
    assert_eq!(
        metadata::extract(&mut result, &base, html).as_deref(),
        Some("https://example.org/correct.mp4")
    );
    assert_eq!(result.title, "Correct episode");
    assert_eq!(result.episode_number, Some(4));
    assert!(result.episodes.is_empty(), "An episode must not become a related-episode catalogue");
}

#[test]
fn related_media_and_series_trailers_never_supply_episode_playback() {
    let mut result = source("https://example.org/episode");
    let base = Url::parse(&result.url).unwrap();
    let html = r#"<script type="application/ld+json">{"@type":"TVEpisode","name":"Current","hasPart":{"@type":"TVEpisode","name":"Other","contentUrl":"/other.mp4"}}</script>"#;
    assert!(metadata::extract(&mut result, &base, html).is_none());
    let mut result = source(base.as_str());
    let html = r#"<script type="application/ld+json">{"@type":"TVSeries","name":"Show"}</script><video src="/trailer.mp4"></video>"#;
    assert!(metadata::extract(&mut result, &base, html).is_none());
}

#[test]
fn html_sources_ignore_comments_scripts_templates_and_ambiguous_players() {
    let base = Url::parse("https://example.org/episode").unwrap();
    let html = r#"<!-- <video src='/comment.mp4'></video> --><script>const x="<video src='/script.mp4'></video>";</script><template><template></template><video src='/template.mp4'></video></template><video controls><source src='/correct.mp4?x=1&amp;y=2'></video>"#;
    let mut result = source(base.as_str());
    assert_eq!(
        metadata::extract(&mut result, &base, html).as_deref(),
        Some("https://example.org/correct.mp4?x=1&y=2")
    );
    for html in [
        r#"<video src='/one.mp4'></video><video src='/two.mp4'></video>"#,
        r#"<video><source src='/one.mp4'><source src='/two.mp4'></video>"#,
        r#"<video src='http://127.0.0.1/private'></video>"#,
        r#"<iframe src='/embed'></iframe>"#,
        r#"<video data-src='/fake.mp4'></video>"#,
    ] {
        assert!(metadata::extract(&mut source(base.as_str()), &base, html).is_none(), "{html}");
    }
}

#[tokio::test]
async fn html_episode_sources_are_decoded_but_hls_is_not_approved() {
    let (_dir, service, http, actor) = fixture().await;
    http.set(
        "https://example.org/html",
        200,
        "text/html",
        b"<title>Episode 4</title><video controls><source src='/clip.mp4'></video>".to_vec(),
    );
    http.set("https://example.org/clip.mp4", 200, "video/mp4", clip());
    let result = service.inspect(&actor, "https://example.org/html").await.unwrap();
    assert_eq!(result.availability, Availability::MediaDetected);
    assert_eq!(result.media_url.as_deref(), Some("https://example.org/clip.mp4"));
    http.set(
        "https://example.org/html",
        200,
        "text/html",
        b"<video src='/stream.m3u8'></video>".to_vec(),
    );
    http.set(
        "https://example.org/stream.m3u8",
        200,
        "application/vnd.apple.mpegurl",
        b"#EXTM3U\nhttp://127.0.0.1/private.ts\n".to_vec(),
    );
    let result = service.inspect(&actor, "https://example.org/html").await.unwrap();
    assert_eq!(result.availability, Availability::ExternalPlayer);
    assert!(result.media_url.is_none());
    assert_eq!(http.calls.load(Ordering::SeqCst), 4);
}

#[test]
fn graph_main_entity_references_and_script_type_are_respected() {
    let base = Url::parse("https://example.org/watch").unwrap();
    let mut result = source(base.as_str());
    let html = r##"<!-- <script type='application/ld+json'>{"@type":"TVEpisode","name":"Comment","contentUrl":"/wrong.mp4"}</script> --><script data-type='application/ld+json'>{"@type":"TVEpisode","name":"Wrong attribute","contentUrl":"/wrong.mp4"}</script><script type='application/ld+json'>{"@graph":[{"@type":"Movie","name":"Actual","@id":"#actual","contentUrl":"/actual.mp4"},{"@type":"TVEpisode","name":"Unrelated","contentUrl":"/wrong.mp4"},{"@type":"WebPage","url":"/watch","mainEntity":{"@id":"#actual"}}]}</script>"##;
    assert_eq!(
        metadata::extract(&mut result, &base, html).as_deref(),
        Some("https://example.org/actual.mp4")
    );
    assert_eq!(result.title, "Actual");
}

async fn login(service: &OnlineService, actor: &Actor, seed: u8) -> crate::Authenticated {
    let now = mbl_core::time::now_ms();
    let id = mbl_db::repo::sessions::SessionsRepo::new(service.db.clone())
        .insert(&mbl_db::repo::sessions::NewSession {
            user_id: actor.user_id,
            token_hash: &[seed; 32],
            device_name: None,
            client_name: None,
            now,
            expires_at: now + 600000,
        })
        .await
        .unwrap();
    crate::Authenticated { actor: actor.clone(), session_id: id }
}
fn ts_clip() -> Vec<u8> {
    static TS: OnceLock<Vec<u8>> = OnceLock::new();
    TS.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.mp4");
        let output = dir.path().join("part.ts");
        std::fs::write(&input, clip()).unwrap();
        assert!(
            std::process::Command::new("ffmpeg")
                .args(["-nostdin", "-v", "error", "-y", "-i"])
                .arg(input)
                .args(["-c", "copy", "-f", "mpegts"])
                .arg(&output)
                .status()
                .unwrap()
                .success()
        );
        std::fs::read(output).unwrap()
    })
    .clone()
}
#[test]
fn vod_hls_rewrites_all_resources_and_rejects_unsafe_or_unsupported_manifests() {
    let base = Url::parse("https://example.org/show/index.m3u8").unwrap();
    let valid = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:1,\npart.m4s\n#EXT-X-ENDLIST\n";
    let ranged_map = valid.replace("init.mp4\"", "init.mp4\",BYTERANGE=\"10@0\"");
    assert!(hls::parse(&base, &ranged_map).is_err());
    let playlist = hls::parse(&base, valid).unwrap();
    assert_eq!(
        playlist.urls,
        vec!["https://example.org/show/init.mp4", "https://example.org/show/part.m4s"]
    );
    assert!(playlist.lines.iter().any(|line| line == "resource/1"));
    for body in [
        valid.replace("part.m4s", "http://127.0.0.1/private"),
        valid.replace("#EXT-X-ENDLIST", ""),
        valid.replace("#EXTINF:1,", "#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n#EXTINF:1,"),
        valid.replace("#EXTINF:1,", "#EXT-X-BYTERANGE:10@0\n#EXTINF:1,"),
        valid.replace("#EXTINF:1,", "#EXTINF:NaN,"),
    ] {
        assert!(hls::parse(&base, &body).is_err(), "{body}");
    }
    assert!(hls::variant(&base,"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=100\nv.m3u8\n#EXT-X-MEDIA:TYPE=AUDIO,URI=\"audio.m3u8\"", None).is_err());
}
#[test]
fn a_cast_receiver_gets_the_tallest_picture_it_takes() {
    let base = Url::parse("https://example.org/m.m3u8").unwrap();
    let list = |variants: &[(u32, u32)]| {
        let mut out = String::from("#EXTM3U\n");
        for (height, fps) in variants {
            out += &format!(
                "#EXT-X-STREAM-INF:CODECS=\"avc1,mp4a\",RESOLUTION=1x{height},FRAME-RATE={fps}.000\n{height}-{fps}.m3u8\n"
            );
        }
        out
    };
    let pick = |body: &str, profile: Option<&str>| {
        let limit = hls::Limit::of(profile).unwrap();
        hls::variant(&base, body, limit)
            .unwrap()
            .map(|(url, h)| (url.trim_start_matches("https://example.org/").to_owned(), h))
    };
    let all = list(&[(1080, 60), (1080, 30), (360, 30), (720, 60), (720, 30)]);
    for (profile, expected, height) in [
        (None, "1080-60.m3u8", 1080),
        (Some("nest-hub"), "720-60.m3u8", 720),
        (Some("nest-hub-max"), "720-30.m3u8", 720),
        (Some("chromecast-legacy"), "1080-30.m3u8", 1080),
        (Some("google-tv-streamer"), "1080-60.m3u8", 1080),
    ] {
        assert_eq!(pick(&all, profile), Some((expected.to_owned(), Some(height))), "{profile:?}");
    }
    // Nothing fits: the smallest, and its height tells.
    let big = list(&[(2160, 30), (1080, 30)]);
    assert_eq!(pick(&big, Some("nest-hub")), Some(("1080-30.m3u8".into(), Some(1080))));
    assert!(matches!(hls::Limit::of(Some("toaster")), Err(Error::Validation(_))));

    let limit = hls::Limit::of(Some("nest-hub")).unwrap().unwrap();
    let mut streams = [Some(2160), Some(1080), Some(720), None, Some(360)];
    limit.order(&mut streams, |h| *h);
    assert_eq!(streams, [Some(720), None, Some(360), Some(1080), Some(2160)]);
}
#[tokio::test]
async fn real_hls_relay_is_login_bound_and_resume_survives_session_recreation() {
    let (_dir, service, http, actor) = fixture().await;
    let auth = login(&service, &actor, 1).await;
    http.set(
        "https://example.org/show.m3u8",
        200,
        "application/vnd.apple.mpegurl",
        b"#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:1,\npart.ts\n#EXT-X-ENDLIST\n".to_vec(),
    );
    http.set("https://example.org/part.ts", 200, "video/mp2t", ts_clip());
    let playback = service.start_online(&auth, "https://example.org/show.m3u8").await.unwrap();
    assert!(playback.hls);
    service
        .online_progress(
            &auth,
            &playback.id,
            mbl_core::online::OnlineProgress {
                position: 0.0,
                duration: 1.0,
                ended: false,
                heartbeat_only: true,
            },
        )
        .await
        .unwrap();
    assert!(service.online_history(&actor).await.unwrap().is_empty());
    assert!(
        !service.online_manifest(&auth, &playback.id, None).await.unwrap().contains("https://")
    );
    let manifest_with_tok =
        service.online_manifest(&auth, &playback.id, Some("cast-tok")).await.unwrap();
    assert!(manifest_with_tok.contains("resource/0?token=cast-tok"));
    assert_eq!(service.online_resource(&auth, &playback.id, 0).await.unwrap(), ts_clip());
    // The key of one playback opens that one only.
    let viewer = service.cast_viewer(&playback.id, &playback.cast_token).await.unwrap();
    assert_eq!(service.online_resource(&viewer, &playback.id, 0).await.unwrap(), ts_clip());
    let other = service.start_online(&auth, "https://example.org/show.m3u8").await.unwrap();
    assert!(service.cast_viewer(&other.id, &playback.cast_token).await.is_none());
    assert!(service.cast_viewer(&playback.id, "").await.is_none());
    service.stop_online(&auth, &other.id).await.unwrap();
    assert!(service.cast_viewer(&other.id, &other.cast_token).await.is_none());
    let foreign = login(&service, &actor, 2).await;
    assert!(matches!(
        service.online_resource(&foreign, &playback.id, 0).await,
        Err(Error::NotFound)
    ));
    service
        .online_progress(
            &auth,
            &playback.id,
            mbl_core::online::OnlineProgress {
                position: 0.5,
                duration: 1.0,
                ended: false,
                heartbeat_only: false,
            },
        )
        .await
        .unwrap();
    service.stop_online(&auth, &playback.id).await.unwrap();
    assert!(service.online_manifest(&auth, &playback.id, None).await.is_err());
    // Nothing knows a name yet, so the address stands; once the statistics have one it is used,
    // and the place in the video stays.
    let named = service.online_history(&actor).await.unwrap().remove(0).source;
    assert_eq!(named.title, named.url);
    let song = mbl_db::repo::online::OnlinePlay {
        source_id: named.id.clone(),
        kind: "song",
        title: "Waterloo".into(),
        parent_title: Some("ABBA".into()),
        site: "example.org".into(),
        started_at: 1,
        played_ms: 500,
        duration_ms: 1000,
        method: "directStream",
        device: None,
        network: None,
    };
    service.repo.record_play(actor.user_id, &song).await.unwrap();
    assert_eq!(service.online_history(&actor).await.unwrap()[0].source.title, "ABBA – Waterloo");
    let playback = service.start_online(&auth, "https://example.org/show.m3u8").await.unwrap();
    assert_eq!(playback.position, 0.5);
    assert_eq!(service.online_history(&actor).await.unwrap()[0].position, 0.5);
    service
        .online_progress(
            &auth,
            &playback.id,
            mbl_core::online::OnlineProgress {
                position: 1.0,
                duration: 1.0,
                ended: true,
                heartbeat_only: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(service.online_history(&actor).await.unwrap()[0].position, 0.0);
    // Both playbacks are in the statistics; a report without playing did not count.
    let stats = crate::stats::StatsService::new(service.db.clone());
    let stats = stats.get(&actor, &Default::default()).await.unwrap();
    assert_eq!((stats.totals.plays, stats.totals.titles), (2, 1));
    let top = &stats.top_online[0];
    assert_eq!((top.site.as_str(), top.kind.as_str(), top.plays), ("example.org", "video", 2));
    assert_eq!(stats.recent_online[0].method, "directStream");
    assert!(stats.top_titles.is_empty() && stats.recent.is_empty());
    mbl_db::repo::access::update_user_permissions(
        &service.db,
        actor.user_id,
        Some(true),
        None,
        None,
    )
    .await
    .unwrap();
    assert!(matches!(service.online_resource(&auth, &playback.id, 0).await, Err(Error::Forbidden)));
    assert!(matches!(service.online_history(&actor).await, Err(Error::Forbidden)));
}
#[tokio::test]
async fn revoked_login_or_disabled_plugin_cannot_reuse_online_sessions() {
    let (_dir, service, http, actor) = fixture().await;
    let auth = login(&service, &actor, 4).await;
    http.set("https://example.org/direct.mp4", 200, "video/mp4", clip());
    let playback = service.start_online(&auth, "https://example.org/direct.mp4").await.unwrap();
    let repo = mbl_db::repo::sessions::SessionsRepo::new(service.db.clone());
    repo.delete(auth.session_id).await.unwrap();
    assert!(service.stop_online(&auth, &playback.id).await.is_err());
    let other = login(&service, &actor, 5).await;
    assert!(service.stop_online(&other, &playback.id).await.is_err());
    let playback = service.start_online(&other, "https://example.org/direct.mp4").await.unwrap();
    service.plugins.update_config("webdrama", false, json!({})).await.unwrap();
    assert!(
        service
            .online_progress(
                &other,
                &playback.id,
                mbl_core::online::OnlineProgress {
                    position: 0.0,
                    duration: 1.0,
                    ended: false,
                    heartbeat_only: false
                }
            )
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_changed_episode_on_the_same_page_does_not_inherit_old_resume() {
    let (_dir, service, http, actor) = fixture().await;
    let auth = login(&service, &actor, 8).await;
    let url = "https://example.org/episode";
    http.set(
        url,
        200,
        "text/html",
        b"<title>Episode one</title><video src='/clip.mp4'></video>".to_vec(),
    );
    http.set("https://example.org/clip.mp4", 200, "video/mp4", clip());
    let play = service.start_online(&auth, url).await.unwrap();
    service
        .online_progress(
            &auth,
            &play.id,
            mbl_core::online::OnlineProgress {
                position: 0.5,
                duration: 1.0,
                ended: false,
                heartbeat_only: false,
            },
        )
        .await
        .unwrap();
    service.stop_online(&auth, &play.id).await.unwrap();
    http.set(
        url,
        200,
        "text/html",
        b"<title>Episode two</title><video src='/clip.mp4'></video>".to_vec(),
    );
    assert_eq!(service.start_online(&auth, url).await.unwrap().position, 0.0);
}

/// A fake TMDB and a fake external source plugin on localhost.
async fn series_fixture() -> (tempfile::TempDir, OnlineService, Arc<FakeHttp>, Actor) {
    use axum::{Json, Router, routing::get, routing::post};
    let (dir, mut service, http, actor) = fixture().await;
    let tmdb = Router::new()
        .route(
            "/search/tv",
            get(|| async {
                Json(json!({"results": [{"id": 100, "name": "Singles Inferno",
                    "original_name": "솔로지옥", "first_air_date": "2021-12-18",
                    "overview": "Dating show", "poster_path": "/p.jpg", "origin_country": ["KR"]}]}))
            }),
        )
        .route(
            "/tv/{id}",
            get(|| async {
                Json(json!({"id": 100, "name": "Singles Inferno", "original_name": "솔로지옥",
                    "first_air_date": "2021-12-18", "external_ids": {"imdb_id": "tt1"},
                    "number_of_seasons": 2,
                    "seasons": [{"season_number": 0, "episode_count": 1},
                                {"season_number": 1, "episode_count": 3},
                                {"season_number": 2, "episode_count": 3}],
                    "last_episode_to_air": {"season_number": 2, "episode_number": 3}}))
            }),
        )
        .route(
            "/tv/{id}/watch/providers",
            get(|| async {
                Json(json!({"results": {"SE": {
                    "link": "https://www.themoviedb.org/tv/100/watch?locale=SE",
                    "flatrate": [{"provider_name": "Netflix", "logo_path": "/n.png"}],
                    "free": [{"provider_name": "SVT Play", "logo_path": "/s.png"}]},
                  "US": {"flatrate": [{"provider_name": "Hulu"}]}}}))
            }),
        )
        .route(
            "/tv/{id}/season/{season}",
            get(|| async {
                Json(json!({"overview": "", "episodes": [
                    {"episode_number": 1, "name": "One"},
                    {"episode_number": 2, "name": "Two"},
                    {"episode_number": 3, "name": "Three"}]}))
            }),
        );
    let plugin = Router::new().route(
        "/v1/call",
        post(|Json(request): Json<mbl_core::plugin_api::PluginRequest>| async move {
            let answer = match request.call.as_str() {
                "search" => json!({"ok": {"hits": [
                    {"url": "https://site.example.com/singles-inferno", "title": "Singles Inferno"}]}}),
                "resolve" if request.input["url"] == "https://site.example.com/singles-inferno" => {
                    json!({"ok": {"episodes": [
                        {"url": "https://site.example.com/si/1x1", "season": 1, "episode": 1},
                        {"url": "https://site.example.com/si/1x2", "season": 1, "episode": 2},
                        {"url": "https://site.example.com/si/2x1", "season": 2, "episode": 1},
                        {"url": "http://10.0.0.1/private", "season": 1, "episode": 3}]}})
                }
                "resolve" => json!({"ok": {"streams": [
                    {"url": "https://cdn.example.com/si-1x1.mp4", "format": "mp4"}]}}),
                _ => json!({"error": {"code": "unsupported", "message": "no"}}),
            };
            Json(answer)
        }),
    );
    let serve = |app: Router| async move {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        addr
    };
    let tmdb_addr = serve(tmdb).await;
    let plugin_addr = serve(plugin).await;
    let settings = mbl_db::repo::settings::SettingsRepo::new(service.db.clone());
    settings.set("tmdb_api_key", "test-key").await.unwrap();
    settings.set("tmdb_base_url", &format!("http://{tmdb_addr}")).await.unwrap();

    let host = mbl_plugins::PluginHost::new(Arc::new(mbl_plugins::NoHttp), Default::default());
    let admin = crate::plugin_admin::PluginAdminService::new(
        service.db.clone(),
        host,
        Arc::new(mbl_plugins::NoHttp),
    );
    let root = Actor { is_admin: true, ..actor.clone() };
    admin
        .add_external(
            &root,
            crate::plugin_admin::AddExternalPlugin {
                manifest: "id = \"se.example.site\"\nname = \"Example site\"\nversion = \"1.0.0\"\nabi = 1\nkind = \"external\"\ncapabilities = [\"online.search\", \"online.resolve\"]\n".into(),
                base_url: format!("http://{plugin_addr}"),
                token: "plugin-token".into(),
            },
        )
        .await
        .unwrap();
    service = service.with_plugin_admin(admin);
    http.search(json!([]));
    (dir, service, http, actor)
}

#[tokio::test(flavor = "multi_thread")]
async fn seasons_map_provider_episodes_onto_tmdb_numbering() {
    let (_dir, service, _http, actor) = series_fixture().await;
    let hits = service.find_series(&actor, "singles inferno").await.unwrap();
    assert_eq!(hits[0].tmdb_id, 100);
    assert_eq!(hits[0].original_title.as_deref(), Some("솔로지옥"));
    assert_eq!(hits[0].origin_country, vec!["KR".to_string()]);

    let season = service.series_season(&actor, 100, 1, false).await.unwrap();
    assert_eq!(season.seasons, vec![1, 2], "specials are left out");
    assert_eq!(season.episodes.len(), 3);
    let sources =
        |n: usize| season.episodes[n].sources.iter().map(|s| s.url.clone()).collect::<Vec<_>>();
    assert_eq!(sources(0), vec!["https://site.example.com/si/1x1".to_string()]);
    assert_eq!(sources(1), vec!["https://site.example.com/si/1x2".to_string()]);
    assert!(sources(2).is_empty(), "a private address is never offered");
    assert_eq!(season.episodes[0].sources[0].provider, "se.example.site");
    let plugin = season.providers.iter().find(|p| p.id == "se.example.site").unwrap();
    assert_eq!((plugin.pages, plugin.episodes, plugin.error.clone()), (1, 2, None));
    let generic = season.providers.iter().find(|p| p.id == "mbl.generic-web").unwrap();
    assert_eq!(generic.episodes, 0);

    // Season 2 only gets season 2's episode.
    let season2 = service.series_season(&actor, 100, 2, false).await.unwrap();
    assert_eq!(season2.episodes[0].sources[0].url, "https://site.example.com/si/2x1");
    assert!(season2.episodes[1].sources.is_empty());

    // Restricted profiles cannot use it.
    let child = Actor { content_rating_ceiling: Some("PG".into()), ..actor.clone() };
    assert!(matches!(service.series_season(&child, 100, 1, false).await, Err(Error::Forbidden)));
}

#[tokio::test(flavor = "multi_thread")]
async fn playing_an_episode_uses_the_provider_stream_after_verification() {
    let (_dir, service, http, actor) = series_fixture().await;
    let auth = login(&service, &actor, 9).await;
    http.set("https://cdn.example.com/si-1x1.mp4", 200, "video/mp4", clip());
    let playback = service
        .play_episode(
            &auth,
            mbl_core::online::PlayOnlineEpisode {
                provider: "se.example.site".into(),
                url: "https://site.example.com/si/1x1".into(),
                stream_url: None,
                series: Some(mbl_core::online::OnlineSeriesProgress {
                    tmdb_id: 4242,
                    title: "Singles Inferno".into(),
                    poster: Some("https://image.tmdb.org/t/p/w342/p.jpg".into()),
                    season: 1,
                    episode: 1,
                }),
                song: None,
                profile: None,
            },
        )
        .await
        .unwrap();
    assert!(!playback.hls);
    assert_eq!(playback.stream_url, "https://cdn.example.com/si-1x1.mp4");
    // The show is on the viewer's "Online series" row, and can be taken off it.
    let recent = service.recent_series(&actor).await.unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!((recent[0].tmdb_id, recent[0].season, recent[0].episode), (4242, 1, 1));
    service.forget_series(&actor, 4242).await.unwrap();
    assert!(service.recent_series(&actor).await.unwrap().is_empty());
    assert!(service.forget_series(&actor, 4242).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fifth_video_on_one_account_says_why_it_does_not_start() {
    let (_dir, service, http, actor) = series_fixture().await;
    let auth = login(&service, &actor, 9).await;
    http.set("https://cdn.example.com/si-1x1.mp4", 200, "video/mp4", clip());
    let request = || mbl_core::online::PlayOnlineEpisode {
        provider: "se.example.site".into(),
        url: "https://site.example.com/si/1x1".into(),
        stream_url: None,
        series: None,
        song: None,
        profile: None,
    };
    let mut playing = Vec::new();
    for _ in 0..4 {
        playing.push(service.play_episode(&auth, request()).await.unwrap().id);
    }
    let asked = http.calls.load(Ordering::SeqCst);
    match service.play_episode(&auth, request()).await {
        Err(Error::Unavailable(why)) => assert!(why.contains("already playing four"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(http.calls.load(Ordering::SeqCst), asked, "the site is not asked");
    // Stopping one makes room again.
    service.stop_online(&auth, &playing[0]).await.unwrap();
    service.play_episode(&auth, request()).await.unwrap();
}

#[test]
fn search_titles_name_episodes_and_info_sites_are_skipped() {
    assert_eq!(search::episode_in_title("Full Episode 3 | Crazy For You"), Some((None, 3)));
    assert_eq!(search::episode_in_title("Singles Inferno S02E05 recap"), Some((Some(2), 5)));
    assert_eq!(search::episode_in_title("솔로지옥 7화"), Some((None, 7)));
    assert_eq!(search::episode_in_title("ep.01,02 Kim Sun-ho"), None);
    assert_eq!(search::episode_in_title("Crazy for You | Theatre"), None);
    assert!(search::info_site("https://mydramalist.com/1115-crazy-for-you/episode/1"));
    assert!(search::info_site("https://en.wikipedia.org/wiki/Show"));
    assert!(!search::info_site("https://watch.plex.tv/show/x"));
    let mut page = source("https://www.ianvisits.co.uk/theatre/shows/crazy-for-you-754/");
    page.title = "Crazy for You".into();
    assert!(!search::looks_like_episodes(&page), "a theatre page is not read for episodes");
    page.title = "Crazy for You | Full Episodes".into();
    assert!(search::looks_like_episodes(&page));
}

#[test]
fn searxng_may_be_local_but_public_addresses_need_https() {
    let local = search::searxng("http://127.0.0.1:8888").unwrap();
    assert!(local.local);
    assert_eq!(local.url.as_str(), "http://127.0.0.1:8888/search");
    assert!(search::searxng("http://searx.lan/").unwrap().local);
    assert!(search::searxng("http://192.168.1.5:8080").unwrap().local);
    assert!(!search::searxng("https://search.example.org").unwrap().local);
    assert!(search::searxng("http://search.example.org").is_err());
    assert!(search::searxng("http://127.0.0.1:8888/?q=x").is_err());
    let order: Vec<_> =
        search::providers(&json!({})).unwrap().into_iter().map(|p| p.name).collect();
    assert_eq!(order, ["SearXNG", "DuckDuckGo", "Mwmbl"], "automatic tries SearXNG first");
}

#[tokio::test(flavor = "multi_thread")]
async fn local_searxng_finds_episodes_by_title_and_watch_providers_are_listed() {
    let (_dir, service, _http, actor) = series_fixture().await;
    let searx = axum::Router::new().route(
        "/search",
        axum::routing::get(|axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>| async move {
            assert_eq!(q.get("format").map(String::as_str), Some("json"));
            axum::Json(json!({"results": [
                {"url": "https://video.example.com/si-ep2", "title": "Full Episode 2 | Singles Inferno", "content": ""},
                {"url": "https://mydramalist.com/si/episode/3", "title": "Singles Inferno Episode 3", "content": ""},
                {"url": "https://video.example.com/other", "title": "Full Episode 3 | Other Show", "content": ""},
                {"url": "https://video.example.com/si-s2e1", "title": "Singles Inferno S02E01", "content": ""}
            ]}))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, searx).await.unwrap() });
    service
        .plugins
        .update_config(
            "webdrama",
            true,
            json!({"searchProvider": "auto", "searxngUrl": format!("http://{addr}"), "watchRegion": "se"}),
        )
        .await
        .unwrap();

    let season = service.series_season(&actor, 100, 1, false).await.unwrap();
    let ep2 = &season.episodes[1].sources;
    let web = ep2.iter().find(|s| s.provider == "mbl.generic-web").unwrap();
    assert_eq!(web.url, "https://video.example.com/si-ep2");
    assert_eq!(web.restriction.as_deref(), Some("Found by web search"));
    assert_eq!(ep2[0].provider, "se.example.site", "a plugin's page comes before a search link");
    assert!(
        season.episodes[2].sources.iter().all(|s| s.provider != "mbl.generic-web"),
        "info sites, other shows and other seasons are not used"
    );
    assert_eq!(season.watch_region.as_deref(), Some("SE"));
    let names: Vec<_> =
        season.watch_on.iter().map(|p| (p.name.as_str(), p.kind.as_str())).collect();
    assert_eq!(names, [("SVT Play", "free"), ("Netflix", "flatrate")]);
    assert_eq!(
        season.watch_link.as_deref(),
        Some("https://www.themoviedb.org/tv/100/watch?locale=SE")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_extractor_makes_links_on_its_sites_playable() {
    use axum::{Json, Router, routing::post};
    let (_dir, service, http, actor) = series_fixture().await;
    // A search link on video.example.com, which only an extractor can play.
    let searx = Router::new().route(
        "/search",
        axum::routing::get(|| async {
            Json(json!({"results": [
                {"url": "https://video.example.com/si-ep3", "title": "Full Episode 3 | Singles Inferno", "content": ""}
            ]}))
        }),
    );
    let extractor = Router::new().route(
        "/v1/call",
        post(|Json(request): Json<mbl_core::plugin_api::PluginRequest>| async move {
            if request.input["url"] == "https://video.example.com/refused" {
                return Json(json!({"error": {"code": "unavailable", "message": "refused"}}));
            }
            if request.input["url"] == "https://video.example.com/age" {
                return Json(json!({"error":
                    {"code": "not_found", "message": "raw text", "reason": "ageLimit"}}));
            }
            assert_eq!(request.input["url"], "https://video.example.com/si-ep3");
            // MBL says it can combine separate video and audio when it asks for streams.
            assert_eq!(request.input["separateAudio"], true);
            if request.settings["maxHeight"] == 720 {
                // Too tall ones come last, even when the plugin lists them first.
                return Json(json!({"ok": {"streams": [
                    {"url": "https://cdn.example.com/si-3.mp4", "format": "mp4", "height": 1080},
                    {"url": "https://cdn.example.com/si-3-720.mp4", "format": "mp4", "height": 720}
                ]}}));
            }
            assert_eq!(request.settings["maxHeight"], json!(null));
            Json(json!({"ok": {"streams": [{"url": "https://cdn.example.com/si-3.mp4", "format": "mp4"}]}}))
        }),
    );
    let serve = |app: Router| async move {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        addr
    };
    let searx_addr = serve(searx).await;
    let extractor_addr = serve(extractor).await;
    service
        .plugins
        .update_config(
            "webdrama",
            true,
            json!({"searchProvider": "searxng", "searxngUrl": format!("http://{searx_addr}")}),
        )
        .await
        .unwrap();

    let before = service.series_season(&actor, 100, 1, true).await.unwrap();
    let link = &before.episodes[2].sources[0];
    assert_eq!(link.restriction.as_deref(), Some("Found by web search"));

    let admin = service.plugin_admin.clone().unwrap();
    let root = Actor { is_admin: true, ..actor.clone() };
    admin
        .add_external(
            &root,
            crate::plugin_admin::AddExternalPlugin {
                manifest: "id = \"se.example.extractor\"\nname = \"Extractor\"\nversion = \"1.0.0\"\nabi = 1\nkind = \"external\"\ncapabilities = [\"online.resolve\"]\nextracts = [\"video.example.com\"]\n".into(),
                base_url: format!("http://{extractor_addr}"),
                token: "t".into(),
            },
        )
        .await
        .unwrap();
    let after = service.series_season(&actor, 100, 1, true).await.unwrap();
    let link = &after.episodes[2].sources[0];
    assert_eq!(link.url, "https://video.example.com/si-ep3");
    assert_eq!(link.restriction, None, "an extractor handles video.example.com");

    let auth = login(&service, &actor, 9).await;
    http.set("https://cdn.example.com/si-3.mp4", 200, "video/mp4", clip());
    let playback = service
        .play_episode(
            &auth,
            mbl_core::online::PlayOnlineEpisode {
                provider: link.provider.clone(),
                url: link.url.clone(),
                stream_url: None,
                series: None,
                song: None,
                profile: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(playback.stream_url, "https://cdn.example.com/si-3.mp4");

    // For a Nest Hub: the extractor is told its height, beside the viewer's own playback.
    http.set("https://cdn.example.com/si-3-720.mp4", 200, "video/mp4", clip());
    let hub = service.start_for(&auth, &link.url, None, Some("nest-hub".into())).await.unwrap();
    assert_eq!(hub.stream_url, "https://cdn.example.com/si-3-720.mp4");
    assert_eq!(hub.height, Some(720));
    assert_ne!(hub.id, playback.id);
    let unknown = service.start_for(&auth, &link.url, None, Some("toaster".into())).await;
    assert!(matches!(unknown, Err(Error::Validation(_))));

    // The site refuses its own video: the viewer hears that, and why when the extractor knows,
    // not that the page has no media.
    for (path, expected) in [("refused", "refused to play this video"), ("age", "an age limit")] {
        let url = format!("https://video.example.com/{path}");
        http.set(&url, 200, "text/html", b"<p>page</p>".to_vec());
        let request = mbl_core::online::PlayOnlineEpisode {
            provider: "web".into(),
            url,
            stream_url: None,
            series: None,
            song: None,
            profile: None,
        };
        let error = service.play_episode(&auth, request).await.unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
        assert!(!error.contains("raw text"), "{error}");
    }
}

#[test]
fn brave_joins_automatic_search_only_with_a_key() {
    let names = |v: serde_json::Value| -> Vec<String> {
        search::providers(&v).unwrap().into_iter().map(|p| p.name).collect()
    };
    assert_eq!(names(json!({})), ["SearXNG", "DuckDuckGo", "Mwmbl"]);
    assert_eq!(
        names(json!({"braveApiKey": "k1"})),
        ["SearXNG", "Brave Search", "DuckDuckGo", "Mwmbl"]
    );
    assert_eq!(names(json!({"searchProvider": "duckduckgo"})), ["DuckDuckGo"]);
    assert_eq!(names(json!({"searchProvider": "brave", "braveApiKey": "k1"})), ["Brave Search"]);
    assert!(search::providers(&json!({"searchProvider": "brave"})).is_err());
    assert!(search::providers(&json!({"braveApiKey": "has space"})).is_err());
}

#[tokio::test]
async fn brave_search_sends_the_key_and_reads_web_and_video_results() {
    let (_dir, service, http, actor) = fixture().await;
    service
        .plugins
        .update_config(
            "webdrama",
            true,
            json!({"searchProvider": "brave", "braveApiKey": "secret-key"}),
        )
        .await
        .unwrap();
    let mut url = Url::parse(search::BRAVE_URL).unwrap();
    url.query_pairs_mut().append_pair("q", "Some show watch online").append_pair("count", "20");
    http.set(
        url.as_str(),
        200,
        "application/json",
        json!({
            "web": {"results": [{"url": "https://example.org/watch", "title": "Some show watch episodes", "description": "Streaming"}]},
            "videos": {"results": [{"url": "https://video.example.org/ep1", "title": "Some show episode 1"}]}
        })
        .to_string()
        .into_bytes(),
    );
    let result = service.search(&actor, "Some show").await.unwrap();
    assert_eq!(result.provider, "Brave Search");
    let urls: Vec<_> = result.results.iter().map(|r| r.url.as_str()).collect();
    assert!(urls.contains(&"https://example.org/watch"));
    assert!(urls.contains(&"https://video.example.org/ep1"));
    let headers = http.headers.lock().unwrap().clone();
    assert!(headers.contains(&("X-Subscription-Token".to_owned(), "secret-key".to_owned())));

    // A refused key is reported as such.
    http.set(url.as_str(), 401, "application/json", b"{}".to_vec());
    service.searches.lock().await.clear();
    *service.last_search.lock().await = None;
    let error = service.search(&actor, "Some show").await.unwrap_err().to_string();
    assert!(error.contains("refused the API key"), "{error}");
}

#[tokio::test]
async fn the_api_never_shows_the_brave_key() {
    let (_dir, service, _http, _actor) = fixture().await;
    service
        .plugins
        .update_config(
            "webdrama",
            true,
            json!({"searchProvider": "auto", "braveApiKey": "secret-key"}),
        )
        .await
        .unwrap();
    let shown = service.plugins.public_config("webdrama").await.unwrap();
    assert_eq!(shown.settings["braveApiKey"], crate::plugins::SECRET_MASK);
    // Saving what the API showed keeps the key; leaving it out removes it.
    service
        .plugins
        .update_config("webdrama", true, json!({"searchProvider": "auto", "braveApiKey": "<set>"}))
        .await
        .unwrap();
    assert_eq!(
        service.plugins.get_config("webdrama").await.unwrap().settings["braveApiKey"],
        "secret-key"
    );
    service
        .plugins
        .update_config("webdrama", true, json!({"searchProvider": "auto"}))
        .await
        .unwrap();
    assert!(
        service.plugins.get_config("webdrama").await.unwrap().settings.get("braveApiKey").is_none()
    );
}

const DDG_PAGE: &str = r#"<div class="result results_links results_links_deep web-result">
<h2 class="result__title"><a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DIBZ4DpUSfFI&amp;rut=abc">Full Episode 4 | Crazy For You - YouTube</a></h2>
<a class="result__snippet" href="//duckduckgo.com/l/?uddg=x">ABS-CBN presents <b>Crazy For You</b> &amp; more</a>
</div>
<div class="result result--ad"><a rel="nofollow" class="result__a" href="//duckduckgo.com/y.js?ad_domain=shop.example">Buy now</a></div>
<div class="result"><h2><a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Farchive.org%2Fdetails%2FCrazyForYou_898&amp;rut=def">Crazy For You : Free Download &#x27;n Streaming</a></h2></div>"#;

/// `MBL_DDG_PAGE=page.html cargo nextest run … --run-ignored only duckduckgo_real_page`
#[test]
#[ignore = "needs a saved DuckDuckGo page"]
fn duckduckgo_real_page() {
    let page = std::fs::read_to_string(std::env::var("MBL_DDG_PAGE").unwrap()).unwrap();
    for hit in duckduckgo::parse(&page) {
        println!(
            "{} | {} | {}",
            hit.url,
            hit.title,
            hit.snippet.chars().take(60).collect::<String>()
        );
    }
}

#[tokio::test]
async fn duckduckgo_search_and_its_bot_check() {
    let (_dir, service, http, actor) = fixture().await;
    service
        .plugins
        .update_config("webdrama", true, json!({"searchProvider": "duckduckgo"}))
        .await
        .unwrap();
    let mut url = Url::parse(search::DUCKDUCKGO_URL).unwrap();
    url.query_pairs_mut().append_pair("q", "Crazy for You watch online");
    http.set(url.as_str(), 200, "text/html", DDG_PAGE.as_bytes().to_vec());
    let result = service.search(&actor, "Crazy for You").await.unwrap();
    assert_eq!(result.provider, "DuckDuckGo");
    assert_eq!(result.results.len(), 2);

    http.set(
        url.as_str(),
        202,
        "text/html",
        br#"<form id="challenge-form" action="//duckduckgo.com/anomaly.js?sv=html">"#.to_vec(),
    );
    service.searches.lock().await.clear();
    *service.last_search.lock().await = None;
    let error = service.search(&actor, "Crazy for You").await.unwrap_err().to_string();
    assert!(error.contains("bot check"), "{error}");
}

/// Separate fragmented-MP4 video and audio with a `sidx` index, as YouTube serves them.
fn dash_pair() -> (Vec<u8>, Vec<u8>) {
    static PAIR: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
    PAIR.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let run = |args: &[&str], out: &str| {
            let status = std::process::Command::new("ffmpeg")
                .args(["-nostdin", "-y", "-v", "error"])
                .args(args)
                .arg(dir.path().join(out))
                .status()
                .unwrap();
            assert!(status.success());
            std::fs::read(dir.path().join(out)).unwrap()
        };
        let frag = "+frag_keyframe+empty_moov+default_base_moof+global_sidx";
        // `delay_moov` with an edit list starts the video at a negative decode time, as
        // YouTube's does (B-frames: the first keyframe is decoded before it is shown).
        let video_frag = "+frag_keyframe+delay_moov+default_base_moof+global_sidx";
        let video = run(
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x90:rate=25",
                "-t",
                "12",
                "-c:v",
                "libx264",
                "-bf",
                "2",
                "-g",
                "50",
                "-sc_threshold",
                "0",
                "-threads",
                "1",
                "-pix_fmt",
                "yuv420p",
                "-an",
                "-use_editlist",
                "1",
                "-movflags",
                video_frag,
                "-f",
                "mp4",
            ],
            "v.mp4",
        );
        let audio = run(
            &[
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=44100",
                "-t",
                "12",
                "-c:a",
                "aac",
                "-frag_duration",
                "3000000",
                "-movflags",
                frag,
                "-f",
                "mp4",
            ],
            "a.mp4",
        );
        (video, audio)
    })
    .clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn separate_video_and_audio_are_combined_into_hls_segments() {
    let (_dir, service, http, actor) = fixture().await;
    let (video, audio) = dash_pair();
    http.set("https://media.example.com/v.mp4", 200, "video/mp4", video);
    http.set("https://media.example.com/a.mp4", 200, "audio/mp4", audio);
    let auth = login(&service, &actor, 21).await;
    let page = "https://www.example.com/watch?v=episode-1";
    let playback = service
        .start_combined(
            &auth,
            page,
            "https://media.example.com/v.mp4",
            "https://media.example.com/a.mp4",
            &[],
        )
        .await
        .unwrap();
    assert!(playback.hls);
    let manifest = service.online_manifest(&auth, &playback.id, None).await.unwrap();
    assert!(manifest.contains("#EXT-X-ENDLIST"));
    // 2-second keyframe fragments joined into segments of at least 4 s: 4 + 4 + 4.
    let count = manifest.lines().filter(|l| l.starts_with("resource/")).count();
    assert_eq!(count, 3, "{manifest}");

    // Read the segments the way a player does: through the playlist.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("resource")).unwrap();
    for n in 0..count {
        let body = service.online_resource(&auth, &playback.id, n).await.unwrap();
        std::fs::write(dir.path().join("resource").join(format!("{n}.ts")), body).unwrap();
    }
    assert!(service.online_resource(&auth, &playback.id, count).await.is_err());
    let path = dir.path().join("index.m3u8");
    // Saved with a `.ts` name, which FFmpeg's HLS reader expects of local segments.
    let local: String = manifest
        .lines()
        .map(|l| if l.starts_with("resource/") { format!("{l}.ts\n") } else { format!("{l}\n") })
        .collect();
    std::fs::write(&path, local).unwrap();
    let probe = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-show_entries"])
        .args(["stream=codec_name:format=duration", "-of", "json"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(probe.status.success(), "{}", String::from_utf8_lossy(&probe.stderr));
    let doc: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
    let codecs: Vec<&str> = doc["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["codec_name"].as_str().unwrap())
        .collect();
    assert!(codecs.contains(&"h264") && codecs.contains(&"aac"), "{codecs:?}");
    let seconds: f64 = doc["format"]["duration"].as_str().unwrap().parse().unwrap();
    assert!((seconds - 12.0).abs() < 0.3, "the segments line up into 12 s, got {seconds}");
    // Each segment decodes strictly on its own (players fetch them one by one).
    for n in 0..count {
        let decode = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-xerror", "-i"])
            .arg(dir.path().join("resource").join(format!("{n}.ts")))
            .args(["-f", "null", "-"])
            .output()
            .unwrap();
        assert!(decode.status.success(), "{}", String::from_utf8_lossy(&decode.stderr));
    }

    // Resume follows the episode page, not the signed stream address.
    service
        .online_progress(
            &auth,
            &playback.id,
            mbl_core::online::OnlineProgress {
                position: 6.0,
                duration: 12.0,
                ended: false,
                heartbeat_only: false,
            },
        )
        .await
        .unwrap();
    service.stop_online(&auth, &playback.id).await.unwrap();
    let again = service
        .start_combined(
            &auth,
            page,
            "https://media.example.com/v.mp4",
            "https://media.example.com/a.mp4",
            &[],
        )
        .await
        .unwrap();
    assert!((again.position - 6.0).abs() < 0.01);

    // A source that only serves the start of the stream is refused before playback.
    let (video, _) = dash_pair();
    let short = video[..video.len() / 2].to_vec();
    http.set("https://media.example.com/v-start.mp4", 200, "video/mp4", short);
    let refused = service
        .start_combined(
            &auth,
            page,
            "https://media.example.com/v-start.mp4",
            "https://media.example.com/a.mp4",
            &[],
        )
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("only serves the start"), "{refused}");

    // Picture in a codec MPEG-TS segments cannot carry is refused before playback.
    http.set("https://media.example.com/a-only.mp4", 200, "audio/mp4", dash_pair().1);
    let refused = service
        .start_combined(
            &auth,
            page,
            "https://media.example.com/a-only.mp4",
            "https://media.example.com/a.mp4",
            &[],
        )
        .await;
    assert!(refused.is_err());
}

#[test]
fn only_safe_stream_headers_are_kept() {
    let raw: std::collections::BTreeMap<String, String> = [
        ("referer", "https://site.example/watch/1"),
        ("Origin", "https://site.example"),
        ("User-Agent", "Mozilla/5.0"),
        ("Cookie", "session=secret"),
        ("Authorization", "Bearer x"),
        ("Referer2", "x"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let mut kept = super::http::stream_headers(&raw);
    kept.sort();
    assert_eq!(
        kept,
        vec![
            ("Origin", "https://site.example".to_owned()),
            ("Referer", "https://site.example/watch/1".to_owned()),
            ("User-Agent", "Mozilla/5.0".to_owned()),
        ]
    );
    let bad: std::collections::BTreeMap<String, String> =
        [("Referer".to_owned(), "https://a.example/\r\nX-Evil: 1".to_owned())].into();
    assert!(super::http::stream_headers(&bad).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn plugin_headers_go_with_every_relayed_fetch() {
    let (_dir, service, http, actor) = fixture().await;
    let (video, audio) = dash_pair();
    http.set("https://media.example.com/v.mp4", 200, "video/mp4", video);
    http.set("https://media.example.com/a.mp4", 200, "audio/mp4", audio);
    let auth = login(&service, &actor, 27).await;
    let headers = [("Referer", "https://site.example/watch/1".to_owned())];
    let playback = service
        .start_combined(
            &auth,
            "https://site.example/watch/1",
            "https://media.example.com/v.mp4",
            "https://media.example.com/a.mp4",
            &headers,
        )
        .await
        .unwrap();
    http.headers.lock().unwrap().clear();
    service.online_resource(&auth, &playback.id, 1).await.unwrap();
    let sent = http.headers.lock().unwrap().clone();
    assert!(
        sent.iter().any(|(k, v)| k == "Referer" && v == "https://site.example/watch/1"),
        "{sent:?}"
    );
    assert!(sent.iter().any(|(k, _)| k == "Range"), "{sent:?}");
}

/// Answers a plugin's HTTP requests with one page.
#[derive(Debug)]
struct OnePage(u16, String);
#[async_trait]
impl mbl_plugins::PluginHttp for OnePage {
    async fn request(
        &self,
        request: mbl_core::plugin_api::HostHttpRequest,
        _allowed: &[String],
        _max: usize,
    ) -> std::result::Result<mbl_core::plugin_api::HostHttpResponse, String> {
        assert_eq!(request.url, "https://html.duckduckgo.com/html/?q=Crazy+for+You+watch+online");
        Ok(mbl_core::plugin_api::HostHttpResponse {
            status: self.0,
            headers: Default::default(),
            body: self.1.clone(),
            url: request.url,
        })
    }
    async fn download(&self, url: &str, _max: usize) -> std::result::Result<Vec<u8>, String> {
        Err(url.to_owned())
    }
}

/// The real plugin, unpacked, with a `min_mbl` this version has:
/// `MBL_DDG_PLUGIN=<folder> cargo nextest run … --run-ignored only duckduckgo_plugin_package`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the built DuckDuckGo plugin"]
async fn duckduckgo_plugin_package() {
    let folder = std::path::PathBuf::from(std::env::var("MBL_DDG_PLUGIN").unwrap());
    let ask = async |status: u16, page: &str| {
        let http = Arc::new(OnePage(status, page.to_owned()));
        let host = mbl_plugins::PluginHost::new(http, Default::default());
        let id = host.load_package(&folder).await.unwrap();
        assert_eq!(id, search::DUCKDUCKGO_PLUGIN);
        let input = WebSearchInput { query: "Crazy for You watch online".into(), limit: 40 };
        host.call_as::<_, OnlineSearchOutput>(
            &id,
            Capability::WebSearch,
            "search",
            json!({}),
            &input,
        )
        .await
    };
    let hits = plugin_hits(ask(200, DDG_PAGE).await.unwrap(), 40);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].url, "https://www.youtube.com/watch?v=IBZ4DpUSfFI");
    assert_eq!(hits[0].content, "ABS-CBN presents Crazy For You & more");
    let refused = ask(202, "anomaly.js").await.unwrap_err().to_string();
    assert!(refused.contains("bot check"), "{refused}");
}

#[test]
fn search_plugins_are_placed_among_the_built_in_engines() {
    let plugins = [
        ("se.example.engine".to_owned(), "Example engine".to_owned()),
        (search::DUCKDUCKGO_PLUGIN.to_owned(), "DuckDuckGo search".to_owned()),
    ];
    let order = |settings: serde_json::Value| -> Vec<(String, bool)> {
        let providers = search::providers(&settings).unwrap();
        search::with_plugins(providers, &plugins, search::automatic(&settings))
            .into_iter()
            .map(|p| (p.name, p.plugin.is_some()))
            .collect()
    };
    let names = |list: &[(&str, bool)]| -> Vec<(String, bool)> {
        list.iter().map(|(n, p)| ((*n).to_owned(), *p)).collect()
    };
    assert_eq!(
        order(json!({})),
        names(&[
            ("SearXNG", false),
            ("DuckDuckGo", true),
            ("DuckDuckGo", false),
            ("Example engine", true),
            ("Mwmbl", false)
        ])
    );
    // A provider the admin has chosen stays the only one, but may be MBL's own plugin.
    assert_eq!(
        order(json!({"searchProvider": "duckduckgo"})),
        names(&[("DuckDuckGo", true), ("DuckDuckGo", false)])
    );
    assert_eq!(order(json!({"searchProvider": "mwmbl"})), names(&[("Mwmbl", false)]));
}

/// The DuckDuckGo plugin answers in place of the built-in reader; the reader steps in when the
/// plugin cannot be used, but not when DuckDuckGo itself has refused. A site plugin's hits
/// join the free search.
#[tokio::test(flavor = "multi_thread")]
async fn plugins_take_part_in_the_free_search() {
    use axum::{Json, Router, extract::State, routing::post};
    type Answer = Arc<StdMutex<serde_json::Value>>;
    let engine: Answer = Arc::new(StdMutex::new(json!({"ok": {"hits": [
        {"url": "https://engine.example.com/crazy", "title": "Crazy for You from the plugin"},
        {"url": "http://127.0.0.1/crazy", "title": "Crazy for You at home"}
    ]}})));
    let router = Router::new()
        .route(
            "/v1/call",
            post(|State(engine): State<Answer>, Json(call): Json<serde_json::Value>| async move {
                Json(match call["capability"].as_str() {
                    Some("web.search") => {
                        assert_eq!(call["input"]["query"], "Crazy for You watch online");
                        engine.lock().unwrap().clone()
                    }
                    _ => {
                        assert_eq!(call["input"]["query"], "Crazy for You");
                        json!({"ok": {"hits": [{"url": "https://site.example.com/crazy",
                            "title": "Crazy for You on the site", "summary": "All episodes"}]}})
                    }
                })
            }),
        )
        .with_state(engine.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let (_dir, service, http, actor) = fixture().await;
    let duckduckgo = json!({"searchProvider": "duckduckgo"});
    service.plugins.update_config("webdrama", true, duckduckgo).await.unwrap();
    let no_http = Arc::new(mbl_plugins::NoHttp);
    let host = mbl_plugins::PluginHost::new(no_http.clone(), Default::default());
    let admin = crate::plugin_admin::PluginAdminService::new(service.db.clone(), host, no_http);
    let root = Actor { is_admin: true, ..actor.clone() };
    for (id, name, capability) in [
        (search::DUCKDUCKGO_PLUGIN, "DuckDuckGo search", "web.search"),
        ("se.example.site", "Example site", "online.search"),
    ] {
        let manifest = format!(
            "id = \"{id}\"\nname = \"{name}\"\nversion = \"1.0.0\"\nabi = 1\nkind = \"external\"\ncapabilities = [\"{capability}\"]\n"
        );
        let request = crate::plugin_admin::AddExternalPlugin {
            manifest,
            base_url: base_url.clone(),
            token: "t".into(),
        };
        admin.add_external(&root, request).await.unwrap();
    }
    let service = service.with_plugin_admin(admin.clone());
    let search = async || {
        service.searches.lock().await.clear();
        *service.last_search.lock().await = None;
        service.search(&actor, "Crazy for You").await
    };
    let mut page = Url::parse(search::DUCKDUCKGO_URL).unwrap();
    page.query_pairs_mut().append_pair("q", "Crazy for You watch online");
    http.set(page.as_str(), 200, "text/html", DDG_PAGE.as_bytes().to_vec());

    let found = search().await.unwrap();
    assert_eq!(found.provider, "DuckDuckGo + Example site");
    let mut urls: Vec<_> = found.results.iter().map(|r| r.url.as_str()).collect();
    urls.sort_unstable();
    assert_eq!(urls, ["https://engine.example.com/crazy", "https://site.example.com/crazy"]);
    assert_eq!(http.calls.load(Ordering::SeqCst), 0, "the built-in reader is not asked");

    // DuckDuckGo refused the plugin: asking again would be refused too.
    *engine.lock().unwrap() = json!({"error": {"code": "unavailable", "message": "bot check"}});
    let found = search().await.unwrap();
    assert_eq!(found.provider, "Example site");
    assert!(found.warning.unwrap().contains("bot check"));
    assert_eq!(http.calls.load(Ordering::SeqCst), 0);

    // The plugin itself is broken: MBL reads the page as before.
    *engine.lock().unwrap() = json!({"neither": true});
    let found = search().await.unwrap();
    assert_eq!(found.provider, "DuckDuckGo + Example site");
    assert_eq!(http.calls.load(Ordering::SeqCst), 1);
    assert_eq!(found.results.len(), 3);
}

#[tokio::test]
async fn a_video_is_named_after_the_song_that_was_chosen_when_it_is_one() {
    use mbl_core::online::{ChosenSong, OnlinePlayback, OnlineSong, PlayOnlineEpisode};
    use mbl_db::repo::{online_songs as songs, usdb_videos};
    let (_dir, service, _http, _actor) = fixture().await;
    let play = async |id: &str, title: &str, song: Option<(&str, &str, Option<i64>)>| {
        let mut playback = OnlinePlayback {
            cast_token: String::new(),
            height: None,
            id: "p".into(),
            stream_url: String::new(),
            hls: false,
            position: 0.0,
            expires_at: 0,
            subtitles: Vec::new(),
            song: None,
            skip: Vec::new(),
        };
        let request = PlayOnlineEpisode {
            provider: series::GENERIC_PROVIDER.into(),
            url: format!("https://www.youtube.com/watch?v={id}"),
            stream_url: None,
            series: None,
            song: song.map(|(artist, title, usdb_id)| ChosenSong {
                artist: artist.into(),
                title: title.into(),
                usdb_id,
            }),
            profile: None,
        };
        service.note_song(&mut playback, &request, None, Some(title)).await;
        let song = playback.song.unwrap();
        (song.artist.unwrap_or_default(), song.title)
    };
    let named = |artist: &str, title: &str| (artist.to_owned(), title.to_owned());
    let messy = "Waterloo by ABBA 1974 winner";
    let chosen = Some(("ABBA", "Waterloo", None));
    assert_eq!(play("AAAAAAAAAAA", messy, None).await, named("", messy));

    // The new name forgets that no lyrics were found under the old one.
    let key = "youtube:AAAAAAAAAAA";
    songs::save_cached(&service.db, key, None, false, "", 1).await.unwrap();
    assert_eq!(play("AAAAAAAAAAA", messy, chosen).await, named("ABBA", "Waterloo"));
    assert!(songs::get_cached(&service.db, key).await.unwrap().is_none());
    songs::save_cached(&service.db, key, Some("lrclib"), true, "[00:01.00]My", 1).await.unwrap();
    play("AAAAAAAAAAA", messy, chosen).await;
    assert!(songs::get_cached(&service.db, key).await.unwrap().is_some(), "same name, kept");
    // Played again from a list or the history, which do not say which song it is.
    assert_eq!(play("AAAAAAAAAAA", messy, None).await, named("ABBA", "Waterloo"));
    assert!(songs::get_cached(&service.db, key).await.unwrap().is_some());

    // Something else keeps its own name, unless USDB's page for the song links to it.
    let other = ("BBBBBBBBBBB", "Band - Another Song");
    assert_eq!(play(other.0, other.1, chosen).await, named("Band", "Another Song"));
    let from_usdb = Some(("ABBA", "Waterloo", Some(7)));
    assert_eq!(play(other.0, other.1, from_usdb).await, named("Band", "Another Song"));
    usdb_videos::save(&service.db, 7, &[other.0.to_owned()], 1).await.unwrap();
    assert_eq!(play(other.0, other.1, from_usdb).await, named("ABBA", "Waterloo"));
    assert_eq!(play(other.0, other.1, None).await, named("ABBA", "Waterloo"));

    // A name a video was given before anyone played it goes when the video is something else.
    let found = OnlineSong {
        key: "youtube:CCCCCCCCCCC".into(),
        title: "Waterloo".into(),
        artist: Some("ABBA".into()),
        album: None,
        duration_ms: None,
        version_of: None,
    };
    songs::save_song(&service.db, &found, 1).await.unwrap();
    songs::save_cached(&service.db, &found.key, Some("lrclib"), true, "[00:01.00]My", 1)
        .await
        .unwrap();
    assert_eq!(play("CCCCCCCCCCC", "Band - Third Song", None).await, named("Band", "Third Song"));
    assert!(songs::get_cached(&service.db, &found.key).await.unwrap().is_none());
}
