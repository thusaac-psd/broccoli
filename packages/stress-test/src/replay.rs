//! `broccoli-stress-test replay`: a past contest played again through the
//! whole chain, for a broadcast rehearsal.
//!
//! The replay creates a contest of the same type with the same problems and
//! contest configs, enrolls one new user per participant of the past contest
//! under that participant's display name and team details (members, school,
//! short name and pronunciation), and submits every submission the
//! participants made again, from the new user, at its contest time divided
//! by `--speed`. Judging, the boards, the live updates and the overlays all
//! run as they would on the day; only the contest's length shrinks.
//!
//! A config that counts contest time (a freeze in minutes) is copied as it
//! is: at 20× a one-hour freeze covers the whole replay, so give the scaled
//! value with `--config`. The past contest's pauses are not replayed: a
//! submission's contest time is its distance from the start.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail, ensure};
use chrono::{DateTime, Utc};
use clap::Args;
use futures::{StreamExt, TryStreamExt};
use hdrhistogram::Histogram;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Semaphore};

use crate::cli::AdminCreds;
use crate::client::{AuthCreds, Client, Pace};
use crate::dto::{
    AddContestProblemRequest, AssignSeatsRequest, BulkAddParticipantsRequest, ContestResponse,
    CreateContestRequest, CreateSubmissionRequest, CreateUserEntry, SeatAssignment,
    SubmissionListResponse, Verdict,
};
use crate::workload::{contestant_password, contestant_prefix, contestant_username};

#[derive(Args, Debug, Clone)]
pub struct ReplayArgs {
    /// Base URL of the server (e.g. `http://localhost:3000`).
    #[arg(long)]
    pub url: String,
    #[command(flatten)]
    pub admin: AdminCreds,
    /// The past contest to play again.
    #[arg(long, value_name = "ID", required_unless_present = "remove")]
    pub contest: Option<i32>,
    /// Remove a finished replay instead: its contest and the users the
    /// replay made for it.
    #[arg(long, value_name = "REPLAY_ID", conflicts_with = "contest")]
    pub remove: Option<i32>,
    /// How many times faster than the past contest, from 1 to 20.
    #[arg(long, default_value_t = 1.0, value_parser = parse_speed)]
    pub speed: f64,
    /// Seconds from now until the replay starts, to open the overlays and
    /// the console on the new contest first.
    #[arg(long, default_value_t = 120)]
    pub start_in: u64,
    /// A contest config to write in place of the copied one, whole:
    /// `<plugin>/<namespace>=<JSON>`, such as a freeze scaled to the speed.
    /// May be given more than once.
    #[arg(long = "config", value_name = "PLUGIN/NAMESPACE=JSON", value_parser = parse_override)]
    pub configs: Vec<ConfigOverride>,
    /// Submissions submitted or being judged at once.
    #[arg(long, default_value_t = 256)]
    pub concurrency: usize,
    /// Seconds a submission may take to reach its verdict.
    #[arg(long, default_value_t = 600)]
    pub per_job_timeout: u64,
    /// Write the summary as JSON here.
    #[arg(long, value_name = "FILE")]
    pub out: Option<std::path::PathBuf>,
}

fn parse_speed(text: &str) -> Result<f64, String> {
    let speed: f64 = text.parse().map_err(|e| format!("{e}"))?;
    if (1.0..=20.0).contains(&speed) {
        Ok(speed)
    } else {
        Err("the speed is from 1 to 20".into())
    }
}

/// A contest config the replay writes in place of the copied one.
#[derive(Debug, Clone)]
pub struct ConfigOverride {
    pub plugin: String,
    pub namespace: String,
    pub config: serde_json::Value,
}

fn parse_override(text: &str) -> Result<ConfigOverride, String> {
    let (target, json) = text
        .split_once('=')
        .ok_or("expected <plugin>/<namespace>=<JSON>")?;
    let (plugin, namespace) = target
        .split_once('/')
        .ok_or("expected <plugin>/<namespace> before '='")?;
    let config = serde_json::from_str(json).map_err(|e| format!("the config is not JSON: {e}"))?;
    Ok(ConfigOverride {
        plugin: plugin.into(),
        namespace: namespace.into(),
        config,
    })
}

