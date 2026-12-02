use broccoli_server_sdk::prelude::*;
use serde::Deserialize;

use crate::config::{ContestConfig, ProblemConfig};
use crate::standings::{Participant, Problem, Submission, SubmissionRow, calculate};

pub fn handle_contest_info(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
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
    let mut body = serde_json::to_value(config)?;
    body["phase"] = serde_json::json!(info.phase.stage());
    body["problem_count"] = serde_json::json!(problem_count);
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(body),
        per_viewer: false,
    })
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
) -> Result<PluginHttpResponse, ApiError> {
    let (contest_id, info, config) = load_context(host, req)?;

    let problems = load_problems(host, contest_id)?;

    let mut p = Params::new();
    let sql = format!(
        "SELECT cu.user_id, u.username, u.display_name FROM contest_user cu \
         JOIN \"user\" u ON u.id = cu.user_id \
         WHERE cu.contest_id = {} ORDER BY cu.user_id",
        p.bind(contest_id)
    );
    let participants: Vec<Participant> = host.db.query_with_args(&sql, &p.into_args())?;

    let rows: Vec<SubmissionRow> = host.db.query_with_args(&submissions_sql(), &[contest_id])?;
    let submissions: Vec<Submission> = rows.into_iter().map(Submission::from).collect();
    let standings = calculate(participants, problems, submissions, &config)?;
    let advancement = standings.advancement(info.phase.has_ended());
    let mut body = serde_json::to_value(standings)?;
    body["phase"] = serde_json::json!(info.phase.stage());
    body["advancement"] = serde_json::to_value(advancement)?;

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(body),
        per_viewer: false,
    })
}

/// Each contest submission as the host shows it, for the contest bound as
/// `$1`. The submission row projects its current judgement, so its status and
/// verdict are the result to read (see `SubmissionRow`), whatever judgements
/// it has. Its time is on its contestant's clock, to the millisecond: a
/// pause leaves it out, a late start counts from the contestant's start, and
/// a submission counts while that time is within the contest's length,
/// however far a pause moved the end.
fn submissions_sql() -> String {
    let elapsed = broccoli_server_sdk::contest::participant_elapsed_ms_sql(
        "c",
        "cu.start_offset_seconds",
        "s.created_at",
    );
    format!(
        "SELECT s.id AS submission_id, s.user_id, s.problem_id, \
                ({elapsed} * 1000)::bigint AS submitted_at_us, \
                s.status, s.verdict \
         FROM submission s \
         JOIN contest c ON c.id = s.contest_id \
         JOIN contest_user cu ON cu.contest_id = c.id AND cu.user_id = s.user_id \
         JOIN contest_problem cp ON cp.contest_id = c.id AND cp.problem_id = s.problem_id \
         WHERE s.contest_id = $1 AND s.contest_type = 'codelink-qualifier' \
           AND {elapsed} >= 0 \
           AND {elapsed} <= EXTRACT(EPOCH FROM (c.end_time - c.start_time)) * 1000 \
         ORDER BY s.created_at, s.id"
    )
}
