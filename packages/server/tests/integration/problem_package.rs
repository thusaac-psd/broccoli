//! Problem packages: an archive a format plugin reads, previewed and then
//! imported as a problem through the same checks as every other write. The
//! fixture plugin's `planned` format answers the package's own `plan.json`
//! as its plan, so each test writes the plan it needs.

use serde_json::{Value, json};

use crate::common::{TestApp, routes};

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, content) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(content).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// An app that loads the fixture plugins, with a problem type and checker
/// format its problems can name.
async fn app() -> (TestApp, String) {
    let app = TestApp::spawn_with_plugins().await;
    app.state
        .registries
        .evaluator_registry
        .write()
        .await
        .insert(
            "standard".into(),
            server::registry::EvaluatorHandler {
                plugin_id: "stand-in".into(),
                functions: server::registry::EvaluatorFunctions::Direct {
                    function: "noop".into(),
                },
                uses_checker: true,
                samples: broccoli_server_sdk::types::SampleCheck::StdioDiff,
            },
        );
    app.state
        .registries
        .checker_stage_registry
        .write()
        .await
        .insert(
            "exact".into(),
            server::registry::CheckerStageHandlers {
                plugin_id: "stand-in".into(),
                resolve_fn: "noop".into(),
                interpret_fn: "noop".into(),
            },
        );
    let admin = app
        .create_user_with_role("pkg_admin", "password123", "admin")
        .await;
    (app, admin)
}

async fn stage(app: &TestApp, token: &str, archive: Vec<u8>) -> Value {
    let part = reqwest::multipart::Part::bytes(archive)
        .file_name("package.zip")
        .mime_str("application/zip")
        .unwrap();
    let res = app
        .client
        .post(app.url(routes::PROBLEM_PACKAGES))
        .header("Authorization", format!("Bearer {token}"))
        .multipart(reqwest::multipart::Form::new().part("file", part))
        .send()
        .await
        .unwrap();
    let started = crate::common::TestResponse::from_response(res).await;
    assert_eq!(started.status, 202, "{}", started.text);
    let previewed = app.settle_import(started, token).await;
    assert_eq!(previewed.status, 201, "{}", previewed.text);
    previewed.body
}

/// Posts `body` to `path`, which starts an import job, and answers what
/// the job ends with.
async fn post_job(
    app: &TestApp,
    path: &str,
    body: &Value,
    token: &str,
) -> crate::common::TestResponse {
    let started = app.post_with_token(path, body, token).await;
    app.settle_import(started, token).await
}

fn plan() -> Value {
    json!({
        "title": "Fallback",
        "statements": [
            {"language": "en", "title": "Sum", "content": "Look: ![pic](package:img/pic.png)"},
            {"language": "zh-CN", "title": "求和", "content": "中文题面"}
        ],
        "time_limit_ms": 2000,
        "memory_limit_kb": 65536,
        "problem_type": "standard",
        "checker_format": "exact",
        "tests": [
            {"label": "1", "input": "tests/1.in", "output": "tests/1.out", "sample": true, "group": "samples"},
            {"label": "2", "input": "tests/2.in", "output": "tests/2.out", "score": 100, "group": "main"}
        ],
        "attachments": [{"path": "img/pic.png", "filename": "pic.png"}],
        "additional_files": [{"path": "grader.h", "language": "cpp", "filename": "grader.h"}],
        "configs": [
            {"plugin": "server-plugin", "namespace": "packaged", "config": {
                "source": {"$package_text": "texts/source.txt"},
                "blob": {"$package_blob": "texts/source.txt"}
            }},
            {"plugin": "nobody", "namespace": "anything", "config": {}}
        ]
    })
}

/// The package of `plan`, every file inside one top-level folder.
fn package(plan: &Value) -> Vec<u8> {
    let plan = plan.to_string();
    zip_of(&[
        ("pkg/plan.json", plan.as_bytes()),
        ("pkg/tests/1.in", b"1 2\n"),
        ("pkg/tests/1.out", b"3\n"),
        ("pkg/tests/2.in", b"5 5\n"),
        ("pkg/tests/2.out", b"10\n"),
        ("pkg/img/pic.png", b"\x89PNG\r\n\x1a\n"),
        ("pkg/texts/source.txt", b"int main() {}\n"),
        ("pkg/grader.h", b"#pragma once\n"),
    ])
}

