use broccoli_server_sdk::prelude::*;
use serde::{Deserialize, Serialize};

use crate::config::{ContestConfig, ProblemConfig};
use crate::refusal::Refusal;
use crate::standings::{
    Advancement, Participant, Problem, Ranking, Standings, Submission, SubmissionRow, calculate,
};

/// The contest's rules and where it stands.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ContestInfo {
    #[serde(flatten)]
    config: ContestConfig,
    phase: ContestStage,
    problem_count: usize,
}

/// The board in the ranking asked for.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StandingsView {
    #[serde(flatten)]
    standings: Standings,
    phase: ContestStage,
    /// Null until the contest has ended and every submission is judged.
    advancement: Option<Advancement>,
    /// The ranking the rows are in.
    ranking: Ranking,
}

pub fn handle_contest_info(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<ContestInfo>, ApiError> {
    let (contest_id, info, config) = load_context(host, req)?;
    #[derive(Deserialize)]
    struct ProblemCount {
        problem_count: usize,
    }
    let mut p = Params::new();
    let sql = format!(
        "SELECT COUNT(*) AS problem_count FROM contest_problem WHERE contest_id = {}",
        p.bind(contest_id)
    );
    let problem_count = host
        .db
        .query_one_with_args::<ProblemCount>(&sql, &p.into_args())?
        .ok_or_else(|| SdkError::Other("Missing Codelink problem count".into()))?
        .problem_count;
    Ok(Answer(ContestInfo {
        config,
        phase: info.phase.stage(),
        problem_count,
    }))
}

fn load_context<'r>(
    host: &Host,
    req: &'r PluginHttpRequest,
) -> Result<(i32, &'r RouteContest, ContestConfig), ApiError> {
    let info = req.contest()?;
    let config = ContestConfig::load(host, info.id)?;
    Ok((info.id, info, config))
}

/// The contest's problems in contest order, each with its configured points.
pub fn load_problems(host: &Host, contest_id: i32) -> Result<Vec<Problem>, SdkError> {
    let mut p = Params::new();
    let sql = format!(
        "SELECT problem_id, label FROM contest_problem \
         WHERE contest_id = {} ORDER BY position, problem_id",
        p.bind(contest_id)
    );
    #[derive(serde::Deserialize)]
    struct ProblemRow {
        problem_id: i32,
        label: Option<String>,
    }
    let rows: Vec<ProblemRow> = host.db.query_with_args(&sql, &p.into_args())?;
    rows.into_iter()
        .map(|row| {
            Ok(Problem {
                points: ProblemConfig::load(host, contest_id, row.problem_id)?.points,
                problem_id: row.problem_id,
                label: row.label,
            })
        })
        .collect()
}

/// The `contest` namespace's validate function: reports fewer advancement
/// places than the contest's problems let qualify directly
/// ([`ContestConfig::capacity_issues`]) as an issue, since the problems
/// decide it as much as the config: a save is never refused for it, and the
/// contest's config issues list it until the places or the problems change.
/// The host runs it on every qualifier contest, its defaults where none is
/// stored, whenever it lists the contest's config issues.
pub fn validate_contest_config(
    host: &Host,
    input: &ConfigValidateInput,
) -> Result<ConfigValidateOutput, SdkError> {
    let config: ContestConfig = input.parse()?;
    let contest_id = input
        .contest_id
        .ok_or_else(|| SdkError::Other("a contest config belongs to a contest".into()))?;
    let points: Vec<usize> = load_problems(host, contest_id)?
        .iter()
        .map(|problem| problem.points)
        .collect();
    Ok(ConfigValidateOutput {
        issues: config.capacity_issues(&points),
        ..Default::default()
    })
}

pub fn handle_standings(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<Answer<StandingsView>, ApiError> {
    let (contest_id, info, config) = load_context(host, req)?;
    let Some(ranking) = Ranking::named(req.query.get("ranking").map(String::as_str)) else {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::UnknownRanking,
            "The ranking must be `points` or `accepted`",
        )
        .into());
    };

    let problems = load_problems(host, contest_id)?;

    // The participant query of `load_participants` in `plugins/ioi/src/api.rs`
    // and `plugins/icpc/src/lib.rs`, in user id order; see
    // `docs/plans/dedup-backlog.md`.
    let mut p = Params::new();
    let sql = format!(
        "SELECT cu.user_id, u.username, u.display_name, \
                cu.disqualified_at IS NOT NULL AS disqualified, cu.disqualified_reason \
         FROM contest_user cu \
         JOIN \"user\" u ON u.id = cu.user_id \
         WHERE cu.contest_id = {} ORDER BY cu.user_id",
        p.bind(contest_id)
    );
    let mut participants: Vec<Participant> = host.db.query_with_args(&sql, &p.into_args())?;
    if !req.is_staff() {
        for participant in &mut participants {
            participant.disqualified_reason = None;
        }
    }

    // Before the start (for a contestant who starts late, their own start)
    // the standings show nobody's results to anyone but staff.
    let rows: Vec<SubmissionRow> = if info.phase.has_started() || req.is_staff() {
        host.db.query_with_args(&submissions_sql(), &[contest_id])?
    } else {
        Vec::new()
    };
    // One read of the contest's clock places every submission on it.
    let clock = broccoli_server_sdk::contest::clock(host, contest_id)?.clock;
    let submissions: Vec<Submission> = rows
        .into_iter()
        .filter_map(|row| row.on_clock(&clock))
        .collect();
    let mut standings = calculate(participants, problems, submissions, &config)?;
    standings.rank_by(ranking);
    if !req.is_staff() {
        standings.hide_submissions();
    }
    let advancement = standings.advancement(info.phase.has_ended());
    Ok(Answer(StandingsView {
        standings,
        phase: info.phase.stage(),
        advancement,
        ranking,
    }))
}

/// Each contest submission as the host shows it, for the contest bound as
/// `$1`. The submission row projects its current judgement, so its status and
/// verdict are the result to read (see `SubmissionRow`), whatever judgements
/// it has. Its instant is read raw, with its contestant's own time, and
/// placed on that contestant's clock in Rust (`SubmissionRow::on_clock`): a
/// pause leaves it out, a late start counts from the contestant's start, and
/// a submission counts while its time is within their length (the contest's
/// and their extra time), however far a pause moved the end.
fn submissions_sql() -> String {
    format!(
        "SELECT s.id AS submission_id, s.user_id, s.problem_id, \
                {created} AS created_ms, {own} AS participant_time, s.status, s.verdict \
         FROM submission s \
         JOIN contest_user cu ON cu.contest_id = s.contest_id AND cu.user_id = s.user_id \
         JOIN contest_problem cp ON cp.contest_id = s.contest_id AND cp.problem_id = s.problem_id \
         WHERE s.contest_id = $1 AND s.contest_type = 'codelink-qualifier' \
         ORDER BY s.created_at, s.id",
        created = broccoli_server_sdk::contest::instant_ms_sql("s.created_at"),
        own = broccoli_server_sdk::contest::participant_time_sql("cu"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frontend_contract_is_current() {
        broccoli_server_sdk::testing::Contract::new()
            .route("api_contest_info", handle_contest_info)
            .route("api_standings", handle_standings)
            .check();
    }
}
