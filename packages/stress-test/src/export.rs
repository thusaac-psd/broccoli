//! A contest export read for `replay --export`: who submitted what, when,
//! and the verdict it got, with a stand-in program for each submission that
//! reaches that verdict again.
//!
//! The export is a directory holding `manifest.tsv`, one row per submission
//! with the columns `submission`, `team`, `problem`, `language`, `minute`
//! (contest time) and `verdict`. A replay of it judges the stand-ins, not the
//! submitted sources: the verdicts, and when they arrive, are the ones the
//! contest had, on any worker. A submission the export marks `Pending` was
//! never judged and is not made again.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, bail, ensure};

use crate::dto::Verdict;

/// One row of the manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub submission: String,
    pub team: String,
    pub problem: String,
    /// Contest minutes from the start.
    pub minute: f64,
    /// None for a submission never judged.
    pub verdict: Option<Verdict>,
}

/// Reads `manifest.tsv` from `dir`, in the order it lists submissions.
pub fn read(dir: &Path) -> anyhow::Result<Vec<Row>> {
    let path = dir.join("manifest.tsv");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    parse(&text).with_context(|| format!("reading {}", path.display()))
}

/// The rows of a manifest's text.
pub fn parse(text: &str) -> anyhow::Result<Vec<Row>> {
    let mut lines = text.lines().enumerate();
    let Some((_, header)) = lines.next() else {
        bail!("the manifest is empty");
    };
    let columns: Vec<&str> = header.split('\t').collect();
    let column = |name: &str| {
        columns
            .iter()
            .position(|c| *c == name)
            .with_context(|| format!("the manifest has no `{name}` column"))
    };
    let (submission, team, problem, minute, verdict) = (
        column("submission")?,
        column("team")?,
        column("problem")?,
        column("minute")?,
        column("verdict")?,
    );
    let mut rows = Vec::new();
    for (index, line) in lines {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let field = |at: usize| {
            fields
                .get(at)
                .copied()
                .with_context(|| format!("line {} has too few columns", index + 1))
        };
        let at: f64 = field(minute)?
            .parse()
            .with_context(|| format!("line {}: the minute is not a number", index + 1))?;
        ensure!(
            at.is_finite() && at >= 0.0,
            "line {}: the minute is before the start",
            index + 1
        );
        rows.push(Row {
            submission: field(submission)?.to_owned(),
            team: field(team)?.to_owned(),
            problem: field(problem)?.to_owned(),
            minute: at,
            verdict: verdict_named(field(verdict)?)
                .with_context(|| format!("line {}", index + 1))?,
        });
    }
    Ok(rows)
}

/// The verdict a manifest names, none for `Pending`.
fn verdict_named(name: &str) -> anyhow::Result<Option<Verdict>> {
    Ok(Some(match name {
        "Pending" => return Ok(None),
        "Accepted" => Verdict::Accepted,
        "WrongAnswer" => Verdict::WrongAnswer,
        "TimeLimitExceeded" => Verdict::TimeLimitExceeded,
        "MemoryLimitExceeded" => Verdict::MemoryLimitExceeded,
        "RuntimeError" => Verdict::RuntimeError,
        other => bail!("the verdict `{other}` has no stand-in"),
    }))
}

/// Penalty minutes per rejected submission before a problem's first
/// accepted one.
const PENALTY_MINUTES: u64 = 20;

/// The teams in their final order: most problems solved, then least
/// penalty time (the whole minutes to each first accepted submission, and 20
/// for each rejected one before it), then the earlier last solve, then by
/// name. A team that never submitted is not in the export.
pub fn final_order(rows: &[Row]) -> Vec<String> {
    #[derive(Default)]
    struct Problem {
        rejected: u64,
        solved_at: Option<u64>,
    }
    let mut teams: BTreeMap<&str, HashMap<&str, Problem>> = BTreeMap::new();
    let mut ordered: Vec<&Row> = rows.iter().collect();
    ordered.sort_by(|a, b| a.minute.total_cmp(&b.minute));
    for row in ordered {
        let problem = teams
            .entry(&row.team)
            .or_default()
            .entry(&row.problem)
            .or_default();
        if problem.solved_at.is_some() {
            continue;
        }
        match &row.verdict {
            Some(Verdict::Accepted) => problem.solved_at = Some(row.minute as u64),
            Some(_) => problem.rejected += 1,
            None => {}
        }
    }
    let mut standing: Vec<(usize, u64, u64, &str)> = teams
        .iter()
        .map(|(team, problems)| {
            let solved: Vec<&Problem> = problems
                .values()
                .filter(|p| p.solved_at.is_some())
                .collect();
            let penalty = solved
                .iter()
                .map(|p| p.solved_at.unwrap_or(0) + PENALTY_MINUTES * p.rejected)
                .sum();
            let last = solved.iter().filter_map(|p| p.solved_at).max().unwrap_or(0);
            (solved.len(), penalty, last, *team)
        })
        .collect();
    standing.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.cmp(&b.1))
            .then(a.2.cmp(&b.2))
            .then(a.3.cmp(b.3))
    });
    standing
        .into_iter()
        .map(|(.., team)| team.to_owned())
        .collect()
}

