//! Readiness: everything a problem or contest still lacks before it can be
//! judged as set up, read when asked for, off the judging path.
//!
//! A problem is checked by what judging itself needs: test cases to judge
//! against, a plugin for each key its unit needs (`PluginLifecycle::needs`),
//! each of them open (`PluginLifecycle::closed_by`), and, where its checker
//! format's provider declares that its checker compiles the problem's
//! checker source, a stored source with a file it compiles
//! (`providers::checker_language_of`). The plugins' own findings come from
//! the config checks (`services::config_issues`). The host names no plugin
//! here: every rule reads a manifest declaration as the fleet recorded it.

use broccoli_api_types::readiness::{ContestReadiness, ProblemReadiness, ReadinessIssue};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder};

use crate::entity::{contest, contest_problem, problem, test_case};
use crate::error::AppError;
use crate::providers::{FleetProvider, Provided};
use crate::services::config_issues::{ConfigChecker, Subject, config_issues_and_undecided};
use crate::services::plugin_config::{IncompatibleConfig, Reads};
use crate::state::AppState;

/// The readiness of `problem` on its own, judged under its default contest
/// type. Its configs in the contests that use it are listed with
/// `in_contests`.
pub(crate) async fn problem_readiness(
    state: &AppState,
    problem: &problem::Model,
    in_contests: bool,
) -> Result<ProblemReadiness, AppError> {
    let mut issues = problem_issues(state, problem, &problem.default_contest_type).await?;
    let config_issues = checked_configs(
        state,
        Subject::Problem {
            problem_id: problem.id,
            in_contests,
        },
        &mut issues,
    )
    .await?;
    Ok(ProblemReadiness {
        problem_id: problem.id,
        title: problem.title.clone(),
        label: None,
        ready: issues.is_empty() && config_issues.is_empty(),
        issues,
        config_issues,
    })
}

/// The readiness of `contest` and of each of its problems as the contest
/// judges them, in contest order.
pub(crate) async fn contest_readiness(
    state: &AppState,
    contest: &contest::Model,
) -> Result<ContestReadiness, AppError> {
    let entries = contest_problem::Entity::find()
        .filter(contest_problem::Column::ContestId.eq(contest.id))
        .order_by_asc(contest_problem::Column::Position)
        .order_by_asc(contest_problem::Column::ProblemId)
        .find_also_related(problem::Entity)
        .all(&state.db)
        .await?;

    let mut issues = Vec::new();
    if let Some(contest_type) = &contest.contest_type {
        issues.extend(key_issue(state, Provided::ContestType, contest_type).await);
    }
    if entries.is_empty() {
        issues.push(ReadinessIssue::NoProblems);
    }

    let mut problems = Vec::with_capacity(entries.len());
    for (entry, problem) in entries {
        let Some(problem) = problem.filter(|p| p.deleted_at.is_none()) else {
            continue;
        };
        let contest_type = contest
            .contest_type
            .as_deref()
            .unwrap_or(&problem.default_contest_type);
        let mut problem_issues = problem_issues(state, &problem, contest_type).await?;
        // The contest's own type is listed once, on the contest.
        if contest.contest_type.is_some() {
            problem_issues.retain(|issue| !is_about(issue, Provided::ContestType));
        }
        let config_issues = checked_configs(
            state,
            Subject::Problem {
                problem_id: problem.id,
                in_contests: false,
            },
            &mut problem_issues,
        )
        .await?;
        problems.push(ProblemReadiness {
            problem_id: problem.id,
            title: problem.title,
            label: Some(entry.label),
            ready: problem_issues.is_empty() && config_issues.is_empty(),
            issues: problem_issues,
            config_issues,
        });
    }

    let config_issues = checked_configs(state, Subject::Contest(contest.id), &mut issues).await?;
    Ok(ContestReadiness {
        contest_id: contest.id,
        ready: issues.is_empty() && config_issues.is_empty() && problems.iter().all(|p| p.ready),
        issues,
        config_issues,
        problems,
    })
}

/// The configs of `subject` with issues; each plugin whose checks cannot run
/// here is added to `issues` as unchecked.
async fn checked_configs(
    state: &AppState,
    subject: Subject,
    issues: &mut Vec<ReadinessIssue>,
) -> Result<Vec<IncompatibleConfig>, AppError> {
    let (config_issues, undecided) = config_issues_and_undecided(
        &state.db,
        &ConfigChecker::of(state),
        subject,
        Reads::Committed,
    )
    .await?;
    issues.extend(
        undecided
            .into_iter()
            .map(|plugin_id| ReadinessIssue::ConfigsUnchecked { plugin_id }),
    );
    Ok(config_issues)
}

/// What keeps `problem` from being judged under `contest_type`.
async fn problem_issues(
    state: &AppState,
    problem: &problem::Model,
    contest_type: &str,
) -> Result<Vec<ReadinessIssue>, AppError> {
    let mut issues = Vec::new();
    let test_cases = test_case::Entity::find()
        .filter(test_case::Column::ProblemId.eq(problem.id))
        .count(&state.db)
        .await?;
    if test_cases == 0 {
        issues.push(ReadinessIssue::NoTestCases);
    }

    let lifecycle = &state.plugin_lifecycle;
    let checker_language = crate::providers::checker_language_of(&state.db, problem.id).await?;
    let needs = lifecycle.needs_on(contest_type, problem, None, checker_language.as_deref());
    for (kind, key) in needs.each() {
        issues.extend(key_issue(state, kind, key).await);
    }

    if let Some(format) = needs.checker_format
        && checker_language.is_none()
        && let FleetProvider::Plugin(plugin_id) =
            lifecycle.provider(Provided::CheckerFormat, format)
        && let Some(compiled) = lifecycle.governs(&plugin_id).and_then(|governs| {
            governs
                .checker_languages
                .into_iter()
                .find(|language| language.format == format)
        })
    {
        issues.push(ReadinessIssue::NoCheckerSource {
            format: format.to_string(),
            plugin_id,
            namespace: compiled.namespace,
        });
    }
    Ok(issues)
}

/// What keeps work needing `key` (a `kind` of key) from running: no plugin
/// provides it, or every provider is disabled or loaded nowhere.
async fn key_issue(state: &AppState, kind: Provided, key: &str) -> Option<ReadinessIssue> {
    if let Some(closed_by) = state.plugin_lifecycle.key_closure(kind, key) {
        return Some(ReadinessIssue::PluginClosed { closed_by });
    }
    (!state.known_keys(kind).await.contains(key)).then(|| ReadinessIssue::NoProvider {
        provides: kind,
        key: key.to_string(),
    })
}

fn is_about(issue: &ReadinessIssue, kind: Provided) -> bool {
    match issue {
        ReadinessIssue::NoProvider { provides, .. } => *provides == kind,
        ReadinessIssue::PluginClosed { closed_by } => closed_by.provides == kind,
        _ => false,
    }
}
