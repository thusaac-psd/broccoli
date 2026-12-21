//! Transitions that create judgements or move "current" between them.

use common::db::{DatabaseConnection, DatabaseTransaction};
use common::{DlqErrorCode, SubmissionStatus};
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbBackend, DbErr, EntityTrait, ExprTrait,
    NotSet, QueryFilter, QueryOrder, QuerySelect, Set, Statement, TransactionTrait, UpdateMany,
};

use super::unit::mirror_current;
use crate::dlq::{DlqService, DlqSubject};
use crate::entity::{problem, submission, submission_judgement, test_case_result};

/// Chainable on `submission::Entity::update_many()`: allocates one fresh
/// judge epoch per matched submission. The new epoch is the returned row's
/// `max_judge_epoch`.
fn allocate_epoch(update: UpdateMany<submission::Entity>) -> UpdateMany<submission::Entity> {
    update.col_expr(
        submission::Column::MaxJudgeEpoch,
        Expr::col(submission::Column::MaxJudgeEpoch).add(1),
    )
}

/// Inserts a new submission and its first, current judgement in the
/// caller's transaction. Both start `Queued`; the claim fiber dispatches the
/// judgement. Any status, epoch or output on `new` is replaced.
///
/// A contest submission is judged under the contest type it was made under,
/// which the contest keeps from its first submission on
/// (`CONTEST_TYPE_LOCKED`). So the insert first reads the contest row
/// `FOR KEY SHARE`, the lock the submission's foreign key takes on it anyway,
/// with the type the submission carries as its predicate. A change of the
/// type holds the row `FOR UPDATE` and conflicts with it: committed first,
/// the read finds the new type and the insert is refused with `CONFLICT`;
/// otherwise the row stays held until this transaction commits, and the
/// change then finds this submission and is refused.
pub async fn create_submission(
    txn: &DatabaseTransaction,
    mut new: submission::ActiveModel,
) -> Result<(submission::Model, submission_judgement::Model), crate::error::AppError> {
    if let (sea_orm::ActiveValue::Set(Some(contest_id)), sea_orm::ActiveValue::Set(contest_type)) =
        (&new.contest_id, &new.contest_type)
    {
        let held = txn
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT 1 AS held FROM contest WHERE id = $1 AND contest_type = $2 \
                 FOR KEY SHARE",
                [(*contest_id).into(), contest_type.clone().into()],
            ))
            .await?;
        if held.is_none() {
            return Err(crate::error::AppError::Conflict(
                "The contest's type changed while the submission was made; submit again".into(),
            ));
        }
    }
    new.status = Set(SubmissionStatus::Queued);
    new.judge_epoch = Set(0);
    new.max_judge_epoch = Set(0);
    let sub = new.insert(txn).await?;
    let judgement = new_judgement(&sub, 1, true, None, sub.target_worker_id.clone())
        .insert(txn)
        .await?;
    Ok((sub, judgement))
}

/// A `Queued`, never-dispatched judgement of `sub` at its latest allocated
/// epoch.
fn new_judgement(
    sub: &submission::Model,
    version: i32,
    is_current: bool,
    triggered_by_user_id: Option<i32>,
    target_worker_id: Option<String>,
) -> submission_judgement::ActiveModel {
    submission_judgement::ActiveModel {
        submission_id: Set(sub.id),
        version: Set(version),
        is_current: Set(is_current),
        is_finalized: Set(false),
        triggered_by_user_id: Set(triggered_by_user_id),
        target_worker_id: Set(target_worker_id),
        note: Set(None),
        status: Set(SubmissionStatus::Queued),
        verdict: Set(None),
        score: Set(None),
        time_used: Set(None),
        memory_used: Set(None),
        compile_output: Set(None),
        error_code: Set(None),
        error_message: Set(None),
        judge_epoch: Set(sub.max_judge_epoch),
        owner_server_id: Set(None),
        lease_heartbeat_at: Set(None),
        leased_at: Set(None),
        dispatch_retries: Set(0),
        // The first judgement carries its submission's arrival time; a
        // rejudge's is stamped by the database.
        created_at: if version == 1 {
            Set(sub.created_at)
        } else {
            NotSet
        },
        finalized_at: Set(None),
        ..Default::default()
    }
}

