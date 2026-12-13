//! The codes this plugin refuses a request with.

broccoli_server_sdk::refusal_codes! {
    /// The codes the similarity routes refuse a request with.
    pub enum Refusal {
        /// The request body is missing or malformed.
        InvalidRequestBody = "INVALID_REQUEST_BODY",
        /// A query filter has a value it does not take.
        InvalidFilter = "INVALID_FILTER",
        /// The requested version, match or reference is unavailable.
        RecordNotFound = "RECORD_NOT_FOUND",
        /// The selected results no longer belong to the latest checks.
        SelectionChanged = "SELECTION_CHANGED",
        /// An export page expired or is unavailable to this reviewer.
        ExportNotFound = "EXPORT_NOT_FOUND",
        /// A reference solution or its archive is malformed.
        InvalidReference = "INVALID_REFERENCE",
        /// Another reference for this problem has the same language and code.
        DuplicateReference = "DUPLICATE_REFERENCE",
        /// The pair does not exist in this contest's current results.
        PairNotFound = "PAIR_NOT_FOUND",
        /// A problem to check is not part of the contest.
        ProblemNotInContest = "PROBLEM_NOT_IN_CONTEST",
        /// The contest has no problems to check.
        NothingToCheck = "NOTHING_TO_CHECK",
        /// The reference does not exist in this contest.
        ReferenceNotFound = "REFERENCE_NOT_FOUND",
        /// The reference match does not exist in this contest's current
        /// results.
        MatchNotFound = "MATCH_NOT_FOUND",
        /// A problem would hold more references than a check compares.
        TooManyReferences = "TOO_MANY_REFERENCES",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_refusal_code_has_a_text_in_every_pack() {
        broccoli_server_sdk::testing::assert_refusal_codes_translated::<super::Refusal>();
    }
}
