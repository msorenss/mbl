//! What a server may do with the node besides reading files: add it while it waits, and after
//! that look at and choose its folders.
//!
//! A node that no server knows waits for an hour after it was started. In that time an MBL
//! server on the local network finds it and can invite it; the node then pairs with that server
//! like `mbl-node pair`. Everything after that is signed with the key from the pairing.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_core::folders::list_dirs;
use mbl_core::{NODE_QUESTION, NodeCommand, NodeInvitation, NodeSubtitles, PartId};
use mbl_stream::subtitles::{
    SubtitleFormat, SubtitleSource, cached_vtt_path, extract_embedded_vtt,
    extract_or_convert_subtitle,
};
use serde_json::json;
use tokio::sync::{Mutex as Turn, Notify};
use tracing::{info, warn};

use crate::{FileServer, NodeConfigFile, host_name, pair};

const OPEN: Duration = Duration::from_secs(3600);

#[derive(Clone)]
pub(crate) struct Door(Arc<Inner>);

struct Inner {
    config_path: PathBuf,
    address: SocketAddr,
    shared: FileServer,
    ffmpeg: PathBuf,
    open_until: Mutex<Option<Instant>>,
    /// One change of the configuration at a time.
    turn: Turn<()>,
    changed: Notify,
}

impl Door {
    pub fn new(
        config_path: &Path,
        address: SocketAddr,
        shared: FileServer,
        ffmpeg: PathBuf,
    ) -> Self {
        Self(Arc::new(Inner {
            config_path: config_path.to_owned(),
            address,
            shared,
            ffmpeg,
            open_until: Mutex::new(None),
            turn: Turn::new(()),
            changed: Notify::new(),
        }))
    }

    pub fn port(&self) -> u16 {
        self.0.address.port()
    }

    /// Waits for a server for an hour. Does not start a new hour while one runs or has run.
    pub fn open(&self) {
        let mut until = self.0.open_until.lock().unwrap_or_else(|e| e.into_inner());
        if until.is_none() {
            *until = Some(Instant::now() + OPEN);
            info!(
                port = self.port(),
                "waiting for an hour to be added: in MBL, open Administration, Hardware & transcoding, Workers & nodes, and choose Add computer"
            );
        }
    }

    pub fn close(&self) {
        *self.0.open_until.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn is_open(&self) -> bool {
        self.0
            .open_until
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|until| Instant::now() < until)
    }

    /// Resolves when the configuration was changed through the door.
    pub async fn changed(&self) {
        self.0.changed.notified().await;
    }

    pub fn router(&self) -> Router {
        Router::new()
            .route("/", get(page))
            .route("/pair", post(invited))
            .route("/command", post(command))
            .with_state(self.clone())
    }

    /// Answers servers that look for waiting nodes.
    pub async fn answer_searches(self) {
        let socket = match tokio::net::UdpSocket::bind(self.0.address).await {
            Ok(socket) => socket,
            Err(error) => {
                warn!(%error, "MBL cannot find this node by itself; add it by its address");
                return;
            }
        };
        let mut question = [0u8; 128];
        loop {
            let Ok((size, from)) = socket.recv_from(&mut question).await else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };
            if question.get(..size) == Some(NODE_QUESTION) && at_home(from.ip()) && self.is_open() {
                let answer = json!({
                    "name": host_name(),
                    "version": env!("CARGO_PKG_VERSION"),
                    "port": self.port(),
                });
                let _ = socket.send_to(answer.to_string().as_bytes(), from).await;
            }
        }
    }
}

/// On this computer, the local network or a tailnet.
fn at_home(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            ip.is_private() || ip.is_loopback() || ip.is_link_local() || a == 100 && b & 0xc0 == 64
        }
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

fn refuse(status: StatusCode, why: impl std::fmt::Display) -> Response {
    (status, Json(json!({ "error": why.to_string() }))).into_response()
}

async fn page(State(door): State<Door>) -> Html<String> {
    let text = if door.is_open() {
        "This computer is ready to share folders with MBL. In MBL, open <b>Administration → Hardware &amp; transcoding → Workers &amp; nodes</b> and choose <b>Add computer</b>."
    } else if door.0.shared.read().unwrap_or_else(|e| e.into_inner()).is_some() {
        "This computer belongs to an MBL server. Choose its folders in MBL under <b>Administration → Hardware &amp; transcoding → Workers &amp; nodes</b>."
    } else {
        "This computer is not added to an MBL server, and has stopped waiting for one. Restart it and add it in MBL within an hour."
    };
    Html(format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>MBL storage node</title><body style=\"font:18px/1.5 system-ui;max-width:34rem;margin:3rem auto;padding:0 1rem\"><h1>MBL storage node</h1><p>{text}</p>"
    ))
}

