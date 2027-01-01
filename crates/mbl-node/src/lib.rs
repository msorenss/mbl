//! MBL storage node: shares local media folders with a central MBL server.
//!
//! The node lists its folders, probes new or changed files with its own FFprobe when the server
//! asks, and serves files over HTTP to the server (and to LAN clients the server hands over)
//! through URLs the server signs with the key exchanged at pairing. The server mirrors each
//! folder as a regular library; nothing is copied.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime};

mod door;
mod helper;
#[cfg(windows)]
pub mod service;

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use mbl_core::{
    LibraryKind, NODE_PORT, NodeCapabilities, NodeCatalogSyncRequest, NodeCatalogSyncResponse,
    NodeFileEntry, NodeId, NodeLibrary, NodePairRequest, NodePairResponse, NodeProbeUpload,
    NodeProbeUploadResponse, NodeProbedFile,
};
use mbl_parser::sidecar::{SUBTITLE_EXTS, parse_sidecar_filename};
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

/// Files probed at the same time: enough for a slow disk, light on a NAS.
const PROBES: usize = 4;
/// Files sent to the server at a time.
const UPLOAD: usize = 50;
/// A file that could not be read is tried again after this long, or when it changes.
const TRY_AGAIN: Duration = Duration::from_secs(3600);
/// How often `run` looks whether the configuration was changed.
const LOOK: Duration = Duration::from_secs(3);
/// How long open streams may go on after the node is told to stop.
const LAST_STREAMS: Duration = Duration::from_secs(5);

/// A shared folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeLibraryConfig {
    /// Stable number for this folder; it identifies the library on the server.
    pub id: i64,
    pub name: String,
    pub kind: LibraryKind,
    pub path: PathBuf,
}

/// Configuration written by `mbl-node pair` and edited by `mbl-node library`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeConfigFile {
    pub server_url: String,
    pub node_id: NodeId,
    pub auth_token: String,
    pub name: String,
    /// Address the server and LAN clients use to reach this node.
    pub base_url: String,
    /// Key that verifies the server's signed file URLs.
    #[serde(default)]
    pub stream_secret: Option<String>,
    /// Socket the file server binds; default `0.0.0.0:<port of baseUrl>`.
    #[serde(default)]
    pub listen: Option<String>,
    #[serde(default)]
    pub libraries: Vec<NodeLibraryConfig>,
    /// The highest folder number given out. A number is never used again: the server would take
    /// the new folder for the old one.
    #[serde(default)]
    pub last_library_id: i64,
    /// Set when this computer also converts video for the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcoding: Option<mbl_worker::WorkerConfigFile>,
}

impl NodeConfigFile {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| {
            format!("cannot read {}; run `mbl-node pair` first", path.display())
        })?;
        serde_json::from_str(&text).with_context(|| format!("{} is not valid", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        // The file holds the node's token and key.
        mbl_platform::secret_file::write(path, serde_json::to_string_pretty(self)?.as_bytes())
            .with_context(|| format!("cannot write {}", path.display()))
    }

    /// Socket address for the file server.
    pub fn listen_addr(&self) -> Result<SocketAddr> {
        if let Some(listen) = &self.listen {
            return listen.parse().with_context(|| format!("invalid listen address {listen}"));
        }
        let url = reqwest::Url::parse(&self.base_url).context("invalid baseUrl")?;
        let port = url.port_or_known_default().context("baseUrl has no port")?;
        Ok(SocketAddr::from(([0, 0, 0, 0], port)))
    }

    fn highest_id(&self) -> i64 {
        self.libraries.iter().map(|l| l.id).max().unwrap_or(0).max(self.last_library_id)
    }

    /// Stop sharing a folder. `false` when there is none with this id.
    pub fn remove_library(&mut self, id: i64) -> bool {
        self.last_library_id = self.highest_id();
        let before = self.libraries.len();
        self.libraries.retain(|l| l.id != id);
        self.libraries.len() < before
    }

    /// Add a folder, returning its id. Paths must exist and may not overlap another folder.
    pub fn add_library(&mut self, name: &str, kind: LibraryKind, path: &Path) -> Result<i64> {
        if kind == LibraryKind::Book {
            bail!("books can only be read from the server's own folders, not from a node");
        }
        if name.trim().is_empty() {
            bail!("the folder needs a name");
        }
        let path = dunce::canonicalize(path)
            .with_context(|| format!("folder {} does not exist", path.display()))?;
        if !path.is_dir() {
            bail!("{} is not a folder", path.display());
        }
        if std::fs::read_dir(&path).is_err() {
            bail!("mbl-node is not allowed to read {}", path.display());
        }
        if let Some(other) =
            self.libraries.iter().find(|l| l.path.starts_with(&path) || path.starts_with(&l.path))
        {
            bail!(
                "{} overlaps library '{}' ({})",
                path.display(),
                other.name,
                other.path.display()
            );
        }
        let id = self.highest_id() + 1;
        self.last_library_id = id;
        self.libraries.push(NodeLibraryConfig { id, name: name.trim().to_owned(), kind, path });
        Ok(id)
    }
}

