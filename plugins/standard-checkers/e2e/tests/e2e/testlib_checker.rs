//! End-to-end proof that testlib (special-judge) judging works with the
//! checker source in the checker plugin's problem-scoped config: the
//! namespace the plugin providing the `testlib` format declares
//! `checker_source` in its manifest.
//!
//! The chain under test:
//!   1. `PUT /problems/{id}/config/standard-checkers/checker_source` writes
//!      plugin_config(scope=problem) in that namespace -- the ONLY place the
//!      source lives.
//!   2. At judge time, standard-checkers `resolve_standard_checker` reads it back
//!      via `host.config.get_problem(id, "checker_source")`, compiles the testlib
//!      checker in the sandbox, runs it, and maps its exit code to a verdict.
//!
//! A real `Accepted` proves the WHOLE chain: the upload wrote the config, the
//! plugin read it, a real C++ testlib checker compiled + ran, and exit 0 mapped
//! to Accepted. A real `WrongAnswer` proves exit 1 mapped correctly. If the new
//! config read were broken, `load_checker_source` would error and the verdict
//! would be `SystemError`, not a clean Accepted/WrongAnswer -- so these
//! assertions genuinely fail if the path regresses.
//!
//! The checker and the solutions compile with the host's C++ toolchain, so the
//! verdicts are real under the mock sandbox as well as under isolate.

use crate::common::E2eTestApp;

/// The canonical testlib `wcmp` checker: compare the jury answer (`ans`) and the
/// contestant output (`ouf`) as sequences of whitespace-separated tokens; AC iff
/// the token streams are identical, WA on the first differing token. A trailing
/// newline is tolerated (`seekEof` skips whitespace). This is a REAL testlib
/// checker -- it `#include`s the real testlib.h uploaded alongside it.
const WCMP_CHECKER: &str = r#"#include "testlib.h"
using namespace std;

int main(int argc, char* argv[]) {
    setName("compare sequences of tokens");
    registerTestlibCmd(argc, argv);

    int n = 0;
    string j, p;
    while (!ans.seekEof() && !ouf.seekEof()) {
        n++;
        j = ans.readWord();
        p = ouf.readWord();
        if (j != p)
            quitf(_wa, "%d%s words differ - expected: '%s', found: '%s'",
                  n, englishEnding(n).c_str(), compress(j).c_str(), compress(p).c_str());
    }

    if (ans.seekEof() && ouf.seekEof()) {
        if (n == 1)
            quitf(_ok, "\"%s\"", compress(j).c_str());
        else
            quitf(_ok, "%d tokens", n);
    } else {
        if (ans.seekEof())
            quitf(_wa, "Participant output contains extra tokens");
        else
            quitf(_wa, "Unexpected EOF in the participants output");
    }
}
"#;

/// Real, unmodified `testlib.h` (github.com/MikeMirzayanov/testlib): the copy
/// the plugin bundles for checkers that include it without uploading it.
pub const TESTLIB_H: &str = include_str!("../../../vendor/testlib.h");

/// Sums `n` integers -> for input "5\n1 2 3 4 5" prints "15": the checker
/// accepts it (tokens equal the answer "15").
const SOLUTION_ACCEPTED: &str = r#"
#include <iostream>
int main() {
    int n;
    std::cin >> n;
    long long sum = 0;
    for (int i = 0; i < n; i++) {
        int x;
        std::cin >> x;
        sum += x;
    }
    std::cout << sum << std::endl;
    return 0;
}
"#;

/// Always prints "0": the checker's first token differs from "15" -> WrongAnswer.
const SOLUTION_WRONG: &str = r#"
#include <iostream>
int main() {
    std::cout << 0 << std::endl;
    return 0;
}
"#;

/// Upload the checker bundle (checker.cpp + testlib.h) as the problem's config
/// in the checker plugin's checker source namespace, which the resolver reads
/// back at judge time.
async fn upload_checker_source(app: &E2eTestApp, problem_id: i32, token: &str) {
    upload_checker(app, problem_id, token, WCMP_CHECKER).await;
}

/// The problem's config route of the checker plugin's checker source.
fn checker_source(problem_id: i32) -> String {
    format!("/api/v1/problems/{problem_id}/config/standard-checkers/checker_source")
}

