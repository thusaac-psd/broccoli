pub mod ceremony;
pub mod config;
pub mod evaluate;
pub mod persist;
pub mod refusal;
pub mod resolver;
pub mod standings;

/// Whether a viewer looking at someone ELSE's submission must have its judged
/// outcome hidden. Enforces on the generic GET /submissions endpoints the same
/// two scoreboard-integrity rules `handle_standings` enforces on its own view:
/// - private standings (`public_standings = false`): during the contest a
///   contestant sees only their own results, so other teams' verdicts stay
///   hidden until the contest ends;
/// - scoreboard freeze: while the freeze window is open (and not revealed),
///   any submission made at/after the window start is pending everywhere.
#[cfg(any(target_arch = "wasm32", test))]
fn must_hide_other_submission(
    public_standings: bool,
    freeze_minutes: i32,
    phase: &str,
    revealed: bool,
    duration_ms: i64,
    now_elapsed_ms: i64,
    submission_elapsed_ms: i64,
) -> bool {
    if (phase == "before" || phase == "during") && !public_standings {
        return true;
    }
    crate::config::freeze_window_open(freeze_minutes, phase, revealed, duration_ms, now_elapsed_ms)
        && submission_elapsed_ms
            >= crate::config::freeze_window_start_ms(freeze_minutes, duration_ms)
}

/// Whether a viewer's `/standings` view must be restricted to their OWN row,
/// and if so, which row. This is the ONLY enforcement point for
/// `public_standings = false`: it drives the SQL `WHERE cu.user_id = $N` in
/// `handle_standings` that removes every other team's row from the query
/// entirely, a distinct mechanism from `decide_visibility_decisions`'
/// per-submission field redaction (which blanks fields, not rows). Extracted
/// out from behind `#[cfg(target_arch = "wasm32")]` so it is reachable by
/// `cargo test`, mirroring `must_hide_other_submission` above and
/// `decide_visibility_decisions` below.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StandingsRestriction {
    /// No restriction: every registered contestant's row is visible.
    Unrestricted,
    /// Restricted to exactly this viewer's own row.
    RestrictedTo(i32),
    /// Restricted, but the viewer is unauthenticated -- there is no "own
    /// row" to show, so the caller must return an empty board rather than
    /// query at all.
    RestrictedAnonymous,
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn standings_restriction(
    phase: &str,
    can_view_all: bool,
    public_standings: bool,
    viewer_id: Option<i32>,
) -> StandingsRestriction {
    // Restrict a contestant to their own row before and during the contest,
    // and during it UNLESS the organizer opted into a public live scoreboard.
    // Before the start (for a contestant who starts late, their own start)
    // the board shows nobody else's results. Organizers always see all.
    let is_restricted =
        !can_view_all && (phase == "before" || (phase == "during" && !public_standings));
    if !is_restricted {
        return StandingsRestriction::Unrestricted;
    }
    match viewer_id {
        Some(uid) => StandingsRestriction::RestrictedTo(uid),
        None => StandingsRestriction::RestrictedAnonymous,
    }
}

/// Whether a viewer may open the list of a team's tries on a problem, the
/// cell's own submissions: staff always, and, while the contest publishes its
/// results (an onsite contest's external ranklist, `public_results`), anyone
/// who is not one of its contestants, signed in or not. A contestant never:
/// their board shows each cell's counts, as an ICPC board does, and the
/// tries of other teams stay theirs.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn tries_shown(staff: bool, participant: bool, publishes_results: bool) -> bool {
    staff || (!participant && publishes_results)
}

/// Every contest submission on a contest problem, read off the submission
/// row: the host's projection of its current judgement, which keeps a
/// result that may still change at a status that is not terminal (see
/// `SubmissionLifecycle::result_may_change`). Submissions still being judged
/// are read too: they are no try yet, but a board counts them as pending
/// and a first solve waits for them
/// (`StandingsSubmission::awaits_result`). Each submission's instant is read
/// raw, in epoch ms, and placed on its contestant's own clock in Rust
/// (`ContestClock::for_participant`, with the contestants timed apart read
/// once by `contest::participant_times`), so the query costs the same however
/// often the contest or a contestant paused.
///
/// Only a participant's submissions count: staff may submit to a contest they
/// manage without being registered (`require_participant_window`), and a
/// removed team's rows stay behind. Neither has a row on the board, so
/// neither may take a first solve or hold one back while it is judged.
#[cfg(any(target_arch = "wasm32", test))]
fn board_submissions_sql(contest_id_placeholder: &str, user_filter: &str) -> String {
    format!(
        "SELECT s.id AS submission_id, s.user_id, s.problem_id, \
                s.status::text AS status, s.verdict::text AS verdict, \
                {created} AS created_ms, {judged} AS judged_ms \
         FROM submission s \
         JOIN contest_user cu ON cu.contest_id = s.contest_id AND cu.user_id = s.user_id \
         JOIN contest_problem cp ON cp.contest_id = s.contest_id \
          AND cp.problem_id = s.problem_id \
         WHERE s.contest_id = {contest_id_placeholder}{user_filter}",
        created = broccoli_server_sdk::contest::instant_ms_sql("s.created_at"),
        judged = broccoli_server_sdk::contest::instant_ms_sql("s.judged_at"),
    )
}

#[cfg(test)]
mod tries_tests {
    use super::tries_shown;

    #[test]
    fn a_cells_tries_open_to_staff_and_the_external_ranklist_only() {
        // Staff, contestant or not, whatever the contest publishes.
        assert!(tries_shown(true, false, false));
        assert!(tries_shown(true, true, false));
        // A viewer who is no contestant, while the contest publishes results.
        assert!(tries_shown(false, false, true));
        assert!(!tries_shown(false, false, false));
        // A contestant never, even on the external ranklist.
        assert!(!tries_shown(false, true, true));
        assert!(!tries_shown(false, true, false));
    }
}

#[cfg(test)]
mod filter_tests {
    use super::*;

    // duration 300min, freeze 60min -> freeze window opens at 240min elapsed.
    const START_EPOCH: i64 = 1_700_000_000_000;
    const DUR: i64 = 300 * 60_000;
    const NOW_IN_WINDOW: i64 = 250 * 60_000;
    const PRE_FREEZE_SUB: i64 = 100 * 60_000;
    const IN_FREEZE_SUB: i64 = 245 * 60_000;

    #[test]
    fn private_standings_hide_other_teams_during_contest_only() {
        // during the contest: hidden regardless of the freeze.
        assert!(must_hide_other_submission(
            false,
            0,
            "during",
            false,
            DUR,
            PRE_FREEZE_SUB,
            50 * 60_000
        ));
        assert!(must_hide_other_submission(
            false, 0, "before", false, DUR, 0, 0
        ));
        // after the contest the standings open up (no freeze configured).
        assert!(!must_hide_other_submission(
            false,
            0,
            "after",
            false,
            DUR,
            400 * 60_000,
            50 * 60_000
        ));
    }

    #[test]
    fn public_standings_show_pre_freeze_verdicts() {
        assert!(!must_hide_other_submission(
            true,
            60,
            "during",
            false,
            DUR,
            NOW_IN_WINDOW,
            PRE_FREEZE_SUB
        ));
    }

    #[test]
    fn freeze_hides_in_window_submissions_until_revealed() {
        // in the window, not revealed: hidden, through the 'after' phase.
        assert!(must_hide_other_submission(
            true,
            60,
            "during",
            false,
            DUR,
            NOW_IN_WINDOW,
            IN_FREEZE_SUB
        ));
        assert!(must_hide_other_submission(
            true,
            60,
            "after",
            false,
            DUR,
            400 * 60_000,
            IN_FREEZE_SUB
        ));
        // revealed: visible again.
        assert!(!must_hide_other_submission(
            true,
            60,
            "after",
            true,
            DUR,
            400 * 60_000,
            IN_FREEZE_SUB
        ));
        // before the window opens nothing is frozen.
        assert!(!must_hide_other_submission(
            true,
            60,
            "during",
            false,
            DUR,
            100 * 60_000,
            PRE_FREEZE_SUB
        ));
    }

    #[test]
    fn standings_restrict_contestant_to_own_row_when_private_and_during_contest() {
        assert_eq!(
            standings_restriction("during", false, false, Some(42)),
            StandingsRestriction::RestrictedTo(42)
        );
        assert_eq!(
            standings_restriction("before", false, false, Some(42)),
            StandingsRestriction::RestrictedTo(42)
        );
    }

    #[test]
    fn standings_restrict_anonymous_viewer_gets_no_row_rather_than_an_id() {
        assert_eq!(
            standings_restriction("during", false, false, None),
            StandingsRestriction::RestrictedAnonymous
        );
    }

    #[test]
    fn standings_public_standings_true_lifts_the_restriction_during_the_contest() {
        assert_eq!(
            standings_restriction("during", false, true, Some(42)),
            StandingsRestriction::Unrestricted
        );
    }

    #[test]
    fn standings_before_the_start_stay_restricted_with_public_standings() {
        assert_eq!(
            standings_restriction("before", false, true, Some(42)),
            StandingsRestriction::RestrictedTo(42)
        );
    }

    #[test]
    fn standings_organizer_always_sees_everyone_even_when_private() {
        assert_eq!(
            standings_restriction("during", true, false, Some(42)),
            StandingsRestriction::Unrestricted
        );
    }

    #[test]
    fn standings_after_phase_is_unrestricted_regardless_of_public_standings() {
        assert_eq!(
            standings_restriction("after", false, false, Some(42)),
            StandingsRestriction::Unrestricted
        );
    }

    fn subject(user_id: Option<i32>) -> QuerySubject {
        QuerySubject {
            user_id,
            authenticated: user_id.is_some(),
            permissions: Vec::new(),
        }
    }

    /// A submission of a running contest, as the host sends it.
    fn submission_resource(id: i32, contest_id: i32) -> QueryResource {
        submission_resource_at(id, contest_id, ContestPhase::Running)
    }

    fn submission_resource_at(id: i32, contest_id: i32, phase: ContestPhase) -> QueryResource {
        QueryResource {
            kind: "submission".to_string(),
            id: id.to_string(),
            contest_id: Some(contest_id),
            problem_id: None,
            contest_phase: Some(phase),
        }
    }

    // Test-only fixture: each parameter mirrors one column of the mocked
    // freeze-status DB row 1:1, which keeps every call site self-documenting.
    // Bundling them into a params struct would only relocate the same list
    // one level of indirection without reducing the real complexity here.
    #[allow(clippy::too_many_arguments)]
    fn seed_freeze_row(
        host: &Host,
        submission_id: i32,
        user_id: i32,
        contest_type: &str,
        duration_ms: i64,
        now_elapsed_ms: i64,
        submission_elapsed_ms: i64,
    ) {
        host.db.queue_query_result(serde_json::json!([{
            "submission_id": submission_id,
            "user_id": user_id,
            "contest_type": contest_type,
            "duration_ms": duration_ms as f64,
            "now_elapsed_ms": now_elapsed_ms as f64,
            "submission_elapsed_ms": submission_elapsed_ms as f64,
        }]));
    }

