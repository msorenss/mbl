//! Windows: a program with fewer rights than MBL's own service, which runs as LocalSystem.
//!
//! The program gets the LocalService account with every privilege removed, also the one that
//! lets a program pass through folders it may not open. Two things follow from that:
//! - A folder closed to LocalService closes all that is in it, so one entry per folder in the
//!   data folder is enough, and nothing has to be written to each file of a large cache.
//! - LocalService belongs to the group Users, which may change MBL's data folder. What it is not
//!   to reach must therefore be denied to it by name.
#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::io::{Error, ErrorKind, Result};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, DENY_ACCESS, EXPLICIT_ACCESS_W,
    GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT, SetEntriesInAclW,
    SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACL, CreateRestrictedToken, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl,
    GetTokenInformation, InitializeSecurityDescriptor, IsWellKnownSid, LOGON32_LOGON_SERVICE,
    LOGON32_PROVIDER_DEFAULT, LUID_AND_ATTRIBUTES, LogonUserW, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SE_DACL_AUTO_INHERIT_REQ, SE_DACL_AUTO_INHERITED,
    SECURITY_DESCRIPTOR, SetFileSecurityW, SetSecurityDescriptorControl, SetSecurityDescriptorDacl,
    TOKEN_ALL_ACCESS, TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER, TokenPrivileges, TokenUser,
    UNPROTECTED_DACL_SECURITY_INFORMATION, WinLocalSystemSid,
};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessAsUserW, GetCurrentProcess,
    GetExitCodeProcess, INFINITE, OpenProcessToken, PROCESS_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};

/// `mbl-server run-limited -- <program> <arguments>`.
pub const SUBCOMMAND: &str = "run-limited";
/// LocalService, as Windows writes it in access lists.
const LOCAL_SERVICE: &str = "S-1-5-19";
const EVERYTHING: u32 = 0x001f_01ff; // FILE_ALL_ACCESS
const READ_AND_RUN: u32 = 0x0012_00a9;
const CHANGE: u32 = 0x0013_01bf;
/// Files MBL's programs keep next to the data folder, with keys in them.
const SETTINGS_FILES: [&str; 3] = ["mbl.toml", "worker.json", "node.json"];

/// Whose rights the program gets, always without privileges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Account {
    LocalService,
    /// The account MBL itself runs as. For tests, which are not LocalSystem.
    Own,
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: an open handle that only this value owns.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// Memory that Windows gave out and wants back with `LocalFree`.
struct Local(*mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: from a function documented to be freed this way; null is allowed.
        unsafe { LocalFree(self.0) };
    }
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn ok(result: i32) -> Result<()> {
    if result == 0 { Err(Error::last_os_error()) } else { Ok(()) }
}

fn code(result: u32) -> Result<()> {
    if result == 0 { Ok(()) } else { Err(Error::from_raw_os_error(result.cast_signed())) }
}

fn own_token(access: u32) -> Result<Handle> {
    let mut token = null_mut();
    // SAFETY: the pseudo handle needs no closing; `token` is a valid place to write.
    ok(unsafe { OpenProcessToken(GetCurrentProcess(), access, &raw mut token) })?;
    Ok(Handle(token))
}

/// What Windows tells about a token, in memory aligned for its structures.
fn token_information(token: &Handle, class: i32) -> Result<Vec<u64>> {
    let mut bytes = 0;
    // SAFETY: asks for the size only.
    unsafe { GetTokenInformation(token.0, class, null_mut(), 0, &raw mut bytes) };
    if bytes == 0 {
        return Err(Error::last_os_error());
    }
    let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
    // SAFETY: the buffer holds at least `bytes` bytes.
    ok(unsafe {
        GetTokenInformation(token.0, class, buffer.as_mut_ptr().cast(), bytes, &raw mut bytes)
    })?;
    Ok(buffer)
}

/// Whether MBL runs as LocalSystem, as its Windows service does.
pub fn is_local_system() -> bool {
    let user = own_token(TOKEN_QUERY).and_then(|t| token_information(&t, TokenUser));
    user.is_ok_and(|buffer| {
        // SAFETY: Windows filled the buffer with a TOKEN_USER, whose SID lies in the buffer.
        unsafe {
            let sid = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
            IsWellKnownSid(sid, WinLocalSystemSid) != 0
        }
    })
}