fn note_keys(preview: &Value) -> Vec<&str> {
    preview["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["key"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn a_package_previews_then_imports_as_a_problem() {
    let (app, admin) = app().await;

    let formats = app
        .get_with_token(&format!("{}/formats", routes::PROBLEM_PACKAGES), &admin)
        .await;
    assert_eq!(formats.status, 200, "{}", formats.text);
    assert!(
        formats.body["formats"]
            .as_array()
            .unwrap()
            .contains(&json!({"plugin_id": "server-plugin", "id": "planned"})),
        "{}",
        formats.body
    );

    let preview = stage(&app, &admin, package(&plan())).await;
    assert_eq!(
        preview["format"],
        json!({"plugin_id": "server-plugin", "id": "planned"}),
        "{preview}"
    );
    assert_eq!(preview["importable"], true, "{preview}");
    assert_eq!(preview["test_count"], 2);
    assert_eq!(preview["sample_count"], 1);
    assert_eq!(
        preview["test_groups"],
        json!([
            {"name": "samples", "tests": 1, "samples": 1, "score": 0},
            {"name": "main", "tests": 1, "samples": 0, "score": 100}
        ])
    );
    assert_eq!(
        preview["configs"],
        json!([
            {"plugin_id": "server-plugin", "namespace": "packaged", "applied": true},
            {"plugin_id": "nobody", "namespace": "anything", "applied": false}
        ])
    );
    // The format saw the package from inside its folder: every file listed,
    // and the text of the ones it reads.
    let files_note = preview["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["key"] == "server-plugin.files")
        .unwrap_or_else(|| panic!("{preview}"));
    assert_eq!(files_note["source"], "server-plugin");
    assert_eq!(files_note["params"]["files"], "8");
    assert_eq!(files_note["params"]["texts"], "plan.json,texts/source.txt");
    assert!(
        note_keys(&preview).contains(&"packageImport.note.configNotApplied"),
        "{preview}"
    );
    let package = preview["package"].as_str().unwrap().to_string();

    // Read again, it answers the same.
    let again = post_job(
        &app,
        &routes::problem_package_preview(&package),
        &json!({}),
        &admin,
    )
    .await;
    assert_eq!(again.status, 201, "{}", again.text);
    assert_eq!(again.body, preview);

    let imported = post_job(
        &app,
        &routes::problem_package_import(&package),
        &json!({"statement_language": "en", "default_contest_type": "standard"}),
        &admin,
    )
    .await;
    assert_eq!(imported.status, 201, "{}", imported.text);
    let problem = &imported.body;
    let problem_id = problem["id"].as_i64().unwrap() as i32;
    assert_eq!(problem["title"], "Sum");
    assert_eq!(problem["time_limit"], 2000);
    assert_eq!(problem["memory_limit"], 65536);
    assert_eq!(problem["checker_format"], "exact");

    let attachments = app
        .get_with_token(&routes::attachments(problem_id), &admin)
        .await;
    assert_eq!(attachments.status, 200, "{}", attachments.text);
    let attachment = &attachments.body["attachments"][0];
    assert_eq!(attachment["filename"], "pic.png");
    // The statement links the attachment it was stored as.
    let content = problem["content"].as_str().unwrap();
    assert_eq!(
        content,
        format!(
            "Look: ![pic](/api/v1/problems/{problem_id}/attachments/{})",
            attachment["id"].as_str().unwrap()
        )
    );

    let tests = app
        .get_with_token(&routes::test_cases(problem_id), &admin)
        .await;
    assert_eq!(tests.status, 200, "{}", tests.text);
    let tests = tests.body["data"]
        .as_array()
        .unwrap_or_else(|| panic!("{}", tests.body));
    let summary: Vec<Value> = tests
        .iter()
        .map(|t| json!([t["label"], t["is_sample"], t["score"], t["description"]]))
        .collect();
    assert_eq!(
        summary,
        [json!(["1", true, 0, null]), json!(["2", false, 100, null])],
        "a description is shown to contestants, so a test's group is not one"
    );

    let files = app
        .get_with_token(&routes::additional_files(problem_id), &admin)
        .await;
    assert_eq!(files.status, 200, "{}", files.text);
    assert_eq!(files.body["files"][0]["path"], "grader.h", "{}", files.body);
    assert_eq!(files.body["files"][0]["language"], "cpp");

    let config = app
        .get_with_token(
            &routes::problem_config_ns(problem_id, "server-plugin", "packaged"),
            &admin,
        )
        .await;
    assert_eq!(config.status, 200, "{}", config.text);
    assert_eq!(config.body["config"]["source"], "int main() {}\n");
    let blob = config.body["config"]["blob"].as_str().unwrap();
    assert_eq!(blob.len(), 64, "a content hash: {blob}");

    // The other statement's language picks its title and text.
    let chinese = post_job(
        &app,
        &routes::problem_package_import(&package),
        &json!({"statement_language": "zh-CN", "default_contest_type": "standard"}),
        &admin,
    )
    .await;
    assert_eq!(chinese.status, 201, "{}", chinese.text);
    assert_eq!(chinese.body["title"], "求和");
    assert_eq!(chinese.body["content"], "中文题面");
}

#[tokio::test]
async fn a_package_missing_a_file_it_names_cannot_import() {
    let (app, admin) = app().await;
    let mut plan = plan();
    plan["tests"][1]["input"] = json!("tests/9.in");
    let preview = stage(&app, &admin, package(&plan)).await;
    assert_eq!(preview["importable"], false, "{preview}");
    let missing = &preview["notes"][0];
    assert_eq!(
        missing["key"], "packageImport.note.missingFile",
        "{preview}"
    );
    assert_eq!(missing["level"], "error");
    assert_eq!(missing["params"]["path"], "tests/9.in");

    let res = post_job(
        &app,
        &routes::problem_package_import(preview["package"].as_str().unwrap()),
        &json!({"default_contest_type": "standard"}),
        &admin,
    )
    .await;
    assert_eq!(res.status, 400, "{}", res.text);
}

#[tokio::test]
async fn a_setting_its_plugin_refuses_imports_nothing() {
    let (app, admin) = app().await;
    let mut plan = plan();
    plan["configs"] = json!([
        {"plugin": "server-plugin", "namespace": "checked", "config": {"refuse": true}}
    ]);
    let preview = stage(&app, &admin, package(&plan)).await;
    // The schema takes it; the plugin's own check refuses it, and the
    // preview says so before anything is written.
    assert_eq!(preview["importable"], false, "{preview}");
    let note = &preview["notes"][0];
    assert_eq!(note["key"], "packageImport.note.configRefused", "{preview}");
    assert_eq!(note["params"]["message"], "refused by the plugin");
    let before = app.get_with_token(routes::PROBLEMS, &admin).await.body["total"].clone();

    let res = post_job(
        &app,
        &routes::problem_package_import(preview["package"].as_str().unwrap()),
        &json!({"default_contest_type": "standard"}),
        &admin,
    )
    .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(res.body["code"], "VALIDATION_ERROR", "{}", res.text);
    let after = app.get_with_token(routes::PROBLEMS, &admin).await.body["total"].clone();
    assert_eq!(before, after, "the refused import left no problem behind");
}

/// What a plugin finds missing without refusing it is a warning, and the
/// problem imports with its config issue for the setter to fix.
#[tokio::test]
async fn a_setting_its_plugin_finds_an_issue_with_imports_with_it() {
    let (app, admin) = app().await;
    let mut plan = plan();
    plan["configs"] = json!([
        {"plugin": "server-plugin", "namespace": "checked", "config": {"needs_tests": 3}}
    ]);
    let preview = stage(&app, &admin, package(&plan)).await;
    assert_eq!(preview["importable"], true, "{preview}");
    let note = &preview["notes"][0];
    assert_eq!(note["key"], "packageImport.note.configIssue", "{preview}");
    assert_eq!(note["level"], "warning");
    // The plugin saw the package's own two tests.
    assert_eq!(note["params"]["message"], "2 of 3 tests");

    let res = import(&app, &admin, &preview).await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(res.body["title"], "Sum");
}

#[tokio::test]
async fn titles_and_points_past_the_limits_cannot_import() {
    let (app, admin) = app().await;
    let mut plan = plan();
    plan["statements"][1]["title"] = json!("长".repeat(257));
    plan["tests"][1]["score"] = json!(10_001);
    let preview = stage(&app, &admin, package(&plan)).await;
    assert_eq!(preview["importable"], false, "{preview}");
    let keys = note_keys(&preview);
    for key in ["packageImport.note.badTitle", "packageImport.note.badScore"] {
        assert!(keys.contains(&key), "{keys:?}");
    }
}

#[tokio::test]
async fn a_setting_its_schema_refuses_is_an_error_in_the_preview() {
    let (app, admin) = app().await;
    let mut plan = plan();
    plan["configs"] = json!([
        {"plugin": "server-plugin", "namespace": "checked", "config": {"refuse": "yes"}}
    ]);
    let preview = stage(&app, &admin, package(&plan)).await;
    assert_eq!(preview["importable"], false, "{preview}");
    assert_eq!(
        preview["notes"][0]["key"], "packageImport.note.configRefused",
        "{preview}"
    );
    assert_eq!(preview["notes"][0]["params"]["path"], "refuse");
}

#[tokio::test]
async fn an_archive_no_format_recognizes_says_so() {
    let (app, admin) = app().await;
    let preview = stage(&app, &admin, zip_of(&[("README.md", b"hello")])).await;
    assert_eq!(preview["format"], Value::Null);
    assert_eq!(preview["candidates"], json!([]));
    assert_eq!(preview["importable"], false);
    assert_eq!(
        note_keys(&preview),
        ["packageImport.note.unrecognized"],
        "{preview}"
    );
}

#[tokio::test]
async fn only_a_problem_creator_stages_packages_and_only_zip_archives() {
    let (app, admin) = app().await;
    let contestant = app
        .create_authenticated_user("pkg_contestant", "password123")
        .await;
    let part = reqwest::multipart::Part::bytes(package(&plan())).file_name("p.zip");
    let res = app
        .client
        .post(app.url(routes::PROBLEM_PACKAGES))
        .header("Authorization", format!("Bearer {contestant}"))
        .multipart(reqwest::multipart::Form::new().part("file", part))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 403);

    let part = reqwest::multipart::Part::bytes(b"not a zip".to_vec()).file_name("p.zip");
    let res = app
        .client
        .post(app.url(routes::PROBLEM_PACKAGES))
        .header("Authorization", format!("Bearer {admin}"))
        .multipart(reqwest::multipart::Form::new().part("file", part))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 400);

    let res = post_job(
        &app,
        &routes::problem_package_preview(&"0".repeat(64)),
        &json!({}),
        &admin,
    )
    .await;
    assert_eq!(res.status, 404, "{}", res.text);
}

