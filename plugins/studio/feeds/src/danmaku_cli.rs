//! `broccoli-feeds danmaku`: write the agent's secrets, run it, or install
//! it as a service.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use broccoli_feeds::danmaku::{self, Secrets};
use clap::Subcommand;
use tokio_util::sync::CancellationToken;

#[derive(Subcommand)]
pub enum DanmakuCommand {
    /// Write the agent's secrets: the developer app's id and access keys,
    /// the streamer's 身份码, the inbox token and a broadcast key. Each is
    /// asked for without echo, or read from --from (a file of the same
    /// keys) or the BROCCOLI_DANMAKU_* variables. Run with sudo to write
    /// the installed service's file.
    Init {
        /// The contest's id.
        #[arg(long)]
        contest: i32,
        /// Where to write them. Defaults to the installed service's file.
        #[arg(long)]
        secrets: Option<PathBuf>,
        /// A file holding any of the values, as `danmaku init` writes them.
        #[arg(long)]
        from: Option<PathBuf>,
    },
    /// Run the agent here until stopped.
    Run {
        /// The server's address, such as http://10.0.0.2:3000.
        #[arg(long, env = "BROCCOLI_SERVER")]
        server: String,
        /// The contest's id.
        #[arg(long)]
        contest: i32,
        /// The secrets `danmaku init` wrote. Defaults to the installed
        /// service's file.
        #[arg(long)]
        secrets: Option<PathBuf>,
        /// Where the agent keeps the Bilibili session it runs.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// The name it shows in Operations.
        #[arg(long, default_value = "danmaku")]
        name: String,
        /// The live open platform's address.
        #[arg(long, default_value = danmaku::open::DEFAULT_HOST, hide = true)]
        platform: String,
    },
    /// Install the agent as a service that starts at boot and restarts
    /// when it exits. Run `danmaku init` first, both with sudo.
    #[cfg(target_os = "linux")]
    Install {
        /// The server's address, such as http://10.0.0.2:3000.
        #[arg(long, env = "BROCCOLI_SERVER")]
        server: String,
        /// The contest's id.
        #[arg(long)]
        contest: i32,
    },
    /// Stop the contest's agent, ending its Bilibili session, and remove
    /// its service and secrets.
    #[cfg(target_os = "linux")]
    Uninstall {
        /// The contest's id.
        #[arg(long)]
        contest: i32,
    },
}

fn secrets_path(path: Option<PathBuf>, contest: i32) -> anyhow::Result<PathBuf> {
    if let Some(path) = path {
        return Ok(path);
    }
    #[cfg(target_os = "linux")]
    return Ok(broccoli_feeds::install::danmaku_secrets_file(contest));
    #[cfg(not(target_os = "linux"))]
    {
        let _ = contest;
        bail!("pass --secrets: where the danmaku secrets are kept");
    }
}

fn state_dir(dir: Option<PathBuf>, contest: i32) -> PathBuf {
    dir.unwrap_or_else(|| {
        #[cfg(target_os = "linux")]
        let dir = broccoli_feeds::install::danmaku_dir(contest);
        #[cfg(not(target_os = "linux"))]
        let dir = std::env::temp_dir().join(format!("broccoli-danmaku-c{contest}"));
        dir
    })
}

/// The values a `--from` file holds, any of them.
#[derive(Default, serde::Deserialize)]
struct Given {
    app_id: Option<i64>,
    access_key_id: Option<String>,
    access_key_secret: Option<String>,
    code: Option<String>,
    inbox_token: Option<String>,
    broadcast_key: Option<String>,
}

fn given(from: Option<&Path>) -> anyhow::Result<Given> {
    let Some(path) = from else {
        return Ok(Given::default());
    };
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).map_err(|e| {
        anyhow::anyhow!(
            "{} is not a danmaku values file ({})",
            path.display(),
            e.message()
        )
    })
}

