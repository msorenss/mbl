//! The tray icon on Windows (the notification area), with plain Win32 calls.
#![allow(unsafe_code)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
    HICON, ICONINFO, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CONTEXTMENU, WM_DESTROY,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

use crate::status::State;
use crate::{CHECK_EVERY, PAGES, icon, open_page, status, wide};

/// Sent by the shell for clicks on the icon.
const ICON_CALLBACK: u32 = WM_APP + 1;
/// Sent by the checking thread when the server's state changed.
const STATE_CHANGED: u32 = WM_APP + 2;
/// Menu ids: pages are 1.., quitting is this one.
const QUIT_ID: usize = 100;

struct Shared {
    base: String,
    state: State,
    icon: HICON,
}

// SAFETY: the icon handle is only used on the window's thread; the rest is plain data.
unsafe impl Send for Shared {}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// The shell's "TaskbarCreated" message: Explorer restarted, so the icon must be added again.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

pub fn run(base: String) -> Result<(), String> {
    // One icon per user session.
    let name = wide("Local\\MBL.Tray");
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if mutex.is_null() || unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Ok(());
    }

    let class = wide("MBLTrayWindow");
    let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let mut wc: WNDCLASSW = unsafe { std::mem::zeroed() };
    wc.lpfnWndProc = Some(window_proc);
    wc.hInstance = hinstance;
    wc.lpszClassName = class.as_ptr();
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err("Could not register the tray window".into());
    }
    let taskbar = wide("TaskbarCreated");
    TASKBAR_CREATED.store(unsafe { RegisterWindowMessageW(taskbar.as_ptr()) }, Ordering::Relaxed);

    // A hidden top-level window (not message-only, so it hears TaskbarCreated).
    let title = wide("MBL");
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return Err("Could not create the tray window".into());
    }
    WINDOW.store(hwnd as isize, Ordering::Relaxed);

    let first_icon = make_icon(false);
    if let Ok(mut shared) = SHARED.lock() {
        *shared = Some(Shared { base: base.clone(), state: State::Checking, icon: first_icon });
    }
    notify(NIM_ADD);

    std::thread::spawn(move || check_forever(base));

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// Asks the server every few seconds and wakes the window when the answer changes.
fn check_forever(base: String) {
    let mut last = State::Checking;
    loop {
        let state = status::check(&base);
        if state != last {
            last = state.clone();
            if let Ok(mut shared) = SHARED.lock()
                && let Some(shared) = shared.as_mut()
            {
                shared.state = state;
            }
            let hwnd = WINDOW.load(Ordering::Relaxed) as HWND;
            unsafe { PostMessageW(hwnd, STATE_CHANGED, 0, 0) };
        }
        std::thread::sleep(CHECK_EVERY);
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        ICON_CALLBACK => {
            match (lparam as u32) & 0xffff {
                WM_LBUTTONUP => {
                    if let Some(base) = base() {
                        open_page(&base, PAGES[0].path);
                    }
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                _ => {}
            }
            0
        }
        STATE_CHANGED => {
            let down = SHARED
                .lock()
                .ok()
                .and_then(|s| s.as_ref().map(|s| s.state.is_down()))
                .unwrap_or(false);
            let new_icon = make_icon(down);
            let old = SHARED
                .lock()
                .ok()
                .and_then(|mut s| s.as_mut().map(|s| std::mem::replace(&mut s.icon, new_icon)));
            notify(NIM_MODIFY);
            if let Some(old) = old
                && !old.is_null()
            {
                unsafe { DestroyIcon(old) };
            }
            0
        }
        WM_DESTROY => {
            notify(NIM_DELETE);
            unsafe { PostQuitMessage(0) };
            0
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            notify(NIM_ADD);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn base() -> Option<String> {
    SHARED.lock().ok().and_then(|s| s.as_ref().map(|s| s.base.clone()))
}

fn show_menu(hwnd: HWND) {
    let (base, label) = match SHARED
        .lock()
        .ok()
        .and_then(|s| s.as_ref().map(|s| (s.base.clone(), s.state.label())))
    {
        Some(v) => v,
        None => return,
    };
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        for (i, page) in PAGES.iter().enumerate() {
            let text = wide(page.label);
            AppendMenuW(menu, MF_STRING, i + 1, text.as_ptr());
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        let status_text = wide(&label);
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, status_text.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        let quit = wide("Quit tray icon");
        AppendMenuW(menu, MF_STRING, QUIT_ID, quit.as_ptr());

        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        // Without this the menu does not close when the user clicks elsewhere.
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        ) as usize;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);

        if chosen == QUIT_ID {
            DestroyWindow(hwnd);
        } else if (1..=PAGES.len()).contains(&chosen) {
            open_page(&base, PAGES[chosen - 1].path);
        }
    }
}

/// Adds, updates or removes the icon from the shared state.
fn notify(action: u32) {
    let hwnd = WINDOW.load(Ordering::Relaxed) as HWND;
    let (icon, label) =
        match SHARED.lock().ok().and_then(|s| s.as_ref().map(|s| (s.icon, s.state.label()))) {
            Some(v) => v,
            None => return,
        };
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = ICON_CALLBACK;
    data.hIcon = icon;
    let tip: Vec<u16> = format!("MBL · {label}").encode_utf16().take(127).collect();
    data.szTip[..tip.len()].copy_from_slice(&tip);
    unsafe { Shell_NotifyIconW(action, &data) };
}

/// MBL's icon at the small-icon size of this screen.
fn make_icon(down: bool) -> HICON {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as u32;
    let rgba = icon::rgba(size, down);
    let bgra: Vec<u8> = rgba.pixels().flat_map(|p| [p.0[2], p.0[1], p.0[0], p.0[3]]).collect();
    // A monochrome mask, rows padded to 16 bits; all zero because the colour bitmap has alpha.
    let mask_bits = vec![0u8; (size.div_ceil(16) * 2 * size) as usize];
    unsafe {
        let color = CreateBitmap(size as i32, size as i32, 1, 32, bgra.as_ptr().cast());
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, mask_bits.as_ptr().cast());
        let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info);
        DeleteObject(color as _);
        DeleteObject(mask as _);
        icon
    }
}
