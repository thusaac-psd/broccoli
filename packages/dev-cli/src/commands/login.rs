use std::io::Write;
use std::thread;
use std::time::Instant;

use anyhow::{Context, bail};
use clap::Args;
use console::style;

use broccoli_cli_core::api::auth::DeviceCodeResponse;
use broccoli_cli_core::client::{Client, persist_session};
use broccoli_cli_core::config;
use broccoli_cli_core::credentials::CredentialsFile;
use broccoli_cli_core::device::{DevicePoll, Step};
use broccoli_cli_core::server::ServerUrl;

#[derive(Args)]
pub struct LoginArgs {
    /// Server to sign in to. Falls back to $BROCCOLI_URL, the server signed in
    /// to last, `server` in config.toml, then http://localhost:3000.
    #[arg(long, env = "BROCCOLI_URL")]
    pub server: Option<ServerUrl>,

    /// Save this access token (for example one copied from the web UI)
    /// instead of signing in through the browser
    #[arg(long, env = "BROCCOLI_TOKEN", hide_env_values = true)]
    pub token: Option<String>,
}

pub fn run(args: LoginArgs) -> anyhow::Result<()> {
    let server = config::login_server(args.server.as_ref())?;
    if let Some(token) = args.token {
        persist_session(&server, &token)?;
        print_saved(&server);
        return Ok(());
    }
    println!(
        "{}  Requesting device code from {}...",
        style("→").blue().bold(),
        style(&server).cyan()
    );

    let client = Client::anonymous(&server);

    let device_code_resp: DeviceCodeResponse = client
        .request_device_code()
        .context("Failed to connect to server. Is it running?")?;

    println!();
    println!(
        "  Open {} and enter code:",
        style(&device_code_resp.verification_url)
            .underlined()
            .cyan()
    );
    println!();
    println!("    {}", style(&device_code_resp.user_code).bold().yellow());
    println!();

    let _ = open::that(&device_code_resp.verification_url);

    let mut poll = DevicePoll::new(&device_code_resp, Instant::now());

    print!("  Waiting for authorization");
    std::io::stdout().flush().ok();

    while let Some(wait) = poll.next_wait(Instant::now()) {
        thread::sleep(wait);
        print!(".");
        std::io::stdout().flush().ok();

        let response = match client.poll_device_token(&device_code_resp.device_code) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("\n  {e}. Retrying...");
                poll.on_network_error();
                continue;
            }
        };

        match poll.on_response(response) {
            Step::Continue => {}
            Step::Authorized(token) => {
                println!();
                println!();

                persist_session(&server, &token)?;

                print_saved(&server);
                return Ok(());
            }
            Step::Expired => {
                println!();
                bail!("Device code expired. Run `broccoli-dev login` again to get a new code.");
            }
            Step::Denied => {
                println!();
                bail!("Authorization was denied. Run `broccoli-dev login` again.");
            }
            Step::Unexpected(error) => {
                println!();
                bail!("Unexpected error from server: {}", error);
            }
        }
    }

    println!();
    bail!("Timed out waiting for authorization. Run `broccoli-dev login` again.");
}

fn print_saved(server: &ServerUrl) {
    println!(
        "{}  Logged in to {}",
        style("✓").green().bold(),
        style(server).cyan()
    );
    println!(
        "   Credentials saved to {}",
        style(CredentialsFile::default_location().path().display()).dim()
    );
}
