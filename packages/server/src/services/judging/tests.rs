//! Real-Postgres tests of the judging transitions.

mod walks;

use chrono::Utc;
use common::db::DatabaseConnection;
use common::worker::OperationFault;
use common::{DlqMessageType, SubmissionStatus, Verdict};

use crate::error::HostCode;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, PaginatorTrait,
    QueryFilter, Set, Statement, TransactionTrait,
};

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::unit::Reclaimed;
use super::*;
use crate::entity::{
    code_run, dead_letter_message, submission, submission_judgement, test_case_result,
};

/// Nothing loaded here.
const NO_TYPES: &crate::providers::Loaded = &crate::providers::Loaded {
    contest_types: std::collections::BTreeMap::new(),
    problem_types: std::collections::BTreeMap::new(),
    checker_formats: std::collections::BTreeMap::new(),
    languages: std::collections::BTreeMap::new(),
};

/// Ten rows, no in-flight cap.
const TEN: ClaimLimit = ClaimLimit {
    rows: 10,
    in_flight_cap: None,
};

/// The units `server` has in flight.
async fn in_flight(db: &DatabaseConnection, server: &str) -> i64 {
    let count = |table: &str| {
        format!(
            "(SELECT COUNT(*) FROM {table} WHERE owner_server_id = $1 AND status IN {})",
            common::StatusPhase::InFlight.sql_list()
        )
    };
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT ({} + {})::bigint AS n",
                count("submission_judgement"),
                count("code_run")
            ),
            [server.into()],
        ))
        .await
        .unwrap()
        .unwrap();
    row.try_get("", "n").unwrap()
}

/// A handle on `db`'s pool that counts the statements run through it.
fn counting(db: &DatabaseConnection) -> (DatabaseConnection, Arc<AtomicUsize>) {
    let statements = Arc::new(AtomicUsize::new(0));
    let mut counted = db.clone();
    let seen = Arc::clone(&statements);
    counted.set_metric_callback(move |_| {
        seen.fetch_add(1, Ordering::Relaxed);
    });
    (counted, statements)
}

/// The test user and problem, seeded on first use.
async fn owner_ids(db: &DatabaseConnection) -> (i32, i32) {
    use crate::entity::{problem, user};
    match (
        user::Entity::find().one(db).await.unwrap(),
        problem::Entity::find().one(db).await.unwrap(),
    ) {
        (Some(u), Some(p)) => (u.id, p.id),
        _ => crate::test_support::seed_user_and_problem(db).await,
    }
}

pub(crate) async fn new_submission(
    db: &DatabaseConnection,
) -> (submission::Model, submission_judgement::Model) {
    let (user_id, problem_id) = owner_ids(db).await;
    let txn = db.begin().await.unwrap();
    let created = create_submission(
        &txn,
        submission::ActiveModel {
            contest_type: Set("standard".into()),
            files: Set(serde_json::json!([])),
            language: Set("cpp".into()),
            user_id: Set(user_id),
            problem_id: Set(problem_id),
            created_at: Set(Utc::now()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    txn.commit().await.unwrap();
    created
}

async fn sub(db: &DatabaseConnection, id: i32) -> submission::Model {
    submission::Entity::find_by_id(id)
        .one(db)
        .await
        .unwrap()
        .unwrap()
}

async fn judgement(db: &DatabaseConnection, id: i32) -> submission_judgement::Model {
    submission_judgement::Entity::find_by_id(id)
        .one(db)
        .await
        .unwrap()
        .unwrap()
}

async fn exec(db: &DatabaseConnection, sql: &str) {
    db.execute_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .unwrap();
}

/// What a replica that runs every enabled plugin has loaded: each key an
/// enabled plugin's recorded governs lists, with that plugin.
async fn every_enabled(db: &DatabaseConnection) -> crate::providers::Loaded {
    let mut loaded = crate::providers::Loaded::default();
    for plugin in crate::entity::plugin::Entity::find()
        .filter(crate::entity::plugin::Column::IsEnabled.eq(true))
        .all(db)
        .await
        .unwrap()
    {
        let Some(governs) = plugin.governs else {
            continue;
        };
        let governs: crate::plugin_lifecycle::Governs = serde_json::from_value(governs).unwrap();
        for kind in crate::providers::KINDS {
            for key in governs.provides.keys(kind) {
                loaded
                    .of_mut(kind)
                    .entry(key.clone())
                    .or_default()
                    .push(plugin.id.clone());
            }
        }
    }
    loaded
}

/// Records `server` as a live replica that has `loaded` loaded.
async fn live(db: &DatabaseConnection, server: &str, loaded: &crate::providers::Loaded) {
    exec(
        db,
        &format!(
            "INSERT INTO plugin_replica (server_id, plugins, provides, state_at, heartbeat_at) \
             VALUES ('{server}', '{{}}', '{}', NOW(), NOW()) \
             ON CONFLICT (server_id) DO UPDATE SET provides = EXCLUDED.provides, \
                                                   heartbeat_at = NOW()",
            serde_json::to_string(loaded).unwrap()
        ),
    )
    .await;
}

/// Records `server` as a live replica running every enabled plugin, and
/// returns what it has loaded.
async fn running_everything(db: &DatabaseConnection, server: &str) -> crate::providers::Loaded {
    let loaded = every_enabled(db).await;
    live(db, server, &loaded).await;
    loaded
}

/// What `server`, live and running every enabled plugin, claims.
async fn claim_running_everything(
    db: &DatabaseConnection,
    server: &str,
) -> Claimed<ClaimedJudgement> {
    let loaded = running_everything(db, server).await;
    claim_judgements(db, server, TEN, &loaded).await.unwrap()
}

async fn claim_one(db: &DatabaseConnection, server: &str) -> ClaimedJudgement {
    let mut claimed = claim_running_everything(db, server).await.units;
    assert_eq!(claimed.len(), 1, "exactly one judgement is claimable");
    claimed.remove(0).unit
}

/// A dispatch of judgement `j`, live in `live` while it is held.
fn dispatch_of(live: &LiveDispatches, j: &submission_judgement::Model) -> Dispatch {
    Dispatch::new(
        "p",
        live.enter(
            DispatchedUnit::Judgement {
                submission_id: j.submission_id,
                judgement_id: j.id,
                judge_epoch: j.judge_epoch,
            },
            true,
        ),
        DispatchFaults::default(),
    )
}

async fn add_result(db: &DatabaseConnection, j: &submission_judgement::Model) {
    test_case_result::ActiveModel {
        submission_id: Set(j.submission_id),
        judgement_id: Set(j.id),
        judge_epoch: Set(j.judge_epoch),
        verdict: Set(Verdict::Accepted),
        score: Set(1.0),
        created_at: Set(Utc::now()),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap();
}

async fn results(db: &DatabaseConnection, judgement_id: i32) -> u64 {
    test_case_result::Entity::find()
        .filter(test_case_result::Column::JudgementId.eq(judgement_id))
        .count(db)
        .await
        .unwrap()
}

async fn rejudge(
    db: &DatabaseConnection,
    sid: i32,
    immediate: bool,
) -> submission_judgement::Model {
    let txn = db.begin().await.unwrap();
    let open = if immediate {
        OpenJudgement::Rejudge {
            triggered_by_user_id: 1,
            target_worker_id: None,
        }
    } else {
        OpenJudgement::DeferredRejudge {
            triggered_by_user_id: 1,
            target_worker_id: None,
        }
    };
    let (_, j) = open_judgement(&txn, sid, open).await.unwrap().unwrap();
    txn.commit().await.unwrap();
    j
}

async fn finish(db: &DatabaseConnection, j: &submission_judgement::Model, verdict: Verdict) {
    exec(
        db,
        &format!(
            "UPDATE submission_judgement SET status = 'Judged', verdict = '{verdict}', \
             is_finalized = TRUE, finalized_at = NOW() WHERE id = {}",
            j.id
        ),
    )
    .await;
}

#[tokio::test]
async fn a_new_submission_is_queued_with_its_first_judgement() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j) = new_submission(&db).await;
    assert_eq!(s.status, SubmissionStatus::Queued);
    assert!(j.is_current);
    assert_eq!(j.version, 1);
    assert_eq!(j.status, SubmissionStatus::Queued);
    assert_eq!(j.judge_epoch, s.judge_epoch);
    assert_eq!(j.owner_server_id, None);
}

#[tokio::test]
async fn claiming_puts_the_judgement_in_flight_and_the_submission_follows() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j) = new_submission(&db).await;

    let claimed = claim_one(&db, "srv-a").await;
    assert_eq!(claimed.judgement.id, j.id);
    assert_eq!(claimed.submission.id, s.id);
    assert_eq!(claimed.judgement.status, SubmissionStatus::Pending);
    assert_eq!(claimed.judgement.owner_server_id.as_deref(), Some("srv-a"));
    assert!(claimed.judgement.lease_heartbeat_at.is_some());
    assert!(claimed.judgement.leased_at.is_some());
    assert_eq!(sub(&db, s.id).await.status, SubmissionStatus::Pending);
    assert!(
        claim_judgements(&db, "srv-b", TEN, NO_TYPES)
            .await
            .unwrap()
            .units
            .is_empty(),
        "a claimed judgement is not claimed again"
    );
    assert_eq!(in_flight(&db, "srv-a").await, 1);
}

/// A claim is one statement (after the `SET LOCAL` that turns JIT off in its
/// transaction, `providers::JitOff`): it returns each judgement with what its
/// dispatch reads of the submission and what the claim's metrics record, so
/// no second statement can fail between the claim committing and the
/// dispatch starting.
#[tokio::test]
async fn a_claim_is_one_statement_that_returns_what_dispatch_needs() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j) = new_submission(&db).await;
    let (counted, statements) = counting(&db);

    let claimed = claim_judgements(&counted, "srv", TEN, NO_TYPES)
        .await
        .unwrap();
    assert_eq!(statements.load(Ordering::Relaxed), 2);
    let [claim] = &claimed.units[..] else {
        panic!("one judgement claimed: {claimed:?}");
    };
    assert_eq!(claim.unit.judgement.id, j.id);
    assert_eq!(claim.unit.submission.id, s.id);
    assert_eq!(claim.unit.submission.problem_id, s.problem_id);
    assert_eq!(claim.unit.submission.language, "cpp");
    assert_eq!(claim.unit.submission.contest_type, "standard");
    assert_eq!(claim.problem_type, "standard");
    assert!(claim.queued_secs >= 0.0);
    assert!(claimed.plugin_config_epoch.is_some());

    let (counted, statements) = counting(&db);
    let none = claim_judgements(&counted, "srv", TEN, NO_TYPES)
        .await
        .unwrap();
    assert!(none.units.is_empty() && none.plugin_config_epoch.is_none());
    assert_eq!(statements.load(Ordering::Relaxed), 2);
}

/// Under an in-flight cap the claim counts what the server has in flight in
/// the same statement, takes no more than the room left, and says what room
/// that was.
#[tokio::test]
async fn a_capped_claim_takes_only_the_room_the_cap_leaves() {
    let (_pg, db) = crate::test_support::postgres().await;
    for _ in 0..3 {
        new_submission(&db).await;
    }
    new_code_run(&db).await;
    let capped = |cap| ClaimLimit {
        rows: 10,
        in_flight_cap: Some(cap),
    };
    assert_eq!(
        claim_code_runs(&db, "srv", TEN, NO_TYPES)
            .await
            .unwrap()
            .units
            .len(),
        1
    );

    let claimed = claim_judgements(&db, "srv", capped(3), NO_TYPES)
        .await
        .unwrap();
    assert_eq!(claimed.cap_room, Some(2), "the code run counts");
    assert_eq!(claimed.units.len(), 2);
    let full = claim_judgements(&db, "srv", capped(3), NO_TYPES)
        .await
        .unwrap();
    assert_eq!(full.cap_room, Some(0));
    assert!(full.units.is_empty());
    assert_eq!(
        claim_judgements(&db, "other", capped(3), NO_TYPES)
            .await
            .unwrap()
            .cap_room,
        Some(3),
        "another server's work does not count"
    );
}

/// A claim whose dispatch never starts goes back to `Queued` spending no
/// retry, and only the given rows this server owns move.
#[tokio::test]
async fn a_claim_that_never_dispatched_is_handed_back_without_spending_a_retry() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _) = new_submission(&db).await;
    let claimed = claim_one(&db, "srv").await;
    new_submission(&db).await;
    let other = claim_one(&db, "srv").await;

    assert_eq!(
        super::unit::release_claimed(&db, Unit::Judgement, "elsewhere", &[claimed.judgement.id])
            .await
            .unwrap(),
        0,
        "another server's claim is not released"
    );
    assert_eq!(
        super::unit::release_claimed(&db, Unit::Judgement, "srv", &[claimed.judgement.id])
            .await
            .unwrap(),
        1
    );
    let j = judgement(&db, claimed.judgement.id).await;
    assert_eq!(j.status, SubmissionStatus::Queued);
    assert_eq!(j.owner_server_id, None);
    assert_eq!(j.dispatch_retries, claimed.judgement.dispatch_retries);
    assert_eq!(sub(&db, s.id).await.status, SubmissionStatus::Queued);
    assert_eq!(
        judgement(&db, other.judgement.id).await.status,
        SubmissionStatus::Pending
    );
}

#[tokio::test]
async fn a_deferred_rejudge_is_claimed_without_touching_the_submission() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    claim_one(&db, "srv-a").await;
    finish(&db, &j1, Verdict::Accepted).await;
    mirror_status(&db, s.id).await;

    let deferred = rejudge(&db, s.id, false).await;
    assert!(!deferred.is_current);
    assert_ne!(deferred.judge_epoch, j1.judge_epoch, "epochs are unique");
    let claimed = claim_one(&db, "srv-a").await;
    assert_eq!(claimed.judgement.id, deferred.id);
    assert_eq!(sub(&db, s.id).await.status, SubmissionStatus::Judged);
}

/// Rewrites the submission cache from its current judgement, as every
/// transition does; for tests that move a judgement by hand.
async fn mirror_status(db: &DatabaseConnection, sid: i32) {
    super::unit::mirror_current(db, sid).await.unwrap();
}

/// The submission's result as a contest plugin's board reads it: the
/// submission row, when it holds its standing result
/// (`broccoli_server_sdk::contest::standing_result`), and the judgement the
/// plugins join their own results on (the current one).
async fn standing(db: &DatabaseConnection, sid: i32) -> (Option<String>, i32) {
    let verdict: Option<String> = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT s.verdict::text AS verdict FROM submission s WHERE s.id = $1 AND {}",
                broccoli_server_sdk::contest::standing_result("s")
            ),
            [sid.into()],
        ))
        .await
        .unwrap()
        .map(|row| row.try_get("", "verdict").unwrap());
    let current = submission_judgement::Entity::find()
        .filter(submission_judgement::Column::SubmissionId.eq(sid))
        .filter(submission_judgement::Column::IsCurrent.eq(true))
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .id;
    (verdict, current)
}

#[tokio::test]
async fn a_rejudge_keeps_the_standing_result_until_its_new_judgement_is_final() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    claim_one(&db, "srv-a").await;
    finish(&db, &j1, Verdict::Accepted).await;
    mirror_status(&db, s.id).await;

    let j2 = rejudge(&db, s.id, true).await;
    assert_eq!(
        standing(&db, s.id).await,
        (Some(Verdict::Accepted.to_string()), j1.id),
        "while the rejudge is queued the board reads the accepted result"
    );
    let claimed = claim_one(&db, "srv-a").await;
    assert_eq!(claimed.judgement.id, j2.id);
    assert_eq!(
        standing(&db, s.id).await,
        (Some(Verdict::Accepted.to_string()), j1.id),
        "while the rejudge is judged the board reads the accepted result"
    );

    finish(&db, &j2, Verdict::WrongAnswer).await;
    assert_eq!(
        apply_when_final(&db, j2.id)
            .await
            .unwrap()
            .map(|(sid, _)| sid),
        Some(s.id)
    );
    assert_eq!(
        standing(&db, s.id).await,
        (Some(Verdict::WrongAnswer.to_string()), j2.id),
        "once the rejudge is final its verdict replaces the accepted one"
    );
    let old = judgement(&db, j1.id).await;
    assert!(!old.is_current);
    assert_eq!(old.verdict, Some(Verdict::Accepted), "kept as history");
    assert!(!judgement(&db, j2.id).await.apply_when_final);
    assert_eq!(apply_when_final(&db, j2.id).await.unwrap(), None);
}

/// A replacement finalized by any path is applied by the scan; one a later
/// rejudge took over never is, and that rejudge replaces the result instead.
#[tokio::test]
async fn a_later_rejudge_takes_over_and_the_scan_applies_whichever_is_final() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    claim_one(&db, "srv-a").await;
    finish(&db, &j1, Verdict::Accepted).await;
    mirror_status(&db, s.id).await;

    let first = rejudge(&db, s.id, true).await;
    let second = rejudge(&db, s.id, true).await;
    let first = judgement(&db, first.id).await;
    assert_eq!(first.status, SubmissionStatus::Superseded);
    assert!(!first.apply_when_final);
    assert_eq!(standing(&db, s.id).await.1, j1.id);

    finish(&db, &second, Verdict::WrongAnswer).await;
    assert_eq!(apply_final_replacements(&db, 10).await.unwrap().len(), 1);
    assert_eq!(
        standing(&db, s.id).await,
        (Some(Verdict::WrongAnswer.to_string()), second.id)
    );
    assert!(apply_final_replacements(&db, 10).await.unwrap().is_empty());
}

