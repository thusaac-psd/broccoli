//! `[[server.queries]] topic = "visibility"` -- per-viewer problem and
//! submission visibility for the bracket.
//!
//! # This is the reason the visibility kernel exists
//!
//! For one `Resource::Problem` row, the opponent of the group's owner gets
//! `Allow` while the owner themself gets `Deny` -- the SAME resource,
//! OPPOSITE answers, decided entirely by who is asking. No global
//! "problem is hidden" boolean on the problem itself can express this; see
//! [`decide_problem`]'s doc comment and
//! `the_same_problem_is_allowed_to_the_opponent_and_denied_to_its_owner`
//! below.
//!
//! Current tournament visibility rules, in order:
//!
//! > Let G be the group containing the problem, O the player who owns G, and
//! > V the viewer.
//! >
//! > | Condition | Decision |
//! > |---|---|
//! > | V is O's opponent, and the match is in the ordering phase |
//! >   `Allow` -- V must read it to rank it |
//! > | V is O, and the problem is V's current open 小局 | `Allow` |
//! > | Problem is the round's active 附加赛 problem and 附加赛 has started |
//! >   `Allow` to both players |
//! > | During preparation, game breaks, or after a match ends | `Deny` |
//! > | otherwise | `Deny` |
//!
//! Once the contest is over for everyone its matches no longer hide anything:
//! a problem read through it is decided as one read outside every contest,
//! hidden only while another bracket that has not ended holds it.
//!
//! `Resource::Submission`: `Allow` iff the viewer owns it; otherwise `Deny`.
//! This single rule also delivers
//! "eliminated players see only their own past matches" with no separate
//! elimination branch: an eliminated player has no current 小局 anywhere, so
//! every problem query of theirs falls through to `Deny` while their own
//! submission history stays visible.
//!
//! The host never asks this query about staff (`contest:manage` or
//! `submission:view_all`): they see what the host rules show them.

use broccoli_server_sdk::prelude::*;

use crate::model::{MatchState, PhaseName, RoundDef};

// The rest of this file's imports are used only by `decide_visibility_decisions`
// and its exclusive helpers below, which are themselves gated
// `#[cfg(any(target_arch = "wasm32", test))]` -- a plain (non-wasm32,
// non-test) `cargo build`/`clippy` pass never sees that function, so an
// ungated import here would be flagged unused in exactly that pass. Mirrors
// `plugins/icpc/src/lib.rs`'s per-item cfg gating.
#[cfg(any(target_arch = "wasm32", test))]
use std::collections::{HashMap, HashSet};

#[cfg(any(target_arch = "wasm32", test))]
use serde::Deserialize;

#[cfg(any(target_arch = "wasm32", test))]
use crate::storage;

/// Everything [`decide_problem`] needs about ONE match to answer a
/// visibility question, deliberately smaller than [`crate::model::MatchState`]:
/// it holds only what the rules above read, already resolved to the shape
/// the rules are stated against (e.g. "current 小局 index", not the raw
/// `xiaoju` log). Built from a real match by `ctx_from_match` in the host
/// wiring below; tests construct it directly.
#[derive(Debug, Clone)]
pub struct VisibilityCtx {
    pub player_a: i32,
    pub player_b: i32,
    /// Player A's own problems this round.
    pub group_a: Vec<i32>,
    /// Player B's own problems this round.
    pub group_b: Vec<i32>,
    /// The order player A must solve their own group in, as ranked by B.
    pub order_a: Option<Vec<i32>>,
    /// The order player B must solve their own group in, as ranked by A.
    pub order_b: Option<Vec<i32>>,
    pub state: PhaseName,
    /// Index of the most recently OPENED 小局, if any has opened yet.
    /// `None` before the first 小局 opens (e.g. during `Ordering`).
    pub current_xiaoju_index: Option<u8>,
    /// The 附加赛 problem currently in play, if `state == Tiebreak`.
    pub tiebreak_problem: Option<i32>,
}

/// Decide whether `viewer` may see `problem_id` in this match. See the
/// module doc comment for the rule table this implements.
///
/// # Why this function, not a `problem.is_public` flag
///
/// A player's own group is hidden from them but visible to their opponent
/// (who must read it to rank it) -- the two viewers disagree about the SAME
/// row. A boolean stored on the problem cannot hold two different answers
/// for two different viewers; a per-(problem, viewer) decision can. That is
/// the entire reason this plugin calls into a visibility kernel instead of
/// setting a flag.
pub fn decide_problem(
    ctx: &VisibilityCtx,
    problem_id: i32,
    viewer: i32,
    can_view_all: bool,
) -> WireDecision {
    if can_view_all {
        return WireDecision::Allow {};
    }

    let (owner, opponent, owners_order) = if ctx.group_a.contains(&problem_id) {
        (ctx.player_a, ctx.player_b, ctx.order_a.as_ref())
    } else if ctx.group_b.contains(&problem_id) {
        (ctx.player_b, ctx.player_a, ctx.order_b.as_ref())
    } else {
        // Not in either player's group: only the active 附加赛 problem can
        // still be Allow, and then to both players.
        let is_active_tiebreak_problem = (ctx.state == PhaseName::Tiebreak
            || (ctx.state == PhaseName::AwaitingJudge
                && ctx
                    .current_xiaoju_index
                    .is_some_and(|index| usize::from(index) >= ctx.group_a.len())))
            && ctx.tiebreak_problem == Some(problem_id);
        if is_active_tiebreak_problem && (viewer == ctx.player_a || viewer == ctx.player_b) {
            return WireDecision::Allow {};
        }
        return WireDecision::Deny {};
    };

    // Opponent statements are available only while choosing their order.
    if viewer == opponent && ctx.state == PhaseName::Ordering {
        return WireDecision::Allow {};
    }

    // During play, reveal only this player's current game. Previous games,
    // the opponent's group and the next game stay hidden during buffers too.
    if viewer == owner
        && matches!(ctx.state, PhaseName::InProgress | PhaseName::AwaitingJudge)
        && let Some(current_index) = ctx.current_xiaoju_index
        && let Some(order) = owners_order
        && let Some(pos) = order.iter().position(|&p| p == problem_id)
        && pos as u8 == current_index
    {
        return WireDecision::Allow {};
    }

    WireDecision::Deny {}
}

