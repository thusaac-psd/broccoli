use anyhow::Context;
use clap::Args;
use console::style;

use broccoli_cli_core::client::Client;
use broccoli_cli_core::resolve;

use super::{Countdown, OwnTimes, local_time, phase_label, span_minutes};

#[derive(Args)]
pub struct InfoArgs {
    /// Contest ID or name (e.g. 3 or "Spring Round"); defaults to the
    /// .broccoli file's, then `contest` in config.toml
    pub contest: Option<String>,
}

pub fn run(args: InfoArgs) -> anyhow::Result<()> {
    let creds = crate::commands::credentials()?;
    let client = Client::new(creds);
    let cid = resolve::contest_id(
        &client,
        &crate::commands::context::contest_ref(args.contest.as_deref())?,
    )?;

    println!("{}  Fetching contest info...", style("→").blue().bold());

    let contest = client
        .get_contest(cid)
        .context("Failed to fetch contest details")?;

    let my_info = client
        .get_contest_my_info(cid)
        .context("Failed to fetch registration status")?;

    // The viewer's own times: a late start, extra time or a pause of their
    // own moves them from the contest's.
    let own = OwnTimes::of(&contest, Some(&my_info));
    // Counted on the server's clock; without one, the contest's phase stands.
    let now = client.clock().now();
    let phase = now.map_or(contest.phase, |now| own.phase(contest.phase, now));

    // Problems are listed once the contest has started for the viewer.
    let problems = match phase.has_started() {
        true => client
            .list_contest_problems(cid)
            .context("Failed to fetch contest problems")?,
        false => Vec::new(),
    };

    println!();
    println!("  {}", style(&contest.title).bold().underlined());
    println!();
    println!("  Status: {}", style(phase_label(phase)).bold());
    println!("  Start:  {}", local_time(&own.start));
    println!("  End:    {}", local_time(&own.end));

    if let Some(now) = now {
        let countdown = match own.countdown(now) {
            Countdown::StartsIn(span) => Some(format!("starts in {}", span_minutes(span))),
            Countdown::EndsIn(span) => Some(format!("{} remaining", span_minutes(span))),
            Countdown::Paused(span) => Some(format!("paused, {} remaining", span_minutes(span))),
            Countdown::Ended => None,
        };
        if let Some(countdown) = countdown {
            println!("  {}  {}", style("\u{23F1}").cyan(), countdown);
        }
    }

    if my_info.is_registered {
        println!("  {}  Registered", style("\u{2713}").green().bold());
    } else if phase.has_ended() {
        println!("  {}  Not registered", style("\u{2717}").red());
    } else {
        println!(
            "  {}  Not registered: `broccoli contest register {}` registers you",
            style("\u{2717}").red(),
            cid
        );
    }

    if !problems.is_empty() {
        println!();
        println!("  {}", style("Problems:").bold());
        for p in &problems {
            println!(
                "    {}  {} — {}",
                style(&p.label).yellow().bold(),
                style("\u{2022}").dim(),
                broccoli_cli_core::model::problem_title(p)
            );
        }
    }

    Ok(())
}