/// A token of `account` without any privilege.
fn limited_token(account: Account) -> Result<Handle> {
    let full = match account {
        Account::Own => own_token(TOKEN_ALL_ACCESS)?,
        Account::LocalService => {
            let (name, domain) = (wide("LocalService"), wide("NT AUTHORITY"));
            let mut token = null_mut();
            // SAFETY: strings end with 0; this account has no password.
            ok(unsafe {
                LogonUserW(
                    name.as_ptr(),
                    domain.as_ptr(),
                    null(),
                    LOGON32_LOGON_SERVICE,
                    LOGON32_PROVIDER_DEFAULT,
                    &raw mut token,
                )
            })?;
            Handle(token)
        }
    };
    let privileges = token_information(&full, TokenPrivileges)?;
    let mut token = null_mut();
    // SAFETY: Windows filled the buffer with a TOKEN_PRIVILEGES: a count and that many entries.
    // They are named one by one, as DISABLE_MAX_PRIVILEGE would leave SeChangeNotifyPrivilege.
    ok(unsafe {
        let list = privileges.as_ptr().cast::<TOKEN_PRIVILEGES>();
        let entries: *const LUID_AND_ATTRIBUTES = (&raw const (*list).Privileges).cast();
        CreateRestrictedToken(
            full.0,
            0,
            0,
            null(),
            (*list).PrivilegeCount,
            entries,
            0,
            null(),
            &raw mut token,
        )
    })?;
    Ok(Handle(token))
}

/// One argument the way Windows programs take a command line apart.
fn quoted(argument: &OsStr, line: &mut Vec<u16>) {
    const QUOTE: u16 = b'"' as u16;
    const BACKSLASH: u16 = b'\\' as u16;
    let special = |unit| [u16::from(b' '), u16::from(b'\t'), QUOTE].contains(&unit);
    if !argument.is_empty() && !argument.encode_wide().any(special) {
        line.extend(argument.encode_wide());
        return;
    }
    line.push(QUOTE);
    let mut backslashes = 0;
    for unit in argument.encode_wide() {
        if unit == BACKSLASH {
            backslashes += 1;
        } else {
            if unit == QUOTE {
                line.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
            }
            backslashes = 0;
        }
        line.push(unit);
    }
    line.extend(std::iter::repeat_n(BACKSLASH, backslashes));
    line.push(QUOTE);
}

/// Runs a program as `account` with this program's input, output and environment, waits for it
/// and gives its exit code. It ends when this program does, however that ends.
pub fn run(account: Account, command: &[OsString]) -> Result<u32> {
    let program = command.first().ok_or_else(|| Error::from(ErrorKind::InvalidInput))?;
    let token = limited_token(account)?;
    let mut line = Vec::new();
    for argument in command {
        if !line.is_empty() {
            line.push(u16::from(b' '));
        }
        quoted(argument, &mut line);
    }
    line.push(0);
    let program = wide(program);
    // An empty name: a desktop of its own, as LocalService may not use LocalSystem's.
    let mut desktop = [0u16];

    // SAFETY: all pointers are to values that live until the calls return, the structures are
    // plain data for which zero is valid, and each handle is closed once by its `Handle`.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(Error::last_os_error());
        }
        let job = Handle(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        ok(SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        ))?;

        let mut startup: STARTUPINFOW = std::mem::zeroed();
        startup.cb = size_of::<STARTUPINFOW>() as u32;
        startup.dwFlags = STARTF_USESTDHANDLES;
        startup.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
        startup.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
        startup.hStdError = GetStdHandle(STD_ERROR_HANDLE);
        if account == Account::LocalService {
            startup.lpDesktop = desktop.as_mut_ptr();
        }
        let mut started: PROCESS_INFORMATION = std::mem::zeroed();
        ok(CreateProcessAsUserW(
            token.0,
            program.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_NO_WINDOW | CREATE_SUSPENDED,
            null(),
            null(),
            &raw const startup,
            &raw mut started,
        ))?;
        let (process, thread) = (Handle(started.hProcess), Handle(started.hThread));
        // Not one instruction of it runs before it is tied to this program.
        if AssignProcessToJobObject(job.0, process.0) == 0 || ResumeThread(thread.0) == u32::MAX {
            let error = Error::last_os_error();
            TerminateProcess(process.0, 1);
            return Err(error);
        }
        if WaitForSingleObject(process.0, INFINITE) != WAIT_OBJECT_0 {
            return Err(Error::last_os_error());
        }
        let mut exit = 1;
        ok(GetExitCodeProcess(process.0, &raw mut exit))?;
        Ok(exit)
    }
}

