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
        -- The similarity one pair of the problem is expected to reach by
        -- chance; NULL when its pairs are too few to tell.
        chance_at     DOUBLE PRECISION,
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
    // A run an earlier release made has none of these; it never feeds a
    // reference pass.
    "ALTER TABLE dolos_run ADD COLUMN IF NOT EXISTS last_submission INTEGER, \
       ADD COLUMN IF NOT EXISTS ignored JSONB, ADD COLUMN IF NOT EXISTS min_distinct INTEGER, \
       ADD COLUMN IF NOT EXISTS min_similarity DOUBLE PRECISION, \
       ADD COLUMN IF NOT EXISTS chance_at DOUBLE PRECISION",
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
    // A timeline looks up the pairs that hold its submissions.
    "CREATE INDEX IF NOT EXISTS dolos_pair_left_submission_idx \
     ON dolos_pair (run_id, left_submission)",
    "CREATE INDEX IF NOT EXISTS dolos_pair_right_submission_idx \
     ON dolos_pair (run_id, right_submission)",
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
    // A review an earlier release stored takes the submissions of its pair
    // in the problem's shown run, so the decision stays current; one whose
    // pair is gone takes 0 and shows as an earlier decision. On a table
    // created above, or already upgraded, these change nothing.
    "ALTER TABLE dolos_review ADD COLUMN IF NOT EXISTS left_submission INTEGER, \
       ADD COLUMN IF NOT EXISTS right_submission INTEGER",
    "UPDATE dolos_review rv SET left_submission = pr.left_submission, \
       right_submission = pr.right_submission \
     FROM dolos_pair pr \
     WHERE rv.left_submission IS NULL AND pr.run_id IN (SELECT DISTINCT ON (contest_id, problem_id) \
         id FROM dolos_run WHERE status = 'done' ORDER BY contest_id, problem_id, id DESC) \
       AND pr.contest_id = rv.contest_id AND pr.problem_id = rv.problem_id \
       AND pr.left_user = rv.left_user AND pr.right_user = rv.right_user",
    "UPDATE dolos_review SET left_submission = 0, right_submission = 0 \
     WHERE left_submission IS NULL",
    "ALTER TABLE dolos_review ALTER COLUMN left_submission SET NOT NULL, \
       ALTER COLUMN right_submission SET NOT NULL",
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
    "ALTER TABLE dolos_reference ADD COLUMN IF NOT EXISTS revision INTEGER NOT NULL DEFAULT 1",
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
    // What a pass read in each program: the coding habits of each reference
    // and submission long enough to weigh, as the bits of `engine::habits`. A submission also keeps a hash of its code without
    // comments and how much its comments say, which together show a copy
    // resubmitted with its comments stripped, and any comment an assistant
    // wrote to the person it answered.
    "ALTER TABLE dolos_pass_reference ADD COLUMN IF NOT EXISTS habits BIGINT",
    r#"
    CREATE TABLE IF NOT EXISTS dolos_pass_habit (
        pass_id       BIGINT  NOT NULL REFERENCES dolos_reference_pass (id) ON DELETE CASCADE,
        contest_id    INTEGER NOT NULL,
        problem_id    INTEGER NOT NULL,
        submission_id INTEGER NOT NULL,
        user_id       INTEGER NOT NULL,
        habits        BIGINT,
        code_hash     BIGINT  NOT NULL,
        comment_chars INTEGER NOT NULL,
        note          TEXT,
        PRIMARY KEY (pass_id, submission_id)
    )
    "#,
    // Which of the problem's common shapes a reference and an accepted
    // submission show, as hex bits, and what the finished pass makes of
    // them: how far toward the references the submission's shapes sit, and
    // the reference it is most like.
    "ALTER TABLE dolos_pass_reference ADD COLUMN IF NOT EXISTS shape TEXT",
    "ALTER TABLE dolos_pass_habit ADD COLUMN IF NOT EXISTS shape TEXT",
    "ALTER TABLE dolos_pass_habit ADD COLUMN IF NOT EXISTS structure DOUBLE PRECISION",
    "ALTER TABLE dolos_pass_habit ADD COLUMN IF NOT EXISTS nearest_reference BIGINT",
    "ALTER TABLE dolos_pass_habit ADD COLUMN IF NOT EXISTS nearest_alike DOUBLE PRECISION",
    "CREATE INDEX IF NOT EXISTS dolos_pass_habit_contest_idx \
     ON dolos_pass_habit (contest_id, user_id)",
    // A contestant's earlier copies of the same code, for the comment strip.
    "CREATE INDEX IF NOT EXISTS dolos_pass_habit_copy_idx \
     ON dolos_pass_habit (pass_id, user_id, code_hash)",
    // How a contest's references and its submissions differ in habits: the
    // weight of each habit when shown and when absent, fitted from the
    // contest's finished passes each time one finishes.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_habit_profile (
        contest_id     INTEGER PRIMARY KEY,
        shown          JSONB   NOT NULL,
        absent         JSONB   NOT NULL,
        model_programs INTEGER NOT NULL,
        field_programs INTEGER NOT NULL,
        fitted_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )
    "#,
    // A submission's closest reference in a pass. `best` marks each
    // contestant's strongest match, the row the review queue lists, and
    // `versions` counts the contestant's matched versions.
    r#"
    CREATE TABLE IF NOT EXISTS dolos_pass_match (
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
    "CREATE INDEX IF NOT EXISTS dolos_pass_match_best_idx \
     ON dolos_pass_match (pass_id, similarity DESC) WHERE best",
    "CREATE INDEX IF NOT EXISTS dolos_pass_match_user_idx \
     ON dolos_pass_match (pass_id, user_id)",
    // The matches of each problem's shown pass, with the reference as the
    // pass compared it. The label is the reference's current one, since a
    // label names the reference without changing what was compared.
    "CREATE OR REPLACE VIEW dolos_published_match AS \
     SELECT m.*, p.run_id, COALESCE(live.label, r.label) AS reference_label, \
       r.language AS reference_language, r.source AS reference_source \
     FROM dolos_pass_match m \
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
    // A reference review an earlier release stored takes the submission and
    // reference of the contestant's match in the shown run, read from that
    // release's per-run `dolos_reference_match` (an empty stand-in when there
    // is none), which is then dropped: the next check of the problem finds
    // the matches again, in `dolos_pass_match`.
    "ALTER TABLE dolos_reference_review ADD COLUMN IF NOT EXISTS submission_id INTEGER, \
       ADD COLUMN IF NOT EXISTS reference_id BIGINT, ADD COLUMN IF NOT EXISTS revision INTEGER",
    "CREATE TABLE IF NOT EXISTS dolos_reference_match (run_id BIGINT, contest_id INTEGER, \
       problem_id INTEGER, user_id INTEGER, submission_id INTEGER, reference_id BIGINT)",
    "UPDATE dolos_reference_review rv SET submission_id = m.submission_id, \
       reference_id = m.reference_id, revision = 1 \
     FROM dolos_reference_match m \
     WHERE rv.submission_id IS NULL AND m.run_id IN (SELECT DISTINCT ON (contest_id, problem_id) \
         id FROM dolos_run WHERE status = 'done' ORDER BY contest_id, problem_id, id DESC) \
       AND m.contest_id = rv.contest_id AND m.problem_id = rv.problem_id \
       AND m.user_id = rv.user_id",
    "UPDATE dolos_reference_review SET submission_id = 0, reference_id = 0, revision = 0 \
     WHERE submission_id IS NULL",
    "ALTER TABLE dolos_reference_review ALTER COLUMN submission_id SET NOT NULL, \
       ALTER COLUMN reference_id SET NOT NULL, ALTER COLUMN revision SET NOT NULL",
    "DROP TABLE IF EXISTS dolos_reference_match",
    // The submission whose statement marker, assistant comment or stripped
    // comments the reviewer had before them; NULL when they decided on the
    // reference match alone. Such evidence they had not seen asks for
    // another look.
    "ALTER TABLE dolos_reference_review ADD COLUMN IF NOT EXISTS direct_submission INTEGER",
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
    // The end the check was for, epoch ms: an end moved later asks for
    // another. NULL on a contest checked before ends were kept.
    "ALTER TABLE dolos_auto ADD COLUMN IF NOT EXISTS ends_ms BIGINT",
];

pub fn create_tables(host: &Host) -> Result<(), SdkError> {
    host.db.ensure_schema("dolos", STATEMENTS)
}