/// Imports `preview`'s package with no choices but the practice rules.
async fn import(app: &TestApp, token: &str, preview: &Value) -> crate::common::TestResponse {
    post_job(
        app,
        &routes::problem_package_import(preview["package"].as_str().unwrap()),
        &json!({"default_contest_type": "standard"}),
        token,
    )
    .await
}

#[tokio::test]
async fn a_staged_package_is_only_its_stager_s() {
    let (app, admin) = app().await;
    let other = app
        .create_user_with_role("pkg_admin_2", "password123", "admin")
        .await;
    let preview = stage(&app, &admin, package(&plan())).await;
    let name = preview["package"].as_str().unwrap();

    // Another setter cannot read or import it by its name, nor any stored
    // archive by its bare content hash.
    let res = post_job(
        &app,
        &routes::problem_package_preview(name),
        &json!({}),
        &other,
    )
    .await;
    assert_eq!(res.status, 404, "{}", res.text);
    assert_eq!(import(&app, &other, &preview).await.status, 404);
    let hash = name.split('.').next().unwrap();
    let res = post_job(
        &app,
        &routes::problem_package_preview(hash),
        &json!({}),
        &admin,
    )
    .await;
    assert_eq!(res.status, 404, "{}", res.text);

    let res = post_job(
        &app,
        &routes::problem_package_preview(name),
        &json!({}),
        &admin,
    )
    .await;
    assert_eq!(res.status, 201, "{}", res.text);
}

