use std::collections::HashSet;

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;
use broccoli_server_sdk::evaluator::{
    CaseOutcome, ContestJudge, DetachedEval, JudgeProgress, JudgeStep, ScoringCase, without_bodies,
};
use broccoli_server_sdk::types::*;
use serde::{Deserialize, Serialize};

use crate::case_ratios::{self, judged_ratios};
use crate::config::round_score;
use crate::config::{SubtaskDef, SubtaskScoringMethod};
use crate::persist::persist_results;
use crate::score::score_submission_subtask_details;
use crate::subtasks::Counting;
use broccoli_server_sdk::score::total_score;

/// Per-test-case outcome from evaluation, with raw (0..1) scores.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalOutcome {
    pub test_case_id: i32,
    pub verdict: Verdict,
    pub raw_score: f64,
    pub time_used: Option<i32>,
    pub memory_used: Option<i32>,
    pub message: Option<String>,
    pub stdout: Option<String>,
    pub stderr: Option<String>,
}

/// IOI judging policy for the shared detached-evaluate driver.
///
/// IOI scores each case on a normalized 0..1 raw score, weights it by the
/// case's point value when persisting, and short-circuits per subtask via
/// [`SubtaskShortCircuit`]. The final submission score is the sum of subtask
/// scores. The short-circuit tracker and definitions ride in the policy so they
/// survive across callbacks; the driver owns persistence, the epoch guards, the
/// compile-error short-circuit, and the refill hint.
#[derive(Serialize, Deserialize)]
struct IoiJudge {
    all_test_cases: Vec<TestCaseRow>,
    subtask_defs: Vec<SubtaskDef>,
    /// Which subtasks count each case, over all the problem's test cases as
    /// scoring resolves members: what each row records and what the
    /// short-circuit follows read this one membership.
    counting: Counting,
    short_circuit: SubtaskShortCircuit,
}

impl ContestJudge for IoiJudge {
    fn score(&self, result: &TestCaseVerdict) -> CaseOutcome {
        CaseOutcome::from_verdict(result, normalize_raw_score(result.score))
    }

    fn db_score(&self, outcome: &CaseOutcome, tc: &ScoringCase) -> f64 {
        // Weight the case's raw 0..1 score by its point value. A case that
        // counts toward no subtask (a sample, unless a subtask names it)
        // adds nothing to the total, so its row records nothing either.
        if !self.counting.counts(tc.id) {
            return 0.0;
        }
        round_score(outcome.score * tc.score)
    }

    fn next_step(&mut self, progress: &JudgeProgress<'_>) -> JudgeStep {
        let Some(last) = progress.last else {
            return JudgeStep::Continue;
        };
        // Cases already recorded (including the just-recorded trigger) must not
        // be re-cancelled.
        let already_recorded: HashSet<i32> =
            progress.outcomes.iter().map(|o| o.test_case_id).collect();
        let cancel_ids = self.short_circuit.cancellable_after(
            &self.counting,
            last.test_case_id,
            last.score,
            &already_recorded,
        );
        if cancel_ids.is_empty() {
            // The driver keeps refilling while any case is unjudged, so an
            // unrelated pending subtask is never stranded.
            JudgeStep::Continue
        } else {
            self.short_circuit.mark_cancelled(&cancel_ids);
            JudgeStep::Cancel(cancel_ids)
        }
    }

    fn finalize(&self, host: &Host, progress: &JudgeProgress<'_>) -> Result<(), SdkError> {
        let ratios = judged_ratios(progress.outcomes);
        let subtasks =
            score_submission_subtask_details(&self.all_test_cases, &self.subtask_defs, &ratios);
        case_ratios::store(
            host,
            progress.submission.judgement_id,
            progress.submission.judge_epoch,
            &ratios,
            &subtasks,
        )?;
        let submission_score = round_score(total_score(subtasks.iter().map(|s| s.score)));
        let persist_outcomes: Vec<EvalOutcome> = progress
            .outcomes
            .iter()
            .map(eval_outcome_from_case)
            .collect();
        persist_results(
            host,
            progress.submission.submission_id,
            progress.submission.judgement_id,
            progress.submission.judge_epoch,
            &persist_outcomes,
            submission_score,
        )?;
        Ok(())
    }
}

