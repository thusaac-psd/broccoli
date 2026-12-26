use broccoli_server_sdk::types::{SubmissionLifecycle, UserIdentity, Verdict};
use codelink_qualifier::config::ContestConfig;
use codelink_qualifier::standings::*;

fn ac(id: i32, user: i32, problem: i32) -> Submission {
    Submission {
        submission_id: id,
        user_id: user,
        problem_id: problem,
        submitted_at_us: i64::from(id) * 1_000_000,
        accepted: true,
        pending: false,
        system_error: false,
    }
}

fn pending(id: i32, user: i32, problem: i32) -> Submission {
    Submission {
        accepted: false,
        pending: true,
        ..ac(id, user, problem)
    }
}

fn board(submissions: Vec<Submission>) -> Standings {
    board_with_config(submissions, &legacy_config())
}

/// The config of a contest that stores none: the schema's defaults.
fn default_config() -> ContestConfig {
    ContestConfig::load(&broccoli_server_sdk::Host::mock(), 1).unwrap()
}

fn legacy_config() -> ContestConfig {
    ContestConfig {
        expected_problem_count: 16,
        solves_to_qualify: 2,
        ..default_config()
    }
}

fn board_with_config(submissions: Vec<Submission>, config: &ContestConfig) -> Standings {
    board_with_points(submissions, config, &[1; 16])
}

fn weighted_board(submissions: Vec<Submission>) -> Standings {
    board_with_points(
        submissions,
        &default_config(),
        &[vec![1; 16], vec![2; 4]].concat(),
    )
}

fn participant(user_id: i32, username: &str) -> Participant {
    Participant {
        who: UserIdentity {
            user_id,
            username: username.into(),
            display_name: None,
        },
        disqualified: false,
        disqualified_reason: None,
    }
}

fn board_with_points(
    submissions: Vec<Submission>,
    config: &ContestConfig,
    points: &[usize],
) -> Standings {
    calculate(
        (1..=20)
            .map(|user_id| participant(user_id, &format!("user{user_id}")))
            .collect(),
        points
            .iter()
            .enumerate()
            .map(|(index, &points)| Problem {
                problem_id: index as i32 + 1,
                label: None,
                points,
            })
            .collect(),
        submissions,
        config,
    )
    .unwrap()
}

fn row(board: &Standings, user_id: i32) -> &Standing {
    board.rows.iter().find(|r| r.user_id == user_id).unwrap()
}

#[test]
fn only_first_two_distinct_contestants_receive_credit() {
    let result = board(vec![ac(1, 1, 1), ac(2, 1, 1), ac(3, 2, 1), ac(4, 3, 1)]);
    assert_eq!(row(&result, 1).credited, 1);
    assert_eq!(row(&result, 1).accepted, 1);
    assert_eq!(row(&result, 2).credited, 1);
    assert_eq!(row(&result, 3).credited, 0);
    assert_eq!(row(&result, 3).problems[&1].status, CreditStatus::SlotsFull);
    assert_eq!(result.problems[0].remaining, 0);
    assert_eq!(result.problems[0].awards[1].user_id, 2);
}

#[test]
fn qualification_requires_two_credited_distinct_problems() {
    let result = board(vec![ac(1, 1, 1), ac(2, 2, 1), ac(3, 3, 1), ac(4, 3, 2)]);
    let contestant = row(&result, 3);
    assert_eq!(contestant.accepted, 2);
    assert_eq!(contestant.credited, 1);
    assert_eq!(contestant.qualification_verdict, None);
    assert_eq!(contestant.qualified_at_seconds, None);
}

