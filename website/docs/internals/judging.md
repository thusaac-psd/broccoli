---
title: Judging
sidebar_label: Judging
sidebar_position: 1
---

# Judging

A submission picks its evaluator from the problem's `problem_type` through the
evaluator registry (`dispatch.rs:15-20`), runs the prepared operations, and
produces a verdict and score for each test. The contest format plugin (ICPC or
IOI) then aggregates those per test results into one submission verdict and a
contest score.

## Verdict and score are separate

A `TestCaseVerdict` carries a `verdict` field and a `score` field
(`evaluate.rs:516-527`), and neither substitutes for the other. Under the batch
evaluator the score comes from the resolved checker through
`interpret_fused_result`: the `interpret` call returns a score, and that score
lands on the verdict as is (`interpret.rs:22-143`). The no checker path
(`checker_format == "none"`, the custom "run code" case) scores a flat `1.0`
pass and compares nothing. So under batch, the checker score is the only way
partial credit reaches the aggregator.

The communication evaluator, used by interactive problems, computes its own
score, bypassing `interpret_fused_result` and the checker abstraction. A
testlib interactor's exit code is read as a testlib checker's is
(`server-sdk/src/evaluator/testlib.rs`). A CMS manager's score is the first line
of its stdout, which `evaluator::credit` reads as a number from 0 to 1. A score
below `1.0` yields `Verdict::WrongAnswer`, not a partial Accepted. A score
outside that range is the problem's failure, never full marks, for a manager and
a testlib program alike.

A manager that fails on its own (exits non-zero, dies of its own signal, or
prints no valid score) is the problem's failure, which stands
(`PROBLEM_FAILED`), however early the contestants exited: contestants
normally exit before the manager scores, so timing cannot tell a contestant
that left early from one that finished. The contestant is at fault only on
its own failure or on protocol evidence: a contestant that crashed, exited
non-zero or ran out of its own time or memory gets that verdict whatever the
manager did after it (a manager that asserts on the end of input a crashed
contestant left is common), the manager died of SIGPIPE writing to a
contestant that had exited (a wrong answer), or the manager scored the short
interaction itself, for example with `0`.

## Scoring is decoupled from task type

The evaluator is chosen by `problem_type` through the registry
(`dispatch.rs:15-20`), and that choice is orthogonal to the contest format.
The contest format plugin only decides how the per test verdicts and scores
it receives become a contest score: ICPC collapses them to all or nothing, IOI
sums them into subtask totals. Interactive (`interactive`) and communication
(`communication`) problems share the communication evaluator, and `batch`
problems, the only other type, use the batch evaluator. Either way the evaluator
produces the same `TestCaseVerdict` shape, and ICPC or IOI aggregates it
identically.

## Contest format fidelity

| Area | ICPC | IOI |
| --- | --- | --- |
| Partial credit | none, all or nothing per test | yes, via subtasks and fractional checker scores |
| Subtasks | none | `group_min` (= CMS GroupMin), `all_or_nothing` (full score only when every test scores in full), `sum` (= CMS Sum), `group_mul` (= CMS GroupMul) |
| Missing CMS feature | not applicable | no GroupThreshold |
| Cross submission scoring | earliest accepted submission wins, not the last | default `sum_best_subtask` (CMS IOI 2017 plus); `max_submission`, `best_tokened_or_last` |
| Tiebreak | earlier last accepted submission, then the one before it (ICPC World Finals, DOMjudge), then a shared rank | default `equal_rank` (the IOI rule); `sum_score_time` and `max_score_time` break ties by time |
| Built in checker credit | binary | binary, fractional credit only via a testlib points checker |
