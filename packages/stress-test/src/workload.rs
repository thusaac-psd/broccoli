//! `broccoli-stress-test workload`: a whole contest day, run from a
//! scenario's data alone.
//!
//! The scenario declares the problems (test data, uploaded config blobs and
//! plugin config), the contests (their types, problems, contest and
//! contest-problem config, and how many contestants each enrolls), the
//! solutions with the verdicts they must get and their weights in the mix,
//! and when submissions arrive (`[arrivals]`). The run creates all of it on
//! the server, enrolls the contestants, replays the arrivals, scaled by
//! `--time-scale`, as submissions from seeded picks of contest, contestant,
//! problem and solution, and checks every submission's verdict.
//!
//! Contestant `i` is one user in every contest that enrolls at least `i + 1`
//! contestants, as a contestant takes part in several contests of a day.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail, ensure};
use clap::Args;
use hdrhistogram::Histogram;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde::Serialize;
use tokio::sync::{Mutex, Semaphore};

use crate::bootstrap::{
    build_create_contest_request, contest_label, create_problem_from_spec, resolve_contest_type,
    resolve_practice_type, resolve_problem_type,
};
use crate::cli::AdminCreds;
use crate::client::{AuthCreds, Client, Meter, Pace};
use crate::dto::{
    AddContestProblemRequest, BulkAddParticipantsRequest, CreateUserEntry, SubmissionStatus,
    Verdict,
};
use crate::scenarios::{Arrivals, ContestSpec, Scenario, ScenarioSet};

#[derive(Args, Debug, Clone)]
pub struct WorkloadArgs {
    /// Base URL of the server (e.g. `http://localhost:3000`).
    #[arg(long)]
    pub url: String,
    #[command(flatten)]
    pub admin: AdminCreds,
    /// The scenario directory: a `scenario.toml` with `[[contest]]` and
    /// `[arrivals]` and the files it names.
    #[arg(long, value_name = "DIR")]
    pub scenario: PathBuf,
    /// Real seconds per modeled second: `0.01` runs a five-hour contest's
    /// arrivals in three minutes.
    #[arg(long, default_value_t = 1.0)]
    pub time_scale: f64,
    /// The seed of the mix. Defaults to the scenario's, else 0.
    #[arg(long)]
    pub seed: Option<u64>,
    /// Submissions in flight at once, each from submit to its verdict.
    #[arg(long, default_value_t = 256)]
    pub concurrency: usize,
    /// Seconds a submission may take to reach its verdict.
    #[arg(long, default_value_t = 600)]
    pub per_job_timeout: u64,
    /// Keep the created contests and problems after the run.
    #[arg(long, default_value_t = false)]
    pub keep_fixtures: bool,
    /// Write the summary as JSON here.
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
    #[command(flatten)]
    pub limits: Limits,
}

/// What a run may cut from the scenario, for a smaller server or a sandbox
/// that does not enforce every limit. Nothing is cut by default.
#[derive(Args, Debug, Clone, Default)]
pub struct Limits {
    /// Enroll at most this many contestants in each contest.
    #[arg(long)]
    pub max_contestants: Option<u32>,
    /// Submit at most this many of the arrivals, spread evenly over the
    /// modeled contest so its bursts keep their shape.
    #[arg(long)]
    pub max_arrivals: Option<u64>,
    /// A verdict the sandbox does not give reliably (repeatable): the
    /// solutions expected to get it are left out, and another solution that
    /// gets it is counted as tolerated, not as a mismatch. The mock sandbox
    /// enforces only a step's wall-clock limit, so on it
    /// `TimeLimitExceeded` and `MemoryLimitExceeded` are both unreliable: a
    /// solution meant to exceed a limit may finish, and one meant to finish
    /// may run out of wall time on a busy machine.
    #[arg(long, value_name = "VERDICT")]
    pub unreliable: Vec<String>,
}

impl Limits {
    fn contestants(&self, contest: &ContestSpec) -> u32 {
        self.max_contestants
            .map_or(contest.contestants, |max| contest.contestants.min(max))
    }

    fn skips(&self, case: &Scenario) -> bool {
        self.is_unreliable(case.expected_verdict.as_ref())
    }

    /// Whether `verdict` is one of the run's unreliable verdicts.
    fn is_unreliable(&self, verdict: Option<&Verdict>) -> bool {
        verdict.is_some_and(|verdict| {
            let name = serde_json::to_value(verdict).ok();
            self.unreliable
                .iter()
                .any(|unreliable| name.as_ref().and_then(|v| v.as_str()) == Some(unreliable))
        })
    }

