//! Who may call a plugin route, and the resources it addresses. The proxy
//! runs [`authorize`] before every plugin route handler, so a plugin never
//! decides contest or problem visibility, contest phases or authentication
//! itself: it declares them in `plugin.toml` and receives the result.
//!
//! Every answer matches the core route for the same resource: 401 without a
//! (fresh) token, 403 for a missing permission, 404 for a contest or problem
//! the caller cannot read (the visibility kernel decides), 400 for a path
//! parameter that is not an id or for a problem of a contest that has not
//! started, for everyone or for a late starter.

use std::collections::HashMap;

use broccoli_server_sdk::types::{BroadcastScope, RouteContest};
use plugin_core::manifest::{ContestTarget, RouteAccess, RouteTarget};

use crate::error::AppError;
use crate::extractors::auth::AuthUser;
use crate::services::broadcast_key::BroadcastPass;
use crate::state::AppState;
use crate::utils::contest::{
    ContestPhase, contest_phase, find_contest, is_contest_participant, own_start_pending,
    participant_gate, publishes_results, require_contest_started, require_own_start,
};
use crate::visibility::{Action, ProblemScope, Resource, Subject, VisibilityKernel};

/// What a route addresses, resolved and checked for its caller.
#[derive(Debug, Default)]
pub struct Resolved {
    pub contest: Option<RouteContest>,
    pub problem_id: Option<i32>,
    /// The contest's row as authorizing read it, so what the route asks of
    /// the contest next (`results_held`) reads no row again.
    pub row: Option<crate::entity::contest::Model>,
}

/// Check that `caller` may call a route with `access`, and resolve what the
/// route addresses from its path `params`. A request that carries a
/// broadcast key (`pass`) has no `caller`: the key reads its contest's
/// spectator routes, sends to its contest's broadcast routes of its scope,
/// and is anonymous everywhere else. `route_key` names the route for a
/// broadcast route's per-key quota.
pub async fn authorize(
    state: &AppState,
    caller: Option<&AuthUser>,
    pass: Option<BroadcastPass>,
    access: &RouteAccess,
    params: &HashMap<String, String>,
    route_key: &str,
) -> Result<Resolved, AppError> {
    let (permission, target) = match access {
        RouteAccess::Public => return Ok(Resolved::default()),
        RouteAccess::SignedIn { permission, target } => (permission, target),
        RouteAccess::Spectator {
            contest,
            contest_type,
        } => {
            return spectate(state, caller, pass, contest, contest_type.as_ref(), params).await;
        }
        RouteAccess::Broadcast {
            contest,
            contest_type,
            scopes,
            limits,
        } => {
            let resolved =
                send_with_key(state, pass, contest, contest_type.as_ref(), scopes, params).await?;
            // Counted only once the key is known to be this route's: a key
            // that may not send here never spends its own quota.
            if let Some(pass) = pass {
                crate::services::window_quota::admit(
                    &state.mq,
                    &format!("broadcast-route:{}:{}", pass.key_id, route_key),
                    u64::from(limits.per_second),
                    std::time::Duration::from_secs(1),
                )
                .await?;
            }
            return Ok(resolved);
        }
    };
    let user = caller.ok_or(AppError::TokenMissing)?;
    if let Some(permission) = permission {
        user.require_permission(permission)?;
    }
    match target {
        RouteTarget::Nothing => Ok(Resolved::default()),
        RouteTarget::Problem { problem } => {
            let problem_id = path_id(params, problem)?;
            let kernel = VisibilityKernel::new(state, Subject::from_auth_user(user));
            let decision = kernel
                .decide(Action::Read, ProblemScope::standalone(problem_id).problem())
                .await?;
            if decision.is_denied() {
                return Err(AppError::NotFound("Problem not found".into()));
            }
            if let Some(outage) = decision.outage() {
                return Err(outage.clone().into());
            }
            Ok(Resolved {
                contest: None,
                problem_id: Some(problem_id),
                row: None,
            })
        }
        RouteTarget::Contest(target) => resolve_contest(state, user, target, params).await,
    }
}

