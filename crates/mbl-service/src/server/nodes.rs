//! Remote Library Node service (M8.10, M8.11).
//! Handles pairing codes, node registration, delta catalog sync, and smart handover.

use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use mbl_db::repo::nodes;

use mbl_auth::hash_token;
use mbl_core::folders::DirListing;
use mbl_core::{
    Actor, Error, FoundNode, LibraryId, LibraryKind, NODE_PORT, NODE_QUESTION,
    NodeCatalogSyncRequest, NodeCatalogSyncResponse, NodeCommand, NodeFileRef,
    NodeHandoverResponse, NodeId, NodeInvitation, NodePairRequest, NodePairResponse,
    NodeProbeUpload, NodeProbeUploadResponse, NodeSubtitles, Result, WorkerId, node_library_root,
    parse_node_path, time::now_ms,
};
use mbl_db::Db;
use mbl_db::repo::libraries::LibrariesRepo;
use mbl_db::repo::nodes::{RemoteNodeLibraryRow, RemoteNodeRow};
use mbl_scanner::{RemoteFile, Scanner};

/// Files the server asks a node to probe per sync round. Each round lists every folder again.
const PROBE_BATCH: usize = 1000;
/// Probed files accepted per upload.
pub const MAX_PROBE_UPLOAD: usize = 100;
/// How long the server waits for a node to answer at all.
const ANSWER_TIME: Duration = Duration::from_secs(5);
/// A node that has not reported in for this long is off. Nodes sync every 5 minutes.
const SILENT_MS: i64 = 15 * 60 * 1000;
/// How long waiting nodes have to answer a search.
const SEARCH_TIME: Duration = Duration::from_millis(1500);
/// Subtitle files and covers fetched from a node.
const MAX_SMALL_FILE: u64 = 20 * 1024 * 1024;
/// A music file or photo fetched from a node for the picture in it.
const MAX_PICTURE_SOURCE: u64 = 300 * 1024 * 1024;
/// Files per node library listing.
pub const MAX_LIBRARY_FILES: usize = 250_000;

#[derive(Clone)]
pub struct RemoteNodeService {
    db: Arc<Db>,
    scanner: Option<Scanner>,
    /// Held while a folder gets its library: the node can report a new folder before the server
    /// has noted where an administrator wants it.
    placing: Arc<tokio::sync::Mutex<()>>,
    /// Folders removed here that the node may still name: it goes on with the list it began
    /// with until every file in it is read. A node uses a folder's number again only after it
    /// was paired anew.
    removed: Arc<std::sync::Mutex<HashSet<(NodeId, i64)>>>,
    /// Folders put in a library here that the node has not named yet. For the same reason, a list
    /// without them does not mean that they are gone.
    placed: Arc<std::sync::Mutex<HashSet<(NodeId, i64)>>>,
}

impl std::fmt::Debug for RemoteNodeService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteNodeService").finish_non_exhaustive()
    }
}

/// Signed URL for one file on a storage node, valid for `ttl_secs`.
pub async fn signed_node_file_url(db: &Db, node_path: &str, ttl_secs: i64) -> Result<String> {
    let (node_id, library, rel) = parse_node_path(node_path).ok_or(Error::NotFound)?;
    let node = nodes::get_node(db, node_id).await?.ok_or(Error::NotFound)?;
    let secret = nodes::node_stream_secret(db, node_id).await?.ok_or_else(|| {
        Error::Unavailable(format!(
            "storage node '{}' was paired with an older version; pair it again",
            node.name
        ))
    })?;
    let expires = now_ms() + ttl_secs * 1000;
    let sig = mbl_auth::sign_node_file(secret.as_bytes(), library, rel, expires);
    let mut url = reqwest::Url::parse(&node.base_url)
        .map_err(|_| Error::Unavailable("storage node has an invalid address".into()))?;
    url.path_segments_mut()
        .map_err(|()| Error::Unavailable("storage node has an invalid address".into()))?
        .pop_if_empty()
        .push("files")
        .push(&library.to_string())
        .extend(rel.split('/'));
    url.query_pairs_mut().append_pair("exp", &expires.to_string()).append_pair("sig", &sig);
    Ok(url.into())
}

/// The client for everything read from nodes. Redirects are not followed: a signed address is
/// meant for the node alone.
fn node_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(ANSWER_TIME)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default()
    })
}

