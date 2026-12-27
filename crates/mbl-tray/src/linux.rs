//! The tray icon on Linux, through the freedesktop StatusNotifierItem protocol (Raspberry Pi
//! OS's panel, KDE, GNOME with the AppIndicator extension, Xfce, …).

use std::os::fd::AsFd;
use std::time::Duration;

use ksni::menu::{MenuItem, StandardItem};
use ksni::{Icon, ToolTip, TrayMethods};

use crate::status::State;
use crate::{CHECK_EVERY, PAGES, icon, open_page, status};

struct MblTray {
    base: String,
    state: State,
}

impl ksni::Tray for MblTray {
    fn id(&self) -> String {
        "mbl".into()
    }

    fn title(&self) -> String {
        "MBL".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let down = self.state.is_down();
        [16, 22, 24, 32, 48, 64].into_iter().map(|size| argb(size, down)).collect()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip { title: "MBL".into(), description: self.state.label(), ..Default::default() }
    }

    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        open_page(&self.base, PAGES[0].path);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items: Vec<MenuItem<Self>> = PAGES
            .iter()
            .map(|page| {
                let path = page.path;
                StandardItem {
                    label: page.label.into(),
                    activate: Box::new(move |tray: &mut Self, _| open_page(&tray.base, path)),
                    ..Default::default()
                }
                .into()
            })
            .collect();
        items.push(MenuItem::Separator);
        items.push(
            StandardItem { label: self.state.label(), enabled: false, ..Default::default() }.into(),
        );
        items.push(MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Quit tray icon".into(),
                activate: Box::new(|_: &mut Self, _| std::process::exit(0)),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

/// The icon in ARGB32, network byte order, as the protocol wants it.
fn argb(size: u32, down: bool) -> Icon {
    let rgba = icon::rgba(size, down);
    let data = rgba.pixels().flat_map(|p| [p.0[3], p.0[0], p.0[1], p.0[2]]).collect();
    Icon { width: size as i32, height: size as i32, data }
}

/// How long to wait for a panel at login before giving up.
const WAIT_FOR_PANEL: Duration = Duration::from_secs(90);

pub fn run(base: String) -> Result<(), String> {
    // One icon per user session: a second copy (autostart plus a manual start) just leaves.
    let Ok(_lock) = single_instance() else {
        return Ok(());
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Could not start: {e}"))?;
    runtime.block_on(async move {
        let first = MblTray { base: base.clone(), state: State::Checking };
        let handle = spawn_when_a_panel_is_there(first).await?;
        let mut tick = tokio::time::interval(CHECK_EVERY);
        loop {
            tick.tick().await;
            let checked_base = base.clone();
            let state = tokio::task::spawn_blocking(move || status::check(&checked_base))
                .await
                .unwrap_or(State::NotAnswering);
            if handle.update(|tray| tray.state = state).await.is_none() {
                return Ok(());
            }
        }
    })
}

async fn spawn_when_a_panel_is_there(first: MblTray) -> Result<ksni::Handle<MblTray>, String> {
    let started = tokio::time::Instant::now();
    let base = first.base.clone();
    let mut tray = first;
    loop {
        match tray.spawn().await {
            Ok(handle) => return Ok(handle),
            Err(_) if started.elapsed() < WAIT_FOR_PANEL => {
                tokio::time::sleep(Duration::from_secs(3)).await;
                tray = MblTray { base: base.clone(), state: State::Checking };
            }
            Err(e) => {
                return Err(format!(
                    "No system tray found ({e}). Use the MBL entry in the applications menu, or mbl-tray --open."
                ));
            }
        }
    }
}

/// Holds an exclusive lock on a file in the session's runtime folder while the icon runs.
/// `Err` means another copy holds it; a lock file that cannot be made does not stop the icon.
fn single_instance() -> Result<Option<std::fs::File>, ()> {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from) else {
        return Ok(None);
    };
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("mbl-tray.lock"))
    else {
        return Ok(None);
    };
    match rustix::fs::flock(file.as_fd(), rustix::fs::FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Some(file)),
        Err(rustix::io::Errno::WOULDBLOCK) => Err(()),
        Err(_) => Ok(None),
    }
}
