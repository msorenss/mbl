//! MBL in the system tray (Linux and Windows) and the start menu launcher.
//!
//! The server runs as a service and cannot draw on the desktop, so this small program does:
//! it shows MBL's icon (grey while the server does not answer), opens the web app on a click,
//! and has a menu with the admin pages. `mbl-tray --open` only opens MBL in the browser, for
//! the start menu entry.

// No console window on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod icon;
mod open;
mod status;
mod target;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

#[derive(Debug, Parser)]
#[command(name = "mbl-tray", version, about = "MBL's icon in the system tray")]
struct Cli {
    /// Server address (default: this computer, with the port from mbl.toml).
    #[arg(long, env = "MBL_TRAY_URL")]
    url: Option<String>,

    /// mbl.toml to read the port from (default: /etc/mbl/mbl.toml or %ProgramData%\MBL\mbl.toml).
    #[arg(long)]
    config: Option<PathBuf>,

    /// Open MBL (or a page such as /admin) in the browser and exit, without a tray icon.
    #[arg(long, value_name = "PAGE", num_args = 0..=1, default_missing_value = "/")]
    open: Option<String>,
}

/// A page the menu opens.
pub struct Page {
    pub label: &'static str,
    pub path: &'static str,
}

/// The menu's pages, in order; the first is also what a click on the icon opens.
pub const PAGES: &[Page] = &[
    Page { label: "Open MBL", path: "/" },
    Page { label: "Administration", path: "/admin" },
    Page { label: "Server settings", path: "/admin/settings" },
];

/// How often the server is asked whether it runs.
pub const CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

fn main() -> ExitCode {
    let cli = Cli::parse();
    let base = match target::base_url(cli.url.as_deref(), cli.config.as_deref()) {
        Ok(base) => base,
        Err(e) => return fail(&e),
    };
    if let Some(path) = cli.open {
        return match open::open(&target::page(&base, &path)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(&e),
        };
    }
    run(base)
}

/// Opens one of the menu's pages, and says so on stderr when that fails.
pub fn open_page(base: &str, path: &str) {
    if let Err(e) = open::open(&target::page(base, path)) {
        eprintln!("mbl-tray: {e}");
    }
}

#[cfg(target_os = "linux")]
fn run(base: String) -> ExitCode {
    match linux::run(base) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e),
    }
}

#[cfg(windows)]
fn run(base: String) -> ExitCode {
    match windows::run(base) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e),
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn run(_base: String) -> ExitCode {
    fail("The tray icon is available on Linux and Windows; use --open to open MBL.")
}

fn fail(message: &str) -> ExitCode {
    eprintln!("mbl-tray: {message}");
    ExitCode::FAILURE
}

/// NUL-terminated UTF-16 for Windows calls.
#[cfg(windows)]
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