/// Sets a file's or folder's access list from Windows' text form. `protected`: nothing is
/// inherited from the folder it is in; otherwise all of that is.
fn set_access(path: &Path, sddl: &str, protected: bool) -> Result<()> {
    let (name, sddl) = (wide(path), wide(sddl));
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: strings end with 0, and the list is used before its descriptor is freed.
    unsafe {
        ok(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &raw mut descriptor,
            null_mut(),
        ))?;
        let _descriptor = Local(descriptor);
        let (mut present, mut defaulted, mut list) = (0, 0, null_mut::<ACL>());
        ok(GetSecurityDescriptorDacl(
            descriptor,
            &raw mut present,
            &raw mut list,
            &raw mut defaulted,
        ))?;
        // No list at all would mean that everybody may do everything.
        if present == 0 || list.is_null() {
            return Err(ErrorKind::InvalidData.into());
        }
        let inherit = if protected {
            PROTECTED_DACL_SECURITY_INFORMATION
        } else {
            UNPROTECTED_DACL_SECURITY_INFORMATION
        };
        code(SetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | inherit,
            null_mut(),
            null_mut(),
            list,
            null(),
        ))
    }
}

/// Denies `sid` everything in one file or folder, before what its list says already.
/// `inheritance` is for what is made in the folder later; what is there is not touched.
fn deny(path: &Path, sid: &str, inheritance: u32) -> Result<()> {
    let name = wide(path);
    // SAFETY: strings end with 0; the lists are used before the memory they lie in is freed.
    unsafe {
        let (mut old, mut old_descriptor) = (null_mut::<ACL>(), null_mut());
        code(GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &raw mut old,
            null_mut(),
            &raw mut old_descriptor,
        ))?;
        let _old = Local(old_descriptor);
        let text = wide(sid);
        let mut account: PSID = null_mut();
        ok(windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW(
            text.as_ptr(),
            &raw mut account,
        ))?;
        let _account = Local(account);
        let mut entry: EXPLICIT_ACCESS_W = std::mem::zeroed();
        entry.grfAccessPermissions = EVERYTHING;
        entry.grfAccessMode = DENY_ACCESS;
        entry.grfInheritance = inheritance;
        entry.Trustee =
            TRUSTEE_W { TrusteeForm: TRUSTEE_IS_SID, ptstrName: account.cast(), ..entry.Trustee };
        let mut new = null_mut::<ACL>();
        code(SetEntriesInAclW(1, &raw const entry, old, &raw mut new))?;
        let _new = Local(new.cast());
        let mut descriptor: SECURITY_DESCRIPTOR = std::mem::zeroed();
        let descriptor: PSECURITY_DESCRIPTOR = (&raw mut descriptor).cast();
        ok(InitializeSecurityDescriptor(descriptor, 1))?;
        ok(SetSecurityDescriptorDacl(descriptor, 1, new, 0))?;
        let inherits = SE_DACL_AUTO_INHERIT_REQ | SE_DACL_AUTO_INHERITED;
        ok(SetSecurityDescriptorControl(descriptor, inherits, inherits))?;
        // Not SetNamedSecurityInfoW, which would go through all that is in the folder.
        ok(SetFileSecurityW(name.as_ptr(), DACL_SECURITY_INFORMATION, descriptor))
    }
}

/// Makes `folder` the only one in its data folder that a program with LocalService's rights can
/// use: it may read and run what is there and change only `writable`, a folder in it. Other
/// accounts than LocalSystem and administrators no longer get at `folder`.
pub fn confine(folder: &Path, writable: &Path) -> Result<()> {
    confine_to(folder, writable, LOCAL_SERVICE)
}