/// A replacement that ends in a system error the retry may take back is not
/// final: the result it would replace stays while the retry judges it again.
#[tokio::test]
async fn a_replacement_ending_in_a_retryable_system_error_is_retried_before_it_applies() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    claim_one(&db, "srv-a").await;
    finish(&db, &j1, Verdict::Accepted).await;
    mirror_status(&db, s.id).await;

    let j2 = rejudge(&db, s.id, true).await;
    claim_one(&db, "srv-a").await;
    exec(
        &db,
        &format!(
            "UPDATE submission_judgement SET status = 'SystemError', \
             is_finalized = TRUE, finalized_at = NOW() WHERE id = {}",
            j2.id
        ),
    )
    .await;
    assert!(apply_final_replacements(&db, 10).await.unwrap().is_empty());
    assert_eq!(standing(&db, s.id).await.1, j1.id);

    let pass = retry_system_errors(&db, RetryBudget::new(3), 10, NO_TYPES)
        .await
        .unwrap();
    assert_eq!(pass.requeued, 1);
    assert!(pass.confirmed.is_empty());
    let retried = judgement(&db, j2.id).await;
    assert_eq!(retried.status, SubmissionStatus::Queued);
    assert!(retried.apply_when_final);
    assert_eq!(
        standing(&db, s.id).await,
        (Some(Verdict::Accepted.to_string()), j1.id)
    );
}

/// Until the retry decides a replacement's system error, an operator can
/// neither make it the submission's result nor discard it; once the error
/// stands, it is a result like any other.
#[tokio::test]
async fn an_undecided_replacement_is_neither_applied_nor_discarded_by_hand() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    claim_one(&db, "srv-a").await;
    finish(&db, &j1, Verdict::Accepted).await;
    mirror_status(&db, s.id).await;
    let j2 = rejudge(&db, s.id, true).await;
    claim_one(&db, "srv-a").await;
    exec(
        &db,
        &format!(
            "UPDATE submission_judgement SET status = 'SystemError', \
             is_finalized = TRUE, finalized_at = NOW() WHERE id = {}",
            j2.id
        ),
    )
    .await;

    let txn = db.begin().await.unwrap();
    assert!(matches!(
        apply_judgement(&txn, s.id, j2.id, false).await.unwrap(),
        ApplyJudgement::NotFinalized
    ));
    assert!(matches!(
        super::discard_judgement(&txn, s.id, j2.id, 1)
            .await
            .unwrap(),
        super::DiscardJudgement::NotFinalized
    ));
    txn.rollback().await.unwrap();

    exec(
        &db,
        &format!(
            "UPDATE submission_judgement SET error_stands = TRUE WHERE id = {}",
            j2.id
        ),
    )
    .await;
    let txn = db.begin().await.unwrap();
    assert!(matches!(
        apply_judgement(&txn, s.id, j2.id, false).await.unwrap(),
        ApplyJudgement::Applied { .. }
    ));
}

/// A dispatch that fails while a rejudge supersedes its judgement leaves it
/// superseded: handing it back waits for the rejudge, then finds nothing to
/// hand back, and only the rejudge is judged.
#[tokio::test]
async fn a_judgement_superseded_while_it_is_handed_back_stays_superseded() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _) = new_submission(&db).await;
    let claimed = claim_one(&db, "srv-a").await.judgement;

    let rejudging = lock_submission(&db, s.id).await;
    let failing = tokio::spawn({
        let (db, id, epoch) = (db.clone(), claimed.id, claimed.judge_epoch);
        async move {
            let lost = DispatchFailure::from(super::fault::Recorded {
                fault: DispatchFault::DatabaseUnavailable,
                message: "the database is lost".into(),
            });
            fail_dispatch(&db, Unit::Judgement, id, epoch, &lost)
                .await
                .unwrap()
        }
    });
    until_blocked_on_a_lock(&db).await;
    let (_, later) = open_judgement(
        &rejudging,
        s.id,
        OpenJudgement::Rejudge {
            triggered_by_user_id: 1,
            target_worker_id: None,
        },
    )
    .await
    .unwrap()
    .unwrap();
    rejudging.commit().await.unwrap();

    assert_eq!(failing.await.unwrap(), DispatchFailed::Stale);
    let old = judgement(&db, claimed.id).await;
    assert_eq!(old.status, SubmissionStatus::Superseded);
    assert!(!old.is_current);
    assert_eq!(claim_one(&db, "srv-a").await.judgement.id, later.id);
}

/// A rejudge of a submission still being judged has no result to keep: it
/// becomes current at once and supersedes the attempt in flight.
#[tokio::test]
async fn a_rejudge_of_a_submission_without_a_result_becomes_current_at_once() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    claim_one(&db, "srv-a").await;

    let j2 = rejudge(&db, s.id, true).await;
    assert!(j2.is_current);
    assert!(!j2.apply_when_final);
    assert_eq!(
        judgement(&db, j1.id).await.status,
        SubmissionStatus::Superseded
    );
}

/// Waits until a session of `db` waits on a lock, as a transition blocked
/// on the submission row does.
async fn until_blocked_on_a_lock(db: &DatabaseConnection) {
    for _ in 0..200 {
        let row = db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT COUNT(*)::bigint AS n FROM pg_stat_activity \
                 WHERE datname = current_database() AND wait_event_type = 'Lock'"
                    .to_string(),
            ))
            .await
            .unwrap()
            .unwrap();
        if row.try_get::<i64>("", "n").unwrap() > 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("no session waits on a lock");
}

/// Locks submission `sid` in a transaction of its own, as every judgement
/// transition does first.
async fn lock_submission(db: &DatabaseConnection, sid: i32) -> common::db::DatabaseTransaction {
    let txn = db.begin().await.unwrap();
    txn.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT 1 FROM submission WHERE id = $1 FOR NO KEY UPDATE",
        [sid.into()],
    ))
    .await
    .unwrap();
    txn
}

/// A judged submission whose result a rejudge is replacing, the replacement
/// final with a wrong answer: (submission, its accepted judgement, the
/// replacement).
async fn final_replacement(
    db: &DatabaseConnection,
) -> (
    submission::Model,
    submission_judgement::Model,
    submission_judgement::Model,
) {
    let (s, j1) = new_submission(db).await;
    claim_one(db, "srv-a").await;
    finish(db, &j1, Verdict::Accepted).await;
    mirror_status(db, s.id).await;
    let replacement = rejudge(db, s.id, true).await;
    claim_one(db, "srv-a").await;
    finish(db, &replacement, Verdict::WrongAnswer).await;
    (s, j1, replacement)
}

/// Two appliers of one final replacement (each replica's scan, and the end
/// of its dispatch) apply it once: the one that waited on the submission
/// lock finds it applied, and fires nothing.
#[tokio::test]
async fn a_replacement_two_appliers_race_for_is_applied_once() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _, replacement) = final_replacement(&db).await;

    let first = lock_submission(&db, s.id).await;
    let second = tokio::spawn({
        let db = db.clone();
        async move { apply_when_final(&db, replacement.id).await.unwrap() }
    });
    until_blocked_on_a_lock(&db).await;
    let ApplyJudgement::Applied { .. } = apply_judgement(&first, s.id, replacement.id, false)
        .await
        .unwrap()
    else {
        panic!("applied");
    };
    first
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE submission_judgement SET apply_when_final = FALSE WHERE id = $1",
            [replacement.id.into()],
        ))
        .await
        .unwrap();
    first.commit().await.unwrap();
    let applied_epoch = sub(&db, s.id).await.max_judge_epoch;

    assert_eq!(
        second.await.unwrap(),
        None,
        "the second applier applies nothing"
    );
    assert_eq!(
        sub(&db, s.id).await.max_judge_epoch,
        applied_epoch,
        "no second apply, so no second after-judging event"
    );
    assert_eq!(
        standing(&db, s.id).await,
        (Some(Verdict::WrongAnswer.to_string()), replacement.id)
    );
}

/// A final replacement that a later rejudge withdraws while its applier
/// waits on the submission lock is never applied: the result it would have
/// replaced stays until the later rejudge replaces it.
#[tokio::test]
async fn a_replacement_withdrawn_while_its_applier_waits_is_never_applied() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1, replacement) = final_replacement(&db).await;

    let rejudging = lock_submission(&db, s.id).await;
    let applier = tokio::spawn({
        let db = db.clone();
        async move { apply_when_final(&db, replacement.id).await.unwrap() }
    });
    until_blocked_on_a_lock(&db).await;
    let (_, later) = open_judgement(
        &rejudging,
        s.id,
        OpenJudgement::Rejudge {
            triggered_by_user_id: 1,
            target_worker_id: None,
        },
    )
    .await
    .unwrap()
    .unwrap();
    rejudging.commit().await.unwrap();

    assert_eq!(applier.await.unwrap(), None);
    assert_eq!(
        standing(&db, s.id).await,
        (Some(Verdict::Accepted.to_string()), j1.id),
        "the withdrawn replacement's result never shows"
    );
    assert!(judgement(&db, later.id).await.apply_when_final);
}

/// The judgement a submission already shows is not applied again, so its
/// result gets no second after-judging event.
#[tokio::test]
async fn applying_the_current_judgement_is_refused() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    claim_one(&db, "srv").await;
    finish(&db, &j1, Verdict::Accepted).await;
    mirror_status(&db, s.id).await;

    let txn = db.begin().await.unwrap();
    assert!(matches!(
        apply_judgement(&txn, s.id, j1.id, false).await.unwrap(),
        ApplyJudgement::AlreadyCurrent
    ));
}

/// Live submissions are claimed before a rejudge's replacement, and a
/// replacement before a deferred rejudge: a bulk rejudge never queues new
/// submissions behind it.
#[tokio::test]
async fn live_submissions_are_claimed_before_replacements_and_deferred_rejudges() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (replacement, deferred, live) = queued_rejudges_and_live(&db).await;
    let loaded = running_everything(&db, "srv-a").await;
    let one = ClaimLimit {
        rows: 1,
        in_flight_cap: None,
    };
    let mut order = Vec::new();
    for _ in 0..3 {
        let mut claimed = claim_judgements(&db, "srv-a", one, &loaded)
            .await
            .unwrap()
            .units;
        assert_eq!(claimed.len(), 1);
        order.push(claimed.remove(0).unit.judgement.id);
    }
    assert_eq!(
        order,
        vec![live.id, replacement.id, deferred.id],
        "live work first, though the rejudges arrived before it"
    );
}

/// A claim pass's rejudge share takes only rejudges, replacements first,
/// however much live work waits.
#[tokio::test]
async fn the_rejudge_share_takes_only_rejudges() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (replacement, deferred, live) = queued_rejudges_and_live(&db).await;
    let loaded = running_everything(&db, "srv-a").await;
    let claimed: Vec<i32> = claim_rejudges(&db, "srv-a", TEN, &loaded)
        .await
        .unwrap()
        .units
        .into_iter()
        .map(|c| c.unit.judgement.id)
        .collect();
    assert_eq!(claimed, vec![replacement.id, deferred.id]);
    let rest: Vec<i32> = claim_judgements(&db, "srv-a", TEN, &loaded)
        .await
        .unwrap()
        .units
        .into_iter()
        .map(|c| c.unit.judgement.id)
        .collect();
    assert_eq!(rest, vec![live.id]);
}

/// Two judged submissions, then a replacement rejudge of the first, a
/// deferred rejudge of the second and a new live submission, queued in that
/// order.
async fn queued_rejudges_and_live(
    db: &DatabaseConnection,
) -> (
    submission_judgement::Model,
    submission_judgement::Model,
    submission_judgement::Model,
) {
    let mut judged = Vec::new();
    for _ in 0..2 {
        let (s, j) = new_submission(db).await;
        claim_one(db, "srv-a").await;
        finish(db, &j, Verdict::Accepted).await;
        mirror_status(db, s.id).await;
        judged.push(s);
    }
    let replacement = rejudge(db, judged[0].id, true).await;
    let deferred = rejudge(db, judged[1].id, false).await;
    let (_, live) = new_submission(db).await;
    (replacement, deferred, live)
}

/// A replacement judged on inputs the problem has changed since is judged
/// again on the current ones, still replacing the result once final,
/// instead of being dropped.
#[tokio::test]
async fn a_replacement_judged_on_changed_inputs_is_judged_again() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1, replacement) = final_replacement(&db).await;
    exec(
        &db,
        &format!(
            "UPDATE problem SET time_limit = time_limit + 1 WHERE id = {}",
            s.problem_id
        ),
    )
    .await;

    assert_eq!(apply_when_final(&db, replacement.id).await.unwrap(), None);
    let again = judgement(&db, replacement.id).await;
    assert_eq!(again.status, SubmissionStatus::Queued);
    assert!(!again.is_finalized && !again.is_current);
    assert!(again.apply_when_final, "it still replaces the result");
    assert!(again.judge_epoch > replacement.judge_epoch, "a fresh epoch");
    assert_eq!(
        standing(&db, s.id).await,
        (Some(Verdict::Accepted.to_string()), j1.id)
    );
}

/// A replacement whose system error stands is no result: it is withdrawn,
/// the result it would have replaced stays current, and a dead letter tells
/// an admin the rejudge failed for the submission. This holds whether its
/// dispatch failed before it read the inputs (it carries no inputs version)
/// or after, and it is never queued again outside the retry budget it spent.
#[tokio::test]
async fn a_replacement_whose_system_error_stands_is_withdrawn_and_reported() {
    for stamped in [false, true] {
        let (_pg, db) = crate::test_support::postgres().await;
        let (s, j1) = new_submission(&db).await;
        claim_one(&db, "srv-a").await;
        finish(&db, &j1, Verdict::Accepted).await;
        mirror_status(&db, s.id).await;
        let replacement = rejudge(&db, s.id, true).await;
        claim_one(&db, "srv-a").await;
        exec(
            &db,
            &format!(
                "UPDATE problem SET time_limit = time_limit + 1 WHERE id = {}",
                s.problem_id
            ),
        )
        .await;
        let inputs = if stamped {
            format!(
                "(SELECT inputs_version FROM problem WHERE id = {})",
                s.problem_id
            )
        } else {
            "0".to_string()
        };
        exec(
            &db,
            &format!(
                "UPDATE submission_judgement SET status = 'SystemError', error_stands = TRUE, \
                 error_code = 'CHECKER_FAILED', is_finalized = TRUE, finalized_at = NOW(), \
                 inputs_version = {inputs} WHERE id = {}",
                replacement.id
            ),
        )
        .await;

        assert_eq!(apply_when_final(&db, replacement.id).await.unwrap(), None);
        assert_eq!(
            standing(&db, s.id).await,
            (Some(Verdict::Accepted.to_string()), j1.id),
            "the accepted result stays (stamped: {stamped})"
        );
        let withdrawn = judgement(&db, replacement.id).await;
        assert!(!withdrawn.apply_when_final && !withdrawn.is_current);
        assert_eq!(
            withdrawn.status,
            SubmissionStatus::SystemError,
            "kept as history"
        );
        let letter = dead_letter_message::Entity::find()
            .filter(
                dead_letter_message::Column::MessageId
                    .eq(crate::dlq::DlqSubject::Judgement(replacement.id).message_id()),
            )
            .one(&db)
            .await
            .unwrap()
            .expect("the failed rejudge is dead-lettered");
        assert!(!letter.resolved);
        assert_eq!(letter.submission_id, Some(s.id));
        assert_eq!(letter.error_code, "REJUDGE_FAILED");
        assert!(apply_final_replacements(&db, 10).await.unwrap().is_empty());
        assert_eq!(
            judgement(&db, replacement.id).await.status,
            SubmissionStatus::SystemError
        );
    }
}

/// A submission's result may still change while a replacement of it
/// waits, though the result it shows is terminal: a board after the contest
/// keeps reading it as live until the replacement is applied.
#[tokio::test]
async fn a_result_a_replacement_waits_to_replace_may_still_change() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _, replacement) = final_replacement(&db).await;
    let may_change = |db: DatabaseConnection| async move {
        db.query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT {} AS c",
                broccoli_server_sdk::contest::results_may_change_in("s.id = $1")
            ),
            [s.id.into()],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get::<bool>("", "c")
        .unwrap()
    };
    assert!(standing(&db, s.id).await.0.is_some(), "it shows a result");
    assert!(may_change(db.clone()).await);
    apply_when_final(&db, replacement.id).await.unwrap();
    assert!(!may_change(db.clone()).await);
}