/// An address as people type it: `http://` is added when it is left out.
pub fn web_address(text: &str) -> Result<String> {
    let text = text.trim().trim_end_matches('/');
    let text = if text.contains("://") { text.to_owned() } else { format!("http://{text}") };
    let url = reqwest::Url::parse(&text).with_context(|| format!("{text} is not an address"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        bail!("{text} must start with http:// or https://");
    }
    Ok(text)
}

/// This computer's address on the network where `server` is, with `port`.
pub fn own_address(server: &str, port: u16) -> Result<String> {
    let url = reqwest::Url::parse(server)?;
    let target = url
        .socket_addrs(|| None)
        .with_context(|| format!("cannot find {}", url.host_str().unwrap_or(server)))?;
    for target in target {
        let any: IpAddr = if target.is_ipv4() { [0, 0, 0, 0].into() } else { [0u16; 8].into() };
        // Nothing is sent: this only asks the system which way it would go.
        let own = UdpSocket::bind((any, 0))
            .and_then(|socket| socket.connect(target).and_then(|()| socket.local_addr()));
        if let Ok(own) = own {
            return Ok(format!("http://{}", SocketAddr::new(own.ip(), port)));
        }
    }
    bail!("cannot tell this computer's address; give it with --base-url")
}

/// This computer's name, as people know it.
pub fn host_name() -> String {
    mbl_platform::host_name().unwrap_or_else(|| "Storage node".into())
}

/// Pairs with a server and writes the configuration. Folders are kept from an earlier pairing,
/// and the node's number when it is the same server.
pub async fn pair(
    config_path: &Path,
    server: &str,
    code: String,
    base_url: Option<&str>,
    name: Option<String>,
    listen: Option<String>,
) -> Result<NodeConfigFile> {
    let server = web_address(server).context("the server's address")?;
    let earlier = NodeConfigFile::load(config_path).ok();
    let base_url = match base_url {
        Some(url) => web_address(url).context("this computer's address")?,
        None => {
            let port = earlier
                .as_ref()
                .and_then(|c| reqwest::Url::parse(&c.base_url).ok()?.port_or_known_default())
                .unwrap_or(NODE_PORT);
            own_address(&server, port)?
        }
    };
    let name = name.or_else(|| earlier.as_ref().map(|c| c.name.clone())).unwrap_or_else(host_name);
    let request = NodePairRequest {
        pairing_code: code,
        name: name.clone(),
        base_url: base_url.clone(),
        capabilities: capabilities(earlier.as_ref().map_or(&[], |c| &c.libraries)),
        client_cert_fingerprint: None,
        previous_token: earlier
            .as_ref()
            .filter(|c| c.server_url == server)
            .map(|c| c.auth_token.clone()),
    };
    let res = reqwest::Client::new()
        .post(format!("{server}/api/v1/nodes/pair"))
        .timeout(Duration::from_secs(20))
        .json(&request)
        .send()
        .await
        .with_context(|| format!("cannot connect to the MBL server at {server}"))?;
    if !res.status().is_success() {
        let status = res.status();
        bail!("server rejected pairing ({status}): {}", res.text().await.unwrap_or_default());
    }
    let paired: NodePairResponse = res.json().await.context("invalid pairing response")?;
    let Some(stream_secret) = paired.stream_secret else {
        bail!("the server is too old for storage nodes (needs MBL 1.3.9 or later)");
    };
    let transcoding =
        earlier.as_ref().filter(|c| c.server_url == server).and_then(|c| c.transcoding.clone());
    let (libraries, last_library_id) =
        earlier.map(|c| (c.libraries, c.last_library_id)).unwrap_or_default();
    let config = NodeConfigFile {
        server_url: server,
        node_id: paired.node_id,
        auth_token: paired.auth_token,
        name,
        base_url,
        stream_secret: Some(stream_secret),
        listen,
        libraries,
        last_library_id,
        transcoding,
    };
    config.save(config_path)?;
    Ok(config)
}

/// Default config location: `%ProgramData%\MBL\node.json` on Windows, `node.json` elsewhere.
pub fn default_config_path() -> PathBuf {
    #[cfg(windows)]
    if let Some(dir) = std::env::var_os("ProgramData") {
        return PathBuf::from(dir).join("MBL").join("node.json");
    }
    PathBuf::from("node.json")
}

// ---------------------------------------------------------------------------------------------
// File server
// ---------------------------------------------------------------------------------------------

struct Shared {
    secret: Vec<u8>,
    libraries: Vec<(i64, LibraryKind, PathBuf)>,
}

impl Shared {
    fn new(config: &NodeConfigFile) -> Result<Self> {
        let secret = config
            .stream_secret
            .clone()
            .filter(|s| !s.is_empty())
            .context("this node was paired with an older server version; pair it again")?;
        Ok(Self {
            secret: secret.into_bytes(),
            libraries: config.libraries.iter().map(|l| (l.id, l.kind, l.path.clone())).collect(),
        })
    }
}

/// What is shared now; `run` replaces it when the configuration changes. `None` until the node
/// is paired.
type FileServer = Arc<RwLock<Option<Arc<Shared>>>>;

#[derive(Deserialize)]
struct Signed {
    exp: i64,
    sig: String,
}

/// Router serving `GET|HEAD /files/{library}/{*path}?exp=…&sig=…` and `GET /health`.
pub fn file_router(config: &NodeConfigFile) -> Result<Router> {
    Ok(router(Arc::new(RwLock::new(Some(Arc::new(Shared::new(config)?))))))
}

fn router(state: FileServer) -> Router {
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/files/{library}/{*path}", get(serve_file).head(serve_file))
        .with_state(state)
}

async fn serve_file(
    State(state): State<FileServer>,
    method: Method,
    AxumPath((library, rel)): AxumPath<(i64, String)>,
    Query(signed): Query<Signed>,
    headers: HeaderMap,
) -> Response {
    let Some(state) = state.read().unwrap_or_else(|e| e.into_inner()).clone() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let now = mbl_core::time::now_ms();
    if !mbl_auth::verify_node_file(&state.secret, library, &rel, signed.exp, &signed.sig, now) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(path) = confined_path(&state.libraries, library, &rel) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let container = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    match mbl_stream::serve_direct_file(&path, container.as_deref(), range, method == Method::HEAD)
        .await
    {
        Ok(response) => response,
        Err(mbl_core::Error::NotFound) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            warn!(%error, "serving file failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The file behind one of this node's signed addresses, checked like a request for it.
fn file_of_address(config: &NodeConfigFile, address: &str) -> Option<PathBuf> {
    let shared = Shared::new(config).ok()?;
    let base = reqwest::Url::parse(&format!("{}/", config.base_url.trim_end_matches('/'))).ok()?;
    let url = reqwest::Url::parse(address).ok()?;
    let (library, rel) =
        url.path().strip_prefix(base.path())?.strip_prefix("files/")?.split_once('/')?;
    let (library, rel) = (library.parse().ok()?, percent_decoded(rel)?);
    let value = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, v)| v);
    let (expires, signature) = (value("exp")?.parse().ok()?, value("sig")?);
    let now = mbl_core::time::now_ms();
    if !mbl_auth::verify_node_file(&shared.secret, library, &rel, expires, &signature, now) {
        return None;
    }
    confined_path(&shared.libraries, library, &rel)
}

fn percent_decoded(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut out = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let mut digit = || char::from(bytes.next()?).to_digit(16);
            out.push(u8::try_from(digit()? * 16 + digit()?).ok()?);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

/// Media of the library's kind, and subtitles.
fn shareable(kind: LibraryKind, rel: &str) -> bool {
    let Some((_, ext)) = rel.rsplit_once('.') else { return false };
    let media = mbl_parser::walk::extensions(kind);
    media
        .iter()
        .chain(SUBTITLE_EXTS.iter().map(|(ext, _)| ext))
        .any(|known| known.eq_ignore_ascii_case(ext))
}

/// Resolve `rel` inside library `library`, refusing anything that escapes the folder.
fn confined_path(
    libraries: &[(i64, LibraryKind, PathBuf)],
    library: i64,
    rel: &str,
) -> Option<PathBuf> {
    let (_, kind, root) = libraries.iter().find(|(id, ..)| *id == library)?;
    // Only what the library is about, whatever the server asks for.
    if !shareable(*kind, rel) {
        return None;
    }
    // Now and not at the start: the drive may have been connected since.
    let root = &dunce::canonicalize(root).ok()?;
    if rel.is_empty()
        || rel.contains('\\')
        || rel.contains('\0')
        || rel.split('/').any(|c| c.is_empty() || c == "." || c == ".." || c.contains(':'))
    {
        return None;
    }
    let mut path = root.clone();
    path.extend(rel.split('/'));
    let canonical = dunce::canonicalize(&path).ok()?;
    (canonical.starts_with(root) && canonical.is_file()).then_some(canonical)
}

// ---------------------------------------------------------------------------------------------
// Catalog sync
// ---------------------------------------------------------------------------------------------

fn kind_name(kind: LibraryKind) -> String {
    serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// List a folder's media files with paths relative to it (`/` separated).
pub fn list_library(library: &NodeLibraryConfig) -> Vec<NodeFileEntry> {
    let Some(root) = library.path.to_str() else {
        warn!(path = %library.path.display(), "skipping folder with a non-UTF-8 path");
        return Vec::new();
    };
    let with_subtitles =
        matches!(library.kind, LibraryKind::Movie | LibraryKind::Show | LibraryKind::HomeVideo);
    let mut beside = Subtitles::default();
    mbl_parser::walk::walk_from(root, root, library.kind)
        .iter()
        .map(|f| NodeFileEntry {
            path: f.relative().replace('\\', "/"),
            size: f.size,
            mtime: f.mtime,
            unreadable: false,
            subtitles: with_subtitles.then(|| beside.of(Path::new(&f.path))),
        })
        .collect()
}

/// The subtitle files in each folder, read once a listing.
#[derive(Default)]
struct Subtitles(HashMap<PathBuf, Vec<String>>);

impl Subtitles {
    fn of(&mut self, video: &Path) -> Vec<String> {
        let (Some(folder), Some(stem)) =
            (video.parent(), video.file_stem().and_then(|s| s.to_str()))
        else {
            return Vec::new();
        };
        let names = self.0.entry(folder.to_owned()).or_insert_with(|| {
            let mut names: Vec<String> = std::fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|name| {
                    name.rsplit_once('.').is_some_and(|(_, ext)| {
                        SUBTITLE_EXTS.iter().any(|(known, _)| known.eq_ignore_ascii_case(ext))
                    })
                })
                .collect();
            names.sort();
            names
        });
        names.iter().filter(|n| parse_sidecar_filename(stem, n).is_some()).cloned().collect()
    }
}

#[derive(Clone)]
struct ServerApi {
    client: reqwest::Client,
    server: String,
    token: String,
    node_id: NodeId,
}

impl ServerApi {
    async fn sync(&self, request: &NodeCatalogSyncRequest) -> Result<NodeCatalogSyncResponse> {
        let url = format!("{}/api/v1/nodes/{}/sync-catalog", self.server, self.node_id.0);
        let res = self.client.post(url).bearer_auth(&self.token).json(request).send().await?;
        if res.status() == reqwest::StatusCode::UNAUTHORIZED {
            bail!("the server rejected this node; pair it again");
        }
        Ok(res.error_for_status()?.json().await?)
    }

    async fn upload(&self, files: Vec<NodeProbedFile>) -> Result<NodeProbeUploadResponse> {
        let url = format!("{}/api/v1/nodes/{}/catalog/probes", self.server, self.node_id.0);
        let res = self
            .client
            .post(url)
            .bearer_auth(&self.token)
            .json(&NodeProbeUpload { files })
            .send()
            .await?;
        Ok(res.error_for_status()?.json().await?)
    }
}

/// What this node is and how much room its disks have.
pub fn capabilities(libraries: &[NodeLibraryConfig]) -> NodeCapabilities {
    let mut disks = HashSet::new();
    let (mut free, mut all) = (0u64, 0u64);
    for library in libraries {
        let Some(disk) = disk_of(&library.path) else { continue };
        if disks.insert(disk)
            && let Ok((available, total)) = mbl_platform::disk::space(&library.path)
        {
            free = free.saturating_add(available);
            all = all.saturating_add(total);
        }
    }
    NodeCapabilities {
        storage_total_bytes: (all > 0).then_some(all),
        storage_available_bytes: (all > 0).then_some(free),
        version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        ..NodeCapabilities::default()
    }
}

/// Something that is the same for folders on the same disk. `None` when it is not connected.
fn disk_of(folder: &Path) -> Option<String> {
    let meta = std::fs::metadata(folder).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(meta.dev().to_string())
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        let mut parts = folder.components();
        parts.next().map(|c| c.as_os_str().to_string_lossy().to_uppercase())
    }
}

/// Files FFprobe could not read, as they were then.
#[derive(Default)]
pub struct Unreadable(HashMap<(i64, String), (i64, i64, Instant)>);

impl Unreadable {
    fn has(&self, library: i64, file: &NodeFileEntry) -> bool {
        self.0.get(&(library, file.path.clone())).is_some_and(|(size, mtime, when)| {
            *size == file.size && *mtime == file.mtime && when.elapsed() < TRY_AGAIN
        })
    }
}

/// One complete sync: list every folder, then probe and upload what the server asks for until it
/// asks for nothing more. Returns the number of files uploaded.
pub async fn sync_once(
    config: &NodeConfigFile,
    tools: &mbl_probe::FfTools,
    client: &reqwest::Client,
    unreadable: &mut Unreadable,
) -> Result<usize> {
    let api = ServerApi {
        client: client.clone(),
        server: config.server_url.trim_end_matches('/').to_owned(),
        token: config.auth_token.clone(),
        node_id: config.node_id,
    };
    let libraries = config.libraries.clone();
    let (mut request, folders) = tokio::task::spawn_blocking(move || {
        let request = NodeCatalogSyncRequest {
            libraries: libraries.iter().map(describe).collect(),
            capabilities: Some(capabilities(&libraries)),
        };
        let folders: HashMap<i64, PathBuf> =
            libraries.into_iter().map(|l| (l.id, l.path)).collect();
        (request, folders)
    })
    .await?;
    let mut uploaded = 0usize;
    // Each round the server returns a bounded batch; probed files then count as known.
    for _ in 0..10_000 {
        for library in &mut request.libraries {
            for file in library.files.iter_mut().flatten() {
                file.unreadable = unreadable.has(library.remote_library_id, file);
            }
        }
        let response = api.sync(&request).await?;
        let files: HashMap<(i64, &str), &NodeFileEntry> = request
            .libraries
            .iter()
            .flat_map(|l| l.files.iter().flatten().map(|f| ((l.remote_library_id, &*f.path), f)))
            .collect();
        let mut wanted = response.need_probe.iter().filter_map(|want| {
            let id = want.remote_library_id;
            let file = (*files.get(&(id, &*want.path))?).clone();
            // Servers before 3.6.2 ask for unreadable files too.
            (!file.unreadable).then_some((id, folders.get(&id)?, file))
        });
        let (mut probes, mut batch, mut imported) = (JoinSet::new(), Vec::new(), 0usize);
        loop {
            while probes.len() < PROBES
                && let Some((id, folder, file)) = wanted.next()
            {
                let (mut path, tools) = (folder.clone(), tools.clone());
                path.extend(file.path.split('/'));
                probes.spawn(async move {
                    let info = tools.probe(&path, mbl_probe::DEFAULT_PROBE_TIMEOUT).await;
                    (id, path, file, info)
                });
            }
            let done = probes.join_next().await;
            let finished = done.is_none();
            match done.transpose()? {
                Some((id, _, file, Ok(info))) => batch.push(NodeProbedFile {
                    remote_library_id: id,
                    path: file.path,
                    size: file.size,
                    mtime: file.mtime,
                    probe: serde_json::to_value(info)?,
                    subtitles: file.subtitles.unwrap_or_default(),
                }),
                Some((id, path, file, Err(error))) => {
                    warn!(path = %path.display(), %error, "cannot read the file; skipping it");
                    unreadable.0.insert((id, file.path), (file.size, file.mtime, Instant::now()));
                }
                None => {}
            }
            if batch.len() >= UPLOAD || finished && !batch.is_empty() {
                let result = api.upload(std::mem::take(&mut batch)).await?;
                imported += result.imported as usize;
                if result.failed > 0 {
                    warn!(failed = result.failed, "server could not import some files");
                }
            }
            if finished {
                break;
            }
        }
        uploaded += imported;
        // Nothing left, or nothing gained: do not ask for the same files forever.
        if imported == 0 {
            break;
        }
    }
    Ok(uploaded)
}

/// A folder as the server is told about it.
fn describe(library: &NodeLibraryConfig) -> NodeLibrary {
    let readable =
        || library.path.to_str().is_some_and(|root| mbl_parser::walk::root_available(root, false));
    // Looked at again afterwards: a drive that goes away midway leaves half a listing.
    let files = readable().then(|| list_library(library)).filter(|_| readable());
    if files.is_none() {
        warn!(folder = %library.path.display(), "the folder cannot be read; is the drive connected?");
    }
    NodeLibrary {
        remote_library_id: library.id,
        name: library.name.clone(),
        kind: kind_name(library.kind),
        item_count: files.as_ref().map_or(0, |f| i64::try_from(f.len()).unwrap_or(i64::MAX)),
        unavailable: files.is_none(),
        bare: std::fs::read_dir(&library.path).is_ok_and(|mut d| d.next().is_none()),
        files,
    }
}

fn changed(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Run the file server and periodic sync until `stop` is cancelled. Folders added or removed in
/// the configuration file meanwhile count at once. Without a configuration the node waits to be
/// added from MBL; `listen` is where, unless the configuration says.
pub async fn run(
    config_path: &Path,
    tools: mbl_probe::FfTools,
    sync_every: Duration,
    listen: SocketAddr,
    stop: CancellationToken,
) -> Result<()> {
    let mut seen = changed(config_path);
    // A file that is there but cannot be read is an error, not a new node.
    let mut config = match seen {
        Some(_) => Some(NodeConfigFile::load(config_path)?),
        None => None,
    };
    let shared: FileServer = Arc::new(RwLock::new(None));
    if let Some(config) = &config {
        set_shared(&shared, Shared::new(config)?);
    }
    let addr = match &config {
        Some(config) => config.listen_addr()?,
        None => listen,
    };
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("cannot listen on {addr}"))?;
    let door = door::Door::new(
        config_path,
        listener.local_addr()?,
        shared.clone(),
        helper::ffmpeg(&tools),
    );
    match &config {
        Some(config) => {
            info!(%addr, base_url = %config.base_url, folders = config.libraries.len(), "MBL storage node serving files");
        }
        None => door.open(),
    }
    let answers = tokio::spawn(door.clone().answer_searches());
    let app = router(shared.clone()).merge(door.router());
    let server_stop = stop.clone();
    let mut server = tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
            .with_graceful_shutdown(server_stop.cancelled_owned())
            .await
    });
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(300))
        .build()?;
    let mut unreadable = Unreadable::default();
    // By itself: reading a large folder for the first time can take hours.
    let helper = tokio::spawn(helper::Helper::new(config_path, &tools).run(stop.clone()));
    'run: loop {
        if let Some(config) = &config {
            let synced = tokio::select! {
                () = stop.cancelled() => break,
                synced = sync_once(config, &tools, &client, &mut unreadable) => synced,
            };
            match synced {
                Ok(n) => {
                    door.close();
                    info!(uploaded = n, "catalog synced");
                }
                Err(error) if error.to_string().contains("pair it again") => {
                    warn!("the server does not know this node any more; add it in MBL again");
                    door.open();
                }
                Err(error) => {
                    warn!(error = %format!("{error:#}"), "catalog sync failed; retrying later")
                }
            }
        }
        let next = Instant::now() + sync_every;
        while config.is_none() || Instant::now() < next {
            tokio::select! {
                () = stop.cancelled() => break 'run,
                () = door.changed() => {}
                () = tokio::time::sleep(LOOK.min(sync_every)) => {}
            }
            let now = changed(config_path);
            if now == seen || now.is_none() {
                continue;
            }
            seen = now;
            match NodeConfigFile::load(config_path).and_then(|c| Ok((Shared::new(&c)?, c))) {
                Ok((new, new_config)) => {
                    info!(folders = new_config.libraries.len(), "the configuration was changed");
                    if new_config.listen_addr().ok().map(|a| a.port()) != Some(door.port()) {
                        warn!("restart the node to listen on its new address");
                    }
                    set_shared(&shared, new);
                    config = Some(new_config);
                    break;
                }
                Err(error) => {
                    warn!(error = %format!("{error:#}"), "keeping the earlier configuration")
                }
            }
        }
    }
    answers.abort();
    let _ = helper.await;
    if tokio::time::timeout(LAST_STREAMS, &mut server).await.is_err() {
        server.abort();
    }
    Ok(())
}