/// A config as `GET .../config` lists it.
#[derive(Debug, Deserialize)]
struct StoredConfig {
    plugin_id: String,
    namespace: String,
    config: serde_json::Value,
    /// When it was last written; none for a namespace never set here.
    updated_at: Option<String>,
}

/// A participant as `GET /contests/{id}/participants` lists one.
#[derive(Debug, Deserialize)]
struct Participant {
    user_id: i32,
    display_name: String,
    members: Vec<String>,
    organization: Option<String>,
    short_name: Option<String>,
    pronunciation: Option<String>,
}

/// The seat plan that gives each copy its participant's team details, so the
/// board and team cards on air read as they did; rooms and seats stay empty.
fn team_details(run_id: &str, participants: &[Participant]) -> Vec<SeatAssignment> {
    participants
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            !p.members.is_empty()
                || p.organization.is_some()
                || p.short_name.is_some()
                || p.pronunciation.is_some()
        })
        .map(|(index, p)| SeatAssignment {
            username: contestant_username(run_id, index as u32),
            room: None,
            seat: None,
            machine: None,
            members: p.members.clone(),
            organization: p.organization.clone(),
            short_name: p.short_name.clone(),
            pronunciation: p.pronunciation.clone(),
        })
        .collect()
}

/// One submission to make again.
#[derive(Debug, Clone, PartialEq)]
pub struct Replayed {
    /// The past submission.
    pub id: i32,
    pub user_id: i32,
    /// When it is due, from the replay's start.
    pub at: Duration,
}

/// The past submissions `(id, user_id, created_at)` made by `participants`
/// between `start` and `start + length`, each due at its contest time
/// divided by `speed`, in the order they are due.
pub fn schedule(
    submissions: &[(i32, i32, DateTime<Utc>)],
    participants: &[i32],
    start: DateTime<Utc>,
    length: chrono::Duration,
    speed: f64,
) -> Vec<Replayed> {
    let mut due: Vec<Replayed> = submissions
        .iter()
        .filter(|(_, user, at)| {
            participants.contains(user) && *at >= start && *at - start <= length
        })
        .filter_map(|&(id, user_id, at)| {
            let contest_time = (at - start).to_std().ok()?;
            Some(Replayed {
                id,
                user_id,
                at: contest_time.div_f64(speed),
            })
        })
        .collect();
    due.sort_by_key(|replayed| (replayed.at, replayed.id));
    due
}

/// What a replay did.
#[derive(Debug, Default, Serialize)]
pub struct Summary {
    pub contest_id: i32,
    pub speed: f64,
    pub submissions: u64,
    /// Submissions whose verdict differs from the past one.
    pub changed_verdicts: u64,
    pub errors: u64,
    /// How late submissions went out against their schedule.
    pub late_p95_ms: u64,
    pub late_max_ms: u64,
    /// From a submission to its verdict.
    pub judged_p50_ms: u64,
    pub judged_p95_ms: u64,
    /// Configs not copied, since they hold a secret or this server cannot
    /// read them; set them on the new contest by hand.
    pub configs_not_copied: Vec<String>,
}

pub async fn run(args: ReplayArgs) -> u8 {
    if let Some(replay) = args.remove {
        return match remove(&args, replay).await {
            Ok((users, refused)) => {
                println!("replay: removed contest {replay} and {users} of its users");
                for refusal in &refused {
                    println!("  not removed: {refusal}");
                }
                u8::from(!refused.is_empty())
            }
            Err(e) => {
                eprintln!("replay: error: {e:#}");
                2
            }
        };
    }
    let (url, admin) = (args.url.clone(), args.admin.clone());
    match execute(args).await {
        Ok(summary) => {
            print_summary(&summary);
            println!(
                "  to remove it: broccoli-stress-test replay --url {url} {} --remove {}",
                admin.flags(),
                summary.contest_id
            );
            u8::from(summary.errors > 0)
        }
        Err(e) => {
            eprintln!("replay: error: {e:#}");
            2
        }
    }
}