/// Adapt the driver's shared `CaseOutcome` into IOI's persistence-layer
/// `EvalOutcome` (which `persist_results` consumes). The per-case `score` is
/// IOI's normalized raw score; output was already stripped by the driver.
fn eval_outcome_from_case(outcome: &CaseOutcome) -> EvalOutcome {
    EvalOutcome {
        test_case_id: outcome.test_case_id,
        verdict: outcome.verdict.clone(),
        raw_score: outcome.score,
        time_used: outcome.time_used,
        memory_used: outcome.memory_used,
        message: outcome.message.clone(),
        stdout: None,
        stderr: None,
    }
}

pub fn evaluate_all_detached(
    host: &Host,
    req: &OnSubmissionInput,
    all_test_cases: &[TestCaseRow],
    scoring_test_cases: &[TestCaseRow],
    _submission_id: i32,
    subtask_defs: &[SubtaskDef],
    counting: &Counting,
) -> Result<OnSubmissionOutput, SdkError> {
    let policy = IoiJudge {
        // Scoring reads only id / score / is_sample. The policy rides the
        // session state on every callback, so it must not carry bodies.
        all_test_cases: all_test_cases.iter().map(without_bodies).collect(),
        subtask_defs: subtask_defs.to_vec(),
        counting: counting.clone(),
        short_circuit: SubtaskShortCircuit::new(subtask_defs, counting, scoring_test_cases),
    };
    DetachedEval::start(
        host,
        req,
        scoring_test_cases,
        policy,
        "on_ioi_eval_result",
        4,
    )?;
    Ok(OnSubmissionOutput::ok())
}

pub fn handle_detached_eval_callback(
    host: &Host,
    input: DetachedEvaluateCallbackInput,
) -> Result<DetachedEvaluateCallbackOutput, SdkError> {
    DetachedEval::<IoiJudge>::handle_callback(host, input)
}

/// Best-effort recovery when a detached result callback fails mid-stream (a
/// transient DB error, a rejected row). Without it, the callback's `?` would
/// abort the WASM call and strand the submission on "Judging" with no terminal
/// verdict. Fills any unrecorded case with `SystemError` and writes the terminal
/// update. All steps are best-effort: a stale epoch no-ops the writes and the
/// worker's submission-level retry re-drives judging later.
pub fn recover_detached_callback_error(host: &Host, state_value: &serde_json::Value) {
    DetachedEval::<IoiJudge>::recover(host, state_value);
}

