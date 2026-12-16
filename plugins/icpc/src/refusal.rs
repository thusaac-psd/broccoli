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
        /// The run feed's team parameter is not a user id.
        BadTeam = "BAD_TEAM",
        /// The run feed's page cursor is not a run id.
        BadCursor = "BAD_CURSOR",
        /// The team or the problem a cell names is not on the board.
        NotOnBoard = "NOT_ON_BOARD",
        /// A ceremony write that is not one, or names no beat of its steps.
        InvalidCeremonyWrite = "INVALID_CEREMONY_WRITE",
        /// Another presenter drives the ceremony.
        CeremonyTaken = "CEREMONY_TAKEN",
        /// The ceremony moved while the write was read.
        CeremonyMoved = "CEREMONY_MOVED",
        /// A move with no ceremony running.
        NoCeremony = "NO_CEREMONY",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_refusal_code_has_a_text_in_every_pack() {
        broccoli_server_sdk::testing::assert_refusal_codes_translated::<super::Refusal>();
    }
}