fn print_summary(summary: &Summary) {
    println!(
        "replay of contest {} at {}x: {} submissions, {} errors, {} verdicts changed",
        summary.contest_id,
        summary.speed,
        summary.submissions,
        summary.errors,
        summary.changed_verdicts
    );
    println!(
        "  late: p95 {} ms, max {} ms; judged: p50 {} ms, p95 {} ms",
        summary.late_p95_ms, summary.late_max_ms, summary.judged_p50_ms, summary.judged_p95_ms
    );
    for config in &summary.configs_not_copied {
        println!("  not copied, set by hand: {config}");
    }
}

/// The first line of a replay contest's description, before the run id:
/// what `--remove` reads to tell a replay, and its users, from any other.
const REPLAY_MARK: &str = "broccoli-stress-test replay run ";

/// The run that made contest `description` describes, if a replay made it.
fn replay_run(description: &str) -> Option<&str> {
    description
        .lines()
        .next()?
        .strip_prefix(REPLAY_MARK)
        .filter(|run| !run.is_empty())
}

/// Removes replay contest `replay`, then the users its run made: every user
/// named as that run names its contestants, never another. The contest goes
/// first, since a user taking part in an active contest cannot be deleted.
/// Returns how many users went and what the server refused.
async fn remove(args: &ReplayArgs, replay: i32) -> anyhow::Result<(usize, Vec<String>)> {
    let admin = Client::new(args.url.clone(), args.admin.auth().map_err(|e| anyhow!(e))?).await?;
    let contest = admin.get_contest(replay).await?;
    let run = replay_run(&contest.description)
        .ok_or_else(|| anyhow!("contest {replay} is not a replay"))?
        .to_owned();
    admin.delete_contest(replay).await?;

    let prefix = contestant_prefix(&run);
    let mut ours = Vec::new();
    for page in 1.. {
        let found: UserPage = admin
            .get_json_path(&format!(
                "/api/v1/users?search={}&per_page=100&page={page}&sort_by=id",
                query_value(&prefix)
            ))
            .await?;
        if found.data.is_empty() {
            break;
        }
        ours.extend(
            found
                .data
                .iter()
                .filter(|user| user.username.starts_with(&prefix))
                .map(|user| user.id),
        );
    }
    let mut refused = Vec::new();
    for chunk in ours.chunks(1_000) {
        let outcome = admin.delete_users(chunk).await?;
        for refusal in outcome["refused"].as_array().into_iter().flatten() {
            refused.push(refusal.to_string());
        }
    }
    Ok((ours.len() - refused.len(), refused))
}

/// A page of `GET /users`, the fields removal reads.
#[derive(Debug, Deserialize)]
struct UserPage {
    data: Vec<UserName>,
}

#[derive(Debug, Deserialize)]
struct UserName {
    id: i32,
    username: String,
}

/// `text` percent-encoded for a query value.
fn query_value(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Every past submission `(id, user_id, created_at)`, oldest first.
async fn list_submissions(
    admin: &Client,
    contest: i32,
) -> anyhow::Result<Vec<(i32, i32, DateTime<Utc>)>> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut path = format!(
            "/api/v1/contests/{contest}/submissions?per_page=100&sort_by=created_at&sort_order=asc"
        );
        if let Some(cursor) = &cursor {
            path.push_str(&format!("&cursor={}", query_value(cursor)));
        }
        let page: SubmissionListResponse = admin.get_json_path(&path).await?;
        out.extend(page.data.iter().map(|s| (s.id, s.user_id, s.created_at)));
        match page.pagination.next_cursor {
            Some(next) if page.pagination.has_more => cursor = Some(next),
            _ => return Ok(out),
        }
    }
}