/// A server invites the node. The address it used is the one it can reach the node at.
async fn invited(
    State(door): State<Door>,
    ConnectInfo(from): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(invitation): Json<NodeInvitation>,
) -> Response {
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    // Not from a web page that made its own name point here.
    if !at_home(from.ip()) || host.parse::<SocketAddr>().is_err() {
        return refuse(
            StatusCode::FORBIDDEN,
            "only an MBL server on the local network can add this node",
        );
    }
    let _turn = door.0.turn.lock().await;
    if !door.is_open() {
        return refuse(
            StatusCode::CONFLICT,
            "This node belongs to a server already, or was started more than an hour ago. Restart it to add it.",
        );
    }
    let server = SocketAddr::new(from.ip().to_canonical(), invitation.server_port);
    let paired = pair(
        &door.0.config_path,
        &format!("http://{server}"),
        invitation.pairing_code,
        Some(&format!("http://{host}")),
        None,
        Some(door.0.address.to_string()),
    )
    .await;
    match paired {
        Ok(config) => {
            info!(server = %config.server_url, "added to an MBL server");
            door.close();
            door.0.changed.notify_one();
            Json(json!({ "nodeId": config.node_id })).into_response()
        }
        Err(error) => {
            warn!(error = %format!("{error:#}"), "could not be added");
            refuse(StatusCode::BAD_GATEWAY, format!("{error:#}"))
        }
    }
}

