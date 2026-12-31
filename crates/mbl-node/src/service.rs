//! Running as a Windows service (`MblNode`), which the installer sets up.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicPtr, Ordering};

use tokio_util::sync::CancellationToken;
use windows_sys::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_SERVICE_SPECIFIC_ERROR, NO_ERROR,
};
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING,
    SERVICE_STATUS, SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW,
    SERVICE_WIN32_OWN_PROCESS, SetServiceStatus, StartServiceCtrlDispatcherW,
};

const NAME: &str = "MblNode";

type Work = Box<dyn Fn(CancellationToken) -> anyhow::Result<()> + Send + Sync>;

static WORK: OnceLock<Work> = OnceLock::new();
static STOP: OnceLock<CancellationToken> = OnceLock::new();
static HANDLE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// Hands this process to Windows' service manager and does `work` until the service is stopped.
pub fn run(
    work: impl Fn(CancellationToken) -> anyhow::Result<()> + Send + Sync + 'static,
) -> anyhow::Result<()> {
    let _ = WORK.set(Box::new(work));
    let mut name = wide_name();
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(main) },
        SERVICE_TABLE_ENTRYW { lpServiceName: null_mut(), lpServiceProc: None },
    ];
    // SAFETY: the table ends with an empty entry, and it and the name live through the call.
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

fn wide_name() -> Vec<u16> {
    NAME.encode_utf16().chain([0]).collect()
}

fn report(state: u32, failed: bool) {
    let running = state == SERVICE_RUNNING;
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if running { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 },
        dwWin32ExitCode: if failed { ERROR_SERVICE_SPECIFIC_ERROR } else { NO_ERROR },
        dwServiceSpecificExitCode: u32::from(failed),
        dwCheckPoint: u32::from(state == SERVICE_STOP_PENDING),
        dwWaitHint: if state == SERVICE_STOP_PENDING { 10_000 } else { 0 },
    };
    // SAFETY: the handle comes from RegisterServiceCtrlHandlerExW; the status outlives the call.
    unsafe { SetServiceStatus(HANDLE.load(Ordering::SeqCst), &raw const status) };
}

unsafe extern "system" fn control(
    control: u32,
    _event: u32,
    _data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING, false);
            STOP.get_or_init(CancellationToken::new).cancel();
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

unsafe extern "system" fn main(_count: u32, _words: *mut *mut u16) {
    let name = wide_name();
    // SAFETY: the name ends with 0, and `control` has the form Windows asks for.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(control), null_mut()) };
    if handle.is_null() {
        return;
    }
    HANDLE.store(handle, Ordering::SeqCst);
    let stop = STOP.get_or_init(CancellationToken::new).clone();
    report(SERVICE_RUNNING, false);
    let done = WORK.get().map(|work| work(stop));
    if let Some(Err(error)) = &done {
        tracing::error!(error = %format!("{error:#}"), "the node stopped");
    }
    report(SERVICE_STOPPED, !matches!(done, Some(Ok(()))));
}
