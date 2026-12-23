//! With a stand-in for the downloads: a "Python" that is a script starting this computer's own,
//! a yt-dlp zip file with next to nothing in it, and a "Deno" that tells its version. The
//! program itself (`server.py`) is the real one.
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use mbl_core::{LibraryAccess, UserId};
use mbl_plugins::{Limits, PluginHost};
use serde_json::{Value, json};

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

fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut out);
    let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    for (name, text) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
    out.into_inner()
}

fn python() -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("python/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(dir.path().join("python/share/doc")).unwrap();
    let system = ["/usr/bin/python3", "/usr/local/bin/python3"]
        .into_iter()
        .find(|p| Path::new(p).exists())
        .unwrap();
    std::fs::write(bin.join("python3"), format!("#!/bin/sh\nexec {system} \"$@\"\n")).unwrap();
    let archive = dir.path().join("python.tar.gz");
    let done = std::process::Command::new("sh")
        .arg("-c")
        .arg("chmod +x python/bin/python3 && tar -czf python.tar.gz python")
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(done.success());
    std::fs::read(archive).unwrap()
}

fn yt_dlp(version: &str) -> Vec<u8> {
    let version = format!("__version__ = {version:?}\n");
    zip(&[("yt_dlp/__init__.py", ""), ("yt_dlp/version.py", &version)])
}

