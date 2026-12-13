use std::path::PathBuf;

use anyhow::Context;
use clap::Args;
use console::style;

use broccoli_cli_core::client::Client;
use broccoli_cli_core::config;
use broccoli_cli_core::server::ServerUrl;

use super::build::BuildPluginArgs;
use super::read_manifest;
use super::watch::{package_plugin, upload_plugin};

/// Build a plugin once and publish it to a server: every server replica
/// loads it within seconds, with no restart. The hotfix path for a change
/// that touches only a plugin.
#[derive(Args)]
pub struct PublishPluginArgs {
    /// Plugin directory (the one holding plugin.toml)
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Server to publish to. Defaults to the server you last logged in to,
    /// then `server` in config.toml
    #[arg(long, env = "BROCCOLI_URL")]
    pub server: Option<ServerUrl>,

    /// Access token to use instead of the saved login (never refreshed)
    #[arg(long, env = "BROCCOLI_TOKEN", hide_env_values = true)]
    pub token: Option<String>,

    /// Publish the files already built (for example CI's plugin assets)
    /// instead of building first
    #[arg(long)]
    pub no_build: bool,

    /// Run the frontend install command even when node_modules exists
    #[arg(long)]
    pub install: bool,

    /// Write the archive to this file and publish nothing
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
}

pub fn run(args: PublishPluginArgs) -> anyhow::Result<()> {
    let plugin_dir = args
        .path
        .canonicalize()
        .with_context(|| format!("Cannot find directory '{}'", args.path.display()))?;
    let manifest_path = plugin_dir.join("plugin.toml");
    if !manifest_path.exists() {
        return Err(super::not_a_plugin_dir(&plugin_dir));
    }

    // Resolve the login first, so a missing one fails before the build.
    let client = match args.out {
        Some(_) => None,
        None => Some(Client::new(config::resolve_credentials(
            args.server.as_ref(),
            args.token.as_deref(),
        )?)),
    };

    if !args.no_build {
        super::build::run(BuildPluginArgs {
            path: plugin_dir.clone(),
            install: args.install,
            release: true,
        })?;
    }

    let manifest = read_manifest(&manifest_path)?;
    // The archive leaves out a file that is missing, and a plugin without its
    // module would publish and then fail to load on every replica.
    if let Some(server) = manifest.server.as_ref() {
        let entry = plugin_dir.join(&server.entry);
        if !entry.is_file() {
            anyhow::bail!("'{}' is not built; run without --no-build", entry.display());
        }
    }
    let archive = package_plugin(&plugin_dir, &manifest)?;

    if let Some(out) = args.out {
        std::fs::write(&out, &archive)
            .with_context(|| format!("Failed to write '{}'", out.display()))?;
        println!(
            "{}  Wrote {} ({} bytes)",
            style("✓").green().bold(),
            out.display(),
            archive.len()
        );
        return Ok(());
    }

    let client = client.expect("a client unless --out");
    println!(
        "{}  Publishing {} {} to {}...",
        style("→").blue().bold(),
        style(manifest.name.as_str()).cyan(),
        manifest.version,
        style(client.server()).dim()
    );
    upload_plugin(&archive, &client, &mut None)?;
    println!(
        "{}  Published: every server replica loads it within a few seconds",
        style("✓").green().bold()
    );
    Ok(())
}
