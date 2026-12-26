//! `broccoli-feeds`: runs the media relay for Broccoli studio's team feeds,
//! the capture agent that sends each contestant machine's screen and webcam
//! to it, the director that suggests what goes on air, and the CLICS bridge
//! that serves a contest to ICPC tools. The
//! setup page prints the whole command. Keys and the enrolment code come
//! from a file, the environment or a prompt that does not echo them, never
//! an argument, which the process list and the shell's history keep.

mod danmaku_cli;

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use broccoli_feeds::capture;
use broccoli_feeds::clics;
use broccoli_feeds::devices::MachineDevices;
use broccoli_feeds::relay::{self, Ended, RelayOptions};
use clap::{Args, Parser, Subcommand};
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
    /// The CLICS bridge: a contest served as the CLICS Contest API to ICPC
    /// tools, from the board and run feeds the overlays read.
    #[command(subcommand)]
    Clics(ClicsCommand),
    /// The director: suggests what goes on air, from the board and run
    /// feeds. The relay runs it when installed beside it.
    #[command(subcommand)]
    Director(DirectorCommand),
    /// Bilibili danmaku: a live room's chat, sent to the contest's studio
    /// inbox for the director to pick from.
    #[command(subcommand)]
    Danmaku(danmaku_cli::DanmakuCommand),
}