    #[test]
    fn decide_visibility_withholds_the_status_of_a_frozen_peer_submission() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "10",
            "contest",
            serde_json::json!({
                "public_standings": true,
                "freeze_minutes": 60,
            }),
        );
        seed_freeze_row(&host, 7, 2, "icpc", DUR, NOW_IN_WINDOW, IN_FREEZE_SUB);

        let req = VisibilityQueryInput {
            subject: subject(Some(99)), // viewer is NOT the submission owner (2).
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(10),
            },
            resources: vec![submission_resource(7, 10)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert_eq!(decisions.len(), 1);
        match &decisions[0] {
            WireDecision::Redact { fields } => {
                assert_eq!(
                    fields,
                    &vec!["status".to_string()],
                    "a frozen peer submission withholds its status"
                );
            }
            other => panic!("expected Redact, got {other:?}"),
        }
    }

    #[test]
    fn decide_visibility_allows_the_owner_even_while_frozen() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "10",
            "contest",
            serde_json::json!({
                "public_standings": true,
                "show_test_details": true,
                "freeze_minutes": 60,
            }),
        );
        seed_freeze_row(&host, 7, 2, "icpc", DUR, NOW_IN_WINDOW, IN_FREEZE_SUB);

        let req = VisibilityQueryInput {
            subject: subject(Some(2)), // viewer IS the submission owner.
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(10),
            },
            resources: vec![submission_resource(7, 10)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert!(matches!(decisions[0], WireDecision::Allow {}));
    }

    fn owner_request(phase: ContestPhase) -> VisibilityQueryInput {
        VisibilityQueryInput {
            subject: subject(Some(2)),
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(10),
            },
            resources: vec![submission_resource_at(7, 10, phase)],
        }
    }

    /// `show_test_details` off (the default): during the contest a team sees
    /// its verdict, not which test failed or how long each test took, as on
    /// DOMjudge. The per-test fields are blanked, the overall result stays.
    #[test]
    fn decide_visibility_hides_per_test_results_during_the_contest_without_show_test_details() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "10",
            "contest",
            serde_json::json!({ "public_standings": true, "freeze_minutes": 0 }),
        );
        seed_freeze_row(&host, 7, 2, "icpc", DUR, NOW_IN_WINDOW, PRE_FREEZE_SUB);
        let decisions =
            decide_visibility_decisions(&host, &owner_request(ContestPhase::Running)).unwrap();
        match &decisions[0] {
            WireDecision::Redact { fields } => {
                for field in ["verdict", "score", "time_used", "memory_used", "stdout"] {
                    let path = format!("result.test_case_results.*.{field}");
                    assert!(fields.contains(&path), "{path} missing from {fields:?}");
                }
                // ICPC stops at the first failure: how many rows have arrived
                // would say which test failed, so the rows and their count go.
                for path in ["result.test_case_results", "result.test_case_pagination"] {
                    assert!(
                        fields.iter().any(|f| f == path),
                        "{path} missing from {fields:?}"
                    );
                }
                assert!(
                    !fields
                        .iter()
                        .any(|f| f == "status" || f == "result.verdict"),
                    "the overall result stays visible: {fields:?}"
                );
            }
            other => panic!("expected the per-test fields redacted, got {other:?}"),
        }
    }

    #[test]
    fn decide_visibility_shows_per_test_results_with_show_test_details_or_after_the_end() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "10",
            "contest",
            serde_json::json!({ "public_standings": true, "freeze_minutes": 0, "show_test_details": true }),
        );
        seed_freeze_row(&host, 7, 2, "icpc", DUR, NOW_IN_WINDOW, PRE_FREEZE_SUB);
        let decisions =
            decide_visibility_decisions(&host, &owner_request(ContestPhase::Running)).unwrap();
        assert!(
            matches!(decisions[0], WireDecision::Allow {}),
            "{:?}",
            decisions[0]
        );

        let host = Host::mock();
        host.config.seed(
            "contest",
            "10",
            "contest",
            serde_json::json!({ "public_standings": true, "freeze_minutes": 0 }),
        );
        seed_freeze_row(&host, 7, 2, "icpc", DUR, DUR + 60_000, PRE_FREEZE_SUB);
        let decisions =
            decide_visibility_decisions(&host, &owner_request(ContestPhase::Ended)).unwrap();
        assert!(
            matches!(decisions[0], WireDecision::Allow {}),
            "{:?}",
            decisions[0]
        );
    }

    // Task: C3 -- every existing `decide_visibility_decisions` test (above)
    // and every e2e test hardcodes `"public_standings": true`, so the config
    // wiring itself (as opposed to the freeze mechanism, covered above) was
    // empirically confirmed unreachable: hardcoding the call site's argument
    // to `true` left every one of them green. This pair of tests pins
    // `public_standings = false` end-to-end through `decide_visibility_decisions`,
    // with the freeze mechanism neutralised (`freeze_minutes: 0`, a
    // pre-freeze-window submission) so ONLY the `public_standings` wiring is
    // under test.
    #[test]
    fn decide_visibility_redacts_a_peer_submission_when_public_standings_is_false() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "10",
            "contest",
            serde_json::json!({
                "public_standings": false,
                "freeze_minutes": 0,
            }),
        );
        seed_freeze_row(&host, 7, 2, "icpc", DUR, NOW_IN_WINDOW, PRE_FREEZE_SUB);

        let req = VisibilityQueryInput {
            subject: subject(Some(99)), // viewer is NOT the submission owner (2).
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(10),
            },
            resources: vec![submission_resource(7, 10)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert_eq!(decisions.len(), 1);
        match &decisions[0] {
            WireDecision::Redact { .. } => {}
            other => panic!("expected Redact when public_standings is false, got {other:?}"),
        }
    }

    #[test]
    fn decide_visibility_allows_a_peer_submission_when_public_standings_is_true() {
        let host = Host::mock();
        host.config.seed(
            "contest",
            "10",
            "contest",
            serde_json::json!({
                "public_standings": true,
                "show_test_details": true,
                "freeze_minutes": 0,
            }),
        );
        seed_freeze_row(&host, 7, 2, "icpc", DUR, NOW_IN_WINDOW, PRE_FREEZE_SUB);

        let req = VisibilityQueryInput {
            subject: subject(Some(99)), // viewer is NOT the submission owner (2).
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(10),
            },
            resources: vec![submission_resource(7, 10)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert!(
            matches!(decisions[0], WireDecision::Allow {}),
            "expected Allow when public_standings is true and there is no freeze, got {:?}",
            decisions[0]
        );
    }

    #[test]
    fn decide_visibility_allows_a_submission_from_a_non_icpc_contest() {
        // Every visibility plugin is queried for every resource regardless of
        // contest type - ICPC must default to Allow rather than incorrectly
        // hiding another contest type's submissions.
        let host = Host::mock();
        seed_freeze_row(&host, 7, 2, "ioi", DUR, NOW_IN_WINDOW, IN_FREEZE_SUB);

        let req = VisibilityQueryInput {
            subject: subject(Some(99)),
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(10),
            },
            resources: vec![submission_resource(7, 10)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert!(matches!(decisions[0], WireDecision::Allow {}));
    }

    #[test]
    fn decide_visibility_allows_non_submission_resources_and_contest_less_resources_without_querying()
     {
        let host = Host::mock();
        let req = VisibilityQueryInput {
            subject: subject(Some(99)),
            action: "view".to_string(),
            context: QueryContext { contest_id: None },
            resources: vec![
                QueryResource {
                    kind: "contest".to_string(),
                    id: "10".to_string(),
                    contest_id: Some(10),
                    problem_id: None,
                    contest_phase: None,
                },
                QueryResource {
                    kind: "submission".to_string(),
                    id: "7".to_string(),
                    contest_id: None, // standalone submission, no contest.
                    problem_id: None,
                    contest_phase: None,
                },
            ],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert_eq!(decisions.len(), 2);
        assert!(
            decisions
                .iter()
                .all(|d| matches!(d, WireDecision::Allow {}))
        );
        assert!(
            host.db.queries().is_empty(),
            "must not query the database when nothing needs it"
        );
    }

    #[test]
    fn decide_visibility_issues_exactly_one_batched_query_for_the_whole_batch() {
        // The critical N+1 guard: a batch of MANY submissions must cost ONE
        // query, not one query per submission.
        let host = Host::mock();
        host.config.seed(
            "contest",
            "10",
            "contest",
            serde_json::json!({
                "public_standings": true,
                "show_test_details": true,
                "freeze_minutes": 60,
            }),
        );
        host.db.queue_query_result(serde_json::json!([
            {
                "submission_id": 7, "user_id": 2, "contest_type": "icpc",
                "duration_ms": DUR as f64,
                "now_elapsed_ms": NOW_IN_WINDOW as f64,
                "submission_elapsed_ms": IN_FREEZE_SUB as f64,
            },
            {
                "submission_id": 8, "user_id": 3, "contest_type": "icpc",
                "duration_ms": DUR as f64,
                "now_elapsed_ms": NOW_IN_WINDOW as f64,
                "submission_elapsed_ms": PRE_FREEZE_SUB as f64,
            },
            {
                "submission_id": 9, "user_id": 4, "contest_type": "icpc",
                "duration_ms": DUR as f64,
                "now_elapsed_ms": NOW_IN_WINDOW as f64,
                "submission_elapsed_ms": PRE_FREEZE_SUB as f64,
            },
        ]));

        let req = VisibilityQueryInput {
            subject: subject(Some(99)),
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(10),
            },
            resources: vec![
                submission_resource(7, 10),
                submission_resource(8, 10),
                submission_resource(9, 10),
            ],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert_eq!(decisions.len(), 3);
        let queries = host.db.queries();
        assert_eq!(
            queries.len(),
            1,
            "must issue exactly one query for the whole batch, got: {queries:?}"
        );
        assert!(
            queries[0].sql.contains("IN ("),
            "must be a single IN(...) batch query: {}",
            queries[0].sql
        );

        // The batching property alone (one query) is not evidence of
        // correctness: a bug that issues exactly one query and then maps
        // every resource to Allow regardless of what `must_hide_other_submission`
        // says would still pass the assertions above. Pin what the three
        // decisions actually are: submission 7 is in the freeze window for a
        // non-owner viewer (99) and must be Redact with the full hidden-result
        // mask; submissions 8 and 9 predate the freeze window and must be
        // Allow.
        match &decisions[0] {
            WireDecision::Redact { fields } => {
                assert_eq!(
                    fields,
                    &vec!["status".to_string()],
                    "submission 7 (in-freeze, non-owner) withholds its status"
                );
            }
            other => {
                panic!("expected submission 7 (in-freeze, non-owner) to be Redact, got {other:?}")
            }
        }
        assert!(
            matches!(decisions[1], WireDecision::Allow {}),
            "submission 8 predates the freeze window: expected Allow, got {:?}",
            decisions[1]
        );
        assert!(
            matches!(decisions[2], WireDecision::Allow {}),
            "submission 9 predates the freeze window: expected Allow, got {:?}",
            decisions[2]
        );
    }

    #[test]
    fn decide_visibility_issues_exactly_one_batched_storage_read_for_reveal_records_across_many_contests()
     {
        // Two DISTINCT contests: a single-contest batch would pass even with a
        // per-contest storage read.
        let host = Host::mock();
        host.config.seed(
            "contest",
            "10",
            "contest",
            serde_json::json!({ "public_standings": true, "freeze_minutes": 60 }),
        );
        host.config.seed(
            "contest",
            "20",
            "contest",
            serde_json::json!({ "public_standings": true, "freeze_minutes": 60 }),
        );
        // Contest 20's current window has been revealed; contest 10 has no
        // record at all (the fail-frozen default).
        let window = crate::config::FreezeWindow::current(60, START_EPOCH, DUR, DUR).unwrap();
        let record = serde_json::to_string(&window).unwrap();
        host.storage.set(&[("reveal:20", record.as_str())]).unwrap();

        host.db.queue_query_result(serde_json::json!([
            {
                "submission_id": 7, "user_id": 2, "contest_type": "icpc",
                "start_epoch_ms": START_EPOCH as f64,
                "duration_ms": DUR as f64,
                "now_elapsed_ms": (DUR + 60_000) as f64,
                "submission_elapsed_ms": IN_FREEZE_SUB as f64,
            },
            {
                "submission_id": 8, "user_id": 3, "contest_type": "icpc",
                "start_epoch_ms": START_EPOCH as f64,
                "duration_ms": DUR as f64,
                "now_elapsed_ms": (DUR + 60_000) as f64,
                "submission_elapsed_ms": IN_FREEZE_SUB as f64,
            },
        ]));

        let req = VisibilityQueryInput {
            subject: subject(Some(99)), // viewer owns neither submission.
            action: "view".to_string(),
            context: QueryContext { contest_id: None },
            resources: vec![
                submission_resource_at(7, 10, ContestPhase::Ended),
                submission_resource_at(8, 20, ContestPhase::Ended),
            ],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert_eq!(decisions.len(), 2);

        assert_eq!(
            host.storage.get_call_count(),
            1,
            "must issue exactly one storage.get() for both contests' reveal flags"
        );

        // Batching alone is not evidence of correctness - pin that the two
        // contests' reveal states were resolved independently and correctly:
        // contest 10 (not revealed) still hides submission 7 from the
        // non-owner viewer; contest 20 (revealed) lets submission 8 through.
        assert!(
            matches!(decisions[0], WireDecision::Redact { .. }),
            "contest 10 is not revealed: submission 7 must stay Redact, got {:?}",
            decisions[0]
        );
        assert!(
            matches!(decisions[1], WireDecision::Allow {}),
            "contest 20 is revealed: submission 8 must be Allow, got {:?}",
            decisions[1]
        );
    }

    #[test]
    fn decide_visibility_fails_hidden_on_contest_submission_mismatch() {
        // No row at all for the submission id: fail hidden rather than leak.
        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([]));

        let req = VisibilityQueryInput {
            subject: subject(Some(99)),
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(10),
            },
            resources: vec![submission_resource(7, 10)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert!(matches!(decisions[0], WireDecision::Redact { .. }));
    }

    #[test]
    fn decide_visibility_fails_hidden_without_the_host_phase() {
        let host = Host::mock();
        seed_freeze_row(&host, 7, 2, "icpc", DUR, NOW_IN_WINDOW, PRE_FREEZE_SUB);
        let mut resource = submission_resource(7, 10);
        resource.contest_phase = None;
        let req = VisibilityQueryInput {
            subject: subject(Some(99)),
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(10),
            },
            resources: vec![resource],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert!(matches!(decisions[0], WireDecision::Redact { .. }));
    }

    #[test]
    fn decide_visibility_fails_hidden_even_for_a_viewer_who_would_be_the_owner_when_the_row_is_missing()
     {
        // `decide_visibility` is handed only a resource id, so it has no
        // `user_id` to compare until the batched query returns a row. With no
        // row (contest/submission id mismatch, or any other data-integrity
        // gap) there is nothing to compare the viewer against, and the
        // missing-row branch fails hidden even for a viewer who would be the
        // owner. This can only over-hide (Redact), never leak (Allow); keep
        // the missing-row check ahead of the ownership check.
        let host = Host::mock();
        host.db.queue_query_result(serde_json::json!([]));

        let req = VisibilityQueryInput {
            subject: subject(Some(2)), // would be the owner, if a row existed.
            action: "view".to_string(),
            context: QueryContext {
                contest_id: Some(10),
            },
            resources: vec![submission_resource(7, 10)],
        };
        let decisions = decide_visibility_decisions(&host, &req).unwrap();
        assert!(
            matches!(decisions[0], WireDecision::Redact { .. }),
            "a missing row must fail hidden even for a viewer who would otherwise be the owner, got {:?}",
            decisions[0]
        );
    }
}

#[cfg(test)]
mod sql_tests {
    use super::*;

    #[test]
    fn board_submission_query_can_be_restricted_to_visible_user_and_contest_problems() {
        let sql = board_submissions_sql("$1", " AND s.user_id = $2");

        assert!(
            sql.contains("JOIN contest_problem cp"),
            "query should join contest_problem to avoid scanning unrelated problem rows: {sql}"
        );
        assert!(
            sql.contains("AND s.user_id = $2"),
            "query should be restrictable to the visible contestant row: {sql}"
        );
    }

    #[test]
    fn the_board_query_reads_raw_instants_and_no_pauses() {
        // The board places each instant on the contest's clock in Rust, so
        // the query costs the same after a pause as before one.
        let sql = board_submissions_sql("$1", "");
        assert!(sql.contains("AS created_ms"), "{sql}");
        assert!(!sql.contains("pauses"), "{sql}");
        assert!(!sql.contains("JOIN contest c"), "{sql}");
    }

    /// Only participants' submissions reach the board: a staff member's
    /// run or a removed team's would otherwise take a first solve no row
    /// shows.
    #[test]
    fn the_board_query_reads_only_participants_submissions() {
        let sql = board_submissions_sql("$1", "");
        assert!(sql.contains(" JOIN contest_user cu ON"), "{sql}");
        assert!(!sql.contains("LEFT JOIN contest_user"), "{sql}");
    }

    /// The board reads submissions still being judged as well as those with
    /// a result: a board counts them as pending, and a first solve waits
    /// for them.
    #[test]
    fn the_board_query_reads_submissions_still_being_judged() {
        let sql = board_submissions_sql("$1", "");
        assert!(
            !sql.contains(&broccoli_server_sdk::contest::standing_result("s")),
            "the board must not read only standing results: {sql}"
        );
        assert!(sql.contains("s.status::text AS status"), "{sql}");
    }
}

#[cfg(any(target_arch = "wasm32", test))]
use std::collections::HashMap;

#[cfg(any(target_arch = "wasm32", test))]
use broccoli_server_sdk::prelude::*;
#[cfg(any(target_arch = "wasm32", test))]
use broccoli_server_sdk::visibility::{
    ContestSubmission, decide_contest_submissions, hide_test_details,
};
#[cfg(target_arch = "wasm32")]
use extism_pdk::{FnResult, plugin_fn};
#[cfg(any(target_arch = "wasm32", test))]
use serde::Deserialize;
#[cfg(target_arch = "wasm32")]
use serde::Serialize;

#[cfg(any(target_arch = "wasm32", test))]
use crate::config::ContestConfig;
#[cfg(any(target_arch = "wasm32", test))]
use crate::config::{FreezeWindow, freeze_cut_key, freeze_duration_ms, is_revealed, reveal_key};
#[cfg(target_arch = "wasm32")]
use crate::config::{ProblemState, freeze_cut_to_record, freeze_view, freeze_window_start_ms};
#[cfg(target_arch = "wasm32")]
use crate::evaluate::{
    evaluate_short_circuit_detached, handle_detached_eval_callback, recover_detached_callback_error,
};
#[cfg(target_arch = "wasm32")]
use crate::resolver::{ResolverInput, ResolverTeam, resolve};
#[cfg(target_arch = "wasm32")]
use crate::standings::{
    ProblemCell, ProblemStat, Score, StandingsSubmission, board_cell, cell_attempts,
    compute_first_solvers, compute_pending, compute_problem_states, counts_as_live, problem_cell,
    problem_stats, run_feed, shared_board_ranks,
};

// -- Plugin entry points -------------------------------------------------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn init() -> FnResult<String> {
    let host = Host::new();
    // Penalty, the freeze and the reveal are all on the contest clock, and
    // a submission is accepted or not, with no points.
    host.registry.register_contest_type_with_options(
        "icpc",
        "handle_icpc_submission",
        "handle_icpc_code_run",
        broccoli_server_sdk::ContestTypeOptions {
            follows_contest_clock: true,
            pass_fail: true,
            ..Default::default()
        },
    )?;
    host.log.info("ICPC contest plugin registered")?;
    Ok("ok".into())
}

// -- Submission visibility decisions -------------------------------------
//
// Invoked by the host's visibility kernel (`[[server.queries]] topic =
// "visibility"`) for every resource in a query batch, for EVERY plugin
// registered on that topic - not just ICPC contests, and not just
// submissions. `decide_contest_submissions` owns the rules every contest
// plugin shares (Allow for what this plugin has no opinion about, fail hidden
// on a mismatch, one batched read); this plugin decides its own submissions.
//
// Enforces on the generic GET /submissions endpoints (list, detail,
// judgement history) the SAME two scoreboard-integrity rules
// `handle_standings` enforces on its own view - private standings during the
// contest, and the scoreboard freeze - via a `Redact` field mask.
// `must_hide_other_submission` is the predicate both share.

/// This plugin's columns of the batched visibility read: the timing the
/// freeze and private-standings rules need.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Deserialize)]
struct SubmissionFreezeRow {
    start_epoch_ms: Option<f64>,
    duration_ms: Option<f64>,
    now_elapsed_ms: Option<f64>,
    submission_elapsed_ms: Option<f64>,
}

/// The columns of [`SubmissionFreezeRow`]: elapsed times on the contest's
/// clock, so a pause moves them as it moves the board's. A submission's is
/// on its contestant's own clock, as on the board, so a late starter's
/// submissions freeze at the same contest time as everyone's.
#[cfg(any(target_arch = "wasm32", test))]
fn submission_freeze_columns() -> String {
    use broccoli_server_sdk::contest::{elapsed_ms_sql, participant_elapsed_ms_sql};
    // The host's batch query joins no registration, so the offset is read
    // per row; the batch is one page of submissions.
    let submission_elapsed = format!(
        "COALESCE((SELECT {} FROM contest_user cu \
           WHERE cu.contest_id = c.id AND cu.user_id = s.user_id), {})",
        participant_elapsed_ms_sql("c", "cu", "s.created_at"),
        elapsed_ms_sql("c", "s.created_at"),
    );
    format!(
        // raw-contest-time: the freeze window's fixed key in the reveal record, which a pause must not move; the cut itself reads the clock.
        "EXTRACT(EPOCH FROM c.start_time) * 1000 AS start_epoch_ms, \
         EXTRACT(EPOCH FROM (c.end_time - c.start_time)) * 1000 AS duration_ms, \
         {} AS now_elapsed_ms, \
         {submission_elapsed} AS submission_elapsed_ms",
        elapsed_ms_sql("c", "NOW()"),
    )
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn decide_visibility(input: String) -> FnResult<String> {
    let host = Host::new();
    let req: VisibilityQueryInput = serde_json::from_str(&input)?;
    let decisions = decide_visibility_decisions(&host, &req)?;
    Ok(serde_json::to_string(&VisibilityQueryOutput { decisions })?)
}

/// The host's `results_hold` query: the board's own freeze as a rule. A
/// window the query finds open is recorded where it opened, as the first
/// board inside it would record it, so the rule and the board agree even
/// when nobody reads the board. A storage error reads no reveal and no cut:
/// the rule then holds at least what the board holds.
#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn results_hold(input: String) -> FnResult<String> {
    let host = Host::new();
    let query: broccoli_server_sdk::types::ResultsHoldQuery = serde_json::from_str(&input)?;
    let contest_id = query.contest_id;
    let config = ContestConfig::load(&host, contest_id)?;
    let time = contest::clock(&host, contest_id)?;
    let duration_ms = time.clock.duration_ms();
    let (reveal, cut) = (reveal_key(contest_id), freeze_cut_key(contest_id));
    let mut records = host
        .storage
        .get(&[reveal.as_str(), cut.as_str()])
        .ok()
        .unwrap_or_default();
    let (rule, new_cut) = crate::config::hold_rule(
        config.public_standings,
        config.freeze_minutes_for(duration_ms),
        time.clock.start_ms,
        duration_ms,
        time.now_elapsed_ms(),
        records.remove(&reveal).as_deref(),
        records.remove(&cut).as_deref(),
    );
    if let Some(new_cut) = new_cut
        && let Err(error) = host.storage.set(&[(cut.as_str(), new_cut.as_str())])
    {
        let _ = host.log.info(&format!(
            "Could not record where the freeze opened: {error}"
        ));
    }
    Ok(serde_json::to_string(&rule)?)
}

/// Core decision logic. Exercised directly by tests via `Host::mock()` (no
/// wasm32 target required); the freeze-redaction branch is additionally
/// pinned end-to-end by
/// `icpc_scoreboard_freeze_redacts_peer_submission_but_not_owner_or_organizer`
/// in `packages/server/tests/e2e/plugins/icpc.rs` (see below).
#[cfg(any(target_arch = "wasm32", test))]
fn decide_visibility_decisions(
    host: &Host,
    req: &VisibilityQueryInput,
) -> Result<Vec<WireDecision>, SdkError> {
    // The host never asks this about staff (`contest:manage` or
    // `submission:view_all`): organizers see the real data by the host's
    // rule, so nothing here decides for them.
    // A frozen submission discloses only that it was submitted, and when,
    // never whether it compiled.
    let hidden = broccoli_server_sdk::visibility::hide_outcome();
    let viewer_id = req.subject.user_id;
    decide_contest_submissions(
        host,
        req,
        "icpc",
        &submission_freeze_columns(),
        &hidden,
        |contest_ids| {
            let mut configs: HashMap<i32, ContestConfig> = HashMap::new();
            for contest_id in contest_ids {
                configs.insert(*contest_id, ContestConfig::load(host, *contest_id)?);
            }
            // Reveal records: ONE batched storage read across every distinct
            // contest in the batch. A storage read error is swallowed to an
            // empty map, so every contest in this batch counts as not
            // revealed: fail frozen, never accidentally unfreeze.
            // The same read carries each contest's freeze cut; a lost one
            // reads the window from the contest's length alone.
            let keys: Vec<String> = contest_ids
                .iter()
                .flat_map(|cid| [reveal_key(*cid), freeze_cut_key(*cid)])
                .collect();
            let (reveal_records, cuts): (HashMap<i32, String>, HashMap<i32, String>) =
                if keys.is_empty() {
                    (HashMap::new(), HashMap::new())
                } else {
                    let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
                    let mut raw = host.storage.get(&key_refs).ok().unwrap_or_default();
                    let mut take =
                        |key: String, contest_id: i32| raw.remove(&key).map(|r| (contest_id, r));
                    let reveals = contest_ids
                        .iter()
                        .filter_map(|cid| take(reveal_key(*cid), *cid))
                        .collect();
                    let cuts = contest_ids
                        .iter()
                        .filter_map(|cid| take(freeze_cut_key(*cid), *cid))
                        .collect();
                    (reveals, cuts)
                };
            Ok((configs, reveal_records, cuts))
        },
        |(configs, reveal_records, cuts),
         submission: &ContestSubmission<'_, SubmissionFreezeRow>| {
            // The host stamps the phase of every contest it resolved; one it
            // did not resolve fails hidden.
            let Some(phase) = submission.resource.contest_phase else {
                return hidden.clone();
            };
            let Some(config) = configs.get(&submission.contest_id) else {
                // Every ICPC contest of the batch has its config loaded above;
                // a contest without one is a mismatch: fail hidden.
                return hidden.clone();
            };
            let shown = if config.show_test_details || phase.stage() == "after" {
                WireDecision::Allow {}
            } else {
                hide_test_details()
            };
            // A team always sees its own results, even while frozen.
            if viewer_id == Some(submission.user_id) {
                return shown;
            }
            let row = submission.row;
            let duration_ms = row.duration_ms.unwrap_or(0.0) as i64;
            let start_epoch_ms = row.start_epoch_ms.unwrap_or(0.0) as i64;
            let freeze_minutes = config.freeze_minutes_for(duration_ms);
            let freeze_duration = freeze_duration_ms(
                freeze_minutes,
                start_epoch_ms,
                duration_ms,
                cuts.get(&submission.contest_id).map(String::as_str),
            );
            let window =
                FreezeWindow::current(freeze_minutes, start_epoch_ms, duration_ms, freeze_duration);
            let revealed = is_revealed(
                reveal_records
                    .get(&submission.contest_id)
                    .map(String::as_str),
                window,
            );
            if must_hide_other_submission(
                config.public_standings,
                freeze_minutes,
                phase.stage(),
                revealed,
                freeze_duration,
                row.now_elapsed_ms.unwrap_or(0.0) as i64,
                row.submission_elapsed_ms.unwrap_or(0.0).max(0.0) as i64,
            ) {
                hidden.clone()
            } else {
                shown
            }
        },
    )
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn handle_icpc_submission(input: String) -> FnResult<String> {
    let host = Host::new();
    let req: OnSubmissionInput = serde_json::from_str(&input)?;

    let output = match req.contest_id {
        None => run_standalone_judge(&host, &req),
        Some(contest_id) => {
            host.log.info(&format!(
                "ICPC: Judging submission {} for problem {} in contest {}",
                req.submission_id, req.problem_id, contest_id
            ))?;
            match run_judge(&host, &req) {
                Ok(out) => out,
                Err(SdkError::StaleEpoch) => OnSubmissionOutput::ok(),
                Err(e) => OnSubmissionOutput::failed(format!("{e:?}")),
            }
        }
    };
    Ok(serde_json::to_string(&output)?)
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn handle_icpc_code_run(input: String) -> FnResult<String> {
    let host = Host::new();
    Ok(broccoli_server_sdk::evaluator::handle_code_run(
        &host, &input,
    )?)
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn on_icpc_eval_result(input: String) -> FnResult<String> {
    let host = Host::new();
    let input: DetachedEvaluateCallbackInput = serde_json::from_str(&input)?;
    // Snapshot the session state so a mid-stream persist failure can still
    // resolve the submission instead of stranding it. Mirrors the graceful
    // error handling that `run_judge` gives the initial-judge path: without
    // this, the bare `?` below would abort the WASM callback on any error
    // (including a benign StaleEpoch from a concurrent rejudge), leaving the
    // submission stuck on "Judging" with no terminal verdict.
    let state_snapshot = input.state.clone();
    let output = match handle_detached_eval_callback(&host, input) {
        Ok(out) => out,
        Err(SdkError::StaleEpoch) => {
            // A newer judgement superseded this session - stop cleanly. The
            // newer epoch already owns the submission; nothing to finalize.
            let _ = host
                .log
                .info("ICPC: detached callback epoch stale, cancelling");
            DetachedEvaluateCallbackOutput::cancel(state_snapshot)
        }
        Err(e) => {
            // Transient persist failure mid-stream. Funnel the submission to a
            // terminal SystemError rather than leaving it on "Judging".
            let _ = host.log.info(&format!(
                "ICPC: detached callback failed ({e:?}); finalizing as SystemError"
            ));
            recover_detached_callback_error(&host, &state_snapshot);
            DetachedEvaluateCallbackOutput::cancel(state_snapshot)
        }
    };
    Ok(serde_json::to_string(&output)?)
}

// -- Core judging logic --------------------------------------------------

#[cfg(target_arch = "wasm32")]
fn run_judge(host: &Host, req: &OnSubmissionInput) -> Result<OnSubmissionOutput, SdkError> {
    let test_cases = req.test_cases.clone();

    if test_cases.is_empty() {
        return refuse_without_test_cases(host, req);
    }

    match evaluate_short_circuit_detached(host, req, &test_cases, req.submission_id) {
        Ok(out) => Ok(out),
        Err(SdkError::StaleEpoch) => {
            let _ = host.log.info(&format!(
                "ICPC: Submission {} epoch {} is stale, stopping",
                req.submission_id, req.judge_epoch
            ));
            Ok(OnSubmissionOutput::ok())
        }
        Err(e) => Err(e),
    }
}

#[cfg(target_arch = "wasm32")]
fn run_standalone_judge(host: &Host, req: &OnSubmissionInput) -> OnSubmissionOutput {
    let _ = host.log.info(&format!(
        "ICPC: Judging standalone submission {} for problem {}",
        req.submission_id, req.problem_id
    ));

    if req.test_cases.is_empty() {
        return refuse_without_test_cases(host, req).unwrap_or_else(|e| match e {
            SdkError::StaleEpoch => OnSubmissionOutput::ok(),
            other => OnSubmissionOutput::failed(format!("{other:?}")),
        });
    }

    match evaluate_short_circuit_detached(host, req, &req.test_cases, req.submission_id) {
        Ok(out) => out,
        Err(SdkError::StaleEpoch) => OnSubmissionOutput::ok(),
        Err(e) => OnSubmissionOutput::failed(format!("{e:?}")),
    }
}

/// Ends a submission to a problem with no test cases. A problem with nothing
/// to judge is a misconfiguration, not a solve: marking it Accepted would
/// credit every team a free solve on the standings (compute_problem_states
/// counts any Accepted verdict) and hand the earliest submitter a first-solve
/// balloon. It is a system error every attempt repeats, so it stands instead
/// of being re-judged.
#[cfg(target_arch = "wasm32")]
fn refuse_without_test_cases(
    host: &Host,
    req: &OnSubmissionInput,
) -> Result<OnSubmissionOutput, SdkError> {
    let _ = host
        .log
        .info("ICPC: No test cases found; marking as SystemError (not a solve)");
    let affected = host
        .submission
        .update(&SubmissionUpdate::standing_system_error(
            req.submission_id,
            req.judgement_id,
            req.judge_epoch,
            "NO_TEST_CASES",
            "Problem has no test cases; cannot be judged",
        ))?;
    if affected == 0 {
        return Err(SdkError::StaleEpoch);
    }
    Ok(OnSubmissionOutput::ok())
}

// -- API: GET /contests/{contest_id}/info --------------------------------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_contest_info(input: String) -> FnResult<String> {
    run_api_handler(&input, handle_contest_info)
}

#[cfg(target_arch = "wasm32")]
fn handle_contest_info(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    let contest_id = req.contest()?.id;
    let config = ContestConfig::load(host, contest_id)?;
    // The freeze the board applies, not the raw setting: a short round that
    // never saved one has no freeze ([`ContestConfig::freeze_minutes_for`]),
    // and the organizer's menu offers a results presentation only when there
    // is a freeze to reveal.
    let times = query_contest_times(host, contest_id)?;

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "penalty_minutes": config.penalty_minutes,
            "count_compile_error": config.count_compile_error,
            "show_test_details": config.show_test_details,
            "freeze_minutes": config.freeze_minutes_for(times.duration_ms),
        })),
        per_viewer: false,
    })
}

