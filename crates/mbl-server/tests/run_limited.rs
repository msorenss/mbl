//! `mbl-server run-limited`, which the Windows service starts the programs it downloaded with. The
//! tests keep their own account, as only LocalSystem may use LocalService's.
#![cfg(windows)]
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn limited(arguments: &[&str]) -> Command {
    let system = format!(r"{}\System32", std::env::var("SystemRoot").unwrap());
    let mut command = Command::new(env!("CARGO_BIN_EXE_mbl-server"));
    command.args(["run-limited", "--own-account", "--program", "youtube", "--"]);
    command.arg(format!(r"{system}\{}", arguments[0])).args(&arguments[1..]);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

#[test]
fn input_output_and_the_exit_code_pass_through() {
    let mut child = limited(&["findstr.exe", "two words"]).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"one\r\ntwo words\r\n").unwrap();
    let out = child.wait_with_output().unwrap();
    // findstr reads two words in one argument as one word or the other.
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "two words", "{out:?}");
    let out = limited(&["cmd.exe", "/c", "exit 7"]).output().unwrap();
    assert_eq!(out.status.code(), Some(7), "{out:?}");
}

/// `whoami` cannot tell: it fails for a program without any privilege. What counts is that a
/// closed folder closes what is in it, also for a program that knows the file's whole path.
#[test]
fn a_closed_folder_closes_what_is_in_it() {
    let system = format!(r"{}\System32", std::env::var("SystemRoot").unwrap());
    let out = Command::new(format!(r"{system}\whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let me = text.trim().rsplit(',').next().unwrap().trim_matches('"').to_owned();
    let root = tempfile::tempdir().unwrap();
    let closed = root.path().join("closed");
    std::fs::create_dir(&closed).unwrap();
    let file = closed.join("file.txt");
    std::fs::write(&file, "contents").unwrap();
    let find = || {
        limited(&["findstr.exe", "contents", file.to_str().unwrap()])
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(find());
    let denied = Command::new(format!(r"{system}\icacls.exe"))
        .arg(&closed)
        .args(["/deny", &format!("*{me}:(X)")])
        .output()
        .unwrap();
    assert!(denied.status.success(), "{denied:?}");
    // This test has the privilege to pass through closed folders; the program must not.
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "contents");
    assert!(!find());
}

#[test]
fn it_says_why_it_could_not_start() {
    let out = limited(&["no-such-program.exe"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(text.contains("could not be started with limited rights"), "{text}");
}

fn first_line(child: &mut Child) -> String {
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    line
}

#[test]
fn the_program_ends_when_mbls_part_is_killed() {
    // PowerShell tells its process id and then waits for longer than the test does.
    let script = "[Console]::Out.WriteLine($PID); Start-Sleep 120";
    let mut child =
        limited(&[r"WindowsPowerShell\v1.0\powershell.exe", "-NoProfile", "-Command", script])
            .spawn()
            .unwrap();
    let line = first_line(&mut child);
    let id: u32 = line.trim().parse().unwrap_or_else(|_| panic!("{line:?}"));
    assert_ne!(id, child.id());
    child.kill().unwrap();
    child.wait().unwrap();
    let running = || {
        let system = format!(r"{}\System32\tasklist.exe", std::env::var("SystemRoot").unwrap());
        let filter = format!("PID eq {id}");
        let out = Command::new(system).args(["/fi", &filter, "/fo", "csv", "/nh"]).output();
        String::from_utf8_lossy(&out.unwrap().stdout).contains(&format!("\"{id}\""))
    };
    let since = Instant::now();
    while running() {
        assert!(since.elapsed() < Duration::from_secs(10), "the program still runs");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The whole way, as the installed service goes it. LocalSystem has to run this, for example
/// from a scheduled task: `run_limited.exe --ignored as_the_service`.
#[test]
#[ignore = "only for LocalSystem"]
fn as_the_service() {
    assert!(mbl_platform::limited::is_local_system(), "this is not LocalSystem");
    // Where the service keeps its data. LocalSystem's own temporary folder is closed to others.
    let root = tempfile::tempdir_in(std::env::var("ProgramData").unwrap()).unwrap();
    let data = root.path().join("data");
    let folder = data.join("youtube");
    for program in ["youtube", "searxng"] {
        std::fs::create_dir_all(data.join(program).join("tmp").join("1")).unwrap();
    }
    std::fs::create_dir_all(data.join("backups")).unwrap();
    for file in ["mbl.db", r"backups\old.db", r"youtube\program.txt", r"searxng\program.txt"] {
        std::fs::write(data.join(file), "contents").unwrap();
    }
    // What `mbl-server service install` does.
    let grant = Command::new("icacls.exe")
        .arg(root.path())
        .args(["/grant", "*S-1-5-32-545:(OI)(CI)M", "/T", "/C", "/Q"])
        .output()
        .unwrap();
    assert!(grant.status.success());
    // YouTube runs when SearXNG starts, and then starts again itself.
    for program in ["youtube", "searxng", "youtube"] {
        let folder = data.join(program);
        mbl_platform::limited::confine(&folder, &folder.join("tmp").join("1")).unwrap();
    }

    let system = format!(r"{}\System32", std::env::var("SystemRoot").unwrap());
    let run_as = |program: &str, arguments: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_mbl-server"))
            .args(["run-limited", "--program", program, "--"])
            .arg(format!(r"{system}\{}", arguments[0]))
            .args(&arguments[1..])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (out.status.success(), format!("{out:?}"))
    };
    let run = |arguments: &[&str]| run_as("youtube", arguments);
    let (started, said) = run(&["cmd.exe", "/c", "exit 0"]);
    assert!(started, "{said}");
    let reads = |file: &str| run(&["findstr.exe", "contents", data.join(file).to_str().unwrap()]).0;
    let program = data.join(r"youtube\program.txt");
    let (read, said) = run(&["findstr.exe", "contents", program.to_str().unwrap()]);
    assert!(read, "{said}");
    assert!(!reads("mbl.db"));
    assert!(!reads(r"searxng\program.txt"));
    let searxng = |file: &str| {
        run_as("searxng", &["findstr.exe", "contents", data.join(file).to_str().unwrap()]).0
    };
    assert!(searxng(r"searxng\program.txt"));
    assert!(!searxng(r"youtube\program.txt"));
    assert!(!searxng("mbl.db"));
    assert!(!reads(r"backups\old.db"));
    let writes = |file: &str| {
        let from = folder.join("program.txt");
        let to = data.join(file);
        run(&["cmd.exe", "/c", "copy", from.to_str().unwrap(), to.to_str().unwrap()]);
        to.exists()
    };
    assert!(writes(r"youtube\tmp\1\new.txt"));
    // Who made the file is who the program ran as: LocalService.
    let made = data.join(r"youtube\tmp\1\new.txt");
    let script = format!(
        "(Get-Acl -LiteralPath '{}').GetOwner([Security.Principal.SecurityIdentifier]).Value",
        made.display()
    );
    let owner = Command::new(format!(r"{system}\WindowsPowerShell\v1.0\powershell.exe"))
        .args(["-NoProfile", "-Command", &script])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&owner.stdout).trim(), "S-1-5-19", "{owner:?}");
    assert!(!writes(r"youtube\new.txt"));
}