/// A web server with the files; `/<n>` gives file n.
async fn serve(files: Vec<Vec<u8>>) -> String {
    let files = Arc::new(files);
    let app = axum::Router::new().route(
        "/{n}",
        axum::routing::get(move |axum::extract::Path(n): axum::extract::Path<usize>| {
            let files = files.clone();
            async move { files[n].clone() }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{address}")
}

struct Test {
    service: YoutubeService,
    host: PluginHost,
    dir: tempfile::TempDir,
    db: Db,
}

async fn test(built_in: Programs) -> Test {
    let dir = tempfile::tempdir().unwrap();
    let file = camino::Utf8PathBuf::from_path_buf(dir.path().join("mbl.db")).unwrap();
    let db = Db::connect(&file, &mbl_db::DbOptions::default()).await.unwrap();
    let http: Arc<dyn mbl_plugins::PluginHttp> = Arc::new(crate::plugin_http::PublicPluginHttp);
    let host = PluginHost::new(http.clone(), Limits::default());
    // Nothing is fetched from MBL's real repository.
    let plugins = PluginAdminService::new(db.clone(), host.clone(), http).without_key();
    let mut service = YoutubeService::new(db.clone(), plugins);
    service.built_in = Some(built_in);
    Test { service, host, dir, db }
}

async fn wait_for(service: &YoutubeService, state: YoutubeState) -> YoutubeStatus {
    for _ in 0..600 {
        let status = service.status(&admin()).await.unwrap();
        if status.state == state && service.work.try_lock().is_ok() {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("not {state:?}: {:?}", service.status(&admin()).await.unwrap());
}

/// What the plugin answers to an address that is not YouTube's: it runs, and takes the token.
async fn refusal(host: &PluginHost) -> std::result::Result<Value, String> {
    host.call_as::<Value, Value>(
        "se.mbl.ytdlp",
        mbl_core::plugin_api::Capability::OnlineResolve,
        "resolve",
        json!({}),
        &json!({ "url": "https://example.com/" }),
    )
    .await
    .map_err(|e| format!("{e:?}"))
}

fn processes(dir: &Path) -> usize {
    let wanted = dir.join("youtube/app/server.py");
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|p| std::fs::read(p.path().join("cmdline")).ok())
        .filter(|line| String::from_utf8_lossy(line).contains(&*wanted.to_string_lossy()))
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn youtube_is_turned_on_updated_kept_running_and_turned_off() {
    let (py, old, new, broken) = (
        python(),
        yt_dlp("1.1"),
        yt_dlp("1.2"),
        zip(&[("yt_dlp/__init__.py", "raise RuntimeError(1)")]),
    );
    let deno = zip(&[("deno", "#!/bin/sh\necho deno 9.9\n")]);
    let url = serve(vec![old.clone(), new.clone(), broken.clone(), py.clone(), deno.clone()]).await;
    let list = |revision: u64, bytes: &[u8], n: usize| {
        let at = |n: usize| format!("{url}/{n}");
        Programs::for_test(revision, [(bytes, at(n)), (&py, at(3)), (&deno, at(4))])
    };
    let t = test(list(1, &old, 0)).await;
    let (service, base) = (&t.service, t.dir.path().join("youtube"));

    let status = service.status(&admin()).await.unwrap();
    assert_eq!((status.state, status.enabled), (YoutubeState::Off, false));
    assert_eq!(status.download_bytes, (old.len() + py.len() + deno.len()) as u64);
    let viewer = Actor { is_admin: false, ..admin() };
    assert!(matches!(service.enable(&viewer).await, Err(Error::Forbidden)));
    assert!(matches!(service.update(&admin()).await, Err(Error::Validation(_))));

    service.enable(&admin()).await.unwrap();
    assert!(matches!(service.enable(&admin()).await, Err(Error::Conflict(_))));
    let status = wait_for(service, YoutubeState::Running).await;
    assert_eq!(status.installed.unwrap().yt_dlp, "1.1");
    assert_eq!((status.update, status.download_bytes), (None, 0));
    assert!(refusal(&t.host).await.unwrap_err().contains("not a YouTube video address"));
    let listed = service.plugins.list(&admin()).await.unwrap().remove(0);
    assert!(listed.managed && listed.enabled && listed.loaded && listed.external_url.is_none());
    // It is turned off where it was turned on.
    assert!(service.plugins.remove(&admin(), "se.mbl.ytdlp").await.is_err());
    // What Python has and MBL does not need is left out.
    let folder = |name: &str| {
        std::fs::read_dir(&base)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(name))
            .map(|e| e.path())
            .collect::<Vec<_>>()
    };
    assert!(!folder("python-")[0].join("share").exists());

    // An update that does not work: the old one goes on, and the new files go.
    service.with(|s| s.published = Some(list(2, &broken, 2)));
    let status = service.status(&admin()).await.unwrap();
    assert_eq!(status.download_bytes, broken.len() as u64);
    assert_eq!(status.update.unwrap().yt_dlp, "1.2");
    service.update(&admin()).await.unwrap();
    let status = wait_for(service, YoutubeState::Running).await;
    assert!(status.error.unwrap().contains("yt-dlp does not start"));
    assert_eq!(status.installed.unwrap().yt_dlp, "1.1");
    assert_eq!(folder("yt-dlp-").len(), 1);
    assert!(refusal(&t.host).await.unwrap_err().contains("not a YouTube video address"));

    // One that works.
    service.with(|s| s.published = Some(list(3, &new, 1)));
    service.update(&admin()).await.unwrap();
    let status = wait_for(service, YoutubeState::Running).await;
    assert_eq!((status.error, status.update), (None, None));
    assert_eq!(status.installed.unwrap().yt_dlp, "1.3");
    assert_eq!(folder("yt-dlp-").len(), 1);
    assert_eq!(processes(t.dir.path()), 1);
    assert!(refusal(&t.host).await.unwrap_err().contains("not a YouTube video address"));

    // MBL ends (its end of the pipe closes) and starts again.
    let old = service.running.lock().await.take().unwrap();
    old.task.abort();
    let _ = old.task.await;
    t.host.unload("se.mbl.ytdlp").await;
    service.set(YoutubeState::Off, None);
    service.resume().await;
    wait_for(service, YoutubeState::Running).await;
    assert_eq!(processes(t.dir.path()), 1);

    // The program is killed: MBL starts it again.
    let killed = std::process::Command::new("pkill")
        .args(["-KILL", "-f", &base.join("app/server.py").to_string_lossy()])
        .status()
        .unwrap();
    assert!(killed.success());
    let status = wait_for(service, YoutubeState::Failed).await;
    assert!(status.error.unwrap().contains("The program stopped"));
    wait_for(service, YoutubeState::Running).await;
    assert!(refusal(&t.host).await.unwrap_err().contains("not a YouTube video address"));

    let status = service.disable(&admin(), false).await.unwrap();
    assert_eq!((status.state, status.enabled), (YoutubeState::Off, false));
    assert!(status.installed.is_some());
    assert_eq!(processes(t.dir.path()), 0);
    assert!(service.plugins.list(&admin()).await.unwrap().is_empty());
    service.disable(&admin(), true).await.unwrap();
    assert!(!base.exists());
}

#[tokio::test]
async fn a_file_that_is_not_the_listed_one_is_not_used() {
    let (py, deno) = (python(), zip(&[("deno", "")]));
    let good = yt_dlp("1.1");
    let mut other = good.clone();
    other[0] ^= 1;
    let url = serve(vec![other, py.clone(), deno.clone()]).await;
    let at = |n: usize| format!("{url}/{n}");
    let t = test(Programs::for_test(1, [(&good, at(0)), (&py, at(1)), (&deno, at(2))])).await;
    t.service.enable(&admin()).await.unwrap();
    let status = wait_for(&t.service, YoutubeState::Failed).await;
    assert!(status.error.unwrap().contains("checksum differs"));
    assert!(!status.enabled);
    assert_eq!(processes(t.dir.path()), 0);
    let left: Vec<_> = std::fs::read_dir(t.dir.path().join("youtube")).unwrap().flatten().collect();
    assert!(left.is_empty(), "{left:?}");
}

/// The container an administrator had is used again when MBL's own is turned off.
#[tokio::test]
async fn the_container_comes_back() {
    let (py, deno) = (python(), zip(&[("deno", "#!/bin/sh\necho deno 9.9\n")]));
    let zip = yt_dlp("1.1");
    let url = serve(vec![zip.clone(), py.clone(), deno.clone()]).await;
    let at = |n: usize| format!("{url}/{n}");
    let t = test(Programs::for_test(1, [(&zip, at(0)), (&py, at(1)), (&deno, at(2))])).await;
    let container = crate::plugin_admin::AddExternalPlugin {
        manifest: process::MANIFEST.into(),
        base_url: "http://127.0.0.1:9".into(),
        token: "the container's token".into(),
    };
    let plugins = &t.service.plugins;
    plugins.add_external(&admin(), container.clone()).await.unwrap();
    assert!(t.service.status(&admin()).await.unwrap().has_container);
    t.service.enable(&admin()).await.unwrap();
    wait_for(&t.service, YoutubeState::Running).await;
    assert!(refusal(&t.host).await.unwrap_err().contains("not a YouTube video address"));
    assert!(plugins.add_external(&admin(), container).await.is_err());

    // MBL starts again: the container's address is not used while MBL runs its own.
    let report = plugins.load(t.dir.path().join("plugins")).await;
    assert!(report.loaded.is_empty(), "{:?}", report.loaded);

    t.service.disable(&admin(), true).await.unwrap();
    let listed = plugins.list(&admin()).await.unwrap().remove(0);
    assert_eq!(listed.external_url.as_deref(), Some("http://127.0.0.1:9"));
    assert!(listed.enabled && listed.loaded && !listed.managed);
}

#[tokio::test]
async fn cookies_are_checked_and_kept_private() {
    use std::os::unix::fs::PermissionsExt;
    let t = test(Programs::built_in().unwrap()).await;
    let file = t.dir.path().join("youtube/cookies.txt");
    for bad in ["hello", "example.com\tTRUE\t/\tTRUE\t0\tA\tb", "<html>youtube.com</html>"] {
        assert!(t.service.set_cookies(&admin(), bad).await.is_err());
    }
    let good = "# Netscape HTTP Cookie File\n#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t0\tA\tb\n";
    for _ in 0..2 {
        assert!(t.service.set_cookies(&admin(), good).await.unwrap().has_cookies);
    }
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(!t.service.set_cookies(&admin(), " ").await.unwrap().has_cookies);
    assert!(!file.exists());
    drop(t.db);
}