#[derive(Subcommand)]
enum ClicsCommand {
    /// Run the bridge here until stopped. The broadcast key is read from
    /// --key-file, else BROCCOLI_BROADCAST_KEY, else asked for.
    Run {
        #[command(flatten)]
        target: Target,
        /// A file holding a broadcast key of the contest.
        #[arg(long)]
        key_file: Option<PathBuf>,
        #[command(flatten)]
        place: ClicsPlace,
    },
    /// Install the bridge as a service that starts at boot and restarts
    /// when it exits. Run with sudo; the key is asked for, or read from
    /// BROCCOLI_BROADCAST_KEY.
    #[cfg(target_os = "linux")]
    Install {
        #[command(flatten)]
        target: Target,
        /// Where the API listens. Basic auth over plain HTTP belongs on the
        /// closed contest network only.
        #[arg(long, default_value = clics::DEFAULT_BIND)]
        bind: String,
    },
    /// Stop the contest's bridge service and remove it and its key. Its
    /// accounts and event log stay.
    #[cfg(target_os = "linux")]
    Uninstall {
        /// The contest's id.
        #[arg(long)]
        contest: i32,
    },
    /// Sign a staff member in to the bridge, for the full view: enter the
    /// code shown in the browser. The bridge keeps the session and
    /// refreshes it itself; a running bridge takes it at its next read.
    Login {
        #[command(flatten)]
        target: Target,
        /// Where the bridge keeps its state. Defaults to the installed
        /// service's directory for the contest.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// A file holding an access token to keep (a staff member's, for
        /// example one copied from the web UI) instead of signing in through
        /// the browser. `BROCCOLI_TOKEN` does the same.
        #[arg(long)]
        token_file: Option<PathBuf>,
    },
    /// Sign the bridge's staff member out: the full view stops serving.
    Logout {
        #[command(flatten)]
        target: Target,
        /// Where the bridge keeps its state.
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Print the two accounts ICPC tools sign in with.
    Accounts {
        /// Where the bridge keeps its accounts. Defaults to the installed
        /// service's directory for --contest.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// The contest's id.
        #[arg(long)]
        contest: i32,
    },
    /// Give both accounts new passwords. A running bridge takes them when
    /// it next starts; every tool must be given the new ones.
    Rotate {
        /// Where the bridge keeps its accounts.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// The contest's id.
        #[arg(long)]
        contest: i32,
    },
}

#[derive(Subcommand)]
enum DirectorCommand {
    /// Run the director here until stopped. The director key is read from
    /// --key-file, else BROCCOLI_DIRECTOR_KEY, else asked for.
    Run {
        #[command(flatten)]
        target: Target,
        /// A file holding a director key of the contest.
        #[arg(long)]
        key_file: Option<PathBuf>,
        /// The name the director shows in the sources list.
        #[arg(long, default_value = broccoli_feeds::director::DEFAULT_SOURCE)]
        name: String,
    },
    /// Install the director: inside the contest's relay when the relay is
    /// installed on this machine, else as a service that starts at boot and
    /// restarts when it exits. Run with sudo; the key is asked for, or read
    /// from BROCCOLI_DIRECTOR_KEY.
    #[cfg(target_os = "linux")]
    Install {
        #[command(flatten)]
        target: Target,
    },
    /// Stop the contest's director, wherever it runs here, and remove its
    /// key.
    #[cfg(target_os = "linux")]
    Uninstall {
        /// The contest's id.
        #[arg(long)]
        contest: i32,
    },
}

#[derive(Args)]
struct ClicsPlace {
    /// Where the accounts and event logs are kept. Defaults to the
    /// installed service's directory for the contest.
    #[arg(long)]
    dir: Option<PathBuf>,
    /// Where the API listens. Basic auth over plain HTTP belongs on the
    /// closed contest network only.
    #[arg(long, default_value = clics::DEFAULT_BIND)]
    bind: std::net::SocketAddr,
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
        /// A file that may hold a director key of the contest: while it
        /// does, the relay runs the director too.
        #[arg(long)]
        director_key_file: Option<PathBuf>,
    },
    /// Hold a demand for a cold feed on the relay's order hub until
    /// stopped: what MediaMTX runs for a path someone reads while nobody
    /// publishes it, naming the path in MTX_PATH.
    Demand {
        /// The order hub's port, on this machine.
        #[arg(long)]
        port: u16,
        /// The feed's path; MediaMTX's MTX_PATH unless given.
        #[arg(long, env = "MTX_PATH")]
        path: String,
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
    secret(file, "BROCCOLI_RELAY_KEY", "relay key")
}

/// A broadcast key for the CLICS bridge, from `file`, else
/// `BROCCOLI_BROADCAST_KEY`, else a prompt that does not echo it.
fn broadcast_key(file: Option<PathBuf>) -> anyhow::Result<String> {
    secret(file, "BROCCOLI_BROADCAST_KEY", "broadcast key")
}

/// A director key, from `file`, else `BROCCOLI_DIRECTOR_KEY`, else a prompt
/// that does not echo it.
fn director_key(file: Option<PathBuf>) -> anyhow::Result<String> {
    secret(file, "BROCCOLI_DIRECTOR_KEY", "director key")
}

/// The suggestions key the relay install takes beside the relay's own:
/// `BROCCOLI_DIRECTOR_KEY`, else a prompt that does not echo it, which may
/// be left empty to install the relay without suggestions.
#[cfg(target_os = "linux")]
fn optional_director_key() -> anyhow::Result<Option<String>> {
    let key = if let Ok(key) = std::env::var("BROCCOLI_DIRECTOR_KEY") {
        key
    } else if std::io::stdin().is_terminal() {
        dialoguer::Password::new()
            .with_prompt("Suggestions key (from the broadcast setup page; Enter for none)")
            .allow_empty_password(true)
            .interact()
            .context("reading the suggestions key")?
    } else {
        return Ok(None);
    };
    let key = key.trim();
    Ok((!key.is_empty()).then(|| key.to_owned()))
}

/// Runs a `director` command.
async fn director_command(command: DirectorCommand) -> ExitCode {
    use broccoli_feeds::director;
    match command {
        DirectorCommand::Run {
            target,
            key_file,
            name,
        } => {
            let key = match director_key(key_file) {
                Ok(key) => key,
                Err(e) => return logged(Err(e)),
            };
            let stop = broccoli_feeds::shutdown::on_stop();
            let options = director::DirectorOptions {
                server: target.server,
                contest_id: target.contest,
                key,
                source: name,
            };
            match director::run(options, stop).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => failed(&e),
            }
        }
        #[cfg(target_os = "linux")]
        DirectorCommand::Install { target } => logged(director_install(target)),
        #[cfg(target_os = "linux")]
        DirectorCommand::Uninstall { contest } => logged(
            broccoli_feeds::install::uninstall_director(contest).map(|()| {
                println!("The director for contest {contest} is stopped and its key removed.");
            }),
        ),
    }
}

/// Installs the director for `target`: inside the relay here, if there is
/// one, else as its own service.
#[cfg(target_os = "linux")]
fn director_install(target: Target) -> anyhow::Result<()> {
    use broccoli_feeds::install::{self, DirectorHome};
    let key = director_key(None)?;
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .context("finding this program")?;
    match install::install_director(&exe, &target.server, target.contest, &key)? {
        DirectorHome::Relay => println!(
            "The relay for contest {contest} runs the director from now on, within seconds.\n\
             Its log: journalctl -u {service} -f",
            contest = target.contest,
            service = install::service(target.contest),
        ),
        DirectorHome::Service => println!(
            "The director for contest {contest} runs as the service {service} and \
             starts at boot.\nIts log: journalctl -u {service} -f",
            contest = target.contest,
            service = install::director_service(target.contest),
        ),
    }
    Ok(())
}