/// An admin's apply is the submission's result: it withdraws a replacement
/// still waiting, and a replacement the admin applies no longer waits.
#[tokio::test]
async fn a_manual_apply_withdraws_waiting_replacements() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    claim_one(&db, "srv-a").await;
    finish(&db, &j1, Verdict::Accepted).await;
    mirror_status(&db, s.id).await;
    let deferred = rejudge(&db, s.id, false).await;
    claim_one(&db, "srv-a").await;
    finish(&db, &deferred, Verdict::WrongAnswer).await;
    let replacement = rejudge(&db, s.id, true).await;

    let txn = db.begin().await.unwrap();
    assert!(matches!(
        apply_judgement(&txn, s.id, deferred.id, false)
            .await
            .unwrap(),
        ApplyJudgement::Applied { .. }
    ));
    txn.commit().await.unwrap();
    let withdrawn = judgement(&db, replacement.id).await;
    assert!(!withdrawn.apply_when_final);
    assert_eq!(withdrawn.status, SubmissionStatus::Superseded);

    let replacement = rejudge(&db, s.id, true).await;
    claim_one(&db, "srv-a").await;
    finish(&db, &replacement, Verdict::Accepted).await;
    let txn = db.begin().await.unwrap();
    assert!(matches!(
        apply_judgement(&txn, s.id, replacement.id, false)
            .await
            .unwrap(),
        ApplyJudgement::Applied { .. }
    ));
    txn.commit().await.unwrap();
    assert!(!judgement(&db, replacement.id).await.apply_when_final);
}

/// A replacement dead-lettered when it spent its retries, then judged after
/// all, resolves its letter once its result is the submission's.
#[tokio::test]
async fn an_applied_replacement_resolves_its_dead_letter() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _, replacement) = final_replacement(&db).await;
    crate::dlq::DlqService::new(&db)
        .dead_letter(
            crate::dlq::DlqSubject::Judgement(replacement.id),
            Some(s.id),
            serde_json::json!({}),
            common::DlqErrorCode::MaxRetriesExceeded,
            "spent its retries",
        )
        .await
        .unwrap();

    apply_when_final(&db, replacement.id).await.unwrap();
    let letter = dead_letter_message::Entity::find()
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert!(letter.resolved);
}

/// The letter of a rejudge that failed is settled by a later rejudge of the
/// submission whose verdict stands and becomes its result; a letter of
/// another kind about an earlier judgement is not.
#[tokio::test]
async fn a_later_result_resolves_the_letters_of_failed_rejudges() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1, replacement) = final_replacement(&db).await;
    for (code, judgement_id) in [
        (common::DlqErrorCode::RejudgeFailed, j1.id),
        (common::DlqErrorCode::MaxRetriesExceeded, j1.id + 1000),
    ] {
        crate::dlq::DlqService::new(&db)
            .dead_letter(
                crate::dlq::DlqSubject::Judgement(judgement_id),
                Some(s.id),
                serde_json::json!({}),
                code,
                "failed",
            )
            .await
            .unwrap();
    }

    apply_when_final(&db, replacement.id).await.unwrap();
    let open: Vec<String> = dead_letter_message::Entity::find()
        .filter(dead_letter_message::Column::Resolved.eq(false))
        .all(&db)
        .await
        .unwrap()
        .into_iter()
        .map(|letter| letter.error_code)
        .collect();
    assert_eq!(open, ["MAX_RETRIES_EXCEEDED"]);
}

#[tokio::test]
async fn an_immediate_rejudge_queues_both_rows_with_no_owner() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    claim_one(&db, "srv-a").await;

    let j2 = rejudge(&db, s.id, true).await;
    let old = judgement(&db, j1.id).await;
    assert!(!old.is_current);
    assert!(
        old.is_finalized,
        "the in-flight judgement it replaces is finalized"
    );
    assert_eq!(old.status, SubmissionStatus::Superseded);

    let now = sub(&db, s.id).await;
    assert_eq!(now.status, SubmissionStatus::Queued);
    assert_eq!(now.judge_epoch, j2.judge_epoch);
    assert_eq!(j2.status, SubmissionStatus::Queued);
    assert_eq!(j2.owner_server_id, None);
    // Nothing in flight is left for the steal to take: the queued pair is
    // only ever dispatched by a claim.
    let reclaimed = reclaim_abandoned(
        &db,
        Unit::Judgement,
        Abandoned::LeaseLapsed { lease_ttl_secs: 0 },
        RetryBudget::new(5),
        10,
    )
    .await
    .unwrap();
    assert_eq!(reclaimed, Reclaimed::default());
    assert_eq!(sub(&db, s.id).await.status, SubmissionStatus::Queued);
}

#[tokio::test]
async fn lease_refresh_covers_a_current_judgement_beside_a_newer_deferred_one() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    let live = LiveDispatches::default();
    let _dispatch = dispatch_of(&live, &claim_one(&db, "srv-a").await.judgement);
    // A deferred rejudge (a higher version) exists while the current
    // judgement is judging.
    rejudge(&db, s.id, false).await;
    exec(
        &db,
        &format!(
            "UPDATE submission_judgement SET lease_heartbeat_at = NOW() - INTERVAL '1 hour' \
             WHERE id = {}",
            j1.id
        ),
    )
    .await;

    let counts = refresh_leases(&db, "srv-a", &live, None).await.unwrap();
    assert_eq!(counts.judgements, 1);
    let reclaimed = reclaim_abandoned(
        &db,
        Unit::Judgement,
        Abandoned::LeaseLapsed { lease_ttl_secs: 60 },
        RetryBudget::new(5),
        10,
    )
    .await
    .unwrap();
    assert_eq!(reclaimed.requeued, 0, "a refreshed lease is not stolen");
}

/// A judgement this server owns but no dispatch of it works on any more (its
/// task was lost) keeps its old heartbeat, so its lease lapses and it is
/// stolen; one a dispatch still holds is refreshed and kept.
#[tokio::test]
async fn lease_refresh_covers_only_live_dispatches() {
    let (_pg, db) = crate::test_support::postgres().await;
    let live = LiveDispatches::default();
    new_submission(&db).await;
    let kept = claim_one(&db, "srv").await.judgement;
    let _kept = dispatch_of(&live, &kept);
    new_submission(&db).await;
    let lost = claim_one(&db, "srv").await.judgement;
    drop(dispatch_of(&live, &lost));
    // A dispatch of the kept judgement's earlier epoch is not its dispatch.
    let _stale = dispatch_of(
        &live,
        &submission_judgement::Model {
            judge_epoch: kept.judge_epoch - 1,
            ..kept.clone()
        },
    );
    exec(
        &db,
        "UPDATE submission_judgement SET lease_heartbeat_at = NOW() - INTERVAL '1 hour'",
    )
    .await;

    let counts = refresh_leases(&db, "srv", &live, None).await.unwrap();
    assert_eq!(counts.judgements, 1, "only the live dispatch's lease");
    let reclaimed = reclaim_abandoned(
        &db,
        Unit::Judgement,
        Abandoned::LeaseLapsed { lease_ttl_secs: 60 },
        RetryBudget::new(5),
        10,
    )
    .await
    .unwrap();
    assert_eq!(reclaimed.requeued, 1, "the lost judgement is stolen");
    assert_eq!(
        judgement(&db, lost.id).await.status,
        SubmissionStatus::Queued
    );
    assert_ne!(
        judgement(&db, kept.id).await.status,
        SubmissionStatus::Queued
    );
}

#[tokio::test]
async fn a_lapsed_lease_requeues_under_a_new_epoch_and_spends_a_retry() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _) = new_submission(&db).await;
    let claimed = claim_one(&db, "dead").await;
    add_result(&db, &claimed.judgement).await;
    exec(
        &db,
        "UPDATE submission_judgement SET lease_heartbeat_at = NOW() - INTERVAL '2 minutes'",
    )
    .await;

    let reclaimed = reclaim_abandoned(
        &db,
        Unit::Judgement,
        Abandoned::LeaseLapsed { lease_ttl_secs: 60 },
        RetryBudget::new(5),
        10,
    )
    .await
    .unwrap();
    assert_eq!(reclaimed.requeued, 1);

    let j = judgement(&db, claimed.judgement.id).await;
    assert_eq!(j.status, SubmissionStatus::Queued);
    assert_eq!(j.owner_server_id, None);
    assert_eq!(j.lease_heartbeat_at, None);
    assert_eq!(j.dispatch_retries, 1);
    assert!(j.judge_epoch > claimed.judgement.judge_epoch);
    assert_eq!(
        results(&db, j.id).await,
        0,
        "the lost attempt's results are wiped"
    );
    let s = sub(&db, s.id).await;
    assert_eq!(s.status, SubmissionStatus::Queued);
    assert_eq!(s.judge_epoch, j.judge_epoch);
    // The old dispatch can no longer finish.
    assert_eq!(
        fail_dispatch(
            &db,
            Unit::Judgement,
            j.id,
            claimed.judgement.judge_epoch,
            &DispatchFailure::judging(HostCode::PluginError, "late"),
        )
        .await
        .unwrap(),
        DispatchFailed::Stale
    );
}

#[tokio::test]
async fn one_reclaim_takes_over_every_lapsed_unit_whatever_the_batch_size() {
    let (_pg, db) = crate::test_support::postgres().await;
    for _ in 0..7 {
        new_submission(&db).await;
    }
    claim_judgements(&db, "dead", TEN, NO_TYPES).await.unwrap();
    exec(
        &db,
        "UPDATE submission_judgement SET lease_heartbeat_at = NOW() - INTERVAL '2 minutes'",
    )
    .await;

    let reclaimed = reclaim_abandoned(
        &db,
        Unit::Judgement,
        Abandoned::LeaseLapsed { lease_ttl_secs: 60 },
        RetryBudget::new(5),
        3,
    )
    .await
    .unwrap();
    assert_eq!(
        reclaimed.requeued, 7,
        "batches repeat until one comes back short"
    );
    assert_eq!(in_flight(&db, "dead").await, 0);
}

#[tokio::test]
async fn a_live_lease_is_left_alone() {
    let (_pg, db) = crate::test_support::postgres().await;
    new_submission(&db).await;
    claim_one(&db, "live").await;
    let reclaimed = reclaim_abandoned(
        &db,
        Unit::Judgement,
        Abandoned::LeaseLapsed { lease_ttl_secs: 60 },
        RetryBudget::new(5),
        10,
    )
    .await
    .unwrap();
    assert_eq!(reclaimed, Reclaimed::default());
}

/// Work whose owner died is reclaimed by any live replica once its lease
/// lapses, whether or not that replica can run it: here the dead owner was
/// the only replica with the unit's evaluator loaded, and a replica with
/// nothing loaded takes the unit back to `Queued`. Its provider is loaded on
/// no live replica, so the unit is parked, not abandoned: no dispatch retry
/// is spent, and nothing claims it until a replica loads its provider.
#[tokio::test]
async fn work_whose_dead_owner_was_its_only_provider_is_reclaimed_and_parked() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _) = new_submission(&db).await;
    evaluator(&db, true).await;
    let claimed = claim_one(&db, "dead").await;
    exec(
        &db,
        "UPDATE submission_judgement SET lease_heartbeat_at = NOW() - INTERVAL '2 minutes'",
    )
    .await;
    exec(
        &db,
        "UPDATE plugin_replica SET heartbeat_at = NOW() - INTERVAL '2 minutes' \
          WHERE server_id = 'dead'",
    )
    .await;
    live(&db, "srv", NO_TYPES).await;

    let reclaimed = reclaim_abandoned(
        &db,
        Unit::Judgement,
        Abandoned::LeaseLapsed { lease_ttl_secs: 60 },
        RetryBudget::new(5),
        10,
    )
    .await
    .unwrap();
    assert_eq!(reclaimed.requeued, 1, "{reclaimed:?}");
    let j = judgement(&db, claimed.judgement.id).await;
    assert_eq!(j.status, SubmissionStatus::Queued);
    assert_eq!(j.owner_server_id, None);
    assert_eq!(j.dispatch_retries, 0, "a parked unit spends no retry");
    assert_eq!(sub(&db, s.id).await.status, SubmissionStatus::Queued);

    let nothing = claim_judgements(&db, "srv", TEN, NO_TYPES).await.unwrap();
    assert_eq!(nothing.units.len(), 0, "parked while loaded nowhere");
    let with_evaluator = every_enabled(&db).await;
    peer(&db, &with_evaluator).await;
    let resumed = claim_judgements(&db, "peer", TEN, &with_evaluator)
        .await
        .unwrap();
    assert_eq!(resumed.units.len(), 1, "it resumes once a replica loads it");
}

#[tokio::test]
async fn a_spent_dispatch_budget_finalizes_and_dead_letters_once_per_submission() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _) = new_submission(&db).await;
    let claimed = claim_one(&db, "dead").await;
    exec(
        &db,
        "UPDATE submission_judgement SET dispatch_retries = 2, \
         lease_heartbeat_at = NOW() - INTERVAL '2 minutes'",
    )
    .await;

    let reclaimed = reclaim_abandoned(
        &db,
        Unit::Judgement,
        Abandoned::LeaseLapsed { lease_ttl_secs: 60 },
        RetryBudget::new(2),
        10,
    )
    .await
    .unwrap();
    assert_eq!(
        reclaimed,
        Reclaimed {
            requeued: 0,
            exhausted: 1
        }
    );
    let j = judgement(&db, claimed.judgement.id).await;
    assert!(j.is_finalized);
    assert_eq!(j.status, SubmissionStatus::SystemError);
    assert_eq!(j.error_code.as_deref(), Some("DISPATCH_RETRY_EXHAUSTED"));
    let s = sub(&db, s.id).await;
    assert_eq!(
        s.status,
        SubmissionStatus::Pending,
        "the submission shows the attempt until the system-error retry decides"
    );
    let dlq = dead_letter_message::Entity::find()
        .filter(dead_letter_message::Column::SubmissionId.eq(s.id))
        .all(&db)
        .await
        .unwrap();
    assert_eq!(dlq.len(), 1);
    assert_eq!(
        dlq[0].message_type,
        DlqMessageType::StuckSubmission.as_str()
    );
}

/// Work claimed long ago whose dispatch makes progress or waits its turn is
/// nobody's to take back; a wedged one, live but idle, loses its lease and is
/// requeued with the retry its attempt cost.
#[tokio::test]
async fn only_idle_work_is_taken_back_however_long_ago_it_was_claimed() {
    let (_pg, db) = crate::test_support::postgres().await;
    let live = LiveDispatches::default();
    new_submission(&db).await;
    let waiting = claim_one(&db, "srv").await.judgement;
    let waiting_dispatch = dispatch_of(&live, &waiting);
    let _turn = waiting_dispatch.progress().wait();
    new_submission(&db).await;
    let wedged = claim_one(&db, "srv").await.judgement;
    let _wedged_dispatch = dispatch_of(&live, &wedged);
    exec(
        &db,
        "UPDATE submission_judgement SET leased_at = NOW() - INTERVAL '2 hours', \
         lease_heartbeat_at = NOW() - INTERVAL '1 minute'",
    )
    .await;

    let counts = refresh_leases(&db, "srv", &live, Some(std::time::Duration::ZERO))
        .await
        .unwrap();
    assert_eq!(counts.judgements, 1, "only the waiting one's lease");
    for abandoned in [
        Abandoned::Stuck { timeout_secs: 30 },
        Abandoned::LeaseLapsed { lease_ttl_secs: 30 },
    ] {
        reclaim_abandoned(&db, Unit::Judgement, abandoned, RetryBudget::new(5), 10)
            .await
            .unwrap();
    }
    let taken_back = judgement(&db, wedged.id).await;
    assert_eq!(taken_back.status, SubmissionStatus::Queued);
    assert_eq!(taken_back.dispatch_retries, 1);
    let kept = judgement(&db, waiting.id).await;
    assert_eq!(kept.status, SubmissionStatus::Pending);
    assert_eq!(kept.dispatch_retries, 0);
}

#[tokio::test]
async fn releasing_requeues_own_work_without_spending_a_retry() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (mine, _) = new_submission(&db).await;
    let claimed = claim_one(&db, "me").await;
    let (theirs, _) = new_submission(&db).await;
    claim_one(&db, "peer").await;

    let counts = release_leases(&db, "me").await.unwrap();
    assert_eq!(counts.judgements, 1);
    let j = judgement(&db, claimed.judgement.id).await;
    assert_eq!(j.status, SubmissionStatus::Queued);
    assert_eq!(j.dispatch_retries, 0);
    assert!(j.judge_epoch > claimed.judgement.judge_epoch);
    assert_eq!(sub(&db, mine.id).await.status, SubmissionStatus::Queued);
    assert_eq!(sub(&db, theirs.id).await.status, SubmissionStatus::Pending);
}