/// Bits per second from a storage node to this server, measured on the file to be played. None
/// when the node does not answer or the file is too small to tell.
pub async fn measure_node_speed(url: &str) -> Option<u64> {
    const ENOUGH: usize = 8 << 20;
    const LONGEST: Duration = Duration::from_secs(2);
    let range = format!("bytes=0-{}", ENOUGH - 1);
    let request = node_client().get(url).header(reqwest::header::RANGE, range).send();
    let answer = tokio::time::timeout(ANSWER_TIME, request).await.ok()?.ok()?;
    let mut answer = answer.error_for_status().ok()?;
    // The clock starts with the first bytes: a disk that sleeps is not a slow network.
    tokio::time::timeout(ANSWER_TIME, answer.chunk()).await.ok()?.ok()??;
    let began = tokio::time::Instant::now();
    let mut read = 0;
    while read < ENOUGH {
        match tokio::time::timeout_at(began + LONGEST, answer.chunk()).await {
            Ok(Ok(Some(chunk))) => read += chunk.len(),
            Ok(Ok(None)) => break,
            Ok(Err(_)) => return None,
            Err(_) => return Some(read as u64 * 8_000 / LONGEST.as_millis() as u64),
        }
    }
    let took = began.elapsed().as_micros().max(1) as u64;
    (read >= 1 << 20).then(|| (read as u64).saturating_mul(8_000_000) / took)
}

async fn node_name(db: &Db, node_path: &str) -> String {
    match parse_node_path(node_path) {
        Some((id, ..)) => {
            nodes::get_node(db, id).await.ok().flatten().map(|n| n.name).unwrap_or_default()
        }
        None => String::new(),
    }
}

/// Asks the node for a file and tells in words why that failed. The address is left out of
/// errors and logs: its signature opens the file.
async fn request_node_file(
    db: &Db,
    node_path: &str,
    range: Option<&str>,
    head: bool,
) -> Result<reqwest::Response> {
    let url = signed_node_file_url(db, node_path, 3600).await?;
    let mut request = if head { node_client().head(&url) } else { node_client().get(&url) };
    if let Some(range) = range {
        request = request.header(reqwest::header::RANGE, range);
    }
    let answer = match request.send().await {
        Ok(answer) => answer,
        Err(error) => {
            let error = error.without_url();
            let name = node_name(db, node_path).await;
            tracing::warn!(node = %name, %error, "storage node does not answer");
            return Err(Error::Unavailable(format!(
                "The storage node '{name}' does not answer. Check that the computer is on and that mbl-node is running."
            )));
        }
    };
    let status = answer.status();
    if status.is_success() || status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        return Ok(answer);
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(Error::NotFound);
    }
    let name = node_name(db, node_path).await;
    tracing::warn!(node = %name, %status, "storage node refused a file");
    Err(Error::Unavailable(if status == reqwest::StatusCode::FORBIDDEN {
        format!(
            "The storage node '{name}' refused the file. Check that its clock is right, or pair it again."
        )
    } else {
        format!("The storage node '{name}' answered {status}.")
    }))
}

/// Whether the node can give the file now, before a player or FFmpeg starts on it.
pub async fn check_node_file(db: &Db, node_path: &str) -> Result<()> {
    match tokio::time::timeout(
        ANSWER_TIME * 2,
        request_node_file(db, node_path, Some("bytes=0-0"), true),
    )
    .await
    {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(Error::NotFound)) => {
            Err(Error::Unavailable("The file is no longer on the storage node.".into()))
        }
        Ok(Err(error)) => Err(error),
        Err(_) => Err(Error::Unavailable(format!(
            "The storage node '{}' does not answer. Check that the computer is on and that mbl-node is running.",
            node_name(db, node_path).await
        ))),
    }
}

/// Copies a node file to `to`, which appears only when the copy is whole.
async fn copy_node_file(db: &Db, node_path: &str, to: &Path, most: u64) -> Result<()> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    static COPY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let answer = request_node_file(db, node_path, None, false).await?;
    if answer.content_length().is_some_and(|n| n > most) {
        return Err(Error::Validation("the file on the storage node is too large".into()));
    }
    let number = COPY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let part = to.with_extension(format!("{number}.tmp"));
    if let Some(folder) = to.parent() {
        tokio::fs::create_dir_all(folder).await?;
    }
    let copy = async {
        let mut file = tokio::fs::File::create(&part).await?;
        let (mut stream, mut size) = (answer.bytes_stream(), 0u64);
        while let Some(bytes) = stream.next().await {
            let bytes = bytes.map_err(|e| Error::Unavailable(e.without_url().to_string()))?;
            size += bytes.len() as u64;
            if size > most {
                return Err(Error::Validation("the file on the storage node is too large".into()));
            }
            file.write_all(&bytes).await?;
        }
        file.flush().await?;
        drop(file);
        tokio::fs::rename(&part, to).await.map_err(Error::from)
    };
    let done = tokio::time::timeout(Duration::from_secs(120), copy)
        .await
        .unwrap_or_else(|_| Err(Error::Unavailable("the storage node is too slow".into())));
    if done.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
    }
    done
}