/// Upload `checker` (with testlib.h) as the problem's checker source.
async fn upload_checker(app: &E2eTestApp, problem_id: i32, token: &str, checker: &str) {
    let res = app
        .put_with_token(
            &checker_source(problem_id),
            &serde_json::json!({
                "config": {
                    "files": [
                        { "filename": "checker.cpp", "content": checker },
                        { "filename": "testlib.h", "content": TESTLIB_H },
                    ]
                }
            }),
            token,
        )
        .await;
    assert_eq!(
        res.status, 200,
        "checker source upload should succeed: {}",
        res.text
    );
}

/// The host stores a checker source in the namespace the checker format's
/// plugin declares `checker_source`, as `{ "files": [...] }`, offers it with
/// the problem's configs as text files, serves it back and clears it.
#[tokio::test(flavor = "multi_thread")]
async fn a_checker_source_lives_in_the_namespace_its_checker_plugin_declares() {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("v_checker_source_admin", "pass1234", "admin")
        .await;
    let problem_id = app
        .create_problem_with_checker_format(&admin, "Checker Source Home", "testlib")
        .await;
    upload_checker_source(&app, problem_id, &admin).await;

    let row = app
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT namespace, config FROM plugin_config \
                 WHERE scope = 'problem' AND ref_id = '{problem_id}'"
            ),
        ))
        .await
        .unwrap()
        .expect("the checker source is stored");
    let namespace: String = row.try_get("", "namespace").unwrap();
    let config: serde_json::Value = row.try_get("", "config").unwrap();
    let (plugin_id, raw) = namespace.split_once(':').expect("plugin:namespace");
    assert_eq!(raw, "checker_source", "{namespace}");
    assert_eq!(
        config["files"].as_array().map(Vec::len),
        Some(2),
        "{config}"
    );

    let listed = app
        .get_with_token(&format!("/api/v1/problems/{problem_id}/config"), &admin)
        .await;
    assert_eq!(listed.status, 200, "{}", listed.text);
    let entry = listed
        .body
        .as_array()
        .and_then(|list| {
            list.iter()
                .find(|e| e["plugin_id"] == plugin_id && e["namespace"] == "checker_source")
        })
        .unwrap_or_else(|| panic!("the checker source is listed: {}", listed.text));
    assert_eq!(
        entry["json_schema"]["properties"]["files"]["items"]["format"], "text-file",
        "{entry}"
    );

    let cleared = app
        .delete_with_token(&checker_source(problem_id), &admin)
        .await;
    assert_eq!(cleared.status, 204, "{}", cleared.text);
    let got = app
        .get_with_token(&checker_source(problem_id), &admin)
        .await;
    assert_eq!(got.status, 404, "nothing stored: {}", got.text);
}

/// A checker source is a stored config like any other: writing or clearing
/// it rechecks the problem's `config_issues` flag, so a flag that no longer
/// holds clears.
#[tokio::test(flavor = "multi_thread")]
async fn a_checker_source_write_rechecks_the_config_issues_flag() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("v_checker_issues_admin", "pass1234", "admin")
        .await;
    let problem_id = app
        .create_problem_with_checker_format(&admin, "Checker Source Issues", "testlib")
        .await;

    app.set_config_issues_flag(problem_id, true).await;
    upload_checker_source(&app, problem_id, &admin).await;
    assert!(!app.config_issues_flag(problem_id).await);

    app.set_config_issues_flag(problem_id, true).await;
    let cleared = app
        .delete_with_token(&checker_source(problem_id), &admin)
        .await;
    assert_eq!(cleared.status, 204, "{}", cleared.text);
    assert!(!app.config_issues_flag(problem_id).await);
}

