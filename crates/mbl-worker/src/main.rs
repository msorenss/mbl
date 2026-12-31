//! MBL transcode worker CLI: `pair` once, then `run` to take encodes from the server.

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use mbl_worker::{DaemonOptions, WorkerConfigFile, default_config_path, find_ffmpeg, pair};
use tokio_util::sync::CancellationToken;
use tracing::info;

#[derive(Parser)]
#[command(name = "mbl-worker", version, about = "MBL Transcode Worker")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Pair this worker with an MBL server using a one-time pairing code
    Pair {
        /// Base URL of the central MBL server (e.g. http://192.168.1.50:8420)
        #[arg(long)]
        server: String,
        /// One-time pairing code generated on the server (e.g. W-AB2C-D3EF)
        #[arg(long)]
        code: String,
        /// Friendly name for this worker (defaults to the host name)
        #[arg(long)]
        name: Option<String>,
        /// MAC address for Wake-on-LAN (optional, e.g. 00:1A:2B:3C:4D:5E)
        #[arg(long)]
        mac: Option<String>,
        /// Where to save the worker configuration (default: %ProgramData%\MBL\worker.json on Windows)
        #[arg(long)]
        config: Option<PathBuf>,
        /// FFmpeg binary used for the hardware self-test
        #[arg(long)]
        ffmpeg: Option<PathBuf>,
    },
    /// Run the transcode worker daemon
    Run {
        /// Worker configuration written by `pair`
        #[arg(long)]
        config: Option<PathBuf>,
        /// FFmpeg binary (default: next to this program, then PATH)
        #[arg(long)]
        ffmpeg: Option<PathBuf>,
        /// Maximum simultaneous encodes (default: 3 with a GPU encoder, otherwise 1)
        #[arg(long)]
        max_jobs: Option<u32>,
        /// Take no new work while another program keeps an NVIDIA GPU busy
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        pause_while_gaming: bool,
        /// Directory for in-progress output (default: system temp directory)
        #[arg(long)]
        work_dir: Option<PathBuf>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let level = tracing_subscriber::EnvFilter::try_from_default_env();
    tracing_subscriber::fmt().with_env_filter(level.unwrap_or_else(|_| "info".into())).init();
    match Cli::parse().command {
        Commands::Pair { server, code, name, mac, config, ffmpeg } => {
            let path = config.unwrap_or_else(default_config_path);
            let config = pair(server, code, name, mac, &find_ffmpeg(ffmpeg)).await?;
            config.save(&path)?;
            info!(
                worker_id = config.worker_id.0,
                path = %path.display(),
                "paired; start with `mbl-worker run`"
            );
            Ok(())
        }
        Commands::Run { config, ffmpeg, max_jobs, pause_while_gaming, work_dir } => {
            let config = WorkerConfigFile::load(&config.unwrap_or_else(default_config_path))?;
            let mut opts = DaemonOptions::detect(find_ffmpeg(ffmpeg)).await?;
            opts.max_jobs = max_jobs.unwrap_or(opts.max_jobs).max(1);
            opts.pause_while_gaming = pause_while_gaming;
            if let Some(dir) = work_dir {
                opts.work_dir = dir;
            }
            let stop = CancellationToken::new();
            let on_signal = stop.clone();
            tokio::spawn(async move {
                let _ = tokio::signal::ctrl_c().await;
                info!("shutting down");
                on_signal.cancel();
            });
            mbl_worker::run_daemon(config, opts, stop).await
        }
    }
}
