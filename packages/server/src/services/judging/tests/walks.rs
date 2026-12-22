//! Random walks over the judging transitions of one submission, on a real
//! database: every order in which claims, plugin writes, lost servers,
//! retries, rejudges, applies and discards may meet, and after every step the
//! rules that must hold whatever the order was. A walk is its seed, so a
//! failure names the steps that led to it and runs again the same.

use broccoli_server_sdk::types::{self as sdk, SubmissionUpdate};
use rand::SeedableRng;
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;

use super::*;

const WALKS: u64 = 24;
const STEPS: usize = 40;
const DISPATCH_RETRIES: u32 = 2;
const SYSTEM_ERROR_RETRIES: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Claim,
    ReportProgress,
    Finish(Outcome),
    FailDispatch(SystemErrorClass),
    LoseTheServer,
    ShutDownTheServer,
    RetrySystemErrors,
    ApplyFinalReplacements,
    Rejudge,
    DeferredRejudge,
    Apply { force: bool },
    Discard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Accepted,
    WrongAnswer,
    SystemError { stands: bool },
}

/// Each step, as often as it should come up beside the others.
const CHOICES: &[Step] = &[
    Step::Claim,
    Step::Claim,
    Step::Claim,
    Step::Claim,
    Step::ReportProgress,
    Step::Finish(Outcome::Accepted),
    Step::Finish(Outcome::Accepted),
    Step::Finish(Outcome::WrongAnswer),
    Step::Finish(Outcome::SystemError { stands: false }),
    Step::Finish(Outcome::SystemError { stands: false }),
    Step::Finish(Outcome::SystemError { stands: true }),
    Step::FailDispatch(SystemErrorClass::Judging),
    Step::FailDispatch(SystemErrorClass::HandBack),
    Step::FailDispatch(SystemErrorClass::Stands),
    Step::LoseTheServer,
    Step::ShutDownTheServer,
    Step::RetrySystemErrors,
    Step::RetrySystemErrors,
    Step::ApplyFinalReplacements,
    Step::ApplyFinalReplacements,
    Step::Rejudge,
    Step::DeferredRejudge,
    Step::Apply { force: false },
    Step::Apply { force: true },
    Step::Discard,
];

/// The values a write binds, typed as the columns they go to.
#[derive(Default)]
struct Bound(Vec<sea_orm::Value>);

impl SqlBindSink for Bound {
    fn bind_value(&mut self, value: serde_json::Value) -> String {
        use serde_json::Value;
        self.0.push(match value {
            Value::Null => None::<String>.into(),
            Value::String(text) => text.into(),
            Value::Number(n) => match n.as_i64() {
                Some(n) => i32::try_from(n).expect("an int column").into(),
                None => n.as_f64().into(),
            },
            other => panic!("no write binds {other}"),
        });
        format!("${}", self.0.len())
    }
}

/// `update` written as `host.submission.update` writes it: how many
/// judgements took it.
async fn write(db: &DatabaseConnection, update: SubmissionUpdate) -> u64 {
    let update = as_recorded("p", update, None).expect("the dispatch met no fault");
    let mut bound = Bound::default();
    let sql = judgement_write(&mut bound, &update).expect("the update sets something");
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        bound.0,
    ))
    .await
    .unwrap()
    .rows_affected()
}

/// The submission and its judgements, oldest first.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    submission: submission::Model,
    judgements: Vec<submission_judgement::Model>,
}

impl Seen {
    async fn read(db: &DatabaseConnection, sid: i32) -> Self {
        let mut judgements = submission_judgement::Entity::find()
            .filter(submission_judgement::Column::SubmissionId.eq(sid))
            .all(db)
            .await
            .unwrap();
        judgements.sort_by_key(|j| j.version);
        Self {
            submission: sub(db, sid).await,
            judgements,
        }
    }

    fn current(&self) -> &submission_judgement::Model {
        let mut current = self.judgements.iter().filter(|j| j.is_current);
        let one = current
            .next()
            .expect("a submission has a current judgement");
        assert!(current.next().is_none(), "one judgement is current");
        one
    }

    /// Whether the attempt a dispatch was claimed with is still the one its
    /// judgement waits for.
    fn awaits(&self, claimed: &submission_judgement::Model) -> bool {
        self.judgements
            .iter()
            .any(|j| j.id == claimed.id && j.judge_epoch == claimed.judge_epoch && !j.is_finalized)
    }