/// A staff access token for the CLICS bridge, from `file`, else
/// `BROCCOLI_TOKEN`; none means signing in through the browser.
fn staff_token(file: Option<PathBuf>) -> anyhow::Result<Option<String>> {
    let token = match file {
        Some(file) => std::fs::read_to_string(&file)
            .with_context(|| format!("reading the access token from {}", file.display()))?,
        None => match std::env::var("BROCCOLI_TOKEN") {
            Ok(token) => token,
            Err(std::env::VarError::NotPresent) => return Ok(None),
            Err(e) => return Err(e).context("reading BROCCOLI_TOKEN"),
        },
    };
    let token = token.trim();
    if token.is_empty() {
        anyhow::bail!("the access token is empty");
    }
    Ok(Some(token.to_string()))
}

fn secret(file: Option<PathBuf>, env: &str, what: &str) -> anyhow::Result<String> {
    let key = if let Some(file) = file {
        std::fs::read_to_string(&file)
            .with_context(|| format!("reading the {what} from {}", file.display()))?
    } else if let Ok(key) = std::env::var(env) {
        key
    } else if std::io::stdin().is_terminal() {
        let mut prompt = what.to_string();
        prompt[..1].make_ascii_uppercase();
        dialoguer::Password::new()
            .with_prompt(format!("{prompt} (from the broadcast setup page)"))
            .interact()
            .with_context(|| format!("reading the {what}"))?
    } else {
        anyhow::bail!("no {what}: pass --key-file or set {env}");
    };
    let key = key.trim();
    if key.is_empty() {
        anyhow::bail!("the {what} is empty");
    }
    Ok(key.to_string())
}

/// Where contest `contest`'s bridge keeps its accounts and logs unless told.
fn clics_dir(dir: Option<PathBuf>, contest: i32) -> PathBuf {
    dir.unwrap_or_else(|| {
        #[cfg(target_os = "linux")]
        let dir = broccoli_feeds::install::clics_dir(contest);
        #[cfg(not(target_os = "linux"))]
        let dir = broccoli_feeds::paths::user_state_dir(&format!("clics-c{contest}"));
        dir
    })
}

fn print_accounts(accounts: &clics::accounts::Accounts) {
    for view in clics::accounts::View::ALL {
        println!("{}: {}", view.name(), accounts.password(view));
    }
}

async fn clics_command(command: ClicsCommand) -> anyhow::Result<()> {
    match command {
        ClicsCommand::Run {
            target,
            key_file,
            place,
        } => {
            let key = broadcast_key(key_file)?;
            let stop = broccoli_feeds::shutdown::on_stop();
            clics::run::run(
                clics::run::ClicsOptions {
                    server: target.server,
                    contest_id: target.contest,
                    key,
                    dir: clics_dir(place.dir, target.contest),
                    bind: place.bind,
                },
                stop,
            )
            .await
        }
        #[cfg(target_os = "linux")]
        ClicsCommand::Install { target, bind } => {
            use broccoli_feeds::install;
            let key = broadcast_key(None)?;
            let exe = std::env::current_exe()
                .and_then(std::fs::canonicalize)
                .context("finding this program")?;
            let accounts =
                install::install_clics(&exe, &target.server, target.contest, &key, &bind)?;
            println!(
                "The CLICS bridge for contest {contest} runs as the service {service} and \
                 starts at boot, serving http://{bind}/api.\nIts log: journalctl -u {service} -f\n\
                 Sign ICPC tools in with one of these (Basic auth):",
                contest = target.contest,
                service = install::clics_service(target.contest),
            );
            print_accounts(&accounts);
            Ok(())
        }
        #[cfg(target_os = "linux")]
        ClicsCommand::Uninstall { contest } => {
            broccoli_feeds::install::uninstall_clics(contest)?;
            println!(
                "The CLICS bridge for contest {contest} is stopped and removed. Its accounts \
                 and event log stay in {}.",
                broccoli_feeds::install::clics_dir(contest).display()
            );
            Ok(())
        }
        ClicsCommand::Accounts { dir, contest } => {
            let (accounts, _) = clics::accounts::Accounts::load_or_make(&clics_dir(dir, contest))?;
            print_accounts(&accounts);
            Ok(())
        }
        ClicsCommand::Login {
            target,
            dir,
            token_file,
        } => {
            let dir = clics_dir(dir, target.contest);
            let token = staff_token(token_file)?;
            let name = tokio::task::spawn_blocking(move || match token {
                Some(token) => clics::login::login_with_token(&target.server, &dir, &token),
                None => clics::login::login(&target.server, &dir, |code| {
                    println!(
                        "Open {} and enter the code {}, signed in as a staff member of the contest.",
                        code.verification_url, code.user_code
                    );
                }),
            })
            .await
            .context("signing in")??;
            println!(
                "Signed in as {name}. The bridge reads the full view as {name} from its next read, \
                 and keeps the sign-in fresh itself."
            );
            Ok(())
        }
        ClicsCommand::Logout { target, dir } => {
            let dir = clics_dir(dir, target.contest);
            let removed =
                tokio::task::spawn_blocking(move || clics::login::logout(&target.server, &dir))
                    .await
                    .context("signing out")??;
            println!(
                "{}",
                if removed {
                    "Signed out. The full view stops serving at the bridge's next read."
                } else {
                    "No staff member was signed in to the bridge."
                }
            );
            Ok(())
        }
        ClicsCommand::Rotate { dir, contest } => {
            let accounts = clics::accounts::Accounts::rotate(&clics_dir(dir, contest))?;
            println!("New passwords; restart the bridge and give every tool the new one:");
            print_accounts(&accounts);
            Ok(())
        }
    }
}