/// One problem with a real testlib checker judges both an accepting and a
/// rejecting solution correctly, end to end, entirely through the checker
/// plugin's problem-scoped config.
#[tokio::test(flavor = "multi_thread")]
async fn testlib_checker_judges_via_problem_config() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("v_testlib_admin", "pass1234", "admin")
        .await;

    // Problem uses the testlib special judge; the exact comparator is NOT used.
    let problem_id = app
        .create_problem_with_checker_format(&admin, "Testlib Sum", "testlib")
        .await;

    // Write the checker source into the checker plugin's checker_source
    // namespace (problem scope). This is the write half of the path under test.
    upload_checker_source(&app, problem_id, &admin).await;

    // Sanity: the upload actually persisted the config the resolver will read.
    let got = app
        .get_with_token(&checker_source(problem_id), &admin)
        .await;
    assert_eq!(got.status, 200, "get checker source: {}", got.text);
    let files = got.body["config"]["files"].as_array().expect("files array");
    assert_eq!(files.len(), 2, "both bundle files persisted: {}", got.text);
    assert!(
        files
            .iter()
            .any(|f| f["filename"] == "checker.cpp" && f["content"] == WCMP_CHECKER),
        "checker.cpp round-trips: {}",
        got.text
    );

    // Answer is "15"; the testlib checker (not an exact match) decides the verdict.
    app.create_test_case_with(problem_id, "5\n1 2 3 4 5", "15", 100, true, &admin)
        .await;

    // (d) A solution the checker ACCEPTS -> Accepted (exit 0 from the compiled
    // testlib checker, read from the problem-scoped config).
    let ac_id = app
        .create_submission(problem_id, &admin, "cpp", SOLUTION_ACCEPTED)
        .await;
    let ac = app.wait_for_submission_terminal(ac_id, &admin, 120).await;
    eprintln!(
        "[testlib e2e] AC submission -> status={} verdict={}",
        ac.body["status"], ac.body["result"]["verdict"]
    );
    assert_eq!(
        ac.body["status"], "Judged",
        "AC submission should reach Judged (not SystemError, which would mean the \
         checker_source config read failed): {}",
        ac.text
    );
    assert_eq!(
        ac.body["result"]["verdict"], "Accepted",
        "testlib checker should accept the correct solution: {}",
        ac.text
    );

    // (e) A solution the checker REJECTS -> WrongAnswer (exit 1). Reuses the same
    // problem-scoped checker source (and the cached compiled checker).
    let wa_id = app
        .create_submission(problem_id, &admin, "cpp", SOLUTION_WRONG)
        .await;
    let wa = app.wait_for_submission_terminal(wa_id, &admin, 120).await;
    eprintln!(
        "[testlib e2e] WA submission -> status={} verdict={} checker_output={}",
        wa.body["status"],
        wa.body["result"]["verdict"],
        wa.body["result"]["test_case_results"][0]["checker_output"]
    );
    assert_eq!(
        wa.body["status"], "Judged",
        "WA submission should reach Judged: {}",
        wa.text
    );
    assert_eq!(
        wa.body["result"]["verdict"], "WrongAnswer",
        "testlib checker should reject the wrong solution: {}",
        wa.text
    );
}

/// A setter uploads only checker.cpp, as on Codeforces/Polygon: the plugin
/// provides testlib.h, so the checker compiles and judges.
#[tokio::test(flavor = "multi_thread")]
async fn a_checker_uploaded_without_testlib_h_compiles_against_the_bundled_one() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("v_bundled_testlib_admin", "pass1234", "admin")
        .await;
    let problem_id = app
        .create_problem_with_checker_format(&admin, "Bundled testlib", "testlib")
        .await;
    let res = app
        .put_with_token(
            &checker_source(problem_id),
            &serde_json::json!({
                "config": {
                    "files": [{ "filename": "checker.cpp", "content": WCMP_CHECKER }]
                }
            }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "checker source upload: {}", res.text);
    app.create_test_case_with(problem_id, "5\n1 2 3 4 5", "15", 100, true, &admin)
        .await;

    for (source, verdict) in [
        (SOLUTION_ACCEPTED, "Accepted"),
        (SOLUTION_WRONG, "WrongAnswer"),
    ] {
        let id = app
            .create_submission(problem_id, &admin, "cpp", source)
            .await;
        let sub = app.wait_for_submission_terminal(id, &admin, 120).await;
        assert_eq!(sub.body["status"], "Judged", "{}", sub.text);
        assert_eq!(sub.body["result"]["verdict"], verdict, "{}", sub.text);
    }
}

/// A testlib checker that reads its files and then crashes.
const ABORTING_CHECKER: &str = r#"#include "testlib.h"
#include <cstdlib>

int main(int argc, char* argv[]) {
    registerTestlibCmd(argc, argv);
    ans.readWord();
    std::abort();
}
"#;