/// Why `open_judgement` opens a new judgement row.
pub(crate) enum OpenJudgement {
    /// Admin rejudge or DLQ retry that takes over the submission's result.
    /// While the submission shows a result, that result stays current, for
    /// every board and plugin, until the new judgement is final, which then
    /// replaces it in one transaction ([`apply_when_final`]); otherwise the
    /// new judgement becomes current at once, superseding the one in flight.
    /// Either way the submission's system-error retry budget starts over and
    /// an earlier replacement still waiting is superseded.
    Rejudge {
        triggered_by_user_id: i32,
        /// `Some` overrides the submission's worker pin (`Some(None)`
        /// clears it); `None` keeps it.
        target_worker_id: Option<Option<String>>,
    },
    /// Admin rejudge that runs beside the current judgement until an admin
    /// applies it. The submission row is untouched apart from the epoch
    /// allocation.
    DeferredRejudge {
        triggered_by_user_id: i32,
        /// Pin for the new judgement only; `None` inherits the submission's.
        target_worker_id: Option<Option<String>>,
    },
}

/// Opens a new `Queued` judgement for `submission_id` in the caller's
/// transaction and returns the submission as it is afterwards with the new
/// judgement, or `None` when the submission does not exist.
pub(crate) async fn open_judgement(
    txn: &DatabaseTransaction,
    submission_id: i32,
    open: OpenJudgement,
) -> Result<Option<(submission::Model, submission_judgement::Model)>, DbErr> {
    let mut update = allocate_epoch(
        submission::Entity::update_many().filter(submission::Column::Id.eq(submission_id)),
    );
    if let OpenJudgement::Rejudge { .. } = open {
        update = update.col_expr(submission::Column::SystemErrorRetries, Expr::value(0));
    }
    let Some(sub) = update.exec_with_returning(txn).await?.into_iter().next() else {
        return Ok(None);
    };

    let version = next_version(txn, submission_id).await?;
    match open {
        OpenJudgement::Rejudge {
            triggered_by_user_id,
            target_worker_id,
        } => {
            supersede_waiting_replacements(txn, submission_id).await?;
            let target = target_worker_id.unwrap_or_else(|| sub.target_worker_id.clone());
            if shows_result(txn, &sub).await? {
                let mut judgement =
                    new_judgement(&sub, version, false, Some(triggered_by_user_id), target);
                judgement.apply_when_final = Set(true);
                let judgement = judgement.insert(txn).await?;
                return Ok(Some((sub, judgement)));
            }
            supersede_current_judgement(txn, submission_id).await?;
            let judgement = new_judgement(&sub, version, true, Some(triggered_by_user_id), target)
                .insert(txn)
                .await?;
            let sub = mirror_current(txn, submission_id).await?;
            Ok(Some((sub, judgement)))
        }
        OpenJudgement::DeferredRejudge {
            triggered_by_user_id,
            target_worker_id,
        } => {
            let target = target_worker_id.unwrap_or_else(|| sub.target_worker_id.clone());
            let judgement = new_judgement(&sub, version, false, Some(triggered_by_user_id), target)
                .insert(txn)
                .await?;
            Ok(Some((sub, judgement)))
        }
    }
}

/// Whether the locked submission `sub` shows a result: its current judgement
/// is final and the submission shows it at a terminal status, the result
/// every board reads (`broccoli_server_sdk::contest::standing_result`).
async fn shows_result<C: ConnectionTrait>(txn: &C, sub: &submission::Model) -> Result<bool, DbErr> {
    if !sub.status.is_terminal() {
        return Ok(false);
    }
    let current: Option<(bool, i32)> = submission_judgement::Entity::find()
        .select_only()
        .column(submission_judgement::Column::IsFinalized)
        .column(submission_judgement::Column::JudgeEpoch)
        .filter(submission_judgement::Column::SubmissionId.eq(sub.id))
        .filter(submission_judgement::Column::IsCurrent.eq(true))
        .into_tuple()
        .one(txn)
        .await?;
    Ok(current.is_some_and(|(finalized, epoch)| finalized && epoch == sub.judge_epoch))
}