/// A subtitle file on a node, as a file in `folder`. A copy younger than an hour is used as it
/// is, an older one only when the node does not answer.
pub async fn local_subtitle(
    db: &Db,
    node_path: &str,
    folder: &Path,
    name: &str,
) -> Result<PathBuf> {
    let extension = node_path.rsplit('.').next().filter(|e| e.len() <= 4).unwrap_or("srt");
    let to = folder.join(format!("{name}.{extension}"));
    let age = tokio::fs::metadata(&to)
        .await
        .ok()
        .and_then(|m| m.modified().ok())
        .map(|t| t.elapsed().unwrap_or_default());
    if age.is_some_and(|age| age < Duration::from_secs(3600)) {
        return Ok(to);
    }
    match copy_node_file(db, node_path, &to, MAX_SMALL_FILE).await {
        Err(Error::Unavailable(_)) if age.is_some() => Ok(to),
        Err(error) => Err(error),
        Ok(()) => Ok(to),
    }
}

/// Sends a signed command to a node.
async fn send_command(
    db: &Db,
    id: NodeId,
    command: &NodeCommand,
) -> Result<reqwest::Result<reqwest::Response>> {
    let node = nodes::get_node(db, id).await?.ok_or(Error::NotFound)?;
    let secret = nodes::node_stream_secret(db, id).await?.ok_or(Error::NotFound)?;
    let body = serde_json::to_vec(command).map_err(Error::internal)?;
    let expires = now_ms() + 60_000;
    let signature = mbl_auth::sign_node_command(secret.as_bytes(), &body, expires);
    Ok(node_client()
        .post(format!("{}/command", node.base_url))
        .timeout(Duration::from_secs(match command {
            // Turning on transcoding tests the graphics card first.
            NodeCommand::Transcode { pairing_code: Some(_) } => 120,
            // Reads a whole film, perhaps a very large one on a slow disk.
            NodeCommand::Subtitles { .. } => 1800,
            _ => 15,
        }))
        .header("x-mbl-expires", expires)
        .header("x-mbl-signature", signature)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()
        .await)
}

/// Lets the node take `tracks` out of a film on its own disk, so that only the text goes over
/// the network. With `styled`, the codec, one track comes as ASS. `None` when the node cannot:
/// it is from before 3.6.4 or has no FFmpeg.
pub async fn node_subtitles(
    db: &Db,
    node_path: &str,
    tracks: Vec<u32>,
    styled: Option<String>,
    speech: bool,
) -> Result<Option<NodeSubtitles>> {
    let (id, library, path) = parse_node_path(node_path).ok_or(Error::NotFound)?;
    let command = NodeCommand::Subtitles { library, path: path.to_owned(), tracks, styled, speech };
    let answer = send_command(db, id, &command).await?;
    if let Ok(answer) = &answer
        && matches!(answer.status().as_u16(), 400 | 404 | 501)
    {
        return Ok(None);
    }
    serde_json::from_value(node_answer(answer).await?).map(Some).map_err(Error::internal)
}

/// A copy of a node's music file or photo, to read a picture from. Gone when dropped.
pub async fn picture_source(db: &Db, node_path: &str) -> Result<(tempfile::TempDir, PathBuf)> {
    let folder = tempfile::tempdir()?;
    let extension = node_path.rsplit('.').next().filter(|e| e.len() <= 5).unwrap_or("bin");
    let to = folder.path().join(format!("source.{extension}"));
    copy_node_file(db, node_path, &to, MAX_PICTURE_SOURCE).await?;
    Ok((folder, to))
}

/// Relay a node file to the client (Range, HEAD), so remote and LAN clients use one URL.
pub async fn relay_node_file(
    db: &Db,
    node_path: &str,
    range: Option<&str>,
    head: bool,
) -> Result<axum::response::Response> {
    use axum::http::{HeaderValue, header};
    let upstream = request_node_file(db, node_path, range, head).await?;
    let mut response = axum::response::Response::builder().status(
        axum::http::StatusCode::from_u16(upstream.status().as_u16()).map_err(Error::internal)?,
    );
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
        header::LAST_MODIFIED,
        header::ETAG,
    ] {
        if let Some(value) = upstream
            .headers()
            .get(name.as_str())
            .and_then(|v| HeaderValue::from_bytes(v.as_bytes()).ok())
        {
            response = response.header(name, value);
        }
    }
    let body = if head {
        axum::body::Body::empty()
    } else {
        axum::body::Body::from_stream(upstream.bytes_stream())
    };
    response.body(body).map_err(Error::internal)
}