async fn run(
    target: Target,
    key: String,
    mediamtx: Option<PathBuf>,
    dir: Option<PathBuf>,
    take_over: bool,
    name: String,
    director: Option<PathBuf>,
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
        director,
        demand: None,
    };
    let stop = broccoli_feeds::shutdown::on_stop();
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
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .context("finding this program")?;
    install::check_no_other_relay(&exe, target.contest)?;
    let key = relay_key(None)?;
    let director = optional_director_key()?;
    let mediamtx = std::fs::canonicalize(default_mediamtx())
        .context("no mediamtx beside this program; keep the two together")?;
    let restarted = install::install(
        &exe,
        &mediamtx,
        &target.server,
        target.contest,
        &key,
        director.as_deref(),
    )?;
    println!(
        "The relay for contest {contest} runs as the service {service} and \
         starts at boot{suggestions}.\nIts log: journalctl -u {service} -f",
        contest = target.contest,
        service = install::service(target.contest),
        suggestions = if director.is_some() {
            ", with the suggestions"
        } else {
            ""
        },
    );
    if restarted {
        println!("The relay was running and has restarted: every feed blinks once.");
    }
    Ok(())
}

/// Removes the relay for `contest`. A director it ran stops with it; its
/// key stays, for `director install` to run it on its own.
#[cfg(target_os = "linux")]
fn relay_uninstall(contest: i32) -> anyhow::Result<()> {
    use broccoli_feeds::install;
    install::uninstall(contest)?;
    println!("The relay for contest {contest} is stopped and removed.");
    if let Some((dir, bytes)) = install::recordings_left(contest) {
        println!(
            "Its recordings stay on this machine, and nothing deletes them now: {dir} ({gigabytes:.1} GB).\n\
             To delete them: sudo rm -r {dir}",
            dir = dir.display(),
            gigabytes = bytes as f64 / 1e9,
        );
    }
    if install::director_key_file(contest).is_file() {
        println!(
            "The relay ran the director, which stops with it. To keep suggestions coming, \
             run `sudo ./broccoli-feeds director install --server <address> --contest {contest}` \
             here or on another machine."
        );
    }
    Ok(())
}

/// The enrolment code, from `BROCCOLI_CAPTURE_CODE`, else a prompt that
/// does not echo it. The prompt reads the terminal even when the install
/// script itself arrives on standard input (`curl … | sudo sh`). A machine
/// already enrolled, in contest `held`, may give none and keep that.
fn capture_code(held: Option<i32>) -> anyhow::Result<String> {
    let code = if let Ok(code) = std::env::var("BROCCOLI_CAPTURE_CODE") {
        code
    } else if std::io::stdin().is_terminal() || has_terminal() {
        let from = "from Team machines on the broadcast setup page";
        dialoguer::Password::new()
            .with_prompt(match held {
                None => format!("Enrolment code ({from})"),
                Some(contest) => format!(
                    "Enrolment code ({from}), or Enter to keep this machine in contest {contest}"
                ),
            })
            .allow_empty_password(held.is_some())
            .interact()
            .context("reading the enrolment code")?
    } else if held.is_some() {
        String::new()
    } else {
        anyhow::bail!("no enrolment code: set BROCCOLI_CAPTURE_CODE");
    };
    let code = code.trim();
    if code.is_empty() && held.is_none() {
        anyhow::bail!("the enrolment code is empty");
    }
    Ok(code.to_string())
}