/// The longest wait a stand-in adds, in contest time: the far tail of the
/// archive's judging times, past which a wait would outlast the wall limit.
pub const LATENCY_CAP: Duration = Duration::from_secs(10);

/// The archive's judging time, from a submission to its verdict: log-normal,
/// with a median of 1.8 s and 90% under 4.7 s over the contest, and slower
/// in its freeze hour, from `FREEZE_FROM_MINUTE`: a median of 2.6 s and 90%
/// under 6.4 s.
const LATENCY_MEDIAN_S: f64 = 1.8;
const LATENCY_P90_S: f64 = 4.7;
const FREEZE_LATENCY_MEDIAN_S: f64 = 2.6;
const FREEZE_LATENCY_P90_S: f64 = 6.41;
/// The contest minute the archive's freeze hour starts.
pub const FREEZE_FROM_MINUTE: f64 = 240.0;
/// The standard normal's 90th percentile.
const Z_90: f64 = 1.281_551_565_545;

/// How long the contest took to judge submission `index`, made at contest
/// minute `minute`: drawn from the archive's distribution for that part of
/// the contest, the same for the same index on every run, and at most
/// [`LATENCY_CAP`].
pub fn latency(index: u64, minute: f64) -> Duration {
    let (median, p90) = if minute >= FREEZE_FROM_MINUTE {
        (FREEZE_LATENCY_MEDIAN_S, FREEZE_LATENCY_P90_S)
    } else {
        (LATENCY_MEDIAN_S, LATENCY_P90_S)
    };
    let mu = median.ln();
    let sigma = (p90.ln() - mu) / Z_90;
    let mut state = index;
    let u1 = unit(splitmix(&mut state)).max(f64::MIN_POSITIVE);
    let u2 = unit(splitmix(&mut state));
    let z = (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos();
    Duration::from_secs_f64((mu + sigma * z).exp()).min(LATENCY_CAP)
}

fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A number in [0, 1) from the top 53 bits.
fn unit(bits: u64) -> f64 {
    (bits >> 11) as f64 / (1u64 << 53) as f64
}

/// The language the stand-ins are written in, and their file.
pub const LANGUAGE: &str = "python3";
pub const FILENAME: &str = "solution.py";
/// What the stand-in problems' one test expects.
pub const EXPECTED: &str = "ok\n";
/// The stand-in problems' memory limit, which the memory stand-in claims
/// twice over.
pub const MEMORY_LIMIT_KB: i32 = 65_536;

/// The stand-in problems' time limit at `speed`: half the longest wait plus
/// half a second for the interpreter, so with the wall limit at its default
/// of three times the time limit, or at least twice it, every wait ends
/// before the wall limit does.
pub fn time_limit_ms(speed: f64) -> i32 {
    let longest = LATENCY_CAP.div_f64(speed) + Duration::from_millis(500);
    longest.as_millis().div_ceil(2) as i32
}

/// The stand-in for a submission judged `verdict` after `wait`: it sleeps
/// `wait`, which costs no CPU time, then acts out the verdict. A time limit
/// stand-in sleeps on until the wall limit stops it, and a memory one claims
/// twice [`MEMORY_LIMIT_KB`], which isolate stops as a memory limit; the mock
/// sandbox enforces no memory limit, so there it exits as a runtime error.
pub fn stand_in(submission: &str, verdict: &Verdict, wait: Duration) -> String {
    let act = match verdict {
        Verdict::Accepted => "print(\"ok\")".to_owned(),
        Verdict::WrongAnswer => "print(\"no\")".to_owned(),
        Verdict::TimeLimitExceeded => "time.sleep(86400)".to_owned(),
        Verdict::MemoryLimitExceeded => format!(
            "claimed = bytearray({})\nsys.exit(1)",
            2 * MEMORY_LIMIT_KB as u64 * 1024
        ),
        _ => "sys.exit(1)".to_owned(),
    };
    format!(
        "# {submission}\nimport sys\nimport time\ntime.sleep({:.3})\n{act}\n",
        wait.as_secs_f64()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "submission\tteam\tproblem\tlanguage\tminute\tverdict\tpath\n\
        S1\tT1\tA\tcpp\t3.5\tWrongAnswer\tsources/A/T1/S1.cpp\n\
        S2\tT2\tA\tcpp\t4\tAccepted\tsources/A/T2/S2.cpp\n\
        S3\tT1\tA\tcpp\t9.9\tAccepted\tsources/A/T1/S3.cpp\n\
        S4\tT3\tB\tpython3\t12\tPending\tsources/B/T3/S4.py\n";

    #[test]
    fn a_manifest_row_names_its_team_problem_minute_and_verdict() {
        let rows = parse(MANIFEST).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[0],
            Row {
                submission: "S1".into(),
                team: "T1".into(),
                problem: "A".into(),
                minute: 3.5,
                verdict: Some(Verdict::WrongAnswer),
            }
        );
        assert_eq!(rows[3].verdict, None);
    }

    #[test]
    fn a_manifest_without_a_column_says_which() {
        let error = parse("submission\tteam\tproblem\tminute\n").unwrap_err();
        assert!(format!("{error:#}").contains("`verdict`"));
    }

    #[test]
    fn a_verdict_with_no_stand_in_is_refused() {
        let text = "submission\tteam\tproblem\tminute\tverdict\nS1\tT1\tA\t1\tCompileError\n";
        assert!(format!("{:#}", parse(text).unwrap_err()).contains("CompileError"));
    }

    #[test]
    fn the_final_order_counts_solves_then_penalty_with_twenty_per_rejection() {
        // T1 solved A at 9 with one rejection: 29. T2 solved A at 4: 4.
        // T3 has only a submission never judged.
        let rows = parse(MANIFEST).unwrap();
        assert_eq!(final_order(&rows), ["T2", "T1", "T3"]);
    }

    #[test]
    fn a_submission_after_the_solve_adds_no_penalty() {
        let text = "submission\tteam\tproblem\tminute\tverdict\n\
            S1\tT1\tA\t5\tAccepted\n\
            S2\tT1\tA\t6\tWrongAnswer\n\
            S3\tT2\tA\t10\tAccepted\n";
        assert_eq!(final_order(&parse(text).unwrap()), ["T1", "T2"]);
    }

    /// The median and 90th percentile of 20,000 draws at `minute`.
    fn spread(minute: f64) -> (f64, f64) {
        let mut times: Vec<f64> = (0..20_000)
            .map(|i| latency(i, minute).as_secs_f64())
            .collect();
        times.sort_by(f64::total_cmp);
        assert!(times.iter().all(|&t| t > 0.0 && t <= 10.0));
        (times[times.len() / 2], times[times.len() * 9 / 10])
    }

    #[test]
    fn judging_times_follow_the_archive() {
        let (median, p90) = spread(0.0);
        assert!((median - 1.8).abs() < 0.1, "median {median}");
        assert!((p90 - 4.7).abs() < 0.3, "p90 {p90}");
        assert_eq!(latency(7, 0.0), latency(7, 0.0));
    }

    #[test]
    fn the_freeze_hour_is_judged_slower_as_it_was() {
        let (median, p90) = spread(FREEZE_FROM_MINUTE);
        assert!((median - 2.6).abs() < 0.15, "median {median}");
        assert!((p90 - 6.41).abs() < 0.4, "p90 {p90}");
        // The minute before the freeze is judged as the rest of the contest.
        assert_eq!(latency(7, FREEZE_FROM_MINUTE - 0.01), latency(7, 0.0));
        assert!(latency(7, FREEZE_FROM_MINUTE) > latency(7, 0.0));
    }

    #[test]
    fn every_wait_ends_before_the_wall_limit() {
        for speed in [1.0, 4.0, 20.0] {
            let limit = time_limit_ms(speed) as f64 / 1000.0;
            let wait = LATENCY_CAP.div_f64(speed).as_secs_f64();
            assert!(wait + 0.5 <= 2.0 * limit, "at {speed}x");
        }
        assert_eq!(time_limit_ms(20.0), 500);
    }

    #[test]
    fn a_stand_in_sleeps_then_acts_out_its_verdict() {
        let wait = Duration::from_millis(1_250);
        let accepted = stand_in("S1", &Verdict::Accepted, wait);
        assert!(accepted.contains("time.sleep(1.250)\nprint(\"ok\")"));
        assert!(stand_in("S1", &Verdict::WrongAnswer, wait).contains("print(\"no\")"));
        assert!(stand_in("S1", &Verdict::RuntimeError, wait).ends_with("sys.exit(1)\n"));
        assert!(stand_in("S1", &Verdict::TimeLimitExceeded, wait).contains("sleep(86400)"));
        assert!(
            stand_in("S1", &Verdict::MemoryLimitExceeded, wait).contains("bytearray(134217728)")
        );
    }
}