/// Withdraws the replacements of the submission's result that a later
/// rejudge or an applied judgement takes over: each no longer applies when
/// it is final, and one
/// still running is finalized as `Superseded`, as a current judgement in
/// flight is when a rejudge replaces it.
async fn supersede_waiting_replacements<C: ConnectionTrait>(
    txn: &C,
    submission_id: i32,
) -> Result<(), DbErr> {
    txn.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r#"UPDATE submission_judgement SET
               apply_when_final = FALSE,
               status = CASE WHEN is_finalized THEN status ELSE $1 END,
               finalized_at = CASE WHEN is_finalized THEN finalized_at ELSE NOW() END,
               is_finalized = TRUE
           WHERE submission_id = $2 AND apply_when_final"#,
        [
            SubmissionStatus::Superseded.to_string().into(),
            submission_id.into(),
        ],
    ))
    .await?;
    Ok(())
}

async fn next_version<C: ConnectionTrait>(txn: &C, submission_id: i32) -> Result<i32, DbErr> {
    let max: Option<i32> = submission_judgement::Entity::find()
        .select_only()
        .column(submission_judgement::Column::Version)
        .filter(submission_judgement::Column::SubmissionId.eq(submission_id))
        .order_by_desc(submission_judgement::Column::Version)
        .into_tuple()
        .one(txn)
        .await?;
    Ok(max.unwrap_or(0).saturating_add(1))
}

/// Takes the submission's current judgement out of service in one
/// statement: clears `is_current` and, if it was not finalized, finalizes it
/// as `Superseded`: it never got a verdict, so it is history, not a result
/// ([`apply_judgement`] refuses it, and no retry takes it). A finalized
/// judgement accepts no plugin writes and is never dispatched again; an
/// already finalized one keeps its verdict as version history.
async fn supersede_current_judgement<C: ConnectionTrait>(
    txn: &C,
    submission_id: i32,
) -> Result<(), DbErr> {
    txn.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r#"UPDATE submission_judgement SET
               is_current = FALSE,
               status = CASE WHEN is_finalized THEN status ELSE $1 END,
               finalized_at = CASE WHEN is_finalized THEN finalized_at ELSE NOW() END,
               is_finalized = TRUE
           WHERE submission_id = $2 AND is_current = TRUE"#,
        [
            SubmissionStatus::Superseded.to_string().into(),
            submission_id.into(),
        ],
    ))
    .await?;
    Ok(())
}

/// Outcome of `apply_judgement`.
pub(crate) enum ApplyJudgement {
    /// The submission as it is now, showing the applied judgement, and the
    /// `max_judge_epoch` the apply allocated: unique to this apply, it names
    /// the result's after-judging event.
    Applied {
        submission: Box<submission::Model>,
        generation: i32,
    },
    SubmissionNotFound,
    JudgementNotFound,
    NotFinalized,
    /// It is the submission's current judgement already: there is nothing
    /// to apply, and no second after-judging event for its result.
    AlreadyCurrent,
    /// It was superseded before it got a verdict: there is no result to show.
    Superseded,
    /// It was judged against inputs the problem has changed since (its
    /// `inputs_version` is not the problem's), and the apply was not forced:
    /// its verdicts would show beside inputs they were not judged with.
    OtherInputs,
}