/// One value: from the file, else the environment, else asked for, without
/// echo when `secret`.
fn value(given: Option<String>, env: &str, prompt: &str, secret: bool) -> anyhow::Result<String> {
    if let Some(value) = given {
        return Ok(value);
    }
    match std::env::var(env) {
        Ok(value) => return Ok(value),
        Err(std::env::VarError::NotPresent) => {}
        Err(e) => return Err(e).with_context(|| format!("reading {env}")),
    }
    if !std::io::stdin().is_terminal() {
        bail!("no {prompt}: put it in --from or set {env}");
    }
    let read = if secret {
        dialoguer::Password::new().with_prompt(prompt).interact()
    } else {
        dialoguer::Input::<String>::new()
            .with_prompt(prompt)
            .interact_text()
    };
    read.with_context(|| format!("reading the {prompt}"))
}

fn init(contest: i32, path: Option<PathBuf>, from: Option<PathBuf>) -> anyhow::Result<()> {
    let path = secrets_path(path, contest)?;
    let given = given(from.as_deref())?;
    let app_id = value(
        given.app_id.map(|id| id.to_string()),
        "BROCCOLI_DANMAKU_APP_ID",
        "App id (live open platform)",
        false,
    )?;
    let app_id: i64 = app_id
        .trim()
        .parse()
        .context("the app id is a number, such as 1700000000000")?;
    let secrets = Secrets {
        app_id,
        access_key_id: value(
            given.access_key_id,
            "BROCCOLI_DANMAKU_ACCESS_KEY_ID",
            "Access key id",
            false,
        )?,
        access_key_secret: value(
            given.access_key_secret,
            "BROCCOLI_DANMAKU_ACCESS_KEY_SECRET",
            "Access key secret",
            true,
        )?,
        code: value(
            given.code,
            "BROCCOLI_DANMAKU_CODE",
            "身份码 (the streamer's identity code)",
            true,
        )?,
        inbox_token: value(
            given.inbox_token,
            "BROCCOLI_DANMAKU_INBOX_TOKEN",
            "Inbox token (from the broadcast setup page)",
            true,
        )?,
        broadcast_key: value(
            given.broadcast_key,
            "BROCCOLI_BROADCAST_KEY",
            "Broadcast key (from the broadcast setup page)",
            true,
        )?,
    };
    secrets.write(&path)?;
    println!(
        "The danmaku secrets are in {}, readable by you only.",
        path.display()
    );
    Ok(())
}

pub async fn command(command: DanmakuCommand) -> anyhow::Result<()> {
    match command {
        DanmakuCommand::Init {
            contest,
            secrets,
            from,
        } => init(contest, secrets, from),
        DanmakuCommand::Run {
            server,
            contest,
            secrets,
            dir,
            name,
            platform,
        } => {
            let secrets = Secrets::read(&secrets_path(secrets, contest)?)?;
            let stop = CancellationToken::new();
            let on_signal = stop.clone();
            tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    on_signal.cancel();
                }
            });
            danmaku::run::run(
                danmaku::run::Options {
                    server,
                    contest,
                    secrets,
                    platform,
                    dir: state_dir(dir, contest),
                    name,
                },
                stop,
            )
            .await
        }
        #[cfg(target_os = "linux")]
        DanmakuCommand::Install { server, contest } => {
            use broccoli_feeds::install;
            let exe = std::env::current_exe()
                .and_then(std::fs::canonicalize)
                .context("finding this program")?;
            install::install_danmaku(&exe, &server, contest)?;
            println!(
                "The danmaku agent for contest {contest} runs as the service {service} and \
                 starts at boot.\nIts log: journalctl -u {service} -f",
                service = install::danmaku_service(contest),
            );
            Ok(())
        }
        #[cfg(target_os = "linux")]
        DanmakuCommand::Uninstall { contest } => {
            broccoli_feeds::install::uninstall_danmaku(contest)?;
            println!("The danmaku agent for contest {contest} is stopped and removed.");
            Ok(())
        }
    }
}
