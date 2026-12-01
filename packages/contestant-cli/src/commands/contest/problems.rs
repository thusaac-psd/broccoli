use anyhow::Context;
use clap::Args;
use console::style;

use broccoli_cli_core::api::problem::{ProblemSamplesResponse, SampleCheck};
use broccoli_cli_core::client::Client;
use broccoli_cli_core::ids::{ContestId, ProblemId};
use broccoli_cli_core::{config, resolve};

#[derive(Args)]
pub struct ProblemsArgs {
    /// Contest ID or name (e.g. 3 or "Spring Round"); defaults to the
    /// .broccoli file's, then `contest` in config.toml
    pub contest: Option<String>,

    /// Problem to download (statement + samples): label (A), position (1),
    /// title ("Two Sum"), or #ID
    #[arg(short = 'p', long)]
    pub problem: Option<String>,
}

pub fn run(args: ProblemsArgs) -> anyhow::Result<()> {
    let creds = crate::commands::credentials()?;
    let client = Client::new(creds);
    let cid = resolve::contest_id(
        &client,
        &crate::commands::context::contest_ref(args.contest.as_deref())?,
    )?;

    if let Some(ref problem_ref) = args.problem {
        let problem = resolve::problem(&client, cid, problem_ref)?;
        println!(
            "{}  Problem {}",
            style("→").blue().bold(),
            style(&problem).cyan()
        );
        return download_problem(&client, cid, problem.id);
    }

    println!(
        "{}  Fetching problems for contest {}...",
        style("→").blue().bold(),
        style(&cid).yellow()
    );

    let problems = client
        .list_contest_problems(cid)
        .context("Failed to fetch contest problems")?;

    if problems.is_empty() {
        println!("  No problems found for this contest.");
        return Ok(());
    }

    println!();
    println!(
        "  {}  Problems in contest {}:",
        style("\u{2697}").cyan(),
        style(&cid).yellow()
    );
    println!();

    for p in &problems {
        println!(
            "    {}  {}",
            style(&p.label).yellow().bold(),
            broccoli_cli_core::model::problem_title(p)
        );
    }

    println!();
    println!(
        "  {}",
        style("Download one for offline work: broccoli contest problems <contest> -p <label>")
            .dim()
    );

    Ok(())
}

fn download_problem(
    client: &Client,
    contest: ContestId,
    problem_id: ProblemId,
) -> anyhow::Result<()> {
    println!(
        "{}  Downloading problem {} (contest {})...",
        style("→").blue().bold(),
        style(problem_id).yellow(),
        style(contest).yellow()
    );

    let problem = client
        .get_contest_problem(contest, problem_id)
        .context("Failed to fetch problem statement")?;
    let answer = client
        .get_contest_problem_samples(contest, problem_id)
        .context("Failed to fetch sample test cases")?;

    let statement = format!(
        "# {} (Problem {})\n\n\
         - Time limit: {} ms\n- Memory limit: {} KB\n\n---\n\n{}\n",
        problem.title, problem_id, problem.time_limit, problem.memory_limit, problem.content
    );

    // Offline cache, where `broccoli test --local` looks for samples.
    let cache = config::problem_cache_dir(contest, problem_id);
    write_problem(&cache, &statement, &answer).context("Failed to write the offline cache")?;

    let dir_name = sanitize_dir_name(&problem.title, problem_id);
    let local = std::env::current_dir()
        .context("Failed to read the current directory")?
        .join(&dir_name);
    let existed = local.exists();
    write_problem(&local, &statement, &answer)
        .with_context(|| format!("Failed to write to {}", local.display()))?;

    let statement_path = local.join("statement.md");
    println!(
        "{}  {} statement + {} sample(s) {} {}",
        style("✓").green().bold(),
        if existed { "Refreshed" } else { "Saved" },
        answer.samples.len(),
        if existed { "in" } else { "to" },
        style(quote_if_spaces(&format!("./{}", dir_name))).cyan()
    );
    println!(
        "  Read it:  {}",
        style(format!(
            "vim {}",
            quote_if_spaces(&statement_path.to_string_lossy())
        ))
        .dim()
    );
    println!(
        "  Test it:  {}",
        style(test_hint(contest, problem_id, answer.sample_check)).dim()
    );
    Ok(())
}

/// The command that tests a solution on the problem's samples: `--local`
/// only when its problem type lets the CLI check them, else on the server.
fn test_hint(contest: ContestId, problem_id: ProblemId, sample_check: SampleCheck) -> String {
    let remote = format!(
        "broccoli test <file> -c {} -p '{}'",
        contest,
        broccoli_cli_core::resolve::problem_reference(problem_id)
    );
    if sample_check.checks_locally() {
        format!("{remote} --local")
    } else {
        remote
    }
}

fn write_problem(
    dir: &std::path::Path,
    statement: &str,
    answer: &ProblemSamplesResponse,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("statement.md"), statement)?;
    broccoli_cli_core::samples::write(dir, answer)
}

fn sanitize_dir_name(title: &str, problem_id: ProblemId) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim();
    if cleaned.is_empty() {
        format!("problem-{}", problem_id)
    } else {
        cleaned.to_string()
    }
}

/// Quote paths with whitespace so shell hints stay copy-pasteable.
fn quote_if_spaces(s: &str) -> String {
    if s.chars().any(char::is_whitespace) {
        format!("\"{}\"", s)
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hint offers `--local` only where the CLI can check the samples.
    #[test]
    fn the_test_hint_offers_local_only_where_it_checks() {
        let (contest, problem) = (ContestId::from_server(1), ProblemId::from_server(7));
        assert_eq!(
            test_hint(contest, problem, SampleCheck::StdioDiff),
            "broccoli test <file> -c 1 -p '#7' --local"
        );
        assert_eq!(
            test_hint(contest, problem, SampleCheck::ServerOnly),
            "broccoli test <file> -c 1 -p '#7'"
        );
    }
}
