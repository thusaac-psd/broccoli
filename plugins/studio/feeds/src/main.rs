//! `broccoli-feeds`: runs the media relay for Broccoli studio's team feeds,
//! and the capture agent that sends each contestant machine's screen and
//! webcam to it. The setup page prints the whole command. The relay key
//! and the enrolment code come from a file, the environment or a prompt
//! that does not echo them, never an argument, which the process list and
//! the shell's history keep.

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use broccoli_feeds::capture;
use broccoli_feeds::devices::MachineDevices;
use broccoli_feeds::relay::{self, Ended, RelayOptions};
use clap::{Args, Parser, Subcommand};
use tokio_util::sync::CancellationToken;
use tracing::{error, warn};

#[derive(Parser)]
#[command(
    version,
    about = "Runs the media relay and the capture agent for Broccoli studio's team feeds"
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
    /// The capture agent: this contestant machine's screen and webcam.
    #[command(subcommand)]
    Capture(CaptureCommand),
}

#[derive(Subcommand)]
enum CaptureCommand {
    /// Run the agent here until stopped. Enrols first when the machine has
    /// not: pass --server, and the code is asked for or read from
    /// BROCCOLI_CAPTURE_CODE.
    Run {
        #[command(flatten)]
        agent: Agent,
        /// The server's address, such as http://10.0.0.2:3000, to enrol.
        #[arg(long, env = "BROCCOLI_SERVER")]
        server: Option<String>,
    },
    /// Install the agent as a service that starts at boot and restarts
    /// when it exits, enrolling the machine. Run with sudo; the code is
    /// asked for, or read from BROCCOLI_CAPTURE_CODE.
    #[cfg(target_os = "linux")]
    Install {
        /// The server's address, such as http://10.0.0.2:3000.
        #[arg(long, env = "BROCCOLI_SERVER")]
        server: String,
        /// The ffmpeg the service runs. Defaults to `ffmpeg` beside this
        /// program, then on the PATH.
        #[arg(long)]
        ffmpeg: Option<PathBuf>,
        /// The name the machine enrols as. Defaults to its hostname.
        #[arg(long)]
        hostname: Option<String>,
        /// Install under this directory instead of `/`, starting no
        /// service: to stage an install or test one.
        #[arg(long, default_value = "/")]
        root: PathBuf,
    },
    /// Stop the agent's service and remove everything its install left:
    /// the service, the machine's enrolment and the agent's program.
    #[cfg(target_os = "linux")]
    Uninstall {
        /// The directory the agent was installed under.
        #[arg(long, default_value = "/")]
        root: PathBuf,
    },
}

#[derive(Args)]
struct Agent {
    /// Where the machine's enrolment is kept.
    #[arg(long, default_value_os_t = default_capture_dir())]
    dir: PathBuf,
    /// The ffmpeg that sends the feeds. Defaults to `ffmpeg` beside this
    /// program, then on the PATH.
    #[arg(long)]
    ffmpeg: Option<PathBuf>,
    /// The name the machine enrols as. Defaults to its hostname.
    #[arg(long)]
    hostname: Option<String>,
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
    beside_or_path("mediamtx")
}

/// `ffmpeg` beside this program when it is there, else on the PATH.
fn default_ffmpeg() -> PathBuf {
    beside_or_path("ffmpeg")
}

/// Where the agent keeps its enrolment unless told: the service's
/// directory on Linux, the machine's program data on Windows.
fn default_capture_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    let dir = broccoli_feeds::install::CaptureLayout::system().state_dir();
    #[cfg(windows)]
    let dir = std::env::var_os("ProgramData")
        .map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from)
        .join("Broccoli")
        .join("capture");
    #[cfg(not(any(target_os = "linux", windows)))]
    let dir = std::env::temp_dir().join("broccoli-capture");
    dir
}

/// `program` beside this one when it is there, else on the PATH.
fn beside_or_path(program: &str) -> PathBuf {
    let name = if cfg!(windows) {
        format!("{program}.exe")
    } else {
        program.to_string()
    };
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(&name)))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(&name))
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
        Err(e) => failed(&e),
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

/// The enrolment code, from `BROCCOLI_CAPTURE_CODE`, else a prompt that
/// does not echo it. The prompt reads the terminal even when the install
/// script itself arrives on standard input (`curl … | sudo sh`).
fn capture_code() -> anyhow::Result<String> {
    let code = if let Ok(code) = std::env::var("BROCCOLI_CAPTURE_CODE") {
        code
    } else if std::io::stdin().is_terminal() || has_terminal() {
        dialoguer::Password::new()
            .with_prompt("Enrolment code (from Team machines on the broadcast setup page)")
            .interact()
            .context("reading the enrolment code")?
    } else {
        anyhow::bail!("no enrolment code: set BROCCOLI_CAPTURE_CODE");
    };
    let code = code.trim();
    if code.is_empty() {
        anyhow::bail!("the enrolment code is empty");
    }
    Ok(code.to_string())
}

/// Whether this process has a terminal to prompt on besides its standard
/// input.
fn has_terminal() -> bool {
    cfg!(unix) && std::fs::File::open("/dev/tty").is_ok()
}