async fn resolve_contest(
    state: &AppState,
    user: &AuthUser,
    target: &ContestTarget,
    params: &HashMap<String, String>,
) -> Result<Resolved, AppError> {
    let contest_id = path_id(params, &target.contest)?;
    let problem_id = target
        .problem
        .as_deref()
        .map(|name| path_id(params, name))
        .transpose()?;
    let contest = find_contest(&state.db, contest_id).await?;
    if target
        .contest_type
        .as_ref()
        .is_some_and(|served| contest.contest_type.as_ref() != Some(served))
    {
        return Err(AppError::NotFound("Contest not found".into()));
    }

    let kernel = VisibilityKernel::new(state, Subject::from_auth_user(user));
    kernel.know_contest(contest.clone());
    let mut resources = vec![Resource::Contest(contest_id)];
    resources.extend(problem_id.map(|p| ProblemScope::in_contest(contest_id, p).problem()));
    let decisions = kernel.decide_batch(Action::Read, &resources).await?;
    if decisions[0].is_denied() {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    // A contest's problems are its own only once it starts: before then a
    // route that addresses one answers what the core problem routes answer
    // (`require_problem_part_reachable`), whether or not the problem is in
    // the contest, so it neither serves nor reveals one early.
    if problem_id.is_some() {
        require_contest_started(user, &contest, state.clock.now())?;
        require_own_start(&state.db, user, &contest, state.clock.now()).await?;
    }
    if decisions.get(1).is_some_and(|d| d.is_denied()) {
        return Err(AppError::NotFound("Contest problem not found".into()));
    }
    // The route serves the problem as the plugin governing it would let the
    // caller read it; while that plugin cannot decide, the route cannot run.
    if let Some(outage) = decisions.iter().find_map(|d| d.outage()) {
        return Err(outage.clone().into());
    }

    let participant = match kernel.participates(contest_id) {
        Some(participant) => participant,
        None => is_contest_participant(&state.db, contest_id, user.user_id).await?,
    };
    if target.participant {
        participant_gate(user, &contest, participant)?;
    }
    // A contestant who starts late sees the contest as not started until
    // their own start, so a route shows them what it shows before the start
    // (a scoreboard with nobody's results), never the contest so far.
    let now = state.clock.now();
    let phase = match contest_phase(&contest, now) {
        ContestPhase::Running if own_start_pending(&state.db, user, &contest, now).await? => {
            ContestPhase::Upcoming
        }
        phase => phase,
    };
    Ok(Resolved {
        contest: Some(RouteContest {
            id: contest.id,
            contest_type: contest.contest_type.clone(),
            is_public: contest.is_public,
            phase,
            participant,
            broadcast: None,
            results_held: None,
            results_hold: None,
        }),
        problem_id,
        row: Some(contest),
    })
}

/// A spectator route's contest: as a `user` route resolves it for a caller
/// who may read the contest, and otherwise, signed in or not, only while the
/// contest is active and publishes its results, or for a broadcast key
/// (`pass`) issued for this contest, whatever it publishes. A spectator is
/// no participant; what the route shows them is the plugin's to decide, as
/// it decides for any viewer who is neither a participant nor staff.
async fn spectate(
    state: &AppState,
    caller: Option<&AuthUser>,
    pass: Option<BroadcastPass>,
    contest: &str,
    contest_type: Option<&String>,
    params: &HashMap<String, String>,
) -> Result<Resolved, AppError> {
    if let Some(user) = caller {
        let target = ContestTarget {
            contest: contest.to_string(),
            problem: None,
            contest_type: contest_type.cloned(),
            participant: false,
        };
        match resolve_contest(state, user, &target, params).await {
            Err(AppError::NotFound(_)) => {}
            resolved => return resolved,
        }
    }
    let contest_id = path_id(params, contest)?;
    let contest = find_contest(&state.db, contest_id).await?;
    let now = state.clock.now();
    let broadcast = pass
        .filter(|pass| pass.contest_id == contest.id)
        .map(|pass| pass.scope);
    if !spectators_may_read(&contest, contest_type, broadcast.is_some(), now) {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    let phase = contest_phase(&contest, now);
    Ok(Resolved {
        contest: Some(RouteContest {
            id: contest.id,
            contest_type: contest.contest_type.clone(),
            is_public: contest.is_public,
            phase,
            participant: false,
            broadcast,
            results_held: None,
            results_hold: None,
        }),
        problem_id: None,
        row: Some(contest),
    })
}

/// A broadcast route: only a broadcast key of a scope it takes, for the
/// contest it names, reaches it. Without a key it answers 401, as a
/// signed-in route answers a caller with no token; a key for another
/// contest, or a contest of another type, answers 404, as a contest the
/// caller cannot read does; a key of another scope answers 403.
async fn send_with_key(
    state: &AppState,
    pass: Option<BroadcastPass>,
    contest: &str,
    contest_type: Option<&String>,
    scopes: &[BroadcastScope],
    params: &HashMap<String, String>,
) -> Result<Resolved, AppError> {
    let pass = pass.ok_or(AppError::TokenMissing)?;
    let contest_id = path_id(params, contest)?;
    if pass.contest_id != contest_id {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    if !scopes.contains(&pass.scope) {
        return Err(AppError::PermissionDenied);
    }
    let contest = find_contest(&state.db, contest_id).await?;
    if contest_type.is_some_and(|served| contest.contest_type.as_ref() != Some(served)) {
        return Err(AppError::NotFound("Contest not found".into()));
    }
    let phase = contest_phase(&contest, state.clock.now());
    Ok(Resolved {
        contest: Some(RouteContest {
            id: contest.id,
            contest_type: contest.contest_type.clone(),
            is_public: contest.is_public,
            phase,
            participant: false,
            broadcast: Some(pass.scope),
            results_held: None,
            results_hold: None,
        }),
        problem_id: None,
        row: Some(contest),
    })
}

/// Whether a caller who cannot otherwise read `contest` may read a spectator
/// route serving `contest_type` on it at `now`: only while the contest
/// publishes its results (`publishes_results`), or with a broadcast key for
/// it (`broadcast`), and only if it is of the route's type. Anything else
/// answers 404, as a contest the caller cannot read does.
fn spectators_may_read(
    contest: &crate::entity::contest::Model,
    contest_type: Option<&String>,
    broadcast: bool,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    (broadcast || publishes_results(contest, now))
        && contest_type.is_none_or(|served| contest.contest_type.as_ref() == Some(served))
}

/// The id in path parameter `name`. The router matched the route, so the
/// parameter is present; a value that is not an id is a 400, as on core
/// routes.
fn path_id(params: &HashMap<String, String>, name: &str) -> Result<i32, AppError> {
    params
        .get(name)
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| AppError::Validation(format!("Invalid path parameter: {name}")))
}

/// Write the ids `resolved` names back into the path parameters that named
/// them, and into `path`, so `/contests/007/x` and `/contests/7/x` reach the
/// plugin, and a shared read's key, as the same request.
pub fn canonical_ids(
    access: &RouteAccess,
    resolved: &Resolved,
    params: &mut HashMap<String, String>,
    path: &mut String,
) {
    let target = match access {
        RouteAccess::Public => return,
        RouteAccess::Spectator { contest, .. } | RouteAccess::Broadcast { contest, .. } => {
            &RouteTarget::Contest(ContestTarget {
                contest: contest.clone(),
                problem: None,
                contest_type: None,
                participant: false,
            })
        }
        RouteAccess::SignedIn { target, .. } => target,
    };
    let named: Vec<(&str, Option<i32>)> = match target {
        RouteTarget::Nothing => Vec::new(),
        RouteTarget::Problem { problem } => vec![(problem.as_str(), resolved.problem_id)],
        RouteTarget::Contest(target) => {
            let mut named = vec![(
                target.contest.as_str(),
                resolved.contest.as_ref().map(|c| c.id),
            )];
            named.extend(target.problem.as_deref().map(|p| (p, resolved.problem_id)));
            named
        }
    };
    for (name, id) in named {
        let (Some(id), Some(raw)) = (id, params.get(name).cloned()) else {
            continue;
        };
        let canonical = id.to_string();
        if raw == canonical {
            continue;
        }
        *path = path
            .split('/')
            .map(|segment| {
                if segment == raw {
                    canonical.as_str()
                } else {
                    segment
                }
            })
            .collect::<Vec<_>>()
            .join("/");
        params.insert(name.to_string(), canonical);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use broccoli_server_sdk::types::ContestPhase;

    fn contest_access() -> RouteAccess {
        RouteAccess::SignedIn {
            permission: None,
            target: RouteTarget::Contest(ContestTarget {
                contest: "contest_id".into(),
                problem: Some("problem_id".into()),
                contest_type: None,
                participant: false,
            }),
        }
    }

    fn resolved(contest: i32, problem: i32) -> Resolved {
        Resolved {
            contest: Some(RouteContest {
                id: contest,
                contest_type: None,
                is_public: true,
                phase: ContestPhase::Running,
                participant: false,
                broadcast: None,
                results_held: None,
                results_hold: None,
            }),
            problem_id: Some(problem),
            row: None,
        }
    }

    #[test]
    fn padded_ids_become_the_ids_they_name() {
        let mut params = HashMap::from([
            ("contest_id".to_string(), "007".to_string()),
            ("problem_id".to_string(), "+12".to_string()),
        ]);
        let mut path = "/contests/007/problems/+12/board".to_string();
        canonical_ids(&contest_access(), &resolved(7, 12), &mut params, &mut path);
        assert_eq!(path, "/contests/7/problems/12/board");
        assert_eq!(params["contest_id"], "7");
        assert_eq!(params["problem_id"], "12");
    }

    #[test]
    fn canonical_ids_are_left_as_they_are() {
        let mut params = HashMap::from([
            ("contest_id".to_string(), "7".to_string()),
            ("problem_id".to_string(), "12".to_string()),
        ]);
        let mut path = "/contests/7/problems/12/board".to_string();
        canonical_ids(&contest_access(), &resolved(7, 12), &mut params, &mut path);
        assert_eq!(path, "/contests/7/problems/12/board");
    }
}