// -- API: GET /contests/{contest_id}/standings ---------------------------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_standings(input: String) -> FnResult<String> {
    run_api_handler(&input, handle_standings)
}

/// Tells the contest's pages, after each result, that the board may have
/// changed (`icpc.board`).
#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn announce_board(input: String) -> FnResult<String> {
    Ok(Host::new().live.announce_after_judging(&input, "board")?)
}

/// Tells the contest's pages, as each submission arrives, that the board may
/// have changed (`icpc.board`): it shows a pending try, and the run feed a
/// new run.
#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn announce_submission(input: String) -> FnResult<String> {
    Ok(Host::new()
        .live
        .announce_after_submission(&input, "board")?)
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_reveal(input: String) -> FnResult<String> {
    run_api_handler(&input, handle_reveal)
}

/// A contest's clock, in ms: its start as an epoch, its length, the contest
/// time now (pauses taken out, as for every submission's `elapsed_ms`, so the
/// freeze boundary compares like with like), and the clock itself.
#[cfg(target_arch = "wasm32")]
struct ContestTimes {
    start_epoch_ms: i64,
    duration_ms: i64,
    now_elapsed_ms: i64,
    time: contest::ContestTime,
}

#[cfg(target_arch = "wasm32")]
fn query_contest_times(host: &Host, contest_id: i32) -> Result<ContestTimes, ApiError> {
    let time = contest::clock(host, contest_id)?;
    Ok(ContestTimes {
        start_epoch_ms: time.clock.start_ms,
        duration_ms: time.clock.duration_ms(),
        now_elapsed_ms: time.now_elapsed_ms(),
        time,
    })
}

