//! Schema bootstrap run by `init` on every replica, so the plugin needs no
//! separate migration step.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;

const STATEMENTS: &[&str] = &[
    // Each contest's show (`show::Show`): one row, written by every move.
    r#"
    CREATE TABLE IF NOT EXISTS studio_show (
        contest_id  INTEGER PRIMARY KEY,
        version     BIGINT      NOT NULL,
        program     JSONB       NOT NULL,
        preview     JSONB       NOT NULL,
        previous    JSONB,
        held        BOOLEAN     NOT NULL,
        changed_at  TIMESTAMPTZ NOT NULL,
        changed_by  TEXT        NOT NULL
    )
    "#,
    // Columns added after the table first shipped: each start adds what a
    // table an earlier release created lacks, and changes nothing on one
    // that has it.
    "ALTER TABLE studio_show ADD COLUMN IF NOT EXISTS pinned_run BIGINT",
    // Auto (`show::Auto`), and when program and a move by hand last
    // changed, in epoch milliseconds: what Auto's rules time from.
    "ALTER TABLE studio_show ADD COLUMN IF NOT EXISTS auto JSONB",
    "ALTER TABLE studio_show ADD COLUMN IF NOT EXISTS on_air_at_ms BIGINT",
    "ALTER TABLE studio_show ADD COLUMN IF NOT EXISTS manual_at_ms BIGINT",
    // The last high story on air (`show::Aired`), and the replay on air
    // with what it gives back (`show::Replaying`).
    "ALTER TABLE studio_show ADD COLUMN IF NOT EXISTS aired JSONB",
    "ALTER TABLE studio_show ADD COLUMN IF NOT EXISTS replay JSONB",
    // Every move, so the log answers what was on air when, and who put it
    // there. `shot` is what went on air (take, undo) or into preview.
    r#"
    CREATE TABLE IF NOT EXISTS studio_show_log (
        id          BIGSERIAL PRIMARY KEY,
        contest_id  INTEGER     NOT NULL,
        version     BIGINT      NOT NULL,
        action      TEXT        NOT NULL,
        shot        JSONB,
        held        BOOLEAN     NOT NULL,
        at          TIMESTAMPTZ NOT NULL,
        by_user     INTEGER,
        by_name     TEXT        NOT NULL
    )
    "#,
    // Auto's reason for a move it made, or why it stopped.
    "ALTER TABLE studio_show_log ADD COLUMN IF NOT EXISTS note JSONB",
    r#"
    CREATE INDEX IF NOT EXISTS studio_show_log_contest
        ON studio_show_log (contest_id, id DESC)
    "#,
    // The desk's notes on each problem (`crib`): a one-line idea and a
    // setter's note, written by staff for the MC.
    r#"
    CREATE TABLE IF NOT EXISTS studio_problem_note (
        contest_id  INTEGER     NOT NULL,
        problem_id  INTEGER     NOT NULL,
        idea        TEXT        NOT NULL,
        note        TEXT        NOT NULL,
        changed_at  TIMESTAMPTZ NOT NULL,
        changed_by  TEXT        NOT NULL,
        PRIMARY KEY (contest_id, problem_id)
    )
    "#,
    // The desk's presets (`presets::Presets`): lower thirds and notices the
    // director picks instead of typing.
    r#"
    CREATE TABLE IF NOT EXISTS studio_preset (
        contest_id  INTEGER PRIMARY KEY,
        presets     JSONB       NOT NULL,
        changed_at  TIMESTAMPTZ NOT NULL,
        changed_by  TEXT        NOT NULL
    )
    "#,
    // Grows by one with every save, and a save names the version it read.
    "ALTER TABLE studio_preset ADD COLUMN IF NOT EXISTS version BIGINT NOT NULL DEFAULT 0",
    // Where the overlays play team feeds from (`feeds::Feeds`).
    r#"
    CREATE TABLE IF NOT EXISTS studio_feed (
        contest_id  INTEGER PRIMARY KEY,
        relay_url   TEXT,
        changed_at  TIMESTAMPTZ NOT NULL,
        changed_by  TEXT        NOT NULL
    )
    "#,
    // The relay's secret (its hash) and when it was last heard, by its
    // config fetch or its report: feed tokens are checked from its first.
    "ALTER TABLE studio_feed ADD COLUMN IF NOT EXISTS relay_secret_hash TEXT",
    "ALTER TABLE studio_feed ADD COLUMN IF NOT EXISTS relay_seen_at TIMESTAMPTZ",
    // Staff let team screens on air while results are hidden: a screen can
    // show its team's own verdicts, so this is off unless someone chose it.
    "ALTER TABLE studio_feed ADD COLUMN IF NOT EXISTS screens_while_held BOOLEAN NOT NULL DEFAULT false",
    // The feeds the relay last reported (`relay::FeedReport`).
    "ALTER TABLE studio_feed ADD COLUMN IF NOT EXISTS relay_feeds JSONB",
    // The replay clips the relay last reported (`relay::ClipReport`).
    "ALTER TABLE studio_feed ADD COLUMN IF NOT EXISTS relay_clips JSONB",
    // How far the relay's clock ran ahead of this one at its last report
    // (`relay::RelayReport::now_ms`).
    "ALTER TABLE studio_feed ADD COLUMN IF NOT EXISTS relay_ahead_ms BIGINT",
    // The WHEP addresses the relay last reported for itself.
    "ALTER TABLE studio_feed ADD COLUMN IF NOT EXISTS relay_addresses JSONB",
    // The running relay's instance id (`relay::instance_of`), which lets it
    // back in at once after a restart.
    "ALTER TABLE studio_feed ADD COLUMN IF NOT EXISTS relay_instance TEXT",
    r#"
    CREATE UNIQUE INDEX IF NOT EXISTS studio_feed_relay_secret
        ON studio_feed (relay_secret_hash)
    "#,
    // Feed tokens (`relay`): what a broadcast key trades for watching team
    // feeds on the relay, kept by hash until they expire.
    r#"
    CREATE TABLE IF NOT EXISTS studio_feed_token (
        token_hash  TEXT PRIMARY KEY,
        contest_id  INTEGER     NOT NULL,
        kind        TEXT        NOT NULL,
        expires_at  TIMESTAMPTZ NOT NULL
    )
    "#,
    r#"
    CREATE INDEX IF NOT EXISTS studio_feed_token_expiry
        ON studio_feed_token (expires_at)
    "#,
    // A playback token reads one team's recordings only.
    "ALTER TABLE studio_feed_token ADD COLUMN IF NOT EXISTS user_id INTEGER",
    // Capture (`capture`): each contest's enrolment code and its switch for
    // every machine at once.
    r#"
    CREATE TABLE IF NOT EXISTS studio_capture (
        contest_id      INTEGER PRIMARY KEY,
        code            TEXT,
        code_expires_at TIMESTAMPTZ,
        paused          BOOLEAN     NOT NULL,
        changed_at      TIMESTAMPTZ NOT NULL,
        changed_by      TEXT        NOT NULL
    )
    "#,
    // Whether machines also send the small copies the console's feed wall
    // plays.
    "ALTER TABLE studio_capture ADD COLUMN IF NOT EXISTS thumbs BOOLEAN NOT NULL DEFAULT true",
    // Whether machines measure how much the screen changes, as one number a
    // beat, on the screen's small copy. Off unless staff turn it on.
    "ALTER TABLE studio_capture ADD COLUMN IF NOT EXISTS activity BOOLEAN NOT NULL DEFAULT false",
    // On-demand feeds (`warm`): machines send a feed at full rate only while
    // it is recorded or may be shown soon. Off unless staff turn it on.
    "ALTER TABLE studio_capture ADD COLUMN IF NOT EXISTS on_demand BOOLEAN NOT NULL DEFAULT false",
    // Whether machines keep capturing once the contest is over
    // (`capture::over_sql`), as for its closing ceremony. Off unless staff
    // turn it on.
    "ALTER TABLE studio_capture ADD COLUMN IF NOT EXISTS after_end BOOLEAN NOT NULL DEFAULT false",
    // What each console hovers and selects on its feed wall, by viewer.
    r#"
    CREATE TABLE IF NOT EXISTS studio_warm_intent (
        contest_id  INTEGER     NOT NULL,
        viewer      TEXT        NOT NULL,
        hovered     INTEGER,
        selected    INTEGER,
        at          TIMESTAMPTZ NOT NULL,
        PRIMARY KEY (contest_id, viewer)
    )
    "#,
    // When each team last had a reason to be warm, so it lingers.
    r#"
    CREATE TABLE IF NOT EXISTS studio_warm (
        contest_id  INTEGER     NOT NULL,
        user_id     INTEGER     NOT NULL,
        last_at     TIMESTAMPTZ NOT NULL,
        PRIMARY KEY (contest_id, user_id)
    )
    "#,
    // The warm set's version, a fingerprint of what it was made of (so a
    // read that finds it unchanged keeps the version and announces nothing),
    // its warm teams, and when a change was last announced.
    r#"
    CREATE TABLE IF NOT EXISTS studio_warm_state (
        contest_id    INTEGER PRIMARY KEY,
        version       BIGINT      NOT NULL,
        digest        TEXT        NOT NULL,
        teams         JSONB       NOT NULL,
        announced_at  TIMESTAMPTZ
    )
    "#,
    // Since when each team's webcam and screen have been ordered full, so a
    // feed ordered full that never came up reads as down, not cold.
    r#"
    CREATE TABLE IF NOT EXISTS studio_warm_full (
        contest_id    INTEGER     NOT NULL,
        user_id       INTEGER     NOT NULL,
        cam_since     TIMESTAMPTZ,
        screen_since  TIMESTAMPTZ,
        PRIMARY KEY (contest_id, user_id)
    )
    "#,
    r#"
    CREATE UNIQUE INDEX IF NOT EXISTS studio_capture_code
        ON studio_capture (code) WHERE code IS NOT NULL
    "#,
    // Recording (`recording`): each contest's setting, a delete the relay has
    // yet to carry out, and the relay's disk as it last reported it.
    r#"
    CREATE TABLE IF NOT EXISTS studio_recording (
        contest_id       INTEGER PRIMARY KEY,
        mode             TEXT        NOT NULL,
        retention_days   INTEGER     NOT NULL,
        delete_id        TEXT,
        delete_by        TEXT,
        deleted_at       TIMESTAMPTZ,
        deleted_by       TEXT,
        last_recorded_at TIMESTAMPTZ,
        disk             JSONB,
        changed_at       TIMESTAMPTZ NOT NULL,
        changed_by       TEXT        NOT NULL
    )
    "#,
    // The mode the newest footage was recorded in: how long it is kept once
    // recording is off (`recording::keep_of`).
    "ALTER TABLE studio_recording ADD COLUMN IF NOT EXISTS recorded_mode TEXT",
    // Every relay that ran for the contest, by its instance id, with what
    // its disk last held and the delete it has yet to carry out: footage on
    // a relay that was moved or removed is still footage of people.
    r#"
    CREATE TABLE IF NOT EXISTS studio_recording_relay (
        contest_id     INTEGER     NOT NULL,
        instance       TEXT        NOT NULL,
        name           TEXT        NOT NULL,
        recorded_bytes BIGINT      NOT NULL,
        reported_at    TIMESTAMPTZ NOT NULL,
        delete_id      TEXT,
        PRIMARY KEY (contest_id, instance)
    )
    "#,
    // Who opened which team's recordings, and when: each playback token
    // issued, for staff to see, since the footage is of people.
    r#"
    CREATE TABLE IF NOT EXISTS studio_playback_log (
        id         BIGSERIAL PRIMARY KEY,
        contest_id INTEGER     NOT NULL,
        user_id    INTEGER     NOT NULL,
        viewer     TEXT        NOT NULL,
        issued_at  TIMESTAMPTZ NOT NULL
    )
    "#,
    r#"
    CREATE INDEX IF NOT EXISTS studio_playback_log_contest
        ON studio_playback_log (contest_id, issued_at)
    "#,
    // Wrong enrolment codes of the last minute, which hold enrolment back
    // when someone is guessing.
    r#"
    CREATE TABLE IF NOT EXISTS studio_enrol_failure (
        at TIMESTAMPTZ NOT NULL
    )
    "#,
    r#"
    CREATE INDEX IF NOT EXISTS studio_enrol_failure_at
        ON studio_enrol_failure (at)
    "#,
    // The enrolled machines: each its secret (by hash), which is also its
    // capture token, the team staff assigned and what it last reported.
    r#"
    CREATE TABLE IF NOT EXISTS studio_capture_agent (
        id          BIGSERIAL PRIMARY KEY,
        contest_id  INTEGER     NOT NULL,
        hostname    TEXT        NOT NULL,
        secret_hash TEXT        NOT NULL,
        user_id     INTEGER,
        stopped     BOOLEAN     NOT NULL DEFAULT false,
        enrolled_at TIMESTAMPTZ NOT NULL,
        seen_at     TIMESTAMPTZ,
        report      JSONB,
        publish_hash TEXT,
        reenrolled_at TIMESTAMPTZ,
        UNIQUE (contest_id, hostname)
    )
    "#,
    r#"
    CREATE UNIQUE INDEX IF NOT EXISTS studio_capture_agent_secret
        ON studio_capture_agent (secret_hash)
    "#,
    // The publish token before the last beat's (`capture::may_publish`).
    "ALTER TABLE studio_capture_agent ADD COLUMN IF NOT EXISTS publish_hash_before TEXT",
    // The machine the enrolment was first heard from, by the hostname and
    // the hardware id it reports, and whether another has used it since
    // (`capture::beat`).
    "ALTER TABLE studio_capture_agent ADD COLUMN IF NOT EXISTS identity TEXT",
    "ALTER TABLE studio_capture_agent \
       ADD COLUMN IF NOT EXISTS identity_changed BOOLEAN NOT NULL DEFAULT false",
    // Slates (`slate::Slate`): full frames laid out by staff. `version`
    // grows by one with every save, and a save names the version it read.
    r#"
    CREATE TABLE IF NOT EXISTS studio_slate (
        id          BIGSERIAL PRIMARY KEY,
        contest_id  INTEGER     NOT NULL,
        name        TEXT        NOT NULL,
        version     BIGINT      NOT NULL,
        body        JSONB       NOT NULL,
        changed_at  TIMESTAMPTZ NOT NULL,
        changed_by  TEXT        NOT NULL
    )
    "#,
    r#"
    CREATE INDEX IF NOT EXISTS studio_slate_contest
        ON studio_slate (contest_id, id)
    "#,
    // Each saved version of a slate, so a slate on air keeps the version
    // that was taken while staff edit it. Versions the show no longer
    // names are dropped past the latest few (`slates::KEPT`).
    r#"
    CREATE TABLE IF NOT EXISTS studio_slate_version (
        slate_id    BIGINT      NOT NULL REFERENCES studio_slate (id) ON DELETE CASCADE,
        version     BIGINT      NOT NULL,
        body        JSONB       NOT NULL,
        PRIMARY KEY (slate_id, version)
    )
    "#,
    // Each contest's brand kit, read live by every slate that binds to it.
    // A save names the version it read.
    r#"
    CREATE TABLE IF NOT EXISTS studio_brand_kit (
        contest_id  INTEGER     PRIMARY KEY,
        version     BIGINT      NOT NULL,
        body        JSONB       NOT NULL,
        changed_at  TIMESTAMPTZ NOT NULL,
        changed_by  TEXT        NOT NULL
    )
    "#,
    // Each contest's venue groups and what each shows. A save names the
    // version it read.
    r#"
    CREATE TABLE IF NOT EXISTS studio_venue (
        contest_id  INTEGER     PRIMARY KEY,
        version     BIGINT      NOT NULL,
        body        JSONB       NOT NULL,
        changed_at  TIMESTAMPTZ NOT NULL,
        changed_by  TEXT        NOT NULL
    )
    "#,
    // The venue screens: one row per browser, made when it first asks to
    // pair. `token_hash` is the hash of the screen's own secret, which its
    // browser keeps; `code` is what it shows until it is paired; `name` is
    // set once it is. `key_pending` is the broadcast key made for it, kept
    // only until the screen picks it up or `key_pending_until` passes.
    r#"
    CREATE TABLE IF NOT EXISTS studio_venue_screen (
        id                BIGSERIAL   PRIMARY KEY,
        contest_id        INTEGER     NOT NULL,
        token_hash        TEXT        NOT NULL UNIQUE,
        code              TEXT,
        code_expires_at   TIMESTAMPTZ,
        name              TEXT,
        group_id          TEXT,
        item              JSONB,
        created_at        TIMESTAMPTZ NOT NULL,
        paired_at         TIMESTAMPTZ,
        seen_at           TIMESTAMPTZ NOT NULL,
        report            JSONB,
        agent             TEXT,
        key_id            INTEGER,
        key_pending       TEXT,
        key_pending_until TIMESTAMPTZ,
        identify_until    TIMESTAMPTZ
    )
    "#,
    r#"
    CREATE INDEX IF NOT EXISTS studio_venue_screen_contest
        ON studio_venue_screen (contest_id)
    "#,
    // Bilibili danmaku (`danmaku`): whether it is on for the contest, the
    // hash of the agent's inbox token, what the agent last said and when,
    // and the inbox's rate window.
    r#"
    CREATE TABLE IF NOT EXISTS studio_danmaku (
        contest_id    INTEGER PRIMARY KEY,
        enabled       BOOLEAN     NOT NULL,
        inbox_hash    TEXT UNIQUE,
        agent         JSONB,
        seen_at       TIMESTAMPTZ,
        window_from   TIMESTAMPTZ,
        window_posts  INTEGER     NOT NULL DEFAULT 0,
        changed_at    TIMESTAMPTZ NOT NULL,
        changed_by    TEXT        NOT NULL
    )
    "#,
    // The danmaku the inbox took, once each by Bilibili's id, the newest
    // `danmaku::KEPT` of each contest.
    r#"
    CREATE TABLE IF NOT EXISTS studio_danmaku_message (
        id           BIGSERIAL   PRIMARY KEY,
        contest_id   INTEGER     NOT NULL,
        msg_id       TEXT        NOT NULL,
        open_id      TEXT        NOT NULL,
        uname        TEXT        NOT NULL,
        text         TEXT        NOT NULL,
        sent_at      BIGINT      NOT NULL,
        received_at  TIMESTAMPTZ NOT NULL,
        UNIQUE (contest_id, msg_id)
    )
    "#,
    r#"
    CREATE INDEX IF NOT EXISTS studio_danmaku_message_contest
        ON studio_danmaku_message (contest_id, id DESC)
    "#,
    // The director's suggestions (`suggestions`): the latest list a director
    // key posted, its version (it grows only when the list changes), the
    // engine that made it, and when the server received the last post.
    r#"
    CREATE TABLE IF NOT EXISTS studio_suggestion (
        contest_id    INTEGER PRIMARY KEY,
        version       BIGINT      NOT NULL,
        list          JSONB       NOT NULL,
        screens       BOOLEAN     NOT NULL,
        engine        TEXT        NOT NULL,
        made_at_ms    BIGINT      NOT NULL,
        received_at   TIMESTAMPTZ
    )
    "#,
    // When a post last found the contest's results held: a verdict given
    // before it is never replayed.
    "ALTER TABLE studio_suggestion ADD COLUMN IF NOT EXISTS results_held_at TIMESTAMPTZ",
    // Whether the last post could not tell if the results were held: no
    // replay is offered until a post can.
    "ALTER TABLE studio_suggestion ADD COLUMN IF NOT EXISTS results_unknown BOOLEAN NOT NULL DEFAULT false",
    // The top of the board the engine read with its last post (`warm`).
    "ALTER TABLE studio_suggestion ADD COLUMN IF NOT EXISTS top JSONB",
    // Whether the last post that could tell found the results held: the
    // first post after it that finds them open marks the verdicts before
    // it as held too.
    "ALTER TABLE studio_suggestion ADD COLUMN IF NOT EXISTS results_was_held BOOLEAN NOT NULL DEFAULT false",
    // The feeds of the shot Auto is likely to cut to next, as the last post
    // left it (`auto::next_cut`), or null: what an overlay connects to early.
    "ALTER TABLE studio_suggestion ADD COLUMN IF NOT EXISTS next_feeds JSONB",
    // Each suggestion as it was first shown and as it went (expired, or
    // dropped from a later list), apart from the show's log so a director
    // re-ranking twice a second never pushes a move out of it.
    r#"
    CREATE TABLE IF NOT EXISTS studio_suggestion_log (
        id             BIGSERIAL PRIMARY KEY,
        contest_id     INTEGER     NOT NULL,
        action         TEXT        NOT NULL,
        suggestion_id  TEXT        NOT NULL,
        shot           JSONB       NOT NULL,
        reason         JSONB       NOT NULL,
        stakes         TEXT        NOT NULL,
        engine         TEXT        NOT NULL,
        at             TIMESTAMPTZ NOT NULL
    )
    "#,
    r#"
    CREATE INDEX IF NOT EXISTS studio_suggestion_log_contest
        ON studio_suggestion_log (contest_id, id)
    "#,
    // What was told (`suggestions::taken`) looks up the served ids on every
    // read and every post, by contest and id.
    r#"
    CREATE INDEX IF NOT EXISTS studio_suggestion_log_id
        ON studio_suggestion_log (contest_id, suggestion_id)
    "#,
    // When the platform log last told of a refused post, and how many were
    // refused since without a line of their own.
    r#"
    CREATE TABLE IF NOT EXISTS studio_suggestion_refusal (
        contest_id  INTEGER PRIMARY KEY,
        logged_at   TIMESTAMPTZ NOT NULL,
        held        BIGINT      NOT NULL
    )
    "#,
];

pub fn create_tables(host: &Host) -> Result<(), SdkError> {
    host.db.ensure_schema("studio", STATEMENTS)
}