#[tokio::test]
async fn a_package_without_a_statement_imports() {
    let (app, admin) = app().await;
    let mut plan = plan();
    plan["statements"] = json!([]);
    let preview = stage(&app, &admin, package(&plan)).await;
    assert_eq!(preview["importable"], true, "{preview}");
    let res = import(&app, &admin, &preview).await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(res.body["title"], "Fallback");
    assert!(!res.body["content"].as_str().unwrap().trim().is_empty());
}

#[tokio::test]
async fn limits_beyond_the_server_s_are_brought_within_them() {
    let (app, admin) = app().await;
    let mut plan = plan();
    plan["time_limit_ms"] = json!(60_000);
    plan["memory_limit_kb"] = json!(2_097_152);
    let preview = stage(&app, &admin, package(&plan)).await;
    assert_eq!(preview["importable"], true, "{preview}");
    assert_eq!(preview["time_limit_ms"], 30_000, "{preview}");
    assert_eq!(preview["memory_limit_kb"], 1_048_576, "{preview}");
    let keys = note_keys(&preview);
    assert!(
        keys.contains(&"packageImport.note.timeLimitLowered"),
        "{keys:?}"
    );
    assert!(
        keys.contains(&"packageImport.note.memoryLimitLowered"),
        "{keys:?}"
    );
    let res = import(&app, &admin, &preview).await;
    assert_eq!(res.status, 201, "{}", res.text);
    assert_eq!(res.body["time_limit"], 30_000);
    assert_eq!(res.body["memory_limit"], 1_048_576);
}