#[test]
fn qualified_contestants_keep_their_original_slots_but_take_no_more() {
    let result = board(vec![
        ac(1, 1, 1),
        ac(2, 1, 2),
        ac(3, 1, 3),
        ac(4, 1, 4),
        ac(5, 2, 3),
        ac(6, 3, 3),
        ac(7, 4, 3),
        ac(8, 2, 1),
        ac(9, 3, 1),
    ]);
    let first = row(&result, 1);
    assert_eq!(
        first.qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
    assert_eq!(first.credited, 2);
    assert_eq!(first.qualified_at_seconds, Some(2));
    assert_eq!(first.accepted, 4);
    assert_eq!(first.problems[&3].status, CreditStatus::AfterQualification);
    assert_eq!(
        result.problems[2]
            .awards
            .iter()
            .map(|a| a.user_id)
            .collect::<Vec<_>>(),
        [2, 3]
    );
    assert_eq!(result.problems[3].remaining, 2);
    assert_eq!(row(&result, 4).problems[&3].status, CreditStatus::SlotsFull);
    assert_eq!(row(&result, 3).problems[&1].status, CreditStatus::SlotsFull);
    assert_eq!(
        row(&result, 2).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
}

#[test]
fn submission_time_and_id_determine_order_regardless_of_judge_delivery() {
    let mut first = ac(10, 1, 1);
    first.submitted_at_us = 1_000_002;
    let mut second = ac(9, 2, 1);
    second.submitted_at_us = 1_000_003;
    let mut third = ac(11, 3, 1);
    third.submitted_at_us = second.submitted_at_us;
    let result = board(vec![third, second, first]);
    assert_eq!(
        result.problems[0]
            .awards
            .iter()
            .map(|a| a.user_id)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(row(&result, 3).credited, 0);
}

#[test]
fn failures_and_outside_participants_or_problems_do_not_take_slots() {
    let mut failure = ac(1, 1, 1);
    failure.accepted = false;
    let result = board(vec![
        failure,
        ac(2, 99, 1),
        ac(3, 2, 99),
        ac(4, 2, 1),
        ac(5, 1, 1),
    ]);
    assert_eq!(
        result.problems[0]
            .awards
            .iter()
            .map(|a| a.user_id)
            .collect::<Vec<_>>(),
        [2, 1]
    );
    assert_eq!(row(&result, 2).credited, 1);
}

#[test]
fn earlier_pending_submission_requires_a_verdict_before_counting_qualification() {
    let mut pending = ac(1, 1, 1);
    pending.accepted = false;
    pending.pending = true;
    let submissions = vec![pending, ac(2, 2, 1), ac(3, 3, 1), ac(4, 3, 2)];
    let waiting = board(submissions.clone());
    assert_eq!(
        row(&waiting, 3).qualification_verdict,
        Some(QualificationVerdict::Pending)
    );
    assert_eq!(row(&waiting, 3).credited, 2);
    assert_eq!(row(&waiting, 3).qualified_at_seconds, None);
    assert_eq!(waiting.qualified_count, 0);
    assert_eq!(waiting.pending_submissions, 1);

    let mut resolved = submissions;
    resolved[0].pending = false;
    let failed = board(resolved.clone());
    assert_eq!(
        row(&failed, 3).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
    assert_eq!(failed.pending_submissions, 0);
    assert_eq!(failed.qualified_count, 1);
    assert_eq!(row(&failed, 3).qualified_at_seconds, Some(4));

    resolved[0].accepted = true;
    let accepted = board(resolved);
    assert_eq!(row(&accepted, 3).qualification_verdict, None);
    assert_eq!(row(&accepted, 3).credited, 1);
    assert_eq!(accepted.qualified_count, 0);
}

#[test]
fn own_pending_second_problem_waits_for_a_verdict_without_claiming_qualification() {
    let submissions = vec![ac(1, 1, 1), pending(2, 1, 2)];
    let waiting = board(submissions.clone());
    assert_eq!(
        row(&waiting, 1).qualification_verdict,
        Some(QualificationVerdict::Pending)
    );
    assert_eq!(row(&waiting, 1).credited, 1);
    assert_eq!(row(&waiting, 1).qualified_at_seconds, None);
    assert_eq!(waiting.qualified_count, 0);

    let mut resolved = submissions;
    resolved[1].pending = false;
    let failed = board(resolved.clone());
    assert_eq!(row(&failed, 1).qualification_verdict, None);
    assert_eq!(row(&failed, 1).qualified_at_seconds, None);

    resolved[1].accepted = true;
    let accepted = board(resolved);
    assert_eq!(
        row(&accepted, 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
    assert_eq!(row(&accepted, 1).qualified_at_seconds, Some(2));
    assert_eq!(accepted.qualified_count, 1);
}

#[test]
fn insufficient_distinct_possible_credits_do_not_receive_a_verdict() {
    let result = board(vec![
        pending(1, 1, 1),
        pending(2, 1, 1),
        ac(3, 2, 2),
        ac(4, 3, 2),
        ac(5, 4, 3),
        pending(6, 4, 2),
    ]);
    assert_eq!(result.qualified_count, 0);
    // Repeating a pending problem cannot meet the two-problem threshold.
    assert_eq!(row(&result, 1).qualification_verdict, None);
    // Pending work on a certainly full problem cannot supply a second credit.
    assert_eq!(row(&result, 4).qualification_verdict, None);
    // An unrelated pending submission does not give inactive contestants a verdict.
    assert_eq!(row(&result, 5).qualification_verdict, None);
}

#[test]
fn later_pending_or_accepted_submissions_do_not_change_confirmed_qualification() {
    let mut later = ac(3, 2, 1);
    later.accepted = false;
    later.pending = true;
    let first = board(vec![ac(1, 1, 1), ac(2, 1, 2), later]);
    assert_eq!(
        row(&first, 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
    let after = board(vec![ac(1, 1, 1), ac(2, 1, 2), ac(3, 2, 1), ac(4, 1, 3)]);
    assert_eq!(first.rows[0].user_id, after.rows[0].user_id);
    assert_eq!(
        first.rows[0].qualified_at_seconds,
        after.rows[0].qualified_at_seconds
    );
    assert_eq!(after.problems[2].remaining, 2);
}

#[test]
fn replay_does_not_keep_obsolete_credits_after_an_applied_rejudge() {
    let mut submissions = vec![ac(1, 1, 1), ac(2, 1, 2), ac(3, 1, 3), ac(4, 2, 3)];
    assert_eq!(
        row(&board(submissions.clone()), 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
    submissions[0].accepted = false;
    let result = board(submissions);
    assert_eq!(result.problems[0].remaining, 2);
    assert_eq!(row(&result, 1).problems[&3].slot, Some(1));
    assert_eq!(row(&result, 2).problems[&3].slot, Some(2));
    assert_eq!(row(&result, 1).qualified_at_seconds, Some(3));
}

#[test]
fn sixteen_problems_provide_at_most_sixteen_qualifiers() {
    let mut submissions = Vec::new();
    for problem in 1..=16 {
        for user in 1..=20 {
            submissions.push(ac(submissions.len() as i32 + 1, user, problem));
        }
    }
    let result = board(submissions);
    assert_eq!(result.qualified_count, 16);
    assert_eq!(result.rows.iter().map(|r| r.credited).sum::<usize>(), 32);
    assert!(result.rows.iter().all(|r| r.credited <= 2));
    assert!(result.problems.iter().all(|p| p.awards.len() == 2));
    assert_eq!(result.problems[15].label, "P");
}

#[test]
fn problem_ids_keep_duplicate_labels_independent_and_empty_contest_is_valid() {
    let result = calculate(
        vec![participant(1, "one")],
        vec![
            Problem {
                problem_id: 1,
                label: Some("same".into()),
                points: 1,
            },
            Problem {
                problem_id: 2,
                label: Some("same".into()),
                points: 1,
            },
        ],
        vec![ac(1, 1, 1), ac(2, 1, 2)],
        &legacy_config(),
    )
    .unwrap();
    assert_eq!(
        result.rows[0].qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
    assert_eq!(result.rows[0].problems.len(), 2);
    let empty = calculate(vec![], vec![], vec![], &default_config()).unwrap();
    assert_eq!(empty.qualified_count, 0);
    assert!(empty.rows.is_empty());
}

#[test]
fn custom_slots_and_qualification_threshold_control_allocation() {
    let config = ContestConfig {
        expected_problem_count: 0,
        slots_per_problem: 3,
        solves_to_qualify: 3,
        scoreboard_refresh_seconds: 12,
        ..default_config()
    };
    let submissions = vec![
        ac(1, 1, 1),
        ac(2, 2, 1),
        ac(3, 3, 1),
        ac(4, 4, 1),
        ac(5, 1, 2),
    ];
    let before = board_with_config(submissions.clone(), &config);
    assert_eq!(row(&before, 3).credited, 1);
    assert_eq!(row(&before, 4).credited, 0);
    assert_eq!(row(&before, 1).qualification_verdict, None);

    let after = board_with_config(
        [submissions, vec![ac(6, 1, 3), ac(7, 1, 4), ac(8, 4, 4)]].concat(),
        &config,
    );
    assert_eq!(
        row(&after, 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
    assert_eq!(row(&after, 1).credited, 3);
    assert_eq!(row(&after, 1).qualified_at_seconds, Some(6));
    assert_eq!(
        row(&after, 1).problems[&4].status,
        CreditStatus::AfterQualification
    );
    assert_eq!(after.problems[3].awards[0].user_id, 4);
    assert_eq!(after.problems[3].remaining, 2);
    assert_eq!(after.problem_count, 16);
    assert_eq!(after.config, config);
}

#[test]
fn one_slot_and_one_credit_qualifies_immediately_without_taking_later_slots() {
    let config = ContestConfig {
        slots_per_problem: 1,
        solves_to_qualify: 1,
        ..default_config()
    };
    let result = board_with_config(
        vec![ac(1, 1, 1), ac(2, 2, 1), ac(3, 1, 2), ac(4, 2, 2)],
        &config,
    );
    assert_eq!(result.qualified_count, 2);
    assert_eq!(row(&result, 1).qualified_at_seconds, Some(1));
    assert_eq!(row(&result, 2).qualified_at_seconds, Some(4));
    assert_eq!(result.problems[1].awards[0].user_id, 2);
}

#[test]
fn pending_on_a_full_problem_does_not_delay_unrelated_qualification() {
    let result = board(vec![
        ac(1, 1, 1),
        ac(2, 2, 1),
        pending(3, 3, 1),
        ac(4, 1, 2),
    ]);
    assert_eq!(result.pending_submissions, 1);
    assert_eq!(
        row(&result, 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
}

#[test]
fn pending_on_an_unrelated_problem_does_not_delay_qualification() {
    let result = board(vec![pending(1, 3, 3), ac(2, 1, 1), ac(3, 1, 2)]);
    assert_eq!(result.pending_submissions, 1);
    assert_eq!(
        row(&result, 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
}

#[test]
fn duplicate_pending_submission_cannot_take_another_slot() {
    let result = board(vec![ac(1, 1, 1), pending(2, 1, 1), ac(3, 1, 2)]);
    assert_eq!(result.pending_submissions, 1);
    assert_eq!(result.problems[0].remaining, 1);
    assert_eq!(
        row(&result, 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
}

#[test]
fn pending_from_a_confirmed_qualifier_does_not_block_other_contestants() {
    let result = board(vec![
        ac(1, 1, 1),
        ac(2, 1, 2),
        pending(3, 1, 3),
        ac(4, 2, 3),
        ac(5, 2, 4),
    ]);
    assert_eq!(result.qualified_count, 2);
    assert_eq!(result.pending_submissions, 1);
}

#[test]
fn pending_rival_does_not_block_a_slot_that_is_available_in_every_outcome() {
    let result = board(vec![pending(1, 2, 1), ac(2, 1, 1), ac(3, 1, 2)]);
    assert_eq!(
        row(&result, 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
}

#[test]
fn own_pending_solve_does_not_block_guaranteed_qualification() {
    let result = board(vec![pending(1, 1, 3), ac(2, 1, 1), ac(3, 1, 2)]);
    assert_eq!(
        row(&result, 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
}

#[test]
fn repeated_pending_attempts_reserve_only_one_possible_place_per_contestant() {
    let result = board(vec![
        pending(1, 2, 1),
        pending(2, 2, 1),
        ac(3, 1, 1),
        ac(4, 1, 2),
    ]);
    assert_eq!(result.pending_submissions, 2);
    assert_eq!(
        row(&result, 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
}

#[test]
fn additional_known_solves_can_guarantee_eligibility_despite_a_disputed_slot() {
    let mut submissions = vec![pending(1, 2, 1), pending(2, 3, 1), ac(3, 1, 1), ac(4, 1, 2)];
    assert_ne!(
        row(&board(submissions.clone()), 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
    submissions.push(ac(5, 1, 3));
    assert_eq!(
        row(&board(submissions), 1).qualification_verdict,
        Some(QualificationVerdict::Qualified)
    );
}

#[test]
fn uncertainty_propagates_through_another_contestants_qualification() {
    let submissions = vec![
        pending(1, 1, 1),
        ac(2, 2, 1),
        ac(3, 3, 1),
        ac(4, 3, 2),
        ac(5, 3, 3),
        ac(6, 4, 3),
        ac(7, 5, 3),
        ac(8, 5, 4),
    ];
    let waiting = board(submissions.clone());
    assert_eq!(
        row(&waiting, 5).qualification_verdict,
        Some(QualificationVerdict::Pending)
    );
    assert_eq!(row(&waiting, 5).credited, 2);
    assert_eq!(row(&waiting, 5).qualified_at_seconds, None);

    let mut resolved = submissions;
    resolved[0].pending = false;
    resolved[0].accepted = true;
    let final_board = board(resolved);
    assert_eq!(
        row(&final_board, 3).problems[&3].status,
        CreditStatus::Credited
    );
    assert_eq!(row(&final_board, 5).qualification_verdict, None);
}

#[test]
fn confirmation_is_sound_for_every_pending_outcome_in_generated_small_histories() {
    // Enumerate every AC/failure resolution of each generated pending set. This
    // checks the guarantee against completed scoreboards, including interactions
    // across problems and qualification thresholds, without duplicating replay.
    let mut seed = 0x5eed_u64;
    for history in 0..1024 {
        let config = ContestConfig {
            slots_per_problem: 1 + history % 3,
            solves_to_qualify: 1 + (history / 3) % 3,
            ..default_config()
        };
        let mut submissions = Vec::new();
        let mut pending_indices = Vec::new();
        let points: Vec<_> = (0..16)
            .map(|problem| 1 + ((history / 9) >> (problem % 4)) % 2)
            .collect();
        for id in 1..=12 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let user = 1 + ((seed >> 32) % 4) as i32;
            let problem = 1 + ((seed >> 40) % 4) as i32;
            let outcome = (seed >> 48) % 4;
            let mut submission = ac(id, user, problem);
            if outcome == 0 && pending_indices.len() < 4 {
                submission.accepted = false;
                submission.pending = true;
                pending_indices.push(submissions.len());
            } else if outcome == 1 {
                submission.accepted = false;
            }
            submissions.push(submission);
        }
        let initial = board_with_points(submissions.clone(), &config, &points);
        for mask in 0..(1 << pending_indices.len()) {
            let mut resolved = submissions.clone();
            for (bit, &index) in pending_indices.iter().enumerate() {
                resolved[index].pending = false;
                resolved[index].accepted = mask & (1 << bit) != 0;
            }
            let final_board = board_with_points(resolved, &config, &points);
            assert!(final_board.rows.iter().all(|r| {
                r.qualification_verdict != Some(QualificationVerdict::Pending)
                    && (r.qualification_verdict == Some(QualificationVerdict::Qualified))
                        == (r.score >= config.solves_to_qualify)
            }));
            for contestant in initial
                .rows
                .iter()
                .filter(|r| r.qualification_verdict.is_none())
            {
                assert_ne!(
                    row(&final_board, contestant.user_id).qualification_verdict,
                    Some(QualificationVerdict::Qualified),
                    "history {history}, mask {mask}, user {} should have awaited judging",
                    contestant.user_id
                );
            }
            for contestant in initial
                .rows
                .iter()
                .filter(|r| r.qualification_verdict == Some(QualificationVerdict::Qualified))
            {
                assert!(
                    row(&final_board, contestant.user_id).qualification_verdict
                        == Some(QualificationVerdict::Qualified),
                    "history {history}, mask {mask}, user {} was incorrectly confirmed",
                    contestant.user_id
                );
            }
            assert!(
                final_board
                    .problems
                    .iter()
                    .all(|p| p.awards.len() <= config.slots_per_problem)
            );
            assert!(
                final_board
                    .rows
                    .iter()
                    .all(|r| r.score <= config.solves_to_qualify + 1)
            );
            assert_eq!(
                final_board.rows.iter().map(|r| r.score).sum::<usize>(),
                final_board
                    .problems
                    .iter()
                    .map(|p| p.points * p.awards.len())
                    .sum::<usize>()
            );
        }
    }
}

#[test]
fn weighted_standings_order_by_points_then_last_scoring_submission() {
    let result = weighted_board(vec![
        ac(1, 1, 17),
        ac(2, 1, 18),
        ac(3, 2, 1),
        ac(4, 2, 2),
        ac(5, 2, 3),
        ac(6, 3, 19),
        ac(7, 4, 4),
        ac(8, 4, 5),
    ]);
    assert_eq!(
        result
            .rows
            .iter()
            .take(4)
            .map(|r| (r.user_id, r.score))
            .collect::<Vec<_>>(),
        vec![(1, 4), (2, 3), (3, 2), (4, 2)]
    );
    assert_eq!(row(&result, 3).credited, 1);
    assert_eq!(row(&result, 4).credited, 2);
}

#[test]
fn mixed_problem_values_qualify_by_points_instead_of_problem_count() {
    let result = weighted_board(vec![
        ac(1, 1, 1),
        ac(2, 1, 17),
        ac(3, 1, 2),
        ac(4, 2, 2),
        ac(5, 2, 3),
        ac(6, 2, 4),
        ac(7, 3, 18),
        ac(8, 4, 5),
        ac(9, 4, 6),
    ]);
    assert_eq!(result.qualified_count, 2);
    for user in [1, 2] {
        assert_eq!(row(&result, user).score, 3);
        assert_eq!(
            row(&result, user).qualification_verdict,
            Some(QualificationVerdict::Qualified)
        );
    }
    assert_eq!(row(&result, 1).credited, 2);
    assert_eq!(row(&result, 2).credited, 3);
    assert_eq!(row(&result, 1).qualified_at_seconds, Some(2));
    assert_eq!(
        row(&result, 1).problems[&2].status,
        CreditStatus::AfterQualification
    );
    assert_eq!(result.problems[1].awards[0].user_id, 2);
    for user in [3, 4] {
        assert_eq!(row(&result, user).score, 2);
        assert_eq!(row(&result, user).qualification_verdict, None);
    }
}

#[test]
fn both_two_plus_two_and_one_plus_one_plus_two_keep_all_four_points() {
    let result = weighted_board(vec![
        ac(1, 1, 17),
        ac(2, 1, 18),
        ac(3, 2, 1),
        ac(4, 2, 2),
        ac(5, 2, 19),
        ac(6, 1, 3),
        ac(7, 2, 20),
        ac(8, 3, 3),
        ac(9, 3, 20),
    ]);
    for (user, time) in [(1, 2), (2, 5)] {
        assert_eq!(row(&result, user).score, 4);
        assert_eq!(row(&result, user).qualified_at_seconds, Some(time));
    }
    assert_eq!(
        row(&result, 1).problems[&3].status,
        CreditStatus::AfterQualification
    );
    assert_eq!(
        row(&result, 2).problems[&20].status,
        CreditStatus::AfterQualification
    );
    assert_eq!(row(&result, 3).score, 3);
    assert_eq!(result.problems[19].awards[0].user_id, 3);
    assert_eq!(result.qualified_count, 3);
}

#[test]
fn reserves_are_selected_by_score_then_last_scoring_submission() {
    let mut result = weighted_board(vec![
        ac(1, 2, 2),
        ac(2, 4, 4),
        ac(3, 1, 1),
        ac(4, 1, 17),
        ac(10, 3, 18),
        ac(20, 2, 3),
    ]);
    result.config.advancement_slots = 3;
    assert!(result.advancement(false).is_none());
    assert_eq!(
        result.advancement(true).unwrap(),
        Advancement {
            direct_user_ids: vec![1],
            reserve_user_ids: vec![3, 2],
            unfilled_slots: 0,
            over_capacity: 0,
        }
    );
    // Selection never changes the scoring snapshot or turns reserves into
    // direct qualifiers; the next replay can still credit their later solves.
    assert_eq!(row(&result, 3).qualification_verdict, None);
    assert_eq!(result.qualified_count, 1);
}

#[test]
fn reserve_ties_use_microseconds_then_id_and_ignore_non_scoring_submissions() {
    let mut earlier = ac(100, 1, 17);
    earlier.submitted_at_us = 1_000_001;
    let mut later = ac(2, 2, 17);
    later.submitted_at_us = 1_000_002;
    let mut tied = ac(1, 3, 18);
    tied.submitted_at_us = later.submitted_at_us;
    let mut result = weighted_board(vec![later, tied, earlier, ac(101, 1, 17), ac(102, 3, 17)]);
    result.config.advancement_slots = 2;
    assert_eq!(
        row(&result, 3).problems[&17].status,
        CreditStatus::SlotsFull
    );
    assert_eq!(
        result.advancement(true).unwrap().reserve_user_ids,
        vec![1, 3]
    );
}

#[test]
fn all_forty_slots_can_require_one_point_reserves_to_fill_sixteen_places() {
    let mut submissions = Vec::new();
    for (problem, users) in [(17, [1, 2]), (18, [2, 3]), (19, [3, 4]), (20, [4, 1])] {
        for user in users {
            submissions.push(ac(submissions.len() as i32 + 1, user, problem));
        }
    }
    let one_point_users: Vec<_> = (5..=14).cycle().take(30).chain([15, 16]).collect();
    for (index, users) in one_point_users.as_chunks::<2>().0.iter().enumerate() {
        for &user in users {
            submissions.push(ac(submissions.len() as i32 + 1, user, index as i32 + 1));
        }
    }
    let result = weighted_board(submissions);
    assert_eq!(result.qualified_count, 14);
    assert_eq!(result.rows.iter().map(|r| r.score).sum::<usize>(), 48);
    assert!(result.problems.iter().all(|p| p.awards.len() == 2));
    assert_eq!(
        result.advancement(true).unwrap(),
        Advancement {
            direct_user_ids: (1..=14).collect(),
            reserve_user_ids: vec![15, 16],
            unfilled_slots: 0,
            over_capacity: 0,
        }
    );
}

#[test]
fn unfinished_judging_blocks_reserve_selection_until_replayed() {
    let submissions = vec![pending(1, 1, 17), ac(2, 2, 17), ac(3, 3, 17)];
    let waiting = weighted_board(submissions.clone());
    assert!(waiting.advancement(true).is_none());

    for accepted in [false, true] {
        let mut resolved = submissions.clone();
        resolved[0].pending = false;
        resolved[0].accepted = accepted;
        let result = weighted_board(resolved);
        assert_eq!(
            result.advancement(true).unwrap().reserve_user_ids,
            if accepted { vec![1, 2] } else { vec![2, 3] }
        );
    }
}

#[test]
fn insufficient_scorers_leave_places_for_organizers_instead_of_selecting_zero_scores() {
    let result = weighted_board(vec![ac(1, 1, 17), ac(2, 2, 1)]);
    assert_eq!(
        result.advancement(true).unwrap(),
        Advancement {
            direct_user_ids: vec![],
            reserve_user_ids: vec![1, 2],
            unfilled_slots: 14,
            over_capacity: 0,
        }
    );
}

#[test]
fn more_direct_qualifiers_than_places_is_reported_without_excluding_one() {
    let mut result = weighted_board(vec![ac(1, 1, 17), ac(2, 1, 1), ac(3, 2, 18), ac(4, 2, 2)]);
    result.config.advancement_slots = 1;
    assert_eq!(
        result.advancement(true).unwrap(),
        Advancement {
            direct_user_ids: vec![1, 2],
            reserve_user_ids: vec![],
            unfilled_slots: 0,
            over_capacity: 1,
        }
    );
}

fn projected(status: SubmissionLifecycle, verdict: Option<Verdict>) -> Submission {
    let clock = broccoli_server_sdk::types::ContestClock::new(0, 60_000, vec![]);
    SubmissionRow {
        submission_id: 1,
        user_id: 1,
        problem_id: 1,
        created_ms: 0,
        participant_time: Default::default(),
        status,
        verdict,
    }
    .on_clock(&clock)
    .expect("a submission at the start is on the clock")
}

/// A submission is pending exactly while the host's projection of it is not
/// terminal. A system error the host may still retry keeps showing the
/// attempt in flight, so it is pending even though its judgement finished.
#[test]
fn a_submission_is_pending_until_the_host_shows_a_terminal_status() {
    use SubmissionLifecycle::*;
    for status in [Queued, Pending, Compiling, Running] {
        let s = projected(status, None);
        assert!(s.pending && !s.accepted, "{status:?}");
    }
    let accepted = projected(Judged, Some(Verdict::Accepted));
    assert!(accepted.accepted && !accepted.pending);
    for (status, verdict) in [
        (Judged, Some(Verdict::WrongAnswer)),
        (Judged, Some(Verdict::SystemError)),
        (CompilationError, None),
        (SystemError, Some(Verdict::SystemError)),
    ] {
        let s = projected(status, verdict.clone());
        assert!(!s.pending && !s.accepted, "{status:?} {verdict:?}");
        assert_eq!(s.system_error, verdict == Some(Verdict::SystemError));
    }
}

/// A standing system error counts for nothing, but a rejudge may still turn
/// it into an AC that takes a slot, so the board reports it. One to a problem
/// its contestant had already solved can change nothing.
#[test]
fn a_standing_system_error_is_reported_while_it_could_still_take_a_slot() {
    let error = |id, user, problem| Submission {
        accepted: false,
        system_error: true,
        ..ac(id, user, problem)
    };
    let result = board(vec![
        error(1, 1, 1),
        ac(2, 2, 1),
        ac(3, 3, 2),
        error(4, 3, 2),
    ]);
    assert_eq!(result.system_errors, 1);
    assert_eq!(result.pending_submissions, 0);
    assert_eq!(result.rows[0].user_id, 2, "it earns nothing");
    assert_eq!(board(vec![ac(1, 1, 1)]).system_errors, 0);
}

fn ranked(board: &Standings) -> Vec<(i32, usize)> {
    board
        .rows
        .iter()
        .filter_map(|r| Some((r.user_id, r.rank?)))
        .collect()
}

#[test]
fn a_board_is_ranked_by_points_with_a_rank_for_each_row() {
    let result = board(vec![ac(1, 3, 1), ac(2, 3, 2), ac(3, 1, 1)]);
    assert_eq!(&ranked(&result)[..3], [(3, 1), (1, 2), (2, 3)]);
    assert_eq!(result.rows.last().unwrap().rank, Some(20));
}

#[test]
fn the_solved_ranking_counts_every_ac_and_ties_share_a_rank() {
    // User 2's third AC has no slot left and comes after qualification;
    // users 4 and 5 tie with user 1 at one solve less.
    let mut result = board(vec![
        ac(1, 7, 3),
        ac(2, 8, 3),
        ac(3, 2, 1),
        ac(4, 2, 2),
        ac(5, 2, 3),
        ac(6, 1, 1),
        ac(7, 1, 4),
        ac(8, 5, 5),
        ac(9, 5, 6),
        ac(10, 4, 7),
        ac(11, 4, 8),
    ]);
    result.rank_by(Ranking::Accepted);
    let ranks = ranked(&result);
    assert_eq!(ranks[0], (2, 1));
    assert_eq!(&ranks[1..4], [(1, 2), (4, 2), (5, 2)], "ties by user id");
    assert_eq!(&ranks[4..6], [(7, 5), (8, 5)]);
    assert!(ranks[6..].iter().all(|&(_, rank)| rank == 7), "{ranks:?}");

    result.rank_by(Ranking::Points);
    assert_eq!(
        ranked(&result),
        ranked(&board(vec![
            ac(1, 7, 3),
            ac(2, 8, 3),
            ac(3, 2, 1),
            ac(4, 2, 2),
            ac(5, 2, 3),
            ac(6, 1, 1),
            ac(7, 1, 4),
            ac(8, 5, 5),
            ac(9, 5, 6),
            ac(10, 4, 7),
            ac(11, 4, 8),
        ])),
        "points ranking is the official order again"
    );
}

#[test]
fn a_request_names_a_ranking_or_none() {
    assert_eq!(Ranking::named(None), Some(Ranking::Points));
    assert_eq!(Ranking::named(Some("points")), Some(Ranking::Points));
    assert_eq!(Ranking::named(Some("accepted")), Some(Ranking::Accepted));
    assert_eq!(Ranking::named(Some("time")), None);
}

#[test]
fn a_disqualified_contestant_takes_no_slot_no_place_and_holds_nothing_up() {
    let mut cheat = participant(1, "cheat");
    cheat.disqualified = true;
    let problem = |problem_id| Problem {
        problem_id,
        label: None,
        points: 2,
    };
    let config = ContestConfig {
        slots_per_problem: 1,
        solves_to_qualify: 2,
        ..default_config()
    };
    // The cheat solves A first, and has submissions to B still being judged
    // and standing as a system error.
    let error = Submission {
        accepted: false,
        system_error: true,
        ..ac(4, 1, 2)
    };
    let mut result = calculate(
        vec![cheat, participant(2, "honest")],
        vec![problem(1), problem(2)],
        vec![ac(1, 1, 1), ac(2, 2, 1), pending(3, 1, 2), error],
        &config,
    )
    .unwrap();

    assert_eq!(result.problems[0].awards.len(), 1);
    assert_eq!(result.problems[0].awards[0].user_id, 2, "the slot moves on");
    assert_eq!(result.system_errors, 0);
    let advancement = result.advancement(true).expect("nothing holds it up");
    assert_eq!(advancement.direct_user_ids, [2]);
    assert!(advancement.reserve_user_ids.is_empty());
    for ranking in [Ranking::Points, Ranking::Accepted] {
        result.rank_by(ranking);
        assert_eq!(ranked(&result), [(2, 1)], "{ranking:?}");
        let last = result.rows.last().unwrap();
        assert_eq!((last.user_id, last.rank), (1, None), "{ranking:?}");
        assert_eq!(last.problems[&1].status, CreditStatus::Disqualified);
        assert_eq!((last.accepted, last.score), (1, 0));
    }
}
