//! The codes this plugin refuses a request with.

broccoli_server_sdk::refusal_codes! {
    /// The codes the Codelink routes refuse a request with.
    pub enum Refusal {
        /// The standings were asked for in a ranking there is none of.
        UnknownRanking = "UNKNOWN_RANKING",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_refusal_code_has_a_text_in_every_pack() {
        broccoli_server_sdk::testing::assert_refusal_codes_translated::<super::Refusal>();
    }
}