/// The length the freeze rules read for this contest
/// ([`freeze_duration_ms`]), from its recorded freeze cut. A storage error
/// reads the contest's own length.
#[cfg(target_arch = "wasm32")]
fn freeze_length(host: &Host, contest_id: i32, freeze_minutes: i32, times: &ContestTimes) -> i64 {
    let cut = match host.storage.get_one(&freeze_cut_key(contest_id)) {
        Ok(cut) => cut,
        Err(error) => {
            let _ = host
                .log
                .info(&format!("Could not read the freeze cut: {error}"));
            None
        }
    };
    freeze_duration_ms(
        freeze_minutes,
        times.start_epoch_ms,
        times.duration_ms,
        cut.as_deref(),
    )
}

/// Reveal (unfreeze) the scoreboard. Organizer-only, and only once the contest
/// has ended with a freeze configured. Records the freeze window it reveals, so
/// a later change to the contest times or `freeze_minutes` freezes the board
/// again. Idempotent.
#[cfg(target_arch = "wasm32")]
fn handle_reveal(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let info = req.contest()?;
    let contest_id = info.id;
    if !info.phase.has_ended() {
        return Err(PluginHttpResponse::refuse(
            409,
            crate::refusal::Refusal::RevealBeforeEnd,
            "The scoreboard can be revealed only after the contest ends",
        )
        .into());
    }
    let config = ContestConfig::load(host, contest_id)?;
    let times = query_contest_times(host, contest_id)?;
    let freeze_minutes = config.freeze_minutes_for(times.duration_ms);
    let freeze_duration = freeze_length(host, contest_id, freeze_minutes, &times);
    let Some(window) = FreezeWindow::current(
        freeze_minutes,
        times.start_epoch_ms,
        times.duration_ms,
        freeze_duration,
    ) else {
        return Err(PluginHttpResponse::refuse(
            409,
            crate::refusal::Refusal::NoFreezeToReveal,
            "This contest has no scoreboard freeze to reveal",
        )
        .into());
    };
    let record = serde_json::to_string(&window)?;
    host.storage
        .set(&[(reveal_key(contest_id).as_str(), record.as_str())])?;
    if let Err(error) = host
        .live
        .publish(contest_id, "board", LiveAudience::Contest)
    {
        let _ = host
            .log
            .info(&format!("Could not announce the revealed board: {error}"));
    }
    // The hold rule reads the reveal: every server asks for it again.
    if let Err(error) = host.live.hold_changed(contest_id) {
        let _ = host
            .log
            .info(&format!("Could not announce the revealed results: {error}"));
    }
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({ "revealed": true })),
        per_viewer: false,
    })
}

/// A team on the board: its account, the people it stands for
/// (`contest_user.members`, in roster order), and where it comes from.
#[cfg(target_arch = "wasm32")]
#[derive(Deserialize)]
struct Team {
    #[serde(flatten)]
    identity: UserIdentity,
    members: Vec<String>,
    organization: Option<String>,
    short_name: Option<String>,
    logo_hash: Option<String>,
    photo_hash: Option<String>,
    /// Why organizers disqualified the team, while they stand disqualified
    /// (`contest_user.disqualified_at` set): the board shows the team
    /// unranked and counts none of its results.
    disqualified_reason: Option<String>,
    disqualified: bool,
}