/// Fills in the node's status as it is now: `online`, `unreachable` when it reports in but the
/// server cannot open its address (a firewall, a wrong address), else `offline`.
async fn with_status(mut node: RemoteNodeRow) -> RemoteNodeRow {
    let health = format!("{}/health", node.base_url);
    let answers = tokio::time::timeout(ANSWER_TIME, node_client().get(health).send())
        .await
        .is_ok_and(|answer| answer.is_ok_and(|a| a.status().is_success()));
    let reported = node.last_seen_at.is_some_and(|at| now_ms() - at < SILENT_MS);
    node.status = match (answers, reported) {
        (true, _) => "online",
        (false, true) => "unreachable",
        (false, false) => "offline",
    }
    .into();
    node
}

/// This computer's address and the broadcast address on each local network it is on.
pub(crate) fn local_networks() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    let mut places = Vec::new();
    for interface in if_addrs::get_if_addrs().unwrap_or_default() {
        if let if_addrs::IfAddr::V4(v4) = interface.addr
            && let Some(broadcast) = v4.broadcast
            && mbl_remote::classify_ip(v4.ip.into()).is_lan()
            && !v4.ip.is_loopback()
            && !mbl_remote::network::is_virtual_interface(&interface.name)
        {
            places.push((v4.ip, broadcast));
        }
    }
    places
}