#[tokio::test]
async fn two_files_under_one_name_cannot_import() {
    let (app, admin) = app().await;
    let mut plan = plan();
    plan["attachments"] = json!([
        {"path": "img/pic.png", "filename": "pic.png"},
        {"path": "grader.h", "filename": "pic.png"}
    ]);
    plan["additional_files"] = json!([
        {"path": "grader.h", "language": "cpp", "filename": "grader.h"},
        {"path": "texts/source.txt", "language": "cpp", "filename": "grader.h"},
        {"path": "grader.h", "language": "no such language!", "filename": "x.h"}
    ]);
    let preview = stage(&app, &admin, package(&plan)).await;
    assert_eq!(preview["importable"], false, "{preview}");
    let keys = note_keys(&preview);
    assert_eq!(
        keys.iter()
            .filter(|k| **k == "packageImport.note.duplicateFilename")
            .count(),
        2,
        "{keys:?}"
    );
    assert!(keys.contains(&"packageImport.note.badLanguage"), "{keys:?}");
    assert_eq!(import(&app, &admin, &preview).await.status, 400);
}

#[tokio::test]
async fn statement_links_replace_only_the_file_they_name() {
    let (app, admin) = app().await;
    let mut plan = plan();
    plan["statements"] = json!([
        {"language": "en", "title": "Sum", "content": "![a](package:img/pic.png) ![b](package:img/pic.png.bak)"}
    ]);
    let preview = stage(&app, &admin, package(&plan)).await;
    let res = import(&app, &admin, &preview).await;
    assert_eq!(res.status, 201, "{}", res.text);
    let content = res.body["content"].as_str().unwrap();
    assert!(content.contains("](package:img/pic.png.bak)"), "{content}");
    assert!(!content.contains("](package:img/pic.png)"), "{content}");
}
