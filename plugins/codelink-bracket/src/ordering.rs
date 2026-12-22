//! `/matches/{match_id}/order` -- each player ranks the OPPONENT's
//! problems before a match starts.
//!
//! # The direction is the single most likely bug in this plugin
//!
//! The submitter ranks the OPPONENT's problems, not their own: `submitter`
//! validates against `match_state.group_a` when `submitter == player_b`, and
//! the result is written into `order_a` -- the order imposed ON player A.
//! See the doc comment on [`crate::model::MatchState`] for the full
//! reasoning, and this module's own
//! `player_b_submitting_sets_the_order_imposed_on_player_a` test below for
//! the test that asserts the direction explicitly (a test that only
//! exercises the symmetric case, both players ranking at once, cannot catch
//! the fields being swapped).

use broccoli_server_sdk::prelude::*;
use serde::{Deserialize, Serialize};

use crate::bracket;
use crate::model::{MatchState, Phase};
use crate::refusal::Refusal;
use crate::storage;

/// The rejection message for a ranking sent after a match has left
/// `Phase::Ordering`. A shared constant (rather than an inline literal at
/// each call site) so `handle_order` can pattern-match on it below to
/// distinguish "you lost a race with `/start`" from a genuine internal
/// error.
pub(crate) const LEFT_ORDERING_PHASE_MSG: &str =
    "the match has left the ordering phase; rankings can no longer be changed";
const ORDERING_CLOSED_MSG: &str = "The stage ordering window has closed";

/// Why [`record_order`] refuses a ranking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderRejection {
    /// The submitter is neither player of the match: they may not rank it at
    /// all, whatever they send.
    NotParticipant(i32),
    /// The match has left `Phase::Ordering`.
    LeftOrdering,
    /// The ranking is not a permutation of the opponent's problem group.
    NotPermutation,
}

impl OrderRejection {
    /// The client error this rejection is: 403 `NOT_IN_MATCH` for someone
    /// outside the match (the code the submission gate uses for the same
    /// condition), 400 for a bad ranking from a player.
    pub fn response(self) -> PluginHttpResponse {
        let (status, code) = match self {
            OrderRejection::NotParticipant(_) => (403, Refusal::NotInMatch),
            OrderRejection::LeftOrdering => (400, Refusal::OrderingClosed),
            OrderRejection::NotPermutation => (400, Refusal::InvalidOrder),
        };
        PluginHttpResponse::refuse(status, code, self.to_string())
    }
}

impl std::fmt::Display for OrderRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OrderRejection::NotParticipant(player) => {
                write!(f, "player {player} is not a participant in this match")
            }
            OrderRejection::LeftOrdering => f.write_str(LEFT_ORDERING_PHASE_MSG),
            OrderRejection::NotPermutation => {
                f.write_str("order must be a permutation of the opponent's problem group")
            }
        }
    }
}

/// Whether `order` contains exactly the same problem ids as `group`,
/// each exactly once (order of `group` itself is irrelevant).
fn is_permutation_of(order: &[i32], group: &[i32]) -> bool {
    let mut sorted_order = order.to_vec();
    let mut sorted_group = group.to_vec();
    sorted_order.sort_unstable();
    sorted_group.sort_unstable();
    sorted_order == sorted_group
}