/// Whether this process has a terminal to prompt on besides its standard
/// input.
fn has_terminal() -> bool {
    cfg!(unix) && std::fs::File::open("/dev/tty").is_ok()
}

/// Enrols this machine on `server` and keeps the enrolment in `dir`. One
/// already there and still good is kept, so its machine stays confirmed.
async fn enrol_here(
    server: &str,
    dir: &std::path::Path,
    hostname: Option<String>,
) -> anyhow::Result<capture::Enrolment> {
    let hostname = hostname.unwrap_or_else(capture::hostname);
    let held = capture::load(dir)?.filter(|e| e.server == server.trim_end_matches('/'));
    let code = capture_code(held.as_ref().map(|e| e.contest_id))?;
    let secret = held.as_ref().map(|e| e.secret.as_str());
    let enrolment = match capture::enrol(server, &code, &hostname, secret).await {
        Err(e) if code.is_empty() && e.is::<relay::Refused>() => {
            return Err(e.context(
                "the server no longer knows this machine: run this again with an enrolment code",
            ));
        }
        done => done?,
    };
    if held.as_ref() == Some(&enrolment) {
        println!(
            "This machine keeps its enrolment in contest {}.",
            enrolment.contest_id
        );
        return Ok(enrolment);
    }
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
    let stop = broccoli_feeds::shutdown::on_stop();
    let tee = capture::ffmpeg_tee(&ffmpeg);
    if !tee {
        warn!("this ffmpeg has no tee muxer: the feeds go out without their small copies");
    }
    let meter = capture::ffmpeg_meter(&ffmpeg);
    if !meter {
        warn!("this ffmpeg lacks the activity meter's filters: it measures no screen activity");
    }
    let options = capture::CaptureOptions {
        tee,
        meter,
        dir: agent.dir,
        devices: Box::new(MachineDevices {
            ffmpeg: ffmpeg.clone(),
        }),
        ffmpeg,
        hub_spread: None,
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
        Command::Clics(command) => {
            return match clics_command(command).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => failed(&e),
            };
        }
        Command::Danmaku(command) => {
            return match danmaku_cli::command(command).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => failed(&e),
            };
        }
        Command::Capture(command) => return capture_command(command).await,
        Command::Director(command) => return director_command(command).await,
    };
    match command {
        RelayCommand::Run {
            target,
            key_file,
            mediamtx,
            dir,
            take_over,
            name,
            director_key_file,
        } => match relay_key(key_file) {
            Ok(key) => {
                run(
                    target,
                    key,
                    mediamtx,
                    dir,
                    take_over,
                    name,
                    director_key_file,
                )
                .await
            }
            Err(e) => logged(Err(e)),
        },
        RelayCommand::Demand { port, path } => {
            logged(broccoli_feeds::hub::hold_demand(port, &path).await)
        }
        #[cfg(target_os = "linux")]
        RelayCommand::Install { target } => logged(install(target)),
        #[cfg(target_os = "linux")]
        RelayCommand::Uninstall { contest } => logged(relay_uninstall(contest)),
    }
}

/// Runs a `capture` command. Only Linux installs the agent as a service;
/// elsewhere it is run in the contestant's own session.
async fn capture_command(command: CaptureCommand) -> ExitCode {
    match command {
        CaptureCommand::Run { agent, server } => capture_run(agent, server).await,
        #[cfg(target_os = "linux")]
        CaptureCommand::Install {
            server,
            ffmpeg,
            hostname,
            root,
        } => finished(capture_install(server, ffmpeg, hostname, &root).await),
        #[cfg(target_os = "linux")]
        CaptureCommand::Uninstall { root } => {
            let layout = broccoli_feeds::install::CaptureLayout::under(&root);
            finished(
                broccoli_feeds::install::uninstall_capture(&layout).map(|()| {
                    println!("The capture agent is gone from this machine.");
                }),
            )
        }
    }
}

/// `done`'s exit code, as [`failed`] gives it for an error.
#[cfg(target_os = "linux")]
fn finished(done: anyhow::Result<()>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => failed(&e),
    }
}

/// `done`'s exit code, its error logged.
fn logged(done: anyhow::Result<()>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            error!("{e:#}");
            ExitCode::FAILURE
        }
    }
}