pub async fn execute(args: ReplayArgs) -> anyhow::Result<Summary> {
    let admin = Client::new(args.url.clone(), args.admin.auth().map_err(|e| anyhow!(e))?).await?;
    let past_id = args
        .contest
        .ok_or_else(|| anyhow!("--contest names the past contest"))?;
    let past: ContestResponse = admin.get_contest(past_id).await?;
    let contest_type = past
        .contest_type
        .clone()
        .ok_or_else(|| anyhow!("contest {past_id} has no contest type"))?;
    let length = past.end_time - past.start_time;
    ensure!(
        length > chrono::Duration::zero(),
        "contest {past_id} has no length"
    );

    let participants: Vec<Participant> = admin
        .get_json_path(&format!("/api/v1/contests/{past_id}/participants"))
        .await?;
    let user_ids: Vec<i32> = participants.iter().map(|p| p.user_id).collect();
    let listed = list_submissions(&admin, past_id).await?;
    let due = schedule(&listed, &user_ids, past.start_time, length, args.speed);
    println!(
        "replay: {} participants, {} of {} submissions in the contest window",
        participants.len(),
        due.len(),
        listed.len()
    );

    // What each submission was: its files, language and verdict.
    let originals: HashMap<i32, (CreateSubmissionRequest, i32, Option<Verdict>)> =
        futures::stream::iter(due.iter().map(|replayed| {
            let admin = admin.clone();
            let id = replayed.id;
            async move {
                let past = admin.get_submission(id).await?;
                let verdict = past.result.as_ref().and_then(|r| r.verdict.clone());
                anyhow::Ok((
                    id,
                    (
                        CreateSubmissionRequest {
                            files: past.files,
                            language: past.language,
                            contest_type: None,
                        },
                        past.problem_id,
                        verdict,
                    ),
                ))
            }
        }))
        .buffer_unordered(16)
        .try_collect()
        .await?;

    let problems = admin.list_contest_problems(past_id).await?;

    let run_id = admin.run_id().to_string();

    // The new contest, starting `start_in` from the server's now.
    let now = admin.server_now().await?;
    let start = now + chrono::Duration::seconds(args.start_in as i64);
    let replay_length = chrono::Duration::from_std(
        length
            .to_std()
            .context("the contest's length")?
            .div_f64(args.speed),
    )?;
    let contest = admin
        .create_contest(&CreateContestRequest {
            title: format!("{} (replay {}x)", past.title, args.speed),
            description: format!("{REPLAY_MARK}{run_id}\n\n{}", past.description),
            activate_time: Some(Some(now)),
            start_time: start,
            end_time: start + replay_length,
            deactivate_time: Some(None),
            is_public: false,
            submissions_visible: Some(past.submissions_visible),
            show_compile_output: Some(past.show_compile_output),
            show_participants_list: Some(past.show_participants_list),
            // Off whatever the past contest did: the overlays read with a
            // key, and a replay must not publish real names a second time.
            public_results: Some(false),
            contest_type: contest_type.clone(),
        })
        .await?;
    // A contest the replay cannot finish setting up is deleted again.
    let prepared = async {
        for problem in &problems {
            admin
                .add_problem_to_contest(
                    contest.id,
                    &AddContestProblemRequest {
                        problem_id: problem.problem_id,
                        label: problem.label.clone(),
                        position: Some(problem.position),
                    },
                )
                .await?;
        }

        let mut summary = Summary {
            contest_id: contest.id,
            speed: args.speed,
            ..Summary::default()
        };
        copy_configs(
            &admin,
            past_id,
            contest.id,
            &problems,
            &args.configs,
            &mut summary,
        )
        .await?;

        // One new user per participant, under the participant's name.
        let index_of: HashMap<i32, u32> = user_ids
            .iter()
            .enumerate()
            .map(|(i, &user)| (user, i as u32))
            .collect();
        for chunk in participants.chunks(1_000).enumerate() {
            let (batch, chunk) = chunk;
            let response = admin
                .bulk_add_participants(
                    contest.id,
                    &BulkAddParticipantsRequest {
                        usernames: Vec::new(),
                        create_users: chunk
                            .iter()
                            .enumerate()
                            .map(|(i, participant)| {
                                let index = (batch * 1_000 + i) as u32;
                                CreateUserEntry {
                                    username: contestant_username(&run_id, index),
                                    display_name: Some(participant.display_name.clone()),
                                    password: Some(contestant_password(&run_id, index)),
                                }
                            })
                            .collect(),
                    },
                )
                .await?;
            ensure!(
                response.not_found.is_empty(),
                "enrolling found no user named {}",
                response.not_found.join(", ")
            );
        }
        let details = team_details(&run_id, &participants);
        for chunk in details.chunks(1_000) {
            let response = admin
                .assign_seats(
                    contest.id,
                    &AssignSeatsRequest {
                        seats: chunk.to_vec(),
                    },
                )
                .await?;
            ensure!(
                response.not_enrolled.is_empty(),
                "the copy enrolled no user named {}",
                response.not_enrolled.join(", ")
            );
        }
        anyhow::Ok((summary, index_of))
    }
    .await;
    let (mut summary, index_of) = match prepared {
        Ok(prepared) => prepared,
        Err(e) => {
            if let Err(cleanup) = admin.delete_contest(contest.id).await {
                eprintln!(
                    "replay: contest {} is left half made: {cleanup}",
                    contest.id
                );
            }
            return Err(e);
        }
    };
    println!(
        "replay: contest {} starts at {start}, open its overlays now",
        contest.id
    );

    // Every contestant signs in before the start, so none is late for it.
    let signed_in: HashMap<u32, Client> = futures::stream::iter(index_of.values().map(|&index| {
        let (url, run_id) = (args.url.clone(), run_id.clone());
        async move {
            let client = Client::new(
                url,
                AuthCreds::UsernamePassword {
                    username: contestant_username(&run_id, index),
                    password: contestant_password(&run_id, index),
                },
            )
            .await?;
            anyhow::Ok((index, client))
        }
    }))
    .buffer_unordered(32)
    .try_collect()
    .await?;

    // The replay itself: each submission goes out when it is due, and only
    // the wait for its verdict takes one of `concurrency` slots, so a judging
    // backlog never delays a submission.
    let base = Instant::now()
        + (start - admin.server_now().await?)
            .to_std()
            .unwrap_or_default();
    let slots = Arc::new(Semaphore::new(args.concurrency.max(1)));
    let timeout = Duration::from_secs(args.per_job_timeout);
    let results = Arc::new(Mutex::new(Outcomes::default()));
    let mut tasks = tokio::task::JoinSet::new();
    for replayed in due {
        let Some((request, problem_id, verdict)) = originals.get(&replayed.id).cloned() else {
            bail!("submission {} was not read", replayed.id);
        };
        let client = signed_in[&index_of[&replayed.user_id]].clone();
        let (slots, results, contest_id) = (slots.clone(), results.clone(), contest.id);
        let due_at = base + replayed.at;
        tasks.spawn(async move {
            tokio::time::sleep_until(due_at.into()).await;
            let outcome = async {
                let sent = Instant::now();
                let late = sent.saturating_duration_since(due_at);
                let made = client
                    .create_contest_submission(contest_id, problem_id, &request)
                    .await?;
                let _slot = slots.acquire_owned().await;
                let (_, judged) = client
                    .wait_for_submission_at(made.id, timeout, Pace::CHECK)
                    .await?;
                let now = judged.result.as_ref().and_then(|r| r.verdict.clone());
                anyhow::Ok((late, sent.elapsed(), now != verdict))
            }
            .await;
            results.lock().await.record(outcome);
        });
    }
    while tasks.join_next().await.is_some() {}
    let outcomes = std::mem::take(&mut *results.lock().await);
    outcomes.fill(&mut summary);
    if let Some(path) = &args.out {
        std::fs::write(path, serde_json::to_vec_pretty(&summary)?)?;
    }
    Ok(summary)
}