/// A system error the retry will re-judge never shows on the submission:
/// it keeps showing the attempt in flight until the reaper requeues it, so
/// the status a client sees never goes from terminal back to judging. Once
/// the budget is spent the reaper confirms the error, once, and only then
/// does the submission show it.
#[tokio::test]
async fn a_system_error_is_retried_within_the_submission_budget() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _) = new_submission(&db).await;
    let claimed = claim_one(&db, "srv").await;
    exec(&db, "UPDATE submission_judgement SET dispatch_retries = 3").await;
    assert_eq!(
        fail_dispatch(
            &db,
            Unit::Judgement,
            claimed.judgement.id,
            claimed.judgement.judge_epoch,
            &DispatchFailure::judging(HostCode::PluginError, "boom"),
        )
        .await
        .unwrap(),
        DispatchFailed::SystemError
    );
    assert_eq!(
        sub(&db, s.id).await.status,
        SubmissionStatus::Pending,
        "the submission still shows the attempt"
    );

    let budget = RetryBudget::new(1);
    let pass = retry_system_errors(&db, budget, 10, NO_TYPES)
        .await
        .unwrap();
    assert_eq!(pass.requeued, 1);
    assert!(pass.confirmed.is_empty());
    let j = judgement(&db, claimed.judgement.id).await;
    assert_eq!(j.status, SubmissionStatus::Queued);
    assert!(!j.is_finalized);
    assert_eq!(j.error_code, None);
    assert_eq!(
        j.dispatch_retries, 0,
        "the retry gets a fresh dispatch budget"
    );
    let s = sub(&db, s.id).await;
    assert_eq!(s.status, SubmissionStatus::Queued);
    assert_eq!(s.system_error_retries, 1);

    // The budget is spent: the next SystemError stands, shown once confirmed.
    let again = claim_one(&db, "srv").await;
    fail_dispatch(
        &db,
        Unit::Judgement,
        again.judgement.id,
        again.judgement.judge_epoch,
        &DispatchFailure::judging(HostCode::PluginError, "boom"),
    )
    .await
    .unwrap();
    assert_eq!(sub(&db, s.id).await.status, SubmissionStatus::Pending);
    let pass = retry_system_errors(&db, budget, 10, NO_TYPES)
        .await
        .unwrap();
    assert_eq!(pass.requeued, 0);
    assert_eq!(
        pass.confirmed
            .iter()
            .map(|c| c.submission_id)
            .collect::<Vec<_>>(),
        [s.id]
    );
    let shown = sub(&db, s.id).await;
    assert_eq!(shown.status, SubmissionStatus::SystemError);
    assert_eq!(shown.error_code.as_deref(), Some("PLUGIN_ERROR"));
    let pass = retry_system_errors(&db, budget, 10, NO_TYPES)
        .await
        .unwrap();
    assert!(pass.confirmed.is_empty(), "confirmed once");
}

/// A system error whose submission already shows it as its final result at
/// its epoch is decided: the retry never reopens it.
#[tokio::test]
async fn a_system_error_its_submission_already_shows_is_never_reopened() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _) = new_submission(&db).await;
    let claimed = claim_one(&db, "srv").await;
    exec(
        &db,
        &format!(
            "UPDATE submission_judgement SET status = 'SystemError', verdict = 'SystemError', \
             error_code = 'PLUGIN_ERROR', is_finalized = TRUE, finalized_at = NOW(), \
             error_stands = FALSE WHERE id = {}",
            claimed.judgement.id,
        ),
    )
    .await;
    exec(
        &db,
        &format!(
            "UPDATE submission SET status = 'SystemError', verdict = 'SystemError', \
             error_code = 'PLUGIN_ERROR' WHERE id = {}",
            s.id
        ),
    )
    .await;

    let pass = retry_system_errors(&db, RetryBudget::new(5), 10, NO_TYPES)
        .await
        .unwrap();
    assert_eq!(pass, SystemErrorPass::default());
    assert_eq!(sub(&db, s.id).await.status, SubmissionStatus::SystemError);
    assert_eq!(
        judgement(&db, claimed.judgement.id).await.status,
        SubmissionStatus::SystemError
    );
}

/// A contestant's verdict is never retried, and neither is a failure every
/// attempt repeats: a plugin's refusal, the problem's checker failing or an
/// input missing from storage shows at once.
#[tokio::test]
async fn a_contestant_verdict_or_a_failure_that_stands_is_never_retried() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (_, _) = new_submission(&db).await;
    let wrong = claim_one(&db, "srv").await;
    finish(&db, &wrong.judgement, Verdict::WrongAnswer).await;
    let mut standing = Vec::new();
    for failure in [
        DispatchFailure::refused("no"),
        DispatchFailure::from(super::fault::Recorded {
            fault: DispatchFault::CheckerFailed,
            message: "no".into(),
        }),
        DispatchFailure::from(super::fault::Recorded {
            fault: OperationFault::InputMissing.into(),
            message: "blob is not in storage".into(),
        }),
    ] {
        let code = failure.code;
        let (_, _) = new_submission(&db).await;
        let claimed = claim_one(&db, "srv").await;
        assert_eq!(
            fail_dispatch(
                &db,
                Unit::Judgement,
                claimed.judgement.id,
                claimed.judgement.judge_epoch,
                &failure,
            )
            .await
            .unwrap(),
            DispatchFailed::SystemError
        );
        standing.push((code, claimed.submission.id));
    }

    let pass = retry_system_errors(&db, RetryBudget::new(5), 10, NO_TYPES)
        .await
        .unwrap();
    assert_eq!(pass, SystemErrorPass::default());
    for (code, id) in standing {
        let shown = sub(&db, id).await;
        assert_eq!(
            shown.status,
            SubmissionStatus::SystemError,
            "{code} shows at once"
        );
        assert_eq!(shown.error_code.as_deref(), Some(code.as_str()));
    }
}

/// An applied judgement keeps its epoch and with it every result keyed by
/// it; the submission shows that epoch, and the apply's generation is a
/// fresh allocation.
#[tokio::test]
async fn applying_a_judgement_keeps_its_epoch_and_its_results() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    claim_one(&db, "srv").await;
    finish(&db, &j1, Verdict::WrongAnswer).await;
    let deferred = rejudge(&db, s.id, false).await;
    add_result(&db, &deferred).await;
    finish(&db, &deferred, Verdict::Accepted).await;

    let txn = db.begin().await.unwrap();
    let ApplyJudgement::Applied {
        submission: applied,
        generation,
    } = apply_judgement(&txn, s.id, deferred.id, false)
        .await
        .unwrap()
    else {
        panic!("applied");
    };
    txn.commit().await.unwrap();
    let j = judgement(&db, deferred.id).await;
    assert!(j.is_current);
    assert_eq!(j.judge_epoch, deferred.judge_epoch, "its own epoch");
    assert_eq!(applied.judge_epoch, j.judge_epoch);
    assert!(generation > deferred.judge_epoch, "a fresh allocation");
    assert_eq!(applied.status, SubmissionStatus::Judged);
    assert_eq!(applied.verdict, Some(Verdict::Accepted));
    let kept = test_case_result::Entity::find()
        .filter(test_case_result::Column::JudgementId.eq(deferred.id))
        .filter(test_case_result::Column::JudgeEpoch.eq(j.judge_epoch))
        .count(&db)
        .await
        .unwrap();
    assert_eq!(kept, 1);
}

/// Applying a judgement that ended in a system error takes the error as the
/// submission's result: the submission shows it at once, and the system-error
/// retry, which decides the errors of judgements nobody chose, leaves it.
#[tokio::test]
async fn an_applied_system_error_shows_at_once_and_is_never_retried() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, first) = new_submission(&db).await;
    let claimed = claim_one(&db, "srv").await.judgement;
    assert_eq!(claimed.id, first.id);
    finish(&db, &claimed, Verdict::Accepted).await;
    mirror_status(&db, s.id).await;
    let deferred = rejudge(&db, s.id, false).await;
    finish(&db, &deferred, Verdict::SystemError).await;

    let txn = db.begin().await.unwrap();
    let applied = apply_judgement(&txn, s.id, deferred.id, false)
        .await
        .unwrap();
    txn.commit().await.unwrap();
    let ApplyJudgement::Applied { submission, .. } = applied else {
        panic!("a finalized judgement is applied");
    };
    assert_eq!(submission.judge_epoch, deferred.judge_epoch);
    assert_eq!(submission.verdict, Some(Verdict::SystemError));

    let pass = retry_system_errors(&db, RetryBudget::new(3), 10, NO_TYPES)
        .await
        .unwrap();
    assert_eq!(pass, SystemErrorPass::default());
    assert_eq!(sub(&db, s.id).await, *submission);
}

async fn new_code_run(db: &DatabaseConnection) -> code_run::Model {
    let (user_id, problem_id) = owner_ids(db).await;
    code_run::ActiveModel {
        contest_type: Set("standard".into()),
        files: Set(serde_json::json!([])),
        language: Set("cpp".into()),
        user_id: Set(user_id),
        problem_id: Set(problem_id),
        status: Set(SubmissionStatus::Queued),
        custom_test_cases: Set(serde_json::json!([])),
        created_at: Set(Utc::now()),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_code_run_follows_the_same_claim_and_requeue_rules() {
    let (_pg, db) = crate::test_support::postgres().await;
    let run = new_code_run(&db).await;
    let claimed = claim_code_runs(&db, "dead", TEN, NO_TYPES)
        .await
        .unwrap()
        .units;
    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].unit.status, SubmissionStatus::Pending);
    assert_eq!(claimed[0].unit.owner_server_id.as_deref(), Some("dead"));
    exec(
        &db,
        "UPDATE code_run SET lease_heartbeat_at = NOW() - INTERVAL '2 minutes'",
    )
    .await;

    let reclaimed = reclaim_abandoned(
        &db,
        Unit::CodeRun,
        Abandoned::LeaseLapsed { lease_ttl_secs: 60 },
        RetryBudget::new(5),
        10,
    )
    .await
    .unwrap();
    assert_eq!(reclaimed.requeued, 1);
    let after = code_run::Entity::find_by_id(run.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.status, SubmissionStatus::Queued);
    assert_eq!(after.judge_epoch, run.judge_epoch + 1);
    assert_eq!(after.dispatch_retries, 1);
    assert_eq!(
        fail_dispatch(
            &db,
            Unit::CodeRun,
            run.id,
            run.judge_epoch,
            &DispatchFailure::judging(HostCode::PluginError, "late")
        )
        .await
        .unwrap(),
        DispatchFailed::Stale,
        "the lost dispatch is fenced"
    );
}

async fn abandon(db: &DatabaseConnection, retries: i32) {
    exec(
        db,
        &format!(
            "UPDATE submission_judgement SET dispatch_retries = {retries}, status = 'Running', \
             is_finalized = FALSE, finalized_at = NULL, owner_server_id = 'dead', \
             lease_heartbeat_at = NOW() - INTERVAL '2 minutes'"
        ),
    )
    .await;
}

async fn steal(db: &DatabaseConnection) -> Reclaimed {
    reclaim_abandoned(
        db,
        Unit::Judgement,
        Abandoned::LeaseLapsed { lease_ttl_secs: 60 },
        RetryBudget::new(0),
        10,
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn a_recurring_exhaustion_reopens_the_one_dead_letter_of_its_submission() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _) = new_submission(&db).await;
    abandon(&db, 0).await;
    assert_eq!(steal(&db).await.exhausted, 1);
    let first = dead_letter_message::Entity::find()
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    crate::dlq::DlqService::new(&db)
        .resolve(first.id, 1)
        .await
        .unwrap();
    exec(
        &db,
        "UPDATE dead_letter_message SET last_failed_at = NOW() - INTERVAL '1 day'",
    )
    .await;

    abandon(&db, 0).await;
    assert_eq!(steal(&db).await.exhausted, 1);
    let rows = dead_letter_message::Entity::find().all(&db).await.unwrap();
    assert_eq!(rows.len(), 1, "one row per subject");
    let row = &rows[0];
    assert_eq!(row.id, first.id);
    assert_eq!(row.submission_id, Some(s.id));
    assert!(!row.resolved, "the recurrence reopens it");
    assert_eq!(row.resolved_by, None);
    assert_eq!(row.retry_count, 2, "both occurrences are counted");
    assert_eq!(row.retry_history.as_array().map(Vec::len), Some(2));
    assert!(
        row.last_failed_at > Utc::now() - chrono::Duration::hours(1),
        "the recurrence restamps when it last failed"
    );
}

/// A rejudge holds its submission's row lock from the epoch allocation to
/// commit, so a concurrent rejudge waits for it and a claim skips the
/// submission: versions stay unique and exactly one judgement is current.
#[tokio::test]
async fn a_rejudge_serializes_with_another_rejudge_and_a_claim() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _) = new_submission(&db).await;
    let sid = s.id;
    let rejudge_in = move |txn: common::db::DatabaseTransaction| async move {
        open_judgement(
            &txn,
            sid,
            OpenJudgement::Rejudge {
                triggered_by_user_id: 1,
                target_worker_id: None,
            },
        )
        .await
        .unwrap()
        .unwrap();
        txn
    };

    let first = rejudge_in(db.begin().await.unwrap()).await;
    // While the first rejudge is open, a claim passes over the submission.
    assert!(
        claim_judgements(&db, "srv", TEN, NO_TYPES)
            .await
            .unwrap()
            .units
            .is_empty()
    );
    // A second rejudge blocks on the row lock until the first commits.
    let second_txn = db.begin().await.unwrap();
    let second = tokio::spawn(async move {
        rejudge_in(second_txn).await.commit().await.unwrap();
    });
    crate::test_support::wait_until_blocked_on_a_lock(&db).await;
    first.commit().await.unwrap();
    second.await.unwrap();

    let all = submission_judgement::Entity::find()
        .filter(submission_judgement::Column::SubmissionId.eq(sid))
        .all(&db)
        .await
        .unwrap();
    let mut versions: Vec<i32> = all.iter().map(|j| j.version).collect();
    versions.sort_unstable();
    assert_eq!(versions, vec![1, 2, 3]);
    assert_eq!(all.iter().filter(|j| j.is_current).count(), 1);
    let current = claim_one(&db, "srv").await;
    assert_eq!(current.judgement.version, 3);
}

/// The lease refresh takes rows in id order and skips one a transition
/// holds, so a bulk rejudge holding submission and judgement locks can never
/// deadlock with it.
#[tokio::test]
async fn lease_refresh_skips_a_judgement_a_rejudge_holds() {
    let (_pg, db) = crate::test_support::postgres().await;
    let live = LiveDispatches::default();
    let (held, _) = new_submission(&db).await;
    let _held = dispatch_of(&live, &claim_one(&db, "srv").await.judgement);
    new_submission(&db).await;
    let _other = dispatch_of(&live, &claim_one(&db, "srv").await.judgement);

    let txn = db.begin().await.unwrap();
    open_judgement(
        &txn,
        held.id,
        OpenJudgement::Rejudge {
            triggered_by_user_id: 1,
            target_worker_id: None,
        },
    )
    .await
    .unwrap()
    .unwrap();
    let counts = refresh_leases(&db, "srv", &live, None).await.unwrap();
    assert_eq!(counts.judgements, 1, "the held judgement is skipped");
    txn.commit().await.unwrap();
}

#[tokio::test]
async fn discarding_a_dead_lettered_judgement_resolves_its_dead_letter() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j1) = new_submission(&db).await;
    claim_one(&db, "srv").await;
    finish(&db, &j1, Verdict::Accepted).await;
    mirror_status(&db, s.id).await;
    let deferred = rejudge(&db, s.id, false).await;
    claim_one(&db, "dead").await;
    exec(
        &db,
        &format!(
            "UPDATE submission_judgement SET lease_heartbeat_at = NOW() - INTERVAL '2 minutes' \
             WHERE id = {}",
            deferred.id
        ),
    )
    .await;
    assert_eq!(steal(&db).await.exhausted, 1);

    let txn = db.begin().await.unwrap();
    assert!(matches!(
        discard_judgement(&txn, s.id, deferred.id, 7).await.unwrap(),
        DiscardJudgement::Discarded
    ));
    txn.commit().await.unwrap();
    let row = dead_letter_message::Entity::find()
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        row.message_type,
        DlqMessageType::StuckSubmissionJudgement.as_str()
    );
    assert!(row.resolved);
    assert_eq!(row.resolved_by, Some(7));
}

#[tokio::test]
async fn the_in_flight_cap_counts_judgements_and_code_runs() {
    let (_pg, db) = crate::test_support::postgres().await;
    new_submission(&db).await;
    claim_one(&db, "srv").await;
    new_code_run(&db).await;
    assert_eq!(
        claim_code_runs(&db, "srv", TEN, NO_TYPES)
            .await
            .unwrap()
            .units
            .len(),
        1
    );
    assert_eq!(in_flight(&db, "srv").await, 2);
}

#[tokio::test]
async fn a_requeue_restarts_the_queue_age_but_keeps_the_arrival_time() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (_, j) = new_submission(&db).await;
    claim_one(&db, "srv").await;
    exec(
        &db,
        "UPDATE submission_judgement SET created_at = NOW() - INTERVAL '1 day', \
         queued_at = NOW() - INTERVAL '1 day'",
    )
    .await;
    release_leases(&db, "srv").await.unwrap();
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT queued_at > NOW() - INTERVAL '1 minute' AS fresh, \
                        created_at < NOW() - INTERVAL '1 hour' AS old \
                 FROM submission_judgement WHERE id = {}",
                j.id
            ),
        ))
        .await
        .unwrap()
        .unwrap();
    assert!(row.try_get::<bool>("", "fresh").unwrap());
    assert!(row.try_get::<bool>("", "old").unwrap());
}

/// The next claim notification on `listener`.
async fn next_claim_wake(listener: &mut sea_orm::sqlx::postgres::PgListener) -> String {
    tokio::time::timeout(std::time::Duration::from_secs(30), listener.recv())
        .await
        .expect("a claim notification")
        .expect("listener connection")
        .payload()
        .to_string()
}