/// Enrols this machine on `server` and keeps the enrolment in `dir`.
async fn enrol_here(
    server: &str,
    dir: &std::path::Path,
    hostname: Option<String>,
) -> anyhow::Result<capture::Enrolment> {
    let hostname = hostname.unwrap_or_else(capture::hostname);
    let code = capture_code()?;
    let enrolment = capture::enrol(server, &code, &hostname).await?;
    capture::save(dir, &enrolment)?;
    println!(
        "{hostname} enrolled in contest {}. Give it its team under Team machines.",
        enrolment.contest_id
    );
    Ok(enrolment)
}

/// Exit code for an error: [`relay::REFUSED_EXIT`] when the server refused
/// what no retry changes.
fn failed(e: &anyhow::Error) -> ExitCode {
    error!("{e:#}");
    if e.downcast_ref::<relay::Refused>().is_some() {
        ExitCode::from(relay::REFUSED_EXIT)
    } else {
        ExitCode::FAILURE
    }
}

async fn capture_run(agent: Agent, server: Option<String>) -> ExitCode {
    let ffmpeg = agent.ffmpeg.unwrap_or_else(default_ffmpeg);
    if let Some(problem) = capture::ffmpeg_problem(&ffmpeg) {
        error!("{problem}");
        return ExitCode::FAILURE;
    }
    let enrolment = match capture::load(&agent.dir) {
        Ok(Some(enrolment)) => enrolment,
        Ok(None) => {
            let Some(server) = server else {
                error!("this machine has not enrolled: pass --server with the server's address");
                return ExitCode::FAILURE;
            };
            match enrol_here(&server, &agent.dir, agent.hostname).await {
                Ok(enrolment) => enrolment,
                Err(e) => return failed(&e),
            }
        }
        Err(e) => return failed(&e),
    };
    let stop = CancellationToken::new();
    let on_signal = stop.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            on_signal.cancel();
        }
    });
    let tee = capture::ffmpeg_tee(&ffmpeg);
    if !tee {
        warn!("this ffmpeg has no tee muxer: the feeds go out without their small copies");
    }
    let options = capture::CaptureOptions {
        tee,
        dir: agent.dir,
        devices: Box::new(MachineDevices {
            ffmpeg: ffmpeg.clone(),
        }),
        ffmpeg,
    };
    match capture::run(options, enrolment, stop).await {
        Ok(capture::Ended::Stopped) => ExitCode::SUCCESS,
        Err(e) => failed(&e),
    }
}

/// Enrols this machine and installs the agent as a service.
#[cfg(target_os = "linux")]
async fn capture_install(
    server: String,
    ffmpeg: Option<PathBuf>,
    hostname: Option<String>,
    root: &std::path::Path,
) -> anyhow::Result<()> {
    use broccoli_feeds::install;
    let ffmpeg = std::fs::canonicalize(ffmpeg.unwrap_or_else(default_ffmpeg))
        .or_else(|_| which("ffmpeg"))
        .with_context(|| {
            format!(
                "no ffmpeg found: install it ({}), or pass --ffmpeg",
                capture::FFMPEG_PACKAGES
            )
        })?;
    if let Some(problem) = capture::ffmpeg_problem(&ffmpeg) {
        anyhow::bail!(problem);
    }
    if !capture::ffmpeg_tee(&ffmpeg) {
        println!(
            "This ffmpeg has no tee muxer, so the feed wall gets no small copies from this machine. \
             The full feeds still go out; an ffmpeg from {} has it.",
            capture::FFMPEG_PACKAGES
        );
    }
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .context("finding this program")?;
    let layout = install::CaptureLayout::under(root);
    enrol_here(&server, &layout.state_dir(), hostname).await?;
    install::install_capture(&layout, &exe, &ffmpeg)?;
    if layout.is_system() {
        println!(
            "The capture agent runs as the service {service} and starts at boot.\n\
             Its log: journalctl -u {service} -f\n\
             To remove it: sudo {exe} capture uninstall",
            service = install::CAPTURE_SERVICE,
            exe = layout.exe().display(),
        );
    } else {
        println!("The capture agent is staged under {}.", root.display());
    }
    Ok(())
}

/// `program` on the PATH.
#[cfg(target_os = "linux")]
fn which(program: &str) -> std::io::Result<PathBuf> {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|dir| dir.join(program))
        .find(|path| path.is_file())
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let command = match Cli::parse().command {
        Command::Relay(command) => command,
        Command::Capture(command) => {
            let done = match command {
                CaptureCommand::Run { agent, server } => return capture_run(agent, server).await,
                #[cfg(target_os = "linux")]
                CaptureCommand::Install {
                    server,
                    ffmpeg,
                    hostname,
                    root,
                } => capture_install(server, ffmpeg, hostname, &root).await,
                #[cfg(target_os = "linux")]
                CaptureCommand::Uninstall { root } => {
                    let layout = broccoli_feeds::install::CaptureLayout::under(&root);
                    broccoli_feeds::install::uninstall_capture(&layout).map(|()| {
                        println!("The capture agent is gone from this machine.");
                    })
                }
            };
            return match done {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => failed(&e),
            };
        }
    };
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
