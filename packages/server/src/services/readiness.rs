//! Readiness: everything a problem or contest still lacks before it can be
//! judged as set up, and a contest before anyone can enter it, read when asked
//! for, off the judging path.
//!
//! A problem is checked by what judging itself needs: test cases to judge
//! against, a plugin for each key its unit needs (`PluginLifecycle::needs`),
//! each of them open (`PluginLifecycle::closed_by`), and, where its checker
//! format's provider declares that its checker compiles the problem's
//! checker source, a stored source with a file it compiles
//! (`providers::checker_language_of`). The plugins' own findings come from
//! the config checks (`services::config_issues`). The host names no plugin
//! here: every rule reads a manifest declaration as the fleet recorded it.

use std::collections::{BTreeMap, HashMap};

use broccoli_api_types::readiness::{ContestReadiness, ProblemReadiness, ReadinessIssue};
use plugin_core::manifest::ConfigScope;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect};

use crate::entity::{contest, contest_problem, contest_user, problem, test_case};
use crate::error::AppError;
use crate::providers::{KnownKeys, Provided};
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
    let test_cases = test_case::Entity::find()
        .filter(test_case::Column::ProblemId.eq(problem.id))
        .count(&state.db)
        .await?;
    let checker_language = crate::providers::checker_language_of(&state.db, problem.id).await?;
    let mut keys = Keys::new(state);
    let mut issues = problem_issues(
        state,
        &mut keys,
        problem,
        &problem.default_contest_type,
        test_cases,
        checker_language.as_deref(),
    )
    .await;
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
/// judges them, in contest order. Its reads are bounded whatever the number
/// of problems: one for the problems, one for their test case counts, one
/// for their checker languages, one for a participant and one config check of
/// them all.
pub(crate) async fn contest_readiness(
    state: &AppState,
    contest: &contest::Model,
) -> Result<ContestReadiness, AppError> {
    let entries: Vec<(contest_problem::Model, problem::Model)> = contest_problem::Entity::find()
        .filter(contest_problem::Column::ContestId.eq(contest.id))
        .order_by_asc(contest_problem::Column::Position)
        .order_by_asc(contest_problem::Column::ProblemId)
        .find_also_related(problem::Entity)
        .all(&state.db)
        .await?
        .into_iter()
        .filter_map(|(entry, problem)| {
            problem
                .filter(|p| p.deleted_at.is_none())
                .map(|problem| (entry, problem))
        })
        .collect();
    let ids: Vec<i32> = entries.iter().map(|(_, problem)| problem.id).collect();
    let test_cases: HashMap<i32, i64> = test_case::Entity::find()
        .select_only()
        .column(test_case::Column::ProblemId)
        .column_as(test_case::Column::Id.count(), "count")
        .filter(test_case::Column::ProblemId.is_in(ids.clone()))
        .group_by(test_case::Column::ProblemId)
        .into_tuple::<(i32, i64)>()
        .all(&state.db)
        .await?
        .into_iter()
        .collect();
    let checker_languages = crate::providers::checker_languages_of(&state.db, &ids).await?;

    let mut keys = Keys::new(state);
    let mut issues = Vec::new();
    if let Some(contest_type) = &contest.contest_type {
        issues.extend(keys.issue(Provided::ContestType, contest_type).await);
    }
    if entries.is_empty() {
        issues.push(ReadinessIssue::NoProblems);
    }
    if contest.activate_time.is_none() {
        issues.push(ReadinessIssue::NotActivated);
    }
    if !contest.is_public
        && contest_user::Entity::find()
            .filter(contest_user::Column::ContestId.eq(contest.id))
            .one(&state.db)
            .await?
            .is_none()
    {
        issues.push(ReadinessIssue::NoParticipants);
    }

    // Every config of the contest and of its problems as it judges them,
    // checked at once: the problem-scope ones go to their problem, the rest
    // to the contest, and a plugin that cannot check here is named once.
    let (configs, undecided) = config_issues_and_undecided(
        &state.db,
        &ConfigChecker::of(state),
        Subject::ContestReadiness(contest.id),
        Reads::Committed,
    )
    .await?;
    issues.extend(
        undecided
            .into_iter()
            .map(|plugin_id| ReadinessIssue::ConfigsUnchecked { plugin_id }),
    );
    let mut contest_configs = Vec::new();
    let mut problem_configs: BTreeMap<i32, Vec<IncompatibleConfig>> = BTreeMap::new();
    for config in configs {
        match (config.scope, config.problem_id) {
            (ConfigScope::Problem, Some(problem_id)) => {
                problem_configs.entry(problem_id).or_default().push(config)
            }
            _ => contest_configs.push(config),
        }
    }

    let mut problems = Vec::with_capacity(entries.len());
    for (entry, problem) in entries {
        let contest_type = contest
            .contest_type
            .as_deref()
            .unwrap_or(&problem.default_contest_type);
        let mut problem_issues = problem_issues(
            state,
            &mut keys,
            &problem,
            contest_type,
            test_cases
                .get(&problem.id)
                .copied()
                .unwrap_or(0)
                .try_into()
                .unwrap_or(u64::MAX),
            checker_languages
                .get(&problem.id)
                .and_then(Option::as_deref),
        )
        .await;
        // The contest's own type is listed once, on the contest.
        if contest.contest_type.is_some() {
            problem_issues.retain(|issue| !is_about(issue, Provided::ContestType));
        }
        let config_issues = problem_configs.remove(&problem.id).unwrap_or_default();
        problems.push(ProblemReadiness {
            problem_id: problem.id,
            title: problem.title,
            label: Some(entry.label),
            ready: problem_issues.is_empty() && config_issues.is_empty(),
            issues: problem_issues,
            config_issues,
        });
    }

    Ok(ContestReadiness {
        contest_id: contest.id,
        ready: issues.is_empty() && contest_configs.is_empty() && problems.iter().all(|p| p.ready),
        issues,
        config_issues: contest_configs,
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

/// What keeps `problem`, with `test_cases` test cases and a checker source
/// compiled as `checker_language`, from being judged under `contest_type`.
async fn problem_issues(
    state: &AppState,
    keys: &mut Keys<'_>,
    problem: &problem::Model,
    contest_type: &str,
    test_cases: u64,
    checker_language: Option<&str>,
) -> Vec<ReadinessIssue> {
    let mut issues = Vec::new();
    if test_cases == 0 {
        issues.push(ReadinessIssue::NoTestCases);
    }

    let lifecycle = &state.plugin_lifecycle;
    let needs = lifecycle.needs_on(contest_type, problem, None, checker_language);
    for (kind, key) in needs.each() {
        issues.extend(keys.issue(kind, key).await);
    }

    if let Some(format) = needs.checker_format
        && checker_language.is_none()
        && let Some((plugin_id, namespace)) = lifecycle.checker_source_of(format)
    {
        issues.push(ReadinessIssue::NoCheckerSource {
            format: format.to_string(),
            plugin_id,
            namespace,
        });
    }
    issues
}

/// The fleet's keys of each kind, read once per kind for one answer.
struct Keys<'a> {
    state: &'a AppState,
    known: HashMap<Provided, KnownKeys>,
}

impl<'a> Keys<'a> {
    fn new(state: &'a AppState) -> Self {
        Self {
            state,
            known: HashMap::new(),
        }
    }

    /// What keeps work needing `key` (a `kind` of key) from running: no
    /// plugin provides it, or every provider is disabled or loaded nowhere.
    async fn issue(&mut self, kind: Provided, key: &str) -> Option<ReadinessIssue> {
        if let Some(closed_by) = self.state.plugin_lifecycle.key_closure(kind, key) {
            return Some(ReadinessIssue::PluginClosed { closed_by });
        }
        if !self.known.contains_key(&kind) {
            let known = self.state.known_keys(kind).await;
            self.known.insert(kind, known);
        }
        (!self.known[&kind].contains(key)).then(|| ReadinessIssue::NoProvider {
            provides: kind,
            key: key.to_string(),
        })
    }
}

fn is_about(issue: &ReadinessIssue, kind: Provided) -> bool {
    match issue {
        ReadinessIssue::NoProvider { provides, .. } => *provides == kind,
        ReadinessIssue::PluginClosed { closed_by } => closed_by.provides == kind,
        _ => false,
    }
}
