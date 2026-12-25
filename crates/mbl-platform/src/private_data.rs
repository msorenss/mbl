//! Windows: MBL's folder in ProgramData is for the service and administrators only.
//!
//! What is made in ProgramData can be read by every account on the computer, and up to MBL 3.0
//! `mbl-server service install` let them change it too. The folder holds the database, keys and
//! settings of a service that may do anything on the computer.
#![allow(unsafe_code)]

use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Security::Authorization::{
    ACCESS_MODE, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, REVOKE_ACCESS,
    SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetSecurityDescriptorControl,
    INHERITED_ACE, PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED, UNPROTECTED_DACL_SECURITY_INFORMATION,
};

use crate::limited::{LOCAL_SERVICE, Local, READ_AND_RUN, code, ok, set_access, sid_from, wide};

/// The group Users, as Windows writes it in access lists.
const USERS: &str = "S-1-5-32-545";

/// Takes the right to read and change MBL's folder from other accounts than LocalSystem and
/// administrators, also in what is there already. `data` is the data folder in `folder`.
///
/// MBL's own programs run as LocalService (`limited`) and may not pass through a folder they
/// cannot open, so that account may open these two; `limited::confine` says what more it may do.
/// Everyone may see `folder` itself and read `mbl.toml`, where the tray icon finds the port.
pub fn close(folder: &Path, data: &Path) -> Result<()> {
    close_to(folder, data, LOCAL_SERVICE, "(A;OICI;RC;;;OW)")
}

/// `more`: entries for the folder's list. In `close` it is what the owner of a file may do, which
/// without an entry is to change who may use it: an ordinary account can have made files here.
fn close_to(folder: &Path, data: &Path, programs: &str, more: &str) -> Result<()> {
    if data.parent() != Some(folder) {
        return Err(ErrorKind::InvalidInput.into());
    }
    for path in [folder, data] {
        if path.symlink_metadata()?.file_type().is_symlink() {
            return Err(Error::other("the folder is a link to another place"));
        }
    }
    let list = format!(
        "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA){more}\
         (A;;0x{READ_AND_RUN:x};;;BU)(A;;0x{READ_AND_RUN:x};;;{programs})"
    );
    set_access(folder, &list, true)?;
    forget_users(folder)?;
    // Beside the entries that shut the programs out of what is made in the data folder.
    change(data, programs, GRANT_ACCESS, READ_AND_RUN)?;
    let settings = folder.join("mbl.toml");
    if settings.is_file() {
        change(&settings, USERS, GRANT_ACCESS, READ_AND_RUN)?;
    }
    Ok(())
}

/// Removes the entries for Users that each file and folder in `folder` has of its own. Links are
/// not followed, and folders that inherit nothing (MBL's programs') are left as they are.
fn forget_users(folder: &Path) -> Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        // Files come and go while MBL runs.
        let list = match own_entries(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            other => other?,
        };
        if list.protected {
            continue;
        }
        if list.users {
            match change(&path, USERS, REVOKE_ACCESS, 0) {
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                other => other?,
            }
        }
        if kind.is_dir() {
            forget_users(&path)?;
        }
    }
    Ok(())
}

struct Entries {
    /// Inherits nothing from the folder it is in.
    protected: bool,
    /// Has an entry for Users that is not inherited.
    users: bool,
}

/// Gives `use_it` the access list of a file or folder and the descriptor it lies in.
fn with_list<T>(
    path: &Path,
    use_it: impl FnOnce(*mut ACL, PSECURITY_DESCRIPTOR) -> Result<T>,
) -> Result<T> {
    let name = wide(path);
    let (mut list, mut descriptor) = (null_mut::<ACL>(), null_mut());
    // SAFETY: the name ends with 0; the list is used before the descriptor it lies in is freed.
    unsafe {
        code(GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &raw mut list,
            null_mut(),
            &raw mut descriptor,
        ))?;
    }
    let _descriptor = Local(descriptor);
    use_it(list, descriptor)
}