/// Decide whether `viewer` may see a submission owned by `owner`. Players
/// never see each other's submissions, during or after a match.
pub fn decide_submission(owner: i32, viewer: i32) -> WireDecision {
    if viewer == owner {
        WireDecision::Allow {}
    } else {
        WireDecision::Deny {}
    }
}

/// Build a [`VisibilityCtx`] from a real match and the `RoundDef` that owns
/// it.
pub fn ctx_from_match(m: &MatchState, round_def: &RoundDef) -> VisibilityCtx {
    VisibilityCtx {
        player_a: m.player_a,
        player_b: m.player_b,
        group_a: m.group_a.clone(),
        group_b: m.group_b.clone(),
        order_a: m.order_a.clone(),
        order_b: m.order_b.clone(),
        state: m.phase_name(),
        current_xiaoju_index: m.xiaoju.last().map(|x| x.index),
        tiebreak_problem: round_def.tiebreak.get(m.tiebreak_attempt()).copied(),
    }
}

#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Deserialize)]
struct ContestTypeRow {
    contest_id: i32,
    contest_type: Option<String>,
}

#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Deserialize)]
struct SubmissionOwnerRow {
    submission_id: i32,
    user_id: i32,
    contest_type: Option<String>,
}

/// Samples and attachments are parts of their problem: the host scopes
/// them exactly like the problem, and this plugin gives them the problem's
/// decision. Judging only `problem` would leak an opponent's or a
/// not-yet-open problem's samples and files.
#[cfg(any(target_arch = "wasm32", test))]
fn is_problem_part(kind: &str) -> bool {
    matches!(kind, "problem" | "sample" | "attachment")
}

// `find_players_match` moved to `storage.rs`: it operates purely on
// `storage::load_all_matches`'s return shape and is shared with `gate.rs`'s
// submission gating, which needs the identical "resolve a problem to a
// round, then find the viewer's match in that round" lookup.

/// Resolve `viewer`'s decision for `problem_id` within one specific bracket
/// `contest_id`, given already-batched `setups`/`matches` maps (keyed by
/// contest id). Shared by both a resource's own declared `contest_id` (the
/// contest-scoped read paths, e.g. `GET /contests/{id}/problems`) and the
/// context-free branch below (`GET /problems/{id}` and friends) -- there is
/// exactly ONE place this decision is computed, so the two paths cannot
/// disagree for the same (contest, problem, viewer) triple.
#[cfg(any(target_arch = "wasm32", test))]
fn decide_problem_for_contest(
    contest_id: i32,
    problem_id: i32,
    viewer: i32,
    setups: &HashMap<i32, crate::model::Setup>,
    matches: &HashMap<i32, Vec<(u8, MatchState)>>,
) -> WireDecision {
    // A missing setup, an unresolvable round, or no match for this viewer
    // all fail hidden (Deny) rather than leak -- see the module doc
    // comment's "eliminated player" reasoning.
    let Some(setup) = setups.get(&contest_id) else {
        return WireDecision::Deny {};
    };
    let Some(round) = setup.problem_round(problem_id) else {
        return WireDecision::Deny {};
    };
    let Some(contest_matches) = matches.get(&contest_id) else {
        return WireDecision::Deny {};
    };
    let Some(m) = storage::find_players_match(contest_matches, round, viewer) else {
        return WireDecision::Deny {};
    };
    let Some(round_def) = setup.round_for_match(m.round, m.pos) else {
        return WireDecision::Deny {};
    };
    let ctx = ctx_from_match(m, &round_def);
    decide_problem(&ctx, problem_id, viewer, false)
}

