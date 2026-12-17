use serde_json::Value;

use crate::error::AppError;

/// Read the opaque text exposed by plugin storage, including existing JSON values.
pub fn plugin_storage_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The 400 for text a person submits with a NUL (U+0000) in it, which
/// Postgres cannot store in TEXT or JSONB. `what` names the text.
pub fn nul_rejected(what: &str) -> AppError {
    AppError::Validation(format!("{what} must not contain NUL characters (U+0000)"))
}

/// Reject submitted text holding a NUL, see [`nul_rejected`].
pub fn reject_nul(what: &str, text: &str) -> Result<(), AppError> {
    if text.contains('\0') {
        return Err(nul_rejected(what));
    }
    Ok(())
}

/// Orders labels the way a person numbers them: test `2` before `10`,
/// seat `A2` before `A10`.
/// Runs of digits compare by value (by length once leading zeros are
/// dropped, so any length works), everything else byte by byte; a tie
/// falls back to the plain string so the order stays total.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < ab.len() && j < bb.len() {
        if ab[i].is_ascii_digit() && bb[j].is_ascii_digit() {
            let si = i;
            while i < ab.len() && ab[i].is_ascii_digit() {
                i += 1;
            }
            let sj = j;
            while j < bb.len() && bb[j].is_ascii_digit() {
                j += 1;
            }
            let na = a[si..i].trim_start_matches('0');
            let nb = b[sj..j].trim_start_matches('0');
            let ord = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            let ord = ab[i].cmp(&bb[j]);
            if ord != Ordering::Equal {
                return ord;
            }
            i += 1;
            j += 1;
        }
    }
    (ab.len() - i).cmp(&(bb.len() - j)).then_with(|| a.cmp(b))
}
