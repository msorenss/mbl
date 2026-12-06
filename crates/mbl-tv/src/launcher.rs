//! Starts the TV mode of MBL's web app (`/tv`) in a full-screen browser window.
//!
//! The 10-foot interface lives in the web client, so it is the same on the Pi, a TV browser and
//! Windows. This launcher only finds a Chromium-family browser and opens `<server>/tv` without
//! window chrome. Without a desktop (Pi OS Lite) run it under a kiosk compositor such as `cage`.

use std::path::{Path, PathBuf};

/// The address the browser opens: the server's `/tv` page.
pub fn tv_url(server: &str) -> String {
    format!("{}/tv", server.trim_end_matches('/'))
}

/// Browsers tried in order when `--browser` is not given.
pub fn browser_candidates() -> Vec<PathBuf> {
    if cfg!(windows) {
        let mut out = Vec::new();
        for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                let base = PathBuf::from(base);
                out.push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
                out.push(base.join(r"Google\Chrome\Application\chrome.exe"));
            }
        }
        out
    } else if cfg!(target_os = "macos") {
        vec![
            PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
            PathBuf::from("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"),
            PathBuf::from("/Applications/Chromium.app/Contents/MacOS/Chromium"),
        ]
    } else {
        ["chromium", "chromium-browser", "google-chrome", "google-chrome-stable", "microsoft-edge"]
            .into_iter()
            .map(PathBuf::from)
            .collect()
    }
}

/// The first candidate that exists: absolute paths are checked directly, bare names on `PATH`.
pub fn find_browser(candidates: &[PathBuf], path_var: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    for candidate in candidates {
        if candidate.is_absolute() {
            if candidate.is_file() {
                return Some(candidate.clone());
            }
            continue;
        }
        if let Some(path) = path_var {
            for dir in std::env::split_paths(path) {
                let full = dir.join(candidate);
                if full.is_file() {
                    return Some(full);
                }
            }
        }
    }
    None
}

/// How the browser window is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
    /// Full screen without any browser controls (the TV).
    Kiosk,
    /// An app window without address bar (testing on a desktop).
    Window,
}

/// Arguments for a Chromium-family browser (Chromium, Chrome, Edge).
pub fn browser_args(url: &str, profile_dir: &Path, mode: WindowMode, wayland: bool) -> Vec<String> {
    let mut args = vec![
        format!("--user-data-dir={}", profile_dir.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--noerrdialogs".into(),
        "--disable-infobars".into(),
        "--disable-session-crashed-bubble".into(),
        "--disable-features=Translate,TranslateUI".into(),
        "--password-store=basic".into(),
        // The remote starts playback; there is no click before the first video.
        "--autoplay-policy=no-user-gesture-required".into(),
        "--check-for-update-interval=31536000".into(),
    ];
    if wayland {
        args.push("--ozone-platform=wayland".into());
    }
    match mode {
        WindowMode::Kiosk => {
            args.push("--kiosk".into());
            args.push("--start-fullscreen".into());
            args.push(url.to_owned());
        }
        WindowMode::Window => args.push(format!("--app={url}")),
    }
    args
}

/// A separate browser profile, so sign-in and settings of the TV stay apart from the user's
/// own browser and survive restarts.
pub fn default_profile_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("mbl-tv").join("browser")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tv_url_adds_the_tv_path_once() {
        assert_eq!(tv_url("http://mbl.local:8420"), "http://mbl.local:8420/tv");
        assert_eq!(tv_url("https://mbl.example/"), "https://mbl.example/tv");
    }

    #[test]
    fn kiosk_and_window_arguments() {
        let dir = Path::new("/var/lib/mbl-tv/browser");
        let kiosk = browser_args("http://x/tv", dir, WindowMode::Kiosk, true);
        assert!(kiosk.contains(&"--kiosk".to_owned()));
        assert!(kiosk.contains(&"--ozone-platform=wayland".to_owned()));
        assert!(kiosk.contains(&"--user-data-dir=/var/lib/mbl-tv/browser".to_owned()));
        assert!(kiosk.contains(&"--autoplay-policy=no-user-gesture-required".to_owned()));
        assert_eq!(kiosk.last().map(String::as_str), Some("http://x/tv"));
        let window = browser_args("http://x/tv", dir, WindowMode::Window, false);
        assert!(!window.contains(&"--kiosk".to_owned()));
        assert!(!window.iter().any(|a| a.starts_with("--ozone")));
        assert_eq!(window.last().map(String::as_str), Some("--app=http://x/tv"));
    }

    #[test]
    fn browsers_are_found_on_path_or_by_absolute_path() {
        let dir = std::env::temp_dir().join(format!("mbl-tv-find-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("chromium");
        std::fs::write(&fake, b"").unwrap();
        let path = std::env::join_paths([dir.clone()]).unwrap();
        let names = [PathBuf::from("google-chrome"), PathBuf::from("chromium")];
        assert_eq!(find_browser(&names, Some(&path)), Some(fake.clone()));
        assert_eq!(find_browser(std::slice::from_ref(&fake), None), Some(fake.clone()));
        assert_eq!(find_browser(&[dir.join("missing")], Some(&path)), None);
        assert_eq!(find_browser(&names[..1], Some(&path)), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
