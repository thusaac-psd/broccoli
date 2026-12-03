use std::io::{self, Write};

use anyhow::{Context, bail};
use clap::Args;
use console::style;

use broccoli_cli_core::client::Client;
use broccoli_cli_core::ids::{ContestId, ProblemId};
use broccoli_cli_core::resolve;

use super::context::contest_ref as context_contest;

#[derive(Args)]
pub struct ClarificationsArgs {
    #[command(subcommand)]
    pub command: Option<ClarificationsCommand>,
}

#[derive(clap::Subcommand)]
pub enum ClarificationsCommand {
    /// List clarifications for a contest
    #[command(visible_alias = "ls")]
    List(ListArgs),
    /// Ask a clarification for a contest
    #[command(visible_alias = "a", alias = "new")]
    Ask(AskArgs),
}

#[derive(Args)]
pub struct ListArgs {
    /// Contest ID or name (e.g. 3 or "Spring Round"); defaults to the
    /// .broccoli file's, then `contest` in config.toml
    pub contest: Option<String>,
}

#[derive(Args)]
pub struct AskArgs {
    /// The question to ask (prompted interactively if omitted)
    pub message: Option<String>,
    /// Contest ID or name (e.g. 3 or "Spring Round"); defaults to the
    /// .broccoli file's, then `contest` in config.toml
    #[arg(short = 'c', long)]
    pub contest: Option<String>,
    /// The problem it is about: label, position, title or #ID (e.g. A or
    /// #42); omitted for a question about the contest in general
    #[arg(short = 'p', long)]
    pub problem: Option<String>,
}

pub fn run(args: ClarificationsArgs) -> anyhow::Result<()> {
    let creds = crate::commands::credentials()?;
    let client = Client::new(creds);

    match args.command {
        Some(ClarificationsCommand::List(a)) => {
            let cid = resolve::contest_id(&client, &context_contest(a.contest.as_deref())?)?;
            list(&client, cid)
        }
        Some(ClarificationsCommand::Ask(a)) => {
            let cid = resolve::contest_id(&client, &context_contest(a.contest.as_deref())?)?;
            let problem = a
                .problem
                .as_deref()
                .map(|p| resolve::problem(&client, cid, p).map(|p| p.id))
                .transpose()?;
            ask(&client, cid, a.message, problem)
        }
        None => {
            anyhow::bail!(
                "Usage: broccoli clarifications list [contest] | ask [message] [-c contest] [-p problem]"
            );
        }
    }
}

fn list(client: &Client, contest: ContestId) -> anyhow::Result<()> {
    println!(
        "{}  Clarifications for contest {}:\n",
        style("→").blue().bold(),
        contest
    );

    let resp = client
        .list_clarifications(contest)
        .context("Failed to fetch clarifications")?;

    if resp.data.is_empty() {
        println!("  No clarifications yet.");
        return Ok(());
    }

    for c in &resp.data {
        let kind = match c.clarification_type.as_str() {
            "announcement" => style("[announcement]").yellow().bold(),
            "question" => style("[question]").cyan(),
            other => style(other).dim(),
        };
        let resolved = if c.resolved {
            style(" ✓ answered").green()
        } else {
            style(" • open").dim()
        };
        println!(
            "  {} {}{}",
            style(format!("#{}", c.id)).bold(),
            kind,
            resolved
        );
        println!(
            "    {}: {}",
            style(author_label(&c.author_name)).dim(),
            c.content
        );
        for reply in &c.replies {
            println!(
                "    {} {}: {}",
                style("↳").green(),
                style(author_label(&reply.author_name)).green(),
                reply.content
            );
        }
        println!();
    }
    Ok(())
}

fn ask(
    client: &Client,
    contest: ContestId,
    message: Option<String>,
    problem: Option<ProblemId>,
) -> anyhow::Result<()> {
    let content = match message {
        Some(m) => m,
        None => {
            print!("{} Your question: ", style("?").cyan().bold());
            io::stdout().flush().ok();
            let mut line = String::new();
            io::stdin()
                .read_line(&mut line)
                .context("Failed to read question")?;
            line.trim().to_string()
        }
    };

    if content.is_empty() {
        bail!("No question provided.");
    }
    // `clar ask "Spring Round"` reads as naming the contest, not asking it
    // something; posting that would publish the contest's name as a question.
    if let Some(named) = resolve::contest_named(client, &content)? {
        bail!(
            "'{}' names contest #{} ({}), so it is not sent as a question. Ask with \
             `broccoli clarifications ask \"<question>\" -c {}`.",
            content.trim(),
            named.id,
            named.title,
            named.id
        );
    }

    let created = client
        .create_clarification(contest, &content, problem)
        .context("Failed to submit clarification")?;

    println!(
        "{}  Clarification submitted (#{}). Watch for a reply with `broccoli clarifications list {}`.",
        style("✓").green().bold(),
        created.id,
        contest
    );
    Ok(())
}

/// The name shown for a clarification's author: the server leaves it out of a
/// question someone else asked.
pub(crate) fn author_label(name: &Option<String>) -> &str {
    name.as_deref().unwrap_or("a contestant")
}
