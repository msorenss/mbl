//! Windows: a program with fewer rights than MBL's own service, which runs as LocalSystem.
//!
//! The program gets the LocalService account with every privilege removed, also the one that
//! lets a program pass through folders it may not open. Two things follow from that:
//! - A folder closed to LocalService closes all that is in it, so one entry per folder in the
//!   data folder is enough, and nothing has to be written to each file of a large cache.
//! - The folders above a program's own must let LocalService in (`private_data`). It belongs to the
//!   group Users too, which may change the data folder where MBL has not closed it. What a program
//!   is not to reach must therefore be denied to it by name.
//!
//! Each program also has a name of its own (`sid_of`), which its token carries as a restricting
//! SID: Windows then checks every access twice, the second time with these. The denials are for
//! that name, so that MBL's programs are shut out of each other's folders, and one that starts
//! does not shut out one that runs. The other restricting SIDs are the token's own, so that the
//! second check refuses nothing else.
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
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    ConvertStringSidToSidW, DENY_ACCESS, EXPLICIT_ACCESS_W, GetNamedSecurityInfoW, SDDL_REVISION_1,
    SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACL, CreateRestrictedToken, CreateWellKnownSid, DACL_SECURITY_INFORMATION,
    GetSecurityDescriptorDacl, GetTokenInformation, InitializeSecurityDescriptor, IsWellKnownSid,
    LOGON32_LOGON_SERVICE, LOGON32_PROVIDER_DEFAULT, LUID_AND_ATTRIBUTES, LogonUserW,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_AUTO_INHERIT_REQ,
    SE_DACL_AUTO_INHERITED, SECURITY_DESCRIPTOR, SID_AND_ATTRIBUTES, SetFileSecurityW,
    SetSecurityDescriptorControl, SetSecurityDescriptorDacl, SetTokenInformation, TOKEN_ALL_ACCESS,
    TOKEN_DEFAULT_DACL, TOKEN_GROUPS, TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER, TokenDefaultDacl,
    TokenGroups, TokenPrivileges, TokenUser, UNPROTECTED_DACL_SECURITY_INFORMATION,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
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
pub(crate) const LOCAL_SERVICE: &str = "S-1-5-19";
/// The programs, by their folder in the data folder. One that is not here does not start, as the
/// others would not be shut out of its folder.
const PROGRAMS: [&str; 2] = ["youtube", "searxng"];
const EVERYTHING: u32 = 0x001f_01ff; // FILE_ALL_ACCESS
pub(crate) const READ_AND_RUN: u32 = 0x0012_00a9;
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
pub(crate) struct Local(pub(crate) *mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: from a function documented to be freed this way; null is allowed.
        unsafe { LocalFree(self.0) };
    }
}

pub(crate) fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

pub(crate) fn ok(result: i32) -> Result<()> {
    if result == 0 { Err(Error::last_os_error()) } else { Ok(()) }
}

pub(crate) fn code(result: u32) -> Result<()> {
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

/// Lets only this account, LocalSystem and administrators use a file.
pub(crate) fn only_this_account(path: &Path) -> Result<()> {
    let buffer = own_token(TOKEN_QUERY).and_then(|t| token_information(&t, TokenUser))?;
    // SAFETY: Windows filled the buffer with a TOKEN_USER, whose SID lies in the buffer.
    let user = sid_text(unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid })?;
    set_access(path, &format!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{user})"), true)
}

/// A program's own name in access lists. S-1-9 is for names that programs make up themselves;
/// the rest is the folder's name, four letters to a number.
fn sid_of(program: &str) -> Result<String> {
    if !PROGRAMS.contains(&program) {
        return Err(Error::other(format!("no program of MBL's is called {program}")));
    }
    let mut sid = String::from("S-1-9");
    for letters in program.as_bytes().chunks(4) {
        let number = letters.iter().fold(0u32, |n, letter| n << 8 | u32::from(*letter));
        sid.push_str(&format!("-{number}"));
    }
    Ok(sid)
}

/// A SID from Windows' text form; it lies in the memory given back.
pub(crate) fn sid_from(text: &str) -> Result<Local> {
    let text = wide(text);
    let mut sid: PSID = null_mut();
    // SAFETY: the string ends with 0; `sid` is a valid place to write.
    ok(unsafe { ConvertStringSidToSidW(text.as_ptr(), &raw mut sid) })?;
    Ok(Local(sid))
}

