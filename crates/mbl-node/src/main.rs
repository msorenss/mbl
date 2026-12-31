//! MBL storage node CLI: `pair`, `library add|list|remove`, `run`.
#![allow(clippy::print_stdout)] // A command-line tool reports to the terminal.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use mbl_core::{LibraryKind, NODE_PORT};
use mbl_node::{NodeConfigFile, default_config_path, pair};
use tokio_util::sync::CancellationToken;
use tracing::info;

#[derive(Parser)]
#[command(
    name = "mbl-node",
    version,
    about = "MBL storage node: share media folders with an MBL server"
)]
struct Cli {
    /// Configuration file (default: %ProgramData%\MBL\node.json on Windows, ./node.json elsewhere)
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Pair this node with an MBL server using a one-time code (e.g. N-AB2C-D3EF)
    Pair {
        /// Base URL of the MBL server, e.g. http://192.168.1.50:8420
        #[arg(long)]
        server: String,
        /// One-time pairing code from Administration -> Hardware & transcoding -> Workers & nodes
        #[arg(long)]
        code: String,
        /// Address the server uses to reach this node, e.g. http://192.168.1.60:8430 (default:
        /// this computer's address on the server's network, port 8430)
        #[arg(long)]
        base_url: Option<String>,
        /// Friendly name (defaults to the host name)
        #[arg(long)]
        name: Option<String>,
        /// Socket to listen on (default 0.0.0.0 and the port of --base-url)
        #[arg(long)]
        listen: Option<String>,
    },
    /// Manage shared folders
    Library {
        #[command(subcommand)]
        command: LibraryCommand,
    },
    /// Serve files and keep the server's catalog in sync. Without a pairing: wait to be added in MBL
    Run {
        /// FFprobe binary (default: next to this program, then PATH)
        #[arg(long)]
        ffprobe: Option<String>,
        /// Minutes between catalog syncs
        #[arg(long, default_value_t = 5)]
        sync_minutes: u64,
        /// Where to wait to be added from MBL, before the node is paired
        #[arg(long, default_value_t = SocketAddr::from(([0, 0, 0, 0], NODE_PORT)))]
        listen: SocketAddr,
        /// Started by Windows as a service; writes a log beside the configuration
        #[arg(long, hide = true)]
        service: bool,
    },
}

#[derive(Subcommand)]
enum LibraryCommand {
    /// Share a folder as a library
    Add {
        /// Library name shown in MBL
        #[arg(long)]
        name: String,
        /// movie, show, music, audiobook, photo or homevideo
        #[arg(long)]
        kind: String,
        /// Folder to share
        #[arg(long)]
        path: PathBuf,
    },
    /// List shared folders
    List,
    /// Stop sharing a folder (the server marks its items missing at the next sync)
    Remove {
        #[arg(long)]
        id: i64,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let config_path = cli.config.clone().unwrap_or_else(default_config_path);
    #[cfg(windows)]
    if let Commands::Run { ffprobe, sync_minutes, listen, service: true } = cli.command {
        log_to_file(&config_path);
        return mbl_node::service::run(move |stop| {
            tokio::runtime::Runtime::new()?.block_on(run(
                &config_path,
                ffprobe.as_deref(),
                sync_minutes,
                listen,
                stop,
            ))
        });
    }
    tracing_subscriber::fmt().with_env_filter(log_level()).init();
    tokio::runtime::Runtime::new()?.block_on(obey(cli, config_path))
}

fn log_level() -> tracing_subscriber::EnvFilter {
    tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())
}

/// A service has no window: the log is in `node.log`, with the time before in `node.old.log`.
#[cfg(windows)]
fn log_to_file(config_path: &std::path::Path) {
    if let Some(folder) = config_path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let log = config_path.with_extension("log");
    let _ = std::fs::rename(&log, config_path.with_extension("old.log"));
    if let Ok(file) = std::fs::File::create(&log) {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(log_level())
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .try_init();
    }
}

async fn run(
    config_path: &std::path::Path,
    ffprobe: Option<&str>,
    sync_minutes: u64,
    listen: SocketAddr,
    stop: CancellationToken,
) -> Result<()> {
    let tools = mbl_probe::FfTools::locate_ffprobe(ffprobe.unwrap_or(""))
        .await
        .context("FFprobe not found; install FFmpeg or pass --ffprobe")?;
    let every = Duration::from_secs(sync_minutes.max(1) * 60);
    mbl_node::run(config_path, tools, every, listen, stop).await
}

async fn obey(cli: Cli, config_path: PathBuf) -> Result<()> {
    match cli.command {
        Commands::Pair { server, code, base_url, name, listen } => {
            let config =
                pair(&config_path, &server, code, base_url.as_deref(), name, listen).await?;
            println!(
                "Paired as node {}, reached at {}. Configuration: {}\nShare folders in MBL, or with `mbl-node library add --name Movies --kind movie --path <folder>`, then start `mbl-node run`.",
                config.node_id.0,
                config.base_url,
                config_path.display()
            );
            Ok(())
        }
        Commands::Library { command } => library(&config_path, command),
        Commands::Run { ffprobe, sync_minutes, listen, .. } => {
            let stop = CancellationToken::new();
            let on_signal = stop.clone();
            tokio::spawn(async move {
                told_to_stop().await;
                info!("shutting down");
                on_signal.cancel();
            });
            run(&config_path, ffprobe.as_deref(), sync_minutes, listen, stop).await
        }
    }
}

/// Ctrl+C, or what systemd and other service managers send.
async fn told_to_stop() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn library(config_path: &std::path::Path, command: LibraryCommand) -> Result<()> {
    let mut config = NodeConfigFile::load(config_path)?;
    match command {
        LibraryCommand::Add { name, kind, path } => {
            let kind: LibraryKind =
                serde_json::from_value(serde_json::Value::String(kind.to_ascii_lowercase()))
                    .context("kind must be movie, show, music, audiobook, photo or homevideo")?;
            let id = config.add_library(&name, kind, &path)?;
            config.save(config_path)?;
            println!("Added library {id}: {name}. A running node shares it in a few seconds.");
        }
        LibraryCommand::List => {
            if config.libraries.is_empty() {
                println!("No shared folders. Add one with `mbl-node library add`.");
            }
            for l in &config.libraries {
                println!("{}\t{}\t{:?}\t{}", l.id, l.name, l.kind, l.path.display());
            }
        }
        LibraryCommand::Remove { id } => {
            if !config.remove_library(id) {
                bail!("no library with id {id}");
            }
            config.save(config_path)?;
            println!("Removed library {id}. A running node stops sharing it in a few seconds.");
        }
    }
    Ok(())
}