/// Record `submitter`'s ranking of their OPPONENT's problems.
///
/// `submitter` must be one of `match_state.player_a` / `match_state.player_b`
/// -- anyone else is rejected, in any phase. If `submitter` is player B, `order` must be a
/// permutation of `match_state.group_a` (A's own problems -- B's opponent's
/// problems, from B's point of view), and the result is written into
/// `order_a`, the order imposed ON player A. Symmetrically for player A.
///
/// Resubmitting BEFORE the match starts (`Phase::Ordering`) replaces the previous ranking -- there is no
/// once-only guard for that case, staff/players may fix a fat-fingered
/// ranking freely up until `/start`. Once the match has left `Ordering`
/// a resubmission is rejected outright: `order_a`/`order_b` are read LIVE
/// (not snapshotted) by [`MatchState::current_problem`] to decide who is
/// currently playing which problem, so
/// letting either player rewrite them mid-match would let a player reorder
/// remaining problems after seeing an earlier 小局's outcome (covered by the
/// integration test `a_ranking_cannot_be_resubmitted_after_the_match_has_started`).
pub fn record_order(
    match_state: &mut MatchState,
    submitter: i32,
    order: Vec<i32>,
) -> Result<(), OrderRejection> {
    let (opponent_group, slot) = if submitter == match_state.player_b {
        (&match_state.group_a, &mut match_state.order_a)
    } else if submitter == match_state.player_a {
        (&match_state.group_b, &mut match_state.order_b)
    } else {
        return Err(OrderRejection::NotParticipant(submitter));
    };
    if match_state.phase != Phase::Ordering {
        return Err(OrderRejection::LeftOrdering);
    }
    if !is_permutation_of(&order, opponent_group) {
        return Err(OrderRejection::NotPermutation);
    }
    *slot = Some(order);
    Ok(())
}

/// Wire body for `POST /contests/{contest_id}/matches/{match_id}/order`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OrderRequest {
    order: Vec<i32>,
}

/// The rankings the match holds now, unmasked: `None` is one nobody sent yet.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Rankings {
    order_a: Option<Vec<i32>>,
    order_b: Option<Vec<i32>>,
}

/// Handle `POST /contests/{contest_id}/matches/{match_id}/order`. Kept off
/// the WASM ABI (the `api_order` wrapper in `lib.rs` adapts this) so it
/// unit-tests on the host, matching `handle_setup` in `setup.rs`.
pub fn handle_order(
    host: &Host,
    req: &PluginHttpRequest,
    body: OrderRequest,
) -> Result<Answer<Rankings>, ApiError> {
    let contest_id = req.contest()?.id;
    let match_id: u8 = req.param("match_id")?;
    let submitter = req.require_user_id()?;

    let current = storage::load_match(host, contest_id, match_id)?.ok_or_else(|| {
        PluginHttpResponse::refuse(404, Refusal::MatchNotFound, "Match not found")
    })?;
    let ordering_window = storage::load_setup(host, contest_id)?.and_then(|setup| {
        setup
            .stage_clocks
            .get(&current.round)
            .filter(|s| !s.awaiting_reschedule)
            .map(|s| (s.start_at_ms, s.ordering_deadline_ms))
    });

    // Ordering is part of the stage, so it cannot begin before the stage's
    // official opening. Round one opens with the contest; later rounds open
    // only after the complete preceding round and its intermission.
    if let Some(setup) = storage::load_setup(host, contest_id)? {
        let matches = storage::load_all_matches(host, contest_id)?;
        let contest_start = crate::clock::contest_times(host, contest_id)?.start_ms;
        let Some(stage_at) =
            bracket::stage_open_at_ms(&setup, &matches, current.round, contest_start)
        else {
            return Err(PluginHttpResponse::refuse(
                409,
                Refusal::StageNotOpen,
                "This stage has not opened yet",
            )
            .into());
        };
        if crate::clock::now_ms(host)? < stage_at {
            return Err(PluginHttpResponse::refuse(
                409,
                Refusal::StageNotOpen,
                "This stage has not opened yet",
            )
            .into());
        }
    }

    // Validate against a snapshot BEFORE entering the compare-and-set retry
    // loop below, so a rejection is reported as 400, not masked as a 500 by
    // the loop's `SdkError` return type. player_a/player_b/group_a/group_b
    // are set once at match creation and never change; order_a/order_b
    // (which `record_order` does not read) can change concurrently; and
    // `state` CAN also change concurrently (staff calling `/start` in a
    // race with this request, between this probe and the CAS closure
    // below). This probe therefore does not guarantee a 4xx on its own --
    // see the `map_err` below the CAS closure for how a same-race rejection
    // discovered INSIDE the closure is still kept off the generic 500 path.
    let mut probe = current.clone();
    record_order(&mut probe, submitter, body.order.clone()).map_err(OrderRejection::response)?;

    let result = storage::update_match(host, contest_id, match_id, |m| {
        if let Some((start, end)) = ordering_window {
            let now = crate::clock::now_ms(host)?;
            if now < start || now >= end {
                return Err(SdkError::Other(ORDERING_CLOSED_MSG.into()));
            }
        }
        record_order(m, submitter, body.order.clone()).map_err(|r| SdkError::Other(r.to_string()))
    });
    let updated: MatchState = result.map_err(|e| match e {
        // The probe above passed (the match was still `Ordering` at that
        // snapshot), but a concurrent `/start` won the race and the CAS
        // closure's re-validation caught it: this is a benign lost race,
        // not an internal error, so it gets the same 4xx treatment as the
        // probe would have given it directly -- not `ApiError`'s generic
        // `SdkError` -> 500 conversion. Any OTHER `SdkError` still falls
        // through to that generic conversion unchanged.
        SdkError::Other(ref msg)
            if msg == LEFT_ORDERING_PHASE_MSG || msg == ORDERING_CLOSED_MSG =>
        {
            ApiError::from(PluginHttpResponse::refuse(
                409,
                Refusal::OrderingClosed,
                msg.clone(),
            ))
        }
        other => ApiError::from(other),
    })?;

    // Scheduled matches keep their full shared ordering window. Only
    // unscheduled matches may start early when the second ranking arrives.
    // The ranking is already saved, so a failure here is logged, not
    // returned; the start wakeup and the staff override still cover it.
    if let Err(e) = crate::executor::tick(host, contest_id, match_id) {
        let _ = host.log.info(&format!(
            "codelink-bracket: autostart after ranking failed: {e:?}"
        ));
    }

    Ok(Answer(Rankings {
        order_a: updated.order_a,
        order_b: updated.order_b,
    }))
}