/// Copies the past contest's contest and contest-problem configs, those
/// `overrides` name written in their place.
async fn copy_configs(
    admin: &Client,
    from: i32,
    to: i32,
    problems: &[crate::dto::ContestProblemResponse],
    overrides: &[ConfigOverride],
    summary: &mut Summary,
) -> anyhow::Result<()> {
    let mut scopes = vec![(
        format!("/api/v1/contests/{from}"),
        format!("/api/v1/contests/{to}"),
    )];
    for problem in problems {
        scopes.push((
            format!("/api/v1/contests/{from}/problems/{}", problem.problem_id),
            format!("/api/v1/contests/{to}/problems/{}", problem.problem_id),
        ));
    }
    for (index, (source, target)) in scopes.iter().enumerate() {
        let stored: Vec<StoredConfig> = admin.get_json_path(&format!("{source}/config")).await?;
        for config in stored {
            if config.updated_at.is_none() {
                continue;
            }
            let name = format!("{}/{} at {source}", config.plugin_id, config.namespace);
            if config.config.is_null() || holds_secret(&config.config) {
                summary.configs_not_copied.push(name);
                continue;
            }
            let replaced = (index == 0)
                .then(|| {
                    overrides
                        .iter()
                        .find(|o| o.plugin == config.plugin_id && o.namespace == config.namespace)
                })
                .flatten();
            let value = replaced.map_or(&config.config, |o| &o.config);
            admin
                .put_config(target, &config.plugin_id, &config.namespace, value)
                .await
                .with_context(|| format!("copying {name}"))?;
        }
    }
    for o in overrides {
        admin
            .put_config(
                &format!("/api/v1/contests/{to}"),
                &o.plugin,
                &o.namespace,
                &o.config,
            )
            .await
            .with_context(|| format!("writing {}/{}", o.plugin, o.namespace))?;
    }
    Ok(())
}