#[tokio::test]
async fn queuing_a_unit_or_freeing_its_room_notifies_the_claim_fibers() {
    let (_pg, db, url) = crate::test_support::postgres_with_url().await;
    // The migrations installed it; installing it again changes nothing.
    install_claim_notify(&db).await.unwrap();
    let mut listener = sea_orm::sqlx::postgres::PgListener::connect(&url)
        .await
        .unwrap();
    listener.listen(CLAIM_CHANNEL).await.unwrap();

    let (s, _) = new_submission(&db).await;
    assert_eq!(
        ClaimWake::parse(&next_claim_wake(&mut listener).await),
        Some(ClaimWake::Queued)
    );

    // Claiming and moving within flight say nothing: the next notification
    // is the one that frees the owner's room.
    let claimed = claim_one(&db, "srv").await;
    exec(
        &db,
        &format!(
            "UPDATE submission_judgement SET status = 'Running' WHERE id = {}",
            claimed.judgement.id
        ),
    )
    .await;
    finish(&db, &claimed.judgement, Verdict::Accepted).await;
    assert_eq!(
        ClaimWake::parse(&next_claim_wake(&mut listener).await),
        Some(ClaimWake::Freed { server_id: "srv" })
    );

    // A rejudge queues a new judgement.
    rejudge(&db, s.id, true).await;
    assert_eq!(
        ClaimWake::parse(&next_claim_wake(&mut listener).await),
        Some(ClaimWake::Queued)
    );

    // A code run is a unit too.
    new_code_run(&db).await;
    assert_eq!(
        ClaimWake::parse(&next_claim_wake(&mut listener).await),
        Some(ClaimWake::Queued)
    );
}

fn operation_letter(id: &str, submission_id: i32) -> common::DlqEnvelope {
    common::DlqEnvelope {
        message_id: id.into(),
        message_type: DlqMessageType::OperationTask,
        submission_id: Some(submission_id),
        payload: serde_json::json!({}),
        error_code: common::DlqErrorCode::MaxRetriesExceeded,
        error_message: "boom".into(),
        retry_history: vec![],
    }
}

/// An operation's dead letter is filed under the submission it ran for and
/// is resolved by the verdict that stands, whether it arrives before or
/// after that verdict.
#[tokio::test]
async fn a_standing_verdict_resolves_its_submissions_operation_letters() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, j) = new_submission(&db).await;
    claim_one(&db, "srv").await;
    let dlq = crate::dlq::DlqService::new(&db);
    let before = dlq
        .send_to_dlq(&operation_letter("op-1", s.id))
        .await
        .unwrap();
    assert!(!before.resolved, "the submission has no verdict yet");

    finish(&db, &j, Verdict::Accepted).await;
    mirror_status(&db, s.id).await;
    let before = dead_letter_message::Entity::find_by_id(before.id)
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    assert!(before.resolved, "the verdict resolves the earlier letter");

    let after = dlq
        .send_to_dlq(&operation_letter("op-2", s.id))
        .await
        .unwrap();
    assert!(
        after.resolved,
        "a letter filed after the verdict is settled at once"
    );
}

/// A contest of type `contest_type`, as raw SQL: the tests below race its
/// type against a submission's insert.
async fn typed_contest(db: &DatabaseConnection, contest_type: &str) -> i32 {
    db.query_one_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "INSERT INTO contest (title, description, start_time, end_time, contest_type, \
                              created_at, updated_at) \
         VALUES ('race', 'race', now(), now() + interval '1 hour', $1, now(), now()) \
         RETURNING id",
        [contest_type.into()],
    ))
    .await
    .unwrap()
    .unwrap()
    .try_get("", "id")
    .unwrap()
}

fn contest_submission(user_id: i32, problem_id: i32, contest_id: i32) -> submission::ActiveModel {
    submission::ActiveModel {
        files: Set(serde_json::json!([])),
        language: Set("cpp".into()),
        user_id: Set(user_id),
        problem_id: Set(problem_id),
        contest_id: Set(Some(contest_id)),
        contest_type: Set("beta".into()),
        created_at: Set(Utc::now()),
        ..Default::default()
    }
}

/// A contest-wide change to a judging input (here the contest's type)
/// counts on each problem of the contest, but leaves a submission to one of
/// them free to go in while it is still open: the submission's foreign key
/// only share-locks the problem row, which the count's row lock must not
/// exclude, or one organiser's settings change would hold up every submit.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_contest_wide_input_change_does_not_hold_up_submissions() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (user_id, problem_id) = owner_ids(&db).await;
    let contest_id = typed_contest(&db, "beta").await;
    db.execute_unprepared(&format!(
        "INSERT INTO contest_problem (contest_id, problem_id, label, position) \
         VALUES ({contest_id}, {problem_id}, 'A', 0)"
    ))
    .await
    .unwrap();
    let before = inputs_version(&db, problem_id).await;

    let change = db.begin().await.unwrap();
    change
        .execute_unprepared(&format!(
            "UPDATE contest SET contest_type = 'alpha' WHERE id = {contest_id}"
        ))
        .await
        .unwrap();

    // A practice submission to the problem: it needs no contest row, only
    // the problem's.
    let insert = async {
        let txn = db.begin().await.unwrap();
        txn.execute_unprepared("SET LOCAL lock_timeout = '5s'")
            .await
            .unwrap();
        let mut row = contest_submission(user_id, problem_id, contest_id);
        row.contest_id = Set(None);
        row.contest_type = Set("standard".into());
        let created = create_submission(&txn, row).await;
        txn.commit().await.unwrap();
        created.map(|(s, _)| s.id)
    };
    insert
        .await
        .expect("the submission goes in while the change is open");
    change.commit().await.unwrap();
    assert_eq!(inputs_version(&db, problem_id).await, before + 1);
}

async fn inputs_version(db: &DatabaseConnection, problem_id: i32) -> i32 {
    db.query_one_raw(Statement::from_string(
        DbBackend::Postgres,
        format!("SELECT inputs_version FROM problem WHERE id = {problem_id}"),
    ))
    .await
    .unwrap()
    .unwrap()
    .try_get("", "inputs_version")
    .unwrap()
}

/// A change of the contest's type that holds the contest row when a
/// submission made under the old type is inserted: the insert waits for it
/// and is refused once it commits, whichever of the two reaches the row
/// first, so no submission lands under a type its contest no longer has.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_submission_is_refused_once_its_contest_type_changed_under_it() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (user_id, problem_id) = owner_ids(&db).await;
    let contest_id = typed_contest(&db, "beta").await;

    // The change: the contest row held FOR UPDATE, as `update_contest` holds
    // it, with no submission yet and the new type written.
    let change = db.begin().await.unwrap();
    change
        .execute_unprepared(&format!(
            "SELECT id FROM contest WHERE id = {contest_id} FOR UPDATE; \
             UPDATE contest SET contest_type = 'alpha' WHERE id = {contest_id}"
        ))
        .await
        .unwrap();

    let insert = tokio::spawn({
        let db = db.clone();
        async move {
            let txn = db.begin().await.unwrap();
            let created =
                create_submission(&txn, contest_submission(user_id, problem_id, contest_id)).await;
            txn.commit().await.unwrap();
            created.map(|(s, _)| s.id)
        }
    });
    change.commit().await.unwrap();
    let refused = insert.await.unwrap().unwrap_err();
    assert!(
        matches!(refused, crate::error::AppError::Conflict(_)),
        "{refused:?}"
    );
    assert_eq!(
        submission::Entity::find()
            .filter(submission::Column::ContestId.eq(contest_id))
            .count(&db)
            .await
            .unwrap(),
        0
    );
}

/// A submission inserted, not yet committed, holds its contest row: a change
/// of the type that locks the row afterwards sees the submission once it has
/// the row, so the type stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_type_change_after_a_pending_submission_finds_it() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (user_id, problem_id) = owner_ids(&db).await;
    let contest_id = typed_contest(&db, "beta").await;

    let insert = db.begin().await.unwrap();
    create_submission(&insert, contest_submission(user_id, problem_id, contest_id))
        .await
        .unwrap();

    let change = tokio::spawn({
        let db = db.clone();
        async move {
            let txn = db.begin().await.unwrap();
            txn.execute_unprepared(&format!(
                "SELECT id FROM contest WHERE id = {contest_id} FOR UPDATE"
            ))
            .await
            .unwrap();
            let locked = crate::utils::contest::contest_has_submissions(&txn, contest_id)
                .await
                .unwrap();
            txn.rollback().await.unwrap();
            locked
        }
    });
    insert.commit().await.unwrap();
    assert!(change.await.unwrap(), "the change sees the submission");
}

/// Work handed back for a database outage waits `OUTAGE_HANDBACK_DELAY`
/// before a claim takes it again, so an outage that persists, or a plugin
/// that fakes one, can never hand one unit back and forth in a hot loop.
/// It spends nothing, and once the delay passes it is claimed as before.
#[tokio::test]
async fn work_handed_back_for_an_outage_waits_before_it_is_claimed_again() {
    let (_pg, db) = crate::test_support::postgres().await;
    new_submission(&db).await;
    let claimed = claim_one(&db, "srv").await;
    assert_eq!(
        fail_dispatch(
            &db,
            Unit::Judgement,
            claimed.judgement.id,
            claimed.judgement.judge_epoch,
            &DispatchFailure::from(super::fault::Recorded {
                fault: DispatchFault::DatabaseUnavailable,
                message: "the database is lost".into(),
            }),
        )
        .await
        .unwrap(),
        DispatchFailed::HandedBack
    );
    let j = judgement(&db, claimed.judgement.id).await;
    assert_eq!(
        (j.status, j.dispatch_retries),
        (SubmissionStatus::Queued, 0)
    );
    assert_eq!(claimable(&db).await, 0, "not before its delay");
    exec(
        &db,
        &format!(
            "UPDATE submission_judgement SET queued_at = queued_at - make_interval(secs => {})",
            super::unit::OUTAGE_HANDBACK_DELAY.as_secs_f64()
        ),
    )
    .await;
    assert_eq!(claimable(&db).await, 1, "claimed once it passed");
}

/// An attempt the platform loses in a way a unit's own plugins can cause is
/// handed back spending nothing, but only up to its cap per unit, counted on
/// its row: no plugin SQL connection free (contention with the work beside
/// it, `CONTENTION_HANDBACKS`), or its plugin SQL connection lost while the
/// host database answers (a restart, a failover, a reaper, or a plugin
/// ending its own backend by a route the guard misses, `LOSS_HANDBACKS`).
/// The next one is a failure judging the submission, so neither can hand a
/// unit back forever, and each cap counts only its own cause.
#[tokio::test]
async fn a_capped_attempt_is_handed_back_only_up_to_its_cap() {
    use super::fault::HandBackCap;
    let (_pg, db) = crate::test_support::postgres().await;
    // Past its cap the failure names the plugin's own SQL, not a host
    // database outage: the host database answered throughout.
    for (cap, code) in [
        (HandBackCap::Contention, HostCode::PluginSqlContended),
        (
            HandBackCap::ConnectionLost,
            HostCode::PluginSqlConnectionLost,
        ),
    ] {
        new_submission(&db).await;
        let failure = || {
            DispatchFailure::from(super::fault::Recorded {
                fault: cap.fault(),
                message: "the plugin's SQL did not run".into(),
            })
        };
        let counted = |j: &crate::entity::submission_judgement::Model| match cap {
            HandBackCap::Contention => (j.contended_handbacks, j.lost_handbacks),
            HandBackCap::ConnectionLost => (j.lost_handbacks, j.contended_handbacks),
        };
        for handed_back in 1..=cap.limit() {
            let claimed = claim_one(&db, "srv").await;
            assert_eq!(
                fail_dispatch(
                    &db,
                    Unit::Judgement,
                    claimed.judgement.id,
                    claimed.judgement.judge_epoch,
                    &failure(),
                )
                .await
                .unwrap(),
                DispatchFailed::HandedBack,
                "{cap:?} hand-back {handed_back}"
            );
            let j = judgement(&db, claimed.judgement.id).await;
            assert_eq!(j.status, SubmissionStatus::Queued);
            assert_eq!(counted(&j), (handed_back, 0), "{cap:?}");
            exec(&db, "UPDATE submission_judgement SET queued_at = NOW()").await;
        }
        let claimed = claim_one(&db, "srv").await;
        assert_eq!(
            fail_dispatch(
                &db,
                Unit::Judgement,
                claimed.judgement.id,
                claimed.judgement.judge_epoch,
                &failure(),
            )
            .await
            .unwrap(),
            DispatchFailed::SystemError,
            "{cap:?}: past the cap the failure is the submission's"
        );
        let j = judgement(&db, claimed.judgement.id).await;
        assert_eq!(j.status, SubmissionStatus::SystemError);
        assert_eq!(j.error_code.as_deref(), Some(code.as_str()), "{cap:?}");
        assert!(!j.error_stands, "within its retry budget");
    }
}

/// An attempt the platform lost (the queue was unreachable or lost an
/// operation, its worker lacks a platform tool, or no worker takes work)
/// goes back to the queue however often it happens, never finalized and with
/// neither retry budget spent: only failures judging the submission spend
/// its system-error budget.
#[tokio::test]
async fn a_judgement_the_platform_lost_is_handed_back_without_a_verdict_or_a_retry() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, _) = new_submission(&db).await;
    for fault in OperationFault::ALL
        .into_iter()
        .filter(|&fault| SystemErrorClass::of_fault(fault.into()).hands_back())
        .chain([OperationFault::QueueUnreachable])
    {
        let claimed = claim_one(&db, "srv").await;
        assert_eq!(
            fail_dispatch(
                &db,
                Unit::Judgement,
                claimed.judgement.id,
                claimed.judgement.judge_epoch,
                &DispatchFailure::from(super::fault::Recorded {
                    fault: fault.into(),
                    message: "the queue".into(),
                }),
            )
            .await
            .unwrap(),
            DispatchFailed::HandedBack,
            "{fault:?}"
        );
        let j = judgement(&db, claimed.judgement.id).await;
        assert_eq!(j.status, SubmissionStatus::Queued);
        assert_eq!((j.error_code, j.is_finalized), (None, false));
        assert!(j.judge_epoch > claimed.judgement.judge_epoch);
        assert_eq!(j.dispatch_retries, claimed.judgement.dispatch_retries);
        let shown = sub(&db, s.id).await;
        assert_eq!(shown.status, SubmissionStatus::Queued, "{fault:?}");
        assert_eq!(shown.system_error_retries, 0, "{fault:?}");
        let pass = retry_system_errors(&db, RetryBudget::new(1), 10, NO_TYPES)
            .await
            .unwrap();
        assert_eq!(pass, SystemErrorPass::default(), "nothing awaits a retry");
    }
}

/// Records `standard` (the type [`new_submission`] uses) as provided by one
/// plugin, enabled or not.
async fn provider(db: &DatabaseConnection, enabled: bool) {
    exec(
        db,
        &format!(
            "INSERT INTO plugin (id, is_enabled, governs) \
             VALUES ('std', {enabled}, '{{\"visibility\": false, \"contest_types\": [\"standard\"], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}}') \
             ON CONFLICT (id) DO UPDATE SET is_enabled = EXCLUDED.is_enabled"
        ),
    )
    .await;
}

pub(crate) async fn claimable(db: &DatabaseConnection) -> usize {
    claim_running_everything(db, "srv").await.units.len()
}

/// A judgement cut by its contest plugin's disable goes straight back to
/// `Queued`, on whichever replica its session ran: it never shows a
/// `SystemError`, spends neither budget, and waits queued while every
/// provider of its type is disabled: nothing claims it and no retry is spent
/// on it. It is claimed again once a provider is enabled.
#[tokio::test]
async fn work_of_a_disabled_contest_plugin_is_parked_until_it_is_enabled() {
    let (_pg, db) = crate::test_support::postgres().await;
    provider(&db, true).await;
    let (cut, _) = new_submission(&db).await;
    let claimed = claim_one(&db, "srv").await;

    provider(&db, false).await;
    assert_eq!(
        fail_dispatch(
            &db,
            Unit::Judgement,
            claimed.judgement.id,
            claimed.judgement.judge_epoch,
            &DispatchFailure::judging(HostCode::PluginSessionAborted, "the callback is gone"),
        )
        .await
        .unwrap(),
        DispatchFailed::HandedBack
    );
    let j = judgement(&db, claimed.judgement.id).await;
    assert_eq!(j.status, SubmissionStatus::Queued);
    assert_eq!((j.error_code, j.is_finalized), (None, false));
    assert!(
        j.judge_epoch > claimed.judgement.judge_epoch,
        "the cut session is fenced"
    );
    assert_eq!(j.dispatch_retries, claimed.judgement.dispatch_retries);
    let s = sub(&db, cut.id).await;
    assert_eq!(s.status, SubmissionStatus::Queued, "the submission follows");
    assert_eq!(s.system_error_retries, 0);
    let pass = retry_system_errors(&db, RetryBudget::new(1), 10, NO_TYPES)
        .await
        .unwrap();
    assert_eq!(pass, SystemErrorPass::default(), "no system error to retry");

    // A new submission waits with it.
    let (waiting, _) = new_submission(&db).await;
    assert_eq!(claimable(&db).await, 0, "a parked type is not claimed");
    assert_eq!(sub(&db, waiting.id).await.status, SubmissionStatus::Queued);

    provider(&db, true).await;
    assert_eq!(claimable(&db).await, 2, "both resume");
}