/// Windows' text form of a SID.
fn sid_text(sid: PSID) -> Result<String> {
    let mut text = null_mut();
    // SAFETY: `sid` is a valid SID; the text ends with 0 and is read before it is freed.
    unsafe {
        ok(ConvertSidToStringSidW(sid, &raw mut text))?;
        let _text = Local(text.cast());
        let length = (0..).take_while(|i| *text.add(*i) != 0).count();
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(text, length)))
    }
}

/// A token of `account` without any privilege, which says that it is `program`.
fn limited_token(account: Account, program: &str) -> Result<Handle> {
    const INTEGRITY: u32 = 0x20; // SE_GROUP_INTEGRITY: a level, not a group
    let own_name = sid_from(&sid_of(program)?)?;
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
    let (user, groups) =
        (token_information(&full, TokenUser)?, token_information(&full, TokenGroups)?);
    let mut token = null_mut();
    // Only an administrator who starts MBL has this group, not LocalService.
    let mut administrators = [0u64; 9]; // SECURITY_MAX_SID_SIZE is 68 bytes
    let mut bytes = size_of_val(&administrators) as u32;
    // SAFETY: the buffer is as large as said and aligned for a SID.
    ok(unsafe {
        CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            null_mut(),
            administrators.as_mut_ptr().cast(),
            &raw mut bytes,
        )
    })?;
    let plain = |sid: PSID| SID_AND_ATTRIBUTES { Sid: sid, Attributes: 0 };
    let without = [plain(administrators.as_mut_ptr().cast())];
    let mut names = vec![plain(own_name.0)];
    // SAFETY: Windows filled the buffers with a TOKEN_USER and a TOKEN_GROUPS: a count and that
    // many entries. Their SIDs lie in the same buffers, which live until the token is made.
    unsafe {
        names.push(plain((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid));
        let list = groups.as_ptr().cast::<TOKEN_GROUPS>();
        let first: *const SID_AND_ATTRIBUTES = (&raw const (*list).Groups).cast();
        let groups = std::slice::from_raw_parts(first, (*list).GroupCount as usize);
        names.extend(
            groups
                .iter()
                .filter(|g| g.Attributes & INTEGRITY == 0)
                .filter(|g| IsWellKnownSid(g.Sid, WinBuiltinAdministratorsSid) == 0)
                .map(|g| plain(g.Sid)),
        );
    }
    // SAFETY: Windows filled the buffer with a TOKEN_PRIVILEGES: a count and that many entries.
    // They are named one by one, as DISABLE_MAX_PRIVILEGE would leave SeChangeNotifyPrivilege.
    ok(unsafe {
        let list = privileges.as_ptr().cast::<TOKEN_PRIVILEGES>();
        let entries: *const LUID_AND_ATTRIBUTES = (&raw const (*list).Privileges).cast();
        CreateRestrictedToken(
            full.0,
            0,
            without.len() as u32,
            without.as_ptr(),
            (*list).PrivilegeCount,
            entries,
            names.len() as u32,
            names.as_ptr(),
            &raw mut token,
        )
    })?;
    let token = Handle(token);
    if account == Account::Own {
        // An administrator's list names the group taken away above and not the account. Windows
        // could not start the program, which would be shut out of what it makes itself.
        // SAFETY: the buffer still holds the TOKEN_USER that Windows filled it with.
        let me = sid_text(unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid })?;
        set_default_access(&token, &format!("D:(A;;GA;;;{me})(A;;GA;;;SY)"))?;
    }
    Ok(token)
}