    /// The rules every state keeps.
    fn check(&self) {
        let s = &self.submission;
        let current = self.current();
        let mut epochs: Vec<i32> = self.judgements.iter().map(|j| j.judge_epoch).collect();
        epochs.sort_unstable();
        epochs.dedup();
        assert_eq!(
            epochs.len(),
            self.judgements.len(),
            "each epoch is one attempt's"
        );
        assert!(epochs.iter().all(|&e| e <= s.max_judge_epoch));

        for j in &self.judgements {
            assert_eq!(j.is_finalized, j.status.is_terminal(), "{j:?}");
            assert_eq!(j.is_finalized, j.finalized_at.is_some(), "{j:?}");
            assert_eq!(
                j.status == SubmissionStatus::Queued,
                j.owner_server_id.is_none() && !j.is_finalized,
                "{j:?}"
            );
            assert!(j.dispatch_retries <= DISPATCH_RETRIES as i32);
            assert!(!(j.is_current && j.apply_when_final), "{j:?}");
            // Every write scores the epoch it was dispatched under.
            if let Some(score) = j.score {
                assert_eq!(
                    score,
                    f64::from(j.judge_epoch),
                    "an attempt keeps its own score"
                );
            }
        }
        assert!(s.system_error_retries <= SYSTEM_ERROR_RETRIES as i32);

        // The submission shows its current judgement, or, while a system
        // error of it may still be retried, that it is being judged.
        let shows = (s.judge_epoch, s.status, s.verdict.clone(), s.score);
        let judged = (
            current.judge_epoch,
            current.status,
            current.verdict.clone(),
            current.score,
        );
        if shows != judged {
            let failed = current
                .status
                .ends_in_system_error(current.verdict == Some(Verdict::SystemError));
            assert!(
                failed && !current.error_stands && !s.status.is_terminal(),
                "shows {shows:?} for {judged:?}"
            );
        }
    }
}

struct Walk<'a> {
    db: &'a DatabaseConnection,
    sid: i32,
    seed: u64,
    rng: StdRng,
    /// Every attempt ever claimed: a lost one may still report late.
    claimed: Vec<submission_judgement::Model>,
    /// The steps taken so far.
    taken: Vec<Step>,
}

/// A failed walk says which it was and what led there.
impl Drop for Walk<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("walk {} failed after {:?}", self.seed, self.taken);
        }
    }
}

