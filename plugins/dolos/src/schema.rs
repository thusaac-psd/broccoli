//! Schema bootstrap run by `init` on every replica, so the plugin needs no
//! separate migration step.

use broccoli_server_sdk::Host;
use broccoli_server_sdk::error::SdkError;

const STATEMENTS: &[&str] = &[
    // One check of one contest problem. Only the newest finished run of a
    // problem is shown; older ones are deleted when a newer one finishes.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_run (
        id            BIGSERIAL PRIMARY KEY,
        contest_id    INTEGER NOT NULL,
        problem_id    INTEGER NOT NULL,
        status        TEXT    NOT NULL DEFAULT 'queued',
        trigger       TEXT    NOT NULL DEFAULT 'manual',
        requested_by  INTEGER,
        submissions   INTEGER NOT NULL DEFAULT 0,
        pairs         INTEGER NOT NULL DEFAULT 0,
        -- What a finished check compared, for the reference passes that
        -- follow it: the newest submission it saw, the common-code
        -- fingerprints it ignored and its engine options.
        last_submission INTEGER,
        ignored       JSONB,
        min_distinct  INTEGER,
        min_similarity DOUBLE PRECISION,
        error         TEXT,
        created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        started_at    TIMESTAMPTZ,
        finished_at   TIMESTAMPTZ
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_run_contest_idx \
     ON dolos_run (contest_id, problem_id, id DESC)",
    "CREATE INDEX IF NOT EXISTS dolos_run_status_idx ON dolos_run (status, id)",
    // At most one check of a problem waits or runs at a time, however many
    // replicas or clicks queue one.
    "CREATE UNIQUE INDEX IF NOT EXISTS dolos_run_one_active_idx \
     ON dolos_run (contest_id, problem_id) WHERE status IN ('queued', 'running')",
    // One reported pair. `left_user < right_user`, so a pair of contestants
    // keys its review the same way in every run.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_pair (
        id               BIGSERIAL PRIMARY KEY,
        run_id           BIGINT  NOT NULL REFERENCES dolos_run (id) ON DELETE CASCADE,
        contest_id       INTEGER NOT NULL,
        problem_id       INTEGER NOT NULL,
        grammar          TEXT    NOT NULL,
        left_submission  INTEGER NOT NULL,
        right_submission INTEGER NOT NULL,
        left_user        INTEGER NOT NULL,
        right_user       INTEGER NOT NULL,
        similarity       DOUBLE PRECISION NOT NULL,
        longest          INTEGER NOT NULL,
        overlap          INTEGER NOT NULL,
        left_total       INTEGER NOT NULL,
        right_total      INTEGER NOT NULL,
        fragments        JSONB   NOT NULL DEFAULT '[]'::jsonb
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_pair_run_idx ON dolos_pair (run_id, similarity DESC)",
    "CREATE INDEX IF NOT EXISTS dolos_pair_users_idx \
     ON dolos_pair (contest_id, left_user, right_user)",
    // A reviewer's decision on a pair of contestants for a problem. It
    // outlives runs, so a re-check keeps what was decided.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_review (
        contest_id   INTEGER NOT NULL,
        problem_id   INTEGER NOT NULL,
        left_user    INTEGER NOT NULL,
        right_user   INTEGER NOT NULL,
        left_submission INTEGER NOT NULL,
        right_submission INTEGER NOT NULL,
        status       TEXT    NOT NULL,
        note         TEXT    NOT NULL DEFAULT '',
        reviewed_by  INTEGER,
        reviewed_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        PRIMARY KEY (contest_id, problem_id, left_user, right_user)
    )
    "#,
    // A reference solution to a contest problem, such as one an AI model
    // wrote before the contest. `revision` counts changes to what a pass
    // compares, its language and source; a new label keeps it.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_reference (
        id          BIGSERIAL PRIMARY KEY,
        contest_id  INTEGER NOT NULL,
        problem_id  INTEGER NOT NULL,
        language    TEXT    NOT NULL,
        label       TEXT    NOT NULL,
        source      TEXT    NOT NULL,
        revision    INTEGER NOT NULL DEFAULT 1,
        added_by    INTEGER,
        added_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_reference_problem_idx \
     ON dolos_reference (contest_id, problem_id, id)",
    // One comparison of every version a finished check saw with the
    // problem's references. A pass is bound to the newest finished check and
    // snapshots the references when it starts, then compares a bounded batch
    // per timer delivery from `compared_through`, the last submission id it
    // compared. A bound pass waiting between batches can have one fresh
    // request behind it. Only one completed pass is shown per problem.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_reference_pass (
        id               BIGSERIAL PRIMARY KEY,
        contest_id       INTEGER NOT NULL,
        problem_id       INTEGER NOT NULL,
        status           TEXT    NOT NULL DEFAULT 'queued',
        run_id           BIGINT,
        last_submission  INTEGER,
        ignored          JSONB,
        min_distinct     INTEGER,
        min_similarity   DOUBLE PRECISION,
        compared_through INTEGER NOT NULL DEFAULT 0,
        -- Counts the times it was claimed, so only the call holding the
        -- newest claim commits; `failures` counts batches in a row that
        -- failed or lost their call.
        attempt          INTEGER NOT NULL DEFAULT 0,
        failures         INTEGER NOT NULL DEFAULT 0,
        error            TEXT,
        created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        started_at       TIMESTAMPTZ,
        finished_at      TIMESTAMPTZ
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_reference_pass_problem_idx \
     ON dolos_reference_pass (contest_id, problem_id, id DESC)",
    "CREATE INDEX IF NOT EXISTS dolos_reference_pass_status_idx \
     ON dolos_reference_pass (status, id)",
    "CREATE UNIQUE INDEX IF NOT EXISTS dolos_reference_pass_one_queued_idx \
     ON dolos_reference_pass (contest_id, problem_id) WHERE status = 'queued' AND run_id IS NULL",
    "CREATE UNIQUE INDEX IF NOT EXISTS dolos_reference_pass_one_shown_idx \
     ON dolos_reference_pass (contest_id, problem_id) WHERE status = 'done'",
    // The references a pass compares, as they were when it started.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_pass_reference (
        pass_id      BIGINT  NOT NULL REFERENCES dolos_reference_pass (id) ON DELETE CASCADE,
        reference_id BIGINT  NOT NULL,
        revision     INTEGER NOT NULL,
        label        TEXT    NOT NULL,
        language     TEXT    NOT NULL,
        source       TEXT    NOT NULL,
        PRIMARY KEY (pass_id, reference_id)
    )
    "#,
    // A submission's closest reference in a pass. `best` marks each
    // contestant's strongest match, the row the review queue lists, and
    // `versions` counts the contestant's matched versions.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_reference_match (
        id               BIGSERIAL PRIMARY KEY,
        pass_id          BIGINT  NOT NULL REFERENCES dolos_reference_pass (id) ON DELETE CASCADE,
        contest_id       INTEGER NOT NULL,
        problem_id       INTEGER NOT NULL,
        grammar          TEXT    NOT NULL,
        submission_id    INTEGER NOT NULL,
        user_id          INTEGER NOT NULL,
        reference_id     BIGINT  NOT NULL,
        revision         INTEGER NOT NULL,
        similarity       DOUBLE PRECISION NOT NULL,
        submission_share DOUBLE PRECISION NOT NULL,
        reference_share  DOUBLE PRECISION NOT NULL,
        longest          INTEGER NOT NULL,
        overlap          INTEGER NOT NULL,
        submission_total INTEGER NOT NULL,
        reference_total  INTEGER NOT NULL,
        fragments        JSONB   NOT NULL DEFAULT '[]'::jsonb,
        best             BOOLEAN NOT NULL DEFAULT false,
        versions         INTEGER NOT NULL DEFAULT 1,
        UNIQUE (pass_id, submission_id)
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_reference_match_best_idx \
     ON dolos_reference_match (pass_id, similarity DESC) WHERE best",
    "CREATE INDEX IF NOT EXISTS dolos_reference_match_user_idx \
     ON dolos_reference_match (pass_id, user_id)",
    // The matches of each problem's shown pass, with the reference as the
    // pass compared it. The label is the reference's current one, since a
    // label names the reference without changing what was compared.
    "CREATE OR REPLACE VIEW dolos_published_match AS \
     SELECT m.*, p.run_id, COALESCE(live.label, r.label) AS reference_label, \
       r.language AS reference_language, r.source AS reference_source \
     FROM dolos_reference_match m \
     JOIN dolos_reference_pass p ON p.id = m.pass_id AND p.status = 'done' \
     JOIN dolos_pass_reference r ON r.pass_id = m.pass_id AND r.reference_id = m.reference_id \
     LEFT JOIN dolos_reference live ON live.id = r.reference_id AND live.revision = r.revision",
    // A reviewer's decision on a contestant's match with the references for
    // a problem, like a pair review keyed by the contestant. It records the
    // evidence it was made on, the contestant's strongest match then, so a
    // decision on other evidence shows as an earlier one.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_reference_review (
        contest_id    INTEGER NOT NULL,
        problem_id    INTEGER NOT NULL,
        user_id       INTEGER NOT NULL,
        submission_id INTEGER NOT NULL,
        reference_id  BIGINT  NOT NULL,
        revision      INTEGER NOT NULL,
        status        TEXT    NOT NULL,
        note          TEXT    NOT NULL DEFAULT '',
        reviewed_by   INTEGER,
        reviewed_at   TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        PRIMARY KEY (contest_id, problem_id, user_id)
    )
    "#,
    r#"
    CREATE TABLE IF NOT EXISTS dolos_common (
        id BIGSERIAL PRIMARY KEY,
        run_id BIGINT NOT NULL REFERENCES dolos_run(id) ON DELETE CASCADE,
        submission_id INTEGER NOT NULL,
        first_line INTEGER NOT NULL,
        last_line INTEGER NOT NULL,
        holders INTEGER NOT NULL,
        shared_by JSONB NOT NULL,
        length INTEGER NOT NULL
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_common_run ON dolos_common(run_id)",
    // A short-lived snapshot survives a re-check while the reviewer downloads it.
    "CREATE TABLE IF NOT EXISTS dolos_export_page (
        export_id TEXT NOT NULL,
        page INTEGER NOT NULL,
        contest_id INTEGER NOT NULL,
        owner_id INTEGER NOT NULL,
        expires_at TIMESTAMPTZ NOT NULL DEFAULT NOW() + INTERVAL '15 minutes',
        data JSONB NOT NULL,
        PRIMARY KEY (export_id, page)
    )",
    "CREATE INDEX IF NOT EXISTS dolos_export_expiry ON dolos_export_page (expires_at)",
    // Contests whose automatic after-contest check was queued.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_auto (
        contest_id  INTEGER PRIMARY KEY,
        queued_at   TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )
    "#,
];

pub fn create_tables(host: &Host) -> Result<(), SdkError> {
    host.db.ensure_schema("dolos", STATEMENTS)
}
