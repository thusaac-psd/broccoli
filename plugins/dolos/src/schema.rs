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
        error         TEXT,
        created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        started_at    TIMESTAMPTZ,
        finished_at   TIMESTAMPTZ
    )
    "#,
    "CREATE INDEX IF NOT EXISTS dolos_run_contest_idx ON dolos_run (contest_id, problem_id, id DESC)",
    "CREATE INDEX IF NOT EXISTS dolos_run_status_idx ON dolos_run (status, id)",
    // At most one check of a problem waits or runs at a time, however many
    // replicas or clicks queue one.
    "CREATE UNIQUE INDEX IF NOT EXISTS dolos_run_one_active_idx ON dolos_run (contest_id, problem_id) \
     WHERE status IN ('queued', 'running')",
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
    "CREATE INDEX IF NOT EXISTS dolos_pair_users_idx ON dolos_pair (contest_id, left_user, right_user)",
    // A reviewer's decision on a pair of contestants for a problem. It
    // outlives runs, so a re-check keeps what was decided.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_review (
        contest_id   INTEGER NOT NULL,
        problem_id   INTEGER NOT NULL,
        left_user    INTEGER NOT NULL,
        right_user   INTEGER NOT NULL,
        status       TEXT    NOT NULL,
        note         TEXT    NOT NULL DEFAULT '',
        reviewed_by  INTEGER,
        reviewed_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        PRIMARY KEY (contest_id, problem_id, left_user, right_user)
    )
    "#,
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
