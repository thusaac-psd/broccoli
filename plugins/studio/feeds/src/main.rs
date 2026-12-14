//! `broccoli-feeds`: runs the media relay for Broccoli studio's team feeds.
//! The setup page prints the whole command. The relay key comes from a
//! file or the environment, never an argument, which the process list shows.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use broccoli_feeds::relay::{self, Ended, RelayOptions};
use clap::{Parser, Subcommand};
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
    /// Run the media relay for one contest: MediaMTX with the config the
    /// server generates, restarted when it exits, reported every 2 seconds.
    Relay {
        /// The server's address, such as http://10.0.0.2:3000.
        #[arg(long, env = "BROCCOLI_SERVER")]
        server: String,
        /// The contest's id.
        #[arg(long)]
        contest: i32,
        /// A file holding the contest's relay key, made on the broadcast
        /// setup page. Without it the key is read from BROCCOLI_RELAY_KEY.
        /// Neither shows in the process list, as an argument would.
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

/// The relay key, from `file` or else from `BROCCOLI_RELAY_KEY`.
fn relay_key(file: Option<PathBuf>) -> anyhow::Result<String> {
    let key = match file {
        Some(file) => std::fs::read_to_string(&file)
            .with_context(|| format!("reading the relay key from {}", file.display()))?,
        None => std::env::var("BROCCOLI_RELAY_KEY").map_err(|_| {
            anyhow::anyhow!("no relay key: pass --key-file or set BROCCOLI_RELAY_KEY")
        })?,
    };
    let key = key.trim();
    if key.is_empty() {
        anyhow::bail!("the relay key is empty");
    }
    Ok(key.to_string())
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let Command::Relay {
        server,
        contest,
        key_file,
        mediamtx,
        dir,
        take_over,
        name,
    } = Cli::parse().command;
    let key = match relay_key(key_file) {
        Ok(key) => key,
        Err(e) => {
            error!("{e:#}");
            return ExitCode::FAILURE;
        }
    };
    let options = RelayOptions {
        server,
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
        Ok(Ended::Replaced) => ExitCode::from(3),
        Err(e) => {
            error!("{e:#}");
            ExitCode::FAILURE
        }
    }
}