/// Core decision logic for the `visibility` query topic. Exercised directly
/// by tests via `Host::mock()` (no wasm32 target required); the thin
/// `decide_visibility` wrapper below adapts it to the WASM ABI.
///
/// `decisions` is POSITIONAL and always exactly as long as
/// `req.resources` -- a resource this plugin has no opinion about (any kind
/// other than a problem part or `submission`, or one belonging to a non-bracket
/// contest) defaults to `Allow`, the identity element of the host's `meet`,
/// so "no opinion" genuinely composes rather than silently denying.
#[cfg(any(target_arch = "wasm32", test))]
fn decide_visibility_decisions(
    host: &Host,
    req: &VisibilityQueryInput,
) -> Result<Vec<WireDecision>, SdkError> {
    let viewer = req.subject.user_id;

    // -- Problem parts (problem, sample, attachment): resolve contest_type,
    // then setup + matches, in ONE batched read per distinct contest
    // actually referenced. --
    let mut problem_contest_ids: Vec<i32> = req
        .resources
        .iter()
        .filter(|r| is_problem_part(&r.kind))
        .filter_map(|r| r.contest_id)
        .collect();
    problem_contest_ids.sort_unstable();
    problem_contest_ids.dedup();

    let mut bracket_types: HashSet<i32> = HashSet::new();
    if !problem_contest_ids.is_empty() {
        let mut p = Params::new();
        let placeholders: Vec<String> = problem_contest_ids.iter().map(|id| p.bind(*id)).collect();
        let sql = format!(
            "SELECT id AS contest_id, contest_type FROM contest WHERE id IN ({})",
            placeholders.join(",")
        );
        let rows: Vec<ContestTypeRow> = host.db.query_with_args(&sql, &p.into_args())?;
        for row in rows {
            if row.contest_type.as_deref() == Some("codelink-bracket") {
                bracket_types.insert(row.contest_id);
            }
        }
    }

    // A problem read through a bracket that is over: no match of it decides
    // any more, so it is a context-free read below.
    let deciding_contest = |r: &QueryResource| {
        r.contest_id.filter(|id| {
            !(bracket_types.contains(id) && r.contest_phase.is_some_and(ContestPhase::has_ended))
        })
    };

    // -- Context-free problem parts (`contest_id: None`): resolve which of
    // THIS plugin's own bracket contests that have not ended hold each
    // problem_id, in ONE batched query for the WHOLE request -- this is on
    // the hot path for every standalone problem read on the platform
    // (`GET /problems/{id}`, attachment download, sample test cases, the
    // standalone submit route's gate check), so a per-resource query here
    // would be the same N+1 defect the ICPC plugin's M20 fixed. This is
    // deliberately NOT "resolve a contest for the problem": a problem can
    // belong to several contests (including non-bracket ones, which read it
    // through their own contest scope and never reach this branch), and a
    // contest-free problem is a first-class platform feature. It resolves
    // the FULL set of this plugin's own unended bracket contests per
    // problem_id, because Deny composes (any one of them hiding it is
    // enough) while attribution does not. An ended bracket no longer hides
    // its problems outside a contest.
    let mut context_free_problem_ids: Vec<i32> = req
        .resources
        .iter()
        .filter(|r| is_problem_part(&r.kind) && deciding_contest(r).is_none())
        .filter_map(|r| r.problem_id)
        .collect();
    context_free_problem_ids.sort_unstable();
    context_free_problem_ids.dedup();

    let context_free_bracket_contests =
        storage::unended_bracket_contests(host, &context_free_problem_ids)?;
    let mut bracket_contests: HashSet<i32> = req
        .resources
        .iter()
        .filter(|r| is_problem_part(&r.kind))
        .filter_map(deciding_contest)
        .filter(|id| bracket_types.contains(id))
        .collect();
    // Fold into `bracket_contests` too so the setup+matches batch load just
    // below covers contests discovered here, not just ones an explicit
    // `contest_id` resource already named.
    for contest_ids in context_free_bracket_contests.values() {
        for &contest_id in contest_ids {
            bracket_contests.insert(contest_id);
        }
    }

    let mut setups: HashMap<i32, crate::model::Setup> = HashMap::new();
    let mut matches: HashMap<i32, Vec<(u8, MatchState)>> = HashMap::new();
    for &contest_id in &bracket_contests {
        if let Some(setup) = storage::load_setup(host, contest_id)? {
            setups.insert(contest_id, setup);
        }
        matches.insert(contest_id, storage::load_all_matches(host, contest_id)?);
    }

    // -- Submission resources: owner + the owning contest's type, in ONE
    // batched SQL query for the whole request. --
    // A submission outside any contest (`contest_id: None`, which the host
    // resolves from the submission row itself) can never belong to a
    // bracket, so it is not looked up at all.
    let mut submission_ids: Vec<i32> = req
        .resources
        .iter()
        .filter(|r| r.kind == "submission" && r.contest_id.is_some())
        .filter_map(|r| r.id.parse::<i32>().ok())
        .collect();
    submission_ids.sort_unstable();
    submission_ids.dedup();

    let mut submission_owners: HashMap<i32, (i32, bool)> = HashMap::new();
    if !submission_ids.is_empty() {
        let mut p = Params::new();
        let placeholders: Vec<String> = submission_ids.iter().map(|id| p.bind(*id)).collect();
        let sql = format!(
            "SELECT s.id AS submission_id, s.user_id, c.contest_type \
             FROM submission s JOIN contest c ON c.id = s.contest_id \
             WHERE s.id IN ({})",
            placeholders.join(",")
        );
        let rows: Vec<SubmissionOwnerRow> = host.db.query_with_args(&sql, &p.into_args())?;
        for row in rows {
            let is_bracket = row.contest_type.as_deref() == Some("codelink-bracket");
            submission_owners.insert(row.submission_id, (row.user_id, is_bracket));
        }
    }

    let decisions = req
        .resources
        .iter()
        .map(|resource| match resource.kind.as_str() {
            kind if is_problem_part(kind) => {
                let Some(problem_id) = resource.problem_id else {
                    return WireDecision::Allow {};
                };
                match deciding_contest(resource) {
                    Some(contest_id) => {
                        if !bracket_contests.contains(&contest_id) {
                            return WireDecision::Allow {};
                        }
                        // From here on this plugin DOES have an opinion: a
                        // missing setup, an unresolvable round, or no match
                        // for this viewer all fail hidden (Deny) rather than
                        // leak -- see the module doc comment's "eliminated
                        // player" reasoning.
                        let Some(v) = viewer else {
                            return WireDecision::Deny {};
                        };
                        decide_problem_for_contest(contest_id, problem_id, v, &setups, &matches)
                    }
                    None => {
                        // Standalone read paths (`GET /problems/{id}`,
                        // attachment download, sample test cases, and --
                        // decisively -- the standalone submit route's
                        // pre-hook kernel gate) reach here with no contest
                        // context at all. A read through ANOTHER contest
                        // (a qualifier sharing the problem) carries that
                        // contest's id and is handled by the arm above,
                        // where a non-bracket contest gets no opinion. This is NOT "resolve a contest for
                        // the problem" -- see the batching block above for
                        // why. It answers one question about OURSELVES
                        // instead: is this problem attached to one of THIS
                        // plugin's own bracket contests, and if so, does
                        // that contest currently hide it from this viewer?
                        // Only brackets that have not ended count.
                        // A problem with no such attachment is untouched:
                        // `Allow {}`, the identity of the host's `meet`.
                        // A problem attached to
                        // one or more is decided through the SAME
                        // `decide_problem_for_contest` the contest-scoped
                        // arm above uses, so the standalone answer cannot
                        // drift from the contest-scoped one for the same
                        // viewer and problem. If it belongs to more than one
                        // and ANY of them hides it, the answer is Deny --
                        // Deny composes; attribution does not, and there is
                        // no guess to make.
                        let Some(contest_ids) = context_free_bracket_contests.get(&problem_id)
                        else {
                            return WireDecision::Allow {};
                        };
                        let Some(v) = viewer else {
                            return WireDecision::Deny {};
                        };
                        for &contest_id in contest_ids {
                            let decision = decide_problem_for_contest(
                                contest_id, problem_id, v, &setups, &matches,
                            );
                            if matches!(decision, WireDecision::Deny {}) {
                                return WireDecision::Deny {};
                            }
                        }
                        WireDecision::Allow {}
                    }
                }
            }
            "submission" => {
                if resource.contest_id.is_none() {
                    // Standalone practice submission: not ours to judge.
                    return WireDecision::Allow {};
                }
                let Ok(sub_id) = resource.id.parse::<i32>() else {
                    return WireDecision::Allow {};
                };
                let Some(&(owner, is_bracket)) = submission_owners.get(&sub_id) else {
                    // Fail hidden: a submission id this plugin was asked
                    // about but cannot resolve is treated as if it might be
                    // one of ours.
                    return WireDecision::Deny {};
                };
                if !is_bracket {
                    return WireDecision::Allow {};
                }
                let Some(v) = viewer else {
                    return WireDecision::Deny {};
                };
                decide_submission(owner, v)
            }
            _ => WireDecision::Allow {},
        })
        .collect();

    Ok(decisions)
}