/// A contest's participants in registration order, or only `only_user`.
///
/// The same query is in `plugins/ioi/src/api.rs` (`load_participants`) and
/// inline in `plugins/codelink-qualifier/src/api.rs` (`handle_standings`);
/// `docs/plans/dedup-backlog.md` says when to extract it.
#[cfg(target_arch = "wasm32")]
fn load_participants(
    host: &Host,
    contest_id: i32,
    only_user: Option<i32>,
) -> Result<Vec<Team>, ApiError> {
    let mut p = Params::new();
    let user_filter = if let Some(uid) = only_user {
        format!(" AND cu.user_id = {}", p.bind(uid))
    } else {
        String::new()
    };
    let sql = format!(
        "SELECT cu.user_id, u.username, u.display_name, cu.members, \
                cu.organization, cu.short_name, cu.logo_hash, cu.photo_hash, \
                cu.disqualified_at IS NOT NULL AS disqualified, cu.disqualified_reason \
         FROM contest_user cu \
         JOIN \"user\" u ON u.id = cu.user_id \
         WHERE cu.contest_id = {}{user_filter} \
         ORDER BY cu.registered_at ASC",
        p.bind(contest_id)
    );
    Ok(host.db.query_with_args(&sql, &p.into_args())?)
}

/// Every contest submission, or only `only_user`'s, including those still
/// being judged (`board_submissions_sql`), each placed on its contestant's
/// own clock: `clock`, the contest's clock read once by the caller, with the
/// contestant's own time.
#[cfg(target_arch = "wasm32")]
fn load_submissions(
    host: &Host,
    contest_id: i32,
    only_user: Option<i32>,
    only_problem: Option<i32>,
    clock: &broccoli_server_sdk::types::ContestClock,
) -> Result<Vec<StandingsSubmission>, ApiError> {
    #[derive(Deserialize)]
    struct CurrentSubmission {
        submission_id: i32,
        user_id: i32,
        problem_id: i32,
        status: SubmissionLifecycle,
        verdict: Option<Verdict>,
        created_ms: i64,
        judged_ms: Option<i64>,
    }
    let mut p = Params::new();
    let contest_id_placeholder = p.bind(contest_id);
    let mut submission_user_filter = String::new();
    if let Some(uid) = only_user {
        submission_user_filter.push_str(&format!(" AND s.user_id = {}", p.bind(uid)));
    }
    if let Some(problem_id) = only_problem {
        submission_user_filter.push_str(&format!(" AND s.problem_id = {}", p.bind(problem_id)));
    }
    let sql = board_submissions_sql(&contest_id_placeholder, &submission_user_filter);
    let rows: Vec<CurrentSubmission> = host.db.query_with_args(&sql, &p.into_args())?;
    let own_times = broccoli_server_sdk::contest::participant_times(host, contest_id)?;
    let own_clocks: std::collections::HashMap<i32, broccoli_server_sdk::types::ContestClock> =
        own_times
            .iter()
            .map(|(user_id, time)| (*user_id, clock.for_participant(time)))
            .collect();
    Ok(rows
        .into_iter()
        .map(|row| StandingsSubmission {
            submission_id: row.submission_id,
            user_id: row.user_id,
            problem_id: row.problem_id,
            verdict: row.verdict,
            status: row.status.as_str().to_owned(),
            elapsed_ms: own_clocks
                .get(&row.user_id)
                .unwrap_or(clock)
                .elapsed_ms(row.created_ms)
                .max(0),
            submitted_at_ms: row.created_ms,
            judged_at_ms: row.judged_ms,
        })
        .collect())
}

// -- API: GET /contests/{contest_id}/runs --------------------------------

/// How many runs the run feed holds.
#[cfg(target_arch = "wasm32")]
const RUN_FEED_LENGTH: usize = 100;

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_board(input: String) -> FnResult<String> {
    run_api_handler(&input, handle_board)
}

/// The board in the contest-neutral shape broadcast overlays read
/// (`broccoli_server_sdk::board_feed`): the same rows, ranks and cells
/// `/standings` gives this viewer, frozen cells included, so the two never
/// disagree.
#[cfg(target_arch = "wasm32")]
fn handle_board(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let feed = match compute_standings(host, req)? {
        Standings::PerViewer => return Ok(PluginHttpResponse::per_viewer()),
        Standings::Hidden(hidden) => broccoli_server_sdk::board_feed::BoardFeed {
            held_back: false,
            holds_from_seconds: None,
            full: false,
            problems: board_columns(&hidden.problems, named(req)?),
            rows: Vec::new(),
            penalty: None,
        },
        Standings::Board(board) => board_feed_of(&board, named(req)?),
    };
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::to_value(&feed)?),
        per_viewer: false,
    })
}

/// Whether this reader's board names its problems
/// (`board_feed::names_problems`).
#[cfg(target_arch = "wasm32")]
fn named(req: &PluginHttpRequest) -> Result<bool, ApiError> {
    Ok(broccoli_server_sdk::board_feed::names_problems(
        req.contest()?,
        req.is_staff(),
    ))
}

/// A contest's problems as the contest-neutral feeds name their columns,
/// titled when `named`.
#[cfg(target_arch = "wasm32")]
fn board_columns(
    problems: &[contest::ContestProblem],
    named: bool,
) -> Vec<broccoli_server_sdk::board_feed::BoardProblem> {
    problems
        .iter()
        .map(|p| broccoli_server_sdk::board_feed::BoardProblem {
            id: p.problem_id,
            label: p.label.clone(),
            name: named.then(|| p.title.clone()),
            max_score: None,
        })
        .collect()
}

/// A board one viewer reads, in the contest-neutral shape.
#[cfg(target_arch = "wasm32")]
fn board_feed_of(board: &Board, named: bool) -> broccoli_server_sdk::board_feed::BoardFeed {
    use broccoli_server_sdk::board_feed::{BoardFeed, BoardRow};
    BoardFeed {
        held_back: board.frozen,
        holds_from_seconds: board.holds_from_ms.map(|ms| ms.div_euclid(1000)),
        full: board.full_board,
        problems: board_columns(&board.problems, named),
        rows: board
            .entries
            .iter()
            .map(|entry| BoardRow {
                rank: entry.rank.and_then(|rank| u32::try_from(rank).ok()),
                user_id: entry.user_id,
                username: entry.username.clone(),
                display_name: entry.display_name.clone(),
                members: entry.members.clone(),
                organization: entry.organization.clone(),
                short_name: entry.short_name.clone(),
                logo_hash: entry.logo_hash.clone(),
                photo_hash: entry.photo_hash.clone(),
                solved: u32::try_from(entry.solved).ok(),
                penalty_minutes: Some(i64::from(entry.penalty)),
                score: None,
                disqualified: entry.disqualified,
                cells: board
                    .problem_labels
                    .iter()
                    .map(|label| board_cell(entry.problems.get(label)))
                    .collect(),
            })
            .collect(),
        penalty: Some(broccoli_server_sdk::board_feed::TryPenalty {
            minutes_per_try: i64::from(board.penalty_minutes),
            compile_error_counts: board.count_compile_error,
        }),
    }
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_runs(input: String) -> FnResult<String> {
    run_api_handler(&input, handle_runs)
}

/// The contest's latest runs, latest first, for a viewer who may open a
/// cell's tries (`tries_shown`): each as the board this viewer reads shows
/// it (`run_feed`), so on a frozen board a run made in the freeze stays
/// pending until the reveal, as its cell's "?" does.
#[cfg(target_arch = "wasm32")]
fn handle_runs(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let team = broccoli_server_sdk::run_feed::team_of(&req.query).map_err(|_| -> ApiError {
        PluginHttpResponse::refuse(
            400,
            crate::refusal::Refusal::BadTeam,
            "user_id names no user",
        )
        .into()
    })?;
    let after = broccoli_server_sdk::run_feed::after_of(&req.query).map_err(|_| -> ApiError {
        PluginHttpResponse::refuse(
            400,
            crate::refusal::Refusal::BadCursor,
            "after names no run",
        )
        .into()
    })?;
    let info = req.contest()?;
    let contest_id = info.id;
    let phase = info.phase.stage();
    let can_view_all = req.is_staff();
    let config = ContestConfig::load(host, contest_id)?;
    let unrestricted = matches!(
        standings_restriction(phase, can_view_all, config.public_standings, req.user_id()),
        StandingsRestriction::Unrestricted
    );
    if !unrestricted
        || !tries_shown(
            can_view_all,
            info.participant,
            publishes_results(host, info)?,
        )
    {
        return Err(PluginHttpResponse::refuse(
            403,
            crate::refusal::Refusal::RunsHidden,
            "The run feed is shown to organizers and on the public ranklist",
        )
        .into());
    }
    let labels: HashMap<i32, String> = contest::problems(host, contest_id)?
        .into_iter()
        .map(|p| (p.problem_id, p.label))
        .collect();
    let participants = load_participants(host, contest_id, None)?;
    let BoardFreeze {
        time, view: fview, ..
    } = board_freeze(host, contest_id, phase, can_view_all, &config)?;
    let time = match time {
        Some(time) => time,
        None => contest::clock(host, contest_id)?,
    };
    let submissions = load_submissions(host, contest_id, None, None, &time.clock)?;
    // The board's balloons: from the runs every viewer of it may see, a
    // disqualified team's left out (`handle_standings`).
    let disqualified: std::collections::HashSet<i32> = participants
        .iter()
        .filter(|p| p.disqualified)
        .map(|p| p.identity.user_id)
        .collect();
    let ranked: Vec<StandingsSubmission> = submissions
        .iter()
        .filter(|s| counts_as_live(s, fview.freeze_start_ms) && !disqualified.contains(&s.user_id))
        .cloned()
        .collect();
    let first_solvers = compute_first_solvers(
        &ranked,
        fview.freeze_start_ms,
        time.settled_elapsed_ms(),
        config.count_compile_error,
        false,
    );
    let teams: HashMap<i32, &UserIdentity> = participants
        .iter()
        .map(|p| (p.identity.user_id, &p.identity))
        .collect();
    // One team's runs, where the query names one: first solves stay
    // decided over every team's.
    let (shown, length) = match team {
        Some(user_id) => (
            submissions
                .iter()
                .filter(|s| s.user_id == user_id)
                .cloned()
                .collect(),
            broccoli_server_sdk::run_feed::TEAM_RUNS,
        ),
        None => (submissions, RUN_FEED_LENGTH),
    };
    // A page is cut from every run, so the feed is built over them all.
    let length = if after.is_some() { usize::MAX } else { length };
    let mut feed = run_feed(
        &shown,
        fview.freeze_start_ms,
        &first_solvers,
        &teams,
        &labels,
        length,
    );
    if let Some(after) = after {
        feed = feed.page_after(after);
    }
    let languages = run_languages(host, contest_id, &feed.runs)?;
    // A disqualified team's runs stay on the feed, marked, as its row stays
    // on the board.
    for run in &mut feed.runs {
        run.disqualified = disqualified.contains(&run.user_id);
        run.language = languages.get(&run.id).cloned();
    }

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::to_value(&feed)?),
        per_viewer: false,
    })
}

/// The language of each of a feed's runs, by run id: read for the runs the
/// feed carries only, so the board's own reads stay as they are.
#[cfg(target_arch = "wasm32")]
fn run_languages(
    host: &Host,
    contest_id: i32,
    runs: &[broccoli_server_sdk::run_feed::FeedRun],
) -> Result<HashMap<i32, String>, ApiError> {
    #[derive(Deserialize)]
    struct Row {
        id: i32,
        language: String,
    }
    if runs.is_empty() {
        return Ok(HashMap::new());
    }
    let mut p = Params::new();
    let contest = p.bind(contest_id);
    let ids: Vec<String> = runs.iter().map(|run| p.bind(run.id)).collect();
    let sql = format!(
        "SELECT id, language FROM submission WHERE contest_id = {contest} AND id IN ({})",
        ids.join(", ")
    );
    let rows: Vec<Row> = host.db.query_with_args(&sql, &p.into_args())?;
    Ok(rows.into_iter().map(|row| (row.id, row.language)).collect())
}

// -- API: GET /contests/{contest_id}/resolver ----------------------------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_resolver(input: String) -> FnResult<String> {
    run_api_handler(&input, handle_resolver)
}