async fn command(State(door): State<Door>, headers: HeaderMap, body: Bytes) -> Response {
    let word = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let shared = door.0.shared.read().unwrap_or_else(|e| e.into_inner()).clone();
    let expires = word("x-mbl-expires").parse().unwrap_or(0);
    let Some(shared) = shared.filter(|s| {
        let now = mbl_core::time::now_ms();
        mbl_auth::verify_node_command(&s.secret, &body, expires, word("x-mbl-signature"), now)
    }) else {
        return refuse(StatusCode::FORBIDDEN, "not signed by this node's server");
    };
    let command = match serde_json::from_slice(&body) {
        Ok(command) => command,
        Err(error) => return refuse(StatusCode::BAD_REQUEST, error),
    };
    // Changes nothing, and can take minutes: the others do not wait for it.
    if let NodeCommand::Subtitles { library, path, tracks, styled, speech } = command {
        let film = tokio::task::spawn_blocking(move || {
            crate::confined_path(&shared.libraries, library, &path)
        });
        let Ok(Some(film)) = film.await else {
            return refuse(StatusCode::NOT_FOUND, "the film is not shared");
        };
        return subtitles(&door.0.ffmpeg, &film, &tracks, styled, speech).await;
    }
    let _turn = door.0.turn.lock().await;
    let path = door.0.config_path.clone();
    if let NodeCommand::Transcode { pairing_code } = command {
        return match transcode(&path, pairing_code, &door.0.ffmpeg).await {
            Ok(worker_id) => {
                door.0.changed.notify_one();
                Json(json!({ "workerId": worker_id })).into_response()
            }
            Err(error) => refuse(StatusCode::UNPROCESSABLE_ENTITY, format!("{error:#}")),
        };
    }
    let done = tokio::task::spawn_blocking(move || obey(&path, command)).await;
    match done {
        Ok(Ok((answer, changed))) => {
            if changed {
                door.0.changed.notify_one();
            }
            Json(answer).into_response()
        }
        Ok(Err(error)) => refuse(StatusCode::UNPROCESSABLE_ENTITY, format!("{error:#}")),
        Err(error) => refuse(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

/// Reads the film once, from the disk. When the server hangs up, FFmpeg stops.
async fn subtitles(
    ffmpeg: &Path,
    film: &Path,
    tracks: &[u32],
    styled: Option<String>,
    speech: bool,
) -> Response {
    let works = tokio::process::Command::new(ffmpeg)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
    if !works.is_ok_and(|status| status.success()) {
        return refuse(StatusCode::NOT_IMPLEMENTED, "this computer has no FFmpeg");
    }
    let began = Instant::now();
    info!(tracks = tracks.len(), speech, "taking the subtitles out of a film");
    match take_out(ffmpeg, film, tracks, styled, speech).await {
        Ok(found) => {
            info!(seconds = began.elapsed().as_secs(), "the subtitles are ready");
            Json(found).into_response()
        }
        Err(error) => {
            warn!(error = %format!("{error:#}"), "cannot take out the subtitles");
            refuse(StatusCode::UNPROCESSABLE_ENTITY, format!("{error:#}"))
        }
    }
}

async fn take_out(
    ffmpeg: &Path,
    film: &Path,
    tracks: &[u32],
    styled: Option<String>,
    speech: bool,
) -> anyhow::Result<NodeSubtitles> {
    let folder = tempfile::tempdir()?;
    // Everything in this folder is about one film.
    let part = PartId(0);
    let mut found = NodeSubtitles::default();
    if let Some(codec) = styled {
        for &track in tracks {
            let (media_path, codec) = (film.to_owned(), codec.clone());
            let source = SubtitleSource::Embedded { media_path, stream_index: track, codec };
            let format = SubtitleFormat::Ass;
            let text =
                extract_or_convert_subtitle(folder.path(), ffmpeg, part, track, &source, format)
                    .await?;
            found.tracks.push((track, tokio::fs::read_to_string(text).await?));
        }
        return Ok(found);
    }
    let mut detector = mbl_analysis::subsync::SpeechDetector::new();
    let mut feed = |chunk: &[u8]| detector.feed(chunk);
    let audio: Option<&mut mbl_stream::subtitles::AudioSink<'_>> =
        if speech { Some(&mut feed) } else { None };
    extract_embedded_vtt(folder.path(), ffmpeg, part, film, tracks, audio).await?;
    for &track in tracks {
        let text = cached_vtt_path(folder.path(), part, track);
        found.tracks.push((track, tokio::fs::read_to_string(text).await?));
    }
    let heard = detector.finish();
    found.speech = (!heard.is_empty()).then(|| mbl_analysis::subsync::pack_speech(&heard));
    Ok(found)
}

/// Pairs as a transcode worker too, or stops being one.
async fn transcode(
    config_path: &Path,
    pairing_code: Option<String>,
    ffmpeg: &Path,
) -> anyhow::Result<Option<i64>> {
    let config = NodeConfigFile::load(config_path)?;
    let worker = match pairing_code {
        Some(code) => {
            let (server, name) = (config.server_url.clone(), config.name.clone());
            Some(mbl_worker::pair(server, code, Some(name), None, ffmpeg).await?)
        }
        None => None,
    };
    let id = worker.as_ref().map(|w| w.worker_id.0);
    // Read again: the test of the encoders takes a while.
    let mut config = NodeConfigFile::load(config_path)?;
    config.transcoding = worker;
    config.save(config_path)?;
    Ok(id)
}

/// The answer, and whether the configuration was changed.
fn obey(config_path: &Path, command: NodeCommand) -> anyhow::Result<(serde_json::Value, bool)> {
    if let NodeCommand::Browse { path } = &command {
        return Ok((serde_json::to_value(list_dirs(path.as_deref(), None)?)?, false));
    }
    let mut config = NodeConfigFile::load(config_path)?;
    let answer = match command {
        NodeCommand::Share { name, kind, path } => {
            json!({ "id": config.add_library(&name, kind, Path::new(&path))? })
        }
        NodeCommand::Unshare { id } => {
            anyhow::ensure!(config.remove_library(id), "the folder is not shared");
            json!({})
        }
        NodeCommand::Browse { .. }
        | NodeCommand::Transcode { .. }
        | NodeCommand::Subtitles { .. } => json!({}),
    };
    config.save(config_path)?;
    Ok((answer, true))
}

#[cfg(test)]
mod tests {
    #[test]
    fn home_is_the_local_network_and_the_tailnet() {
        for ip in ["127.0.0.1", "192.168.1.9", "100.101.1.1", "::ffff:10.0.0.1", "::1", "fd00::1"] {
            assert!(super::at_home(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "100.10.0.1", "2001:db8::1", "::ffff:8.8.8.8"] {
            assert!(!super::at_home(ip.parse().unwrap()), "{ip}");
        }
    }
}
