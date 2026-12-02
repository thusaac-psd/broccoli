//! What a bulk action on records answers: the records it acted on, and each
//! one it refused with why, so one refusal never holds up the rest.

use std::future::Future;

use serde::Serialize;

use crate::error::AppError;

/// One record a bulk action refused.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BulkRefusal {
    #[schema(example = 7)]
    pub id: i32,
    /// The code acting on this record alone would have answered.
    #[schema(example = "CONFLICT")]
    pub code: String,
    /// An English description for logs and developers; never translated.
    #[schema(example = "Cannot delete problem associated with a contest")]
    pub message: String,
}

/// What a bulk action did: the records it acted on (`done`), in the order
/// named, and those it refused (`refused`).
#[derive(Debug, Default, Serialize, utoipa::ToSchema)]
pub struct BulkOutcome {
    #[schema(example = json!([5, 9]))]
    pub done: Vec<i32>,
    pub refused: Vec<BulkRefusal>,
}

/// Runs `each` on every id in order, each on its own: a record it refuses
/// is reported and the rest still run. The server's own failure stops the
/// action ([`AppError::into_refusal`]); what ran before it stays done.
pub(crate) async fn each_record<F, Fut>(ids: &[i32], mut each: F) -> Result<BulkOutcome, AppError>
where
    F: FnMut(i32) -> Fut,
    Fut: Future<Output = Result<(), AppError>>,
{
    let mut outcome = BulkOutcome::default();
    for &id in ids {
        match each(id).await {
            Ok(()) => outcome.done.push(id),
            Err(error) => {
                let (code, message) = error.into_refusal()?;
                outcome.refused.push(BulkRefusal { id, code, message });
            }
        }
    }
    Ok(outcome)
}
