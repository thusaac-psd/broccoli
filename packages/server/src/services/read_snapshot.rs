//! One snapshot for a read that answers with several statements, such as a
//! list page and the counts its filter shows: every statement in it sees the
//! database at one instant, so a row that changes between two of them is
//! counted and listed alike.

use common::db::{DatabaseConnection, DatabaseTransaction};
use sea_orm::{AccessMode, DbErr, IsolationLevel, TransactionTrait};

/// A read-only transaction whose statements all read one snapshot
/// (`REPEATABLE READ`). Under the default `READ COMMITTED` each statement
/// takes its own, so a count and the list it heads can disagree.
pub async fn begin(db: &DatabaseConnection) -> Result<DatabaseTransaction, DbErr> {
    db.begin_with_config(
        Some(IsolationLevel::RepeatableRead),
        Some(AccessMode::ReadOnly),
    )
    .await
}