/// A checker that crashes is the problem's fault, which every attempt
/// repeats: the submission's system error stands at once under
/// `CHECKER_FAILED`, judged once and never retried. Staff see how the checker
/// failed (the signal); the contestant sees only the system error, with the
/// judgement id to quote.
#[tokio::test(flavor = "multi_thread")]
async fn a_crashing_checker_stands_as_checker_failed_once_with_its_signal_for_staff_only() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("crash_checker_admin", "pass1234", "admin")
        .await;
    let problem_id = app
        .create_problem_with_checker_format(&admin, "Crashing checker", "testlib")
        .await;
    upload_checker(&app, problem_id, &admin, ABORTING_CHECKER).await;
    app.create_test_case_with(problem_id, "5\n1 2 3 4 5", "15", 100, true, &admin)
        .await;
    let res = app
        .patch_with_token(
            &format!("/api/v1/problems/{problem_id}"),
            &serde_json::json!({"is_public": true}),
            &admin,
        )
        .await;
    assert!(res.status < 300, "{}", res.text);
    let contestant = app
        .create_authenticated_user("crash_checker_user", "pass1234")
        .await;

    let id = app
        .create_submission(problem_id, &contestant, "cpp", SOLUTION_ACCEPTED)
        .await;
    let seen = app.wait_for_submission_terminal(id, &contestant, 120).await;
    app.judging_idle().await;

    let staff = app
        .get_with_token(&format!("/api/v1/submissions/{id}"), &admin)
        .await;
    assert_eq!(staff.status, 200, "{}", staff.text);
    let result = &staff.body["result"];
    assert_eq!(result["verdict"], "SystemError", "{}", staff.text);
    assert_eq!(result["error_code"], "CHECKER_FAILED", "{}", staff.text);
    let diagnostic = result["error_message"].as_str().unwrap_or_default();
    assert!(
        diagnostic.contains("signal 6 (SIGABRT)"),
        "staff see how the checker failed: {}",
        staff.text
    );

    let result = &seen.body["result"];
    assert_eq!(result["verdict"], "SystemError", "{}", seen.text);
    assert!(result["error_code"].is_null(), "{}", seen.text);
    assert!(result["error_message"].is_null(), "{}", seen.text);
    assert!(result["judgement_id"].is_i64(), "{}", seen.text);

    use sea_orm::EntityTrait;
    let row = server::entity::submission::Entity::find_by_id(id)
        .one(&app.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.system_error_retries, 0, "never retried");
    assert_eq!(row.judge_epoch, 0, "judged once");
}

/// Judges `source` on a testlib problem whose checker ends with `ending`, and
/// returns the submission as staff see it.
async fn judged_by_a_checker_ending_with(
    app: &E2eTestApp,
    admin: &str,
    ending: &str,
) -> serde_json::Value {
    let problem_id = app
        .create_problem_with_checker_format(admin, ending, "testlib")
        .await;
    let checker = format!(
        "#include \"testlib.h\"\n\
         int main(int argc, char* argv[]) {{\n\
         registerTestlibCmd(argc, argv);\n\
         ouf.readWord();\n\
         {ending}\n\
         }}\n"
    );
    upload_checker(app, problem_id, admin, &checker).await;
    app.create_test_case_with(problem_id, "5\n1 2 3 4 5", "15", 100, true, admin)
        .await;
    let id = app
        .create_submission(problem_id, admin, "cpp", SOLUTION_ACCEPTED)
        .await;
    let sub = app.wait_for_submission_terminal(id, admin, 120).await;
    sub.body["result"].clone()
}

/// A score on another scale is the checker's failure, whatever exit code it
/// gives: `_pc(0)` exits 0, as acceptance does, and 30 is not full marks.
#[tokio::test(flavor = "multi_thread")]
async fn a_checker_that_scores_on_another_scale_never_gives_full_marks() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("scale_checker_admin", "pass1234", "admin")
        .await;
    for (ending, named) in [
        (r#"quitf(_pc(0), "nothing right");"#, "_pc(0)"),
        (r#"quitf(_pc(50), "half");"#, "_pc(50)"),
        (r#"quitp(30, "thirty points");"#, "score 30"),
    ] {
        let result = judged_by_a_checker_ending_with(&app, &admin, ending).await;
        assert_eq!(result["verdict"], "SystemError", "{ending}: {result}");
        assert_eq!(result["error_code"], "CHECKER_FAILED", "{ending}: {result}");
        let diagnostic = result["error_message"].as_str().unwrap_or_default();
        assert!(
            diagnostic.contains(named) && diagnostic.contains("from 0 to 1"),
            "{ending}: {result}"
        );
    }
    let half = judged_by_a_checker_ending_with(&app, &admin, r#"quitp(0.5, "half");"#).await;
    assert_eq!(half["verdict"], "WrongAnswer", "{half}");
}
