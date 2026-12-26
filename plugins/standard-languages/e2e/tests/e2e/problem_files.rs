//! Submissions that compile together with files of the problem, on the host's
//! C++ toolchain.

use serde_json::{Value, json};

use crate::common::E2eTestApp;

/// Reads two numbers and prints what the contestant's `add` makes of them.
const GRADER: &str = r#"#include <cstdio>
#include "grader.h"

int main() {
    long long a, b;
    if (scanf("%lld %lld", &a, &b) != 2) return 1;
    printf("%lld\n", add(a, b));
}
"#;

/// A header that only compiles after its includer's own declarations.
const HEADER: &str = "#ifndef GRADER_READY\n\
    #error \"include this header after your own definitions\"\n\
    #endif\n\
    long long add(long long a, long long b);\n";

const SOLUTION: &str = "#define GRADER_READY\n\
    #include \"grader.h\"\n\
    long long add(long long a, long long b) { return a + b; }\n";

/// A problem that adds two numbers, holding `files` for C++.
async fn problem_with(app: &E2eTestApp, admin: &str, files: &[(&str, &str)]) -> i32 {
    let problem_id = app.create_problem(admin, "Add").await;
    app.create_test_case_with(problem_id, "2 3\n", "5\n", 100, true, admin)
        .await;
    for (name, content) in files {
        let form = reqwest::multipart::Form::new()
            .part(
                "file",
                reqwest::multipart::Part::bytes(content.as_bytes().to_vec())
                    .file_name(name.to_string()),
            )
            .text("language", "cpp");
        let res = app
            .client
            .post(format!(
                "{}/api/v1/problems/{problem_id}/additional-files",
                app.base_url
            ))
            .header("Authorization", format!("Bearer {admin}"))
            .multipart(form)
            .send()
            .await
            .expect("the upload is sent");
        assert_eq!(res.status(), 201, "{name}: {:?}", res.text().await);
    }
    problem_id
}

async fn set_entry_point(app: &E2eTestApp, admin: &str, problem_id: i32, file: &str) {
    let res = app
        .put_with_token(
            &format!("/api/v1/problems/{problem_id}/config/standard-languages/entry-points"),
            &json!({ "config": { "cpp": { "entry_point": file } } }),
            admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
}

/// `source`'s result as staff see it.
async fn judged(app: &E2eTestApp, admin: &str, problem_id: i32, source: &str) -> Value {
    let id = app
        .create_submission(problem_id, admin, "cpp", source)
        .await;
    let sub = app.wait_for_submission_terminal(id, admin, 120).await;
    sub.body["result"].clone()
}

/// A header and a data file lie beside the sources and never go on the
/// compile command: this header does not compile by itself, and gcc hands
/// the data file to the linker.
#[tokio::test(flavor = "multi_thread")]
async fn a_grader_links_with_a_header_and_a_data_file_beside_it() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("grader_admin", "password", "admin")
        .await;
    let grader = format!("#define GRADER_READY\n{GRADER}");
    let problem_id = problem_with(
        &app,
        &admin,
        &[
            ("grader.cpp", grader.as_str()),
            ("grader.h", HEADER),
            ("data.txt", "1 2 3\n"),
        ],
    )
    .await;

    let result = judged(&app, &admin, problem_id, SOLUTION).await;
    assert_eq!(result["verdict"], "Accepted", "{result}");
}

/// An entry point no file has is the problem's failure, which stands: the
/// contestant never gets a compile error for it. A cleared one is none.
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_entry_point_stands_as_the_problems_failure() {
    const WHOLE: &str = "#include <cstdio>\n\
        int main() { long long a, b; scanf(\"%lld %lld\", &a, &b); printf(\"%lld\\n\", a + b); }\n";
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("entry_admin", "password", "admin")
        .await;
    let problem_id = problem_with(&app, &admin, &[]).await;

    set_entry_point(&app, &admin, problem_id, "grader.cpp").await;
    let result = judged(&app, &admin, problem_id, WHOLE).await;
    assert_eq!(result["verdict"], "SystemError", "{result}");
    assert_eq!(result["error_code"], "PROBLEM_FAILED", "{result}");
    let diagnostic = result["error_message"].as_str().unwrap_or_default();
    assert!(diagnostic.contains("'grader.cpp'"), "{result}");

    set_entry_point(&app, &admin, problem_id, "").await;
    let result = judged(&app, &admin, problem_id, WHOLE).await;
    assert_eq!(result["verdict"], "Accepted", "{result}");
}