/// What one replica has loaded: `plugin` registered every key it names.
fn loaded(plugin: &str, keys: [(crate::providers::Provided, &str); 4]) -> crate::providers::Loaded {
    let mut loaded = crate::providers::Loaded::default();
    for (kind, key) in keys {
        loaded
            .of_mut(kind)
            .insert(key.to_string(), vec![plugin.to_string()]);
    }
    loaded
}

/// Every key the submission [`new_submission`] makes needs, of `problem`.
fn unit_keys(problem: &crate::entity::problem::Model) -> [(crate::providers::Provided, &str); 4] {
    use crate::providers::Provided;
    [
        (Provided::ContestType, "standard"),
        (Provided::ProblemType, problem.problem_type.as_str()),
        (Provided::CheckerFormat, problem.checker_format.as_str()),
        (Provided::Language, "cpp"),
    ]
}

/// Records `peer` as a live replica that has `loaded` loaded.
async fn peer(db: &DatabaseConnection, loaded: &crate::providers::Loaded) {
    live(db, "peer", loaded).await;
}

/// A replica takes a unit only when it has every plugin the unit needs
/// loaded: its contest type's, its problem type's evaluator and its checker
/// format's. While a live peer has one of them loaded and this replica does
/// not yet, the unit stays `Queued` for the peer, or for this replica once
/// it loads it; a key no live replica has loaded is taken, to fail visibly.
#[tokio::test]
async fn a_replica_claims_only_work_whose_every_plugin_it_has_loaded() {
    use crate::providers::{Loaded, Provided};
    let (_pg, db) = crate::test_support::postgres().await;
    new_submission(&db).await;
    let problem = crate::entity::problem::Entity::find()
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    let keys = unit_keys(&problem);
    let everything = loaded("plugin", keys);
    let without = |kind: Provided| {
        loaded(
            "plugin",
            keys.map(|(k, key)| (k, if k == kind { "other" } else { key })),
        )
    };
    peer(&db, &everything).await;
    let claim = |local: Loaded| {
        let db = db.clone();
        async move {
            claim_judgements(&db, "here", TEN, &local)
                .await
                .unwrap()
                .units
                .len()
        }
    };
    for kind in crate::providers::KINDS {
        assert_eq!(claim(without(kind)).await, 0, "{kind:?}");
    }
    // The peer has the evaluator no more: no live replica does, so the
    // replica missing it takes the unit, to fail it visibly.
    peer(&db, &without(Provided::ProblemType)).await;
    assert_eq!(claim(without(Provided::ProblemType)).await, 1);
}

/// A key resolves to its fleet-wide provider, the enabled plugin providing
/// it whose id sorts first, on every replica alike: a replica that has only
/// another provider of the contest type loaded leaves the unit to the live
/// peer that has the first, instead of judging it with its own plugin under
/// that plugin's config. Once the first is disabled, the next one is the
/// provider, and this replica takes the unit.
#[tokio::test]
async fn a_replica_runs_a_key_only_on_its_fleet_wide_provider() {
    let (_pg, db) = crate::test_support::postgres().await;
    new_submission(&db).await;
    let problem = crate::entity::problem::Entity::find()
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    let contest = |id: &str, enabled: bool| {
        format!(
            "INSERT INTO plugin (id, is_enabled, governs) \
             VALUES ('{id}', {enabled}, \
                     '{{\"visibility\": false, \"contest_types\": [\"standard\"], \"problem_types\": [], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}}') \
             ON CONFLICT (id) DO UPDATE SET is_enabled = EXCLUDED.is_enabled"
        )
    };
    exec(&db, &contest("a-contest", true)).await;
    exec(&db, &contest("b-contest", true)).await;
    let with_contest = |plugin: &str| {
        let mut l = loaded("plugin", unit_keys(&problem));
        l.contest_types
            .insert("standard".into(), vec![plugin.to_string()]);
        l
    };
    peer(&db, &with_contest("a-contest")).await;
    let here = with_contest("b-contest");
    live(&db, "here", &here).await;
    let claimed = claim_judgements(&db, "here", TEN, &here).await.unwrap();
    assert_eq!(claimed.units.len(), 0, "the peer has the provider loaded");

    exec(&db, &contest("a-contest", false)).await;
    let claimed = claim_judgements(&db, "here", TEN, &here).await.unwrap();
    assert_eq!(claimed.units.len(), 1, "b-contest is the provider now");
}

/// Work needs exactly the plugins it uses. Its problem's checker is a need
/// only when the problem type's fleet-wide evaluator uses a checker: with
/// the checker plugin disabled, work of an evaluator that declared no
/// checker is still claimed, by a replica that has no checker loaded. Its
/// language is a need like any other: with the language plugin disabled the
/// work is parked, and a replica without it loaded leaves it to a live peer
/// that has it.
#[tokio::test]
async fn work_needs_its_language_and_a_checker_only_when_its_evaluator_uses_one() {
    let (_pg, db) = crate::test_support::postgres().await;
    new_submission(&db).await;
    let problem = crate::entity::problem::Entity::find()
        .one(&db)
        .await
        .unwrap()
        .unwrap();
    let governs = |id: &str, enabled: bool, field: &str, key: &str, unchecked: &str| {
        format!(
            "INSERT INTO plugin (id, is_enabled, governs) VALUES ('{id}', {enabled}, \
               jsonb_build_object('visibility', false, 'contest_types', '[]'::jsonb, \
                 'problem_types', '[]'::jsonb, 'checker_formats', '[]'::jsonb, \
                 'languages', '[]'::jsonb, 'unchecked_problem_types', '{unchecked}'::jsonb, 'hooks', '[]'::jsonb, 'judging_inputs', '[]'::jsonb, 'checker_languages', '[]'::jsonb, 'practice_contest_types', '[]'::jsonb, 'config_namespaces', '[]'::jsonb, 'outside_contest', '[]'::jsonb) \
               || jsonb_build_object('{field}', jsonb_build_array('{key}'))) \
             ON CONFLICT (id) DO UPDATE SET is_enabled = EXCLUDED.is_enabled, \
                                            governs = EXCLUDED.governs"
        )
    };
    exec(
        &db,
        &governs(
            "checkers",
            false,
            "checker_formats",
            &problem.checker_format,
            "[]",
        ),
    )
    .await;
    exec(
        &db,
        &governs("eval", true, "problem_types", &problem.problem_type, "[]"),
    )
    .await;
    assert_eq!(
        claimable(&db).await,
        0,
        "parked: its evaluator uses the disabled checker"
    );

    let unchecked = format!("[\"{}\"]", problem.problem_type);
    exec(
        &db,
        &governs(
            "eval",
            true,
            "problem_types",
            &problem.problem_type,
            &unchecked,
        ),
    )
    .await;
    let mut no_checker = every_enabled(&db).await;
    no_checker.checker_formats.clear();
    live(&db, "here", &no_checker).await;
    let claimed = claim_judgements(&db, "here", TEN, &no_checker)
        .await
        .unwrap();
    assert_eq!(claimed.units.len(), 1, "its evaluator uses no checker");
    let ids: Vec<i32> = claimed.units.iter().map(|c| c.unit.judgement.id).collect();
    super::unit::release_claimed(&db, Unit::Judgement, "here", &ids)
        .await
        .unwrap();

    exec(&db, &governs("langs", false, "languages", "cpp", "[]")).await;
    assert_eq!(
        claimable(&db).await,
        0,
        "parked: its language plugin is disabled"
    );
    exec(&db, &governs("langs", true, "languages", "cpp", "[]")).await;
    peer(&db, &loaded("langs", unit_keys(&problem))).await;
    let mut no_language = every_enabled(&db).await;
    no_language.languages.clear();
    no_language.checker_formats.clear();
    live(&db, "here", &no_language).await;
    let claimed = claim_judgements(&db, "here", TEN, &no_language)
        .await
        .unwrap();
    assert_eq!(
        claimed.units.len(),
        0,
        "the peer has its language plugin loaded"
    );
}

/// Records `standard` (the problem type [`new_submission`] uses) as
/// evaluated by one plugin, enabled or not.
async fn evaluator(db: &DatabaseConnection, enabled: bool) {
    exec(
        db,
        &format!(
            "INSERT INTO plugin (id, is_enabled, governs) \
             VALUES ('eval', {enabled}, \
                     '{{\"visibility\": false, \"contest_types\": [], \"problem_types\": [\"standard\"], \"checker_formats\": [], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}}') \
             ON CONFLICT (id) DO UPDATE SET is_enabled = EXCLUDED.is_enabled"
        ),
    )
    .await;
}

/// A unit needs its problem's checker as much as its other plugins: while
/// every plugin that resolves its checker format is disabled, its work is
/// parked, unclaimed, until one is enabled.
#[tokio::test]
async fn work_whose_checker_plugin_is_disabled_is_parked_until_it_is_enabled() {
    let (_pg, db) = crate::test_support::postgres().await;
    new_submission(&db).await;
    let format = crate::entity::problem::Entity::find()
        .one(&db)
        .await
        .unwrap()
        .unwrap()
        .checker_format;
    let checker = |enabled: bool| {
        format!(
            "INSERT INTO plugin (id, is_enabled, governs) \
             VALUES ('checkers', {enabled}, \
                     '{{\"visibility\": false, \"contest_types\": [], \"problem_types\": [], \"checker_formats\": [\"{format}\"], \"languages\": [], \"unchecked_problem_types\": [], \"hooks\": [], \"judging_inputs\": [], \"checker_languages\": [], \"practice_contest_types\": [], \"config_namespaces\": [], \"outside_contest\": []}}') \
             ON CONFLICT (id) DO UPDATE SET is_enabled = EXCLUDED.is_enabled"
        )
    };
    exec(&db, &checker(false)).await;
    assert_eq!(claimable(&db).await, 0, "parked work is not claimed");
    exec(&db, &checker(true)).await;
    assert_eq!(claimable(&db).await, 1, "it resumes");
}

/// A unit needs its problem type's evaluator as much as its contest type's
/// plugin: while every evaluator of the problem type is disabled, its work
/// is parked exactly as for a disabled contest plugin. A failure the disable
/// causes goes back to `Queued` spending nothing, a system error awaiting
/// its retry is handed back instead of burning the budget, and nothing is
/// claimed until an evaluator is enabled.
#[tokio::test]
async fn work_whose_evaluator_plugin_is_disabled_is_parked_until_it_is_enabled() {
    let (_pg, db) = crate::test_support::postgres().await;
    evaluator(&db, true).await;
    let (cut, _) = new_submission(&db).await;
    let claimed = claim_one(&db, "srv").await;
    let (erred, _) = new_submission(&db).await;
    let failed = claim_one(&db, "srv").await;
    finish(&db, &failed.judgement, Verdict::SystemError).await;

    evaluator(&db, false).await;
    assert_eq!(
        fail_dispatch(
            &db,
            Unit::Judgement,
            claimed.judgement.id,
            claimed.judgement.judge_epoch,
            &DispatchFailure::judging(HostCode::PluginExecutionError, "no evaluator"),
        )
        .await
        .unwrap(),
        DispatchFailed::HandedBack
    );
    let pass = retry_system_errors(
        &db,
        RetryBudget::new(1),
        10,
        &running_everything(&db, "srv").await,
    )
    .await
    .unwrap();
    assert_eq!(pass.handed_back, 1, "{pass:?}");
    assert_eq!(pass.requeued, 0, "{pass:?}");
    for id in [cut.id, erred.id] {
        let s = sub(&db, id).await;
        assert_eq!(s.status, SubmissionStatus::Queued);
        assert_eq!(s.system_error_retries, 0, "no budget is spent");
    }
    assert_eq!(claimable(&db).await, 0, "parked work is not claimed");

    evaluator(&db, true).await;
    assert_eq!(claimable(&db).await, 2, "both resume");
}

/// A system error awaiting its retry whose problem no other work names is
/// handed back while its evaluator is disabled, as one beside queued work
/// of its problem is: the retry reads the problems of the judgements it
/// decides, never only those of queued or in-flight work.
#[tokio::test]
async fn a_lone_system_error_of_a_parked_evaluator_is_handed_back() {
    let (_pg, db) = crate::test_support::postgres().await;
    evaluator(&db, true).await;
    let (erred, _) = new_submission(&db).await;
    let failed = claim_one(&db, "srv").await;
    finish(&db, &failed.judgement, Verdict::SystemError).await;

    evaluator(&db, false).await;
    let pass = retry_system_errors(
        &db,
        RetryBudget::new(1),
        10,
        &running_everything(&db, "srv").await,
    )
    .await
    .unwrap();
    assert_eq!((pass.handed_back, pass.requeued), (1, 0), "{pass:?}");
    assert_eq!(
        sub(&db, erred.id).await.system_error_retries,
        0,
        "no budget is spent"
    );
}

/// A system error whose budget is spent and whose problem no other work
/// names is not confirmed while its evaluator is disabled: the disable is
/// never the verdict.
#[tokio::test]
async fn a_lone_spent_system_error_of_a_parked_evaluator_is_not_confirmed() {
    let (_pg, db) = crate::test_support::postgres().await;
    evaluator(&db, true).await;
    let (erred, _) = new_submission(&db).await;
    exec(
        &db,
        &format!(
            "UPDATE submission SET system_error_retries = 1 WHERE id = {}",
            erred.id
        ),
    )
    .await;
    let failed = claim_one(&db, "srv").await;
    finish(&db, &failed.judgement, Verdict::SystemError).await;

    evaluator(&db, false).await;
    let pass = retry_system_errors(
        &db,
        RetryBudget::new(1),
        10,
        &running_everything(&db, "srv").await,
    )
    .await
    .unwrap();
    assert!(pass.confirmed.is_empty(), "{pass:?}");
    assert_eq!(pass.handed_back, 1, "{pass:?}");
}

/// A failure judging the submission that is still awaiting its retry when
/// the provider is disabled goes back to the queue with its budget kept, so
/// its history shows no finalized attempt the submission does not: both wait
/// parked, queued. Once the provider is back it is judged again; an error
/// with its budget spent is not confirmed while the type is parked either.
#[tokio::test]
async fn a_system_error_awaiting_its_retry_is_handed_back_when_its_type_is_parked() {
    let (_pg, db) = crate::test_support::postgres().await;
    provider(&db, true).await;
    let budget = RetryBudget::new(1);
    for spent in [0, 1] {
        let (s, _) = new_submission(&db).await;
        exec(
            &db,
            &format!(
                "UPDATE submission SET system_error_retries = {spent} WHERE id = {}",
                s.id
            ),
        )
        .await;
        let claimed = claim_one(&db, "srv").await;
        fail_dispatch(
            &db,
            Unit::Judgement,
            claimed.judgement.id,
            claimed.judgement.judge_epoch,
            &DispatchFailure::judging(HostCode::PluginError, "boom"),
        )
        .await
        .unwrap();

        provider(&db, false).await;
        let pass = retry_system_errors(&db, budget, 10, &running_everything(&db, "srv").await)
            .await
            .unwrap();
        assert_eq!((pass.handed_back, pass.requeued), (1, 0), "spent {spent}");
        assert!(pass.confirmed.is_empty(), "spent {spent}");
        let j = judgement(&db, claimed.judgement.id).await;
        assert_eq!(
            (j.status, j.is_finalized),
            (SubmissionStatus::Queued, false)
        );
        let shown = sub(&db, s.id).await;
        assert_eq!(shown.status, SubmissionStatus::Queued);
        assert_eq!(shown.system_error_retries, spent, "no budget spent");
        assert_eq!(claimable(&db).await, 0, "it waits parked");

        provider(&db, true).await;
        assert_eq!(claimable(&db).await, 1, "judged again once enabled");
        finish(
            &db,
            &judgement(&db, claimed.judgement.id).await,
            Verdict::Accepted,
        )
        .await;
    }
}

/// A system error that stands stays what the submission shows when its
/// contest type is parked: parking holds back only work still undecided, so
/// a decided error is never taken back. A plugin's standing error, a refusal
/// and an error the retry confirmed alike.
#[tokio::test]
async fn a_system_error_that_stands_stays_shown_when_its_type_is_parked() {
    let (_pg, db) = crate::test_support::postgres().await;
    provider(&db, true).await;
    let budget = RetryBudget::new(0);
    let (_, refused) = new_submission(&db).await;
    let claimed = claim_one(&db, "srv").await;
    fail_dispatch(
        &db,
        Unit::Judgement,
        claimed.judgement.id,
        claimed.judgement.judge_epoch,
        &DispatchFailure::refused("no"),
    )
    .await
    .unwrap();
    let (_, confirmed) = new_submission(&db).await;
    let claimed = claim_one(&db, "srv").await;
    fail_dispatch(
        &db,
        Unit::Judgement,
        claimed.judgement.id,
        claimed.judgement.judge_epoch,
        &DispatchFailure::judging(HostCode::PluginError, "boom"),
    )
    .await
    .unwrap();
    let pass = retry_system_errors(&db, budget, 10, NO_TYPES)
        .await
        .unwrap();
    assert_eq!(pass.confirmed.len(), 1);

    provider(&db, false).await;
    let pass = retry_system_errors(&db, budget, 10, NO_TYPES)
        .await
        .unwrap();
    assert_eq!(pass, SystemErrorPass::default(), "nothing is taken back");
    for j in [refused, confirmed] {
        let shown = sub(&db, j.submission_id).await;
        assert_eq!(shown.status, SubmissionStatus::SystemError);
        let j = judgement(&db, j.id).await;
        assert!(j.error_stands && j.is_finalized);
    }
}

