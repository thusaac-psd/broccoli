//! Packages of each format imported through the host into problems the
//! shipped judging plugins judge as they stand.

use serde_json::{Value, json};
use test_support::app::routes;

use crate::common::E2eTestApp;

fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in files {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(content.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

async fn admin(app: &E2eTestApp) -> String {
    app.create_user_with_role("packager", "password123", "admin")
        .await
}

/// The preview of `archive`, staged.
async fn stage(app: &E2eTestApp, token: &str, archive: Vec<u8>) -> Value {
    let part = reqwest::multipart::Part::bytes(archive)
        .file_name("package.zip")
        .mime_str("application/zip")
        .unwrap();
    let res = app
        .client
        .post(format!("{}{}", app.base_url, routes::PROBLEM_PACKAGES))
        .header("Authorization", format!("Bearer {token}"))
        .multipart(reqwest::multipart::Form::new().part("file", part))
        .send()
        .await
        .unwrap();
    let started = test_support::TestResponse::from_response(res).await;
    assert_eq!(started.status, 202, "{}", started.text);
    let previewed = app.settle_import(started, token).await;
    assert_eq!(previewed.status, 201, "{}", previewed.text);
    previewed.body
}

/// The problem `preview`'s package imports as, which must be ready to judge.
async fn import(app: &E2eTestApp, token: &str, preview: &Value) -> Value {
    assert_eq!(preview["importable"], true, "{preview}");
    let started = app
        .post_with_token(
            &routes::problem_package_import(preview["package"].as_str().unwrap()),
            &json!({"default_contest_type": "icpc"}),
            token,
        )
        .await;
    let res = app.settle_import(started, token).await;
    assert_eq!(res.status, 201, "{}", res.text);
    let id = res.body["id"].as_i64().unwrap() as i32;
    let readiness = app
        .get_with_token(&routes::problem_readiness(id), token)
        .await;
    assert_eq!(readiness.body["ready"], true, "{}", readiness.text);
    res.body
}

async fn config(
    app: &E2eTestApp,
    token: &str,
    problem: &Value,
    plugin: &str,
    namespace: &str,
) -> Value {
    let id = problem["id"].as_i64().unwrap() as i32;
    let res = app
        .get_with_token(&routes::problem_config_ns(id, plugin, namespace), token)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    res.body["config"].clone()
}

fn note_keys(preview: &Value) -> Vec<String> {
    preview["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["key"].as_str().unwrap().to_string())
        .collect()
}

const POLYGON_XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<problem revision="1" short-name="sum">
  <names><name language="english" value="Sum"/></names>
  <judging>
    <testset name="tests">
      <time-limit>1500</time-limit>
      <memory-limit>268435456</memory-limit>
      <input-path-pattern>tests/%02d</input-path-pattern>
      <answer-path-pattern>tests/%02d.a</answer-path-pattern>
      <tests>
        <test method="manual" sample="true" group="0" points="0"/>
        <test method="generated" group="1" points="30"/>
        <test method="generated" group="2" points="70"/>
      </tests>
      <groups>
        <group name="0" points="0" points-policy="each-test"/>
        <group name="1" points="30" points-policy="complete-group"/>
        <group name="2" points="70" points-policy="complete-group">
          <dependencies><dependency group="1"/></dependencies>
        </group>
      </groups>
    </testset>
  </judging>
  <files><resources><file path="files/testlib.h" type="h.g++"/></resources></files>
  ASSETS
</problem>"#;

fn polygon(assets: &str, extra: &[(&'static str, &'static str)]) -> Vec<u8> {
    let xml = POLYGON_XML.replace("ASSETS", assets);
    let mut files = vec![
        ("sum/problem.xml", xml.as_str()),
        ("sum/tests/01", "1 2\n"),
        ("sum/tests/01.a", "3\n"),
        ("sum/tests/02", "2 2\n"),
        ("sum/tests/02.a", "4\n"),
        ("sum/tests/03", "5 5\n"),
        ("sum/tests/03.a", "10\n"),
        ("sum/files/testlib.h", "// testlib\n"),
        (
            "sum/files/check.cpp",
            "#include \"testlib.h\"\nint main() {}\n",
        ),
        (
            "sum/statements/english/problem-properties.json",
            r#"{"name":"Sum","legend":"Add $a$ and $b$.","input":"Two integers.","output":"Their sum."}"#,
        ),
    ];
    files.extend_from_slice(extra);
    zip_of(&files)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_polygon_package_imports_with_its_checker_and_subtasks() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let token = admin(&app).await;

    let preview = stage(
        &app,
        &token,
        polygon(
            r#"<assets><checker type="testlib"><source path="files/check.cpp" type="cpp.g++17"/></checker></assets>"#,
            &[],
        ),
    )
    .await;
    assert_eq!(
        preview["format"],
        json!({"plugin_id": "problem-importers", "id": "polygon"})
    );
    assert_eq!(
        preview["checker_files"],
        json!(["check.cpp", "testlib.h"]),
        "{preview}"
    );
    let problem = import(&app, &token, &preview).await;
    assert_eq!(problem["title"], "Sum");
    assert_eq!(problem["time_limit"], 1500);
    assert_eq!(problem["memory_limit"], 262_144);
    assert_eq!(problem["problem_type"], "batch");
    assert_eq!(problem["checker_format"], "testlib");
    assert_eq!(
        problem["content"],
        "Add $a$ and $b$.\n\n## Input\n\nTwo integers.\n\n## Output\n\nTheir sum."
    );

    let subtasks = config(&app, &token, &problem, "ioi", "task").await;
    assert_eq!(
        subtasks["subtasks"],
        json!([
            {"name": "Group 1", "scoring_method": "all_or_nothing", "max_score": 30.0, "test_cases": ["02"]},
            {"name": "Group 2", "scoring_method": "all_or_nothing", "max_score": 70.0, "test_cases": ["03"], "depends_on": ["Group 1"]}
        ])
    );
}

/// A testlib interactor runs as it does on Polygon, so the package imports as
/// an interactive problem judged by the communication evaluator.
#[tokio::test(flavor = "multi_thread")]
async fn a_polygon_interactor_imports_as_an_interactive_problem() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let token = admin(&app).await;
    let preview = stage(
        &app,
        &token,
        polygon(
            r#"<assets><interactor><source path="files/interactor.cpp" type="cpp.g++17"/></interactor></assets>"#,
            &[("sum/files/interactor.cpp", "#include \"testlib.h\"\nint main() {}\n")],
        ),
    )
    .await;
    let problem = import(&app, &token, &preview).await;
    assert_eq!(problem["problem_type"], "interactive");
    let settings = config(
        &app,
        &token,
        &problem,
        "communication-evaluator",
        "communication",
    )
    .await;
    assert_eq!(settings["manager_protocol"], "testlib", "{settings}");
    assert_eq!(settings["num_processes"], 1, "{settings}");
    assert_eq!(
        settings["manager_sources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["filename"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["interactor.cpp", "testlib.h"],
        "{settings}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_icpc_package_imports_with_its_tolerance_and_statement() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let token = admin(&app).await;
    let archive = zip_of(&[
        (
            "problem.yaml",
            "name: Halves\nvalidator_flags: float_tolerance 1e-6\nlimits:\n  memory: 512\n",
        ),
        (".timelimit", "2\n"),
        ("data/sample/1.in", "1\n"),
        ("data/sample/1.ans", "0.5\n"),
        ("data/secret/1.in", "3\n"),
        ("data/secret/1.ans", "1.5\n"),
        (
            "problem_statement/problem.en.tex",
            "\\problemname{Halves}\nPrint half of $n$.\n\\section*{Input}\nOne integer.",
        ),
    ]);
    let preview = stage(&app, &token, archive).await;
    assert_eq!(preview["format"]["id"], "icpc");
    let problem = import(&app, &token, &preview).await;
    assert_eq!(problem["title"], "Halves");
    assert_eq!(problem["time_limit"], 2000);
    assert_eq!(problem["memory_limit"], 524_288);
    assert_eq!(problem["checker_format"], "tokens-float");
    assert_eq!(
        problem["content"],
        "Print half of $n$.\n\n## Input\n\nOne integer."
    );
    let tolerance = config(&app, &token, &problem, "standard-checkers", "checker").await;
    assert_eq!(tolerance["abs_tol"], 1e-6);
}

/// What a 2025-09 package says of its groups and the files it adds are
/// settings the judging plugins take.
#[tokio::test(flavor = "multi_thread")]
async fn an_icpc_scoring_package_imports_its_groups_and_files() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let token = admin(&app).await;
    let archive = zip_of(&[
        (
            "problem.yaml",
            "problem_format_version: 2025-09\nname: Parts\ntype: scoring\n",
        ),
        ("data/sample/1.in", "1\n"),
        ("data/sample/1.ans", "1\n"),
        ("data/secret/small/1.in", "2\n"),
        ("data/secret/small/1.ans", "2\n"),
        (
            "data/secret/small/test_group.yaml",
            "max_score: 40\nrequire_pass: sample\n",
        ),
        ("data/secret/large/1.in", "3\n"),
        ("data/secret/large/1.ans", "3\n"),
        ("data/secret/large/2.in", "4\n"),
        ("data/secret/large/2.ans", "4\n"),
        (
            "data/secret/large/test_group.yaml",
            "max_score: 60\nscore_aggregation: sum\nrequire_pass: secret/small\n",
        ),
        ("include/python3/main.py", "import solution\n"),
        ("include/cpp/lib/helper.h", "// helper\n"),
        ("attachments/tool.py", "print()\n"),
        ("statement/problem.en.md", "Print $n$."),
    ]);
    let preview = stage(&app, &token, archive).await;
    let problem = import(&app, &token, &preview).await;
    let task = config(&app, &token, &problem, "ioi", "task").await;
    let gates: Vec<(&str, f64, Vec<&str>)> = task["subtasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let gates = s["depends_on"].as_array().into_iter().flatten();
            (
                s["name"].as_str().unwrap(),
                s["max_score"].as_f64().unwrap(),
                gates.map(|g| g.as_str().unwrap()).collect(),
            )
        })
        .collect();
    assert_eq!(
        gates,
        [
            ("sample", 0.0, vec![]),
            ("large", 60.0, vec!["small"]),
            ("small", 40.0, vec!["sample"]),
        ],
        "{task}"
    );
    let entry = config(&app, &token, &problem, "standard-languages", "entry-points").await;
    assert_eq!(entry["python3"]["entry_point"], "main.py", "{entry}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cms_task_imports_with_its_groups() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let token = admin(&app).await;
    let archive = zip_of(&[
        (
            "task.yaml",
            "name: add\ntitle: Adding\ntime_limit: 1\nmemory_limit: 256\nn_input: 3\nscore_type: GroupMin\nscore_type_parameters: [[0, 1], [100, 2]]\n",
        ),
        ("input/input0.txt", "1 2\n"),
        ("output/output0.txt", "3\n"),
        ("input/input1.txt", "2 2\n"),
        ("output/output1.txt", "4\n"),
        ("input/input2.txt", "5 5\n"),
        ("output/output2.txt", "10\n"),
        ("statement/statement.md", "Add two numbers."),
    ]);
    let preview = stage(&app, &token, archive).await;
    assert_eq!(preview["format"]["id"], "cms");
    let problem = import(&app, &token, &preview).await;
    assert_eq!(problem["title"], "Adding");
    assert_eq!(problem["checker_format"], "tokens");
    let subtasks = config(&app, &token, &problem, "ioi", "task").await;
    assert_eq!(
        subtasks["subtasks"],
        json!([{"name": "Subtask 2", "scoring_method": "group_min", "max_score": 100.0, "test_cases": ["001", "002"]}])
    );
}

/// A package the format cannot import says why, in the plugin's own words.
#[tokio::test(flavor = "multi_thread")]
async fn a_standard_polygon_package_says_to_build_a_full_one() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let token = admin(&app).await;
    let xml = POLYGON_XML.replace("ASSETS", "");
    let preview = stage(
        &app,
        &token,
        zip_of(&[
            ("problem.xml", xml.as_str()),
            ("tests/01", "1 2\n"),
            ("tests/01.a", "3\n"),
        ]),
    )
    .await;
    assert_eq!(preview["importable"], false);
    assert!(
        note_keys(&preview).contains(&"problem-importers.note.generatedTestsMissing".to_string()),
        "{preview}"
    );
}