    /// Whether a submission of `case` that ended as `status` with `verdict`
    /// got an unreliable verdict in place of its expected one.
    fn tolerates(&self, status: SubmissionStatus, verdict: Option<&Verdict>) -> bool {
        status == SubmissionStatus::Judged && self.is_unreliable(verdict)
    }
}

/// One arriving submission: when, in which contest, from whom, of what.
#[derive(Debug, Clone, Copy)]
pub struct Arrival {
    /// Modeled seconds from the contest's start.
    pub at_s: f64,
    /// Index into the scenario's contests.
    pub contest: usize,
    /// The contestant's index in the shared pool.
    pub contestant: u32,
    pub case: &'static Scenario,
}

impl PartialEq for Arrival {
    fn eq(&self, other: &Self) -> bool {
        (self.at_s, self.contest, self.contestant, self.case.id)
            == (other.at_s, other.contest, other.contestant, other.case.id)
    }
}

/// Every arrival of `set`, in order: the arrival times from `[arrivals]`,
/// and for each a contest by weight, one of its contestants, one of its
/// problems and one of that problem's solutions by weight, all drawn from a
/// generator seeded with `seed`.
pub fn plan(set: &ScenarioSet, seed: u64, limits: &Limits) -> anyhow::Result<Vec<Arrival>> {
    let arrivals: &Arrivals = set
        .arrivals
        .ok_or_else(|| anyhow!("the scenario declares no [arrivals]"))?;
    ensure!(
        !set.contests.is_empty(),
        "the scenario declares no [[contest]]"
    );
    let mut weighted_contests = Vec::new();
    for (index, contest) in set.contests.iter().enumerate() {
        ensure!(
            limits.contestants(contest) > 0,
            "contest `{}` enrolls no contestant",
            contest.id
        );
        if contest.weight > 0 {
            weighted_contests.push((index, contest.weight));
        }
    }
    ensure!(!weighted_contests.is_empty(), "every contest has weight 0");
    let mut solutions: HashMap<&str, Vec<(&'static Scenario, u32)>> = HashMap::new();
    for case in set
        .cases
        .iter()
        .filter(|case| case.load_weight > 0 && !limits.skips(case))
    {
        solutions
            .entry(case.problem.id)
            .or_default()
            .push((case, case.load_weight));
    }
    for contest in set.contests {
        for problem in contest.problems {
            ensure!(
                solutions.contains_key(problem),
                "problem `{problem}` of contest `{}` has no solution of weight above 0",
                contest.id
            );
        }
    }

    let mut rng = StdRng::seed_from_u64(seed);
    let total = arrivals.total();
    let step = limits
        .max_arrivals
        .map_or(1, |max| total.div_ceil(max.max(1)).max(1));
    let mut out = Vec::with_capacity((total / step) as usize + 1);
    for index in (0..total).step_by(step as usize) {
        let contest_index = *pick(&mut rng, &weighted_contests);
        let contest = &set.contests[contest_index];
        let problem = contest.problems[rng.random_range(0..contest.problems.len())];
        let case = *pick(&mut rng, &solutions[problem]);
        out.push(Arrival {
            at_s: arrivals.at(index),
            contest: contest_index,
            contestant: rng.random_range(0..limits.contestants(contest)),
            case,
        });
    }
    Ok(out)
}

/// One of `items`, each drawn in proportion to its weight.
fn pick<'a, T>(rng: &mut StdRng, items: &'a [(T, u32)]) -> &'a T {
    let total: u64 = items.iter().map(|(_, weight)| u64::from(*weight)).sum();
    let mut at = rng.random_range(0..total);
    for (item, weight) in items {
        if at < u64::from(*weight) {
            return item;
        }
        at -= u64::from(*weight);
    }
    unreachable!("the draw is below the total weight")
}

