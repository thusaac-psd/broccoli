use std::collections::{BTreeMap, HashMap, HashSet};

use broccoli_server_sdk::error::SdkError;
use broccoli_server_sdk::types::{SubmissionLifecycle, UserIdentity, Verdict};
use serde::{Deserialize, Serialize};

use crate::config::{ContestConfig, ProblemConfig};

/// An enrolled contestant.
#[derive(Debug, Clone, Deserialize)]
pub struct Participant {
    #[serde(flatten)]
    pub who: UserIdentity,
    /// While organizers have them disqualified
    /// (`contest_user.disqualified_at` set) they earn no slot, and what they
    /// solve holds no place from anyone else.
    #[serde(default)]
    pub disqualified: bool,
    #[serde(default)]
    pub disqualified_reason: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Problem {
    pub problem_id: i32,
    pub label: Option<String>,
    pub points: usize,
}

#[derive(Debug, Clone)]
pub struct Submission {
    pub submission_id: i32,
    pub user_id: i32,
    pub problem_id: i32,
    /// Microseconds of contest time from the start to the submission, to the
    /// millisecond, independent of judge time; a pause is left out.
    pub submitted_at_us: i64,
    pub accepted: bool,
    /// Whether its result may still change, so the standings may too.
    pub pending: bool,
    /// Whether it stands as a system error: it counts for nothing until
    /// staff rejudge it, which may still change the standings.
    pub system_error: bool,
}

/// A contest submission as `api::submissions_sql` reads it: the submission row,
/// the host's projection of its current judgement, with the wall instant it
/// was made at in epoch milliseconds.
#[derive(Debug, Clone, Deserialize)]
pub struct SubmissionRow {
    pub submission_id: i32,
    pub user_id: i32,
    pub problem_id: i32,
    pub created_ms: i64,
    /// The contestant's own time (a late start, extra time, their own
    /// pauses).
    #[serde(default)]
    pub participant_time: broccoli_server_sdk::types::ParticipantTime,
    pub status: SubmissionLifecycle,
    pub verdict: Option<Verdict>,
}

impl SubmissionRow {
    /// The submission on its contestant's own clock (the contest's `clock`
    /// with their own time), or `None` for one made outside their length in
    /// that time (the contest's and their extra time): before their start, or
    /// after their end however far a pause moved it.
    pub fn on_clock(self, clock: &broccoli_server_sdk::types::ContestClock) -> Option<Submission> {
        let clock = clock.for_participant(&self.participant_time);
        let elapsed_ms = clock.elapsed_ms(self.created_ms);
        (0..=clock.duration_ms())
            .contains(&elapsed_ms)
            .then(|| Submission {
                submission_id: self.submission_id,
                user_id: self.user_id,
                problem_id: self.problem_id,
                submitted_at_us: elapsed_ms * 1000,
                accepted: self.status == SubmissionLifecycle::Judged
                    && self.verdict == Some(Verdict::Accepted),
                pending: self.status.result_may_change(),
                system_error: self.status == SubmissionLifecycle::SystemError
                    || self.verdict == Some(Verdict::SystemError),
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CreditStatus {
    Credited,
    SlotsFull,
    AfterQualification,
    /// Solved by a disqualified contestant: it takes no slot.
    Disqualified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum QualificationVerdict {
    /// Unfinished evaluations prevent confirming whether the contestant qualifies.
    Pending,
    /// Eligibility survives every resolution of the visible pending submissions.
    Qualified,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProblemCell {
    pub status: CreditStatus,
    /// For staff only, who may open it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub submission_id: Option<i32>,
    pub time_seconds: i64,
    pub slot: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Standing {
    /// The row's place under the board's [`Ranking`]; null for a disqualified
    /// contestant, listed last.
    pub rank: Option<usize>,
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    /// Number of distinct credited problems, independent of their point values.
    pub credited: usize,
    pub score: usize,
    pub accepted: usize,
    /// Direct qualification only; reserves are selected after the contest ends.
    /// None means there are not enough possible points to qualify directly.
    pub qualification_verdict: Option<QualificationVerdict>,
    /// Only exposed for confirmed qualifiers; the exact time may still change.
    pub qualified_at_seconds: Option<i64>,
    pub problems: BTreeMap<i32, ProblemCell>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub disqualified: bool,
    /// Why, for viewers who may read every submission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub disqualified_reason: Option<String>,
    #[serde(skip)]
    last_credit: Option<(i64, i32)>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SlotAward {
    pub user_id: i32,
    pub username: String,
    pub display_name: String,
    /// For staff only, who may open it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub submission_id: Option<i32>,
    pub time_seconds: i64,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProblemSlots {
    pub problem_id: i32,
    pub label: String,
    pub points: usize,
    pub remaining: usize,
    /// Position in this array is the awarded slot, starting at one.
    pub awards: Vec<SlotAward>,
}

/// How a board orders its rows, by the name a request gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Ranking {
    /// The official order: credit points, then when they were reached. Each
    /// row has its own rank.
    Points,
    /// Distinct problems solved, any AC counting (one without a slot, one
    /// after qualification), then user id. Equal counts share a rank.
    Accepted,
}

impl Ranking {
    /// The ranking a request names (`points` when it names none), or `None`
    /// for a name that is no ranking.
    pub fn named(name: Option<&str>) -> Option<Self> {
        match name {
            None | Some("points") => Some(Self::Points),
            Some("accepted") => Some(Self::Accepted),
            Some(_) => None,
        }
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Standings {
    #[serde(flatten)]
    pub config: ContestConfig,
    pub problem_count: usize,
    /// Counts confirmed direct qualifiers only, excluding end-of-contest reserves.
    pub qualified_count: usize,
    pub pending_submissions: usize,
    /// Submissions standing as system errors to problems their contestant had
    /// not solved by then: a rejudge of one may change the slots, so the
    /// standings are not settled while there are any.
    pub system_errors: usize,
    pub problems: Vec<ProblemSlots>,
    pub rows: Vec<Standing>,
}

impl Standings {
    /// Drops what only staff may know: which submission earned each cell and
    /// slot.
    pub fn hide_submissions(&mut self) {
        let cells = self.rows.iter_mut().flat_map(|r| r.problems.values_mut());
        for cell in cells {
            cell.submission_id = None;
        }
        for award in self.problems.iter_mut().flat_map(|p| &mut p.awards) {
            award.submission_id = None;
        }
    }

    /// Orders the rows by `ranking` and ranks them: competition ranks when
    /// rows tie. [`calculate`] leaves them ranked by points.
    pub fn rank_by(&mut self, ranking: Ranking) {
        match ranking {
            Ranking::Points => {
                self.rows.sort_by_key(|r| {
                    (
                        r.disqualified,
                        std::cmp::Reverse(r.score),
                        r.last_credit,
                        r.user_id,
                    )
                });
                for (index, row) in self.rows.iter_mut().enumerate() {
                    row.rank = (!row.disqualified).then_some(index + 1);
                }
            }
            Ranking::Accepted => {
                self.rows
                    .sort_by_key(|r| (r.disqualified, std::cmp::Reverse(r.accepted), r.user_id));
                let mut previous: Option<(usize, usize)> = None;
                for (index, row) in self.rows.iter_mut().enumerate() {
                    if row.disqualified {
                        row.rank = None;
                        continue;
                    }
                    let rank = match previous {
                        Some((accepted, rank)) if accepted == row.accepted => rank,
                        _ => index + 1,
                    };
                    row.rank = Some(rank);
                    previous = Some((row.accepted, rank));
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Advancement {
    /// Sorted by user ID, without assigning afternoon seeds.
    pub direct_user_ids: Vec<i32>,
    /// Ordered by score, then the time and ID of the last scoring submission.
    pub reserve_user_ids: Vec<i32>,
    /// Positive when organizers must fill the remaining places, e.g. by a playoff.
    pub unfilled_slots: usize,
    /// Positive when more contestants qualified directly than there are
    /// places, a conflict organizers must resolve: every direct qualifier is
    /// listed, and no reserve advances.
    pub over_capacity: usize,
}

impl Standings {
    pub fn advancement(&self, contest_ended: bool) -> Option<Advancement> {
        if !contest_ended || self.pending_submissions != 0 {
            return None;
        }

        let (direct, reserves): (Vec<_>, Vec<_>) = self
            .rows
            .iter()
            .partition(|row| row.score >= self.config.solves_to_qualify);
        let places = self.config.advancement_slots;
        let available = places.saturating_sub(direct.len());
        let mut direct_user_ids: Vec<_> = direct.iter().map(|row| row.user_id).collect();
        direct_user_ids.sort_unstable();
        let mut reserves: Vec<_> = reserves.into_iter().filter(|row| row.score > 0).collect();
        reserves.sort_by_key(|row| (std::cmp::Reverse(row.score), row.last_credit, row.user_id));
        let reserve_user_ids: Vec<_> = reserves
            .into_iter()
            .take(available)
            .map(|row| row.user_id)
            .collect();
        Some(Advancement {
            unfilled_slots: available - reserve_user_ids.len(),
            over_capacity: direct_user_ids.len().saturating_sub(places),
            direct_user_ids,
            reserve_user_ids,
        })
    }
}

/// Conservative bounds over all possible AC/failure outcomes of pending work.
/// Possible owners reserve capacity until their results are known. A known AC
/// with room even under those reservations proves "owns this slot OR already
/// qualified". Proofs with enough total points therefore guarantee eligibility,
/// even when its exact credited problems or qualification time can still change.
struct Confirmation {
    possible_owners: Vec<HashSet<usize>>,
    certain_owners: Vec<HashSet<usize>>,
    possible_problems: Vec<HashSet<usize>>,
    proofs: Vec<HashSet<usize>>,
    points: Vec<usize>,
}

impl Confirmation {
    fn new(users: usize, problems: &[ProblemSlots]) -> Self {
        Self {
            possible_owners: vec![HashSet::new(); problems.len()],
            certain_owners: vec![HashSet::new(); problems.len()],
            possible_problems: vec![HashSet::new(); users],
            proofs: vec![HashSet::new(); users],
            points: problems.iter().map(|problem| problem.points).collect(),
        }
    }

    fn total_points(&self, problems: &HashSet<usize>) -> usize {
        problems.iter().map(|&problem| self.points[problem]).sum()
    }

    fn is_confirmed(&self, user: usize, config: &ContestConfig) -> bool {
        self.total_points(&self.proofs[user]) >= config.solves_to_qualify
    }

    fn verdict(&self, user: usize, config: &ContestConfig) -> Option<QualificationVerdict> {
        if self.is_confirmed(user, config) {
            Some(QualificationVerdict::Qualified)
        } else if self.total_points(&self.possible_problems[user]) >= config.solves_to_qualify {
            Some(QualificationVerdict::Pending)
        } else {
            None
        }
    }

    fn observe(&mut self, user: usize, problem: usize, accepted: bool, config: &ContestConfig) {
        if self.is_confirmed(user, config)
            || self.certain_owners[problem].len() >= config.slots_per_problem
        {
            return;
        }

        let other_owners = self.possible_owners[problem].len()
            - usize::from(self.possible_owners[problem].contains(&user));
        if accepted && other_owners < config.slots_per_problem {
            self.proofs[user].insert(problem);
            let other_points = self.total_points(&self.possible_problems[user])
                - if self.possible_problems[user].contains(&problem) {
                    self.points[problem]
                } else {
                    0
                };
            if other_points < config.solves_to_qualify {
                // Without this problem the contestant cannot already have
                // qualified, so its place really is occupied in every outcome.
                self.certain_owners[problem].insert(user);
            }
        }

        // Even a contestant at the displayed credit limit may need this place
        // if an earlier pending rival displaces one of their current credits.
        // Keep that possibility so uncertainty can propagate through other problems.
        self.possible_owners[problem].insert(user);
        self.possible_problems[user].insert(problem);
    }
}

/// Replay one snapshot of official results in submission order. All users and
/// problems must be included before any display filtering: their quotas interact.
/// No per-submission counters are persisted, so retries cannot consume extra slots
/// and an applied rejudge is reflected by replaying the new official results.
pub fn calculate(
    participants: Vec<Participant>,
    problems: Vec<Problem>,
    mut submissions: Vec<Submission>,
    config: &ContestConfig,
) -> Result<Standings, SdkError> {
    config.validate()?;
    for problem in &problems {
        ProblemConfig {
            points: problem.points,
        }
        .validate()?;
    }
    let mut rows: Vec<_> = participants
        .into_iter()
        .map(|p| Standing {
            rank: None,
            user_id: p.who.user_id,
            display_name: p.who.display_label().to_owned(),
            username: p.who.username,
            credited: 0,
            score: 0,
            accepted: 0,
            qualification_verdict: None,
            qualified_at_seconds: None,
            problems: BTreeMap::new(),
            disqualified: p.disqualified,
            disqualified_reason: p.disqualified_reason.filter(|_| p.disqualified),
            last_credit: None,
        })
        .collect();
    let user_indices: HashMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| (r.user_id, i))
        .collect();
    let mut problems: Vec<_> = problems
        .into_iter()
        .enumerate()
        .map(|(i, p)| ProblemSlots {
            problem_id: p.problem_id,
            points: p.points,
            label: p
                .label
                .filter(|label| !label.is_empty())
                .unwrap_or_else(|| {
                    // Use a numeric fallback after the alphabet is exhausted.
                    if i < 26 {
                        ((b'A' + i as u8) as char).to_string()
                    } else {
                        (i + 1).to_string()
                    }
                }),
            remaining: config.slots_per_problem,
            awards: Vec::new(),
        })
        .collect();
    let problem_indices: HashMap<_, _> = problems
        .iter()
        .enumerate()
        .map(|(i, p)| (p.problem_id, i))
        .collect();

    // Contest time to the millisecond. Submission id breaks exact timestamp ties
    // deterministically, independent of SQL row order or worker delivery order.
    submissions.sort_by_key(|s| (s.submitted_at_us, s.submission_id));
    let mut confirmation = Confirmation::new(rows.len(), &problems);
    let mut pending_submissions = 0;
    let mut system_errors = 0;
    for submission in submissions {
        let (Some(&user_index), Some(&problem_index)) = (
            user_indices.get(&submission.user_id),
            problem_indices.get(&submission.problem_id),
        ) else {
            continue;
        };
        // A disqualified contestant's results change nobody's slots, so the
        // advancement never waits for one either.
        let disqualified = rows[user_index].disqualified;
        if submission.pending && !disqualified {
            pending_submissions += 1;
        }
        if submission.system_error
            && !submission.pending
            && !disqualified
            && !rows[user_index]
                .problems
                .contains_key(&submission.problem_id)
        {
            system_errors += 1;
        }
        if !submission.accepted && !submission.pending {
            continue;
        }
        let row = &mut rows[user_index];
        // Only the first AC on each distinct problem matters for a contestant.
        if row.problems.contains_key(&submission.problem_id) {
            continue;
        }
        if !disqualified {
            confirmation.observe(
                user_index,
                problem_index,
                submission.accepted && !submission.pending,
                config,
            );
        }
        if submission.pending {
            continue;
        }
        let problem = &mut problems[problem_index];
        let time_seconds = submission.submitted_at_us.div_euclid(1_000_000);
        let status = if disqualified {
            CreditStatus::Disqualified
        } else if row.score >= config.solves_to_qualify {
            CreditStatus::AfterQualification
        } else if problem.remaining == 0 {
            CreditStatus::SlotsFull
        } else {
            CreditStatus::Credited
        };
        let slot = if status == CreditStatus::Credited {
            problem.awards.push(SlotAward {
                user_id: row.user_id,
                username: row.username.clone(),
                display_name: row.display_name.clone(),
                submission_id: Some(submission.submission_id),
                time_seconds,
            });
            problem.remaining -= 1;
            row.credited += 1;
            row.score += problem.points;
            row.last_credit = Some((submission.submitted_at_us, submission.submission_id));
            if row.score >= config.solves_to_qualify {
                row.qualified_at_seconds = Some(time_seconds);
            }
            Some(problem.awards.len())
        } else {
            None
        };
        row.accepted += 1;
        row.problems.insert(
            submission.problem_id,
            ProblemCell {
                status,
                submission_id: Some(submission.submission_id),
                time_seconds,
                slot,
            },
        );
    }

    for (index, row) in rows.iter_mut().enumerate() {
        row.qualification_verdict = confirmation.verdict(index, config);
        if row.qualification_verdict != Some(QualificationVerdict::Qualified) {
            row.qualified_at_seconds = None;
        }
    }

    let mut standings = Standings {
        config: config.clone(),
        problem_count: problems.len(),
        qualified_count: rows
            .iter()
            .filter(|r| r.qualification_verdict == Some(QualificationVerdict::Qualified))
            .count(),
        pending_submissions,
        system_errors,
        problems,
        rows,
    };
    // Order by displayed credit progress. Extra ACs after the credit limit do
    // not change this ordering or the time at which the threshold was reached.
    standings.rank_by(Ranking::Points);
    Ok(standings)
}

#[cfg(test)]
mod clock_tests {
    use broccoli_server_sdk::types::{ContestClock, ContestPause};

    use super::*;

    const START: i64 = 1_700_000_000_000;
    const MINUTE: i64 = 60_000;

    fn row(created_ms: i64) -> SubmissionRow {
        SubmissionRow {
            submission_id: 1,
            user_id: 2,
            problem_id: 3,
            created_ms,
            participant_time: Default::default(),
            status: SubmissionLifecycle::Judged,
            verdict: Some(Verdict::Accepted),
        }
    }

    /// A 60-minute contest paused from minute 10 to minute 30.
    fn paused_clock() -> ContestClock {
        ContestClock::new(
            START,
            START + 60 * MINUTE,
            vec![ContestPause {
                started_ms: START + 10 * MINUTE,
                ended_ms: Some(START + 30 * MINUTE),
            }],
        )
    }

    #[test]
    fn a_submission_after_a_pause_leaves_the_pause_out() {
        let at = row(START + 40 * MINUTE).on_clock(&paused_clock()).unwrap();
        assert_eq!(at.submitted_at_us, 20 * MINUTE * 1000);
        assert!(at.accepted);
    }

    #[test]
    fn a_submission_in_the_window_a_pause_moved_past_the_scheduled_end_counts() {
        let clock = paused_clock();
        let moved_end = START + 80 * MINUTE;
        assert_eq!(
            row(moved_end - 1)
                .on_clock(&clock)
                .map(|s| s.submitted_at_us),
            Some((60 * MINUTE - 1) * 1000)
        );
        assert!(row(moved_end).on_clock(&clock).is_some());
        assert!(row(moved_end + 1).on_clock(&clock).is_none());
    }

    #[test]
    fn a_late_contestant_counts_from_their_own_start_and_only_later_pauses() {
        // 30 minutes late: the pause from minute 10 to 30 came before their
        // start, so it moves nothing for them.
        let late = |created_ms| SubmissionRow {
            participant_time: broccoli_server_sdk::types::ParticipantTime {
                start_offset_ms: 30 * 60 * 1000,
                ..Default::default()
            },
            ..row(created_ms)
        };
        let clock = paused_clock();
        assert_eq!(
            late(START + 70 * MINUTE)
                .on_clock(&clock)
                .map(|s| s.submitted_at_us),
            Some(40 * MINUTE * 1000)
        );
        assert!(late(START + 29 * MINUTE).on_clock(&clock).is_none());
        assert!(late(START + 90 * MINUTE).on_clock(&clock).is_some());
        assert!(late(START + 90 * MINUTE + 1).on_clock(&clock).is_none());
    }

    #[test]
    fn a_submission_before_the_start_does_not_count() {
        assert!(row(START - 1).on_clock(&paused_clock()).is_none());
    }
}