/// While its type is parked no system error spends budget, however many
/// await a decision and however small the batch: one pick decides each.
#[tokio::test]
async fn no_system_error_retry_is_spent_while_its_type_is_parked() {
    let (_pg, db) = crate::test_support::postgres().await;
    provider(&db, true).await;
    let mut failed = Vec::new();
    for _ in 0..3 {
        let (s, _) = new_submission(&db).await;
        let claimed = claim_one(&db, "srv").await;
        fail_dispatch(
            &db,
            Unit::Judgement,
            claimed.judgement.id,
            claimed.judgement.judge_epoch,
            &DispatchFailure::judging(HostCode::PluginError, "boom"),
        )
        .await
        .unwrap();
        failed.push(s.id);
    }
    provider(&db, false).await;
    let pass = retry_system_errors(
        &db,
        RetryBudget::new(5),
        2,
        &running_everything(&db, "srv").await,
    )
    .await
    .unwrap();
    assert_eq!((pass.handed_back, pass.requeued), (2, 0));
    let pass = retry_system_errors(
        &db,
        RetryBudget::new(5),
        2,
        &running_everything(&db, "srv").await,
    )
    .await
    .unwrap();
    assert_eq!((pass.handed_back, pass.requeued), (1, 0));
    for id in failed {
        let s = sub(&db, id).await;
        assert_eq!(s.status, SubmissionStatus::Queued);
        assert_eq!(s.system_error_retries, 0, "no budget spent while parked");
    }
}

/// A code run ends by the judgement's rule: an attempt the platform lost
/// goes back to the queue with no retry spent, so does one whose type is
/// parked, and anything else is finalized as a system error.
#[tokio::test]
async fn a_failed_code_run_is_handed_back_or_finalized_by_the_judgements_rule() {
    let (_pg, db) = crate::test_support::postgres().await;
    provider(&db, true).await;
    let claim = |db: DatabaseConnection| async move {
        let mut runs = claim_code_runs(&db, "srv", TEN, &running_everything(&db, "srv").await)
            .await
            .unwrap()
            .units;
        assert_eq!(runs.len(), 1, "exactly one code run is claimable");
        runs.remove(0).unit
    };
    let run = new_code_run(&db).await;
    let lost = DispatchFailure::from(super::fault::Recorded {
        fault: OperationFault::OperationLost.into(),
        message: "lost".into(),
    });
    let judging = DispatchFailure::judging(HostCode::PluginError, "boom");
    let find = |db: DatabaseConnection, id| async move {
        code_run::Entity::find_by_id(id)
            .one(&db)
            .await
            .unwrap()
            .unwrap()
    };

    let claimed = claim(db.clone()).await;
    let outcome = fail_dispatch(&db, Unit::CodeRun, run.id, claimed.judge_epoch, &lost)
        .await
        .unwrap();
    assert_eq!(outcome, DispatchFailed::HandedBack);
    let after = find(db.clone(), run.id).await;
    assert_eq!(after.status, SubmissionStatus::Queued);
    assert_eq!(after.dispatch_retries, 0);
    assert!(
        after.judge_epoch > claimed.judge_epoch,
        "the lost dispatch is fenced"
    );

    let claimed = claim(db.clone()).await;
    provider(&db, false).await;
    let outcome = fail_dispatch(&db, Unit::CodeRun, run.id, claimed.judge_epoch, &judging)
        .await
        .unwrap();
    assert_eq!(outcome, DispatchFailed::HandedBack, "parked");
    assert_eq!(
        find(db.clone(), run.id).await.status,
        SubmissionStatus::Queued
    );

    provider(&db, true).await;
    let claimed = claim(db.clone()).await;
    let outcome = fail_dispatch(&db, Unit::CodeRun, run.id, claimed.judge_epoch, &judging)
        .await
        .unwrap();
    assert_eq!(outcome, DispatchFailed::SystemError);
    let after = find(db.clone(), run.id).await;
    assert_eq!(after.status, SubmissionStatus::SystemError);
    assert_eq!(after.error_code.as_deref(), Some("PLUGIN_ERROR"));
}

/// A judgement superseded before it finished never got a verdict: it ends
/// `Superseded`, history and not a system error, which no retry takes and
/// which cannot be applied back.
#[tokio::test]
async fn a_judgement_superseded_unfinished_ends_superseded() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (s, first) = new_submission(&db).await;
    claim_one(&db, "srv").await;
    rejudge(&db, s.id, true).await;
    let superseded = judgement(&db, first.id).await;
    assert_eq!(superseded.status, SubmissionStatus::Superseded);
    assert!(superseded.is_finalized && !superseded.is_current);
    let pass = retry_system_errors(&db, RetryBudget::new(5), 10, NO_TYPES)
        .await
        .unwrap();
    assert_eq!(pass, SystemErrorPass::default(), "nothing to re-judge");

    let txn = db.begin().await.unwrap();
    assert!(matches!(
        apply_judgement(&txn, s.id, first.id, false).await.unwrap(),
        ApplyJudgement::Superseded
    ));
}

/// In-flight work of a parked type whose owner was lost goes back without
/// spending a dispatch retry, even with the budget spent.
#[tokio::test]
async fn lapsed_work_of_a_parked_type_is_handed_back() {
    let (_pg, db) = crate::test_support::postgres().await;
    provider(&db, true).await;
    let (s, j) = new_submission(&db).await;
    provider(&db, false).await;
    abandon(&db, 0).await;
    let reclaimed = steal(&db).await;
    assert_eq!((reclaimed.requeued, reclaimed.exhausted), (1, 0));
    let after = judgement(&db, j.id).await;
    assert_eq!(after.status, SubmissionStatus::Queued);
    assert_eq!(after.dispatch_retries, 0);
    assert_eq!(sub(&db, s.id).await.status, SubmissionStatus::Queued);
}

/// Work whose provider is enabled but loaded on no live replica (it failed
/// to load everywhere, or the fleet is reloading it) is parked, not taken
/// to fail: no replica claims it, and it stays `Queued`. Once a live
/// replica has the provider loaded, that replica takes it, and a replica
/// without it still does not.
#[tokio::test]
async fn work_whose_provider_is_loaded_nowhere_is_parked_until_a_replica_loads_it() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (submission, _) = new_submission(&db).await;
    evaluator(&db, true).await;
    live(&db, "srv", NO_TYPES).await;
    let nothing = claim_judgements(&db, "srv", TEN, NO_TYPES).await.unwrap();
    assert_eq!(nothing.units.len(), 0, "parked, not taken to fail");
    assert_eq!(
        sub(&db, submission.id).await.status,
        SubmissionStatus::Queued
    );

    let with_evaluator = every_enabled(&db).await;
    peer(&db, &with_evaluator).await;
    let nothing = claim_judgements(&db, "srv", TEN, NO_TYPES).await.unwrap();
    assert_eq!(nothing.units.len(), 0, "left to the replica that loads it");
    let claimed = claim_judgements(&db, "peer", TEN, &with_evaluator)
        .await
        .unwrap();
    assert_eq!(claimed.units.len(), 1);
}

/// A unit ends as a system error by one rule
/// (`SubmissionLifecycle::ends_in_system_error`): the judging scans read a
/// finished row by its SQL form (`unit::system_error`), and a plugin's write
/// is read by it too (`plugin_writes`), so the two never disagree on any
/// status and verdict.
#[tokio::test]
async fn a_system_error_is_read_by_one_rule_in_sql_and_in_rust() {
    let (_pg, db) = crate::test_support::postgres().await;
    let verdicts = std::iter::once(None).chain(Verdict::ALL.iter().map(|v| Some(v.as_str())));
    for status in SubmissionStatus::ALL {
        for verdict in verdicts.clone() {
            let sql = format!(
                "SELECT {rule} AS ends FROM (VALUES ('{status}'::text, {verdict}::text)) \
                 AS u(status, verdict)",
                rule = super::unit::system_error("u"),
                status = status.as_str(),
                verdict = verdict.map_or("NULL".to_string(), |v| format!("'{v}'")),
            );
            let ends: bool = db
                .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
                .await
                .unwrap()
                .unwrap()
                .try_get("", "ends")
                .unwrap();
            assert_eq!(
                ends,
                status.ends_in_system_error(verdict == Some(Verdict::SystemError.as_str())),
                "{status:?} {verdict:?}"
            );
        }
    }
    // A plugin's write ends its unit by the same rule.
    use broccoli_server_sdk::types::SubmissionStatus as Written;
    for written in [
        Written::Compiling,
        Written::Running,
        Written::Judged,
        Written::CompilationError,
    ] {
        for system_error in [false, true] {
            assert_eq!(
                super::plugin_writes::ends_in_system_error(
                    Some(written),
                    &Some(system_error.then_some(broccoli_server_sdk::types::Verdict::SystemError)),
                ),
                written.lifecycle().ends_in_system_error(system_error),
                "{written:?} {system_error}"
            );
        }
    }
}

/// A server whose own heartbeat row aged past the live window (its heartbeat
/// waited on a saturated pool) still claims the work it has every provider
/// of loaded: what it has loaded is known locally (`Loaded::here`), so its
/// own stale row never parks the queue while it admits new work. A peer it
/// does not know is live still counts only by its heartbeat.
#[tokio::test]
async fn a_server_whose_own_heartbeat_is_stale_still_claims_what_it_runs() {
    let (_pg, db) = crate::test_support::postgres().await;
    new_submission(&db).await;
    evaluator(&db, true).await;
    let loaded = running_everything(&db, "srv").await;
    exec(
        &db,
        "UPDATE plugin_replica SET heartbeat_at = NOW() - INTERVAL '1 minute' \
          WHERE server_id = 'srv'",
    )
    .await;
    let claimed = claim_judgements(&db, "srv", TEN, &loaded).await.unwrap();
    assert_eq!(claimed.units.len(), 1, "its own loads count as live");

    // A replica that loads nothing claims nothing however stale the peer.
    new_submission(&db).await;
    live(&db, "other", NO_TYPES).await;
    let nothing = claim_judgements(&db, "other", TEN, NO_TYPES).await.unwrap();
    assert_eq!(nothing.units.len(), 0);
}

/// Queues `n` copies of submission `seed`, each with a copy of its
/// judgement `seed_judgement`, as a burst of submits leaves them.
async fn queue_copies(db: &DatabaseConnection, seed: i32, seed_judgement: i32, n: i64) {
    let columns = |table: &str, skip: &str| {
        format!(
            "(SELECT string_agg(quote_ident(column_name), ', ') FROM information_schema.columns \
              WHERE table_name = '{table}' AND column_name NOT IN ({skip}))"
        )
    };
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT {} AS s, {} AS j",
                columns("submission", "'id', 'attempt_id'"),
                columns("submission_judgement", "'id', 'submission_id'"),
            ),
        ))
        .await
        .unwrap()
        .unwrap();
    let (s, j): (String, String) = (row.try_get("", "s").unwrap(), row.try_get("", "j").unwrap());
    exec(
        db,
        &format!(
            "WITH copies AS (INSERT INTO submission ({s}) \
                             SELECT {s} FROM submission, generate_series(1, {n}) \
                             WHERE id = {seed} RETURNING id) \
             INSERT INTO submission_judgement (submission_id, {j}) \
             SELECT copies.id, {j} FROM copies, \
                    (SELECT * FROM submission_judgement WHERE id = {seed_judgement}) seed"
        ),
    )
    .await;
    exec(db, "ANALYZE submission").await;
    exec(db, "ANALYZE submission_judgement").await;
}

/// Adds `n` copies of submission `seed`, each judged and finalized as
/// accepted with its judgement: a contest's judged history, beside the
/// queue.
async fn judged_copies(db: &DatabaseConnection, seed: i32, seed_judgement: i32, n: i64) {
    let before: i32 = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT COALESCE(max(id), 0) AS id FROM submission".to_string(),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "id")
        .unwrap();
    queue_copies(db, seed, seed_judgement, n).await;
    exec(
        db,
        &format!(
            "UPDATE submission_judgement SET status = 'Judged', verdict = 'Accepted', \
                    is_finalized = TRUE \
              WHERE submission_id > {before}"
        ),
    )
    .await;
    exec(
        db,
        &format!(
            "UPDATE submission SET status = 'Judged', verdict = 'Accepted' WHERE id > {before}"
        ),
    )
    .await;
    exec(db, "VACUUM ANALYZE submission").await;
    exec(db, "VACUUM ANALYZE submission_judgement").await;
}

/// Adds `n` copies of problem `seed` and gives every problem without one a
/// stored checker source whose file the checker compiles
/// (`all:checker_source`): an archive no queued unit names.
async fn archive_copies(db: &DatabaseConnection, seed: i32, n: i64) {
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT string_agg(quote_ident(column_name), ', ') AS c \
               FROM information_schema.columns \
              WHERE table_name = 'problem' AND column_name <> 'id'"
                .to_string(),
        ))
        .await
        .unwrap()
        .unwrap();
    let columns: String = row.try_get("", "c").unwrap();
    exec(
        db,
        &format!(
            "INSERT INTO problem ({columns}) \
             SELECT {columns} FROM problem, generate_series(1, {n}) WHERE id = {seed}"
        ),
    )
    .await;
    crate::services::plugin_config::store_for_every_problem_unchecked(
        db,
        "all:checker_source",
        &serde_json::json!({ "files": [{ "filename": "checker.cpp" }] }),
    )
    .await
    .unwrap();
    exec(db, "ANALYZE problem").await;
    exec(db, "ANALYZE plugin_config").await;
}

/// A statement that reads the fleet predicates, built for the transaction
/// that turned JIT off for it.
type FleetStatement = fn(&crate::providers::JitOff, &crate::providers::Loaded) -> Statement;

/// The plan of `statement`, unexecuted, in a transaction of `db` that
/// turned JIT off as every reader of the predicates does: its total cost.
async fn plan_cost(
    db: &DatabaseConnection,
    statement: FleetStatement,
    loaded: &crate::providers::Loaded,
) -> f64 {
    let txn = db.begin().await.unwrap();
    let jit = crate::providers::jit_off(&txn).await.unwrap();
    let statement = statement(&jit, loaded);
    let explained = Statement {
        sql: format!("EXPLAIN (FORMAT JSON) {}", statement.sql),
        ..statement
    };
    let row = txn.query_one_raw(explained).await.unwrap().unwrap();
    txn.rollback().await.unwrap();
    let plan: serde_json::Value = row.try_get_by_index(0).unwrap();
    plan[0]["Plan"]["Total Cost"].as_f64().unwrap()
}

/// The rows `statement` reads run once in such a transaction, rolled back:
/// every row each scan of a table in its plan returned or removed by a
/// filter, over all its loops; with how long it took, in ms, and the nodes
/// that read the most, to name what grew.
async fn rows_read(
    db: &DatabaseConnection,
    statement: FleetStatement,
    loaded: &crate::providers::Loaded,
) -> (f64, f64, Vec<(f64, String)>) {
    fn read(node: &serde_json::Value, nodes: &mut Vec<(f64, String)>) -> f64 {
        let n = |key: &str| node[key].as_f64().unwrap_or(0.0);
        // A table's rows are read by the scans that name it; an index scan
        // feeding a heap scan, a join or a sort reads no row of its own.
        let own = if node["Relation Name"].is_string() {
            (n("Actual Rows") + n("Rows Removed by Filter") + n("Rows Removed by Index Recheck"))
                * n("Actual Loops").max(1.0)
        } else {
            0.0
        };
        nodes.push((
            own,
            format!(
                "{} {} {}",
                node["Node Type"].as_str().unwrap_or("?"),
                node["Relation Name"].as_str().unwrap_or(""),
                node["Index Name"].as_str().unwrap_or("")
            ),
        ));
        own + node["Plans"]
            .as_array()
            .map_or(0.0, |plans| plans.iter().map(|p| read(p, nodes)).sum())
    }
    let txn = db.begin().await.unwrap();
    let jit = crate::providers::jit_off(&txn).await.unwrap();
    let statement = statement(&jit, loaded);
    let explained = Statement {
        sql: format!("EXPLAIN (ANALYZE, FORMAT JSON) {}", statement.sql),
        ..statement
    };
    let row = txn.query_one_raw(explained).await.unwrap().unwrap();
    txn.rollback().await.unwrap();
    let plan: serde_json::Value = row.try_get_by_index(0).unwrap();
    let ms = |v: &serde_json::Value| v.as_f64().unwrap_or(0.0);
    let mut nodes = Vec::new();
    let rows = read(&plan[0]["Plan"], &mut nodes);
    nodes.sort_by(|a, b| b.0.total_cmp(&a.0));
    nodes.truncate(5);
    (
        rows,
        ms(&plan[0]["Planning Time"]) + ms(&plan[0]["Execution Time"]),
        nodes,
    )
}