/// Makes a finalized judgement the submission's current one, in the
/// caller's transaction. The current judgement is refused, as there is
/// nothing to apply; a superseded judgement never had a result and is
/// refused, and so, unless `force`, is one judged against inputs the problem
/// has changed since (`judging::inputs`); a forced one is marked
/// `judged_on_earlier_inputs`. An applied system error stands: whoever applies
/// it takes it as the result, so the system-error retry leaves it alone and
/// the submission shows it at once. The applied judgement is the submission's
/// result from then on: a replacement still waiting to replace it is
/// withdrawn, and the applied one no longer waits.
///
/// The judgement keeps its own epoch: the epoch names the attempt its
/// results belong to, so every result row keyed by (judgement, epoch), the
/// host's `test_case_result` and every plugin's own, stays the applied
/// judgement's without being re-keyed. The submission shows that epoch again
/// (`judge_epoch` follows the current judgement); nothing can write the
/// finalized judgement under it, and epochs stay unique per submission
/// because they are only ever allocated from `max_judge_epoch`. The apply
/// still allocates from it: the bump locks the submission row against a
/// rejudge or discard, and the value it takes names this apply's
/// after-judging event (a judgement applied back after another replaced it
/// fires its hooks again).
pub(crate) async fn apply_judgement(
    txn: &DatabaseTransaction,
    submission_id: i32,
    judgement_id: i32,
    force: bool,
) -> Result<ApplyJudgement, DbErr> {
    // Allocating first also locks the submission row for the rest of the
    // transaction, serializing this against rejudge and discard.
    let Some(sub) = allocate_epoch(
        submission::Entity::update_many().filter(submission::Column::Id.eq(submission_id)),
    )
    .exec_with_returning(txn)
    .await?
    .into_iter()
    .next() else {
        return Ok(ApplyJudgement::SubmissionNotFound);
    };

    let Some(judgement) = submission_judgement::Entity::find_by_id(judgement_id)
        .filter(submission_judgement::Column::SubmissionId.eq(submission_id))
        .one(txn)
        .await?
    else {
        return Ok(ApplyJudgement::JudgementNotFound);
    };
    if judgement.is_current {
        return Ok(ApplyJudgement::AlreadyCurrent);
    }
    if !judgement.is_finalized {
        return Ok(ApplyJudgement::NotFinalized);
    }
    if judgement.status == SubmissionStatus::Superseded {
        return Ok(ApplyJudgement::Superseded);
    }
    let inputs_version: Option<i32> = problem::Entity::find_by_id(sub.problem_id)
        .select_only()
        .column(problem::Column::InputsVersion)
        .into_tuple()
        .one(txn)
        .await?;
    // The plugins it is judged by as they are now: a plugin-scope
    // judging-input config changed since moves its plugin's epoch.
    let epochs_now: Option<serde_json::Value> = txn
        .query_one_raw(sea_orm::Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            format!(
                "SELECT {epochs} AS epochs FROM {from} WHERE u.id = $1",
                epochs = super::Unit::plugin_epochs(),
                from = super::Unit::Judgement.scan_from(),
            ),
            [judgement.id.into()],
        ))
        .await?
        .map(|row| row.try_get("", "epochs"))
        .transpose()?;
    let earlier_inputs = inputs_version != Some(judgement.inputs_version)
        || epochs_moved(&judgement.plugin_epochs, epochs_now.as_ref());
    if earlier_inputs && !force {
        return Ok(ApplyJudgement::OtherInputs);
    }

    supersede_waiting_replacements(txn, submission_id).await?;
    supersede_current_judgement(txn, submission_id).await?;
    submission_judgement::Entity::update_many()
        .col_expr(submission_judgement::Column::IsCurrent, Expr::value(true))
        .col_expr(
            submission_judgement::Column::JudgedOnEarlierInputs,
            Expr::value(earlier_inputs),
        )
        .col_expr(
            submission_judgement::Column::ErrorStands,
            Expr::cust(format!(
                "error_stands OR {}",
                super::unit::system_error("submission_judgement")
            )),
        )
        .filter(submission_judgement::Column::Id.eq(judgement_id))
        .exec(txn)
        .await?;
    let generation = sub.max_judge_epoch;
    let sub = mirror_current(txn, submission_id).await?;
    Ok(ApplyJudgement::Applied {
        submission: Box::new(sub),
        generation,
    })
}