fn normalize_raw_score(score: f64) -> f64 {
    if score.is_finite() {
        score.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SubtaskShortCircuit {
    methods: Vec<SubtaskScoringMethod>,
    subtask_cases: Vec<HashSet<i32>>,
    failed_subtasks: HashSet<usize>,
    active_cases: HashSet<i32>,
    sample_cases: HashSet<i32>,
    test_case_order: Vec<i32>,
}

impl SubtaskShortCircuit {
    /// Tracks the judged `test_cases`, each counted toward the subtasks
    /// `counting` says.
    fn new(subtask_defs: &[SubtaskDef], counting: &Counting, test_cases: &[TestCaseRow]) -> Self {
        let mut subtask_cases = vec![HashSet::new(); subtask_defs.len()];
        for tc in test_cases {
            for &subtask_idx in counting.subtasks_of(tc.id) {
                subtask_cases[subtask_idx].insert(tc.id);
            }
        }

        Self {
            methods: subtask_defs.iter().map(|def| def.scoring_method).collect(),
            subtask_cases,
            failed_subtasks: HashSet::new(),
            active_cases: test_cases.iter().map(|tc| tc.id).collect(),
            sample_cases: test_cases
                .iter()
                .filter(|tc| tc.is_sample)
                .map(|tc| tc.id)
                .collect(),
            test_case_order: test_cases.iter().map(|tc| tc.id).collect(),
        }
    }

    fn cancellable_after(
        &mut self,
        counting: &Counting,
        test_case_id: i32,
        raw_score: f64,
        already_recorded: &HashSet<i32>,
    ) -> Vec<i32> {
        self.active_cases.remove(&test_case_id);
        let failing_subtasks = self.failing_subtasks_for(counting, test_case_id, raw_score);
        if failing_subtasks.is_empty() {
            return Vec::new();
        }

        self.failed_subtasks.extend(failing_subtasks);

        self.cancellable_cases_for_failure(counting, test_case_id, &self.failed_subtasks)
            .into_iter()
            .filter(|id| !already_recorded.contains(id))
            .collect::<Vec<_>>()
    }

    fn mark_cancelled(&mut self, test_case_ids: &[i32]) {
        for id in test_case_ids {
            self.active_cases.remove(id);
        }
    }

    fn cancellable_cases_for_failure(
        &self,
        counting: &Counting,
        failed_test_case_id: i32,
        failed_subtasks: &HashSet<usize>,
    ) -> Vec<i32> {
        let newly_failed_cases = counting
            .subtasks_of(failed_test_case_id)
            .iter()
            .filter(|subtask_idx| self.method_can_short_circuit(**subtask_idx))
            .flat_map(|subtask_idx| self.subtask_cases[*subtask_idx].iter().copied())
            .collect::<HashSet<_>>();

        self.test_case_order
            .iter()
            .copied()
            .filter(|id| self.active_cases.contains(id))
            .filter(|id| !self.sample_cases.contains(id))
            .filter(|id| newly_failed_cases.contains(id))
            .filter(|id| {
                self.case_is_only_needed_by_failed_short_circuit_subtasks(
                    counting,
                    *id,
                    failed_subtasks,
                )
            })
            .collect()
    }

    fn case_is_only_needed_by_failed_short_circuit_subtasks(
        &self,
        counting: &Counting,
        test_case_id: i32,
        failed_subtasks: &HashSet<usize>,
    ) -> bool {
        let subtasks = counting.subtasks_of(test_case_id);
        !subtasks.is_empty()
            && subtasks.iter().all(|subtask_idx| {
                self.method_can_short_circuit(*subtask_idx) && failed_subtasks.contains(subtask_idx)
            })
    }

    fn failing_subtasks_for(
        &self,
        counting: &Counting,
        test_case_id: i32,
        raw_score: f64,
    ) -> HashSet<usize> {
        counting
            .subtasks_of(test_case_id)
            .iter()
            .copied()
            .filter(|subtask_idx| self.result_fails_method(*subtask_idx, raw_score))
            .collect()
    }

    fn result_fails_method(&self, subtask_idx: usize, raw_score: f64) -> bool {
        self.methods
            .get(subtask_idx)
            .is_some_and(|method| method.settled_by(raw_score))
    }

    fn method_can_short_circuit(&self, subtask_idx: usize) -> bool {
        self.methods
            .get(subtask_idx)
            .is_some_and(|method| method.can_settle_early())
    }
}

#[cfg(test)]
fn test_submission(test_cases: Vec<TestCaseRow>) -> OnSubmissionInput {
    OnSubmissionInput {
        submission_id: 1,
        judgement_id: 1,
        fire_after_judging: true,
        user_id: 10,
        problem_id: 100,
        contest_id: Some(1000),
        files: vec![SourceFile {
            filename: "main.cpp".into(),
            content: "int main() {}".into(),
        }],
        language: "cpp".into(),
        time_limit_ms: 2000,
        memory_limit_kb: 262144,
        problem_type: "ioi".into(),
        test_cases,
        judge_epoch: 1,
        target_worker_id: None,
    }
}

#[cfg(test)]
fn test_case(id: i32) -> TestCaseRow {
    TestCaseRow {
        id,
        score: 1.0,
        is_sample: false,
        position: id,
        description: None,
        label: None,
        input: TestCaseBodyRef::Missing,
        expected_output: TestCaseBodyRef::Missing,
        is_custom: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subtask(
        name: &str,
        scoring_method: crate::config::SubtaskScoringMethod,
        test_cases: Vec<String>,
    ) -> crate::config::SubtaskDef {
        crate::config::SubtaskDef {
            name: name.into(),
            scoring_method,
            max_score: 100.0,
            test_cases,
            depends_on: Vec::new(),
        }
    }

    fn ids(range: std::ops::RangeInclusive<i32>) -> Vec<String> {
        range.map(|id| id.to_string()).collect()
    }

    fn scored(test_case_id: i32, score: f64) -> TestCaseVerdict {
        TestCaseVerdict {
            score,
            ..TestCaseVerdict::accepted(test_case_id)
        }
    }

    /// Start a detached evaluation and feed `results` in order through the
    /// real callback, returning every callback output.
    fn run(
        host: &Host,
        tcs: &[TestCaseRow],
        subtasks: &[crate::config::SubtaskDef],
        results: Vec<TestCaseVerdict>,
    ) -> Vec<DetachedEvaluateCallbackOutput> {
        let req = test_submission(tcs.to_vec());
        evaluate_all_detached(
            host,
            &req,
            tcs,
            tcs,
            req.submission_id,
            subtasks,
            &Counting::new(subtasks, tcs),
        )
        .unwrap();
        let mut state = host.eval.detached_windowed_requests()[0].state.clone();
        let total = tcs.len();
        results
            .into_iter()
            .enumerate()
            .map(|(i, result)| {
                let out = handle_detached_eval_callback(
                    host,
                    DetachedEvaluateCallbackInput {
                        session_id: "ioi-detached".into(),
                        state: state.clone(),
                        event: DetachedEvaluateCallbackEvent::Result { result },
                        completed: i + 1,
                        total,
                    },
                )
                .unwrap();
                state = out.state.clone();
                out
            })
            .collect()
    }

    fn skipped_rows(host: &Host) -> Vec<i32> {
        let mut ids: Vec<i32> = host
            .submission
            .results()
            .into_iter()
            .filter(|row| row.verdict == Verdict::Skipped)
            .filter_map(|row| row.test_case_id)
            .collect();
        ids.sort_unstable();
        ids
    }

    #[test]
    fn judges_four_cases_at_a_time() {
        let host = Host::mock();
        let tcs = (1..=10).map(test_case).collect::<Vec<_>>();
        let req = test_submission(tcs.clone());
        evaluate_all_detached(
            &host,
            &req,
            &tcs,
            &tcs,
            req.submission_id,
            &[],
            &Counting::new(&[], &tcs),
        )
        .unwrap();
        assert_eq!(host.eval.detached_windowed_requests()[0].concurrency, 4);
    }

    #[test]
    fn compile_error_finishes_and_skips_every_other_case() {
        let host = Host::mock();
        let tcs = (1..=10).map(test_case).collect::<Vec<_>>();
        let outs = run(&host, &tcs, &[], vec![TestCaseVerdict::compile_error(1)]);
        assert_eq!(outs[0].action, DetachedEvaluateCallbackAction::Finish);
        assert_eq!(skipped_rows(&host), (2..=10).collect::<Vec<_>>());
    }

    /// A subtask stops judging only at a case that settles its score: for
    /// `group_min` and `group_mul` a zero (a partial score can still be
    /// lowered by a later case, a zero cannot be undone), for
    /// `all_or_nothing` anything below full, for `sum` never.
    #[test]
    fn each_method_stops_judging_only_at_a_case_that_settles_its_subtask() {
        use crate::config::SubtaskScoringMethod::*;
        let all: Vec<i32> = (4..=10).collect();
        let none: Vec<i32> = Vec::new();
        let cases = [
            (GroupMin, 0.5, &none),
            (GroupMin, 0.0, &all),
            (AllOrNothing, 0.5, &all),
            (AllOrNothing, 0.0, &all),
            (Sum, 0.5, &none),
            (Sum, 0.0, &none),
            (GroupMul, 0.5, &none),
            (GroupMul, 0.0, &all),
        ];
        for (method, third, skipped) in cases {
            let host = Host::mock();
            let tcs = (1..=10).map(test_case).collect::<Vec<_>>();
            let subtasks = [subtask("All", method, ids(1..=10))];
            let mut results = vec![
                TestCaseVerdict::accepted(1),
                TestCaseVerdict::accepted(2),
                scored(3, third),
            ];
            if skipped.is_empty() {
                results.extend((4..=10).map(TestCaseVerdict::accepted));
            }
            let outs = run(&host, &tcs, &subtasks, results);
            assert!(
                outs[..2].iter().all(|o| o.cancel_test_case_ids.is_empty()),
                "{method:?} at {third}"
            );
            assert_eq!(
                outs.last().unwrap().action,
                DetachedEvaluateCallbackAction::Finish,
                "{method:?} at {third}"
            );
            assert_eq!(&skipped_rows(&host), skipped, "{method:?} at {third}");
        }
    }

    #[test]
    fn sum_subtask_does_not_short_circuit_on_partial_score() {
        let host = Host::mock();
        let tcs = (1..=5).map(test_case).collect::<Vec<_>>();
        let subtasks = [subtask(
            "Sum",
            crate::config::SubtaskScoringMethod::Sum,
            ids(1..=5),
        )];
        let mut results = vec![TestCaseVerdict::accepted(1), scored(2, 0.0)];
        results.extend((3..=5).map(TestCaseVerdict::accepted));
        let outs = run(&host, &tcs, &subtasks, results);
        assert!(outs.iter().all(|o| o.cancel_test_case_ids.is_empty()));
        assert_eq!(outs[4].action, DetachedEvaluateCallbackAction::Finish);
        assert!(skipped_rows(&host).is_empty());
    }

    #[test]
    fn overlapping_subtasks_cancel_only_cases_not_needed_by_active_subtasks() {
        let host = Host::mock();
        let tcs = (1..=5).map(test_case).collect::<Vec<_>>();
        let subtasks = [
            subtask(
                "Small",
                crate::config::SubtaskScoringMethod::GroupMin,
                ids(1..=2),
            ),
            subtask(
                "Large",
                crate::config::SubtaskScoringMethod::GroupMin,
                ids(1..=5),
            ),
        ];
        let results = vec![
            TestCaseVerdict::accepted(1),
            TestCaseVerdict::accepted(2),
            TestCaseVerdict::wrong_answer(3),
        ];
        let outs = run(&host, &tcs, &subtasks, results);
        assert_eq!(outs[2].action, DetachedEvaluateCallbackAction::Finish);
        assert_eq!(skipped_rows(&host), vec![4, 5]);
    }

    #[test]
    fn group_mul_short_circuits_on_zero_score() {
        let host = Host::mock();
        let tcs = (1..=6).map(test_case).collect::<Vec<_>>();
        let subtasks = [subtask(
            "Mul",
            crate::config::SubtaskScoringMethod::GroupMul,
            ids(1..=6),
        )];
        let results = vec![TestCaseVerdict::accepted(1), scored(2, 0.0)];
        let outs = run(&host, &tcs, &subtasks, results);
        assert_eq!(outs[1].action, DetachedEvaluateCallbackAction::Finish);
        assert_eq!(skipped_rows(&host), vec![3, 4, 5, 6]);
    }

    #[test]
    fn sample_outside_failed_subtask_continues_judging() {
        let host = Host::mock();
        let mut tcs = (1..=6).map(test_case).collect::<Vec<_>>();
        tcs[5].is_sample = true;
        tcs[5].score = 0.0;
        let subtasks = [subtask(
            "Scoring",
            crate::config::SubtaskScoringMethod::GroupMin,
            ids(1..=5),
        )];
        let results = vec![
            TestCaseVerdict::wrong_answer(1),
            TestCaseVerdict::accepted(6),
        ];
        let outs = run(&host, &tcs, &subtasks, results);
        assert_eq!(outs[0].cancel_test_case_ids, vec![2, 3, 4, 5]);
        assert_eq!(outs[0].action, DetachedEvaluateCallbackAction::Continue);
        assert_eq!(outs[1].action, DetachedEvaluateCallbackAction::Finish);
        assert_eq!(skipped_rows(&host), vec![2, 3, 4, 5]);
    }

    #[test]
    fn sample_inside_failed_subtask_continues_judging() {
        let host = Host::mock();
        let mut tcs = (1..=5).map(test_case).collect::<Vec<_>>();
        tcs[4].is_sample = true;
        tcs[4].score = 0.0;
        let subtasks = [subtask(
            "ScoringWithSample",
            crate::config::SubtaskScoringMethod::GroupMin,
            ids(1..=5),
        )];
        let results = vec![
            TestCaseVerdict::wrong_answer(1),
            TestCaseVerdict::accepted(5),
        ];
        let outs = run(&host, &tcs, &subtasks, results);
        assert_eq!(outs[0].cancel_test_case_ids, vec![2, 3, 4]);
        assert_eq!(outs[1].action, DetachedEvaluateCallbackAction::Finish);
        assert_eq!(skipped_rows(&host), vec![2, 3, 4]);
    }

    #[test]
    fn nested_subtask_zero_score_sibling_stays_active_after_parent_failure() {
        let host = Host::mock();
        let mut tcs = vec![test_case(1), test_case(2), test_case(3)];
        tcs[0].label = Some("parent_fail".into());
        tcs[0].score = 50.0;
        tcs[1].label = Some("child_zero".into());
        tcs[1].score = 0.0;
        tcs[2].label = Some("child_score".into());
        tcs[2].score = 50.0;
        let req = test_submission(tcs.clone());
        let subtasks = vec![
            crate::config::SubtaskDef {
                name: "Parent".into(),
                scoring_method: crate::config::SubtaskScoringMethod::GroupMin,
                max_score: 50.0,
                test_cases: vec![
                    "parent_fail".into(),
                    "child_zero".into(),
                    "child_score".into(),
                ],
                depends_on: Vec::new(),
            },
            crate::config::SubtaskDef {
                name: "NestedChild".into(),
                scoring_method: crate::config::SubtaskScoringMethod::GroupMin,
                max_score: 50.0,
                test_cases: vec!["child_zero".into(), "child_score".into()],
                depends_on: Vec::new(),
            },
        ];

        evaluate_all_detached(
            &host,
            &req,
            &tcs,
            &tcs,
            req.submission_id,
            &subtasks,
            &Counting::new(&subtasks, &tcs),
        )
        .unwrap();
        let detached = host.eval.detached_windowed_requests();
        assert_eq!(detached.len(), 1);
        assert_eq!(
            detached[0]
                .batch
                .test_cases
                .iter()
                .map(|case| case.test_case_id)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );

        let first = handle_detached_eval_callback(
            &host,
            DetachedEvaluateCallbackInput {
                session_id: "nested-detached".into(),
                state: detached[0].state.clone(),
                event: DetachedEvaluateCallbackEvent::Result {
                    result: TestCaseVerdict::wrong_answer(1),
                },
                completed: 1,
                total: 3,
            },
        )
        .unwrap();
        assert_eq!(first.action, DetachedEvaluateCallbackAction::Continue);
        assert!(
            first.cancel_test_case_ids.is_empty(),
            "parent failure must not cancel nested child members"
        );

        let second = handle_detached_eval_callback(
            &host,
            DetachedEvaluateCallbackInput {
                session_id: "nested-detached".into(),
                state: first.state,
                event: DetachedEvaluateCallbackEvent::Result {
                    result: TestCaseVerdict::accepted(2),
                },
                completed: 2,
                total: 3,
            },
        )
        .unwrap();
        assert_eq!(second.action, DetachedEvaluateCallbackAction::Continue);
        assert!(
            second.cancel_test_case_ids.is_empty(),
            "zero-score nested sibling completion must not cancel the scored sibling"
        );

        let third = handle_detached_eval_callback(
            &host,
            DetachedEvaluateCallbackInput {
                session_id: "nested-detached".into(),
                state: second.state,
                event: DetachedEvaluateCallbackEvent::Result {
                    result: TestCaseVerdict::accepted(3),
                },
                completed: 3,
                total: 3,
            },
        )
        .unwrap();
        assert_eq!(third.action, DetachedEvaluateCallbackAction::Finish);
        assert!(third.cancel_test_case_ids.is_empty());

        let rows = host.submission.results();
        let testcase_rows = rows
            .iter()
            .filter(|row| row.test_case_id.is_some())
            .collect::<Vec<_>>();
        assert_eq!(testcase_rows.len(), 3);
        assert!(
            testcase_rows
                .iter()
                .any(|row| row.test_case_id == Some(2) && row.verdict == Verdict::Accepted),
            "zero-score nested sibling must be persisted as judged, not skipped"
        );
        assert!(
            testcase_rows
                .iter()
                .any(|row| row.test_case_id == Some(3) && row.verdict == Verdict::Accepted),
            "scored nested sibling must be persisted as judged, not skipped"
        );
        assert!(
            testcase_rows
                .iter()
                .all(|row| row.verdict != Verdict::Skipped),
            "detached callback path must not persist skipped rows for active nested siblings"
        );
    }

    /// Two disjoint group_min subtasks. A WA on the first
    /// subtask's first case cancels the rest of that subtask, but the
    /// callback must keep `refill` enabled so the host still dispatches
    /// the second subtask's cases instead of breaking the session and
    /// filling them in as SystemError on Exhausted.
    #[test]
    fn disjoint_subtask_failure_keeps_refilling_other_subtask() {
        let host = Host::mock();
        let tcs = (1..=10).map(test_case).collect::<Vec<_>>();
        let req = test_submission(tcs.clone());
        let subtasks = vec![
            crate::config::SubtaskDef {
                name: "A".into(),
                scoring_method: crate::config::SubtaskScoringMethod::GroupMin,
                max_score: 60.0,
                test_cases: (1..=8).map(|id| id.to_string()).collect(),
                depends_on: Vec::new(),
            },
            crate::config::SubtaskDef {
                name: "B".into(),
                scoring_method: crate::config::SubtaskScoringMethod::GroupMin,
                max_score: 40.0,
                test_cases: (9..=10).map(|id| id.to_string()).collect(),
                depends_on: Vec::new(),
            },
        ];

        evaluate_all_detached(
            &host,
            &req,
            &tcs,
            &tcs,
            req.submission_id,
            &subtasks,
            &Counting::new(&subtasks, &tcs),
        )
        .unwrap();
        let detached = host.eval.detached_windowed_requests();
        assert_eq!(detached.len(), 1);

        let first = handle_detached_eval_callback(
            &host,
            DetachedEvaluateCallbackInput {
                session_id: "disjoint-detached".into(),
                state: detached[0].state.clone(),
                event: DetachedEvaluateCallbackEvent::Result {
                    result: TestCaseVerdict::wrong_answer(1),
                },
                completed: 1,
                total: 10,
            },
        )
        .unwrap();
        assert_eq!(first.action, DetachedEvaluateCallbackAction::Continue);
        assert_eq!(first.cancel_test_case_ids, vec![2, 3, 4, 5, 6, 7, 8]);
        assert!(
            first.refill,
            "cancelling subtask A's cases must not disable refills while subtask B is pending"
        );

        let second = handle_detached_eval_callback(
            &host,
            DetachedEvaluateCallbackInput {
                session_id: "disjoint-detached".into(),
                state: first.state,
                event: DetachedEvaluateCallbackEvent::Result {
                    result: TestCaseVerdict::accepted(9),
                },
                completed: 2,
                total: 10,
            },
        )
        .unwrap();
        assert_eq!(second.action, DetachedEvaluateCallbackAction::Continue);
        assert!(second.refill);
        assert!(second.cancel_test_case_ids.is_empty());

        let third = handle_detached_eval_callback(
            &host,
            DetachedEvaluateCallbackInput {
                session_id: "disjoint-detached".into(),
                state: second.state,
                event: DetachedEvaluateCallbackEvent::Result {
                    result: TestCaseVerdict::accepted(10),
                },
                completed: 3,
                total: 10,
            },
        )
        .unwrap();
        assert_eq!(third.action, DetachedEvaluateCallbackAction::Finish);

        let rows = host.submission.results();
        let testcase_rows = rows
            .iter()
            .filter(|row| row.test_case_id.is_some())
            .collect::<Vec<_>>();
        assert_eq!(testcase_rows.len(), 10);
        assert!(
            testcase_rows
                .iter()
                .all(|row| row.verdict != Verdict::SystemError),
            "no case may be persisted as SystemError in this flow"
        );
        for id in 9..=10 {
            assert!(
                testcase_rows
                    .iter()
                    .any(|row| row.test_case_id == Some(id) && row.verdict == Verdict::Accepted),
                "subtask B case {id} must still be judged after subtask A failed"
            );
        }
        for id in 2..=8 {
            assert!(
                testcase_rows
                    .iter()
                    .any(|row| row.test_case_id == Some(id) && row.verdict == Verdict::Skipped),
                "subtask A case {id} must be skipped via short-circuit"
            );
        }
    }
}

#[cfg(test)]
mod stored_ratio_tests {
    use super::*;
    use crate::case_ratios::CaseRatios;
    use crate::config::SubtaskScoringMethod;
    use crate::score::{SubtaskScoreDetail, score_submission_subtask_details};

    /// Judge `results` to completion and return the submission score live
    /// judging persisted and the ratios and subtask results it stored beside
    /// the judgement.
    fn judge(
        host: &Host,
        tcs: &[TestCaseRow],
        subtasks: &[SubtaskDef],
        results: Vec<TestCaseVerdict>,
    ) -> (f64, CaseRatios, Vec<SubtaskScoreDetail>) {
        let req = test_submission(tcs.to_vec());
        evaluate_all_detached(
            host,
            &req,
            tcs,
            tcs,
            req.submission_id,
            subtasks,
            &Counting::new(subtasks, tcs),
        )
        .unwrap();
        let mut state = host.eval.detached_windowed_requests()[0].state.clone();
        let total = results.len();
        for (i, result) in results.into_iter().enumerate() {
            state = handle_detached_eval_callback(
                host,
                DetachedEvaluateCallbackInput {
                    session_id: "ioi-detached".into(),
                    state,
                    event: DetachedEvaluateCallbackEvent::Result { result },
                    completed: i + 1,
                    total,
                },
            )
            .unwrap()
            .state;
        }
        let stored = host
            .db
            .executions()
            .into_iter()
            .find(|e| e.sql.contains("INSERT INTO case_ratio"))
            .expect("live judging stores the case ratios");
        let ratios = serde_json::from_value(stored.args[2].clone()).unwrap();
        let subtasks = serde_json::from_value(stored.args[3].clone()).unwrap();
        (
            host.submission.last_update().score.unwrap(),
            ratios,
            subtasks,
        )
    }

    fn total(details: &[SubtaskScoreDetail]) -> f64 {
        details.iter().map(|d| d.score).sum()
    }

    #[test]
    fn a_zero_point_member_scores_its_judged_ratio_when_subtask_scores_are_read_back() {
        let host = Host::mock();
        let mut tcs = vec![test_case(1), test_case(2)];
        tcs[0].score = 10.0;
        tcs[1].score = 0.0;
        let subtasks = [SubtaskDef {
            name: "Mul".into(),
            scoring_method: SubtaskScoringMethod::GroupMul,
            max_score: 100.0,
            test_cases: vec!["1".into(), "2".into()],
            depends_on: Vec::new(),
        }];
        let half_wrong = TestCaseVerdict {
            score: 0.5,
            ..TestCaseVerdict::wrong_answer(2)
        };
        let (live, ratios, stored) = judge(
            &host,
            &tcs,
            &subtasks,
            vec![TestCaseVerdict::accepted(1), half_wrong],
        );

        assert_eq!(live, 50.0);
        let details = score_submission_subtask_details(&tcs, &subtasks, &ratios);
        assert_eq!(total(&details), live);
        assert_eq!(
            stored, details,
            "the judgement keeps what it was scored with"
        );
    }

    #[test]
    fn a_partial_ratio_reads_back_unrounded() {
        let host = Host::mock();
        let mut tcs = vec![test_case(1)];
        tcs[0].score = 3.0;
        let subtasks = [SubtaskDef {
            name: "Mul".into(),
            scoring_method: SubtaskScoringMethod::GroupMul,
            max_score: 100.0,
            test_cases: vec!["1".into()],
            depends_on: Vec::new(),
        }];
        let partial = TestCaseVerdict {
            score: 1.0 / 3.0,
            ..TestCaseVerdict::wrong_answer(1)
        };
        let (live, ratios, stored) = judge(&host, &tcs, &subtasks, vec![partial]);

        assert_eq!(live, 33.33);
        let details = score_submission_subtask_details(&tcs, &subtasks, &ratios);
        assert_eq!(total(&details), live);
        assert_eq!(total(&stored), live);
    }
}