/// How long `statement` takes run once in such a transaction, rolled back:
/// (total ms, of which JIT ms).
async fn timed(
    db: &DatabaseConnection,
    statement: FleetStatement,
    loaded: &crate::providers::Loaded,
) -> (f64, f64) {
    let txn = db.begin().await.unwrap();
    let jit = crate::providers::jit_off(&txn).await.unwrap();
    let statement = statement(&jit, loaded);
    let explained = Statement {
        sql: format!("EXPLAIN (ANALYZE, FORMAT JSON) {}", statement.sql),
        ..statement
    };
    let row = txn.query_one_raw(explained).await.unwrap().unwrap();
    txn.rollback().await.unwrap();
    let plan: serde_json::Value = row.try_get_by_index(0).unwrap();
    let ms = |v: &serde_json::Value| v.as_f64().unwrap_or(0.0);
    (
        ms(&plan[0]["Planning Time"]) + ms(&plan[0]["Execution Time"]),
        ms(&plan[0]["JIT"]["Timing"]["Total"]),
    )
}

/// The claim takes the first units it may run, so what it reads follows
/// what it takes and what the fleet blocks, never the length of the queue.
/// With nothing blocked it reads the same rows at 5,000 queued units as at
/// 20,000 (a queue of a thousand the planner reads whole, as cheaply as by
/// its index). A blocked language no checker compiles in (a disabled
/// language plugin, a common standing state) adds no row per unit to that.
/// Only a blocked key a problem may need (its type, its checker format, a
/// checker's language) has it read the problems of the queue: at most each
/// unit's row and one probe of its submission. Measured by the rows its
/// plan reads, not its estimated cost; it runs without JIT whatever the
/// database's setting (`providers::JitOff`), measured on a session that has
/// it on, as a server behind a pooler or on a database it does not own has.
#[tokio::test]
async fn the_claim_reads_what_it_takes_however_long_the_queue() {
    // What the claim may read beyond a bound that holds no row per unit:
    // an index's growth, the rows of the plugin tables.
    const FLAT_ROWS: f64 = 100.0;
    // The queue from which the planner takes the claim's units by its index.
    const FLAT_FROM: i64 = 5_000;
    // What a queued unit may add while a checker's language is blocked: its
    // row and its submission's.
    const ROWS_PER_UNIT: f64 = 2.5;
    let bench = Bench::new().await;
    let claim: FleetStatement =
        |jit, loaded| super::unit::claim_statement(Unit::Judgement, false, "srv", TEN, loaded, jit);
    let mut queued = 1;
    let mut flat = None;
    let mut over = Vec::new();
    for n in [1, 1_000, 5_000, 20_000] {
        queue_copies(&bench.db, bench.seed, bench.seed_judgement, n - queued).await;
        queued = n;
        exec(&bench.db, "VACUUM ANALYZE submission").await;
        exec(&bench.db, "VACUUM ANALYZE submission_judgement").await;
        let mut unblocked = 0.0;
        for blocked in [
            Blocked::Nothing,
            Blocked::Language,
            Blocked::CheckerLanguage,
        ] {
            bench.block(blocked).await;
            bench
                .measure(&format!("queued {n}, {blocked:?} blocked"))
                .await;
            let (rows, ms, heaviest) = rows_read(&bench.jit_on, claim, &bench.loaded).await;
            eprintln!(
                "queued {n}, {blocked:?} blocked: claim reads {rows:.0} rows, {ms:.1} ms, \
                 most in {heaviest:?}"
            );
            let allowed = match blocked {
                Blocked::Nothing => {
                    unblocked = rows;
                    if n < FLAT_FROM {
                        continue;
                    }
                    *flat.get_or_insert(rows) + FLAT_ROWS
                }
                Blocked::Language => unblocked + FLAT_ROWS,
                Blocked::CheckerLanguage => unblocked + FLAT_ROWS + n as f64 * ROWS_PER_UNIT,
            };
            if rows > allowed {
                over.push(format!(
                    "at {n} queued, {blocked:?} blocked: {rows} rows, at most {allowed}, \
                     most in {heaviest:?}"
                ));
            }
        }
    }
    assert!(
        over.is_empty(),
        "the claim reads more than it takes: {over:#?}"
    );
}

/// The same statements read the problems their work names, never the whole
/// archive: a problem no waiting unit names adds nothing to their plans, nor
/// does its stored checker source, even while a language is blocked, the
/// case that derives a problem's checker language.
#[tokio::test]
async fn the_claims_plan_stays_cheap_however_large_the_archive() {
    // What a problem outside the work may add to a plan: nothing per row a
    // statement reads, at most an index's growth. The plans are measured
    // from an archive large enough that the planner looks problems up by
    // index rather than scanning a table of a few rows.
    const COST_PER_PROBLEM: f64 = 0.01;
    let bench = Bench::new().await;
    let mut problems = 1;
    let mut first = None;
    for n in [1_000, 5_000, 20_000] {
        archive_copies(&bench.db, bench.problem, n - problems).await;
        problems = n;
        bench
            .assert_flat(
                &format!("problems {n}"),
                &mut first,
                (n - 1_000) as f64 * COST_PER_PROBLEM,
            )
            .await;
    }
}

/// A contest's judged history is not work: beside a fixed queue, the
/// claim reads the same rows however many submissions were judged before,
/// so a long contest's claim costs what its first hour's did. Measured by
/// the rows its plan reads, not its estimated cost, which a scan the
/// planner misjudges keeps flat while it reads the whole history.
#[tokio::test]
async fn the_claim_reads_the_same_rows_however_long_the_history() {
    // What a judged submission may add to the rows a claim reads: nothing
    // per row, at most an index's growth.
    const ROWS_PER_JUDGED: f64 = 0.01;
    let bench = Bench::new().await;
    queue_copies(&bench.db, bench.seed, bench.seed_judgement, 4_999).await;
    exec(&bench.db, "VACUUM ANALYZE submission").await;
    exec(&bench.db, "VACUUM ANALYZE submission_judgement").await;
    let claim: FleetStatement =
        |jit, loaded| super::unit::claim_statement(Unit::Judgement, false, "srv", TEN, loaded, jit);
    let mut judged = 0;
    let mut first = None;
    for n in [0, 100_000, 200_000] {
        judged_copies(&bench.db, bench.seed, bench.seed_judgement, n - judged).await;
        judged = n;
        let (rows, ms, heaviest) = rows_read(&bench.jit_on, claim, &bench.loaded).await;
        eprintln!(
            "judged {n} beside 5000 queued: claim reads {rows:.0} rows, {ms:.1} ms, \
             most in {heaviest:?}"
        );
        let base = *first.get_or_insert(rows);
        assert!(
            rows <= base + n as f64 * ROWS_PER_JUDGED,
            "the claim at {n} judged reads {rows} rows, from {base}, most in {heaviest:?}"
        );
    }
}

/// One queued judgement, judged by a fleet plugin whose checker compiles a
/// stored checker source, with a language recorded by a disabled plugin
/// only (so blocked), measured on a session that has JIT on, as a server
/// behind a pooler or on a database it does not own has.
struct Bench {
    _pg: testcontainers::ContainerAsync<testcontainers_modules::postgres::Postgres>,
    db: DatabaseConnection,
    jit_on: DatabaseConnection,
    loaded: crate::providers::Loaded,
    seed: i32,
    seed_judgement: i32,
    problem: i32,
}

impl Bench {
    async fn new() -> Self {
        let (pg, db, url) = crate::test_support::postgres_with_url().await;
        let jit_on = common::db::connect(
            &url,
            &common::db::PgPoolSpec::single_session(),
            &common::db::PgSession::new(crate::database::APP_NAME, 0, false),
        )
        .await
        .unwrap();
        let shown: String = jit_on
            .query_one_raw(Statement::from_string(DbBackend::Postgres, "SHOW jit"))
            .await
            .unwrap()
            .unwrap()
            .try_get_by_index(0)
            .unwrap();
        assert_eq!(shown, "on", "the session measured has JIT on");
        let (seed, seed_judgement) = new_submission(&db).await;
        let problem = crate::entity::problem::Entity::find()
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let governs = |languages: &str, checker_languages: &str| {
            format!(
                "{{\"visibility\": false, \"contest_types\": [\"standard\"], \
                  \"problem_types\": [\"{}\"], \"checker_formats\": [\"{}\"], \
                  \"languages\": {languages}, \"unchecked_problem_types\": [], \"hooks\": [], \
                  \"judging_inputs\": [], \"checker_languages\": {checker_languages}, \
                  \"practice_contest_types\": [], \"config_namespaces\": [], \
                  \"outside_contest\": []}}",
                problem.problem_type, problem.checker_format
            )
        };
        exec(
            &db,
            &format!(
                "INSERT INTO plugin (id, is_enabled, governs) VALUES \
                 ('all', TRUE, '{}'), ('off', FALSE, '{}')",
                governs(
                    "[\"cpp\"]",
                    &format!(
                        "[{{\"namespace\": \"checker_source\", \"format\": \"{}\", \
                           \"extension\": \"cpp\", \"language\": \"cpp\"}}]",
                        problem.checker_format
                    )
                ),
                governs("[\"py\"]", "[]"),
            ),
        )
        .await;
        let loaded = running_everything(&db, "srv").await;
        let bench = Self {
            _pg: pg,
            db,
            jit_on,
            loaded,
            seed: seed.id,
            seed_judgement: seed_judgement.id,
            problem: problem.id,
        };
        archive_copies(&bench.db, bench.problem, 0).await;
        bench
    }

    /// Measures the claim and the parked count, and asserts neither is JIT
    /// compiled and that each costs at most what it cost first plus `growth`.
    async fn assert_flat(&self, step: &str, first: &mut Option<(f64, f64)>, growth: f64) {
        let (claim_cost, parked_cost) = self.measure(step).await;
        let (claim_base, parked_base) = *first.get_or_insert((claim_cost, parked_cost));
        assert!(
            claim_cost <= claim_base + growth,
            "claim at {step} costs {claim_cost}, from {claim_base}"
        );
        assert!(
            parked_cost <= parked_base + growth,
            "parked scan at {step} costs {parked_cost}, from {parked_base}"
        );
    }

    /// The plan costs of the claim and the parked count, logged with how
    /// long each took, asserting neither is JIT compiled.
    async fn measure(&self, step: &str) -> (f64, f64) {
        let claim: FleetStatement = |jit, loaded| {
            super::unit::claim_statement(Unit::Judgement, false, "srv", TEN, loaded, jit)
        };
        let parked: FleetStatement = |jit, _| {
            Statement::from_string(
                DbBackend::Postgres,
                format!(
                    "SELECT count(*) FROM {} WHERE u.status = 'Queued' AND NOT {}",
                    Unit::Judgement.scan_from(),
                    Unit::Judgement.runnable("u.status = 'Queued'", jit)
                ),
            )
        };
        let (claim_cost, parked_cost) = (
            plan_cost(&self.jit_on, claim, &self.loaded).await,
            plan_cost(&self.jit_on, parked, &self.loaded).await,
        );
        let ((claim_ms, claim_jit), (parked_ms, parked_jit)) = (
            timed(&self.jit_on, claim, &self.loaded).await,
            timed(&self.jit_on, parked, &self.loaded).await,
        );
        eprintln!(
            "{step}: claim cost {claim_cost:.0}, {claim_ms:.1} ms (JIT {claim_jit:.1} ms); \
             parked scan cost {parked_cost:.0}, {parked_ms:.1} ms (JIT {parked_jit:.1} ms)"
        );
        assert_eq!(
            (claim_jit, parked_jit),
            (0.0, 0.0),
            "no statement is JIT compiled"
        );
        (claim_cost, parked_cost)
    }

    /// Sets what the fleet blocks to `blocked`, by the plugin rows alone:
    /// the disabled plugin `off` records the language `py` or nothing, and
    /// the fleet plugin `all` declares its checker compiles `py` sources or
    /// only `cpp` ones.
    async fn block(&self, blocked: Blocked) {
        let (languages, checker_py) = match blocked {
            Blocked::Nothing => ("[]", false),
            Blocked::Language => ("[\"py\"]", false),
            Blocked::CheckerLanguage => ("[\"py\"]", true),
        };
        exec(
            &self.db,
            &format!(
                "UPDATE plugin SET governs = jsonb_set(governs, '{{languages}}', '{languages}') \
                  WHERE id = 'off'"
            ),
        )
        .await;
        exec(
            &self.db,
            &format!(
                "UPDATE plugin SET governs = jsonb_set(governs, '{{checker_languages}}', \
                        (SELECT COALESCE(jsonb_agg(l), '[]') FROM jsonb_array_elements(governs->'checker_languages') l \
                          WHERE l->>'language' <> 'py') \
                        || CASE WHEN {checker_py} \
                                THEN jsonb_build_array(governs->'checker_languages'->0 \
                                     || '{{\"extension\": \"py\", \"language\": \"py\"}}') \
                                ELSE '[]'::jsonb END) \
                  WHERE id = 'all'"
            ),
        )
        .await;
    }
}

/// What a [`Bench`]'s fleet blocks ([`Bench::block`]).
#[derive(Debug, Clone, Copy)]
enum Blocked {
    Nothing,
    /// A language no checker compiles in: no problem's checker language can
    /// be it.
    Language,
    /// A language the fleet's checker compiles sources in.
    CheckerLanguage,
}

/// Holds `problem_id` (every problem when `None`) as the operations view
/// does, returning the hold's id.
async fn hold(db: &DatabaseConnection, problem_id: Option<i32>) -> i32 {
    let (user_id, _) = owner_ids(db).await;
    match crate::services::judging_holds::place(db, problem_id, "fixing tests", user_id)
        .await
        .unwrap()
    {
        crate::services::judging_holds::Placed::Held(hold) => hold.id,
        other => panic!("held: {other:?}"),
    }
}

#[tokio::test]
async fn a_held_problem_stays_queued_and_others_are_judged() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (held_sub, held_j) = new_submission(&db).await;
    exec(
        &db,
        "INSERT INTO problem (problem_type, default_contest_type, title, content, time_limit, \
                              memory_limit, checker_format, created_at, updated_at) \
         VALUES ('standard', 'standard', 'other', 'c', 1000, 262144, 'lines', NOW(), NOW())",
    )
    .await;
    let (other_sub, other_j) = new_submission(&db).await;
    exec(
        &db,
        &format!(
            "UPDATE submission SET problem_id = (SELECT MAX(id) FROM problem) WHERE id = {}",
            other_sub.id
        ),
    )
    .await;
    let id = hold(&db, Some(held_sub.problem_id)).await;

    let claimed = claim_running_everything(&db, "srv").await.units;
    let ids: Vec<i32> = claimed.iter().map(|c| c.unit.judgement.id).collect();
    assert_eq!(ids, [other_j.id], "only the problem not held is claimed");
    assert_eq!(
        judgement(&db, held_j.id).await.status,
        SubmissionStatus::Queued
    );

    let holds = crate::services::judging_holds::list(&db).await.unwrap();
    assert_eq!(holds.len(), 1);
    assert_eq!(
        holds[0].waiting, 1,
        "the hold counts the work it keeps waiting"
    );

    assert!(
        crate::services::judging_holds::release(&db, id)
            .await
            .unwrap()
    );
    let claimed = claim_running_everything(&db, "srv").await.units;
    let ids: Vec<i32> = claimed.iter().map(|c| c.unit.judgement.id).collect();
    assert_eq!(ids, [held_j.id], "released, the held work is claimed");
    assert!(
        !crate::services::judging_holds::release(&db, id)
            .await
            .unwrap(),
        "a released hold is gone"
    );
}

#[tokio::test]
async fn holding_everything_holds_judgements_and_code_runs() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (_, j) = new_submission(&db).await;
    let run = new_code_run(&db).await;
    let id = hold(&db, None).await;
    // Holding again keeps the one hold and takes the new reason.
    assert_eq!(hold(&db, None).await, id);

    assert!(claim_running_everything(&db, "srv").await.units.is_empty());
    assert!(
        claim_code_runs(&db, "srv", TEN, NO_TYPES)
            .await
            .unwrap()
            .units
            .is_empty()
    );

    crate::services::judging_holds::release(&db, id)
        .await
        .unwrap();
    let claimed = claim_one(&db, "srv").await;
    assert_eq!(claimed.judgement.id, j.id);
    let runs = claim_code_runs(&db, "srv", TEN, NO_TYPES)
        .await
        .unwrap()
        .units;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].unit.id, run.id);
}

#[tokio::test]
async fn releasing_a_hold_wakes_every_claim_fiber() {
    let (_pg, db, url) = crate::test_support::postgres_with_url().await;
    let id = hold(&db, None).await;
    let mut listener = sea_orm::sqlx::postgres::PgListener::connect(&url)
        .await
        .unwrap();
    listener.listen(CLAIM_CHANNEL).await.unwrap();
    crate::services::judging_holds::release(&db, id)
        .await
        .unwrap();
    assert_eq!(
        ClaimWake::parse(&next_claim_wake(&mut listener).await),
        Some(ClaimWake::Queued)
    );
}

#[tokio::test]
async fn holding_a_problem_that_does_not_exist_holds_nothing() {
    let (_pg, db) = crate::test_support::postgres().await;
    let (user_id, _) = owner_ids(&db).await;
    let placed = crate::services::judging_holds::place(&db, Some(999_999), "x", user_id)
        .await
        .unwrap();
    assert_eq!(
        placed,
        crate::services::judging_holds::Placed::NoSuchProblem
    );
    assert!(
        crate::services::judging_holds::list(&db)
            .await
            .unwrap()
            .is_empty()
    );
}
