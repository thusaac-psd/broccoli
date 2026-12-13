//! The codes this plugin refuses a request with.

broccoli_server_sdk::refusal_codes! {
    /// The codes the ICPC routes refuse a request with.
    pub enum Refusal {
        /// The board is revealed before the contest ends.
        RevealBeforeEnd = "REVEAL_BEFORE_END",
        /// The contest has no scoreboard freeze to reveal.
        NoFreezeToReveal = "NO_FREEZE_TO_REVEAL",
        /// A cell's tries are shown to organizers, and to viewers who are
        /// no contestant while the contest publishes its results.
        TriesHidden = "TRIES_HIDDEN",
        /// The run feed is shown to whoever may open a cell's tries.
        RunsHidden = "RUNS_HIDDEN",
        /// The team or the problem a cell names is not on the board.
        NotOnBoard = "NOT_ON_BOARD",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_refusal_code_has_a_text_in_every_pack() {
        broccoli_server_sdk::testing::assert_refusal_codes_translated::<super::Refusal>();
    }
}