/// The awards-ceremony reveal of the frozen board: the frozen board and
/// every step that turns it into the final one (`resolver::resolve`).
/// Organizer-only, since it carries every frozen result, and only once the
/// contest has ended with a freeze configured. It reveals nothing to anyone
/// else: contestants keep the frozen board until an organizer reveals it
/// (`/reveal`), which the ceremony's presenter does when it ends. Read again
/// after a reveal, it replays the same ceremony.
#[cfg(target_arch = "wasm32")]
fn handle_resolver(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let info = req.contest()?;
    let contest_id = info.id;
    let computed = compute_resolution(host, req)?;
    let config = ContestConfig::load(host, contest_id)?;
    // While a ceremony runs, the presenter reads the board it started from:
    // a rejudge since then changes nothing on air until a restart.
    let ceremony = read_ceremony(host, contest_id)?;
    let (frozen_since_ms, labels, teams, resolution, status) = match &ceremony {
        Some(c) => (
            c.pinned.frozen_since_ms,
            c.pinned.problem_labels.clone(),
            c.pinned
                .teams
                .iter()
                .map(|t| (t.user_id, t.username.clone(), t.display_name.clone()))
                .collect::<Vec<_>>(),
            &c.pinned.resolution,
            Some(serde_json::json!({
                "presenter": c.cursor.presenter,
                "seq": c.cursor.seq,
                "spot": c.cursor.spot,
                "medals": c.pinned.medals,
                // The board as it stands now differs from the one on air.
                "board_changed": c.pinned.resolution != computed.resolution
                    || c.pinned.frozen_since_ms != computed.frozen_since_ms,
            })),
        ),
        None => (
            computed.frozen_since_ms,
            computed.problems.iter().map(|p| p.label.clone()).collect(),
            computed
                .participants
                .iter()
                .map(|p| {
                    (
                        p.identity.user_id,
                        p.identity.username.clone(),
                        p.identity.display_label().to_string(),
                    )
                })
                .collect(),
            &computed.resolution,
            None,
        ),
    };
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            // Whether contestants already see the final board.
            "revealed": computed.revealed,
            // Whether a result may still change: a submission is still being
            // judged or rejudged, so the ceremony would not end on the
            // final board.
            "judging": contest::results_may_change(host, contest_id, info.phase)?,
            // The freeze window's key, not an instant to show: the window's
            // scheduled start, unmoved by pauses or start offsets. The
            // ceremony fingerprints its steps with it, so a changed window
            // starts a new ceremony.
            "frozen_since_ms": frozen_since_ms,
            "penalty_minutes": config.penalty_minutes,
            "problem_labels": labels,
            "teams": teams.iter().map(|(user_id, username, display_name)| serde_json::json!({
                "user_id": user_id,
                "username": username,
                "display_name": display_name,
            })).collect::<Vec<_>>(),
            "initial": resolution.initial,
            "steps": resolution.steps,
            "ceremony": status,
        })),
        per_viewer: false,
    })
}

/// The ceremony the board as it stands calls for.
#[cfg(target_arch = "wasm32")]
struct Computed {
    revealed: bool,
    frozen_since_ms: i64,
    problems: Vec<contest::ContestProblem>,
    participants: Vec<Team>,
    resolution: crate::resolver::Resolution,
}

/// Computes the ceremony of a contest that has ended with a freeze, from
/// the board as it stands now (`resolver::resolve`).
#[cfg(target_arch = "wasm32")]
fn compute_resolution(host: &Host, req: &PluginHttpRequest) -> Result<Computed, ApiError> {
    let info = req.contest()?;
    let contest_id = info.id;
    if !info.phase.has_ended() {
        return Err(PluginHttpResponse::refuse(
            409,
            crate::refusal::Refusal::RevealBeforeEnd,
            "The scoreboard can be revealed only after the contest ends",
        )
        .into());
    }
    let config = ContestConfig::load(host, contest_id)?;
    let times = query_contest_times(host, contest_id)?;
    let freeze_minutes = config.freeze_minutes_for(times.duration_ms);
    let freeze_duration = freeze_length(host, contest_id, freeze_minutes, &times);
    let Some(window) = FreezeWindow::current(
        freeze_minutes,
        times.start_epoch_ms,
        times.duration_ms,
        freeze_duration,
    ) else {
        return Err(PluginHttpResponse::refuse(
            409,
            crate::refusal::Refusal::NoFreezeToReveal,
            "This contest has no scoreboard freeze to reveal",
        )
        .into());
    };
    let record = host.storage.get_one(&reveal_key(contest_id)).ok().flatten();
    let revealed = is_revealed(record.as_deref(), Some(window));

    let problems = contest::problems(host, contest_id)?;
    // A disqualified team takes no part in the ceremony: it is ranked
    // nowhere, so no step reveals it and no place or medal waits for it.
    let participants: Vec<Team> = load_participants(host, contest_id, None)?
        .into_iter()
        .filter(|p| !p.disqualified)
        .collect();
    let ranked: std::collections::HashSet<i32> =
        participants.iter().map(|p| p.identity.user_id).collect();
    let submissions: Vec<StandingsSubmission> =
        load_submissions(host, contest_id, None, None, &times.time.clock)?
            .into_iter()
            .filter(|s| ranked.contains(&s.user_id))
            .collect();
    let teams: Vec<ResolverTeam> = participants
        .iter()
        .map(|p| ResolverTeam {
            user_id: p.identity.user_id,
            username: p.identity.username.clone(),
        })
        .collect();
    let problem_ids: Vec<i32> = problems.iter().map(|p| p.problem_id).collect();
    let resolution = resolve(&ResolverInput {
        teams: &teams,
        problem_ids: &problem_ids,
        submissions: &submissions,
        freeze_start_ms: freeze_window_start_ms(freeze_minutes, freeze_duration),
        count_compile_error: config.count_compile_error,
        penalty_minutes: config.penalty_minutes,
    });
    Ok(Computed {
        revealed,
        frozen_since_ms: window.from_ms,
        problems,
        participants,
        resolution,
    })
}

/// A contest's running ceremony, if one is, with its cursor as stored, so a
/// write can swap it only if nothing moved since. The cursor names the pin
/// it moves; a pin it names that is missing or of another generation reads
/// as none.
#[cfg(target_arch = "wasm32")]
fn read_ceremony_held(
    host: &Host,
    contest_id: i32,
) -> Result<(Option<String>, Option<crate::ceremony::Ceremony>), ApiError> {
    use crate::ceremony::{Ceremony, Pinned, Stored, cursor_key, pin_key};
    let Some(held) = host.storage.get_one(&cursor_key(contest_id))? else {
        return Ok((None, None));
    };
    let stored: Stored = serde_json::from_str(&held)?;
    let Some(pin) = host.storage.get_one(&pin_key(contest_id, &stored.pin))? else {
        return Ok((Some(held), None));
    };
    let pinned: Pinned = serde_json::from_str(&pin)?;
    let ceremony = (stored.generation == pinned.generation).then_some(Ceremony {
        pinned,
        cursor: stored.cursor,
    });
    Ok((Some(held), ceremony))
}

/// A contest's running ceremony, if one is.
#[cfg(target_arch = "wasm32")]
fn read_ceremony(
    host: &Host,
    contest_id: i32,
) -> Result<Option<crate::ceremony::Ceremony>, ApiError> {
    Ok(read_ceremony_held(host, contest_id)?.1)
}

// -- API: /contests/{contest_id}/ceremony --------------------------------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_ceremony(input: String) -> FnResult<String> {
    run_api_handler(&input, handle_ceremony)
}

/// The ceremony as it stands on air, in the contest-neutral shape broadcast
/// overlays read (`broccoli_server_sdk::ceremony_feed`): the board the
/// presenter's last press shows, from the ceremony's steps up to it and none
/// past. Read with the board's own access: a viewer who reads no full board
/// reads no rows here either. Before a ceremony starts it is the board this
/// viewer reads.
#[cfg(target_arch = "wasm32")]
fn handle_ceremony(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    use broccoli_server_sdk::board_feed::BoardRow;
    use broccoli_server_sdk::ceremony_feed::{CeremonyFeed, CeremonyRow};
    let contest_id = req.contest()?.id;
    let board = match compute_standings(host, req)? {
        Standings::PerViewer => return Ok(PluginHttpResponse::per_viewer()),
        Standings::Hidden(hidden) => {
            return feed_response(&CeremonyFeed {
                started: false,
                ended: false,
                problems: board_columns(&hidden.problems, named(req)?),
                rows: Vec::new(),
                focus: None,
            });
        }
        Standings::Board(board) => board_feed_of(&board, named(req)?),
    };
    if !board.full {
        return feed_response(&CeremonyFeed {
            started: false,
            ended: false,
            problems: board.problems,
            rows: Vec::new(),
            focus: None,
        });
    }
    let Some(ceremony) = read_ceremony(host, contest_id)? else {
        return feed_response(&CeremonyFeed {
            started: false,
            ended: false,
            problems: board.problems,
            rows: board
                .rows
                .into_iter()
                // A place in the ceremony's shape is a final one, which no
                // row has before it starts; where it stands is its position.
                .map(|row| CeremonyRow {
                    position: row.rank,
                    row: BoardRow { rank: None, ..row },
                    award: None,
                })
                .collect(),
            focus: None,
        });
    };
    // The board gives each team its name, school and pictures; ranks,
    // scores and cells come from the ceremony alone.
    let rows: HashMap<i32, BoardRow> = board.rows.into_iter().map(|r| (r.user_id, r)).collect();
    let problems = board.problems;
    feed_response(&ceremony.feed(problems, &rows))
}

#[cfg(target_arch = "wasm32")]
fn feed_response(
    feed: &broccoli_server_sdk::ceremony_feed::CeremonyFeed,
) -> Result<PluginHttpResponse, ApiError> {
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::to_value(feed)?),
        per_viewer: false,
    })
}