/// What a run found, per solution and over all.
#[derive(Debug, Default, Serialize)]
pub struct Summary {
    pub submitted: u64,
    pub passed: u64,
    /// The submissions that got one of `--unreliable`'s verdicts in place
    /// of their expected one.
    pub tolerated: u64,
    pub mismatched: u64,
    /// The mismatches whose verdict is `SystemError`.
    pub system_errors: u64,
    pub errors: u64,
    /// Submit to verdict as a contestant sees it, polling at the web app's
    /// pace ([`Pace::CONTESTANT`]), in milliseconds.
    pub latency_ms_p50: u64,
    pub latency_ms_p95: u64,
    pub latency_ms_max: u64,
    /// How late the latest submission went out after its scaled arrival
    /// time, waiting for `--concurrency` to free a slot, in milliseconds.
    pub submit_lag_ms_max: u64,
    pub wall_s: f64,
    /// Verdicts reached per real second over the run.
    pub verdicts_per_s: f64,
    /// The same, per phase of `[arrivals]`.
    pub phases: Vec<PhaseSummary>,
    /// Requests the server answered busy (503) and that were sent again.
    pub busy_retries: u64,
    /// Polls that found a submission's outcome withheld because a plugin
    /// could not decide on it right now.
    pub outage_polls: u64,
    /// Per solution id: submitted, passed.
    pub by_solution: BTreeMap<String, (u64, u64)>,
    /// The first mismatches and errors, each a line.
    pub failures: Vec<String>,
}

/// What one phase of `[arrivals]` found.
#[derive(Debug, Default, Serialize)]
pub struct PhaseSummary {
    /// The phase's end, in modeled seconds.
    pub until_s: f64,
    /// Its modeled arrival rate, per second.
    pub rate: f64,
    pub submitted: u64,
    pub latency_ms_p50: u64,
    pub latency_ms_p95: u64,
    pub latency_ms_max: u64,
    pub submit_lag_ms_max: u64,
}

const FAILURES_KEPT: usize = 50;

/// Runs the workload; the exit code is 0 when every submission got its
/// expected verdict.
pub async fn run(args: WorkloadArgs) -> u8 {
    match execute(args).await {
        Ok(summary) => {
            print_summary(&summary);
            u8::from(summary.mismatched + summary.errors > 0)
        }
        Err(e) => {
            eprintln!("workload: error: {e:#}");
            2
        }
    }
}

fn print_summary(summary: &Summary) {
    println!(
        "workload: {} submitted, {} passed, {} tolerated, {} mismatched ({} SystemError), {} errors \
         in {:.1}s ({:.2} verdicts/s); verdict latency p50 {} ms, p95 {} ms, max {} ms; \
         submit lag max {} ms; {} busy answers retried, {} polls withheld by a plugin outage",
        summary.submitted,
        summary.passed,
        summary.tolerated,
        summary.mismatched,
        summary.system_errors,
        summary.errors,
        summary.wall_s,
        summary.verdicts_per_s,
        summary.latency_ms_p50,
        summary.latency_ms_p95,
        summary.latency_ms_max,
        summary.submit_lag_ms_max,
        summary.busy_retries,
        summary.outage_polls,
    );
    for phase in &summary.phases {
        println!(
            "  phase until {}s at {}/s: {} submitted; latency p50 {} ms, p95 {} ms, max {} ms; \
             submit lag max {} ms",
            phase.until_s,
            phase.rate,
            phase.submitted,
            phase.latency_ms_p50,
            phase.latency_ms_p95,
            phase.latency_ms_max,
            phase.submit_lag_ms_max,
        );
    }
    for (solution, (submitted, passed)) in &summary.by_solution {
        println!("  {solution}: {passed}/{submitted}");
    }
    for failure in &summary.failures {
        println!("  FAIL {failure}");
    }
}

/// The contests and problems a run created, by scenario index and id.
pub struct Fixtures {
    pub contest_ids: Vec<i32>,
    pub contest_types: Vec<String>,
    pub problem_ids: HashMap<&'static str, i32>,
}

/// Runs the workload and returns its summary, the verdicts checked but not
/// printed.
pub async fn execute(args: WorkloadArgs) -> anyhow::Result<Summary> {
    ensure!(args.time_scale >= 0.0, "--time-scale is not negative");
    let set = ScenarioSet::load(&args.scenario)?;
    let seed = args.seed.or(set.seed).unwrap_or(0);
    let arrivals = plan(&set, seed, &args.limits)?;
    let creds = args.admin.auth().map_err(|e| anyhow!(e))?;
    let admin = Client::new(args.url.clone(), creds).await?;

    let fixtures = create_fixtures(&admin, &set, &args.limits).await?;
    let result = replay(&admin, &set, &fixtures, &arrivals, &args).await;
    if !args.keep_fixtures {
        for id in &fixtures.contest_ids {
            let _ = admin.delete_contest(*id).await;
        }
        for id in fixtures.problem_ids.values() {
            let _ = admin.delete_problem(*id).await;
        }
    }
    let summary = result?;
    if let Some(out) = &args.out {
        std::fs::write(out, serde_json::to_vec_pretty(&summary)?)
            .with_context(|| format!("write {}", out.display()))?;
    }
    Ok(summary)
}