/// Whether `value` holds a kept secret's ref, which names the past item.
fn holds_secret(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(map) => {
            map.contains_key("$secret") || map.values().any(holds_secret)
        }
        serde_json::Value::Array(items) => items.iter().any(holds_secret),
        _ => false,
    }
}

#[derive(Default)]
struct Outcomes {
    late: Vec<Duration>,
    judged: Vec<Duration>,
    changed: u64,
    errors: u64,
}

impl Outcomes {
    fn record(&mut self, outcome: anyhow::Result<(Duration, Duration, bool)>) {
        match outcome {
            Ok((late, judged, changed)) => {
                self.late.push(late);
                self.judged.push(judged);
                self.changed += u64::from(changed);
            }
            Err(e) => {
                eprintln!("replay: a submission failed: {e:#}");
                self.errors += 1;
            }
        }
    }

    fn fill(self, summary: &mut Summary) {
        let quantile = |values: &[Duration], q: f64| -> u64 {
            let mut histogram = Histogram::<u64>::new_with_bounds(1, 3_600_000, 3)
                .expect("an hour in milliseconds, to 3 digits");
            for value in values {
                histogram.saturating_record(value.as_millis() as u64);
            }
            histogram.value_at_quantile(q)
        };
        summary.submissions = self.late.len() as u64 + self.errors;
        summary.errors = self.errors;
        summary.changed_verdicts = self.changed;
        summary.late_p95_ms = quantile(&self.late, 0.95);
        summary.late_max_ms = self.late.iter().max().map_or(0, |d| d.as_millis() as u64);
        summary.judged_p50_ms = quantile(&self.judged, 0.5);
        summary.judged_p95_ms = quantile(&self.judged, 0.95);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-05-01T09:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
            + chrono::Duration::minutes(minutes)
    }

