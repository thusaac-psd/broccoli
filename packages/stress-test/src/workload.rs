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
use futures::{StreamExt, TryStreamExt};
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
    AddContestProblemRequest, BulkAddParticipantsRequest, CreateClarificationRequest,
    CreateUserEntry, SubmissionStatus, TestCaseResultResponse, Verdict,
};
use crate::live::{LiveStreams, LiveSummary, Pacing, keep_listening, raise_open_files};
use crate::scenarios::{Arrivals, ContestSpec, PageRead, PageSpec, Scenario, ScenarioSet};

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
    /// Every viewer also holds its contest's live event stream open through
    /// the replay, as the web app does while live updates are on (an admin
    /// turns them on first).
    #[arg(long, default_value_t = false)]
    pub live_streams: bool,
    /// Post an announcement to every contest at this pace, in real seconds,
    /// through the replay; with `--live-streams` the summary tells how long
    /// each took to reach the open streams.
    #[arg(long, value_name = "SECS")]
    pub announce_every: Option<u64>,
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
/// generator seeded with `seed`. A cut (`max_arrivals`) first submits each
/// solution once, in a contest that holds its problem.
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
    // A cut submits every solution once before it draws by weight, so a
    // solution of small weight is judged however few arrivals are kept.
    let mut covering = Vec::new();
    if limits.max_arrivals.is_some() {
        let mut covered = std::collections::HashSet::new();
        for &(contest_index, _) in &weighted_contests {
            for problem in set.contests[contest_index].problems {
                for (case, _) in &solutions[problem] {
                    if covered.insert(case.id) {
                        covering.push((contest_index, *case));
                    }
                }
            }
        }
    }
    let kept = total.div_ceil(step);
    ensure!(
        covering.len() as u64 <= kept,
        "a cut of {kept} arrivals cannot submit each of the scenario's {} solutions once; \
         keep at least {} arrivals",
        covering.len(),
        covering.len()
    );
    let mut covering = covering.into_iter();
    let mut out = Vec::with_capacity((total / step) as usize + 1);
    for index in (0..total).step_by(step as usize) {
        let (contest_index, case) = match covering.next() {
            Some(first) => first,
            None => {
                let contest_index = *pick(&mut rng, &weighted_contests);
                let contest = &set.contests[contest_index];
                let problem = contest.problems[rng.random_range(0..contest.problems.len())];
                (contest_index, *pick(&mut rng, &solutions[problem]))
            }
        };
        let contest = &set.contests[contest_index];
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

/// One contestant's browser, open on one page of one contest from the
/// replay's start to its end.
#[derive(Debug, Clone, PartialEq)]
pub struct Viewer {
    /// The contestant's index in the shared pool.
    pub contestant: u32,
    /// Index into the scenario's contests.
    pub contest: usize,
    pub page: &'static PageSpec,
    /// Each poll of its page, in the page's order.
    pub polls: Vec<ViewerPoll>,
}

/// One read a viewer's page repeats.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewerPoll {
    pub read: PageRead,
    /// This viewer's pace, drawn within the poll's spread.
    pub every: Duration,
    /// When its first read goes out, after the replay starts: within its
    /// first pace, so the viewers' reads are spread over it from the start.
    pub first: Duration,
}

/// The seed of the viewers' draws, apart from the arrivals' so that adding
/// pages to a scenario leaves its arrivals as they were.
const VIEWERS_STREAM: u64 = 0x7669_6577_6572_7321;

/// The seed of the questions' answers, apart from the other draws.
const QUESTIONS_STREAM: u64 = 0x7175_6573_7469_6f6e;

/// Every contestant's browser while the replay runs: contestant `i` of the
/// pool views one of the contests that enroll it, each equally likely, on
/// one of the scenario's pages drawn by weight, and draws its pace for each
/// of the page's polls. No viewer when the scenario declares no page.
pub fn plan_viewers(set: &ScenarioSet, seed: u64, limits: &Limits) -> Vec<Viewer> {
    let pages: Vec<(&'static PageSpec, u32)> = set
        .pages
        .iter()
        .filter(|page| page.weight > 0)
        .map(|page| (page, page.weight))
        .collect();
    if pages.is_empty() {
        return Vec::new();
    }
    let pool = set
        .contests
        .iter()
        .map(|contest| limits.contestants(contest))
        .max()
        .unwrap_or(0);
    let mut rng = StdRng::seed_from_u64(seed ^ VIEWERS_STREAM);
    let mut viewers = Vec::with_capacity(pool as usize);
    for contestant in 0..pool {
        let enrolling: Vec<usize> = (0..set.contests.len())
            .filter(|index| limits.contestants(&set.contests[*index]) > contestant)
            .collect();
        let contest = enrolling[rng.random_range(0..enrolling.len())];
        let page = *pick(&mut rng, &pages);
        let polls = page
            .polls
            .iter()
            .map(|poll| {
                let every = poll
                    .every
                    .mul_f64(1.0 - poll.spread + 2.0 * poll.spread * rng.random::<f64>());
                ViewerPoll {
                    read: poll.read,
                    every,
                    first: every.mul_f64(rng.random::<f64>()),
                }
            })
            .collect();
        viewers.push(Viewer {
            contestant,
            contest,
            page,
            polls,
        });
    }
    viewers
}

/// How a seeded question is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// For every contestant: the question shows to all of them.
    Public,
    /// To its asker alone.
    Private,
    Unanswered,
}