/// Asks every network this computer is on for nodes that wait to be added.
async fn search() -> Vec<FoundNode> {
    let mut places = local_networks();
    // This computer too: a node can be on the same one as the server.
    places.push((Ipv4Addr::LOCALHOST, Ipv4Addr::LOCALHOST));
    let ask = |(own, everyone): (Ipv4Addr, Ipv4Addr)| async move {
        let mut found = Vec::new();
        let Ok(socket) = tokio::net::UdpSocket::bind((own, 0)).await else { return found };
        let _ = socket.set_broadcast(true);
        let _ = socket.send_to(NODE_QUESTION, (everyone, NODE_PORT)).await;
        let listen = async {
            let mut answer = [0u8; 1024];
            // At most this many: anyone on the network can answer.
            while found.len() < 50 {
                let Ok((size, from)) = socket.recv_from(&mut answer).await else {
                    // Windows tells here that nobody listens on the port.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                if let Some(node) =
                    answer.get(..size).and_then(|a| serde_json::from_slice::<FoundNode>(a).ok())
                {
                    found.push(FoundNode {
                        name: node.name.chars().filter(|c| !c.is_control()).take(60).collect(),
                        version: node.version.chars().take(20).collect(),
                        address: format!("http://{}", SocketAddr::new(from.ip(), node.port)),
                        port: node.port,
                    });
                }
            }
        };
        let _ = tokio::time::timeout(SEARCH_TIME, listen).await;
        found
    };
    let mut found: Vec<FoundNode> =
        futures_util::future::join_all(places.into_iter().map(ask)).await.concat();
    // The computer's own node answers on every address; the one on the network is the better one.
    if found.iter().any(|n| !n.address.starts_with("http://127.")) {
        let own: Vec<String> = found
            .iter()
            .filter(|n| !n.address.starts_with("http://127."))
            .map(|n| n.name.clone())
            .collect();
        found.retain(|n| !n.address.starts_with("http://127.") || !own.contains(&n.name));
    }
    found.sort_by(|a, b| (&a.name, &a.address).cmp(&(&b.name, &b.address)));
    found.dedup_by(|a, b| a.address == b.address);
    found
}

/// A node's address as an administrator types it, with the usual port when none is given.
fn node_address(text: &str) -> Result<String> {
    let text = text.trim().trim_end_matches('/');
    let wrong = || Error::Validation(format!("{text} is not an address"));
    let text = if text.contains("://") { text.to_owned() } else { format!("http://{text}") };
    let mut url = reqwest::Url::parse(&text).map_err(|_| wrong())?;
    if url.scheme() != "http" || url.host_str().is_none() {
        return Err(wrong());
    }
    if url.port().is_none() {
        url.set_port(Some(NODE_PORT)).map_err(|()| wrong())?;
    }
    Ok(url.origin().ascii_serialization())
}

/// What a node says when it does not do as it is told.
async fn node_answer(answer: reqwest::Result<reqwest::Response>) -> Result<serde_json::Value> {
    let answer = answer.map_err(|error| {
        tracing::warn!(error = %error.without_url(), "storage node does not answer");
        Error::Unavailable(
            "The storage node does not answer. Check that the computer is on, that MBL's storage node is running there, and that its firewall allows port 8430.".into(),
        )
    })?;
    let status = answer.status();
    if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::METHOD_NOT_ALLOWED
    {
        return Err(Error::Validation(
            "The storage node there is too old for this. Update it, or use mbl-node on it.".into(),
        ));
    }
    let body: serde_json::Value = answer.json().await.unwrap_or_default();
    if status.is_success() {
        return Ok(body);
    }
    let why = body["error"].as_str().unwrap_or("The storage node refused.");
    Err(Error::Validation(why.trim_start_matches("validation: ").to_owned()))
}

fn valid_rel_path(rel: &str) -> bool {
    rel.len() <= 4096 && parse_node_path(&format!("mblnode://0/0/{rel}")).is_some()
}

impl RemoteNodeService {
    pub fn new(db: Arc<Db>) -> Self {
        Self {
            db,
            scanner: None,
            placing: Arc::default(),
            removed: Arc::default(),
            placed: Arc::default(),
        }
    }

    /// Catalog import needs the scanner's write path.
    pub fn with_scanner(mut self, scanner: Scanner) -> Self {
        self.scanner = Some(scanner);
        self
    }

    fn scanner(&self) -> Result<&Scanner> {
        self.scanner
            .as_ref()
            .ok_or_else(|| Error::Unavailable("catalog import is not available".into()))
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    /// Generate a one-time node pairing code (`N-XXXX-XXXX`) valid for 15 minutes.
    pub async fn generate_pairing_code(&self, actor: &Actor) -> Result<String> {
        actor.require_admin()?;
        let code = crate::workers::new_pairing_code("N")?;
        let expires_at = now_ms() + (15 * 60 * 1000);

        nodes::create_node_pairing_code(&self.db, &code, actor.user_id, expires_at).await?;
        Ok(code)
    }

    /// Storage nodes on the local network that wait to be added.
    pub async fn find_waiting(&self, actor: &Actor) -> Result<Vec<FoundNode>> {
        actor.require_admin()?;
        Ok(search().await)
    }

    /// Invites a waiting node, which then pairs with this server on `server_port`.
    pub async fn add_waiting(
        &self,
        actor: &Actor,
        address: &str,
        server_port: u16,
    ) -> Result<RemoteNodeRow> {
        actor.require_admin()?;
        let address = node_address(address)?;
        let invitation =
            NodeInvitation { pairing_code: self.generate_pairing_code(actor).await?, server_port };
        let answer = node_client()
            .post(format!("{address}/pair"))
            .timeout(Duration::from_secs(30))
            .json(&invitation)
            .send()
            .await;
        let answer = node_answer(answer).await?;
        let id = answer["nodeId"].as_i64().ok_or(Error::NotFound)?;
        self.get_node(actor, NodeId(id)).await
    }

    /// Lets the node's computer convert video for this server too, or stops that. Returns the
    /// worker it was before.
    pub async fn set_transcoding(
        &self,
        actor: &Actor,
        id: NodeId,
        enabled: bool,
    ) -> Result<Option<WorkerId>> {
        actor.require_admin()?;
        let node = nodes::get_node(&self.db, id).await?.ok_or(Error::NotFound)?;
        let pairing_code = if enabled {
            let code = crate::workers::new_pairing_code("W")?;
            let expires_at = now_ms() + 15 * 60 * 1000;
            mbl_db::repo::workers::create_worker_pairing_code(
                &self.db,
                &code,
                actor.user_id,
                expires_at,
            )
            .await?;
            Some(code)
        } else {
            None
        };
        let answer = self.command(actor, id, &NodeCommand::Transcode { pairing_code }).await?;
        let worker = answer["workerId"].as_i64().map(WorkerId);
        nodes::set_node_worker(&self.db, id, worker).await?;
        Ok(node.capabilities.worker_id)
    }

    async fn command(
        &self,
        actor: &Actor,
        id: NodeId,
        command: &NodeCommand,
    ) -> Result<serde_json::Value> {
        actor.require_admin()?;
        node_answer(send_command(&self.db, id, command).await?).await
    }

    /// The folders in `path` on the node, or its drives.
    pub async fn browse(
        &self,
        actor: &Actor,
        id: NodeId,
        path: Option<String>,
    ) -> Result<DirListing> {
        let answer = self.command(actor, id, &NodeCommand::Browse { path }).await?;
        serde_json::from_value(answer).map_err(Error::internal)
    }

    /// Whether `library` can take a folder of a storage node, and its kind.
    async fn library_for_folder(&self, library: LibraryId) -> Result<LibraryKind> {
        let libraries = LibrariesRepo::new((*self.db).clone());
        let found = libraries.get(library).await?.ok_or(Error::NotFound)?;
        if libraries.is_dvr(library).await? {
            return Err(Error::Conflict(
                "The recording library's location is managed by DVR".into(),
            ));
        }
        Ok(found.kind)
    }

    /// Shares a folder on the node, in `library` or a new one. Its titles appear when the node
    /// has synced.
    pub async fn share_folder(
        &self,
        actor: &Actor,
        id: NodeId,
        name: String,
        mut kind: LibraryKind,
        path: String,
        library: Option<LibraryId>,
    ) -> Result<()> {
        actor.require_admin()?;
        if let Some(library) = library {
            kind = self.library_for_folder(library).await?;
        }
        let _placing = self.placing.lock().await;
        let answer = self.command(actor, id, &NodeCommand::Share { name, kind, path }).await?;
        if let Some(library) = library {
            let folder = answer["id"].as_i64().ok_or_else(|| {
                Error::Unavailable("The storage node did not say which folder it added.".into())
            })?;
            self.placed.lock().unwrap_or_else(|e| e.into_inner()).insert((id, folder));
            nodes::link_library(&self.db, id, folder, library).await?;
        }
        Ok(())
    }

    /// Puts a shared folder with its titles into another library of the same kind.
    pub async fn move_folder(
        &self,
        actor: &Actor,
        id: NodeId,
        folder: i64,
        library: LibraryId,
    ) -> Result<()> {
        actor.require_admin()?;
        let kind = self.library_for_folder(library).await?;
        let _placing = self.placing.lock().await;
        let from = nodes::linked_library(&self.db, id, folder).await?.ok_or(Error::NotFound)?;
        if self.library_for_folder(from).await? != kind {
            return Err(Error::Validation(
                "The folder can only go into a library with the same kind of content.".into(),
            ));
        }
        nodes::move_folder(&self.db, id, folder, library).await?;
        tracing::info!(node_id = id.0, folder, library_id = library.0, "storage node folder moved");
        self.scanner()?.library_changed(library);
        Ok(())
    }

    /// Stops sharing a folder on the node and deletes its library.
    pub async fn unshare_folder(&self, actor: &Actor, id: NodeId, folder: i64) -> Result<()> {
        self.command(actor, id, &NodeCommand::Unshare { id: folder }).await?;
        let _placing = self.placing.lock().await;
        self.removed.lock().unwrap_or_else(|e| e.into_inner()).insert((id, folder));
        nodes::delete_node_library(&self.db, id, folder).await
    }

    /// Pair a new remote library node using a valid pairing code.
    pub async fn pair_node(&self, req: NodePairRequest) -> Result<NodePairResponse> {
        // Before the code is used up: a mistyped address should not cost a new code.
        let base_url = req.base_url.trim().trim_end_matches('/');
        let parsed = reqwest::Url::parse(base_url)
            .map_err(|_| Error::Validation("baseUrl must be an http(s) URL".into()))?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(Error::Validation("baseUrl must be an http(s) URL".into()));
        }
        let maybe_user = nodes::consume_node_pairing_code(
            &self.db,
            &crate::workers::normalize_pairing_code(&req.pairing_code),
        )
        .await?;
        if maybe_user.is_none() {
            return Err(Error::Unauthorized);
        }

        let mut token_bytes = [0u8; 24];
        getrandom::fill(&mut token_bytes)
            .map_err(|e| Error::Internal(format!("failed to generate random token: {e}").into()))?;
        let hex_token: String = token_bytes.iter().map(|b| format!("{b:02x}")).collect();
        let auth_token = format!("mbl_nod_{hex_token}");
        let token_hash = hash_token(&auth_token);
        let mut secret_bytes = [0u8; 32];
        getrandom::fill(&mut secret_bytes)
            .map_err(|e| Error::Internal(format!("failed to generate node secret: {e}").into()))?;
        let stream_secret: String = secret_bytes.iter().map(|b| format!("{b:02x}")).collect();

        // Paired before with this server: the same node, so its libraries stay as they are.
        let known = match &req.previous_token {
            Some(token) => nodes::get_node_by_token_hash(&self.db, &hash_token(token)).await?,
            None => None,
        };
        let node_id = match known {
            Some(node) => {
                nodes::renew_node(
                    &self.db,
                    node.id,
                    &req.name,
                    base_url,
                    &token_hash,
                    &stream_secret,
                )
                .await?;
                node.id
            }
            None => {
                nodes::register_node(
                    &self.db,
                    &req.name,
                    base_url,
                    &token_hash,
                    &req.capabilities,
                    &stream_secret,
                )
                .await?
            }
        };
        for folders in [&self.removed, &self.placed] {
            folders.lock().unwrap_or_else(|e| e.into_inner()).retain(|(node, _)| *node != node_id);
        }

        Ok(NodePairResponse {
            node_id,
            auth_token,
            server_version: env!("CARGO_PKG_VERSION").into(),
            server_name: "MBL Server".into(),
            stream_secret: Some(stream_secret),
        })
    }

    /// Authenticate a remote node request via bearer auth header.
    pub async fn authenticate(&self, header_value: &str) -> Result<RemoteNodeRow> {
        let token = header_value.strip_prefix("Bearer ").unwrap_or(header_value).trim();
        let token_hash = hash_token(token);

        let node = nodes::get_node_by_token_hash(&self.db, &token_hash).await?;
        node.ok_or(Error::Unauthorized)
    }

    pub async fn list_nodes(&self, actor: &Actor) -> Result<Vec<RemoteNodeRow>> {
        actor.require_admin()?;
        let nodes = nodes::list_nodes(&self.db).await?;
        Ok(futures_util::future::join_all(nodes.into_iter().map(with_status)).await)
    }

    pub async fn get_node(&self, actor: &Actor, id: NodeId) -> Result<RemoteNodeRow> {
        actor.require_admin()?;
        let node = nodes::get_node(&self.db, id).await?.ok_or(Error::NotFound)?;
        Ok(with_status(node).await)
    }

    pub async fn delete_node(&self, actor: &Actor, id: NodeId) -> Result<bool> {
        actor.require_admin()?;
        if let Some(node) = nodes::get_node(&self.db, id).await?
            && let Some(worker) = node.capabilities.worker_id
        {
            mbl_db::repo::workers::delete_worker(&self.db, worker).await?;
        }
        nodes::delete_node(&self.db, id).await
    }

    /// Sync the delta catalog of libraries and items from a storage node.
    pub async fn sync_catalog(
        &self,
        node_id: NodeId,
        mut req: NodeCatalogSyncRequest,
    ) -> Result<NodeCatalogSyncResponse> {
        {
            let removed = self.removed.lock().unwrap_or_else(|e| e.into_inner());
            req.libraries.retain(|l| !removed.contains(&(node_id, l.remote_library_id)));
            let mut placed = self.placed.lock().unwrap_or_else(|e| e.into_inner());
            for library in &req.libraries {
                placed.remove(&(node_id, library.remote_library_id));
            }
        }
        let node = nodes::get_node(&self.db, node_id).await?.ok_or(Error::NotFound)?;
        let (synced_libraries, total_items) =
            nodes::sync_node_libraries(&self.db, node_id, &req.libraries).await?;
        nodes::update_node_heartbeat(&self.db, node_id, "online", now_ms()).await?;
        if let Some(capabilities) = &req.capabilities {
            nodes::set_node_capabilities(&self.db, node_id, capabilities).await?;
        }

        let mut need_probe = Vec::new();
        for lib in &req.libraries {
            let Some(files) = &lib.files else { continue };
            if files.len() > MAX_LIBRARY_FILES {
                return Err(Error::Validation(format!(
                    "library '{}' lists more than {MAX_LIBRARY_FILES} files",
                    lib.name
                )));
            }
            let kind: LibraryKind = serde_json::from_value(serde_json::Value::String(
                lib.kind.clone(),
            ))
            .map_err(|_| Error::Validation(format!("unknown library kind '{}'", lib.kind)))?;
            let root = node_library_root(node_id, lib.remote_library_id);
            let placing = self.placing.lock().await;
            if self
                .removed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&(node_id, lib.remote_library_id))
            {
                continue;
            }
            let library_id = match nodes::linked_library(&self.db, node_id, lib.remote_library_id)
                .await?
            {
                Some(id) => id,
                None => {
                    let name = format!("{} ({})", lib.name.trim(), node.name);
                    let id = LibrariesRepo::new((*self.db).clone())
                        .insert(&name, kind, std::slice::from_ref(&root), now_ms())
                        .await?;
                    nodes::link_library(&self.db, node_id, lib.remote_library_id, id).await?;
                    tracing::info!(node_id = node_id.0, library_id = id.0, %name, "created library for storage node folder");
                    id
                }
            };
            drop(placing);
            let listing: Vec<RemoteFile> = files
                .iter()
                .filter(|f| valid_rel_path(&f.path))
                .map(|f| RemoteFile {
                    rel: f.path.clone(),
                    size: f.size,
                    mtime: f.mtime,
                    unreadable: f.unreadable,
                    subtitles: f.subtitles.clone(),
                })
                .collect();
            let budget = PROBE_BATCH.saturating_sub(need_probe.len());
            // Nodes before 3.6.2 list a folder they cannot read as empty.
            let may_be_unmounted = lib.bare || req.capabilities.is_none();
            let outcome = self
                .scanner()?
                .reconcile_remote(library_id, &root, &listing, budget, may_be_unmounted)
                .await?;
            if outcome.looks_unmounted {
                tracing::warn!(
                    node = %node.name,
                    library_id = library_id.0,
                    "the node's folder is empty; keeping its titles"
                );
            }
            need_probe.extend(
                outcome
                    .need
                    .into_iter()
                    .map(|path| NodeFileRef { remote_library_id: lib.remote_library_id, path }),
            );
        }

        // A folder the node no longer shares: its files are gone from this server's view.
        // A node that shares nothing any more sends an empty list; only old summaries lack files.
        if req.libraries.is_empty()
            || req.libraries.iter().any(|l| l.files.is_some() || l.unavailable)
        {
            for (remote_library_id, library_id) in
                nodes::linked_libraries(&self.db, node_id).await?
            {
                let placed = self
                    .placed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains(&(node_id, remote_library_id));
                if !placed
                    && !req.libraries.iter().any(|l| l.remote_library_id == remote_library_id)
                {
                    let root = node_library_root(node_id, remote_library_id);
                    if nodes::folder_has_files(&self.db, &root).await? {
                        self.scanner()?.forget_remote(library_id, &root).await?;
                    } else {
                        nodes::delete_node_library(&self.db, node_id, remote_library_id).await?;
                    }
                }
            }
        }

        Ok(NodeCatalogSyncResponse { synced_libraries, total_items, need_probe })
    }

    /// Import probe results for files the server asked about.
    pub async fn upload_probes(
        &self,
        node_id: NodeId,
        upload: NodeProbeUpload,
    ) -> Result<NodeProbeUploadResponse> {
        if upload.files.len() > MAX_PROBE_UPLOAD {
            return Err(Error::Validation(format!("at most {MAX_PROBE_UPLOAD} files per upload")));
        }
        let mut failed = 0u32;
        let mut by_library: std::collections::BTreeMap<
            i64,
            Vec<(RemoteFile, mbl_probe::MediaInfo)>,
        > = std::collections::BTreeMap::new();
        for file in upload.files {
            let info = serde_json::from_value::<mbl_probe::MediaInfo>(file.probe);
            match info {
                Ok(info) if valid_rel_path(&file.path) => {
                    by_library.entry(file.remote_library_id).or_default().push((
                        RemoteFile {
                            rel: file.path,
                            size: file.size,
                            mtime: file.mtime,
                            unreadable: false,
                            subtitles: Some(file.subtitles),
                        },
                        info,
                    ))
                }
                _ => failed += 1,
            }
        }
        let mut imported = 0u32;
        for (remote_library_id, files) in by_library {
            let Some(library_id) =
                nodes::linked_library(&self.db, node_id, remote_library_id).await?
            else {
                failed += u32::try_from(files.len()).unwrap_or(u32::MAX);
                continue;
            };
            let root = node_library_root(node_id, remote_library_id);
            let stats = self.scanner()?.import_remote(library_id, &root, files).await?;
            imported += u32::try_from(stats.added + stats.changed).unwrap_or(u32::MAX);
            failed += u32::try_from(stats.failed).unwrap_or(u32::MAX);
        }
        nodes::update_node_heartbeat(&self.db, node_id, "online", now_ms()).await?;
        Ok(NodeProbeUploadResponse { imported, failed })
    }

    pub async fn list_node_libraries(
        &self,
        actor: &Actor,
        node_id: NodeId,
    ) -> Result<Vec<RemoteNodeLibraryRow>> {
        actor.require_admin()?;
        nodes::list_node_libraries(&self.db, node_id).await
    }

    pub async fn list_all_node_libraries(
        &self,
        actor: &Actor,
    ) -> Result<Vec<RemoteNodeLibraryRow>> {
        actor.require_admin()?;
        nodes::list_all_node_libraries(&self.db).await
    }

    /// Smart handover for a node part the caller may play: LAN clients get a signed URL straight
    /// to the node (valid six hours); others are told to use the server's own stream URLs, which
    /// relay the file.
    pub async fn handover(
        &self,
        node_path: &str,
        client_on_lan: bool,
    ) -> Result<NodeHandoverResponse> {
        if client_on_lan {
            let url = signed_node_file_url(&self.db, node_path, 6 * 3600).await?;
            Ok(NodeHandoverResponse {
                direct_play_url: Some(url),
                requires_relay: false,
                reason: "Client is on the local network; play directly from the storage node"
                    .into(),
            })
        } else {
            Ok(NodeHandoverResponse {
                direct_play_url: None,
                requires_relay: true,
                reason: "Client is outside the local network; the server relays the media".into(),
            })
        }
    }
}