/// Makes judgement `judgement_id` its submission's current one if it is a
/// replacement of the submission's result (`apply_when_final`) that is final
/// now, in one transaction: until then every board and plugin reads the
/// result it replaces. A system error the system-error retry may still take
/// back is not final yet. Returns the submission and the generation of its
/// after-judging event when it applied the judgement, which the caller fires.
///
/// Every replica's scan and the end of the judgement's dispatch may apply
/// the same replacement at once. The submission lock serializes them, and
/// the replacement is claimed by a write that reads it as it is once the
/// lock is held: one applier claims it, and any other, or one that a later
/// rejudge withdrew it from while it waited, finds nothing to apply.
///
/// A replacement judged against inputs the problem has changed since is
/// judged again on the current ones, still replacing the result once it is
/// final. One whose system error stands is no result: it is withdrawn, the
/// result it would have replaced stays current, and it is dead-lettered so an
/// admin sees that the rejudge failed for the submission. A superseded one no longer waits: the result it would replace
/// stays.
pub(crate) async fn apply_when_final(
    db: &DatabaseConnection,
    judgement_id: i32,
) -> Result<Option<(i32, i32)>, DbErr> {
    let txn = db.begin().await?;
    // The submission row is locked before the judgement, as in every
    // judgement transition, in a statement of its own: the claim below then
    // reads the judgement as the transaction that held the lock left it.
    if txn
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT s.id FROM submission s \
             WHERE s.id = (SELECT submission_id FROM submission_judgement WHERE id = $1) \
             FOR NO KEY UPDATE",
            [judgement_id.into()],
        ))
        .await?
        .is_none()
    {
        return Ok(None);
    }
    let Some(row) = txn
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "UPDATE submission_judgement j SET apply_when_final = FALSE \
                 FROM submission s \
                 WHERE j.id = $1 AND s.id = j.submission_id \
                   AND j.apply_when_final AND j.is_finalized AND NOT j.is_current \
                   AND NOT {undecided} \
                 RETURNING j.submission_id, {system_error} AS failed, \
                           j.error_code, j.error_message",
                undecided = super::unit::awaits_retry_decision("j", "s"),
                system_error = super::unit::system_error("j"),
            ),
            [judgement_id.into()],
        ))
        .await?
    else {
        return Ok(None);
    };
    let submission_id: i32 = row.try_get("", "submission_id")?;
    if row.try_get::<bool>("", "failed")? {
        let error_code: Option<String> = row.try_get("", "error_code")?;
        let error_message: Option<String> = row.try_get("", "error_message")?;
        DlqService::new(&txn)
            .dead_letter(
                DlqSubject::Judgement(judgement_id),
                Some(submission_id),
                serde_json::json!({
                    "unit": "submission_judgement",
                    "id": judgement_id,
                    "submission_id": submission_id,
                    "error_code": error_code,
                    "error_message": error_message,
                }),
                DlqErrorCode::RejudgeFailed,
                "The rejudge ended in a system error; the submission keeps its result",
            )
            .await?;
        txn.commit().await?;
        return Ok(None);
    }
    let applied = match apply_judgement(&txn, submission_id, judgement_id, false).await? {
        ApplyJudgement::Applied { generation, .. } => Some((submission_id, generation)),
        ApplyJudgement::OtherInputs => {
            super::unit::judge_replacement_again(&txn, judgement_id).await?;
            None
        }
        _ => None,
    };
    txn.commit().await?;
    Ok(applied)
}