/// A question a contest holds before its submissions arrive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Question {
    /// Index into the scenario's contests.
    pub contest: usize,
    /// The asker's index in the shared pool.
    pub contestant: u32,
    pub answer: Answer,
}

/// Every question of `[clarifications]`, contest by contest: as many as it
/// asks for, but at most one per enrolled contestant, spread evenly over
/// them, with its shares answered publicly and privately in a seeded order.
pub fn plan_questions(set: &ScenarioSet, seed: u64, limits: &Limits) -> Vec<Question> {
    let Some(spec) = set.clarifications else {
        return Vec::new();
    };
    let mut rng = StdRng::seed_from_u64(seed ^ QUESTIONS_STREAM);
    let mut questions = Vec::new();
    for (contest, spec_of) in set.contests.iter().enumerate() {
        let enrolled = limits.contestants(spec_of);
        let count = spec.questions.min(enrolled);
        let public = (f64::from(count) * spec.answered_publicly).round() as u32;
        let private =
            ((f64::from(count) * spec.answered_privately).round() as u32).min(count - public);
        let mut answers: Vec<Answer> = std::iter::repeat_n(Answer::Public, public as usize)
            .chain(std::iter::repeat_n(Answer::Private, private as usize))
            .chain(std::iter::repeat_n(
                Answer::Unanswered,
                (count - public - private) as usize,
            ))
            .collect();
        rand::seq::SliceRandom::shuffle(answers.as_mut_slice(), &mut rng);
        for (index, answer) in answers.into_iter().enumerate() {
            questions.push(Question {
                contest,
                contestant: (index as u64 * u64::from(enrolled) / u64::from(count)) as u32,
                answer,
            });
        }
    }
    questions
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
    /// Contestants keeping a contest page open through the replay.
    pub viewers: u64,
    /// Seconds the viewers took to sign in, before the replay.
    pub sign_in_s: f64,
    /// Clarifications posted before the replay: questions, their answers
    /// and announcements.
    pub clarifications_posted: u64,
    /// What the open pages read while the replay ran, per read.
    pub page_reads: Vec<PageReadSummary>,
    /// What the live streams met, with `--live-streams` or
    /// `--announce-every`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveSummary>,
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

/// What one read of the open pages met, as a contestant's browser sees it:
/// from sending it to its answer, busy resends and token renewals included.
#[derive(Debug, Default, Serialize)]
pub struct PageReadSummary {
    pub read: String,
    pub reads: u64,
    /// The reads that failed, after the resends a busy answer gets.
    pub errors: u64,
    /// Reads per real second over the replay.
    pub reads_per_s: f64,
    pub bytes_mean: u64,
    pub latency_ms_p50: f64,
    pub latency_ms_p95: f64,
    pub latency_ms_p99: f64,
    pub latency_ms_max: f64,
}

impl Summary {
    /// The page reads that failed, over every read.
    pub fn page_errors(&self) -> u64 {
        self.page_reads.iter().map(|read| read.errors).sum()
    }
}

const FAILURES_KEPT: usize = 50;

/// Runs the workload; the exit code is 0 when every submission got its
/// expected verdict and every page read was answered.
pub async fn run(args: WorkloadArgs) -> u8 {
    match execute(args).await {
        Ok(summary) => {
            print_summary(&summary);
            u8::from(summary.mismatched + summary.errors + summary.page_errors() > 0)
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
    if summary.viewers > 0 || summary.clarifications_posted > 0 {
        println!(
            "  {} viewers signed in in {:.1}s; {} clarifications posted",
            summary.viewers, summary.sign_in_s, summary.clarifications_posted,
        );
    }
    for read in &summary.page_reads {
        println!(
            "  page read {}: {} reads ({:.1}/s), {} errors, {} bytes on average; \
             latency p50 {:.1} ms, p95 {:.1} ms, p99 {:.1} ms, max {:.1} ms",
            read.read,
            read.reads,
            read.reads_per_s,
            read.errors,
            read.bytes_mean,
            read.latency_ms_p50,
            read.latency_ms_p95,
            read.latency_ms_p99,
            read.latency_ms_max,
        );
    }
    if let Some(live) = &summary.live {
        let c = &live.counts;
        println!(
            "  live: {} streams; {} opened, {} refused, {} unauthorized, {} failed opens, \
             {} client errors, {} connect errors, {} drops ({} silent), {} reauths, {} resets, \
             {} lost place, {} changes, {} off",
            live.streams,
            c.opened,
            c.refused,
            c.unauthorized,
            c.failed_opens,
            c.client_errors,
            c.connect_errors,
            c.drops,
            c.silent,
            c.reauths,
            c.resets,
            c.lost_place,
            c.changes,
            c.offs,
        );
        println!(
            "  live: {} announcements ({} failed), heard {} times; send to change event \
             p50 {:.1} ms, p95 {:.1} ms, p99 {:.1} ms, max {:.1} ms; the POST's own answer \
             p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms; client lag p99 {:.1} ms, max {:.1} ms",
            live.announcements,
            c.announcements_failed,
            live.announcements_heard,
            live.send_to_change_ms_p50,
            live.send_to_change_ms_p95,
            live.send_to_change_ms_p99,
            live.send_to_change_ms_max,
            live.post_ms_p50,
            live.post_ms_p95,
            live.post_ms_max,
            live.client_lag_ms_p99,
            live.client_lag_ms_max,
        );
        println!(
            "  live: {} page reads ({} failed, at most {} in a second); send to the page's read \
             p50 {:.1} ms, p95 {:.1} ms, p99 {:.1} ms, max {:.1} ms; {} reopens, end to ready \
             min {:.1} ms, p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms",
            c.reads,
            c.read_errors,
            live.reads_peak_per_s,
            live.send_to_read_ms_p50,
            live.send_to_read_ms_p95,
            live.send_to_read_ms_p99,
            live.send_to_read_ms_max,
            c.reopens,
            live.reopen_ms_min,
            live.reopen_ms_p50,
            live.reopen_ms_p95,
            live.reopen_ms_max,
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
    let viewers = plan_viewers(&set, seed, &args.limits);
    let questions = plan_questions(&set, seed, &args.limits);
    let creds = args.admin.auth().map_err(|e| anyhow!(e))?;
    let admin = Client::new(args.url.clone(), creds).await?;

    let fixtures = create_fixtures(&admin, &set, &args.limits).await?;
    let day = Day {
        admin: &admin,
        set: &set,
        fixtures: &fixtures,
        contestants: Contestants::of(&admin),
    };
    let result = day.run(&arrivals, &viewers, &questions, &args).await;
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
    format!("{}{index:05}", contestant_prefix(run_id))
}

/// What every contestant username of run `run_id` starts with.
pub(crate) fn contestant_prefix(run_id: &str) -> String {
    let sanitized: String = run_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(16)
        .collect();
    format!("st{sanitized}_")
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
    /// The contestants of the run `admin` set up, none signed in yet.
    fn of(admin: &Client) -> Self {
        Self {
            base_url: admin.base_url().to_string(),
            run_id: admin.run_id().to_string(),
            meter: admin.meter().clone(),
            signed_in: Arc::default(),
        }
    }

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

/// Contestants signing in, or questions and answers being posted, at once.
const SETUP_CONCURRENCY: usize = 32;

/// The contest day on the fixtures a run created.
struct Day<'a> {
    admin: &'a Client,
    set: &'a ScenarioSet,
    fixtures: &'a Fixtures,
    contestants: Contestants,
}

impl Day<'_> {
    /// Signs the viewers in, posts the questions, answers and announcements,
    /// then replays the arrivals while every viewer's page polls at its pace,
    /// in real time whatever the time scale, as a browser polls.
    async fn run(
        &self,
        arrivals: &[Arrival],
        viewers: &[Viewer],
        questions: &[Question],
        args: &WorkloadArgs,
    ) -> anyhow::Result<Summary> {
        let paths = viewers
            .iter()
            .map(|viewer| self.page_paths(viewer))
            .collect::<anyhow::Result<Vec<_>>>()?;
        if args.live_streams {
            check_open_files(viewers);
        }
        let signing_in = Instant::now();
        let clients = self.sign_in(viewers).await?;
        let sign_in_s = signing_in.elapsed().as_secs_f64();
        let posted = self.post_clarifications(questions).await?;

        let reads = Arc::new(PageReads::default());
        let started = Instant::now();
        let mut polls = tokio::task::JoinSet::new();
        for ((viewer, client), paths) in viewers.iter().zip(&clients).zip(paths) {
            for (poll, path) in viewer.polls.iter().copied().zip(paths) {
                polls.spawn(keep_reading(
                    client.clone(),
                    path,
                    poll,
                    started,
                    reads.clone(),
                ));
            }
        }
        let live = Arc::new(LiveStreams::default());
        if args.live_streams || args.announce_every.is_some() {
            polls.spawn(live.clone().watch_client_lag());
        }
        if args.live_streams {
            for (viewer, client) in viewers.iter().zip(&clients) {
                polls.spawn(keep_listening(
                    client.clone(),
                    self.fixtures.contest_ids[viewer.contest],
                    live.clone(),
                    Pacing::default(),
                ));
            }
        }
        if let Some(every) = args.announce_every {
            polls.spawn(keep_announcing(
                self.admin.clone(),
                self.fixtures.contest_ids.clone(),
                Duration::from_secs(every.max(1)),
                live.clone(),
            ));
        }
        let replayed = replay(self, arrivals, args).await;
        polls.shutdown().await;
        let mut summary = replayed?;
        summary.viewers = viewers.len() as u64;
        summary.sign_in_s = sign_in_s;
        summary.clarifications_posted = posted;
        let (page_reads, failures) = reads.summarize(started.elapsed())?;
        summary.page_reads = page_reads;
        if args.live_streams || args.announce_every.is_some() {
            let streams = if args.live_streams {
                viewers.len() as u64
            } else {
                0
            };
            summary.live = Some(live.summarize(streams));
        }
        for failure in failures {
            if summary.failures.len() < FAILURES_KEPT {
                summary.failures.push(failure);
            }
        }
        Ok(summary)
    }

    /// The path of each read `viewer`'s page polls.
    fn page_paths(&self, viewer: &Viewer) -> anyhow::Result<Vec<String>> {
        let contest_id = self.fixtures.contest_ids[viewer.contest];
        let contest_type = &self.fixtures.contest_types[viewer.contest];
        viewer
            .polls
            .iter()
            .map(|poll| match poll.read {
                PageRead::Contest => Ok(format!("/api/v1/contests/{contest_id}")),
                PageRead::Clarifications => {
                    Ok(format!("/api/v1/contests/{contest_id}/clarifications"))
                }
                PageRead::Scoreboard => self
                    .set
                    .scoreboard(contest_type)
                    .map(|route| route.replace("{contest_id}", &contest_id.to_string()))
                    .ok_or_else(|| {
                        anyhow!(
                            "page `{}` reads the scoreboard, and [scoreboards] names no route \
                             for contest type `{contest_type}`",
                            viewer.page.id
                        )
                    }),
            })
            .collect()
    }

    /// Each viewer's client, signed in.
    async fn sign_in(&self, viewers: &[Viewer]) -> anyhow::Result<Vec<Client>> {
        futures::stream::iter(viewers)
            .map(|viewer| self.contestants.get(viewer.contestant))
            .buffered(SETUP_CONCURRENCY)
            .try_collect()
            .await
    }

    /// Posts each question as its contestant and its answer as the admin,
    /// then each contest's announcements, and returns how many it posted.
    async fn post_clarifications(&self, questions: &[Question]) -> anyhow::Result<u64> {
        let Some(spec) = self.set.clarifications else {
            return Ok(0);
        };
        let asked = futures::stream::iter(questions.iter().enumerate())
            .map(|(index, question)| self.ask(index, question))
            .buffer_unordered(SETUP_CONCURRENCY)
            .try_fold(0, |posted, more| async move { anyhow::Ok(posted + more) })
            .await?;
        let mut announced = 0;
        for contest_id in &self.fixtures.contest_ids {
            for index in 0..spec.announcements {
                self.admin
                    .create_clarification(
                        *contest_id,
                        &CreateClarificationRequest {
                            content: announcement_text(index),
                            clarification_type: "announcement".into(),
                            recipient_id: None,
                            is_public: Some(true),
                            problem_id: None,
                        },
                    )
                    .await
                    .with_context(|| format!("announcement {index}"))?;
                announced += 1;
            }
        }
        Ok(asked + announced)
    }

    /// Posts question `index` and its answer, and returns how many it posted.
    async fn ask(&self, index: usize, question: &Question) -> anyhow::Result<u64> {
        let contest_id = self.fixtures.contest_ids[question.contest];
        let client = self.contestants.get(question.contestant).await?;
        let id = client
            .create_clarification(
                contest_id,
                &CreateClarificationRequest {
                    content: question_text(index),
                    clarification_type: "question".into(),
                    recipient_id: None,
                    is_public: None,
                    problem_id: None,
                },
            )
            .await
            .with_context(|| format!("question {index}"))?;
        let public = match question.answer {
            Answer::Unanswered => return Ok(1),
            Answer::Public => true,
            Answer::Private => false,
        };
        self.admin
            .reply_clarification(contest_id, id, &answer_text(index), public)
            .await
            .with_context(|| format!("the answer to question {index}"))?;
        Ok(2)
    }
}

/// Raises the open-file limit to its hard limit and warns when it is still
/// below what the viewers hold open: each viewer's stream and each of its
/// polls on a connection of its own, and some to spare. A run short of them
/// fails opens on the client, which the summary counts as client errors.
fn check_open_files(viewers: &[Viewer]) {
    let needed: u64 = viewers
        .iter()
        .map(|viewer| viewer.polls.len() as u64 + 1)
        .sum::<u64>()
        + 256;
    match raise_open_files() {
        Ok(limit) if limit < needed => eprintln!(
            "workload: warning: the open-file limit is {limit}, below the {needed} the viewers' \
             streams and polls hold open; raise the hard limit (ulimit -Hn) or opens fail on the client"
        ),
        Ok(_) => {}
        Err(e) => eprintln!("workload: warning: could not read or raise the open-file limit: {e}"),
    }
}

/// Posts an announcement to each of `contest_ids` every `every` until it is
/// aborted, registering each in `live` before its POST goes out. A post that
/// fails is taken back and counted. After a slow post the next waits its
/// full pace rather than following at once.
async fn keep_announcing(
    admin: Client,
    contest_ids: Vec<i32>,
    every: Duration,
    live: Arc<LiveStreams>,
) {
    let mut ticks = tokio::time::interval_at((Instant::now() + every).into(), every);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut index = 0;
    loop {
        ticks.tick().await;
        for contest_id in &contest_ids {
            let sending = live.sending(*contest_id);
            let posted = admin
                .create_clarification(
                    *contest_id,
                    &CreateClarificationRequest {
                        content: announcement_text(index),
                        clarification_type: "announcement".into(),
                        recipient_id: None,
                        is_public: Some(true),
                        problem_id: None,
                    },
                )
                .await;
            live.sent(sending, posted.is_ok());
        }
        index += 1;
    }
}

/// Question `index`'s text: as long as a contestant's question usually is.
fn question_text(index: usize) -> String {
    format!(
        "Question {index}: in the third sample the second line holds two numbers, \
         but the statement says each line holds one. May a line hold several numbers, \
         and are they separated by single spaces?"
    )
}

fn answer_text(index: usize) -> String {
    format!(
        "Answer to question {index}: read the input format section again; \
         each line holds exactly what it describes, separated by single spaces."
    )
}

fn announcement_text(index: u32) -> String {
    format!(
        "Announcement {index}: the statement of problem B is corrected; \
         the bound on n is 200000, not 100000. Submissions already judged keep their verdicts, \
         and the scoreboard freezes one hour before the end as planned."
    )
}

/// Reads `path` at `poll`'s pace from `started` on, until it is aborted,
/// counting each read into `reads`. A tagged answer is revalidated with its
/// `ETag`, as the web app does. A read that answers late is followed by the
/// next at once, as a page whose timer fired while it waited.
async fn keep_reading(
    client: Client,
    path: String,
    poll: ViewerPoll,
    started: Instant,
    reads: Arc<PageReads>,
) {
    let mut due = started + poll.first;
    let mut tag = None;
    loop {
        tokio::time::sleep_until(due.into()).await;
        let sent = Instant::now();
        let outcome = client.read_revalidating(&path, &mut tag).await;
        reads.count(poll.read, sent.elapsed(), outcome, &path);
        due = (due + poll.every).max(Instant::now());
    }
}

/// What the open pages read, per read.
#[derive(Default)]
struct PageReads(std::sync::Mutex<BTreeMap<&'static str, ReadCounts>>);

struct ReadCounts {
    latency_us: Histogram<u64>,
    errors: u64,
    bytes: u64,
    failures: Vec<String>,
}

impl PageReads {
    fn count(
        &self,
        read: PageRead,
        latency: Duration,
        outcome: crate::error::StressResult<usize>,
        path: &str,
    ) {
        let name = match read {
            PageRead::Contest => "contest",
            PageRead::Clarifications => "clarifications",
            PageRead::Scoreboard => "scoreboard",
        };
        let mut reads = self.0.lock().expect("the page reads' lock is not poisoned");
        let counts = reads.entry(name).or_insert_with(|| ReadCounts {
            latency_us: Histogram::new_with_bounds(1, 3_600_000_000, 3)
                .expect("the bounds are valid"),
            errors: 0,
            bytes: 0,
            failures: Vec::new(),
        });
        counts
            .latency_us
            .saturating_record((latency.as_micros() as u64).max(1));
        match outcome {
            Ok(bytes) => counts.bytes += bytes as u64,
            Err(e) => {
                counts.errors += 1;
                if counts.failures.len() < FAILURES_KEPT {
                    counts.failures.push(format!("page read {path}: {e}"));
                }
            }
        }
    }

    /// Each read's summary over `elapsed`, and the first failures.
    fn summarize(&self, elapsed: Duration) -> anyhow::Result<(Vec<PageReadSummary>, Vec<String>)> {
        let reads = self.0.lock().map_err(|_| anyhow!("a page read panicked"))?;
        let ms = |us: u64| us as f64 / 1000.0;
        let mut failures = Vec::new();
        let summaries = reads
            .iter()
            .map(|(name, counts)| {
                let total = counts.latency_us.len();
                failures.extend(counts.failures.iter().cloned());
                PageReadSummary {
                    read: (*name).to_string(),
                    reads: total,
                    errors: counts.errors,
                    reads_per_s: total as f64 / elapsed.as_secs_f64().max(f64::EPSILON),
                    bytes_mean: counts.bytes / (total - counts.errors).max(1),
                    latency_ms_p50: ms(counts.latency_us.value_at_quantile(0.5)),
                    latency_ms_p95: ms(counts.latency_us.value_at_quantile(0.95)),
                    latency_ms_p99: ms(counts.latency_us.value_at_quantile(0.99)),
                    latency_ms_max: ms(counts.latency_us.max()),
                }
            })
            .collect();
        Ok((summaries, failures))
    }
}

/// Submits each arrival at its scaled time, as its contestant, at most
/// `args.concurrency` at once, and checks the verdict it reaches, tolerating
/// `args.limits`' unreliable verdicts.
async fn replay(
    day: &Day<'_>,
    arrivals: &[Arrival],
    args: &WorkloadArgs,
) -> anyhow::Result<Summary> {
    let Day {
        admin,
        set,
        fixtures,
        contestants,
    } = day;
    let timeout = Duration::from_secs(args.per_job_timeout);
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
                        // A contestant may not see its cases while the contest
                        // runs, so the admin reads which one failed and how.
                        let failed_case = admin
                            .get_submission(id)
                            .await
                            .ok()
                            .and_then(|full| full.result)
                            .and_then(|result| first_failed_case(&result.test_case_results))
                            .map(|phrase| format!("; {phrase}"))
                            .unwrap_or_default();
                        summary.failures.push(format!(
                            "submission {id} of `{}`: expected ({:?}, {:?}), got ({status:?}, {verdict:?}){failed_case}",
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

/// The first case of a judged submission that failed, as a phrase: what a
/// mismatch line adds so that the failure names how the case ended.
fn first_failed_case(results: &[TestCaseResultResponse]) -> Option<String> {
    let failed = results.iter().find(|case| {
        !matches!(
            case.verdict,
            None | Some(Verdict::Accepted) | Some(Verdict::Skipped)
        )
    })?;
    let ms = failed.time_used.map_or("?".into(), |t| t.to_string());
    let kb = failed.memory_used.map_or("?".into(), |m| m.to_string());
    let mut phrase = format!(
        "test case {}: {:?}, {ms} ms, {kb} KB",
        failed.test_case_id.unwrap_or(failed.id),
        failed.verdict.as_ref()?,
    );
    if let Some(message) = failed
        .checker_output
        .as_deref()
        .filter(|m| !m.trim().is_empty())
    {
        phrase.push_str(": ");
        phrase.push_str(&bounded(message.trim(), MESSAGE_PREVIEW_CHARS));
    }
    // What the program printed, quoted and escaped so it stays on one line:
    // a Wrong Answer on a correct solution shows whether the output was cut
    // short or carried something the program never wrote.
    if let Some(stdout) = failed.stdout.as_deref().filter(|s| !s.is_empty()) {
        phrase.push_str(&format!(
            "; stdout {:?}",
            bounded(stdout, STDOUT_PREVIEW_CHARS)
        ));
    }
    Some(phrase)
}

/// How much of a failed case's checker message a mismatch line keeps.
const MESSAGE_PREVIEW_CHARS: usize = 300;

/// How much of a failed case's stdout a mismatch line keeps.
const STDOUT_PREVIEW_CHARS: usize = 160;

/// `text` cut to its first `max` characters, saying how much was left out.
fn bounded(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept}... ({} more chars)", total - max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenarios::Files;

    fn case(id: i32, verdict: Verdict, message: Option<&str>) -> TestCaseResultResponse {
        TestCaseResultResponse {
            id,
            verdict: Some(verdict),
            score: Some(0.0),
            time_used: Some(12),
            memory_used: Some(3400),
            test_case_id: Some(100 + id),
            input: None,
            expected_output: None,
            stdout: None,
            stderr: None,
            checker_output: message.map(str::to_string),
        }
    }

    /// A mismatch names how its first failed case ended, so a verdict that
    /// should not have come says which path gave it.
    #[test]
    fn a_mismatch_names_its_first_failed_case() {
        let results = [
            case(1, Verdict::Accepted, None),
            case(2, Verdict::RuntimeError, Some("Exit code: 127")),
            case(
                3,
                Verdict::TimeLimitExceeded,
                Some("Time limit exceeded (2001ms)"),
            ),
            case(4, Verdict::Skipped, None),
        ];
        assert_eq!(
            first_failed_case(&results).as_deref(),
            Some("test case 102: RuntimeError, 12 ms, 3400 KB: Exit code: 127")
        );
        assert_eq!(first_failed_case(&results[..1]), None);
        assert_eq!(
            first_failed_case(&[case(5, Verdict::WrongAnswer, None)]).as_deref(),
            Some("test case 105: WrongAnswer, 12 ms, 3400 KB")
        );
    }

    /// A mismatch quotes the failed case's stdout on one line and bounds it
    /// and the checker message, so a huge output never floods the log.
    #[test]
    fn a_mismatch_quotes_a_bounded_stdout_and_message() {
        let mut failed = case(6, Verdict::WrongAnswer, Some(&"m".repeat(400)));
        failed.stdout = Some(format!(
            "[0.02s][warning][os,thread] Failed\n{}",
            "1 ".repeat(1000)
        ));
        let phrase = first_failed_case(&[failed]).expect("a failed case");
        assert!(!phrase.contains('\n'), "{phrase}");
        assert!(
            phrase.contains(&format!("{}... (100 more chars)", "m".repeat(300))),
            "{phrase}"
        );
        assert!(
            phrase.contains("; stdout \"[0.02s][warning][os,thread] Failed\\n1 1 "),
            "{phrase}"
        );
        assert!(phrase.ends_with("... (1875 more chars)\""), "{phrase}");
        assert!(phrase.len() < 600, "{} bytes", phrase.len());

        let mut short = case(7, Verdict::WrongAnswer, None);
        short.stdout = Some("1 2 3\n".into());
        assert_eq!(
            first_failed_case(&[short]).as_deref(),
            Some("test case 107: WrongAnswer, 12 ms, 3400 KB; stdout \"1 2 3\\n\"")
        );
    }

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

            [clarifications]
            questions = 8
            answered_publicly = 0.25
            answered_privately = 0.5
            announcements = 2

            [[page]]
            id = "problem"
            weight = 3
            poll = [
              { read = "contest", every_ms = 60000, spread = 0.25 },
              { read = "clarifications", every_ms = 30000 },
            ]

            [[page]]
            id = "scoreboard"
            weight = 1
            poll = [{ read = "scoreboard", every_ms = 30000, spread = 0.25 }]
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

    /// A cut too small to submit every solution once is refused.
    #[test]
    fn a_cut_smaller_than_the_solutions_is_refused() {
        let limits = Limits {
            max_arrivals: Some(1),
            ..Limits::default()
        };
        let err = plan(&scenario(), 5, &limits).unwrap_err().to_string();
        assert!(err.contains("cannot submit each"), "{err}");
    }

    /// However few arrivals a cut keeps, it submits every solution it does
    /// not skip, each in a contest that holds its problem.
    #[test]
    fn a_cut_submits_every_solution_at_least_once() {
        let set = scenario();
        let limits = Limits {
            max_arrivals: Some(20),
            unreliable: vec!["WrongAnswer".into()],
            ..Limits::default()
        };
        let a = plan(&set, 5, &limits).unwrap();
        let expected: std::collections::HashSet<_> = set
            .cases
            .iter()
            .filter(|case| case.load_weight > 0 && !limits.skips(case))
            .map(|case| case.id)
            .collect();
        let submitted: std::collections::HashSet<_> = a.iter().map(|x| x.case.id).collect();
        assert_eq!(submitted, expected);
        for arrival in &a {
            assert!(
                set.contests[arrival.contest]
                    .problems
                    .contains(&arrival.case.problem.id),
                "{} in contest {}",
                arrival.case.id,
                arrival.contest
            );
        }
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

    /// Every contestant of the pool keeps one page of a contest it is
    /// enrolled in open: the pages by weight, each poll at a pace within its
    /// spread, first read within that pace.
    #[test]
    fn every_contestant_views_a_page_of_a_contest_it_is_enrolled_in() {
        let set = scenario();
        let viewers = plan_viewers(&set, 7, &Limits::default());
        assert_eq!(viewers, plan_viewers(&set, 7, &Limits::default()));
        assert_ne!(viewers, plan_viewers(&set, 8, &Limits::default()));
        assert_eq!(
            viewers.iter().map(|v| v.contestant).collect::<Vec<_>>(),
            (0..10).collect::<Vec<_>>(),
            "one viewer per contestant of the larger contest"
        );
        for viewer in &viewers {
            assert!(viewer.contestant < set.contests[viewer.contest].contestants);
            assert_eq!(viewer.polls.len(), viewer.page.polls.len());
            for (poll, of) in viewer.polls.iter().zip(viewer.page.polls) {
                assert_eq!(poll.read, of.read);
                let (low, high) = (
                    of.every.mul_f64(1.0 - of.spread),
                    of.every.mul_f64(1.0 + of.spread),
                );
                assert!((low..=high).contains(&poll.every), "{poll:?} of {of:?}");
                assert!(poll.first < poll.every || poll.every.is_zero(), "{poll:?}");
            }
        }
        assert!(
            viewers.iter().any(|v| v.contest == 0) && viewers.iter().any(|v| v.contest == 1),
            "the contestants both contests enroll view either"
        );

        let many = Limits {
            max_contestants: Some(4),
            ..Limits::default()
        };
        assert_eq!(plan_viewers(&set, 1, &many).len(), 4);
        let mut wide = set;
        let contests: Vec<ContestSpec> = set
            .contests
            .iter()
            .map(|contest| ContestSpec {
                contestants: 4000,
                ..contest.clone()
            })
            .collect();
        wide.contests = Box::leak(contests.into_boxed_slice());
        let viewers = plan_viewers(&wide, 1, &Limits::default());
        let on_problem = viewers.iter().filter(|v| v.page.id == "problem").count();
        assert!(
            (2850..3150).contains(&on_problem),
            "{on_problem} of 4000 on the weight-3 page"
        );
        let paces: Vec<_> = viewers.iter().map(|v| v.polls[0].every).collect();
        assert!(paces.iter().any(|p| *p < Duration::from_secs(50)));
        assert!(paces.iter().any(|p| *p > Duration::from_secs(70)));

        let mut no_pages = set;
        no_pages.pages = &[];
        assert!(plan_viewers(&no_pages, 7, &Limits::default()).is_empty());
    }

    /// Each contest holds its questions, at most one per enrolled
    /// contestant, with the shares answered publicly and privately.
    #[test]
    fn each_contest_asks_its_questions_from_distinct_contestants_with_the_shares_answered() {
        let set = scenario();
        let questions = plan_questions(&set, 3, &Limits::default());
        assert_eq!(questions, plan_questions(&set, 3, &Limits::default()));
        for (contest, asked) in [(0, 8), (1, 4)] {
            let of: Vec<_> = questions.iter().filter(|q| q.contest == contest).collect();
            assert_eq!(of.len(), asked, "contest {contest}");
            let askers: std::collections::HashSet<_> = of.iter().map(|q| q.contestant).collect();
            assert_eq!(askers.len(), asked, "contest {contest} asks each once");
            assert!(
                of.iter()
                    .all(|q| q.contestant < set.contests[contest].contestants)
            );
            let count = |answer| of.iter().filter(|q| q.answer == answer).count();
            assert_eq!(
                (
                    count(Answer::Public),
                    count(Answer::Private),
                    count(Answer::Unanswered)
                ),
                [(2, 4, 2), (1, 2, 1)][contest],
                "contest {contest}"
            );
        }

        let mut none = set;
        none.clarifications = None;
        assert!(plan_questions(&none, 3, &Limits::default()).is_empty());
    }

    /// A failed page read counts as an error and as a failure, and its
    /// size is left out of the mean.
    #[test]
    fn page_reads_count_errors_and_average_the_answered_bytes() {
        let reads = PageReads::default();
        let ms = Duration::from_millis;
        reads.count(PageRead::Clarifications, ms(2), Ok(100), "/a");
        reads.count(PageRead::Clarifications, ms(4), Ok(300), "/a");
        reads.count(
            PageRead::Clarifications,
            ms(9),
            Err(crate::error::StressError::Auth("refused".into())),
            "/a",
        );
        reads.count(PageRead::Contest, ms(1), Ok(10), "/b");
        let (summaries, failures) = reads.summarize(Duration::from_secs(3)).unwrap();
        let clarifications = summaries
            .iter()
            .find(|read| read.read == "clarifications")
            .unwrap();
        assert_eq!(
            (
                clarifications.reads,
                clarifications.errors,
                clarifications.bytes_mean
            ),
            (3, 1, 200)
        );
        assert!((clarifications.reads_per_s - 1.0).abs() < 1e-9);
        assert!((8.9..9.1).contains(&clarifications.latency_ms_max));
        assert_eq!(failures.len(), 1);
        assert!(failures[0].contains("/a"), "{failures:?}");
        let summary = Summary {
            page_reads: summaries,
            ..Summary::default()
        };
        assert_eq!(summary.page_errors(), 1);
    }

    #[test]
    fn a_contestant_name_is_unique_per_index_and_fits_a_username() {
        let a = contestant_username("stress-0190abcd-1234", 4999);
        let b = contestant_username("stress-0190abcd-1234", 5000);
        assert_ne!(a, b);
        assert!(a.len() <= 32, "{a}");
    }
}
