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
        /// The presets were saved since the console read them. The console
        /// reads them again and makes its one change to those.
        PresetsChanged = "PRESETS_CHANGED",
        /// The relay address is not a plain `http` or `https` address.
        InvalidRelay = "INVALID_RELAY",
        /// A relay key asked for what only overlays, the desk and staff
        /// read.
        RelayKey = "RELAY_KEY",
        /// A director key asked for a feed: it proposes shots and plays
        /// nothing.
        DirectorKey = "DIRECTOR_KEY",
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
        /// A machine enrolled with no code, or one that expired or was
        /// revoked.
        EnrolCodeInvalid = "ENROL_CODE_INVALID",
        /// A wrong enrolment code, among many in the last minute: someone
        /// may be guessing. A right code still enrols.
        EnrolBusy = "ENROL_BUSY",
        /// A machine enrolled with a hostname a machine cannot have.
        InvalidHostname = "INVALID_HOSTNAME",
        /// The contest has as many machines as it enrols.
        TooManyMachines = "TOO_MANY_MACHINES",
        /// A machine enrolled under the hostname of one that is running.
        MachineActive = "MACHINE_ACTIVE",
        /// Recordings kept for fewer than 1 or more than 365 days.
        InvalidRetention = "INVALID_RETENTION",
        /// A capture agent beat with a secret no machine holds: it was
        /// forgotten, or enrolled again elsewhere.
        AgentUnknown = "AGENT_UNKNOWN",
        /// No such machine in the contest.
        NoSuchMachine = "NO_SUCH_MACHINE",
        /// On-demand feeds asked for with the small copies off: a cut to a
        /// cold feed would have nothing to show while it warms.
        OnDemandNeedsCopies = "ON_DEMAND_NEEDS_COPIES",
        /// The small copies turned off while on-demand feeds are on: the
        /// feed wall would go dark and a cut to a cold feed would have
        /// nothing to show while it warms.
        CopiesHoldOnDemand = "COPIES_HOLD_ON_DEMAND",
        /// On-demand feeds turned on or off once the contest has started,
        /// without confirming: every machine's capture and every feed path
        /// on the relay restart, so every feed, the one on air included,
        /// blinks once.
        OnDemandBlinks = "ON_DEMAND_BLINKS",
        /// A machine was assigned a team that is not in the contest.
        NoSuchTeam = "NO_SUCH_TEAM",
        /// Recordings were asked for before the relay's address was set.
        NoRelay = "NO_RELAY",
        /// No such slate in the contest, or not at the version asked for.
        NoSuchSlate = "NO_SUCH_SLATE",
        /// A slate that does not check: an unknown kind or prop, a block off
        /// the canvas, too many blocks, or a name that is empty or too long.
        InvalidSlate = "INVALID_SLATE",
        /// The contest holds as many slates as it keeps.
        TooManySlates = "TOO_MANY_SLATES",
        /// The slate was saved since the editor read it.
        SlateChanged = "SLATE_CHANGED",
        /// "Update on air" for a slate the show does not have on air.
        SlateNotOnAir = "SLATE_NOT_ON_AIR",
        /// A brand kit that does not check: a slot that names no picture,
        /// a colour that is not `#rrggbb`, or too many sponsor logos.
        InvalidKit = "INVALID_KIT",
        /// The brand kit was saved since the editor read it.
        KitChanged = "KIT_CHANGED",
        /// A pin of the shot, or a move of Auto's, while Auto is off.
        AutoNotDriver = "AUTO_NOT_DRIVER",
        /// Auto may not move now: the shot is pinned, the show is held, the
        /// director moved by hand lately, or the shot on air is not one it
        /// leaves.
        AutoWaits = "AUTO_WAITS",
        /// A venue plan or screen that does not check: a bad group id, a
        /// group twice, a name too long, or a slate item with no slate.
        InvalidVenue = "INVALID_VENUE",
        /// The venue's groups were saved since the Screens page read them.
        VenueChanged = "VENUE_CHANGED",
        /// A pairing code that no waiting screen shows: mistyped, or past
        /// its time.
        NoSuchCode = "NO_SUCH_CODE",
        /// The contest already has as many screens as it may.
        ScreensFull = "SCREENS_FULL",
        /// No screen of the contest has that id: it was forgotten.
        NoSuchScreen = "NO_SUCH_SCREEN",
        /// Danmaku is off for the contest: the inbox takes nothing, and no
        /// token is issued.
        DanmakuOff = "DANMAKU_OFF",
        /// A post to the danmaku inbox with no token, or one that is not
        /// the contest's current one.
        InboxRefused = "INBOX_REFUSED",
        /// The danmaku inbox took as many posts as it takes in a few
        /// seconds.
        InboxBusy = "INBOX_BUSY",
        /// No such danmaku is kept: danmaku is off, or it is older than the
        /// ones kept.
        NoSuchDanmaku = "NO_SUCH_DANMAKU",
        /// Suggestions were posted with a key that is not a director key.
        NotDirector = "NOT_DIRECTOR",
        /// A post of suggestions is malformed, or names what the contest has
        /// not.
        InvalidSuggestions = "INVALID_SUGGESTIONS",
        /// Suggestions are read by the contest's staff and the desk only:
        /// their reasons hold only what the public feeds show, but they are
        /// the desk's working list, not something to put on screen.
        SuggestionsHidden = "SUGGESTIONS_HIDDEN",
        /// A replay's clip was asked for while no replay is on air or in
        /// preview, or by a key that plays none.
        NoReplay = "NO_REPLAY",
        /// A replay readied or taken after its offer ended.
        ReplayExpired = "REPLAY_EXPIRED",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_refusal_code_has_a_text_in_every_pack() {
        broccoli_server_sdk::testing::assert_refusal_codes_translated::<super::Refusal>();
    }
}