    #[test]
    fn a_submission_is_due_at_its_contest_time_divided_by_the_speed() {
        let due = schedule(
            &[(2, 7, at(100)), (1, 7, at(20)), (3, 8, at(299))],
            &[7, 8],
            at(0),
            chrono::Duration::minutes(300),
            20.0,
        );
        assert_eq!(
            due,
            vec![
                Replayed {
                    id: 1,
                    user_id: 7,
                    at: Duration::from_secs(60)
                },
                Replayed {
                    id: 2,
                    user_id: 7,
                    at: Duration::from_secs(300)
                },
                Replayed {
                    id: 3,
                    user_id: 8,
                    at: Duration::from_secs(897)
                },
            ]
        );
    }

    #[test]
    fn only_participants_within_the_contest_are_replayed() {
        let due = schedule(
            &[
                (1, 9, at(10)),
                (2, 7, at(-5)),
                (3, 7, at(301)),
                (4, 7, at(300)),
            ],
            &[7],
            at(0),
            chrono::Duration::minutes(300),
            1.0,
        );
        assert_eq!(due.iter().map(|r| r.id).collect::<Vec<_>>(), vec![4]);
    }

    #[test]
    fn a_config_override_names_its_plugin_and_namespace() {
        let o = parse_override(r#"alpha/contest={"freeze_minutes":12}"#).unwrap();
        assert_eq!(
            (o.plugin.as_str(), o.namespace.as_str()),
            ("alpha", "contest")
        );
        assert_eq!(o.config["freeze_minutes"], 12);
        assert!(parse_override("alpha=1").is_err());
        assert!(parse_speed("21").is_err());
        assert!(parse_speed("0.5").is_err());
    }

    #[test]
    fn the_summary_reads_judging_times_in_whole_milliseconds() {
        let mut outcomes = Outcomes::default();
        for secs in [6, 12, 21] {
            outcomes.record(Ok((
                Duration::from_millis(40),
                Duration::from_secs(secs),
                false,
            )));
        }
        let mut summary = Summary::default();
        outcomes.fill(&mut summary);
        assert_eq!(summary.submissions, 3);
        assert!(
            (11_990..=12_010).contains(&summary.judged_p50_ms),
            "{}",
            summary.judged_p50_ms
        );
        assert!(summary.judged_p95_ms >= 20_990, "{}", summary.judged_p95_ms);
    }

    #[test]
    fn each_copy_gets_its_participants_team_details() {
        let participant = |user_id, organization: Option<&str>| Participant {
            user_id,
            display_name: format!("team {user_id}"),
            members: if organization.is_some() {
                vec!["Ana".into(), "Bo".into()]
            } else {
                Vec::new()
            },
            organization: organization.map(str::to_owned),
            short_name: organization.map(|_| "T".to_owned()),
            pronunciation: None,
        };
        let plan = team_details(
            "01a2b3",
            &[
                participant(7, None),
                participant(9, Some("Tsinghua University")),
            ],
        );
        assert_eq!(plan.len(), 1, "a team with no details is left alone");
        assert_eq!(plan[0].username, contestant_username("01a2b3", 1));
        assert_eq!(plan[0].organization.as_deref(), Some("Tsinghua University"));
        assert_eq!(plan[0].short_name.as_deref(), Some("T"));
        assert_eq!(plan[0].members, ["Ana", "Bo"]);
        assert_eq!(
            (plan[0].room.as_deref(), plan[0].seat.as_deref()),
            (None, None)
        );
    }

    #[test]
    fn a_replay_is_known_by_the_first_line_of_its_description() {
        let description = format!("{REPLAY_MARK}01a2b3\n\nThe past contest's text.");
        assert_eq!(replay_run(&description), Some("01a2b3"));
        assert_eq!(replay_run("A real contest."), None);
        assert_eq!(replay_run(REPLAY_MARK), None);
        assert_eq!(replay_run(&format!("text\n{REPLAY_MARK}01a2b3")), None);
    }

    #[test]
    fn a_kept_secret_is_never_copied() {
        assert!(holds_secret(&serde_json::json!({"a": [{"$secret": "r1"}]})));
        assert!(!holds_secret(&serde_json::json!({"a": [1, "x"]})));
    }
}