#[cfg(test)]
mod tests {
    use crate::test_support::bracket_contest;
    use broccoli_server_sdk::api::RouteAnswer;
    use std::collections::HashMap;

    use super::*;

    /// The route as `api_order` serves it.
    fn handle_order(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
        super::handle_order(host, req, parse_body(req, Refusal::InvalidRequestBody)?)?
            .into_response()
    }

    fn group_a() -> Vec<i32> {
        vec![101, 102, 103]
    }

    fn group_b() -> Vec<i32> {
        vec![201, 202, 203]
    }

    fn match_in_ordering(a: i32, b: i32, group_a: Vec<i32>, group_b: Vec<i32>) -> MatchState {
        MatchState {
            round: 1,
            pos: 0,
            player_a: a,
            player_b: b,
            group_a,
            group_b,
            phase: Phase::Ordering,
            ..Default::default()
        }
    }

    #[test]
    fn player_b_submitting_sets_the_order_imposed_on_player_a() {
        // The direction that is easy to get backwards: B ranks A's problems.
        let mut m = match_in_ordering(/* a */ 10, /* b */ 20, group_a(), group_b());
        record_order(&mut m, 20, vec![103, 101, 102]).unwrap();
        assert_eq!(
            m.order_a,
            Some(vec![103, 101, 102]),
            "B's ranking governs A's order"
        );
        assert_eq!(m.order_b, None, "B has not been ranked yet");
    }

    #[test]
    fn rejects_an_order_that_is_not_a_permutation_of_the_opponents_group() {
        let mut m = match_in_ordering(10, 20, group_a(), group_b());
        // 999 is not in A's group at all.
        let err = record_order(&mut m, 20, vec![101, 102, 999]).unwrap_err();
        assert_eq!(err, OrderRejection::NotPermutation);
    }

    #[test]
    fn rejects_a_ranking_from_someone_who_is_not_in_the_match() {
        let mut m = match_in_ordering(10, 20, group_a(), group_b());
        assert_eq!(
            record_order(&mut m, 77, vec![101, 102, 103]),
            Err(OrderRejection::NotParticipant(77))
        );
    }