fn confine_to(folder: &Path, writable: &Path, sid: &str) -> Result<()> {
    const OBJECT_INHERIT: u32 = 1;
    const CONTAINER_INHERIT: u32 = 2;
    const NO_PROPAGATE: u32 = 4;
    const INHERIT_ONLY: u32 = 8;

    let data = folder.parent().ok_or_else(|| Error::from(ErrorKind::InvalidInput))?;
    if folder.symlink_metadata()?.file_type().is_symlink() {
        return Err(Error::other("the folder is a link to another place"));
    }
    let list =
        |rights: u32| format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x{rights:x};;;{sid})");
    set_access(folder, &list(READ_AND_RUN), true)?;
    // Entries of their own that older versions' `icacls /T` left on each file.
    reset_inside(folder)?;
    set_access(writable, &list(CHANGE), true)?;

    // What MBL makes in the data folder later, such as the database's journal.
    deny(data, sid, OBJECT_INHERIT | CONTAINER_INHERIT | NO_PROPAGATE | INHERIT_ONLY)?;
    for entry in std::fs::read_dir(data)? {
        let path = entry?.path();
        if path.file_name() != folder.file_name() {
            unless_gone(deny(&path, sid, 0))?;
        }
    }
    if let Some(parent) = data.parent() {
        for name in SETTINGS_FILES {
            unless_gone(deny(&parent.join(name), sid, 0))?;
        }
    }
    Ok(())
}

/// Files come and go while MBL runs.
fn unless_gone(result: Result<()>) -> Result<()> {
    match result {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Everything in `folder` gets the folder's rights and none of its own. Links are not followed.
fn reset_inside(folder: &Path) -> Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            continue;
        }
        unless_gone(set_access(&entry.path(), "D:", false))?;
        if kind.is_dir() {
            reset_inside(&entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_reach_the_program_unchanged() {
        let line = |a: &str| {
            let mut line = Vec::new();
            quoted(OsStr::new(a), &mut line);
            String::from_utf16(&line).unwrap()
        };
        assert_eq!(line(r"C:\Program Files\a b"), r#""C:\Program Files\a b""#);
        assert_eq!(line(r"C:\a folder\"), r#""C:\a folder\\""#);
        assert_eq!(line(r"C:\folder\"), r"C:\folder\");
        assert_eq!(line(r#"say \"hi""#), r#""say \\\"hi\"""#);
        assert_eq!(line(""), r#""""#);
    }

    fn me() -> String {
        // By its full path: other programs called whoami know no /user.
        let windows = std::env::var("SystemRoot").unwrap();
        let out = std::process::Command::new(format!(r"{windows}\System32\whoami.exe"))
            .args(["/user", "/fo", "csv", "/nh"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.trim().rsplit(',').next().unwrap().trim_matches('"').to_owned()
    }

    /// The account of the test stands in for LocalService.
    #[test]
    fn only_its_own_folder_is_open_to_the_program() {
        let me = me();
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let folder = data.join("youtube");
        let writable = folder.join("tmp").join("1");
        let cache = data.join("cache").join("deep");
        for dir in [&writable, &cache] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let program = folder.join("program.txt");
        let settings = root.path().join("mbl.toml");
        for file in [&program, &data.join("mbl.db"), &cache.join("picture"), &settings] {
            std::fs::write(file, "x").unwrap();
        }
        // As the installer of the service did.
        set_access(&program, "D:(A;;0x1301bf;;;BU)", false).unwrap();

        confine_to(&folder, &writable, &me).unwrap();
        confine_to(&folder, &writable, &me).unwrap(); // every start does it again

        let read = std::fs::read(&program);
        let changed = std::fs::write(&program, "y");
        let added = std::fs::write(folder.join("new"), "y");
        let made = std::fs::write(writable.join("new"), "y");
        let database = std::fs::read(data.join("mbl.db"));
        let config = std::fs::read(&settings);
        let listed = std::fs::read_dir(data.join("cache")).map(|_| ());
        std::fs::write(data.join("mbl.db-wal"), "x").ok();
        let later = std::fs::read(data.join("mbl.db-wal"));

        // Open again, so that the folder can be removed.
        let all = format!("D:P(A;OICI;FA;;;{me})");
        for path in [&settings, &data, &data.join("mbl.db"), &data.join("mbl.db-wal")] {
            set_access(path, &all, true).unwrap();
        }
        for path in [&data.join("cache"), &folder, &writable] {
            set_access(path, &all, true).unwrap();
        }
        reset_inside(&data).unwrap();

        assert!(read.is_ok(), "{read:?}");
        assert!(made.is_ok(), "{made:?}");
        for (what, denied) in [
            ("change a program", changed.err()),
            ("add a program", added.err()),
            ("read the database", database.err()),
            ("read the settings", config.err()),
            ("list the cache", listed.err()),
            ("read a file made later", later.err()),
        ] {
            assert_eq!(denied.map(|e| e.kind()), Some(ErrorKind::PermissionDenied), "{what}");
        }
    }
}
