//! The codes this plugin refuses a request with.

broccoli_server_sdk::refusal_codes! {
    /// The codes the balloon routes refuse a request with.
    pub enum Refusal {
        /// The request body is missing or malformed.
        InvalidRequestBody = "INVALID_REQUEST_BODY",
        /// The contest does not exist.
        ContestNotFound = "CONTEST_NOT_FOUND",
        /// A request names more balloons than one call handles.
        TooManyBalloons = "TOO_MANY_BALLOONS",
        /// A color is not a `#rrggbb` hex color.
        InvalidColor = "INVALID_COLOR",
        /// A color name is longer than a runner can read at a glance.
        ColorNameTooLong = "COLOR_NAME_TOO_LONG",
        /// A list was asked for a view it does not have.
        InvalidView = "INVALID_VIEW",
        /// A runner moved a balloon while the contest does not use balloons.
        BalloonsOff = "BALLOONS_OFF",
        /// The deliveries are read with an overlay, desk or director key, or
        /// by the contest's staff.
        DeliveriesHidden = "DELIVERIES_HIDDEN",
        /// The contest does not use balloons, so it has no deliveries.
        NoDeliveries = "NO_DELIVERIES",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_refusal_code_has_a_text_in_every_pack() {
        broccoli_server_sdk::testing::assert_refusal_codes_translated::<super::Refusal>();
    }
}