    #[test]
    fn someone_outside_the_match_is_refused_even_after_it_started() {
        let mut m = match_in_ordering(10, 20, group_a(), group_b());
        m.phase = Phase::Playing;
        assert_eq!(
            record_order(&mut m, 77, vec![101, 102, 103]),
            Err(OrderRejection::NotParticipant(77))
        );
    }

    #[test]
    fn resubmitting_before_the_match_starts_replaces_the_previous_ranking() {
        let mut m = match_in_ordering(10, 20, group_a(), group_b());
        record_order(&mut m, 20, vec![101, 102, 103]).unwrap();
        record_order(&mut m, 20, vec![103, 102, 101]).unwrap();
        assert_eq!(m.order_a, Some(vec![103, 102, 101]));
    }

    // -- record_order only while ordering --

    #[test]
    fn rejects_a_resubmission_once_the_match_has_left_ordering() {
        let mut m = match_in_ordering(10, 20, group_a(), group_b());
        m.phase = Phase::Playing;
        m.order_a = Some(vec![101, 102, 103]);
        let err = record_order(&mut m, 20, vec![103, 102, 101]).unwrap_err();
        assert_eq!(err, OrderRejection::LeftOrdering);
        assert_eq!(
            m.order_a,
            Some(vec![101, 102, 103]),
            "a rejected resubmission must not mutate the existing order"
        );
    }

    #[test]
    fn rejects_a_ranking_submitted_to_an_already_decided_match() {
        // Every non-Ordering phase refuses a ranking, not just InProgress.
        let mut m = match_in_ordering(10, 20, group_a(), group_b());
        m.phase = Phase::Decided {
            winner: 10,
            decided_at_ms: 0,
        };
        assert!(record_order(&mut m, 20, group_a()).is_err());
    }

    // -- handle_order (host wiring) --

    fn order_request(
        contest_id: i32,
        match_id: u8,
        submitter: i32,
        order: Vec<i32>,
    ) -> PluginHttpRequest {
        let mut params = HashMap::new();
        params.insert("contest_id".to_string(), contest_id.to_string());
        params.insert("match_id".to_string(), match_id.to_string());
        PluginHttpRequest {
            method: "POST".into(),
            path: String::new(),
            params,
            query: HashMap::new(),
            headers: HashMap::new(),
            body: Some(serde_json::json!({ "order": order })),
            auth: Some(PluginHttpAuth {
                user_id: submitter,
                username: format!("player{submitter}"),
                roles: vec![],
                permissions: vec![],
            }),
            contest: Some(bracket_contest(contest_id, ContestPhase::Running)),
            problem_id: None,
            viewer: None,
        }
    }

    fn seed_match(host: &Host, contest: i32, match_id: u8, m: &MatchState) {
        host.storage
            .set(&[(
                storage::match_key(contest, match_id).as_str(),
                serde_json::to_string(m).unwrap().as_str(),
            )])
            .unwrap();
    }

    #[test]
    fn ordering_is_rejected_before_the_official_stage_opening() {
        let host = Host::mock();
        let mut m = match_in_ordering(10, 20, group_a(), group_b());
        m.round = 1;
        seed_match(&host, 7, 0, &m);
        host.storage
            .set(&[(
                storage::setup_key(7).as_str(),
                serde_json::to_string(&crate::model::Setup::default())
                    .unwrap()
                    .as_str(),
            )])
            .unwrap();
        host.db
            .queue_query_result(serde_json::json!([{ "start_ms": 60_000.0 }]));
        host.db
            .queue_query_result(serde_json::json!([{ "now_ms": 5_000.0 }]));
        let err = handle_order(&host, &order_request(7, 0, 20, vec![103, 102, 101])).unwrap_err();
        assert_eq!(err.into_response().status, 409);
        assert_eq!(
            storage::load_match(&host, 7, 0).unwrap().unwrap().order_a,
            None
        );
    }