/// Creates the scenario's problems once each, then each contest with its
/// problems, its config and its contestants.
pub async fn create_fixtures(
    admin: &Client,
    set: &ScenarioSet,
    limits: &Limits,
) -> anyhow::Result<Fixtures> {
    let registries = admin.list_registries().await?;
    let problem_type = match set
        .problems
        .iter()
        .all(|problem| problem.problem_type.is_some())
    {
        true => String::new(),
        false => resolve_problem_type(&registries, set.problem_type)?,
    };
    let contest_types = set
        .contests
        .iter()
        .map(|contest| {
            resolve_contest_type(&registries, contest.contest_type.or(set.contest_type))
                .map_err(|e| anyhow!("contest `{}`: {e}", contest.id))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    let mut problem_ids = HashMap::new();
    for problem in set.problems {
        // A problem's own default contest type: the first contest holding it
        // whose type judges practice, else one that does.
        let holder = set
            .contests
            .iter()
            .position(|contest| contest.problems.contains(&problem.id));
        let practice = resolve_practice_type(
            &registries,
            holder.map_or("", |index| contest_types[index].as_str()),
        )?;
        let id = create_problem_from_spec(admin, problem, &practice, &problem_type)
            .await
            .with_context(|| format!("create problem `{}`", problem.id))?;
        problem_ids.insert(problem.id, id);
    }

    let now = admin.server_now().await?;
    let mut contest_ids = Vec::new();
    let mut enrolled = 0u32;
    for (contest, contest_type) in set.contests.iter().zip(&contest_types) {
        let mut request = build_create_contest_request(contest_type, now);
        request.title = format!("stress-test:{}:{}", contest.id, contest.title);
        let created = admin.create_contest(&request).await?;
        for (index, problem) in contest.problems.iter().enumerate() {
            admin
                .add_problem_to_contest(
                    created.id,
                    &AddContestProblemRequest {
                        problem_id: problem_ids[problem],
                        label: contest_label(index),
                        position: None,
                    },
                )
                .await?;
        }
        write_contest_configs(admin, contest, created.id, &problem_ids).await?;
        let contestants = limits.contestants(contest);
        enroll(admin, created.id, contestants, enrolled).await?;
        enrolled = enrolled.max(contestants);
        contest_ids.push(created.id);
    }
    Ok(Fixtures {
        contest_ids,
        contest_types,
        problem_ids,
    })
}

async fn write_contest_configs(
    admin: &Client,
    contest: &ContestSpec,
    contest_id: i32,
    problem_ids: &HashMap<&'static str, i32>,
) -> anyhow::Result<()> {
    for config in contest.configs {
        let scope = match config.problem {
            Some(problem) => format!(
                "/api/v1/contests/{contest_id}/problems/{}",
                problem_ids[problem]
            ),
            None => format!("/api/v1/contests/{contest_id}"),
        };
        let value = crate::scenarios::substitute(&config.value, &HashMap::new())
            .with_context(|| format!("contest `{}`", contest.id))?;
        admin
            .put_config(&scope, config.plugin, config.namespace, &value)
            .await
            .with_context(|| {
                format!(
                    "contest `{}`: config {}/{}",
                    contest.id, config.plugin, config.namespace
                )
            })?;
    }
    Ok(())
}

/// The users a bulk enrollment creates or names at once.
const ENROLL_BATCH: u32 = 500;

/// Enrolls contestants `0..count` in the contest: those below `existing`
/// were created for an earlier contest and are added by name, the rest are
/// created here.
async fn enroll(admin: &Client, contest_id: i32, count: u32, existing: u32) -> anyhow::Result<()> {
    let run_id = admin.run_id().to_string();
    let mut from = 0;
    while from < count {
        let to = (from + ENROLL_BATCH).min(count);
        let mut request = BulkAddParticipantsRequest {
            usernames: Vec::new(),
            create_users: Vec::new(),
        };
        for index in from..to {
            if index < existing {
                request.usernames.push(contestant_username(&run_id, index));
            } else {
                request.create_users.push(CreateUserEntry {
                    username: contestant_username(&run_id, index),
                    display_name: None,
                    password: Some(contestant_password(&run_id, index)),
                });
            }
        }
        let response = admin.bulk_add_participants(contest_id, &request).await?;
        if !response.not_found.is_empty() {
            bail!(
                "enrolling contestants found no user named {}",
                response.not_found.join(", ")
            );
        }
        from = to;
    }
    Ok(())
}

pub(crate) fn contestant_username(run_id: &str, index: u32) -> String {
    let sanitized: String = run_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(16)
        .collect();
    format!("st{sanitized}_{index:05}")
}

pub(crate) fn contestant_password(run_id: &str, index: u32) -> String {
    format!("BroccoliStress_{run_id}_{index}")
}

/// Each contestant's client, signed in on its first submission.
#[derive(Clone)]
struct Contestants {
    base_url: String,
    run_id: String,
    meter: Arc<Meter>,
    signed_in: Arc<Mutex<HashMap<u32, Arc<tokio::sync::OnceCell<Client>>>>>,
}

impl Contestants {
    async fn get(&self, index: u32) -> anyhow::Result<Client> {
        let cell = self
            .signed_in
            .lock()
            .await
            .entry(index)
            .or_default()
            .clone();
        let client = cell
            .get_or_try_init(|| {
                Client::new_with_meter(
                    self.base_url.clone(),
                    AuthCreds::UsernamePassword {
                        username: contestant_username(&self.run_id, index),
                        password: contestant_password(&self.run_id, index),
                    },
                    format!("{}-u{index}", self.run_id),
                    self.meter.clone(),
                )
            })
            .await?;
        Ok(client.clone())
    }
}

/// Submits each arrival at its scaled time, as its contestant, at most
/// `args.concurrency` at once, and checks the verdict it reaches, tolerating
/// `args.limits`' unreliable verdicts.
pub async fn replay(
    admin: &Client,
    set: &ScenarioSet,
    fixtures: &Fixtures,
    arrivals: &[Arrival],
    args: &WorkloadArgs,
) -> anyhow::Result<Summary> {
    let timeout = Duration::from_secs(args.per_job_timeout);
    let contestants = Contestants {
        base_url: admin.base_url().to_string(),
        run_id: admin.run_id().to_string(),
        meter: admin.meter().clone(),
        signed_in: Arc::default(),
    };
    let permits = Arc::new(Semaphore::new(args.concurrency.max(1)));
    let started = Instant::now();
    let mut tasks = tokio::task::JoinSet::new();
    for arrival in arrivals.iter().copied() {
        let due = started + Duration::from_secs_f64(arrival.at_s * args.time_scale);
        tokio::time::sleep_until(due.into()).await;
        let permit = permits.clone().acquire_owned().await?;
        let lag = due.elapsed();
        let contestants = contestants.clone();
        let contest_id = fixtures.contest_ids[arrival.contest];
        let contest_type = fixtures.contest_types[arrival.contest].clone();
        let problem_id = fixtures.problem_ids[arrival.case.problem.id];
        tasks.spawn(async move {
            let _permit = permit;
            let outcome = async {
                let client = contestants.get(arrival.contestant).await?;
                let submitted_at = Instant::now();
                let submission = client
                    .create_contest_submission(
                        contest_id,
                        problem_id,
                        &arrival.case.submission_request(&contest_type),
                    )
                    .await?;
                let (status, response) = client
                    .wait_for_submission_at(submission.id, timeout, Pace::CONTESTANT)
                    .await?;
                anyhow::Ok((submission.id, status, response, submitted_at.elapsed()))
            }
            .await;
            (arrival, lag, outcome)
        });
    }

    let phases: &[crate::scenarios::Phase] = set.arrivals.map_or(&[], |a| a.phases);
    let histogram = || Histogram::<u64>::new_with_bounds(1, 3_600_000, 3);
    let mut summary = Summary::default();
    let mut latencies = histogram()?;
    let mut by_phase = Vec::with_capacity(phases.len());
    for phase in phases {
        by_phase.push((
            PhaseSummary {
                until_s: phase.until_s,
                rate: phase.rate,
                ..PhaseSummary::default()
            },
            histogram()?,
        ));
    }
    while let Some(joined) = tasks.join_next().await {
        let (arrival, lag, outcome) = joined?;
        let lag_ms = lag.as_millis() as u64;
        summary.submitted += 1;
        summary.submit_lag_ms_max = summary.submit_lag_ms_max.max(lag_ms);
        let phase = phases
            .iter()
            .position(|phase| arrival.at_s < phase.until_s)
            .and_then(|index| by_phase.get_mut(index));
        let mut phase_latencies = None;
        if let Some((phase, latencies)) = phase {
            phase.submitted += 1;
            phase.submit_lag_ms_max = phase.submit_lag_ms_max.max(lag_ms);
            phase_latencies = Some(latencies);
        }
        let entry = summary
            .by_solution
            .entry(arrival.case.id.to_string())
            .or_default();
        entry.0 += 1;
        match outcome {
            Ok((id, status, response, latency)) => {
                let latency_ms = latency.as_millis().max(1) as u64;
                latencies.saturating_record(latency_ms);
                if let Some(phase_latencies) = phase_latencies {
                    phase_latencies.saturating_record(latency_ms);
                }
                let verdict = response.result.as_ref().and_then(|r| r.verdict.as_ref());
                if arrival.case.passes(status, verdict) {
                    summary.passed += 1;
                    entry.1 += 1;
                } else if args.limits.tolerates(status, verdict) {
                    summary.tolerated += 1;
                } else {
                    summary.mismatched += 1;
                    if verdict == Some(&Verdict::SystemError) {
                        summary.system_errors += 1;
                    }
                    if summary.failures.len() < FAILURES_KEPT {
                        summary.failures.push(format!(
                            "submission {id} of `{}`: expected ({:?}, {:?}), got ({status:?}, {verdict:?})",
                            arrival.case.id,
                            arrival.case.expected_status,
                            arrival.case.expected_verdict,
                        ));
                    }
                }
            }
            Err(e) => {
                summary.errors += 1;
                if summary.failures.len() < FAILURES_KEPT {
                    summary
                        .failures
                        .push(format!("`{}`: {e:#}", arrival.case.id));
                }
            }
        }
    }
    summary.wall_s = started.elapsed().as_secs_f64();
    summary.latency_ms_p50 = latencies.value_at_quantile(0.5);
    summary.latency_ms_p95 = latencies.value_at_quantile(0.95);
    summary.latency_ms_max = latencies.max();
    summary.busy_retries = admin.meter().busy_retries();
    summary.outage_polls = admin.meter().outage_polls();
    summary.verdicts_per_s = summary.submitted as f64 / summary.wall_s.max(f64::EPSILON);
    summary.phases = by_phase
        .into_iter()
        .map(|(mut phase, latencies)| {
            phase.latency_ms_p50 = latencies.value_at_quantile(0.5);
            phase.latency_ms_p95 = latencies.value_at_quantile(0.95);
            phase.latency_ms_max = latencies.max();
            phase
        })
        .collect();
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenarios::Files;

    fn scenario() -> ScenarioSet {
        let files = Files(
            [("s.src", "source")]
                .into_iter()
                .map(|(path, content)| (path.to_string(), content.as_bytes()))
                .collect(),
        );
        ScenarioSet::parse(
            r#"
            [defaults]
            time_limit_ms = 1
            memory_limit_kb = 1
            checker_format = "fmt"

            [[problem]]
            id = "p"
            test = [{ input = "", output = "" }]
            solution = [
              { id = "p-ac", language = "l", files = [{ name = "m", path = "s.src" }], expected_status = "Judged", expected_verdict = "Accepted", weight = 3 },
              { id = "p-wa", language = "l", files = [{ name = "m", path = "s.src" }], expected_status = "Judged", expected_verdict = "WrongAnswer", weight = 1 },
              { id = "p-unused", language = "l", files = [{ name = "m", path = "s.src" }], expected_status = "Judged" },
            ]

            [[problem]]
            id = "q"
            test = [{ input = "", output = "" }]
            solution = [{ id = "q-ac", language = "l", files = [{ name = "m", path = "s.src" }], expected_status = "Judged", expected_verdict = "Accepted", weight = 1 }]

            [[contest]]
            id = "one"
            problems = ["p"]
            contestants = 10
            weight = 1

            [[contest]]
            id = "two"
            problems = ["p", "q"]
            contestants = 4
            weight = 3

            [arrivals]
            phase = [{ until_s = 100, rate = 20.0 }, { until_s = 900, rate = 1.0 }, { until_s = 1000, rate = 20.0 }]
            "#,
            &files,
        )
        .expect("the scenario parses")
    }

    #[test]
    fn a_plan_is_the_same_for_one_seed_and_follows_the_weights() {
        let set = scenario();
        let a = plan(&set, 7, &Limits::default()).unwrap();
        let b = plan(&set, 7, &Limits::default()).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, plan(&set, 8, &Limits::default()).unwrap());
        assert_eq!(a.len(), 4800);

        let in_two = a.iter().filter(|arrival| arrival.contest == 1).count();
        assert!(
            (3450..3750).contains(&in_two),
            "{in_two} of 4800 in the weight-3 contest"
        );
        for arrival in &a {
            let contest = &set.contests[arrival.contest];
            assert!(arrival.contestant < contest.contestants);
            assert!(contest.problems.contains(&arrival.case.problem.id));
            assert_ne!(
                arrival.case.id, "p-unused",
                "a weight-0 solution never arrives"
            );
        }
        let p = a.iter().filter(|arrival| arrival.case.problem.id == "p");
        let (ac, total) = p.fold((0, 0), |(ac, total), arrival| {
            (ac + usize::from(arrival.case.id == "p-ac"), total + 1)
        });
        let share = ac as f64 / total as f64;
        assert!(
            (0.70..0.80).contains(&share),
            "{share} of p's arrivals are p-ac"
        );
    }

    #[test]
    fn arrivals_come_in_order_with_the_bursts_where_the_phases_put_them() {
        let a = plan(&scenario(), 1, &Limits::default()).unwrap();
        assert!(a.windows(2).all(|pair| pair[0].at_s <= pair[1].at_s));
        let first_burst = a.iter().filter(|arrival| arrival.at_s < 100.0).count();
        let middle = a
            .iter()
            .filter(|arrival| (100.0..900.0).contains(&arrival.at_s))
            .count();
        let last_burst = a.iter().filter(|arrival| arrival.at_s >= 900.0).count();
        assert_eq!((first_burst, middle, last_burst), (2000, 800, 2000));
    }

    #[test]
    fn a_plan_needs_arrivals_contests_and_a_weighted_solution_for_every_problem() {
        let mut set = scenario();
        set.arrivals = None;
        assert!(
            plan(&set, 0, &Limits::default())
                .unwrap_err()
                .to_string()
                .contains("[arrivals]")
        );

        let mut set = scenario();
        set.contests = &[];
        assert!(
            plan(&set, 0, &Limits::default())
                .unwrap_err()
                .to_string()
                .contains("[[contest]]")
        );
    }

    #[test]
    fn limits_cut_contestants_arrivals_and_skipped_verdicts() {
        let limits = Limits {
            max_contestants: Some(2),
            max_arrivals: Some(480),
            unreliable: vec!["WrongAnswer".into()],
        };
        let a = plan(&scenario(), 3, &limits).unwrap();
        assert_eq!(a.len(), 480);
        assert!(a.iter().all(|arrival| arrival.contestant < 2));
        assert!(a.iter().all(|arrival| arrival.case.id != "p-wa"));
        let first_burst = a.iter().filter(|arrival| arrival.at_s < 100.0).count();
        assert_eq!(first_burst, 200, "a tenth of each phase is kept");
    }

    /// A verdict the sandbox gives unreliably is tolerated on any judged
    /// submission, the one its solution expected or another's; nothing else
    /// is.
    #[test]
    fn an_unreliable_verdict_is_tolerated_whichever_solution_gets_it() {
        let limits = Limits {
            unreliable: vec!["TimeLimitExceeded".into()],
            ..Limits::default()
        };
        let judged = SubmissionStatus::Judged;
        assert!(limits.tolerates(judged, Some(&Verdict::TimeLimitExceeded)));
        assert!(!limits.tolerates(judged, Some(&Verdict::WrongAnswer)));
        assert!(!limits.tolerates(judged, None));
        assert!(!limits.tolerates(
            SubmissionStatus::SystemError,
            Some(&Verdict::TimeLimitExceeded)
        ));
        assert!(!Limits::default().tolerates(judged, Some(&Verdict::TimeLimitExceeded)));
    }

    #[test]
    fn a_contestant_name_is_unique_per_index_and_fits_a_username() {
        let a = contestant_username("stress-0190abcd-1234", 4999);
        let b = contestant_username("stress-0190abcd-1234", 5000);
        assert_ne!(a, b);
        assert!(a.len() <= 32, "{a}");
    }
}
