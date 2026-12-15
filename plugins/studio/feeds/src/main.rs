//! `broccoli-feeds`: runs the media relay for Broccoli studio's team feeds.
//! The setup page prints the whole command. The relay key comes from a
//! file, the environment or a prompt that does not echo it, never an
//! argument, which the process list and the shell's history keep.

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use broccoli_feeds::relay::{self, Ended, RelayOptions};
use clap::{Args, Parser, Subcommand};
use tokio_util::sync::CancellationToken;
use tracing::error;

#[derive(Parser)]
#[command(
    version,
    about = "Runs the media relay for Broccoli studio's team feeds"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// The media relay for one contest.
    #[command(subcommand)]
    Relay(RelayCommand),
}

#[derive(Subcommand)]
enum RelayCommand {
    /// Run the relay here until stopped: MediaMTX with the config the
    /// server generates, restarted when it exits, reported every 2 seconds.
    Run {
        #[command(flatten)]
        target: Target,
        /// A file holding the contest's relay key. Without it the key is
        /// read from BROCCOLI_RELAY_KEY, else asked for.
        #[arg(long)]
        key_file: Option<PathBuf>,
        /// The MediaMTX executable. Defaults to `mediamtx` beside this
        /// program, then on the PATH.
        #[arg(long)]
        mediamtx: Option<PathBuf>,
        /// Where the generated config is written. Defaults to a directory
        /// for the contest under the system's temporary directory.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Replace a relay of the contest that is still running.
        #[arg(long)]
        take_over: bool,
        /// The name this relay shows in the sources list.
        #[arg(long, default_value = "relay")]
        name: String,
    },
    /// Install the relay as a service that starts at boot and restarts
    /// when it exits. Run with sudo; the key is asked for, or read from
    /// BROCCOLI_RELAY_KEY.
    #[cfg(target_os = "linux")]
    Install {
        #[command(flatten)]
        target: Target,
    },
    /// Stop the contest's relay service and remove it and its key.
    #[cfg(target_os = "linux")]
    Uninstall {
        /// The contest's id.
        #[arg(long)]
        contest: i32,
    },
}

#[derive(Args)]
struct Target {
    /// The server's address, such as http://10.0.0.2:3000.
    #[arg(long, env = "BROCCOLI_SERVER")]
    server: String,
    /// The contest's id.
    #[arg(long)]
    contest: i32,
}

/// `mediamtx` beside this program when it is there, else on the PATH.
fn default_mediamtx() -> PathBuf {
    let name = if cfg!(windows) {
        "mediamtx.exe"
    } else {
        "mediamtx"
    };
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

/// The relay key, from `file`, else `BROCCOLI_RELAY_KEY`, else a prompt
/// that does not echo it.
fn relay_key(file: Option<PathBuf>) -> anyhow::Result<String> {
    let key = if let Some(file) = file {
        std::fs::read_to_string(&file)
            .with_context(|| format!("reading the relay key from {}", file.display()))?
    } else if let Ok(key) = std::env::var("BROCCOLI_RELAY_KEY") {
        key
    } else if std::io::stdin().is_terminal() {
        dialoguer::Password::new()
            .with_prompt("Relay key (from the broadcast setup page)")
            .interact()
            .context("reading the relay key")?
    } else {
        anyhow::bail!("no relay key: pass --key-file or set BROCCOLI_RELAY_KEY");
    };
    let key = key.trim();
    if key.is_empty() {
        anyhow::bail!("the relay key is empty");
    }
    Ok(key.to_string())
}

async fn run(
    target: Target,
    key: String,
    mediamtx: Option<PathBuf>,
    dir: Option<PathBuf>,
    take_over: bool,
    name: String,
) -> ExitCode {
    let contest = target.contest;
    let options = RelayOptions {
        server: target.server,
        contest,
        key,
        mediamtx: mediamtx.unwrap_or_else(default_mediamtx),
        dir: dir.unwrap_or_else(|| std::env::temp_dir().join(format!("broccoli-feeds-c{contest}"))),
        take_over,
        source: name,
    };
    let stop = CancellationToken::new();
    let on_signal = stop.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            on_signal.cancel();
        }
    });
    match relay::run(options, stop).await {
        Ok(Ended::Stopped) => ExitCode::SUCCESS,
        Ok(Ended::Replaced) => ExitCode::from(relay::REPLACED_EXIT),
        Err(e) => {
            error!("{e:#}");
            if e.downcast_ref::<relay::Refused>().is_some() {
                ExitCode::from(relay::REFUSED_EXIT)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

/// Installs the relay for `target` as a service running this program.
#[cfg(target_os = "linux")]
fn install(target: Target) -> anyhow::Result<()> {
    use broccoli_feeds::install;
    let key = relay_key(None)?;
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .context("finding this program")?;
    let mediamtx = std::fs::canonicalize(default_mediamtx())
        .context("no mediamtx beside this program; keep the two together")?;
    install::install(&exe, &mediamtx, &target.server, target.contest, &key)?;
    println!(
        "The relay for contest {contest} runs as the service {service} and \
         starts at boot.\nIts log: journalctl -u {service} -f",
        contest = target.contest,
        service = install::service(target.contest),
    );
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let Command::Relay(command) = Cli::parse().command;
    let done = match command {
        RelayCommand::Run {
            target,
            key_file,
            mediamtx,
            dir,
            take_over,
            name,
        } => {
            return match relay_key(key_file) {
                Ok(key) => run(target, key, mediamtx, dir, take_over, name).await,
                Err(e) => {
                    error!("{e:#}");
                    ExitCode::FAILURE
                }
            };
        }
        #[cfg(target_os = "linux")]
        RelayCommand::Install { target } => install(target),
        #[cfg(target_os = "linux")]
        RelayCommand::Uninstall { contest } => broccoli_feeds::install::uninstall(contest),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            error!("{e:#}");
            ExitCode::FAILURE
        }
    }
}
