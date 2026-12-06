use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use mbl_platform::system::detect_profile;
use mbl_tv::launcher::{
    WindowMode, browser_args, browser_candidates, default_profile_dir, find_browser, tv_url,
};
use mbl_tv::{AudioPassthroughConfig, MpvConfig, discover_server, select_display_backend};

#[derive(Debug, Parser)]
#[command(
    name = "mbl-tv",
    version,
    about = "Opens MBL's TV mode full screen in a browser (Chromium, Chrome or Edge)"
)]
struct Cli {
    /// MBL server URL (tries http://mbl.local:8420 and http://127.0.0.1:8420 if omitted).
    #[arg(long, env = "MBL_SERVER_URL")]
    server: Option<String>,

    /// Browser program to start (found automatically if omitted).
    #[arg(long, env = "MBL_TV_BROWSER")]
    browser: Option<PathBuf>,

    /// Folder for the browser profile that keeps the TV's sign-in.
    #[arg(long, env = "MBL_TV_PROFILE")]
    profile_dir: Option<PathBuf>,

    /// Open an app window instead of full-screen kiosk mode.
    #[arg(long)]
    window: bool,

    /// Accepted for older service files; the theme is chosen in the web app.
    #[arg(long, hide = true)]
    theme: Option<String>,

    /// Print the resolved server, browser command and hardware profile as JSON and exit.
    #[arg(long)]
    print_config: bool,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt().with_target(false).init();
    let cli = Cli::parse();

    let candidates = match &cli.server {
        Some(url) => vec![url.clone()],
        None => vec!["http://mbl.local:8420".into(), "http://127.0.0.1:8420".into()],
    };
    // The server may still be starting (appliance boot): keep trying for a minute.
    let mut server = None;
    for attempt in 0..30 {
        if let Some(found) = discover_server(&candidates).await {
            server = Some(found);
            break;
        }
        if cli.print_config || attempt == 29 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    let base = match (&server, &cli.server) {
        (Some(found), _) => found.url.clone(),
        (None, Some(url)) => url.clone(),
        (None, None) => candidates[0].clone(),
    };
    if let Some(found) = &server {
        tracing::info!(name = %found.name, url = %found.url, version = %found.version, "found MBL server");
    } else {
        tracing::warn!(url = %base, "no MBL server answered; opening the address anyway");
    }

    let url = tv_url(&base);
    let browser = cli
        .browser
        .clone()
        .or_else(|| find_browser(&browser_candidates(), std::env::var_os("PATH").as_deref()));
    let profile_dir = cli.profile_dir.clone().unwrap_or_else(default_profile_dir);
    let mode = if cli.window { WindowMode::Window } else { WindowMode::Kiosk };
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let args = browser_args(&url, &profile_dir, mode, wayland);

    if cli.print_config {
        let profile = detect_profile();
        let has_desktop = wayland || std::env::var_os("DISPLAY").is_some();
        let backend = select_display_backend(profile, has_desktop);
        let mpv =
            MpvConfig::for_platform(profile, backend, true, &AudioPassthroughConfig::default());
        let out = serde_json::json!({
            "server": server,
            "url": url,
            "browser": browser,
            "args": args,
            "profile": profile,
            "displayBackend": backend,
            "mpv": mpv,
        });
        let _ = writeln!(
            std::io::stdout(),
            "{}",
            serde_json::to_string_pretty(&out).unwrap_or_default()
        );
        return ExitCode::SUCCESS;
    }

    let Some(browser) = browser else {
        let _ = writeln!(
            std::io::stderr(),
            "mbl-tv: no Chromium, Chrome or Edge found. Install one (on Raspberry Pi OS: \
             sudo apt install chromium) or pass --browser <program>."
        );
        return ExitCode::from(2);
    };
    if let Err(err) = std::fs::create_dir_all(&profile_dir) {
        let _ =
            writeln!(std::io::stderr(), "mbl-tv: cannot create {}: {err}", profile_dir.display());
        return ExitCode::from(2);
    }
    tracing::info!(browser = %browser.display(), %url, "starting TV mode");
    match std::process::Command::new(&browser).args(&args).status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => {
            let _ = writeln!(std::io::stderr(), "mbl-tv: the browser exited with {status}");
            ExitCode::FAILURE
        }
        Err(err) => {
            let _ =
                writeln!(std::io::stderr(), "mbl-tv: cannot start {}: {err}", browser.display());
            ExitCode::from(2)
        }
    }
}