#[cfg(target_arch = "wasm32")]
#[extism_pdk::plugin_fn]
pub fn decide_visibility(input: String) -> extism_pdk::FnResult<String> {
    let host = Host::new();
    let req: VisibilityQueryInput = serde_json::from_str(&input)?;
    let decisions = decide_visibility_decisions(&host, &req)?;
    Ok(serde_json::to_string(&VisibilityQueryOutput { decisions })?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Phase;

    fn ctx_in_ordering(a: i32, b: i32) -> VisibilityCtx {
        VisibilityCtx {
            player_a: a,
            player_b: b,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            order_a: None,
            order_b: None,
            state: PhaseName::Ordering,
            current_xiaoju_index: None,
            tiebreak_problem: None,
        }
    }

    fn ctx_in_progress_at_xiaoju(index: u8, order_a: Vec<i32>) -> VisibilityCtx {
        VisibilityCtx {
            player_a: 10,
            player_b: 20,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            order_a: Some(order_a),
            order_b: Some(vec![203, 201, 202]),
            state: PhaseName::InProgress,
            current_xiaoju_index: Some(index),
            tiebreak_problem: None,
        }
    }

    fn ctx_in_tiebreak(tiebreak_problem: i32) -> VisibilityCtx {
        VisibilityCtx {
            player_a: 10,
            player_b: 20,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            order_a: Some(vec![101, 102, 103]),
            order_b: Some(vec![201, 202, 203]),
            state: PhaseName::Tiebreak,
            current_xiaoju_index: Some(2),
            tiebreak_problem: Some(tiebreak_problem),
        }
    }

    /// Some player from a different match entirely -- not `10`/`20`. Used
    /// both for "uninvolved spectator" and "eliminated in an earlier round"
    /// cases: both are, from THIS match's point of view, simply "not a
    /// participant", which is exactly the point of
    /// `an_eliminated_player_sees_no_ongoing_match`'s comment below.
    fn eliminated_player() -> i32 {
        30
    }

    #[test]
    fn the_same_problem_is_allowed_to_the_opponent_and_denied_to_its_owner() {
        // THE test for this plugin. One problem row, two viewers, opposite
        // answers - the thing a global "problem is hidden" flag cannot express,
        // and the reason the visibility kernel exists. A regression to any
        // per-problem boolean fails here and nowhere else.
        let ctx = ctx_in_ordering(/* a */ 10, /* b */ 20);
        let a_problem = 101; // belongs to A's group

        assert_eq!(
            decide_problem(&ctx, a_problem, 20, false),
            WireDecision::Allow {},
            "B must read A's problems to rank them"
        );
        assert_eq!(
            decide_problem(&ctx, a_problem, 10, false),
            WireDecision::Deny {},
            "A must NOT see their own group during ordering"
        );
    }

    #[test]
    fn a_player_cannot_see_their_own_later_problems() {
        // 无法提前看到自己组后面的题目 - the rule that makes the imposed order
        // meaningful. Without it a player could plan all three in advance.
        let ctx = ctx_in_progress_at_xiaoju(0, /* order imposed on A */ vec![103, 101, 102]);
        assert_eq!(
            decide_problem(&ctx, 103, 10, false),
            WireDecision::Allow {},
            "current"
        );
        assert_eq!(
            decide_problem(&ctx, 101, 10, false),
            WireDecision::Deny {},
            "next"
        );
        assert_eq!(
            decide_problem(&ctx, 102, 10, false),
            WireDecision::Deny {},
            "last"
        );
    }

    #[test]
    fn only_the_current_problem_remains_visible_during_play() {
        // Old problems are withdrawn as soon as the next game opens.
        let ctx = ctx_in_progress_at_xiaoju(1, vec![103, 101, 102]);
        assert_eq!(decide_problem(&ctx, 103, 10, false), WireDecision::Deny {});
        assert_eq!(decide_problem(&ctx, 101, 10, false), WireDecision::Allow {});
        assert_eq!(decide_problem(&ctx, 102, 10, false), WireDecision::Deny {});
    }

    #[test]
    fn view_all_sees_everything_including_unopened_problems() {
        let ctx = ctx_in_ordering(10, 20);
        for p in [101, 102, 103, 201, 202, 203] {
            assert_eq!(
                decide_problem(&ctx, p, 999, true),
                WireDecision::Allow {},
                "spectators watch live: problem {p}"
            );
        }
    }

    #[test]
    fn an_uninvolved_player_sees_nothing_from_this_match() {
        let ctx = ctx_in_progress_at_xiaoju(0, vec![103, 101, 102]);
        for p in [101, 102, 103, 201, 202, 203] {
            assert_eq!(decide_problem(&ctx, p, 555, false), WireDecision::Deny {});
        }
    }

    #[test]
    fn an_eliminated_player_sees_no_ongoing_match() {
        // Falls out of the rules above with no elimination branch: an eliminated
        // player has no current 小局 anywhere, so every problem query reaches Deny.
        let ctx = ctx_in_progress_at_xiaoju(0, vec![103, 101, 102]);
        assert_eq!(
            decide_problem(&ctx, 101, eliminated_player(), false),
            WireDecision::Deny {}
        );
    }

    #[test]
    fn the_active_tiebreak_problem_is_allowed_to_both_players_during_tiebreak() {
        let ctx = ctx_in_tiebreak(319);
        assert_eq!(decide_problem(&ctx, 319, 10, false), WireDecision::Allow {});
        assert_eq!(decide_problem(&ctx, 319, 20, false), WireDecision::Allow {});
        assert_eq!(
            decide_problem(&ctx, 319, 555, false),
            WireDecision::Deny {},
            "an uninvolved viewer is still denied the tiebreak problem"
        );
    }

    #[test]
    fn a_submission_is_visible_to_its_owner() {
        assert_eq!(decide_submission(10, 10), WireDecision::Allow {});
    }

    #[test]
    fn a_submission_is_hidden_from_a_non_owner() {
        assert_eq!(decide_submission(10, 20), WireDecision::Deny {});
    }

    fn subject(user_id: Option<i32>) -> QuerySubject {
        QuerySubject {
            user_id,
            authenticated: user_id.is_some(),
            permissions: vec![],
        }
    }

    fn round_def() -> RoundDef {
        RoundDef {
            start_at_ms: None,
            post_order_wait_seconds: None,
            game_break_seconds: None,
            match_extra_time_seconds: None,
            wins_to_advance: None,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            tiebreak: vec![319],
            xiaoju_seconds: 1_800,
            tiebreak_seconds: 1_800,
            break_before_seconds: 0,
        }
    }

    /// A bracket that is over hides its problems no more, from its own
    /// players or anyone else who may read the contest, unless another
    /// bracket that still runs holds the same problem.
    #[test]
    fn an_ended_brackets_problems_are_readable_in_it_unless_a_running_one_holds_them() {
        for (phase, held_by, expected) in [
            (ContestPhase::Running, None, WireDecision::Deny {}),
            (ContestPhase::Ended, None, WireDecision::Allow {}),
            (ContestPhase::Ended, Some(8), WireDecision::Deny {}),
        ] {
            let host = Host::mock();
            seed_bracket_contest(&host, 7);
            if phase == ContestPhase::Ended {
                host.db.queue_query_result(match held_by {
                    Some(id) => serde_json::json!([{ "problem_id": 101, "contest_id": id }]),
                    None => serde_json::json!([]),
                });
            }
            let decisions = decide_visibility_decisions(
                &host,
                &VisibilityQueryInput {
                    // A's own problem, during the ranking of A's match.
                    subject: subject(Some(10)),
                    action: "read".to_string(),
                    context: QueryContext { contest_id: None },
                    resources: vec![QueryResource {
                        contest_phase: Some(phase),
                        ..problem_resource(7, 101)
                    }],
                },
            )
            .unwrap();
            assert_eq!(decisions, [expected], "{phase:?} {held_by:?}");
        }
    }

    /// Only a bracket's own end matters: another contest that has ended goes
    /// on showing a problem a running bracket also holds.
    #[test]
    fn an_ended_contest_of_another_type_still_shows_a_problem_a_bracket_holds() {
        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([
            { "contest_id": 5, "contest_type": "other" }
        ]));
        let decisions = decide_visibility_decisions(
            &host,
            &VisibilityQueryInput {
                subject: subject(Some(10)),
                action: "read".to_string(),
                context: QueryContext { contest_id: None },
                resources: vec![QueryResource {
                    contest_phase: Some(ContestPhase::Ended),
                    ..problem_resource(5, 101)
                }],
            },
        )
        .unwrap();
        assert_eq!(decisions, [WireDecision::Allow {}]);
        assert_eq!(host.db.queries().len(), 1);
    }

    fn seed_bracket_contest(host: &Host, contest_id: i32) {
        host.db.queue_query_result(serde_json::json!([
            { "contest_id": contest_id, "contest_type": "codelink-bracket" }
        ]));
        let setup = crate::model::Setup {
            stage_clocks: Default::default(),
            third_place: None,
            seeds: (1..=16).collect(),
            rounds: vec![round_def()],
            escalation_grace_seconds: 120,
            penalty_seconds: crate::model::default_penalty_seconds(),
            ..Default::default()
        };
        host.storage
            .set(&[(
                storage::setup_key(contest_id).as_str(),
                serde_json::to_string(&setup).unwrap().as_str(),
            )])
            .unwrap();
        host.storage
            .set(&[(
                storage::match_key(contest_id, 0).as_str(),
                serde_json::to_string(&MatchState {
                    round: 1,
                    pos: 0,
                    player_a: 10,
                    player_b: 20,
                    group_a: vec![101, 102, 103],
                    group_b: vec![201, 202, 203],
                    order_a: Some(vec![101, 102, 103]),
                    phase: Phase::Ordering,
                    ..Default::default()
                })
                .unwrap()
                .as_str(),
            )])
            .unwrap();
    }

    fn problem_resource(contest_id: i32, problem_id: i32) -> QueryResource {
        QueryResource {
            kind: "problem".to_string(),
            id: problem_id.to_string(),
            contest_id: Some(contest_id),
            problem_id: Some(problem_id),
            contest_phase: None,
        }
    }

    /// A CONTEXT-FREE problem resource -- `contest_id: None` -- exactly the
    /// shape `GET /problems/{id}`, attachment download, `get_test_case`, and
    /// the standalone submit route's pre-hook kernel gate all build. See
    /// this file's `None =>` arm in `decide_visibility_decisions`.
    fn context_free_problem_resource(problem_id: i32) -> QueryResource {
        QueryResource {
            kind: "problem".to_string(),
            id: problem_id.to_string(),
            contest_id: None,
            problem_id: Some(problem_id),
            contest_phase: None,
        }
    }

    /// Persist a `RoundDef`-shaped `Setup` plus one match document, WITHOUT
    /// touching the mock DB's query queue -- callers queue whichever
    /// query row shape their path needs (the explicit-`contest_id`
    /// `ContestTypeRow` shape, or the context-free
    /// `storage::unended_bracket_contests` row shape) themselves, since the two paths issue differently-shaped
    /// queries. Mirrors `gate.rs::seed_match`, generalized to take a caller-
    /// built `MatchState` instead of hardcoding one.
    fn seed_setup_and_match(host: &Host, contest_id: i32, m: &MatchState) {
        let setup = crate::model::Setup {
            stage_clocks: Default::default(),
            third_place: None,
            seeds: (1..=16).collect(),
            rounds: vec![round_def()],
            escalation_grace_seconds: 120,
            penalty_seconds: crate::model::default_penalty_seconds(),
            ..Default::default()
        };
        host.storage
            .set(&[(
                storage::setup_key(contest_id).as_str(),
                serde_json::to_string(&setup).unwrap().as_str(),
            )])
            .unwrap();
        host.storage
            .set(&[(
                storage::match_key(contest_id, 0).as_str(),
                serde_json::to_string(m).unwrap().as_str(),
            )])
            .unwrap();
    }

    #[test]
    fn shared_final_problems_resolve_against_the_viewers_own_match_and_phase() {
        let setup = crate::model::Setup {
            seeds: vec![10, 20, 30, 40],
            rounds: vec![RoundDef::default(), round_def()],
            third_place: Some(crate::model::ThirdPlaceConfig::Shared),
            ..Default::default()
        };
        let config = setup.rounds[1].clone();
        let mut final_match = MatchState {
            round: 2,
            pos: 0,
            player_a: 10,
            player_b: 20,
            group_a: config.group_a.clone(),
            group_b: config.group_b.clone(),
            order_a: Some(config.group_a.clone()),
            order_b: Some(config.group_b.clone()),
            phase: Phase::Playing,
            xiaoju: vec![crate::model::XiaojuState {
                index: 0,
                ..Default::default()
            }],
            ..Default::default()
        };
        let bronze = MatchState {
            pos: 1,
            player_a: 30,
            player_b: 40,
            phase: Phase::Intermission { next_game_at_ms: 0 },
            ..final_match.clone()
        };
        let setups = HashMap::from([(7, setup)]);
        let mut matches = HashMap::from([(7, vec![(2, final_match.clone()), (3, bronze.clone())])]);
        let problem = config.group_a[0];
        assert_eq!(
            decide_problem_for_contest(7, problem, 10, &setups, &matches),
            WireDecision::Allow {}
        );
        assert_eq!(
            decide_problem_for_contest(7, problem, 20, &setups, &matches),
            WireDecision::Deny {}
        );
        assert_eq!(
            decide_problem_for_contest(7, problem, 30, &setups, &matches),
            WireDecision::Deny {}
        );
        final_match.phase = Phase::Decided {
            winner: 10,
            decided_at_ms: 0,
        };
        let bronze = MatchState {
            phase: Phase::Playing,
            ..bronze
        };
        matches.insert(7, vec![(2, final_match), (3, bronze)]);
        assert_eq!(
            decide_problem_for_contest(7, problem, 10, &setups, &matches),
            WireDecision::Deny {}
        );
        assert_eq!(
            decide_problem_for_contest(7, problem, 30, &setups, &matches),
            WireDecision::Allow {}
        );
    }

    /// Every match of a stage plays the stage's problems, and each opens its
    /// first game at its own tick. A problem becomes visible to a player only
    /// once their own match opens the game that plays it: a match that
    /// opened first shows it to its pair while a match still preparing shows
    /// it to nobody.
    #[test]
    fn a_stage_problem_is_visible_to_a_pair_only_once_their_own_match_opens() {
        let setup = crate::model::Setup {
            seeds: vec![10, 20, 30, 40],
            rounds: vec![round_def()],
            ..Default::default()
        };
        let opened = MatchState {
            round: 1,
            pos: 0,
            player_a: 10,
            player_b: 20,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            order_a: Some(vec![101, 102, 103]),
            order_b: Some(vec![201, 202, 203]),
            phase: Phase::Playing,
            xiaoju: vec![crate::model::XiaojuState {
                index: 0,
                ..Default::default()
            }],
            ..Default::default()
        };
        let preparing = MatchState {
            pos: 1,
            player_a: 30,
            player_b: 40,
            phase: Phase::Preparing,
            xiaoju: vec![],
            ..opened.clone()
        };
        let setups = HashMap::from([(7, setup)]);
        let decide = |matches: &HashMap<i32, Vec<(u8, MatchState)>>, viewer: i32| {
            decide_problem_for_contest(7, 101, viewer, &setups, matches)
        };

        let matches = HashMap::from([(7, vec![(0, opened.clone()), (1, preparing.clone())])]);
        assert_eq!(decide(&matches, 10), WireDecision::Allow {});
        for viewer in [20, 30, 40] {
            assert_eq!(
                decide(&matches, viewer),
                WireDecision::Deny {},
                "viewer {viewer}"
            );
        }

        // Once the second match opens its first game, its owner sees it too.
        let matches = HashMap::from([(
            7,
            vec![
                (0, opened.clone()),
                (
                    1,
                    MatchState {
                        phase: Phase::Playing,
                        xiaoju: opened.xiaoju.clone(),
                        ..preparing
                    },
                ),
            ],
        )]);
        assert_eq!(decide(&matches, 30), WireDecision::Allow {});
        assert_eq!(decide(&matches, 40), WireDecision::Deny {});
    }

    #[test]
    fn decide_visibility_resolves_the_asymmetric_case_end_to_end() {
        // The same wire-level check as the pure-function test above, but
        // through the whole host entry point: real DB rows and real
        // storage, not a hand-built `VisibilityCtx`.
        let host = Host::mock();
        seed_bracket_contest(&host, 7);
        let req = VisibilityQueryInput {
            subject: subject(Some(20)),
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(7),
            },
            resources: vec![problem_resource(7, 101)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert_eq!(decisions.len(), 1);
        assert!(matches!(decisions[0], WireDecision::Allow {}));

        // Each call to `decide_visibility_decisions` issues its own
        // contest-type lookup -- `DbMock`'s queue is FIFO and consumed once
        // per call, so a second end-to-end call needs a second queued row,
        // not a reuse of the one `seed_bracket_contest` already consumed.
        host.db.queue_query_result(serde_json::json!([
            { "contest_id": 7, "contest_type": "codelink-bracket" }
        ]));
        let req_owner = VisibilityQueryInput {
            subject: subject(Some(10)),
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(7),
            },
            resources: vec![problem_resource(7, 101)],
        };
        let decisions = decide_visibility_decisions(&host, &req_owner).unwrap();
        assert!(matches!(decisions[0], WireDecision::Deny {}));
    }

    #[test]
    fn samples_and_attachments_get_their_problems_decision_during_ordering() {
        // A problem's samples and files must not leak where the problem
        // itself is hidden: the owner is denied all three parts of their own
        // problem during ordering, the opponent (who ranks it) sees all
        // three.
        let parts = |problem_id: i32| -> Vec<QueryResource> {
            ["problem", "sample", "attachment"]
                .into_iter()
                .map(|kind| QueryResource {
                    kind: kind.to_string(),
                    id: if kind == "attachment" {
                        "0196c1d2-3a4b-7c8d-9e0f-1a2b3c4d5e6f".to_string()
                    } else {
                        problem_id.to_string()
                    },
                    contest_id: Some(7),
                    problem_id: Some(problem_id),
                    contest_phase: None,
                })
                .collect()
        };
        for (viewer, expect_allow) in [(20, true), (10, false)] {
            let host = Host::mock();
            seed_bracket_contest(&host, 7);
            let req = VisibilityQueryInput {
                subject: subject(Some(viewer)),
                action: "view".to_string(),
                context: QueryContext {
                    contest_id: Some(7),
                },
                resources: parts(101),
            };
            let decisions = decide_visibility_decisions(&host, &req).unwrap();
            assert_eq!(decisions.len(), 3);
            for (resource, decision) in req.resources.iter().zip(&decisions) {
                assert_eq!(
                    matches!(decision, WireDecision::Allow {}),
                    expect_allow,
                    "viewer {viewer}, {} part: got {decision:?}",
                    resource.kind
                );
            }
        }
    }

    #[test]
    fn decide_visibility_allows_resources_from_a_non_bracket_contest_without_an_opinion() {
        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([
            { "contest_id": 7, "contest_type": "icpc" }
        ]));
        let req = VisibilityQueryInput {
            subject: subject(Some(999)),
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(7),
            },
            resources: vec![problem_resource(7, 101)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert!(matches!(decisions[0], WireDecision::Allow {}));
    }

    #[test]
    fn decide_visibility_decisions_are_positional_and_match_resources_len() {
        let host = Host::mock();
        seed_bracket_contest(&host, 7);
        let req = VisibilityQueryInput {
            subject: subject(Some(10)),
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(7),
            },
            resources: vec![
                problem_resource(7, 101),
                QueryResource {
                    kind: "contest".to_string(),
                    id: "7".to_string(),
                    contest_id: Some(7),
                    problem_id: None,
                    contest_phase: None,
                },
            ],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert_eq!(decisions.len(), req.resources.len());
        assert!(
            matches!(decisions[1], WireDecision::Allow {}),
            "no opinion on Resource::Contest"
        );
    }

    // =====================================================================
    // Standalone (context-free, `contest_id: None`) problem resources. The
    // same decision also gates standalone submits, because `create_submission`
    // checks this `Resource::Problem{contest_id: None, ..}` decision before any
    // hook runs. See this file's `None =>` arm in `decide_visibility_decisions`.
    // =====================================================================

    #[test]
    fn decide_visibility_standalone_problem_denies_owner_their_own_not_yet_open_problem_matching_contest_scoped_answer()
     {
        // A contest-less problem resource is decided against its bracket
        // contests, so the plugin's answer matches the contest-scoped one
        // instead of deferring to the host's contest-blind standalone rule.
        // `codelink_bracket_gating.rs`'s
        // `standalone_problem_detail_hides_own_not_yet_open_bracket_problem`
        // covers the same case end to end.
        let future_problem = 102; // A's own group, position 2, current xiaoju index 0 -- not yet open.
        let m = MatchState {
            round: 1,
            pos: 0,
            player_a: 10,
            player_b: 20,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            order_a: Some(vec![103, 101, 102]),
            order_b: Some(vec![203, 201, 202]),
            phase: Phase::Playing,
            xiaoju: vec![crate::model::XiaojuState {
                index: 0,
                decided: false,
                ..Default::default()
            }],
            ..Default::default()
        };

        // Sanity: the CONTEST-SCOPED answer for the same viewer/problem
        // denies it -- if this fails the fixture is wrong, not the rule.
        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([
            { "contest_id": 7, "contest_type": "codelink-bracket" }
        ]));
        seed_setup_and_match(&host, 7, &m);
        let contest_scoped_req = VisibilityQueryInput {
            subject: subject(Some(10)),
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(7),
            },
            resources: vec![problem_resource(7, future_problem)],
        };
        let contest_scoped = decide_visibility_decisions(&host, &contest_scoped_req).unwrap();
        assert!(
            matches!(contest_scoped[0], WireDecision::Deny {}),
            "sanity check failed: the contest-scoped answer should deny A's own not-yet-open \
             problem -- if this fails the fixture itself is broken, not the rule"
        );

        // The standalone (context-free) answer for the SAME viewer/problem
        // must match.
        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([
            { "problem_id": future_problem, "contest_id": 7 }
        ]));
        seed_setup_and_match(&host, 7, &m);
        let standalone_req = VisibilityQueryInput {
            subject: subject(Some(10)),
            action: "view".to_string(),
            context: QueryContext { contest_id: None },
            resources: vec![context_free_problem_resource(future_problem)],
        };
        let standalone = decide_visibility_decisions(&host, &standalone_req).unwrap();
        assert!(
            matches!(standalone[0], WireDecision::Deny {}),
            "LEAK: the standalone (contest_id: None) answer allowed A's own not-yet-open \
             problem {future_problem} ({:?}), but the contest-scoped answer for the same \
             viewer denies it",
            standalone[0]
        );
    }

    #[test]
    fn decide_visibility_standalone_opponent_during_ordering_matches_contest_scoped_allow() {
        // Negative control against over-reaching in the OTHER direction: B
        // (the opponent) reading A's own group during ordering is `Allow`
        // through the contest-scoped path
        // (`the_same_problem_is_allowed_to_the_opponent_and_denied_to_its_owner`);
        // the standalone path must agree, not newly deny it.
        let m = MatchState {
            round: 1,
            pos: 0,
            player_a: 10,
            player_b: 20,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            order_a: Some(vec![101, 102, 103]),
            phase: Phase::Ordering,
            ..Default::default()
        };

        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([
            { "contest_id": 7, "contest_type": "codelink-bracket" }
        ]));
        seed_setup_and_match(&host, 7, &m);
        let contest_scoped_req = VisibilityQueryInput {
            subject: subject(Some(20)),
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(7),
            },
            resources: vec![problem_resource(7, 101)],
        };
        let contest_scoped = decide_visibility_decisions(&host, &contest_scoped_req).unwrap();
        assert!(matches!(contest_scoped[0], WireDecision::Allow {}));

        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([
            { "problem_id": 101, "contest_id": 7 }
        ]));
        seed_setup_and_match(&host, 7, &m);
        let standalone_req = VisibilityQueryInput {
            subject: subject(Some(20)),
            action: "view".to_string(),
            context: QueryContext { contest_id: None },
            resources: vec![context_free_problem_resource(101)],
        };
        let standalone = decide_visibility_decisions(&host, &standalone_req).unwrap();
        assert!(
            matches!(standalone[0], WireDecision::Allow {}),
            "standalone must match the contest-scoped Allow, got {:?}",
            standalone[0]
        );
    }

    #[test]
    fn decide_visibility_standalone_problem_with_no_bracket_attachment_is_allowed() {
        // Negative control: contest-free problems, and problems attached
        // only to OTHER contest types, are a first-class platform feature
        // this rule must not touch -- a problem the query resolves to NO
        // bracket contest membership at all stays `Allow {}`.
        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([])); // no bracket-contest membership found
        let req = VisibilityQueryInput {
            subject: subject(Some(10)),
            action: "view".to_string(),
            context: QueryContext { contest_id: None },
            resources: vec![context_free_problem_resource(555)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert!(matches!(decisions[0], WireDecision::Allow {}));
    }

    #[test]
    fn decided_match_problems_remain_hidden_on_standalone_reads() {
        // A finished match has no current problem, including standalone reads.
        let m = MatchState {
            round: 1,
            pos: 0,
            player_a: 10,
            player_b: 20,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            order_a: Some(vec![101, 102, 103]),
            order_b: Some(vec![201, 202, 203]),
            phase: Phase::Decided {
                winner: 10,
                decided_at_ms: 0,
            },
            xiaoju: vec![crate::model::XiaojuState {
                index: 2,
                decided: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([
            { "problem_id": 103, "contest_id": 7 }
        ]));
        seed_setup_and_match(&host, 7, &m);

        let req = VisibilityQueryInput {
            subject: subject(Some(10)), // the OWNER -- the strictest viewer while live.
            action: "view".to_string(),
            context: QueryContext { contest_id: None },
            resources: vec![context_free_problem_resource(103)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert!(
            matches!(decisions[0], WireDecision::Deny {}),
            "old problems must stay hidden after a match, got {:?}",
            decisions[0]
        );
    }

    #[test]
    fn decide_visibility_standalone_problem_denied_if_any_of_multiple_bracket_contests_hides_it() {
        // Composition, not attribution -- the design's explicit rule: a
        // problem attached to TWO bracket contests must `Deny` if EITHER
        // one hides it from this viewer, even though the other currently
        // allows it. There is no "which contest does this belong to" guess
        // to make; denial composes.
        let hidden_in_contest_7 = MatchState {
            round: 1,
            pos: 0,
            player_a: 10,
            player_b: 20,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            order_a: Some(vec![101, 102, 103]),
            phase: Phase::Ordering, // owner 10 denied their own group
            ..Default::default()
        };
        let visible_in_contest_8 = MatchState {
            round: 1,
            pos: 0,
            player_a: 10,
            player_b: 30,
            group_a: vec![101, 102, 103],
            group_b: vec![401, 402, 403],
            order_a: Some(vec![101, 102, 103]),
            order_b: Some(vec![401, 402, 403]),
            phase: Phase::Decided {
                winner: 10,
                decided_at_ms: 0,
            }, // owner 10 allowed: match is over
            xiaoju: vec![crate::model::XiaojuState {
                index: 2,
                decided: true,
                ..Default::default()
            }],
            ..Default::default()
        };

        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([
            { "problem_id": 101, "contest_id": 7 },
            { "problem_id": 101, "contest_id": 8 },
        ]));
        seed_setup_and_match(&host, 7, &hidden_in_contest_7);
        seed_setup_and_match(&host, 8, &visible_in_contest_8);

        let req = VisibilityQueryInput {
            subject: subject(Some(10)),
            action: "view".to_string(),
            context: QueryContext { contest_id: None },
            resources: vec![context_free_problem_resource(101)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert!(
            matches!(decisions[0], WireDecision::Deny {}),
            "problem 101 is hidden by contest 7 even though contest 8 allows it -- Deny must \
             win, got {:?}",
            decisions[0]
        );
    }

    #[test]
    fn decide_visibility_standalone_problem_batch_issues_exactly_one_query() {
        // The N+1 guard, mirroring ICPC's M20 fix: a batch of MANY
        // context-free problem resources must cost ONE query, not one per
        // problem_id -- this is on the hot path for every standalone
        // problem read on the platform.
        let m = MatchState {
            round: 1,
            pos: 0,
            player_a: 10,
            player_b: 20,
            group_a: vec![101, 102, 103],
            group_b: vec![201, 202, 203],
            order_a: Some(vec![101, 102, 103]),
            order_b: Some(vec![201, 202, 203]),
            phase: Phase::Ordering,
            ..Default::default()
        };
        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([
            { "problem_id": 101, "contest_id": 7 },
            { "problem_id": 201, "contest_id": 7 },
        ]));
        seed_setup_and_match(&host, 7, &m);

        let req = VisibilityQueryInput {
            subject: subject(Some(20)), // player B
            action: "view".to_string(),
            context: QueryContext { contest_id: None },
            resources: vec![
                context_free_problem_resource(101), // A's group (B is opponent)
                context_free_problem_resource(201), // B's OWN group
                context_free_problem_resource(999), // no bracket attachment at all
            ],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert_eq!(decisions.len(), 3);

        let queries = host.db.queries();
        assert_eq!(
            queries.len(),
            1,
            "must issue exactly one query for the whole batch of context-free problem ids, \
             got: {queries:?}"
        );
        assert!(
            queries[0].sql.contains("IN ("),
            "must be a single IN(...) batch query: {}",
            queries[0].sql
        );
        // A deleted bracket contest no longer runs, so it must stop hiding
        // the problems it shared with other contests.
        assert!(
            queries[0].sql.contains("c.deleted_at IS NULL"),
            "must ignore soft-deleted contests: {}",
            queries[0].sql
        );

        // The batching property alone is not evidence of correctness --
        // pin what the three decisions actually are, mirroring the ICPC
        // batching test's own caution.
        assert!(
            matches!(decisions[0], WireDecision::Allow {}),
            "B is the opponent of A's group during ordering: expected Allow, got {:?}",
            decisions[0]
        );
        assert!(
            matches!(decisions[1], WireDecision::Deny {}),
            "B's own group during ordering (not yet opened): expected Deny, got {:?}",
            decisions[1]
        );
        assert!(
            matches!(decisions[2], WireDecision::Allow {}),
            "no bracket-contest attachment at all: expected Allow, got {:?}",
            decisions[2]
        );
    }

    /// A standalone submission (no contest) is never one of this plugin's,
    /// so its owner must keep seeing it while the plugin is enabled. The
    /// lookup query joins `contest`, so a standalone submission never comes
    /// back from it; it is allowed outright rather than falling into the
    /// "cannot resolve, fail hidden" arm, which would hide every practice
    /// submission from its owner.
    #[test]
    fn standalone_submissions_are_allowed_without_a_lookup() {
        let host = Host::mock();
        let req = VisibilityQueryInput {
            subject: subject(Some(7)),
            action: "read".to_string(),
            context: QueryContext { contest_id: None },
            resources: vec![QueryResource {
                kind: "submission".to_string(),
                id: "42".to_string(),
                contest_id: None,
                problem_id: Some(3),
                contest_phase: None,
            }],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert!(matches!(decisions.as_slice(), [WireDecision::Allow {}]));
    }
}
