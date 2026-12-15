//! The codes this plugin refuses a request with.

broccoli_server_sdk::refusal_codes! {
    /// The codes the broadcast routes refuse a request with.
    pub enum Refusal {
        /// The request body is missing or malformed.
        InvalidRequestBody = "INVALID_REQUEST_BODY",
        /// A shot names no scene, or one with characters a scene name has not.
        InvalidScene = "INVALID_SCENE",
        /// A shot's parameters are not an object, or too large.
        InvalidParams = "INVALID_PARAMS",
        /// The show changed since the console last read it: another move came
        /// first. The console reads the show again and the director decides.
        ShowChanged = "SHOW_CHANGED",
        /// Undo with nothing taken before.
        NothingToUndo = "NOTHING_TO_UNDO",
        /// The show was read by neither a broadcast key nor the contest's
        /// staff.
        ShowHidden = "SHOW_HIDDEN",
        /// A problem's idea or note is longer than it may be.
        NoteTooLong = "NOTE_TOO_LONG",
        /// A preset has an empty name or notice, or a field longer than it
        /// may be, or there are too many of a kind.
        InvalidPresets = "INVALID_PRESETS",
        /// The relay address is not a plain `http` or `https` address.
        InvalidRelay = "INVALID_RELAY",
        /// A relay key asked for what only overlays, the desk and staff
        /// read.
        RelayKey = "RELAY_KEY",
        /// A route only the relay calls was called with another key, or
        /// none.
        NotRelay = "NOT_RELAY",
        /// The relay's sign-in check refused a publish or a read.
        FeedRefused = "FEED_REFUSED",
        /// Another relay of the contest is running; a relay replaces it only
        /// when started to take over.
        RelayBusy = "RELAY_BUSY",
        /// A relay reported with a secret that is no longer the contest's:
        /// another relay took over.
        RelayReplaced = "RELAY_REPLACED",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_refusal_code_has_a_text_in_every_pack() {
        broccoli_server_sdk::testing::assert_refusal_codes_translated::<super::Refusal>();
    }
}