impl Walk<'_> {
    async fn claim(&mut self) {
        let units = claim_running_everything(self.db, "srv").await.units;
        self.claimed
            .extend(units.into_iter().map(|c| c.unit.judgement));
    }

    async fn finish(&self, claimed: &submission_judgement::Model, verdict: Outcome) -> u64 {
        let (verdict, stands) = match verdict {
            Outcome::Accepted => (sdk::Verdict::Accepted, false),
            Outcome::WrongAnswer => (sdk::Verdict::WrongAnswer, false),
            Outcome::SystemError { stands } => (sdk::Verdict::SystemError, stands),
        };
        write(
            self.db,
            SubmissionUpdate {
                status: Some(sdk::SubmissionStatus::Judged),
                verdict: Some(Some(verdict)),
                score: Some(f64::from(claimed.judge_epoch)),
                stands,
                ..SubmissionUpdate::new(self.sid, claimed.id, claimed.judge_epoch)
            },
        )
        .await
    }

    async fn lose_the_server(&self) {
        exec(
            self.db,
            "UPDATE submission_judgement SET lease_heartbeat_at = NOW() - INTERVAL '2 minutes' \
             WHERE lease_heartbeat_at IS NOT NULL",
        )
        .await;
        reclaim_abandoned(
            self.db,
            Unit::Judgement,
            Abandoned::LeaseLapsed { lease_ttl_secs: 60 },
            RetryBudget::new(DISPATCH_RETRIES),
            10,
        )
        .await
        .unwrap();
    }

    async fn retry_system_errors(&self) {
        retry_system_errors(
            self.db,
            RetryBudget::new(SYSTEM_ERROR_RETRIES),
            10,
            NO_TYPES,
        )
        .await
        .unwrap();
    }

    async fn take(&mut self, step: Step, before: &Seen) {
        let any_claimed = self.claimed.choose(&mut self.rng).cloned();
        let any_judgement = before.judgements.choose(&mut self.rng).unwrap().id;
        match (step, any_claimed) {
            (Step::Claim, _) => self.claim().await,
            (Step::ReportProgress, Some(claimed)) => {
                let update = SubmissionUpdate {
                    status: Some(sdk::SubmissionStatus::Running),
                    ..SubmissionUpdate::new(self.sid, claimed.id, claimed.judge_epoch)
                };
                let written = write(self.db, update).await;
                assert_eq!(written, u64::from(before.awaits(&claimed)));
            }
            (Step::Finish(verdict), Some(claimed)) => {
                let written = self.finish(&claimed, verdict).await;
                assert_eq!(written, u64::from(before.awaits(&claimed)));
            }
            (Step::FailDispatch(class), Some(claimed)) => {
                let failure = DispatchFailure {
                    class,
                    ..DispatchFailure::judging(HostCode::PluginError, "boom")
                };
                let (id, epoch) = (claimed.id, claimed.judge_epoch);
                let outcome = fail_dispatch(self.db, Unit::Judgement, id, epoch, &failure)
                    .await
                    .unwrap();
                assert_eq!(outcome != DispatchFailed::Stale, before.awaits(&claimed));
            }
            (Step::ReportProgress | Step::Finish(_) | Step::FailDispatch(_), None) => {}
            (Step::LoseTheServer, _) => self.lose_the_server().await,
            (Step::ShutDownTheServer, _) => {
                release_leases(self.db, "srv").await.unwrap();
            }
            (Step::RetrySystemErrors, _) => self.retry_system_errors().await,
            (Step::ApplyFinalReplacements, _) => {
                apply_final_replacements(self.db, 10).await.unwrap();
            }
            (Step::Rejudge, _) => {
                rejudge(self.db, self.sid, true).await;
            }
            (Step::DeferredRejudge, _) => {
                rejudge(self.db, self.sid, false).await;
            }
            (Step::Apply { force }, _) => {
                let txn = self.db.begin().await.unwrap();
                apply_judgement(&txn, self.sid, any_judgement, force)
                    .await
                    .unwrap();
                txn.commit().await.unwrap();
            }
            (Step::Discard, _) => {
                let txn = self.db.begin().await.unwrap();
                discard_judgement(&txn, self.sid, any_judgement, 1)
                    .await
                    .unwrap();
                txn.commit().await.unwrap();
            }
        }
    }

    /// Judges whatever is left as a healthy fleet would, and checks that
    /// nothing stays behind.
    async fn settle(&mut self) -> Seen {
        for _ in 0..4 {
            self.lose_the_server().await;
            self.claim().await;
            for claimed in &self.claimed {
                self.finish(claimed, Outcome::Accepted).await;
            }
            self.retry_system_errors().await;
            apply_final_replacements(self.db, 10).await.unwrap();
        }
        let settled = Seen::read(self.db, self.sid).await;
        settled.check();
        for j in &settled.judgements {
            assert!(j.is_finalized && !j.apply_when_final, "left behind: {j:?}");
        }
        assert!(settled.submission.status.is_terminal());
        settled
    }
}

#[tokio::test]
async fn whatever_order_judging_steps_meet_in_its_rules_hold() {
    let (_pg, db) = crate::test_support::postgres().await;
    for seed in 0..WALKS {
        let (s, _) = new_submission(&db).await;
        let mut walk = Walk {
            db: &db,
            sid: s.id,
            seed,
            rng: StdRng::seed_from_u64(seed),
            claimed: Vec::new(),
            taken: Vec::new(),
        };
        let mut before = Seen::read(&db, s.id).await;
        before.check();
        for _ in 0..STEPS {
            let step = *CHOICES.choose(&mut walk.rng).unwrap();
            walk.taken.push(step);
            walk.take(step, &before).await;
            let after = Seen::read(&db, s.id).await;
            after.check();
            assert!(after.submission.max_judge_epoch >= before.submission.max_judge_epoch);
            assert!(
                after.submission.status.is_terminal() || !before.submission.status.is_terminal(),
                "a result once shown is replaced, never taken back: {after:?}"
            );
            before = after;
        }
        walk.settle().await;
    }
}