/// Applies up to `limit` replacements of a submission's result that are
/// final ([`apply_when_final`]), whichever path finalized them, and returns
/// each applied one's submission and after-judging generation.
pub(crate) async fn apply_final_replacements(
    db: &DatabaseConnection,
    limit: u32,
) -> Result<Vec<(i32, i32)>, DbErr> {
    let ids: Vec<i32> = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT j.id FROM submission_judgement j                  JOIN submission s ON s.id = j.submission_id                  WHERE j.apply_when_final AND j.is_finalized AND NOT j.is_current                    AND NOT {undecided}                  ORDER BY j.finalized_at LIMIT $1",
                undecided = super::unit::awaits_retry_decision("j", "s"),
            ),
            [i64::from(limit).into()],
        ))
        .await?
        .iter()
        .map(|row| row.try_get("", "id"))
        .collect::<Result<_, _>>()?;
    let mut applied = Vec::new();
    for id in ids {
        applied.extend(apply_when_final(db, id).await?);
    }
    Ok(applied)
}

/// Outcome of `discard_judgement`.
pub(crate) enum DiscardJudgement {
    Discarded,
    SubmissionNotFound,
    JudgementNotFound,
    IsCurrent,
    NotFinalized,
}

/// Deletes a finalized, non-current judgement and its results, and resolves
/// its dead letter on behalf of `operator_id`, in the caller's transaction.
pub(crate) async fn discard_judgement(
    txn: &DatabaseTransaction,
    submission_id: i32,
    judgement_id: i32,
    operator_id: i32,
) -> Result<DiscardJudgement, DbErr> {
    let locked = submission::Entity::find_by_id(submission_id)
        .select_only()
        .column(submission::Column::Id)
        .lock_exclusive()
        .into_tuple::<i32>()
        .one(txn)
        .await?;
    if locked.is_none() {
        return Ok(DiscardJudgement::SubmissionNotFound);
    }
    let Some(judgement) = submission_judgement::Entity::find_by_id(judgement_id)
        .filter(submission_judgement::Column::SubmissionId.eq(submission_id))
        .one(txn)
        .await?
    else {
        return Ok(DiscardJudgement::JudgementNotFound);
    };
    if judgement.is_current {
        return Ok(DiscardJudgement::IsCurrent);
    }
    if !judgement.is_finalized {
        return Ok(DiscardJudgement::NotFinalized);
    }
    test_case_result::Entity::delete_many()
        .filter(test_case_result::Column::JudgementId.eq(judgement_id))
        .exec(txn)
        .await?;
    submission_judgement::Entity::delete_by_id(judgement_id)
        .exec(txn)
        .await?;
    DlqService::new(txn)
        .resolve_subject(DlqSubject::Judgement(judgement_id), operator_id)
        .await?;
    Ok(DiscardJudgement::Discarded)
}

/// Whether the plugins a judgement was judged by, with their inputs epochs
/// (`stamped`), are not the plugins that judge its work now with theirs
/// (`now`; none read as none): another plugin judging it (a provider switch)
/// or one of them at another epoch (a plugin-scope judging-input config
/// changed) means it was judged on other inputs.
fn epochs_moved(stamped: &serde_json::Value, now: Option<&serde_json::Value>) -> bool {
    let none = serde_json::json!({});
    stamped != now.unwrap_or(&none)
}

#[cfg(test)]
mod tests {
    use super::epochs_moved;
    use serde_json::json;

    /// The epochs moved when the judgement's plugins are not the plugins
    /// that judge its work now, or when one of them is at another epoch: a
    /// provider switch counts, even when both plugins are at epoch 0.
    #[test]
    fn the_epochs_moved_when_the_plugins_or_an_epoch_differ() {
        let stamped = json!({"judge": 2});
        assert!(!epochs_moved(&stamped, Some(&json!({"judge": 2}))));
        assert!(epochs_moved(&stamped, Some(&json!({"judge": 3}))));
        assert!(epochs_moved(
            &json!({"judge": 0}),
            Some(&json!({"other": 0}))
        ));
        assert!(epochs_moved(&json!({}), Some(&json!({"judge": 0}))));
        assert!(epochs_moved(&stamped, Some(&json!({}))));
        assert!(!epochs_moved(&json!({}), None));
    }
}