/// Sets who may use what the token's programs make without saying who may.
fn set_default_access(token: &Handle, sddl: &str) -> Result<()> {
    with_access_list(sddl, |list| {
        let default = TOKEN_DEFAULT_DACL { DefaultDacl: list };
        // SAFETY: the structure and its list live until the call returns; Windows copies them.
        ok(unsafe {
            SetTokenInformation(
                token.0,
                TokenDefaultDacl,
                (&raw const default).cast(),
                size_of_val(&default) as u32,
            )
        })
    })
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

/// Runs `command` for `program`, one of `PROGRAMS`, as `account` with MBL's input, output and
/// environment, waits for it and gives its exit code. It ends when MBL's part does, however that
/// ends.
pub fn run(account: Account, program: &str, command: &[OsString]) -> Result<u32> {
    let executable = command.first().ok_or_else(|| Error::from(ErrorKind::InvalidInput))?;
    let token = limited_token(account, program)?;
    let mut line = Vec::new();
    for argument in command {
        if !line.is_empty() {
            line.push(u16::from(b' '));
        }
        quoted(argument, &mut line);
    }
    line.push(0);
    let executable = wide(executable);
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
            executable.as_ptr(),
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

/// Gives `use_it` the access list that `sddl`, Windows' text form, describes.
fn with_access_list(sddl: &str, use_it: impl FnOnce(*mut ACL) -> Result<()>) -> Result<()> {
    let sddl = wide(sddl);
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
        use_it(list)
    }
}

/// Sets a file's or folder's access list from Windows' text form. `protected`: nothing is
/// inherited from the folder it is in; otherwise all of that is.
pub(crate) fn set_access(path: &Path, sddl: &str, protected: bool) -> Result<()> {
    let name = wide(path);
    let inherit = if protected {
        PROTECTED_DACL_SECURITY_INFORMATION
    } else {
        UNPROTECTED_DACL_SECURITY_INFORMATION
    };
    with_access_list(sddl, |list| {
        // SAFETY: the name ends with 0, and the list lives until the call returns.
        code(unsafe {
            SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | inherit,
                null_mut(),
                null_mut(),
                list,
                null(),
            )
        })
    })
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
        let account = sid_from(sid)?;
        let mut entry: EXPLICIT_ACCESS_W = std::mem::zeroed();
        entry.grfAccessPermissions = EVERYTHING;
        entry.grfAccessMode = DENY_ACCESS;
        entry.grfInheritance = inheritance;
        entry.Trustee =
            TRUSTEE_W { TrusteeForm: TRUSTEE_IS_SID, ptstrName: account.0.cast(), ..entry.Trustee };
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

/// Makes `folder` the only one in its data folder that the program it is named after can use when
/// `run` starts it: it may read and run what is there and change only `writable`, a folder in it.
/// Other accounts than LocalSystem and administrators no longer get at `folder`, nor do MBL's
/// other programs. What those may do elsewhere is not changed, as they can be running.
pub fn confine(folder: &Path, writable: &Path) -> Result<()> {
    confine_to(folder, writable, LOCAL_SERVICE)
}

pub(crate) fn confine_to(folder: &Path, writable: &Path, account: &str) -> Result<()> {
    const OBJECT_INHERIT: u32 = 1;
    const CONTAINER_INHERIT: u32 = 2;
    const NO_PROPAGATE: u32 = 4;
    const INHERIT_ONLY: u32 = 8;

    let data = folder.parent().ok_or_else(|| Error::from(ErrorKind::InvalidInput))?;
    if folder.symlink_metadata()?.file_type().is_symlink() {
        return Err(Error::other("the folder is a link to another place"));
    }
    let program = folder.file_name().and_then(OsStr::to_str).unwrap_or_default();
    let sid = &sid_of(program)?;
    // The list replaces the one that is there, with what the others' own starts denied them.
    let mut others = String::new();
    for other in PROGRAMS.iter().filter(|other| **other != program) {
        others.push_str(&format!("(D;OICI;FA;;;{})", sid_of(other)?));
    }
    let list = |rights: u32| {
        format!("D:P{others}(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x{rights:x};;;{account})")
    };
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
pub(crate) fn reset_inside(folder: &Path) -> Result<()> {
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
pub(crate) mod tests {
    use windows_sys::Win32::Security::{ACCESS_ALLOWED_ACE, GetAce};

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

    pub(crate) fn me() -> String {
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
    fn each_program_gets_at_its_own_folder_only() {
        let me = me();
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let (youtube, searxng) = (data.join("youtube"), data.join("searxng"));
        let cache = data.join("cache").join("deep");
        for dir in [&youtube.join("tmp"), &searxng.join("tmp"), &cache] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let settings = root.path().join("mbl.toml");
        let (cookies, engine) = (youtube.join("cookies.txt"), searxng.join("program.txt"));
        for file in [&cookies, &engine, &data.join("mbl.db"), &cache.join("picture"), &settings] {
            std::fs::write(file, "contents").unwrap();
        }
        // As the installer of the service did.
        set_access(&cookies, "D:(A;;0x1301bf;;;BU)", false).unwrap();

        let confine = |folder: &Path| confine_to(folder, &folder.join("tmp"), &me).unwrap();
        let system = format!(r"{}\System32", std::env::var("SystemRoot").unwrap());
        let run = |program: &str, tool: &str, arguments: &[&OsStr]| {
            let mut command = vec![OsString::from(format!(r"{system}\{tool}"))];
            command.extend(arguments.iter().map(OsString::from));
            super::run(Account::Own, program, &command).unwrap() == 0
        };
        let reads = |program: &str, file: &Path| {
            run(program, "findstr.exe", &["contents".as_ref(), file.as_os_str()])
        };
        let writes = |program: &str, from: &Path, to: &Path| {
            let copy = ["/c".as_ref(), "copy".as_ref(), "/y".as_ref()];
            run(program, "cmd.exe", &[&copy[..], &[from.as_os_str(), to.as_os_str()]].concat())
        };

        let mut wrong = Vec::new();
        // The other one starts while the first runs, and then the first starts again.
        confine(&youtube);
        for (round, folder) in [&searxng, &youtube, &searxng].into_iter().enumerate() {
            confine(folder);
            std::fs::write(data.join("mbl.db-wal"), "contents").unwrap();
            for (program, own, other) in
                [("youtube", &cookies, &engine), ("searxng", &engine, &cookies)]
            {
                let tmp = own.with_file_name("tmp").join(format!("{round}.txt"));
                let new = own.with_file_name("new.txt");
                for (what, is, expected) in [
                    ("read its own", reads(program, own), true),
                    ("write in its tmp", writes(program, own, &tmp), true),
                    ("change its program", writes(program, own, &new), false),
                    ("read the other's", reads(program, other), false),
                    ("read the database", reads(program, &data.join("mbl.db")), false),
                    ("read a file made later", reads(program, &data.join("mbl.db-wal")), false),
                    ("read the cache", reads(program, &cache.join("picture")), false),
                    ("read the settings", reads(program, &settings), false),
                ] {
                    if is != expected {
                        wrong.push(format!("round {round}: {program} {what}: {is}"));
                    }
                }
            }
        }

        // Open again, so that the folders can be removed.
        let all = format!("D:P(A;OICI;FA;;;{me})");
        for folder in [&youtube, &searxng] {
            set_access(folder, &all, true).unwrap();
            reset_inside(folder).unwrap();
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// An administrator's token gives what it makes to the group Administrators, which the program
    /// does not have. It must be the account's own, whoever runs this test.
    #[test]
    fn what_the_program_makes_is_its_own() {
        let token = limited_token(Account::Own, "youtube").unwrap();
        let buffer = token_information(&token, TokenDefaultDacl).unwrap();
        // SAFETY: Windows filled the buffer with a TOKEN_DEFAULT_DACL, whose list lies in the
        // buffer; each entry asked for is below the list's own count and of the one kind set.
        let names: Vec<String> = unsafe {
            let list = (*buffer.as_ptr().cast::<TOKEN_DEFAULT_DACL>()).DefaultDacl;
            (0..u32::from((*list).AceCount))
                .map(|index| {
                    let mut entry = null_mut();
                    ok(GetAce(list, index, &raw mut entry)).unwrap();
                    let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
                    sid_text((&raw mut (*entry).SidStart).cast()).unwrap()
                })
                .collect()
        };
        assert_eq!(names, [me(), "S-1-5-18".to_owned()]);
    }

    #[test]
    fn a_program_that_is_not_on_the_list_does_not_start() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("data").join("another");
        std::fs::create_dir_all(folder.join("tmp")).unwrap();
        assert!(confine(&folder, &folder.join("tmp")).is_err());
        assert!(run(Account::Own, "another", &["cmd.exe".into()]).is_err());
    }
}