    #[test]
    fn ordering_deadline_is_enforced_inside_the_write_even_if_timer_delivery_is_late() {
        let host = Host::mock();
        let m = match_in_ordering(10, 20, group_a(), group_b());
        seed_match(&host, 7, 0, &m);
        let mut setup = crate::model::Setup {
            seeds: vec![10, 20],
            opened_rounds: 1,
            rounds: vec![crate::model::RoundDef {
                start_at_ms: Some(1_000),
                ..Default::default()
            }],
            ..Default::default()
        };
        setup
            .stage_clocks
            .insert(1, crate::stages::planned_clock(&setup, 1).unwrap());
        host.storage
            .set(&[(
                &storage::setup_key(7),
                &serde_json::to_string(&setup).unwrap(),
            )])
            .unwrap();
        host.db
            .queue_query_result(serde_json::json!([{ "start_ms": 0 }]));
        // The opening probe sees a still-valid window, but the CAS write crosses its end.
        host.db
            .queue_query_result(serde_json::json!([{ "now_ms": 180_999 }]));
        host.db
            .queue_query_result(serde_json::json!([{ "now_ms": 181_000 }]));
        let error = handle_order(&host, &order_request(7, 0, 20, vec![103, 102, 101])).unwrap_err();
        assert_eq!(error.into_response().status, 409);
        assert_eq!(storage::load_match(&host, 7, 0).unwrap().unwrap(), m);
    }

    #[test]
    fn handle_order_still_accepts_a_resubmission_while_ordering() {
        // Negative control: the new guard must not over-reach into the
        // still-legitimate before-start case -- see
        // `resubmitting_before_the_match_starts_replaces_the_previous_ranking`
        // above for the same control at the pure-function level.
        let host = Host::mock();
        let mut m = match_in_ordering(10, 20, group_a(), group_b());
        m.order_a = Some(vec![101, 102, 103]);
        seed_match(&host, 7, 0, &m);

        let resp = handle_order(&host, &order_request(7, 0, 20, vec![103, 102, 101])).unwrap();
        assert_eq!(resp.status, 200);
        let reloaded = storage::load_match(&host, 7, 0).unwrap().unwrap();
        assert_eq!(reloaded.order_a, Some(vec![103, 102, 101]));
    }

    #[test]
    fn a_contestant_outside_the_match_is_forbidden_to_rank_it() {
        let host = Host::mock();
        let m = match_in_ordering(10, 20, group_a(), group_b());
        seed_match(&host, 7, 0, &m);

        let err = handle_order(&host, &order_request(7, 0, 14, vec![103, 102, 101])).unwrap_err();
        let resp = err.into_response();
        assert_eq!(resp.status, 403);
        assert_eq!(resp.body.unwrap()["code"], "NOT_IN_MATCH");
        assert_eq!(storage::load_match(&host, 7, 0).unwrap().unwrap(), m);
    }

    #[test]
    fn handle_order_rejects_a_resubmission_after_the_match_has_started() {
        // The plugin-level half of the integration test
        // `a_ranking_cannot_be_resubmitted_after_the_match_has_started`.
        let host = Host::mock();
        let mut m = match_in_ordering(10, 20, group_a(), group_b());
        m.phase = Phase::Playing;
        m.order_a = Some(vec![101, 102, 103]);
        m.order_b = Some(vec![201, 202, 203]);
        seed_match(&host, 7, 0, &m);

        let err = handle_order(&host, &order_request(7, 0, 20, vec![103, 102, 101])).unwrap_err();
        let resp = err.into_response();
        assert!(
            resp.status < 500,
            "must be a reasoned 4xx, not a bare 500: got {}",
            resp.status
        );
        assert_eq!(resp.status, 400);

        let reloaded = storage::load_match(&host, 7, 0).unwrap().unwrap();
        assert_eq!(
            reloaded.order_a,
            Some(vec![101, 102, 103]),
            "a rejected resubmission must not mutate the live match"
        );
    }
}