fn set_shared(shared: &FileServer, new: Shared) {
    *shared.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(new));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confines_paths_to_the_shared_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::create_dir_all(root.join("Show/Season 1")).unwrap();
        std::fs::write(root.join("Show/Season 1/e1.mkv"), b"x").unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.mkv"), b"x").unwrap();
        std::fs::write(root.join("notes.txt"), b"x").unwrap();
        let libs = [(1, LibraryKind::Show, root.clone())];
        assert_eq!(
            confined_path(&libs, 1, "Show/Season 1/e1.mkv"),
            Some(root.join("Show").join("Season 1").join("e1.mkv"))
        );
        for bad in [
            "../secret.mkv",
            "Show/../../secret.mkv",
            "Show\\e1.mkv",
            "/etc/passwd",
            "Show//e1.mkv",
            "C:/x.mkv",
            "",
            "notes.txt",
        ] {
            assert_eq!(confined_path(&libs, 1, bad), None, "{bad}");
        }
        assert_eq!(confined_path(&libs, 2, "Show/Season 1/e1.mkv"), None);
        assert_eq!(confined_path(&libs, 1, "Show"), None, "directories are not served");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.path().join("secret.mkv"), root.join("link.mkv"))
                .unwrap();
            assert_eq!(confined_path(&libs, 1, "link.mkv"), None, "symlinks out of the folder");
        }
    }

    #[test]
    fn finds_the_file_behind_its_own_signed_address() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let rel = "Å & B (2020)/50% + 1 #2.mkv";
        std::fs::create_dir_all(root.join("Å & B (2020)")).unwrap();
        std::fs::write(root.join(rel), b"x").unwrap();
        let config = NodeConfigFile {
            server_url: "http://s".into(),
            node_id: NodeId(1),
            auth_token: "t".into(),
            name: "n".into(),
            base_url: "http://n:8430/".into(),
            stream_secret: Some("k".into()),
            listen: None,
            libraries: vec![NodeLibraryConfig {
                id: 1,
                name: "Films".into(),
                kind: LibraryKind::Movie,
                path: root.clone(),
            }],
            last_library_id: 1,
            transcoding: None,
        };
        // As the server makes them.
        let address = |secret: &str, expires: i64| {
            let sig = mbl_auth::sign_node_file(secret.as_bytes(), 1, rel, expires);
            let mut url = reqwest::Url::parse("http://n:8430").unwrap();
            url.path_segments_mut().unwrap().push("files").push("1").extend(rel.split('/'));
            url.query_pairs_mut().append_pair("exp", &expires.to_string()).append_pair("sig", &sig);
            url.to_string()
        };
        let later = mbl_core::time::now_ms() + 60_000;
        let found = file_of_address(&config, &address("k", later)).unwrap();
        assert_eq!(found, dunce::canonicalize(root.join(rel)).unwrap());
        assert_eq!(file_of_address(&config, &address("other", later)), None);
        assert_eq!(file_of_address(&config, &address("k", 1)), None, "expired");
        assert_eq!(file_of_address(&config, "http://s/api/v1/stream/worker/source/5"), None);
    }

    #[test]
    fn library_folders_cannot_overlap() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Movies/Kids")).unwrap();
        let mut config = NodeConfigFile {
            server_url: "http://s".into(),
            node_id: NodeId(1),
            auth_token: "t".into(),
            name: "n".into(),
            base_url: "http://n:8430".into(),
            stream_secret: Some("k".into()),
            listen: None,
            libraries: Vec::new(),
            last_library_id: 0,
            transcoding: None,
        };
        assert_eq!(
            config.add_library("Movies", LibraryKind::Movie, &dir.path().join("Movies")).unwrap(),
            1
        );
        assert!(
            config
                .add_library("Kids", LibraryKind::Movie, &dir.path().join("Movies/Kids"))
                .is_err()
        );
        assert!(config.add_library("All", LibraryKind::Movie, dir.path()).is_err());
        assert!(
            config.add_library("Missing", LibraryKind::Movie, &dir.path().join("nope")).is_err()
        );
        assert_eq!(config.listen_addr().unwrap(), "0.0.0.0:8430".parse().unwrap());
        assert!(config.add_library("Books", LibraryKind::Book, dir.path()).is_err());

        // A number is not used again, also when the configuration is from an earlier version.
        config.last_library_id = 0;
        assert!(config.remove_library(1));
        assert!(!config.remove_library(1));
        assert_eq!(config.add_library("All", LibraryKind::Photo, dir.path()).unwrap(), 2);
    }

    #[test]
    fn a_folder_that_cannot_be_read_is_not_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Movies");
        std::fs::create_dir_all(path.join("Up (2009)")).unwrap();
        for name in ["Up (2009).mkv", "Up (2009).en.srt", "Up (2009).sv.forced.srt", "Upper.srt"] {
            std::fs::write(path.join("Up (2009)").join(name), b"x").unwrap();
        }
        let library = NodeLibraryConfig { id: 1, name: "m".into(), kind: LibraryKind::Movie, path };
        let told = describe(&library);
        assert!(!told.unavailable);
        let files = told.files.unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(
            files[0].subtitles.as_deref().unwrap(),
            ["Up (2009).en.srt", "Up (2009).sv.forced.srt"]
        );
        std::fs::rename(&library.path, dir.path().join("away")).unwrap();
        let told = describe(&library);
        assert!(told.unavailable && told.files.is_none());
        assert_eq!(capabilities(&[library]).storage_total_bytes, None);
    }

    #[test]
    fn addresses_can_be_typed_short() {
        assert_eq!(web_address(" 10.0.0.2:8420/ ").unwrap(), "http://10.0.0.2:8420");
        assert_eq!(web_address("https://mbl.example").unwrap(), "https://mbl.example");
        assert!(web_address("ftp://10.0.0.2").is_err());
        assert_eq!(own_address("http://127.0.0.1:8420", 8430).unwrap(), "http://127.0.0.1:8430");
    }
}
