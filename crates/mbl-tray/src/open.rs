//! Opens a page of MBL in the default browser.

/// Opens `url` (already checked by [`crate::target::clean_url`]) with the system's opener.
pub fn open(url: &str) -> Result<(), String> {
    imp(url)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn imp(url: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb = crate::wide("open");
    let file = crate::wide(url);
    // SAFETY: both strings are NUL-terminated UTF-16 that live for the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values above 32 mean success.
    if result as usize > 32 { Ok(()) } else { Err(format!("Could not open {url}")) }
}

#[cfg(not(windows))]
fn imp(url: &str) -> Result<(), String> {
    let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(program)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|mut child| {
            // Reap it in the background so no zombie is left behind.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        })
        .map_err(|e| format!("Could not start {program}: {e}"))
}