/// A presenter's write to the ceremony.
#[cfg(target_arch = "wasm32")]
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum CeremonyWrite {
    /// Pin the board as it stands now and put the cursor at `spot`. Over a
    /// ceremony already running it is a move, keeping that ceremony's pin,
    /// unless `restart` says to pin afresh: a start sent again late can then
    /// never re-pin or put the cursor back.
    Start {
        presenter: String,
        seq: u64,
        spot: crate::ceremony::Spot,
        medals: crate::ceremony::Medals,
        #[serde(default)]
        take_over: bool,
        #[serde(default)]
        restart: bool,
    },
    /// Move the cursor.
    Move {
        presenter: String,
        seq: u64,
        spot: crate::ceremony::Spot,
        #[serde(default)]
        take_over: bool,
    },
    /// End the ceremony: the board on air is the viewer's own board again.
    Stop {
        presenter: String,
        #[serde(default)]
        take_over: bool,
    },
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_ceremony_write(input: String) -> FnResult<String> {
    run_api_handler(&input, handle_ceremony_write)
}

/// Starts, moves or stops a contest's ceremony, for organizers. A move is
/// taken from the presenter driving it when it is that presenter's latest,
/// so a step back lands and a late write never undoes a newer one; another
/// presenter moves it only by taking over. Answers where the cursor stands.
#[cfg(target_arch = "wasm32")]
fn handle_ceremony_write(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    use crate::ceremony::{
        Ceremony, Cursor, Pinned, PinnedTeam, Stored, cursor_key, pin_id, pin_key,
    };
    use crate::refusal::Refusal;
    let contest_id = req.contest()?.id;
    let write: CeremonyWrite = serde_json::from_value(req.body.clone().unwrap_or_default())
        .map_err(|e| {
            PluginHttpResponse::refuse(
                400,
                Refusal::InvalidCeremonyWrite,
                format!("Invalid ceremony write: {e}"),
            )
        })?;
    let taken = || -> ApiError {
        PluginHttpResponse::refuse(
            409,
            Refusal::CeremonyTaken,
            "Another presenter drives the ceremony",
        )
        .into()
    };
    let presenter_named = match &write {
        CeremonyWrite::Start { presenter, .. }
        | CeremonyWrite::Move { presenter, .. }
        | CeremonyWrite::Stop { presenter, .. } => presenter,
    };
    if !crate::ceremony::presenter_ok(presenter_named) {
        return Err(PluginHttpResponse::refuse(
            400,
            Refusal::InvalidCeremonyWrite,
            "A presenter is 1 to 64 of a-z, A-Z, 0-9, '-' and '_'",
        )
        .into());
    }
    let (held, current) = read_ceremony_held(host, contest_id)?;
    let held_stored = held
        .as_deref()
        .map(serde_json::from_str::<Stored>)
        .transpose()?;
    let held_generation = held_stored.as_ref().map_or(0, |s| s.generation);
    let held_pin = held_stored.map(|s| s.pin);
    let cursor_key = cursor_key(contest_id);
    // The pin a start created, to drop if its cursor never lands.
    let mut created_pin: Option<String> = None;

    let ceremony = match write {
        CeremonyWrite::Start {
            presenter,
            seq,
            spot,
            medals,
            take_over,
            restart,
        } => match current {
            Some(c) if !restart => {
                match moved(
                    c,
                    Cursor {
                        presenter,
                        seq,
                        spot,
                    },
                    take_over,
                )? {
                    Ok(c) => c,
                    Err(stale) => return Ok(stale),
                }
            }
            current => {
                if let Some(c) = &current {
                    if c.cursor.presenter != presenter && !take_over {
                        return Err(taken());
                    }
                    if c.cursor.presenter == presenter && seq <= c.cursor.seq {
                        return cursor_response(c);
                    }
                }
                let computed = compute_resolution(host, req)?;
                let pinned = Pinned {
                    generation: held_generation + 1,
                    frozen_since_ms: computed.frozen_since_ms,
                    teams: computed
                        .participants
                        .iter()
                        .map(|p| PinnedTeam {
                            user_id: p.identity.user_id,
                            username: p.identity.username.clone(),
                            display_name: p.identity.display_label().to_string(),
                        })
                        .collect(),
                    problem_ids: computed.problems.iter().map(|p| p.problem_id).collect(),
                    problem_labels: computed.problems.iter().map(|p| p.label.clone()).collect(),
                    resolution: computed.resolution,
                    medals,
                };
                if !spot.fits(&pinned.resolution.steps) {
                    return Err(no_such_spot());
                }
                // Under an id of its own, so it never lands on a pin on air;
                // the cursor swap below decides which start wins.
                let id = pin_id(pinned.generation, &presenter, seq);
                host.storage.set(&[(
                    pin_key(contest_id, &id).as_str(),
                    serde_json::to_string(&pinned)?.as_str(),
                )])?;
                created_pin = Some(id);
                Ceremony {
                    pinned,
                    cursor: Cursor {
                        presenter,
                        seq,
                        spot,
                    },
                }
            }
        },
        CeremonyWrite::Move {
            presenter,
            seq,
            spot,
            take_over,
        } => {
            let Some(c) = current else {
                return Err(PluginHttpResponse::refuse(
                    409,
                    Refusal::NoCeremony,
                    "No ceremony is running",
                )
                .into());
            };
            match moved(
                c,
                Cursor {
                    presenter,
                    seq,
                    spot,
                },
                take_over,
            )? {
                Ok(c) => c,
                Err(stale) => return Ok(stale),
            }
        }
        CeremonyWrite::Stop {
            presenter,
            take_over,
        } => {
            if let Some(c) = &current
                && c.cursor.presenter != presenter
                && !take_over
            {
                return Err(taken());
            }
            let mut keys = vec![cursor_key.clone()];
            keys.extend(held_pin.as_deref().map(|pin| pin_key(contest_id, pin)));
            host.storage
                .delete(&keys.iter().map(String::as_str).collect::<Vec<_>>())?;
            announce_ceremony(host, contest_id);
            return Ok(PluginHttpResponse {
                status: 200,
                body: Some(serde_json::json!({ "ceremony": null })),
                per_viewer: false,
            });
        }
    };
    let pin = match (&created_pin, &held_pin) {
        (Some(created), _) => created.clone(),
        (None, Some(held)) => held.clone(),
        // A move needs a running ceremony, which has a cursor.
        (None, None) => return Err(moved_refusal()),
    };
    let stored = serde_json::to_string(&Stored {
        generation: ceremony.pinned.generation,
        pin,
        cursor: ceremony.cursor.clone(),
    })?;
    // Another write landed since this one read the cursor: the presenter
    // sends its latest again.
    if !host
        .storage
        .compare_and_set(&cursor_key, held.as_deref(), &stored)?
    {
        if let Some(id) = &created_pin {
            host.storage.delete(&[pin_key(contest_id, id).as_str()])?;
        }
        return Err(moved_refusal());
    }
    // A new ceremony replaced the one before: its pin goes.
    if let (Some(_), Some(old)) = (&created_pin, &held_pin) {
        host.storage.delete(&[pin_key(contest_id, old).as_str()])?;
    }
    announce_ceremony(host, contest_id);
    cursor_response(&ceremony)
}

/// A move of the running ceremony: the ceremony as it moves, or, for a
/// write older than the presenter's latest, the answer that says where the
/// cursor stands.
#[cfg(target_arch = "wasm32")]
fn moved(
    mut ceremony: crate::ceremony::Ceremony,
    cursor: crate::ceremony::Cursor,
    take_over: bool,
) -> Result<Result<crate::ceremony::Ceremony, PluginHttpResponse>, ApiError> {
    use crate::ceremony::{Moved, Refused};
    match ceremony.write(cursor, take_over) {
        Ok(Moved::Moved) => Ok(Ok(ceremony)),
        Ok(Moved::Stale) => Ok(Err(cursor_response(&ceremony)?)),
        Err(Refused::Taken) => Err(PluginHttpResponse::refuse(
            409,
            crate::refusal::Refusal::CeremonyTaken,
            "Another presenter drives the ceremony",
        )
        .into()),
        Err(Refused::NoSuchSpot) => Err(no_such_spot()),
    }
}

/// Another write landed since this one read the cursor: the presenter sends
/// its latest again.
#[cfg(target_arch = "wasm32")]
fn moved_refusal() -> ApiError {
    PluginHttpResponse::refuse(
        409,
        crate::refusal::Refusal::CeremonyMoved,
        "The ceremony moved while this write was read; send it again",
    )
    .into()
}

#[cfg(target_arch = "wasm32")]
fn no_such_spot() -> ApiError {
    PluginHttpResponse::refuse(
        400,
        crate::refusal::Refusal::InvalidCeremonyWrite,
        "The spot names no beat of the ceremony's steps",
    )
    .into()
}

#[cfg(target_arch = "wasm32")]
fn cursor_response(ceremony: &crate::ceremony::Ceremony) -> Result<PluginHttpResponse, ApiError> {
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "ceremony": {
                "presenter": ceremony.cursor.presenter,
                "seq": ceremony.cursor.seq,
                "spot": ceremony.cursor.spot,
            }
        })),
        per_viewer: false,
    })
}

/// Tells the contest's pages the ceremony moved. The event carries nothing:
/// a page reads where it stands through `/ceremony`, which shows it no more
/// than its board allows.
#[cfg(target_arch = "wasm32")]
fn announce_ceremony(host: &Host, contest_id: i32) {
    if let Err(error) = host
        .live
        .publish(contest_id, "ceremony", LiveAudience::Contest)
    {
        let _ = host
            .log
            .info(&format!("Could not announce the ceremony: {error}"));
    }
}

/// The freeze a board of `contest_id` is under for a viewer: whether it is
/// revealed, the contest's clock when the freeze read it, the freeze's length
/// and minutes, and the viewer's view of it (`freeze_view`).
#[cfg(target_arch = "wasm32")]
struct BoardFreeze {
    revealed: bool,
    time: Option<contest::ContestTime>,
    freeze_minutes: i32,
    freeze_duration: i64,
    view: crate::config::FreezeView,
}

/// Reads the freeze a board is under, as `handle_standings` and the tries of
/// a cell (`handle_attempts`) both draw it, so the two never disagree on
/// what a viewer may see.
#[cfg(target_arch = "wasm32")]
fn board_freeze(
    host: &Host,
    contest_id: i32,
    phase: &str,
    can_view_all: bool,
    config: &ContestConfig,
) -> Result<BoardFreeze, ApiError> {
    // Freeze: in the final `freeze_minutes` a contestant's board stops updating and
    // submissions during the window show as pending "?". Organizers always see the
    // real board. Once an organizer reveals the current window after the contest
    // ends, the board unfreezes for everyone. A storage read error is swallowed
    // to "not revealed": fail frozen, never accidentally unfreeze.
    let freeze_possible = config.freeze_minutes > 0 && (phase == "during" || phase == "after");
    //
    // The first board to see the window open records where it opened
    // (`FreezeCut`), so an end moved later while it is open keeps it open.
    let (revealed, time, freeze_minutes, freeze_duration, now_elapsed_ms) = if freeze_possible {
        let times = query_contest_times(host, contest_id)?;
        let (reveal, cut) = (reveal_key(contest_id), freeze_cut_key(contest_id));
        let mut records = host
            .storage
            .get(&[reveal.as_str(), cut.as_str()])
            .ok()
            .unwrap_or_default();
        let (record, cut) = (records.remove(&reveal), records.remove(&cut));
        let freeze_minutes = config.freeze_minutes_for(times.duration_ms);
        let freeze_duration = freeze_duration_ms(
            freeze_minutes,
            times.start_epoch_ms,
            times.duration_ms,
            cut.as_deref(),
        );
        let window = FreezeWindow::current(
            freeze_minutes,
            times.start_epoch_ms,
            times.duration_ms,
            freeze_duration,
        );
        let revealed = is_revealed(record.as_deref(), window);
        let open = crate::config::freeze_window_open(
            freeze_minutes,
            phase,
            revealed,
            freeze_duration,
            times.now_elapsed_ms,
        );
        if let Some(new_cut) = freeze_cut_to_record(
            freeze_minutes,
            times.start_epoch_ms,
            freeze_duration,
            open,
            cut.as_deref(),
        ) && let Err(error) = host
            .storage
            .set(&[(freeze_cut_key(contest_id).as_str(), new_cut.as_str())])
        {
            let _ = host.log.info(&format!(
                "Could not record where the freeze opened: {error}"
            ));
        }
        (
            revealed,
            Some(times.time),
            freeze_minutes,
            freeze_duration,
            times.now_elapsed_ms,
        )
    } else {
        (false, None, 0, 0, 0)
    };
    let view = freeze_view(
        freeze_minutes,
        phase,
        can_view_all,
        revealed,
        freeze_duration,
        now_elapsed_ms,
    );
    Ok(BoardFreeze {
        revealed,
        time,
        freeze_minutes,
        freeze_duration,
        view,
    })
}

/// What a standings request reads.
#[cfg(target_arch = "wasm32")]
fn handle_standings(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let standings = match compute_standings(host, req)? {
        Standings::PerViewer => return Ok(PluginHttpResponse::per_viewer()),
        Standings::Hidden(hidden) => {
            return Ok(PluginHttpResponse {
                status: 200,
                body: Some(serde_json::json!({
                    "phase": hidden.phase,
                    "live": hidden.live,
                    "penalty_minutes": hidden.penalty_minutes,
                    "problem_labels": hidden.problem_labels,
                    "full_board": false,
                    "rows": [],
                })),
                per_viewer: false,
            });
        }
        Standings::Board(board) => board,
    };
    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "phase": standings.phase,
            // Whether the board may still change: the contest runs, a
            // submission is still being judged, or a frozen board awaits its
            // reveal. The board polls while it does.
            "live": standings.live,
            "frozen": standings.frozen,
            "revealed": standings.revealed,
            // Organizer-only Reveal button - shown only while the board is actually
            // frozen (window open, not yet revealed), so it can't disable the freeze early.
            "can_reveal": standings.can_reveal,
            // On an organizer's live board while contestants read a frozen
            // one: when (epoch milliseconds) their board froze.
            // On the contest's clock: a pause before the freeze moves it.
            "contestants_frozen_since_ms": standings.contestants_frozen_since_ms,
            "penalty_minutes": standings.penalty_minutes,
            "problem_labels": standings.problem_labels,
            // Whether `rows` holds every team, rather than only the viewer's
            // own row (or nothing, for a viewer with none).
            "full_board": standings.full_board,
            // Per problem label: `{ solved, attempted }` team counts.
            "problem_stats": standings.problem_stats,
            // Whether this viewer may open a cell's tries (`tries_shown`).
            "tries_shown": standings.tries_shown,
            "rows": standings.entries,
        })),
        per_viewer: false,
    })
}

/// One team's row of the board, as `/standings` serves it.
#[cfg(target_arch = "wasm32")]
#[derive(Serialize)]
struct StandingsEntry {
    rank: Option<usize>,
    user_id: i32,
    username: String,
    display_name: String,
    /// The people the team's account stands for, in roster order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    members: Vec<String>,
    /// The school or organisation the team comes from.
    #[serde(skip_serializing_if = "Option::is_none")]
    organization: Option<String>,
    /// The team's name where its full one does not fit.
    #[serde(skip_serializing_if = "Option::is_none")]
    short_name: Option<String>,
    /// The content hashes of the team's school logo and photo.
    #[serde(skip_serializing_if = "Option::is_none")]
    logo_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    photo_hash: Option<String>,
    solved: i32,
    penalty: i32,
    problems: HashMap<String, ProblemCell>,
    /// The team is disqualified: shown, unranked, counted nowhere.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    disqualified: bool,
    /// Why, for organizers only.
    #[serde(skip_serializing_if = "Option::is_none")]
    disqualified_reason: Option<String>,
}

