use std::io::Write;

use camino::Utf8PathBuf;
use clap::{Parser, Subcommand};
use mbl_server::winservice::ServiceAction;
use mbl_server::{CliOverrides, winservice};

#[derive(Debug, Parser)]
#[command(name = "mbl-server", version, about = "MBL media server")]
struct Cli {
    /// Path to the TOML config file.
    #[arg(long, global = true)]
    config: Option<Utf8PathBuf>,
    /// Override the data directory.
    #[arg(long, global = true)]
    data_dir: Option<Utf8PathBuf>,
    /// Override the HTTP port.
    #[arg(long, global = true)]
    port: Option<u16>,
    /// Run under the Windows Service Control Manager (SCM) dispatcher.
    #[arg(long, global = true)]
    service: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run the server (default).
    Run,
    /// Print the OpenAPI document as JSON.
    Openapi,
    /// Manage the Windows background service (install, uninstall, start, stop).
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },
    /// Turn off two-factor sign-in for an account, when nobody can sign in to do it.
    #[command(name = "disable-2fa")]
    DisableTwoFactor {
        /// The name the account signs in with.
        username: String,
    },
    /// Run a program with fewer rights than the service; MBL uses this for the programs it downloads.
    #[cfg(windows)]
    #[command(name = mbl_platform::limited::SUBCOMMAND, hide = true)]
    RunLimited {
        /// Keep the own account and only drop its privileges (for tests).
        #[arg(long, hide = true)]
        own_account: bool,
        /// Which of MBL's programs it is: the name of its folder in the data folder.
        #[arg(long)]
        program: String,
        #[arg(last = true, required = true)]
        command: Vec<std::ffi::OsString>,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let overrides =
        CliOverrides { config_file: cli.config, data_dir: cli.data_dir, port: cli.port };

    match cli.command.as_ref().unwrap_or(&Command::Run) {
        Command::Openapi => print_openapi(),
        Command::Service { action } => winservice::handle_service_command(action, overrides),
        Command::DisableTwoFactor { username } => {
            let done = mbl_server::two_factor::disable(&overrides, username)?;
            writeln!(std::io::stdout(), "{done}")?;
            Ok(())
        }
        #[cfg(windows)]
        Command::RunLimited { own_account, program, command } => {
            run_limited(*own_account, program, command)
        }
        Command::Run => winservice::run_server(overrides, cli.service),
    }
}

#[cfg(windows)]
fn run_limited(
    own_account: bool,
    program: &str,
    command: &[std::ffi::OsString],
) -> anyhow::Result<()> {
    use mbl_platform::limited::{Account, run};
    let account = if own_account { Account::Own } else { Account::LocalService };
    match run(account, program, command) {
        Ok(code) => std::process::exit(code.cast_signed()),
        // One line: MBL shows the last one the program wrote.
        Err(error) => {
            writeln!(std::io::stderr(), "it could not be started with limited rights: {error}")?;
            std::process::exit(1)
        }
    }
}

fn print_openapi() -> anyhow::Result<()> {
    // Windows gives the main thread 1 MB, too little for the whole spec in a debug build.
    let spec = std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(mbl_api::openapi::spec_json)?
        .join()
        .map_err(|_| anyhow::anyhow!("the API description could not be made"))?;
    std::io::stdout().lock().write_all(spec.as_bytes())?;
    Ok(())
}
