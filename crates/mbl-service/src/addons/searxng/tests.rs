#![allow(clippy::unwrap_used)]

use mbl_core::{LibraryAccess, UserId};
use mbl_plugins::{Limits, PluginHost};
use serde_json::json;

use super::*;

fn admin() -> Actor {
    Actor {
        user_id: UserId(1),
        is_admin: true,
        library_access: LibraryAccess::All,
        is_managed: false,
        content_rating_ceiling: None,
    }
}

async fn service() -> (SearxngService, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let file = camino::Utf8PathBuf::from_path_buf(dir.path().join("mbl.db")).unwrap();
    let db = Db::connect(&file, &mbl_db::DbOptions::default()).await.unwrap();
    let http: Arc<dyn mbl_plugins::PluginHttp> = Arc::new(crate::plugin_http::PublicPluginHttp);
    let host = PluginHost::new(http.clone(), Limits::default());
    // Nothing is fetched from MBL's real repository.
    let plugins = PluginAdminService::new(db.clone(), host, http).without_key();
    (SearxngService::new(db, plugins), dir)
}

#[test]
fn it_takes_the_place_of_another_only_when_searxng_may_be_asked() {
    let own = OwnSearxng::default();
    let other = json!({ "searxngUrl": "http://127.0.0.1:8888" });
    assert_eq!(own.over(other.clone()), other, "not running");
    own.set(Some("http://127.0.0.1:1/t".into()));
    assert_eq!(own.over(other)["searxngUrl"], "http://127.0.0.1:1/t");
    assert_eq!(own.over(json!({}))["searxngUrl"], "http://127.0.0.1:1/t");
    let brave = json!({ "searchProvider": "brave", "braveApiKey": "k" });
    assert_eq!(own.over(brave.clone()), brave);
    assert!(!format!("{own:?}").contains("127.0.0.1"), "the token stays out of logs");
}

#[tokio::test]
async fn it_is_off_until_an_administrator_turns_it_on() {
    let (service, _dir) = service().await;
    let status = service.status(&admin()).await.unwrap();
    assert_eq!((status.state, status.enabled), (SearxngState::Off, false));
    assert!(status.installed.is_none() && status.chosen && !status.has_other);
    assert!(!status.supported || status.download_bytes > 40_000_000);
    let viewer = Actor { is_admin: false, ..admin() };
    assert!(service.enable(&viewer).await.is_err());
    assert!(service.disable(&viewer, true).await.is_err());
    assert!(service.update(&admin()).await.is_err(), "nothing to update");
    // On, but someone removed the files.
    service.save_enabled(true).await.unwrap();
    service.resume().await;
    let status = service.status(&admin()).await.unwrap();
    assert_eq!(status.state, SearxngState::Failed);
    assert!(status.error.unwrap().contains("missing"));
}

/// The real thing: downloads about 55 MB (77 MB on Linux) and searches the web.
/// `cargo test -p mbl-service --lib searxng -- --ignored`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "downloads SearXNG and searches the web"]
async fn the_real_searxng_is_turned_on_searches_comes_back_and_is_removed() {
    let (service, dir) = service().await;
    let wait_for = async |state: SearxngState| {
        for _ in 0..2400 {
            let status = service.status(&admin()).await.unwrap();
            if status.state == state && service.work.try_lock().is_ok() {
                return status;
            }
            assert!(
                state == SearxngState::Failed || status.state != SearxngState::Failed,
                "{status:?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("not {state:?}: {:?}", service.status(&admin()).await.unwrap());
    };
    service.enable(&admin()).await.unwrap();
    assert!(service.enable(&admin()).await.is_err(), "one at a time");
    let status = wait_for(SearxngState::Running).await;
    assert!(status.installed.is_some() && status.download_bytes == 0);

    let online = crate::OnlineService::new(service.db.clone()).with_searxng(service.own());
    let check = online.check_searxng(&admin(), None).await.unwrap();
    println!("{check:?}");
    assert!(check.ok, "{check:?}");
    let address = service.own.address().unwrap();
    let (bare, token) = address.rsplit_once('/').unwrap();
    assert!(!check.address.contains(token));
    for path in ["/search?q=x&format=json", "/", "/wrong/healthz", &format!("/{token}/preferences")]
    {
        assert_eq!(reqwest::get(format!("{bare}{path}")).await.unwrap().status(), 404, "{path}");
    }

    service.disable(&admin(), false).await.unwrap();
    assert!(service.own.address().is_none());
    assert!(reqwest::get(format!("{address}/healthz")).await.is_err(), "it stopped");
    service.save_enabled(true).await.unwrap();
    service.resume().await;
    wait_for(SearxngState::Running).await;
    let status = service.disable(&admin(), true).await.unwrap();
    assert!(status.installed.is_none() && !dir.path().join("searxng").exists());
}