/// The board one viewer reads, before either route shapes it.
#[cfg(target_arch = "wasm32")]
enum Standings {
    /// A signed-in viewer of a restricted board reads their own row with
    /// their own request.
    PerViewer,
    /// The viewer sees no board.
    Hidden(HiddenBoard),
    Board(Board),
}

#[cfg(target_arch = "wasm32")]
struct HiddenBoard {
    phase: &'static str,
    live: bool,
    penalty_minutes: i32,
    problem_labels: Vec<String>,
    problems: Vec<contest::ContestProblem>,
}

#[cfg(target_arch = "wasm32")]
struct Board {
    phase: &'static str,
    live: bool,
    frozen: bool,
    revealed: bool,
    can_reveal: bool,
    contestants_frozen_since_ms: Option<i64>,
    /// Contest time (ms) the freeze opens at, while it is open or still to
    /// come and not revealed.
    holds_from_ms: Option<i64>,
    penalty_minutes: i32,
    count_compile_error: bool,
    problem_labels: Vec<String>,
    problems: Vec<contest::ContestProblem>,
    full_board: bool,
    problem_stats: Option<HashMap<String, ProblemStat>>,
    tries_shown: bool,
    /// In board order.
    entries: Vec<StandingsEntry>,
}

/// The board one viewer reads: the rows the freeze and the board's
/// visibility leave them, ranked, in board order. Both `/standings` and the
/// broadcast `/board` serve it.
#[cfg(target_arch = "wasm32")]
fn compute_standings(host: &Host, req: &PluginHttpRequest) -> Result<Standings, ApiError> {
    let info = req.contest()?;
    let contest_id = info.id;
    let config = ContestConfig::load(host, contest_id)?;

    let problems = contest::problems(host, contest_id)?;
    let problem_labels: Vec<String> = problems.iter().map(|p| p.label.clone()).collect();
    let problem_ids: Vec<i32> = problems.iter().map(|p| p.problem_id).collect();

    // Fetch participants (during before/during phase, only fetch the requesting user
    // unless they have contest:manage so organizers can supervise live scoring).
    let phase = info.phase.stage();
    let can_view_all = req.is_staff();
    let restriction =
        standings_restriction(phase, can_view_all, config.public_standings, req.user_id());
    let restricted_user_id = match restriction {
        StandingsRestriction::Unrestricted => None,
        StandingsRestriction::RestrictedTo(uid) => Some(uid),
        // A shared read names no viewer: a signed-in viewer's own row
        // needs their own request.
        StandingsRestriction::RestrictedAnonymous if req.is_signed_in() => {
            return Ok(Standings::PerViewer);
        }
        StandingsRestriction::RestrictedAnonymous => {
            return Ok(Standings::Hidden(HiddenBoard {
                phase,
                live: contest::results_may_change(host, contest_id, info.phase)?,
                penalty_minutes: config.penalty_minutes,
                problem_labels,
                problems,
            }));
        }
    };

    let BoardFreeze {
        revealed,
        time,
        freeze_minutes,
        freeze_duration,
        view: fview,
    } = board_freeze(host, contest_id, phase, can_view_all, &config)?;
    let freeze_start_ms = fview.freeze_start_ms;
    let frozen = fview.frozen;
    let participants = load_participants(host, contest_id, restricted_user_id)?;
    // One read of the contest's clock places every submission on it.
    let time = match time {
        Some(time) => time,
        None => contest::clock(host, contest_id)?,
    };
    let standings_submissions =
        load_submissions(host, contest_id, restricted_user_id, None, &time.clock)?;
    // Freeze split: rank, solved and penalty come from the submissions made
    // before the freeze only, and every team's frozen-window submissions,
    // the viewer's own too, become pending markers (`counts_as_live`). When
    // not frozen, freeze_start_ms = i64::MAX, so everything is live.
    // Ranks come from the board every viewer shares, and only a board of
    // every team can place a team among the others: a view restricted to the
    // viewer's own row carries no rank.
    // A disqualified team stays on the board, marked and unranked: it holds
    // no rank, no first solve and no place in a problem's counts, so the
    // teams below it move up as if it had not taken part.
    let disqualified: std::collections::HashSet<i32> = participants
        .iter()
        .filter(|p| p.disqualified)
        .map(|p| p.identity.user_id)
        .collect();
    let ranks = restricted_user_id.is_none().then(|| {
        let user_ids: Vec<i32> = participants
            .iter()
            .filter(|p| !p.disqualified)
            .map(|p| p.identity.user_id)
            .collect();
        shared_board_ranks(
            &standings_submissions,
            &user_ids,
            freeze_start_ms,
            config.count_compile_error,
            config.penalty_minutes,
        )
    });
    let (pre_freeze, during_freeze): (Vec<StandingsSubmission>, Vec<StandingsSubmission>) =
        standings_submissions
            .into_iter()
            .partition(|s| counts_as_live(s, freeze_start_ms));
    let all_states = compute_problem_states(&pre_freeze, config.count_compile_error);
    let pending_map = compute_pending(&pre_freeze, &during_freeze, &all_states);
    // A late starter can still beat a solve their own clock has not reached,
    // so a first solve stands only once every contestant's clock passed it.
    let ranked_pre_freeze: Vec<StandingsSubmission> = pre_freeze
        .iter()
        .filter(|s| !disqualified.contains(&s.user_id))
        .cloned()
        .collect();
    let first_solvers = compute_first_solvers(
        &ranked_pre_freeze,
        freeze_start_ms,
        time.settled_elapsed_ms(),
        config.count_compile_error,
        restricted_user_id.is_some(),
    );

    // First solves: an empty map in the restricted view, so no balloons.
    let mut entries: Vec<StandingsEntry> = Vec::new();
    for participant in &participants {
        let mut problem_cells = HashMap::new();
        let mut states = Vec::new();
        for (label, &pid) in problem_labels.iter().zip(&problem_ids) {
            let key = (participant.identity.user_id, pid);
            let state: ProblemState = all_states.get(&key).cloned().unwrap_or_default();
            if let Some(cell) = problem_cell(
                &state,
                pending_map.get(&key).copied(),
                first_solvers.get(&pid) == Some(&participant.identity.user_id),
                config.penalty_minutes,
            ) {
                problem_cells.insert(label.clone(), cell);
            }
            states.push(state);
        }
        let score = Score::from_states(&states, config.penalty_minutes);

        entries.push(StandingsEntry {
            rank: ranks
                .as_ref()
                .and_then(|ranks| ranks.get(&participant.identity.user_id).copied()),
            user_id: participant.identity.user_id,
            username: participant.identity.username.clone(),
            display_name: participant.identity.display_label().to_owned(),
            members: participant.members.clone(),
            organization: participant.organization.clone(),
            short_name: participant.short_name.clone(),
            logo_hash: participant.logo_hash.clone(),
            photo_hash: participant.photo_hash.clone(),
            solved: score.solved,
            penalty: score.penalty,
            problems: problem_cells,
            disqualified: participant.disqualified,
            disqualified_reason: participant
                .disqualified_reason
                .clone()
                .filter(|_| participant.disqualified && can_view_all),
        });
    }

    // Each problem's solved and attempted teams, counted from the cells
    // this board shows (frozen ones included as the rows show them), over
    // the whole board whatever page or search a viewer reads. Only a board
    // of every team has them.
    let problem_stats = restricted_user_id.is_none().then(|| {
        problem_stats(
            &problem_labels,
            entries
                .iter()
                .filter(|e| !e.disqualified)
                .map(|e| &e.problems),
        )
    });

    // Board order: rank, then username; disqualified teams last, by their
    // results.
    entries.sort_by(|a, b| {
        a.disqualified
            .cmp(&b.disqualified)
            .then_with(|| a.rank.cmp(&b.rank))
            .then_with(|| b.solved.cmp(&a.solved))
            .then_with(|| a.penalty.cmp(&b.penalty))
            .then_with(|| a.username.cmp(&b.username))
    });

    Ok(Standings::Board(Board {
        phase,
        live: (frozen && !revealed) || contest::results_may_change(host, contest_id, info.phase)?,
        frozen,
        revealed,
        can_reveal: fview.can_reveal,
        contestants_frozen_since_ms: fview
            .live_over_freeze
            .then(|| time.wall_ms(freeze_window_start_ms(freeze_minutes, freeze_duration))),
        holds_from_ms: (freeze_minutes > 0 && !revealed)
            .then(|| freeze_window_start_ms(freeze_minutes, freeze_duration)),
        penalty_minutes: config.penalty_minutes,
        count_compile_error: config.count_compile_error,
        problem_labels,
        problems,
        full_board: restricted_user_id.is_none(),
        problem_stats,
        tries_shown: restricted_user_id.is_none()
            && tries_shown(
                can_view_all,
                info.participant,
                publishes_results(host, info)?,
            ),
        entries,
    }))
}

/// Whether the contest publishes its results now (`public_results` while it
/// is active), as the host decides who may read a spectator route. A caller
/// with a broadcast key reads the contest as if it did: the organizers issued
/// the key to put these results on air.
#[cfg(target_arch = "wasm32")]
fn publishes_results(host: &Host, info: &RouteContest) -> Result<bool, ApiError> {
    if info.broadcast.is_some() {
        return Ok(true);
    }
    if !info.phase.is_active() {
        return Ok(false);
    }
    #[derive(Deserialize)]
    struct Row {
        public_results: bool,
    }
    let mut p = Params::new();
    let sql = format!(
        "SELECT public_results FROM contest WHERE id = {}",
        p.bind(info.id)
    );
    let rows: Vec<Row> = host.db.query_with_args(&sql, &p.into_args())?;
    Ok(rows.first().is_some_and(|row| row.public_results))
}

// -- API: GET /contests/{contest_id}/attempts/{user_id}/{label} ----------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_attempts(input: String) -> FnResult<String> {
    run_api_handler(&input, handle_attempts)
}

/// Every try one team made on one problem, for a viewer who may open a
/// cell's tries (`tries_shown`): what the board this viewer reads shows of
/// each, so a frozen board's list shows a try made in the freeze as pending,
/// as its cell shows "?". Staff also get each try's submission to open.
#[cfg(target_arch = "wasm32")]
fn handle_attempts(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    let info = req.contest()?;
    let contest_id = info.id;
    let phase = info.phase.stage();
    let can_view_all = req.is_staff();
    let config = ContestConfig::load(host, contest_id)?;
    let unrestricted = matches!(
        standings_restriction(phase, can_view_all, config.public_standings, req.user_id()),
        StandingsRestriction::Unrestricted
    );
    if !unrestricted
        || !tries_shown(
            can_view_all,
            info.participant,
            publishes_results(host, info)?,
        )
    {
        return Err(PluginHttpResponse::refuse(
            403,
            crate::refusal::Refusal::TriesHidden,
            "A cell's tries are shown to organizers and on the public ranklist",
        )
        .into());
    }
    let user_id: i32 = req.param("user_id")?;
    let label = req.params.get("label").cloned().unwrap_or_default();
    let not_on_board = || {
        ApiError::from(PluginHttpResponse::refuse(
            404,
            crate::refusal::Refusal::NotOnBoard,
            "No such team or problem on this board",
        ))
    };
    let problem = contest::problems(host, contest_id)?
        .into_iter()
        .find(|p| p.label == label)
        .ok_or_else(not_on_board)?;
    let team = load_participants(host, contest_id, Some(user_id))?
        .into_iter()
        .next()
        .ok_or_else(not_on_board)?;

    let BoardFreeze {
        time, view: fview, ..
    } = board_freeze(host, contest_id, phase, can_view_all, &config)?;
    let time = match time {
        Some(time) => time,
        None => contest::clock(host, contest_id)?,
    };
    let submissions = load_submissions(
        host,
        contest_id,
        Some(user_id),
        Some(problem.problem_id),
        &time.clock,
    )?;
    let attempts: Vec<serde_json::Value> = cell_attempts(
        &submissions,
        fview.freeze_start_ms,
        config.count_compile_error,
    )
    .into_iter()
    .map(|attempt| {
        let mut value = serde_json::to_value(&attempt)?;
        // A submission's page is staff's to open; the list names it for them only.
        if !can_view_all && let Some(object) = value.as_object_mut() {
            object.remove("submission_id");
        }
        Ok(value)
    })
    .collect::<Result<_, serde_json::Error>>()?;

    Ok(PluginHttpResponse {
        status: 200,
        body: Some(serde_json::json!({
            "user_id": team.identity.user_id,
            "username": team.identity.username,
            "display_name": team.identity.display_label(),
            "members": team.members,
            "label": label,
            "frozen": fview.frozen,
            "penalty_minutes": config.penalty_minutes,
            "attempts": attempts,
        })),
        per_viewer: false,
    })
}
