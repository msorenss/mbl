//! Whether the server answers, read from its public `/api/v1/system/info`.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// What the tray icon shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Not asked yet.
    Checking,
    /// The server answered with its version.
    Running { version: String },
    /// Nothing answered, or not with MBL's info.
    NotAnswering,
    /// An `https://` address: the tray does not check those, it only opens them.
    Unknown,
}

impl State {
    pub fn is_down(&self) -> bool {
        matches!(self, State::NotAnswering)
    }

    /// One line for the tooltip and the menu.
    pub fn label(&self) -> String {
        match self {
            State::Checking => "Checking the server…".to_owned(),
            State::Running { version } if version.is_empty() => "Server running".to_owned(),
            State::Running { version } => format!("Server running · {version}"),
            State::NotAnswering => "Server not answering".to_owned(),
            State::Unknown => "Server status unknown".to_owned(),
        }
    }
}

const TIMEOUT: Duration = Duration::from_secs(3);
const MAX_ANSWER: u64 = 64 * 1024;

/// Asks the server once. Only plain `http://` addresses are checked.
pub fn check(base: &str) -> State {
    let Some(authority) = base.strip_prefix("http://").or_else(|| base.strip_prefix("HTTP://"))
    else {
        return State::Unknown;
    };
    let authority = authority.split('/').next().unwrap_or_default();
    let with_port =
        if has_port(authority) { authority.to_owned() } else { format!("{authority}:80") };
    match fetch(&with_port, authority) {
        Some(answer) => read_answer(&answer),
        None => State::NotAnswering,
    }
}

fn has_port(authority: &str) -> bool {
    match authority.rsplit_once(':') {
        Some((host, port)) => {
            !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
                && (!host.contains(':') || host.ends_with(']'))
        }
        None => false,
    }
}

fn fetch(addr: &str, host: &str) -> Option<Vec<u8>> {
    let socket = addr.to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket, TIMEOUT).ok()?;
    stream.set_read_timeout(Some(TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(TIMEOUT)).ok()?;
    let request = format!(
        "GET /api/v1/system/info HTTP/1.0\r\nHost: {host}\r\nUser-Agent: mbl-tray\r\nAccept: application/json\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut answer = Vec::new();
    stream.take(MAX_ANSWER).read_to_end(&mut answer).ok()?;
    Some(answer)
}

/// Reads a raw HTTP answer: status 200 and a JSON body named MBL.
pub fn read_answer(answer: &[u8]) -> State {
    let text = String::from_utf8_lossy(answer);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return State::NotAnswering;
    };
    let status_ok = head.lines().next().is_some_and(|line| line.split(' ').nth(1) == Some("200"));
    if !status_ok {
        return State::NotAnswering;
    }
    let Ok(info) = serde_json::from_str::<serde_json::Value>(body.trim()) else {
        return State::NotAnswering;
    };
    if info.get("name").and_then(|n| n.as_str()) != Some("MBL") {
        return State::NotAnswering;
    }
    let version = info
        .get("version")
        .and_then(|v| v.as_str())
        .filter(|v| {
            v.len() <= 32 && v.chars().all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c))
        })
        .unwrap_or_default()
        .to_owned();
    State::Running { version }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_strictly() {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"name\":\"MBL\",\"version\":\"2.1.0\"}";
        assert_eq!(read_answer(ok), State::Running { version: "2.1.0".into() });
        let other = b"HTTP/1.1 200 OK\r\n\r\n{\"name\":\"Jellyfin\"}";
        assert_eq!(read_answer(other), State::NotAnswering);
        let error = b"HTTP/1.1 502 Bad Gateway\r\n\r\n{\"name\":\"MBL\"}";
        assert_eq!(read_answer(error), State::NotAnswering);
        let odd_version = b"HTTP/1.1 200 OK\r\n\r\n{\"name\":\"MBL\",\"version\":\"<b>x</b>\"}";
        assert_eq!(read_answer(odd_version), State::Running { version: String::new() });
        assert_eq!(read_answer(b"garbage"), State::NotAnswering);
    }

    #[test]
    fn https_is_not_checked_and_a_closed_port_is_down() {
        assert_eq!(check("https://example.org"), State::Unknown);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        assert_eq!(check(&format!("http://127.0.0.1:{port}")), State::NotAnswering);
    }

    #[test]
    fn a_running_server_is_seen() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let n = conn.read(&mut buf).unwrap();
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            conn.write_all(b"HTTP/1.1 200 OK\r\n\r\n{\"name\":\"MBL\",\"version\":\"2.1.0\"}")
                .unwrap();
            request
        });
        let state = check(&format!("http://127.0.0.1:{port}"));
        let request = server.join().unwrap();
        assert!(request.starts_with("GET /api/v1/system/info HTTP/1.0\r\n"));
        assert_eq!(state, State::Running { version: "2.1.0".into() });
    }

    #[test]
    fn ports_are_recognised() {
        assert!(has_port("127.0.0.1:8420"));
        assert!(has_port("[::1]:8420"));
        assert!(!has_port("mbl.local"));
        assert!(!has_port("[::1]"));
    }
}