fn own_entries(path: &Path) -> Result<Entries> {
    let account = sid_from(USERS)?;
    with_list(path, |list, descriptor| {
        let (mut control, mut revision) = (0, 0);
        // SAFETY: the descriptor and its list live while this runs; each entry asked for is below
        // the list's own count, and only kinds with the SID after an access mask are read.
        unsafe {
            ok(GetSecurityDescriptorControl(descriptor, &raw mut control, &raw mut revision))?;
            let mut users = false;
            let count = if list.is_null() { 0 } else { u32::from((*list).AceCount) };
            for index in 0..count {
                let mut entry = null_mut();
                ok(GetAce(list, index, &raw mut entry))?;
                let header = *entry.cast::<ACE_HEADER>();
                // 0 allows and 1 denies; both are a header, a mask and a SID.
                if header.AceType <= 1 && u32::from(header.AceFlags) & INHERITED_ACE == 0 {
                    let sid = entry.cast::<u8>().add(size_of::<ACE_HEADER>() + size_of::<u32>());
                    users |= EqualSid(sid.cast(), account.0) != 0;
                }
            }
            Ok(Entries { protected: control & SE_DACL_PROTECTED != 0, users })
        }
    })
}

/// Adds or removes entries for `sid` in one list and keeps the others. A new entry is for the
/// file or folder itself, not for what is in it.
fn change(path: &Path, sid: &str, mode: ACCESS_MODE, rights: u32) -> Result<()> {
    let name = wide(path);
    let account = sid_from(sid)?;
    with_list(path, |old, _| {
        // SAFETY: strings end with 0; the lists are used before the memory they lie in is freed.
        unsafe {
            let mut entry: EXPLICIT_ACCESS_W = std::mem::zeroed();
            entry.grfAccessPermissions = rights;
            entry.grfAccessMode = mode;
            entry.Trustee = TRUSTEE_W {
                TrusteeForm: TRUSTEE_IS_SID,
                ptstrName: account.0.cast(),
                ..entry.Trustee
            };
            let mut new = null_mut::<ACL>();
            code(SetEntriesInAclW(1, &raw const entry, old, &raw mut new))?;
            let _new = Local(new.cast());
            code(SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | UNPROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                new,
                null(),
            ))
        }
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::{OsStr, OsString};
    use std::process::Command;

    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW,
        ConvertStringSecurityDescriptorToSecurityDescriptorW,
    };
    use windows_sys::Win32::Security::SetFileSecurityW;

    use super::*;
    use crate::limited::tests::me;
    use crate::limited::{Account, confine_to, run};

    /// The access list in Windows' text form.
    fn list(path: &Path) -> String {
        with_list(path, |_, descriptor| {
            let mut text = null_mut();
            // SAFETY: the descriptor lives while this runs, and the text ends with 0.
            unsafe {
                ok(ConvertSecurityDescriptorToStringSecurityDescriptorW(
                    descriptor,
                    1,
                    DACL_SECURITY_INFORMATION,
                    &raw mut text,
                    null_mut(),
                ))?;
                let _text = Local(text.cast());
                let length = (0..).take_while(|&i| *text.add(i) != 0).count();
                Ok(String::from_utf16_lossy(std::slice::from_raw_parts(text, length)))
            }
        })
        .unwrap()
    }

    /// Sets one folder's list and leaves what is in the folder as it is.
    fn set_only(path: &Path, sddl: &str) {
        let (name, sddl) = (wide(path), wide(sddl));
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: strings end with 0, and the descriptor is used before it is freed.
        unsafe {
            ok(ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &raw mut descriptor,
                null_mut(),
            ))
            .unwrap();
            let _descriptor = Local(descriptor);
            ok(SetFileSecurityW(name.as_ptr(), DACL_SECURITY_INFORMATION, descriptor)).unwrap();
        }
    }

    /// The account of the test stands in for LocalService, as in `limited`, and for the
    /// administrator who installs MBL.
    #[test]
    fn an_older_installation_is_closed_and_the_programs_still_start() {
        let me = me();
        let root = tempfile::tempdir().unwrap();
        let (folder, outside) = (root.path().join("MBL"), root.path().join("outside"));
        let data = folder.join("data");
        let (youtube, cache) = (data.join("youtube"), data.join("cache").join("deep"));
        for dir in [&youtube.join("tmp"), &cache, &outside] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let (database, picture) = (data.join("mbl.db"), cache.join("picture"));
        let (settings, worker) = (folder.join("mbl.toml"), folder.join("worker.json"));
        let (program, other) = (youtube.join("program.txt"), outside.join("other"));
        let files = [&database, &picture, &settings, &worker, &program, &other];
        for file in files {
            std::fs::write(file, "contents").unwrap();
        }
        let system = format!(r"{}\System32", std::env::var("SystemRoot").unwrap());
        let link = data.join("link");
        let made = Command::new(format!(r"{system}\cmd.exe"))
            .args(["/c", "mklink", "/J"])
            .args([&link, &outside])
            .output()
            .unwrap();
        assert!(made.status.success());
        // As MBL 3.0 and older left it: the program's folder closed, the rest open to Users.
        let open = format!("D:P(A;OICI;FA;;;{me})(A;OICI;0x1301bf;;;BU)");
        set_access(root.path(), &open, true).unwrap();
        for path in [&folder, &data, &cache, &database, &picture, &worker, &other] {
            change(path, USERS, GRANT_ACCESS, 0x0013_01bf).unwrap();
        }
        confine_to(&youtube, &youtube.join("tmp"), &me).unwrap();
        let (confined, denied) = (list(&youtube), list(&other));

        // Twice, as an update does it again.
        for _ in 0..2 {
            close_to(&folder, &data, &me, &format!("(A;OICI;FA;;;{me})")).unwrap();
        }

        let mut wrong = Vec::new();
        for path in [&data, &cache, &database, &picture, &worker] {
            if list(path).contains(";;;BU)") {
                wrong.push(format!("Users in {}: {}", path.display(), list(path)));
            }
        }
        assert!(list(&folder).contains("(A;;0x1200a9;;;BU)"), "{}", list(&folder));
        assert!(list(&settings).contains(";;;BU)"), "the tray icon reads the port");
        assert_eq!(list(&youtube), confined, "the program's own list stays");
        assert_eq!(list(&other), denied, "links are not followed");
        std::fs::remove_dir(&link).unwrap();

        let reads = |file: &Path| {
            let findstr = OsString::from(format!(r"{system}\findstr.exe"));
            let command = [findstr, "contents".into(), OsStr::new(file).into()];
            run(Account::Own, "youtube", &command).unwrap() == 0
        };
        // Only what LocalService gets on the two folders is left for the program there: the
        // installing administrator's entry goes. Without the rest it could not start.
        confine_to(&youtube, &youtube.join("tmp"), &me).unwrap();
        for (what, dropped, starts) in [
            ("as closed", ";FA;;;", true),
            ("without the entry for the programs", ";0x1200a9;;;", false),
        ] {
            for path in [&data, &folder] {
                let list = list(path);
                let kept: Vec<&str> = list
                    .split_inclusive(')')
                    .filter(|e| {
                        !e.contains(dropped)
                            || e.starts_with("D:")
                            || e.contains("(D;")
                            || e.ends_with(";;;SY)")
                            || e.ends_with(";;;BA)")
                            || e.ends_with(";;;BU)")
                    })
                    .collect();
                set_only(path, &kept.concat());
            }
            for (file, expected) in
                [(&program, starts), (&database, false), (&picture, false), (&worker, false)]
            {
                if reads(file) != expected {
                    wrong.push(format!("{what}: reads {}: {}", file.display(), !expected));
                }
            }
        }

        // Open again, so that the folders can be removed.
        let all = format!("D:P(A;OICI;FA;;;{me})");
        set_only(&folder, &all);
        set_only(&data, &all);
        for path in [&folder, &youtube] {
            set_access(path, &all, true).unwrap();
            crate::limited::reset_inside(path).unwrap();
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_data_folder_somewhere_else_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("a").join("data");
        std::fs::create_dir_all(&data).unwrap();
        let before = list(root.path());
        assert!(close(root.path(), &data).is_err());
        assert_eq!(list(root.path()), before);
    }
}
