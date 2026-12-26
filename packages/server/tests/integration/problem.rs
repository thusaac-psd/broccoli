use serde_json::json;

use crate::common::{TestApp, routes};

fn build_zip(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;
    let buf = Vec::new();
    let cursor = std::io::Cursor::new(buf);
    let mut writer = zip::ZipWriter::new(cursor);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, content) in files {
        writer.start_file(*name, options).expect("zip start_file");
        writer.write_all(content.as_bytes()).expect("zip write_all");
    }
    let cursor = writer.finish().expect("zip finish");
    cursor.into_inner()
}

async fn setup_problem_with_test_case(app: &TestApp, token: &str, label: &str) -> i32 {
    let pid = app.create_problem(token, "Merge Strategy Test").await;
    let res = app
        .post_with_token(
            &routes::test_cases(pid),
            &json!({
                "input": "original_in",
                "expected_output": "original_out",
                "score": 10,
                "is_sample": false,
                "label": label
            }),
            token,
        )
        .await;
    assert_eq!(res.status, 201);
    assert_eq!(res.body["position"], 0);
    pid
}

async fn insert_submission_for_problem(app: &TestApp, problem_id: i32) {
    use sea_orm::{ActiveModelTrait, Set};
    use server::entity::submission;

    let files = serde_json::json!([{"filename": "main.cpp", "content": "int main() {}"}]);
    let sub = submission::ActiveModel {
        contest_type: Set("standard".into()),
        problem_id: Set(problem_id),
        user_id: Set(1),
        language: Set("cpp".into()),
        files: Set(files),
        status: Set(common::SubmissionStatus::Pending),
        created_at: Set(chrono::Utc::now()),
        ..Default::default()
    };
    sub.insert(&app.db).await.expect("insert submission");
}

async fn insert_contest_association_for_problem(app: &TestApp, problem_id: i32) {
    use sea_orm::{ActiveModelTrait, Set};
    use server::entity::{contest, contest_problem};

    let now = chrono::Utc::now();
    let c = contest::ActiveModel {
        title: Set("Test Contest".into()),
        description: Set("A test contest".into()),
        activate_time: Set(Some(now)),
        start_time: Set(now),
        end_time: Set(now + chrono::Duration::hours(3)),
        is_public: Set(false),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };
    let contest_model = c.insert(&app.db).await.expect("insert contest");

    let cp = contest_problem::ActiveModel {
        contest_id: Set(contest_model.id),
        problem_id: Set(problem_id),
        label: Set("A".into()),
        position: Set(0),
    };
    cp.insert(&app.db).await.expect("insert contest_problem");
}

mod problem_creation {
    use super::*;

    #[tokio::test]
    async fn admin_can_create_a_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin1", "password123", "admin")
            .await;

        let res = app
            .post_with_token(
                routes::PROBLEMS,
                &json!({
                    "title": "Two Sum",
                    "content": "Find two numbers that sum to target.",
                    "time_limit": 1000,
                    "memory_limit": 262144,
                    "problem_type": "standard",
                    "default_contest_type": "standard"
                }),
                &token,
            )
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["title"], "Two Sum");
        assert!(res.body["id"].is_number());
        assert!(res.body["created_at"].is_string());
        assert!(res.body["updated_at"].is_string());
    }

    #[tokio::test]
    async fn problem_setter_can_create_a_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("setter1", "password123", "problem_setter")
            .await;

        let res = app
            .post_with_token(
                routes::PROBLEMS,
                &json!({
                    "title": "Array Max",
                    "content": "Find the maximum.",
                    "time_limit": 2000,
                    "memory_limit": 131072,
                    "problem_type": "standard",
                    "default_contest_type": "standard"
                }),
                &token,
            )
            .await;

        assert_eq!(res.status, 201);
    }

    #[tokio::test]
    async fn create_problem_requires_an_explicit_contest_type() {
        // No server-side default: a "first registered" pick depends on plugin
        // names and once landed practice judging on a tournament format.
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_ct_required", "password123", "admin")
            .await;
        let body = |extra: serde_json::Value| {
            let mut b = json!({
                "title": "No Contest Type",
                "content": "x",
                "time_limit": 1000,
                "memory_limit": 262144,
                "problem_type": "standard"
            });
            b.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            b
        };

        let missing = app
            .post_with_token(routes::PROBLEMS, &body(json!({})), &token)
            .await;
        assert_eq!(missing.status, 400, "missing type: {}", missing.text);

        let empty = app
            .post_with_token(
                routes::PROBLEMS,
                &body(json!({"default_contest_type": ""})),
                &token,
            )
            .await;
        assert_eq!(empty.status, 400, "empty type: {}", empty.text);

        let ok = app
            .post_with_token(
                routes::PROBLEMS,
                &body(json!({"default_contest_type": "standard"})),
                &token,
            )
            .await;
        assert_eq!(ok.status, 201, "explicit type: {}", ok.text);
        assert_eq!(ok.body["default_contest_type"], "standard");
    }

    #[tokio::test]
    async fn create_problem_requires_an_explicit_problem_type() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_pt_required", "password123", "admin")
            .await;
        let body = |problem_type: Option<&str>| {
            let mut value = json!({
                "title": "Explicit Evaluator",
                "content": "x",
                "time_limit": 1000,
                "memory_limit": 262144,
                "default_contest_type": "standard"
            });
            if let Some(problem_type) = problem_type {
                value["problem_type"] = json!(problem_type);
            }
            value
        };

        let missing = app
            .post_with_token(routes::PROBLEMS, &body(None), &token)
            .await;
        assert_eq!(missing.status, 400, "missing type: {}", missing.text);

        let empty = app
            .post_with_token(routes::PROBLEMS, &body(Some("")), &token)
            .await;
        assert_eq!(empty.status, 400, "empty type: {}", empty.text);

        let valid = app
            .post_with_token(routes::PROBLEMS, &body(Some("standard")), &token)
            .await;
        assert_eq!(valid.status, 201, "explicit type: {}", valid.text);
        assert_eq!(valid.body["problem_type"], "standard");
    }

    #[tokio::test]
    async fn contestant_cannot_create_a_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("contestant1", "password123", "contestant")
            .await;

        let res = app
            .post_with_token(
                routes::PROBLEMS,
                &json!({
                    "title": "Nope",
                    "content": "Should fail.",
                    "time_limit": 1000,
                    "memory_limit": 262144,
                    "problem_type": "standard",
                    "default_contest_type": "standard"
                }),
                &token,
            )
            .await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn cannot_create_a_problem_with_invalid_data() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin2", "password123", "admin")
            .await;

        let res = app
            .post_with_token(
                routes::PROBLEMS,
                &json!({
                    "title": "   ",
                    "content": "Some content",
                    "time_limit": 1000,
                    "memory_limit": 262144,
                    "problem_type": "standard",
                    "default_contest_type": "standard"
                }),
                &token,
            )
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");

        let res = app
            .post_with_token(
                routes::PROBLEMS,
                &json!({
                    "title": "Valid",
                    "content": "Some content",
                    "time_limit": 0,
                    "memory_limit": 262144,
                    "problem_type": "standard",
                    "default_contest_type": "standard"
                }),
                &token,
            )
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn create_problem_trims_title_whitespace() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin47", "password123", "admin")
            .await;

        let res = app
            .post_with_token(
                routes::PROBLEMS,
                &json!({
                    "title": "  Padded Title  ",
                    "content": "Some content",
                    "time_limit": 1000,
                    "memory_limit": 262144,
                    "problem_type": "standard",
                    "default_contest_type": "standard"
                }),
                &token,
            )
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["title"], "Padded Title");
    }
}

mod problem_listing {
    use super::*;

    #[tokio::test]
    async fn list_returns_paginated_results() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin3", "password123", "admin")
            .await;

        for i in 0..3 {
            app.post_with_token(
                routes::PROBLEMS,
                &json!({
                    "title": format!("Problem {i}"),
                    "content": "Content",
                    "time_limit": 1000,
                    "memory_limit": 262144,
                    "problem_type": "standard",
                    "default_contest_type": "standard"
                }),
                &token,
            )
            .await;
        }

        let res = app
            .get_with_token(&format!("{}?per_page=2", routes::PROBLEMS), &token)
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["data"].as_array().unwrap().len(), 2);
        assert_eq!(res.body["pagination"]["total"], 3);
        assert_eq!(res.body["pagination"]["total_pages"], 2);
    }

    #[tokio::test]
    async fn list_can_filter_problems_by_title_search() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin4", "password123", "admin")
            .await;

        app.post_with_token(
            routes::PROBLEMS,
            &json!({
                "title": "Binary Search",
                "content": "Implement binary search.",
                "time_limit": 1000,
                "memory_limit": 262144,
                "problem_type": "standard",
                "default_contest_type": "standard"
            }),
            &token,
        )
        .await;

        app.post_with_token(
            routes::PROBLEMS,
            &json!({
                "title": "Two Sum",
                "content": "Find pairs.",
                "time_limit": 1000,
                "memory_limit": 262144,
                "problem_type": "standard",
                "default_contest_type": "standard"
            }),
            &token,
        )
        .await;

        let res = app
            .get_with_token(&format!("{}?search=binary", routes::PROBLEMS), &token)
            .await;

        assert_eq!(res.status, 200);
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0]["title"], "Binary Search");
    }

    #[tokio::test]
    async fn search_escapes_like_wildcard_characters() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin30", "password123", "admin")
            .await;

        app.post_with_token(
            routes::PROBLEMS,
            &json!({
                "title": "100% Done",
                "content": "Content",
                "time_limit": 1000,
                "memory_limit": 262144,
                "problem_type": "standard",
                "default_contest_type": "standard"
            }),
            &token,
        )
        .await;

        app.post_with_token(
            routes::PROBLEMS,
            &json!({
                "title": "Totally Different",
                "content": "Content",
                "time_limit": 1000,
                "memory_limit": 262144,
                "problem_type": "standard",
                "default_contest_type": "standard"
            }),
            &token,
        )
        .await;

        let res = app
            .get_with_token(&format!("{}?search=100%25", routes::PROBLEMS), &token)
            .await;

        assert_eq!(res.status, 200);
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0]["title"], "100% Done");
    }

    #[tokio::test]
    async fn list_rejects_invalid_sort_by() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin31", "password123", "admin")
            .await;

        let res = app
            .get_with_token(&format!("{}?sort_by=nonexistent", routes::PROBLEMS), &token)
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    /// Problems with one title page in id order, in the direction asked,
    /// so a page never repeats or skips one.
    #[tokio::test]
    async fn problems_with_one_title_page_in_id_order() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_ties", "password123", "admin")
            .await;
        let mut ids = Vec::new();
        for _ in 0..4 {
            ids.push(app.create_problem(&token, "Same title").await);
        }
        for order in ["asc", "desc"] {
            let mut listed = Vec::new();
            for page in 1..=2 {
                let res = app
                    .get_with_token(
                        &format!(
                            "{}?sort_by=title&sort_order={order}&per_page=2&page={page}",
                            routes::PROBLEMS
                        ),
                        &token,
                    )
                    .await;
                assert_eq!(res.status, 200, "{}", res.text);
                for row in res.body["data"].as_array().unwrap() {
                    listed.push(row["id"].as_i64().unwrap() as i32);
                }
            }
            let mut expected = ids.clone();
            if order == "desc" {
                expected.reverse();
            }
            assert_eq!(listed, expected, "{order}");
        }
    }

    #[tokio::test]
    async fn list_can_sort_problems_by_title() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin5", "password123", "admin")
            .await;

        app.post_with_token(
            routes::PROBLEMS,
            &json!({
                "title": "Zebra",
                "content": "Z problem.",
                "time_limit": 1000,
                "memory_limit": 262144,
                "problem_type": "standard",
                "default_contest_type": "standard"
            }),
            &token,
        )
        .await;

        app.post_with_token(
            routes::PROBLEMS,
            &json!({
                "title": "Apple",
                "content": "A problem.",
                "time_limit": 1000,
                "memory_limit": 262144,
                "problem_type": "standard",
                "default_contest_type": "standard"
            }),
            &token,
        )
        .await;

        let res = app
            .get_with_token(
                &format!("{}?sort_by=title&sort_order=asc", routes::PROBLEMS),
                &token,
            )
            .await;

        assert_eq!(res.status, 200);
        let data = res.body["data"].as_array().unwrap();
        assert_eq!(data[0]["title"], "Apple");
        assert_eq!(data[1]["title"], "Zebra");
    }

    /// Who runs a contest picks its problems from the list without being
    /// allowed to change them.
    #[tokio::test]
    async fn a_judge_lists_the_problems_to_pick_from() {
        let app = TestApp::spawn().await;
        let judge = app
            .create_user_with_role("list_judge", "password123", "judge")
            .await;

        let res = app.get_with_token(routes::PROBLEMS, &judge).await;

        assert_eq!(res.status, 200, "{}", res.text);
    }

    #[tokio::test]
    async fn contestant_cannot_list_problems() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("contestant2", "password123", "contestant")
            .await;

        let res = app.get_with_token(routes::PROBLEMS, &token).await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }
}

mod problem_detail {
    use super::*;

    #[tokio::test]
    async fn can_retrieve_a_problem_with_full_content() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin7", "password123", "admin")
            .await;

        let id = app.create_problem(&token, "Test Problem").await;

        let res = app.get_with_token(&routes::problem(id), &token).await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["id"], id);
        assert!(
            res.body["content"].is_string(),
            "Detail should include content"
        );
    }

    #[tokio::test]
    async fn cannot_retrieve_a_nonexistent_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin8", "password123", "admin")
            .await;

        let res = app.get_with_token(&routes::problem(99999), &token).await;

        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }
}

mod problem_update {
    use super::*;

    #[tokio::test]
    async fn can_partially_update_a_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin9", "password123", "admin")
            .await;

        let id = app.create_problem(&token, "Test Problem").await;

        let res = app
            .patch_with_token(
                &routes::problem(id),
                &json!({ "title": "Updated Title" }),
                &token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["title"], "Updated Title");
        assert_eq!(res.body["time_limit"], 1000);
    }

    #[tokio::test]
    async fn cannot_update_a_nonexistent_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin37", "password123", "admin")
            .await;

        let res = app
            .patch_with_token(
                &routes::problem(99999),
                &json!({ "title": "Ghost" }),
                &token,
            )
            .await;

        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn contestant_cannot_update_a_problem() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin10", "password123", "admin")
            .await;
        let contestant_token = app
            .create_user_with_role("contestant3", "password123", "contestant")
            .await;

        let id = app.create_problem(&admin_token, "Test Problem").await;

        let res = app
            .patch_with_token(
                &routes::problem(id),
                &json!({ "title": "Hacked" }),
                &contestant_token,
            )
            .await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn empty_patch_body_returns_unchanged_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin45", "password123", "admin")
            .await;

        let id = app.create_problem(&token, "Test Problem").await;

        let original = app.get_with_token(&routes::problem(id), &token).await;
        assert_eq!(original.status, 200);

        let res = app
            .patch_with_token(&routes::problem(id), &json!({}), &token)
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["title"], original.body["title"]);
        assert_eq!(res.body["time_limit"], original.body["time_limit"]);
        assert_eq!(res.body["updated_at"], original.body["updated_at"]);
    }
}

mod problem_deletion {
    use super::*;

    #[tokio::test]
    async fn admin_can_delete_a_problem_and_its_test_cases() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin11", "password123", "admin")
            .await;

        let id = app.create_problem(&token, "Test Problem").await;
        app.create_test_case(id, &token).await;

        let res = app.delete_with_token(&routes::problem(id), &token).await;

        assert_eq!(res.status, 204);

        let get_res = app.get_with_token(&routes::problem(id), &token).await;
        assert_eq!(get_res.status, 404);
    }

    #[tokio::test]
    async fn problem_setter_cannot_delete_a_problem() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin12", "password123", "admin")
            .await;
        let setter_token = app
            .create_user_with_role("setter2", "password123", "problem_setter")
            .await;

        let id = app.create_problem(&admin_token, "Test Problem").await;

        let res = app
            .delete_with_token(&routes::problem(id), &setter_token)
            .await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn cannot_delete_a_nonexistent_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin36", "password123", "admin")
            .await;

        let res = app.delete_with_token(&routes::problem(99999), &token).await;

        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn can_soft_delete_a_problem_that_has_submissions() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin13", "password123", "admin")
            .await;

        let id = app.create_problem(&token, "Test Problem").await;
        insert_submission_for_problem(&app, id).await;

        let res = app.delete_with_token(&routes::problem(id), &token).await;

        assert_eq!(res.status, 204);
    }

    #[tokio::test]
    async fn cannot_delete_a_problem_associated_with_a_contest() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin46", "password123", "admin")
            .await;

        let id = app.create_problem(&token, "Test Problem").await;
        insert_contest_association_for_problem(&app, id).await;

        let res = app.delete_with_token(&routes::problem(id), &token).await;

        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "CONFLICT");
    }

    #[tokio::test]
    async fn soft_deleted_problem_cannot_create_new_test_case() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_softdel_problem", "password123", "admin")
            .await;

        let id = app.create_problem(&token, "Soft Deleted Problem").await;

        let delete_res = app.delete_with_token(&routes::problem(id), &token).await;
        assert_eq!(delete_res.status, 204);

        let create_tc_res = app
            .post_with_token(
                &routes::test_cases(id),
                &json!({
                    "input": "1 2",
                    "expected_output": "3",
                    "score": 10,
                    "is_sample": false,
                    "label": "tc_soft_deleted"
                }),
                &token,
            )
            .await;

        assert_eq!(create_tc_res.status, 404);
        assert_eq!(create_tc_res.body["code"], "NOT_FOUND");
    }
}

mod test_case_creation {
    use super::*;

    #[tokio::test]
    async fn can_create_a_test_case_for_a_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin14", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "3\n1 2 3",
                    "expected_output": "6",
                    "score": 10,
                    "is_sample": true,
                    "label": "sample_01"
                }),
                &token,
            )
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["score"], 10);
        assert_eq!(res.body["is_sample"], true);
        assert_eq!(res.body["problem_id"], pid);
    }

    #[tokio::test]
    async fn can_create_test_case_with_large_input_file_contents() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_large_testcase_input", "password123", "admin")
            .await;

        let pid = app
            .create_problem(&token, "Large Single Test Case Problem")
            .await;
        let large_input = String::from_utf8(vec![b'x'; 1_048_576 + 123])
            .expect("ASCII input should be valid UTF-8");

        let res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": large_input,
                    "expected_output": "ok",
                    "score": 10,
                    "is_sample": false,
                    "label": "large_input"
                }),
                &token,
            )
            .await;

        assert_eq!(res.status, 201, "response body: {}", res.body);
        assert_eq!(res.body["label"], "large_input");
        assert_eq!(res.body["input"]["text"], large_input);
        assert_eq!(res.body["input_size"], large_input.len());
        // A truncated body's preview is the first 100 chars plus a "..." marker
        // (see `truncate_preview`); the 100-char core is a genuine prefix.
        let input_preview = res.body["input_preview"].as_str().unwrap();
        let core = input_preview
            .strip_suffix("...")
            .expect("truncated preview is marked");
        assert_eq!(core.chars().count(), 100);
        assert!(large_input.starts_with(core));

        let tc_id = res.id();
        let get_res = app
            .get_with_token(&routes::test_case(pid, tc_id), &token)
            .await;
        assert_eq!(get_res.status, 200, "get body: {}", get_res.body);
        assert_eq!(get_res.body["input"]["text"], large_input);
        assert_eq!(get_res.body["expected_output"]["text"], "ok");

        let list_res = app.get_with_token(&routes::test_cases(pid), &token).await;
        assert_eq!(list_res.status, 200, "list body: {}", list_res.body);
        let list_preview = list_res.body["data"][0]["input_preview"].as_str().unwrap();
        let list_core = list_preview
            .strip_suffix("...")
            .expect("truncated preview is marked");
        assert_eq!(list_core.chars().count(), 100);
        assert!(large_input.starts_with(list_core));
    }

    #[tokio::test]
    async fn create_defaults_label_to_position_when_omitted() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_tc_default_label", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Default Label Problem").await;

        let res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "3\n1 2 3",
                    "expected_output": "6",
                    "score": 10,
                    "is_sample": true
                }),
                &token,
            )
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["position"], 0);
        assert_eq!(res.body["label"], "0");
    }

    #[tokio::test]
    async fn cannot_create_a_test_case_for_a_nonexistent_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin17", "password123", "admin")
            .await;

        let res = app
            .post_with_token(
                &routes::test_cases(99999),
                &json!({
                    "input": "1",
                    "expected_output": "1",
                    "score": 0,
                    "is_sample": false,
                    "label": "tc_01"
                }),
                &token,
            )
            .await;

        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn rejects_test_case_with_negative_score() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin40", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "1",
                    "expected_output": "1",
                    "score": -1,
                    "is_sample": false,
                    "label": "tc_neg"
                }),
                &token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn rejects_test_case_with_negative_position() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin42", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "1",
                    "expected_output": "1",
                    "score": 5,
                    "is_sample": false,
                    "position": -1,
                    "label": "tc_pos"
                }),
                &token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn position_is_auto_assigned_when_omitted() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin24", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let res1 = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "1",
                    "expected_output": "1",
                    "score": 5,
                    "is_sample": true,
                    "label": "tc_01"
                }),
                &token,
            )
            .await;
        let res2 = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "2",
                    "expected_output": "2",
                    "score": 5,
                    "is_sample": false,
                    "label": "tc_02"
                }),
                &token,
            )
            .await;

        let pos1 = res1.body["position"].as_i64().unwrap();
        let pos2 = res2.body["position"].as_i64().unwrap();
        assert!(
            pos2 > pos1,
            "Second test case should have a higher position"
        );
    }

    #[tokio::test]
    async fn rejects_duplicate_label_within_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_tc_dup_create", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Duplicate Label Problem").await;

        let first = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "1",
                    "expected_output": "1",
                    "score": 10,
                    "is_sample": false,
                    "label": "dup_label"
                }),
                &token,
            )
            .await;
        assert_eq!(first.status, 201);

        let second = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "2",
                    "expected_output": "2",
                    "score": 10,
                    "is_sample": false,
                    "label": "dup_label"
                }),
                &token,
            )
            .await;

        assert_eq!(second.status, 409);
        assert_eq!(second.body["code"], "CONFLICT");
    }
}

mod test_case_listing {
    use super::*;

    /// A problem's test cases are listed a page at a time, in position
    /// order, and found by label or description.
    #[tokio::test]
    async fn test_cases_list_a_page_at_a_time_and_are_found_by_label() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("tc_pages_admin", "password123", "admin")
            .await;
        let pid = app.create_problem(&token, "Paged").await;
        for i in 1..=45 {
            let res = app
                .post_with_token(
                    &routes::test_cases(pid),
                    &json!({
                        "input": "1",
                        "expected_output": "1",
                        "score": 1,
                        "is_sample": false,
                        "label": format!("case-{i}"),
                        "description": if i == 7 { Some("the tricky one") } else { None },
                    }),
                    &token,
                )
                .await;
            assert_eq!(res.status, 201, "{}", res.text);
        }

        let res = app
            .get_with_token(
                &format!("{}?page=3&per_page=20", routes::test_cases(pid)),
                &token,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        let labels: Vec<&str> = res.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tc| tc["label"].as_str().unwrap())
            .collect();
        assert_eq!(
            labels,
            ["case-41", "case-42", "case-43", "case-44", "case-45"]
        );
        assert_eq!(res.body["pagination"]["total"], 45);
        assert_eq!(res.body["pagination"]["total_pages"], 3);

        let res = app
            .get_with_token(
                &format!("{}?search=CASE-4", routes::test_cases(pid)),
                &token,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["pagination"]["total"], 7, "case-4 and case-40..45");

        let res = app
            .get_with_token(
                &format!("{}?search=tricky", routes::test_cases(pid)),
                &token,
            )
            .await;
        assert_eq!(res.body["data"][0]["label"], "case-7", "{}", res.text);
        assert_eq!(res.body["pagination"]["total"], 1);

        // The total counts the matches, not the page.
        let res = app
            .get_with_token(
                &format!(
                    "{}?search=case-4&per_page=3&page=2",
                    routes::test_cases(pid)
                ),
                &token,
            )
            .await;
        assert_eq!(
            res.body["data"].as_array().unwrap().len(),
            3,
            "{}",
            res.text
        );
        assert_eq!(res.body["pagination"]["total"], 7);
        assert_eq!(res.body["pagination"]["total_pages"], 3);

        // A page past the end is empty and still says how many there are.
        let res = app
            .get_with_token(
                &format!("{}?page=9&per_page=20", routes::test_cases(pid)),
                &token,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["data"].as_array().unwrap().len(), 0);
        assert_eq!(res.body["pagination"]["total"], 45);

        // `%` and `_` are searched for as themselves.
        for wildcard in ["%25", "_"] {
            let res = app
                .get_with_token(
                    &format!("{}?search={wildcard}", routes::test_cases(pid)),
                    &token,
                )
                .await;
            assert_eq!(
                res.body["pagination"]["total"], 0,
                "{wildcard}: {}",
                res.text
            );
        }
    }

    #[tokio::test]
    async fn list_returns_previews_without_full_data() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin18", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;
        app.create_test_case(pid, &token).await;

        let res = app.get_with_token(&routes::test_cases(pid), &token).await;

        assert_eq!(res.status, 200);
        let items = res.body["data"].as_array().unwrap();
        assert_eq!(items.len(), 1);

        let item = &items[0];
        assert!(item.get("input_preview").is_some());
        assert!(item.get("output_preview").is_some());
        assert!(
            item.get("input").is_none(),
            "Full input should not be in list"
        );
        assert!(
            item.get("expected_output").is_none(),
            "Full output should not be in list"
        );
    }

    #[tokio::test]
    async fn list_test_cases_for_nonexistent_problem_returns_404() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin43", "password123", "admin")
            .await;

        let res = app.get_with_token(&routes::test_cases(99999), &token).await;

        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn long_input_is_truncated_in_preview() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin19", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let long_input = "x".repeat(200);
        app.post_with_token(
            &routes::test_cases(pid),
            &json!({
                "input": long_input,
                "expected_output": "result",
                "score": 5,
                "is_sample": false,
                "label": "tc_long"
            }),
            &token,
        )
        .await;

        let res = app.get_with_token(&routes::test_cases(pid), &token).await;

        assert_eq!(res.status, 200);
        let preview = res.body["data"][0]["input_preview"].as_str().unwrap();
        let core = preview
            .strip_suffix("...")
            .expect("truncated preview is marked");
        assert_eq!(core.chars().count(), 100);
        assert!(long_input.starts_with(core));
    }

    #[tokio::test]
    async fn unicode_input_is_truncated_at_character_boundary() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin51", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let unicode_input: String = "あ".repeat(200);
        app.post_with_token(
            &routes::test_cases(pid),
            &json!({
                "input": unicode_input,
                "expected_output": "ok",
                "score": 5,
                "is_sample": false,
                "label": "tc_unicode"
            }),
            &token,
        )
        .await;

        let res = app.get_with_token(&routes::test_cases(pid), &token).await;
        assert_eq!(res.status, 200);

        let preview = res.body["data"][0]["input_preview"].as_str().unwrap();
        // Char-boundary-safe: the multibyte body truncates cleanly to 100 chars
        // before the "..." marker, and that core is a genuine prefix.
        let core = preview
            .strip_suffix("...")
            .expect("truncated preview is marked");
        assert_eq!(core.chars().count(), 100);
        assert!(unicode_input.starts_with(core));
    }
}

mod test_case_detail {
    use super::*;

    #[tokio::test]
    async fn can_retrieve_full_test_case_data() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin20", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;
        let tc_id = app.create_test_case(pid, &token).await;

        let res = app
            .get_with_token(&routes::test_case(pid, tc_id), &token)
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["id"], tc_id);
        assert!(res.body["input"]["text"].is_string());
        assert!(res.body["expected_output"]["text"].is_string());
    }

    #[tokio::test]
    async fn cannot_access_a_test_case_via_the_wrong_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin21", "password123", "admin")
            .await;

        let pid1 = app.create_problem(&token, "Test Problem").await;
        let pid2 = app.create_problem(&token, "Test Problem").await;
        let tc_id = app.create_test_case(pid1, &token).await;

        let res = app
            .get_with_token(&routes::test_case(pid2, tc_id), &token)
            .await;

        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn contestant_can_access_sample_test_case_via_active_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_tc_sample_1", "password123", "admin")
            .await;
        let contestant = app
            .create_authenticated_user("contestant_tc_sample_1", "password123")
            .await;

        let pid = app.create_problem(&admin, "Sample Access Problem").await;

        let sample_res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "1 2",
                    "expected_output": "3",
                    "score": 10,
                    "is_sample": true,
                    "label": "sample_01",
                }),
                &admin,
            )
            .await;
        assert_eq!(sample_res.status, 201);
        let sample_id = sample_res.id();

        let cid = app
            .create_contest(&admin, "Sample Access Contest", true, true)
            .await;
        app.add_problem_to_contest(cid, pid, &admin).await;

        let res = app
            .get_with_token(&routes::test_case(pid, sample_id), &contestant)
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["id"], sample_id);
        assert_eq!(res.body["is_sample"], true);
    }

    #[tokio::test]
    async fn contestant_cannot_access_non_sample_test_case_via_active_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_tc_sample_2", "password123", "admin")
            .await;
        let contestant = app
            .create_authenticated_user("contestant_tc_sample_2", "password123")
            .await;

        let pid = app.create_problem(&admin, "Hidden Case Problem").await;

        let hidden_res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "secret",
                    "expected_output": "answer",
                    "score": 90,
                    "is_sample": false,
                    "label": "hidden_01",
                }),
                &admin,
            )
            .await;
        assert_eq!(hidden_res.status, 201);
        let hidden_id = hidden_res.id();

        let cid = app
            .create_contest(&admin, "Hidden Case Contest", true, true)
            .await;
        app.add_problem_to_contest(cid, pid, &admin).await;

        let res = app
            .get_with_token(&routes::test_case(pid, hidden_id), &contestant)
            .await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    /// The two tests above both use a reachable problem (public, via an
    /// active contest) and vary only `is_sample`. This one pins the
    /// `kernel.decide()` call itself: a problem the contestant cannot reach
    /// by ANY path - not public, no contest link, not theirs - must 404 even
    /// for its sample test case, so a future no-op regression in that call
    /// (e.g. an accidental `Decision::Allow` default) cannot slip through
    /// unnoticed.
    #[tokio::test]
    async fn contestant_cannot_access_test_case_for_a_wholly_unreachable_problem() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_tc_unreachable", "password123", "admin")
            .await;
        let contestant = app
            .create_authenticated_user("contestant_tc_unreachable", "password123")
            .await;

        let pid = app
            .create_hidden_problem(&admin, "Wholly Unreachable Problem")
            .await;

        let sample_res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "1 2",
                    "expected_output": "3",
                    "score": 10,
                    "is_sample": true,
                    "label": "sample_01",
                }),
                &admin,
            )
            .await;
        assert_eq!(sample_res.status, 201);
        let sample_id = sample_res.id();

        // No contest, not public, not owned by the contestant: the problem
        // is not reachable through any path the kernel recognizes.
        let res = app
            .get_with_token(&routes::test_case(pid, sample_id), &contestant)
            .await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }
}

mod test_case_update {
    use super::*;

    #[tokio::test]
    async fn can_partially_update_a_test_case() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin22", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;
        let tc_id = app.create_test_case(pid, &token).await;

        let res = app
            .patch_with_token(
                &routes::test_case(pid, tc_id),
                &json!({ "score": 20 }),
                &token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["score"], 20);
        assert_eq!(res.body["is_sample"], true);
    }

    #[tokio::test]
    async fn can_patch_large_expected_output_and_round_trip_full_body() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_large_expected_patch", "password123", "admin")
            .await;

        let pid = app
            .create_problem(&token, "Large Expected Patch Problem")
            .await;
        let tc_id = app.create_test_case(pid, &token).await;
        let large_output = String::from_utf8(vec![b'7'; 1_048_576 + 321])
            .expect("ASCII output should be valid UTF-8");

        let res = app
            .patch_with_token(
                &routes::test_case(pid, tc_id),
                &json!({ "expected_output": large_output }),
                &token,
            )
            .await;

        assert_eq!(res.status, 200, "patch body: {}", res.body);
        assert_eq!(res.body["expected_output"]["text"], large_output);
        assert_eq!(res.body["output_size"], large_output.len());
        let output_preview = res.body["output_preview"].as_str().unwrap();
        let core = output_preview
            .strip_suffix("...")
            .expect("truncated preview is marked");
        assert_eq!(core.chars().count(), 100);
        assert!(large_output.starts_with(core));

        let get_res = app
            .get_with_token(&routes::test_case(pid, tc_id), &token)
            .await;
        assert_eq!(get_res.status, 200, "get body: {}", get_res.body);
        assert_eq!(get_res.body["expected_output"]["text"], large_output);
    }

    #[tokio::test]
    async fn null_label_in_patch_leaves_label_unchanged() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_tc_reset_label", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Reset Label Problem").await;
        let tc_id = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "1",
                    "expected_output": "1",
                    "score": 10,
                    "is_sample": false,
                    "position": 7,
                    "label": "custom_label"
                }),
                &token,
            )
            .await
            .id();

        let res = app
            .patch_with_token(
                &routes::test_case(pid, tc_id),
                &json!({ "label": null }),
                &token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["label"], "custom_label");
    }

    #[tokio::test]
    async fn cannot_update_a_nonexistent_test_case() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin38", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let res = app
            .patch_with_token(
                &routes::test_case(pid, 99999),
                &json!({ "score": 50 }),
                &token,
            )
            .await;

        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn can_set_description_to_null_via_patch() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin33", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "1",
                    "expected_output": "1",
                    "score": 5,
                    "is_sample": false,
                    "description": "original desc",
                    "label": "tc_desc"
                }),
                &token,
            )
            .await;
        assert_eq!(res.status, 201);
        let tc_id = res.id();
        assert_eq!(res.body["description"], "original desc");

        let res = app
            .patch_with_token(
                &routes::test_case(pid, tc_id),
                &json!({ "description": null }),
                &token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert!(res.body["description"].is_null());
    }

    #[tokio::test]
    async fn rejects_duplicate_label_on_update() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_tc_dup_update", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Duplicate Update Problem").await;
        let tc_a = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "1",
                    "expected_output": "1",
                    "score": 5,
                    "is_sample": false,
                    "label": "tc_a"
                }),
                &token,
            )
            .await
            .id();
        let tc_b = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "2",
                    "expected_output": "2",
                    "score": 5,
                    "is_sample": false,
                    "label": "tc_b"
                }),
                &token,
            )
            .await
            .id();

        let res = app
            .patch_with_token(
                &routes::test_case(pid, tc_b),
                &json!({ "label": " tc_a " }),
                &token,
            )
            .await;

        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "CONFLICT");

        let unchanged = app
            .get_with_token(&routes::test_case(pid, tc_a), &token)
            .await;
        assert_eq!(unchanged.status, 200);
        assert_eq!(unchanged.body["label"], "tc_a");
    }
}

mod test_case_deletion {
    use super::*;

    #[tokio::test]
    async fn can_delete_a_test_case() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin23", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;
        let tc_id = app.create_test_case(pid, &token).await;

        let res = app
            .delete_with_token(&routes::test_case(pid, tc_id), &token)
            .await;

        assert_eq!(res.status, 204);

        let get_res = app
            .get_with_token(&routes::test_case(pid, tc_id), &token)
            .await;
        assert_eq!(get_res.status, 404);
    }

    #[tokio::test]
    async fn deleting_a_judged_test_case_keeps_its_results() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_del_judged", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;
        let tc_id = app.create_test_case(pid, &token).await;

        let result_id = insert_judged_result(&app, &token, pid, tc_id).await;

        let res = app
            .delete_with_token(&routes::test_case(pid, tc_id), &token)
            .await;
        assert_eq!(res.status, 204, "{}", res.text);
        assert_eq!(
            app.get_with_token(&routes::test_case(pid, tc_id), &token)
                .await
                .status,
            404
        );
        assert_eq!(
            result_test_case(&app, result_id).await,
            None,
            "the result stays, without its test case"
        );
    }

    #[tokio::test]
    async fn cannot_delete_a_test_case_via_the_wrong_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin34", "password123", "admin")
            .await;

        let pid1 = app.create_problem(&token, "Test Problem").await;
        let pid2 = app.create_problem(&token, "Test Problem").await;
        let tc_id = app.create_test_case(pid1, &token).await;

        let res = app
            .delete_with_token(&routes::test_case(pid2, tc_id), &token)
            .await;

        assert_eq!(res.status, 404);

        let get_res = app
            .get_with_token(&routes::test_case(pid1, tc_id), &token)
            .await;
        assert_eq!(get_res.status, 200);
    }
}

mod test_case_reorder {
    use super::*;

    #[tokio::test]
    async fn can_reorder_test_cases() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin52", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;
        let tc1 = app.create_test_case(pid, &token).await;
        let tc2 = app.create_test_case(pid, &token).await;
        let tc3 = app.create_test_case(pid, &token).await;

        let body = json!({"test_case_ids": [tc3, tc1, tc2]});
        let res = app
            .put_with_token(&routes::test_cases_reorder(pid), &body, &token)
            .await;
        assert_eq!(res.status, 204);

        let list = app.get_with_token(&routes::test_cases(pid), &token).await;
        assert_eq!(list.status, 200);
        let data = list.body["data"].as_array().unwrap();
        assert_eq!(data.len(), 3);
        assert_eq!(data[0]["id"], tc3);
        assert_eq!(data[0]["position"], 0);
        assert_eq!(data[1]["id"], tc1);
        assert_eq!(data[1]["position"], 1);
        assert_eq!(data[2]["id"], tc2);
        assert_eq!(data[2]["position"], 2);
    }

    #[tokio::test]
    async fn reorder_rejects_missing_test_case_ids() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin53", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;
        let tc1 = app.create_test_case(pid, &token).await;
        let _tc2 = app.create_test_case(pid, &token).await;

        let body = json!({"test_case_ids": [tc1]});
        let res = app
            .put_with_token(&routes::test_cases_reorder(pid), &body, &token)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn reorder_rejects_extra_test_case_ids() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin54", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;
        let tc1 = app.create_test_case(pid, &token).await;

        let body = json!({"test_case_ids": [tc1, 99999]});
        let res = app
            .put_with_token(&routes::test_cases_reorder(pid), &body, &token)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn reorder_rejects_duplicate_ids() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin55", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;
        let tc1 = app.create_test_case(pid, &token).await;

        let body = json!({"test_case_ids": [tc1, tc1]});
        let res = app
            .put_with_token(&routes::test_cases_reorder(pid), &body, &token)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn reorder_rejects_empty_list() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin56", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let body = json!({"test_case_ids": []});
        let res = app
            .put_with_token(&routes::test_cases_reorder(pid), &body, &token)
            .await;
        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn reorder_returns_not_found_for_nonexistent_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin57", "password123", "admin")
            .await;

        let body = json!({"test_case_ids": [1]});
        let res = app
            .put_with_token(&routes::test_cases_reorder(99999), &body, &token)
            .await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn contestant_cannot_reorder_test_cases() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin58", "password123", "admin")
            .await;
        let contestant_token = app
            .create_user_with_role("contestant58", "password123", "contestant")
            .await;

        let pid = app.create_problem(&admin_token, "Test Problem").await;
        let tc1 = app.create_test_case(pid, &admin_token).await;

        let body = json!({"test_case_ids": [tc1]});
        let res = app
            .put_with_token(&routes::test_cases_reorder(pid), &body, &contestant_token)
            .await;
        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }
}

mod test_case_zip_upload {
    use super::*;

    #[tokio::test]
    async fn can_upload_test_cases_from_a_flat_zip() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin25", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let zip_data = build_zip(&[
            ("01.in", "1 2\n"),
            ("01.ans", "3\n"),
            ("02.in", "10 20\n"),
            ("02.ans", "30\n"),
        ]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("*.in"),
                Some("*.ans"),
                Some("replace"),
                &token,
            )
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["created"], 2);
        let tcs = res.body["test_cases"].as_array().unwrap();
        assert_eq!(tcs.len(), 2);
        assert_eq!(tcs[0]["is_sample"], false);
        assert_eq!(tcs[0]["score"], 50);
        assert_eq!(tcs[1]["score"], 50);
    }

    #[tokio::test]
    async fn contestant_cannot_upload_test_cases() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_upload_perm", "password123", "admin")
            .await;
        let contestant = app
            .create_user_with_role("contestant_upload_perm", "password123", "contestant")
            .await;

        let pid = app.create_problem(&admin, "Test Problem").await;

        let zip_data = build_zip(&[("01.in", "1 2\n"), ("01.ans", "3\n")]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("*.in"),
                Some("*.ans"),
                Some("replace"),
                &contestant,
            )
            .await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }

    #[tokio::test]
    async fn can_upload_with_sample_and_main_directories() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin26", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let zip_data = build_zip(&[
            ("sample/sample-01.in", "sample input\n"),
            ("sample/sample-01.ans", "sample output\n"),
            ("main/main-01.in", "main input\n"),
            ("main/main-01.ans", "main output\n"),
        ]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("*.in"),
                Some("*.ans"),
                Some("replace"),
                &token,
            )
            .await;

        assert_eq!(res.status, 201, "{}", res.body["message"]);
        assert_eq!(res.body["created"], 2);

        let tcs = res.body["test_cases"].as_array().unwrap();
        let sample = tcs.iter().find(|tc| tc["is_sample"] == true);
        let main_tc = tcs.iter().find(|tc| tc["is_sample"] == false);
        assert!(sample.is_some(), "Should have a sample test case");
        assert!(main_tc.is_some(), "Should have a main test case");
        assert_eq!(sample.unwrap()["score"], 0);
        assert_eq!(main_tc.unwrap()["score"], 100);
    }

    #[tokio::test]
    async fn upload_rejects_zip_with_unmatched_files() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin27", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let zip_data = build_zip(&[("01.in", "input\n")]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("*.in"),
                Some("*.ans"),
                Some("replace"),
                &token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn can_upload_test_cases_with_custom_wildcard_formats() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_wildcard", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Wildcard Problem").await;

        let zip_data = build_zip(&[
            ("input_01_data.txt", "10 20\n"),
            ("answer_01_result.ans", "30\n"),
        ]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("input_*_data.txt"),
                Some("answer_*_result.ans"),
                Some("replace"),
                &token,
            )
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["created"], 1);
        let tcs = res.body["test_cases"].as_array().unwrap();
        assert_eq!(tcs[0]["label"], "01");
    }

    #[tokio::test]
    async fn upload_rejects_non_zip_file() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin28", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "not-a-zip.txt",
                b"this is not a zip file".to_vec(),
                Some("*.in"),
                Some("*.ans"),
                Some("replace"),
                &token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn cannot_upload_test_cases_to_a_nonexistent_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin29", "password123", "admin")
            .await;

        let zip_data = build_zip(&[("01.in", "input\n"), ("01.ans", "output\n")]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(99999),
                "tests.zip",
                zip_data,
                Some("*.in"),
                Some("*.ans"),
                Some("replace"),
                &token,
            )
            .await;

        assert_eq!(res.status, 404);
    }

    #[tokio::test]
    async fn upload_rejects_missing_format_fields() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin50", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let zip_data = build_zip(&[("01.in", "input\n"), ("01.ans", "answer\n")]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                None,
                None,
                Some("replace"),
                &token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn upload_rejects_invalid_filename_formats() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin51", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let zip_data = build_zip(&[("01.in", "input\n"), ("01.ans", "answer\n")]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("*_input_*.txt"),
                Some("*_answer_*.ans"),
                Some("replace"),
                &token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn upload_rejects_missing_merge_strategy() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin52", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Test Problem").await;

        let zip_data = build_zip(&[("01.in", "input\n"), ("01.ans", "answer\n")]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("*.in"),
                Some("*.ans"),
                None,
                &token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn upload_rejects_conflicting_existing_label() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_upload_dup_label", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Upload Label Conflict").await;
        let existing = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "seed",
                    "expected_output": "seed",
                    "score": 1,
                    "is_sample": false,
                    "label": "01"
                }),
                &token,
            )
            .await;
        assert_eq!(existing.status, 201);

        let zip_data = build_zip(&[("01.in", "input\n"), ("01.ans", "answer\n")]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("*.in"),
                Some("*.ans"),
                Some("abort"),
                &token,
            )
            .await;

        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "CONFLICT");
    }

    #[tokio::test]
    async fn upload_rejects_empty_extracted_label() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_upload_empty_label", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Upload Empty Label").await;
        let zip_data = build_zip(&[("input_.txt", "1\n"), ("output_.txt", "2\n")]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("input_*.txt"),
                Some("output_*.txt"),
                Some("replace"),
                &token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn abort_strategy_fails_if_any_label_exists() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin53", "password123", "admin")
            .await;

        let pid = setup_problem_with_test_case(&app, &token, "01").await;

        let zip_data = build_zip(&[("01.in", "new input\n"), ("01.ans", "new output\n")]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("*.in"),
                Some("*.ans"),
                Some("abort"),
                &token,
            )
            .await;

        assert_eq!(res.status, 409);
        assert_eq!(res.body["code"], "CONFLICT");
    }

    #[tokio::test]
    async fn skip_strategy_skips_existing_labels_and_creates_new_ones() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin54", "password123", "admin")
            .await;

        let pid = setup_problem_with_test_case(&app, &token, "01").await;

        let zip_data = build_zip(&[
            ("01.in", "new input\n"),
            ("01.ans", "new output\n"),
            ("02.in", "second input\n"),
            ("02.ans", "second output\n"),
        ]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("*.in"),
                Some("*.ans"),
                Some("skip"),
                &token,
            )
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["created"], 1);
        assert_eq!(res.body["updated"], 0);

        let list = app.get_with_token(&routes::test_cases(pid), &token).await;
        let cases = list.body["data"].as_array().unwrap();
        assert_eq!(cases.len(), 2);
        let tc1 = cases.iter().find(|tc| tc["label"] == "01").unwrap();
        assert_ne!(tc1["input_preview"], "new input\n");
        let tc2 = cases.iter().find(|tc| tc["label"] == "02").unwrap();
        assert_eq!(tc2["position"], 1);
        assert_eq!(tc2["score"], 0, "added beside a test with points");
    }

    #[tokio::test]
    async fn overwrite_strategy_updates_existing_and_creates_new_ones() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin55", "password123", "admin")
            .await;

        let pid = setup_problem_with_test_case(&app, &token, "01").await;

        let zip_data = build_zip(&[
            ("01.in", "updated input\n"),
            ("01.ans", "updated output\n"),
            ("02.in", "second input\n"),
            ("02.ans", "second output\n"),
        ]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("*.in"),
                Some("*.ans"),
                Some("overwrite"),
                &token,
            )
            .await;

        assert_eq!(res.status, 201, "{}", res.body["message"]);
        assert_eq!(res.body["created"], 1);
        assert_eq!(res.body["updated"], 1);

        let list = app.get_with_token(&routes::test_cases(pid), &token).await;
        let cases = list.body["data"].as_array().unwrap();
        assert_eq!(cases.len(), 2);
        let tc1 = cases.iter().find(|tc| tc["label"] == "01").unwrap();
        assert_eq!(tc1["input_preview"], "updated input\n");
        assert_eq!(tc1["score"], 10);
        let tc2 = cases.iter().find(|tc| tc["label"] == "02").unwrap();
        assert_eq!(tc2["position"], 1);
        assert_eq!(tc2["score"], 0, "added beside a test with points");
    }

    /// Overwriting a test replaces its files and nothing else a setter gave
    /// it, whatever folder of the ZIP they sit in.
    #[tokio::test]
    async fn overwrite_keeps_an_existing_tests_metadata() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_overwrite_meta", "password123", "admin")
            .await;
        let pid = app.create_problem(&token, "Overwrite").await;
        for (label, score, is_sample) in [("s", 0, true), ("a", 30, false), ("b", 70, false)] {
            let res = app
                .post_with_token(
                    &routes::test_cases(pid),
                    &json!({
                        "input": "old", "expected_output": "old", "label": label,
                        "score": score, "is_sample": is_sample, "description": "why",
                    }),
                    &token,
                )
                .await;
            assert_eq!(res.status, 201, "{}", res.text);
        }

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                build_zip(&[
                    ("s.in", "new\n"),
                    ("s.ans", "new\n"),
                    ("sample/a.in", "new\n"),
                    ("sample/a.ans", "new\n"),
                    ("sample/added.in", "new\n"),
                    ("sample/added.ans", "new\n"),
                ]),
                Some("*.in"),
                Some("*.ans"),
                Some("overwrite"),
                &token,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);

        let list = app.get_with_token(&routes::test_cases(pid), &token).await;
        let cases: Vec<_> = list.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                json!([
                    t["label"],
                    t["input_preview"],
                    t["score"],
                    t["is_sample"],
                    t["description"]
                ])
            })
            .collect();
        assert_eq!(
            cases,
            [
                json!(["s", "new\n", 0, true, "why"]),
                json!(["a", "new\n", 30, false, "why"]),
                json!(["b", "old", 70, false, "why"]),
                json!(["added", "new\n", 0, true, null]),
            ]
        );
    }

    #[tokio::test]
    async fn replace_strategy_wipes_all_existing_test_cases() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin56", "password123", "admin")
            .await;

        let pid = setup_problem_with_test_case(&app, &token, "01").await;

        let zip_data = build_zip(&[("02.in", "second input\n"), ("02.ans", "second output\n")]);

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "tests.zip",
                zip_data,
                Some("*.in"),
                Some("*.ans"),
                Some("replace"),
                &token,
            )
            .await;

        assert_eq!(res.status, 201);
        assert_eq!(res.body["created"], 1);
        assert_eq!(res.body["updated"], 0);

        let list = app.get_with_token(&routes::test_cases(pid), &token).await;
        let cases = list.body["data"].as_array().unwrap();
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0]["label"], "02");
        assert_eq!(cases[0]["position"], 0);
    }
}

mod bulk_update_test_cases {
    use super::*;

    #[tokio::test]
    async fn sets_score_and_sample_on_each_and_lists_samples_alone() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_bulk_edit1", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Bulk Edit TC").await;
        let tc1 = app.create_test_case(pid, &token).await;
        let tc2 = app.create_test_case(pid, &token).await;
        let tc3 = app.create_test_case(pid, &token).await;

        let res = app
            .patch_with_token(
                &routes::test_cases_bulk(pid),
                &json!({"test_case_ids": [tc1, tc3], "score": 25, "is_sample": true}),
                &token,
            )
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["updated"], 2);

        // A field left out keeps each test case's own value.
        let res = app
            .patch_with_token(
                &routes::test_cases_bulk(pid),
                &json!({"test_case_ids": [tc2], "is_sample": false}),
                &token,
            )
            .await;
        assert_eq!(res.status, 200);

        let samples = app
            .get_with_token(
                &format!("{}?is_sample=true", routes::test_cases(pid)),
                &token,
            )
            .await;
        assert_eq!(samples.status, 200);
        assert_eq!(samples.body["pagination"]["total"], 2);
        for case in samples.body["data"].as_array().unwrap() {
            assert!(case["id"] == tc1 || case["id"] == tc3);
            assert_eq!(case["score"], 25);
        }

        let hidden = app
            .get_with_token(
                &format!("{}?is_sample=false", routes::test_cases(pid)),
                &token,
            )
            .await;
        let hidden = hidden.body["data"].as_array().unwrap();
        assert_eq!(hidden.len(), 1);
        assert_eq!(hidden[0]["id"], tc2);
        assert_eq!(hidden[0]["score"], 10);
    }

    #[tokio::test]
    async fn refuses_an_edit_that_sets_nothing_or_a_score_out_of_range() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_bulk_edit2", "password123", "admin")
            .await;
        let pid = app.create_problem(&token, "Bulk Edit TC").await;
        let tc1 = app.create_test_case(pid, &token).await;

        for body in [
            json!({"test_case_ids": [tc1]}),
            json!({"test_case_ids": [tc1], "score": -1}),
            json!({"test_case_ids": [], "score": 1}),
        ] {
            let res = app
                .patch_with_token(&routes::test_cases_bulk(pid), &body, &token)
                .await;
            assert_eq!(res.status, 400, "{body}");
            assert_eq!(res.body["code"], "VALIDATION_ERROR");
        }
    }

    #[tokio::test]
    async fn refuses_ids_of_another_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_bulk_edit3", "password123", "admin")
            .await;
        let pid = app.create_problem(&token, "Bulk Edit TC").await;
        let other = app.create_problem(&token, "Other").await;
        let theirs = app.create_test_case(other, &token).await;

        let res = app
            .patch_with_token(
                &routes::test_cases_bulk(pid),
                &json!({"test_case_ids": [theirs], "score": 5}),
                &token,
            )
            .await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }
}

mod bulk_delete_test_cases {
    use super::*;

    #[tokio::test]
    async fn admin_can_bulk_delete_test_cases() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_bulk1", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Bulk Delete TC").await;
        let tc1 = app.create_test_case(pid, &token).await;
        let tc2 = app.create_test_case(pid, &token).await;
        let tc3 = app.create_test_case(pid, &token).await;

        let res = app
            .delete_with_body_and_token(
                &routes::test_cases_bulk(pid),
                &json!({"test_case_ids": [tc1, tc2]}),
                &token,
            )
            .await;

        assert_eq!(res.status, 200);
        assert_eq!(res.body["deleted"], 2);

        let list = app.get_with_token(&routes::test_cases(pid), &token).await;
        assert_eq!(list.status, 200);
        let data = list.body["data"]
            .as_array()
            .expect("response should be array");
        assert_eq!(data.len(), 1);
        assert_eq!(data[0]["id"], tc3);
    }

    #[tokio::test]
    async fn returns_validation_error_for_empty_ids() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_bulk2", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Bulk Delete TC").await;

        let res = app
            .delete_with_body_and_token(
                &routes::test_cases_bulk(pid),
                &json!({"test_case_ids": []}),
                &token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn returns_validation_error_for_duplicate_ids() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_bulk3", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Bulk Delete TC").await;
        let tc1 = app.create_test_case(pid, &token).await;

        let res = app
            .delete_with_body_and_token(
                &routes::test_cases_bulk(pid),
                &json!({"test_case_ids": [tc1, tc1]}),
                &token,
            )
            .await;

        assert_eq!(res.status, 400);
        assert_eq!(res.body["code"], "VALIDATION_ERROR");
    }

    #[tokio::test]
    async fn returns_not_found_for_nonexistent_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_bulk4", "password123", "admin")
            .await;

        let res = app
            .delete_with_body_and_token(
                &routes::test_cases_bulk(99999),
                &json!({"test_case_ids": [1]}),
                &token,
            )
            .await;

        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn returns_not_found_for_ids_not_in_problem() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_bulk5", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Bulk Delete TC").await;
        let tc1 = app.create_test_case(pid, &token).await;

        let res = app
            .delete_with_body_and_token(
                &routes::test_cases_bulk(pid),
                &json!({"test_case_ids": [tc1, 99999]}),
                &token,
            )
            .await;

        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn deletes_judged_test_cases_and_keeps_their_results() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("admin_bulk6", "password123", "admin")
            .await;

        let pid = app.create_problem(&token, "Bulk Delete TC").await;
        let tc1 = app.create_test_case(pid, &token).await;
        let tc2 = app.create_test_case(pid, &token).await;
        let tc3 = app.create_test_case(pid, &token).await;

        let gone = insert_judged_result(&app, &token, pid, tc1).await;
        let kept = insert_judged_result(&app, &token, pid, tc3).await;

        let res = app
            .delete_with_body_and_token(
                &routes::test_cases_bulk(pid),
                &json!({"test_case_ids": [tc1, tc2]}),
                &token,
            )
            .await;

        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["deleted"], 2);
        assert_eq!(result_test_case(&app, gone).await, None);
        assert_eq!(
            result_test_case(&app, kept).await,
            Some(tc3),
            "a result on a case left in place keeps its case"
        );
    }

    #[tokio::test]
    async fn contestant_cannot_bulk_delete_test_cases() {
        let app = TestApp::spawn().await;
        let admin_token = app
            .create_user_with_role("admin_bulk7", "password123", "admin")
            .await;
        let contestant_token = app
            .create_authenticated_user("contestant_bulk7", "password123")
            .await;

        let pid = app.create_problem(&admin_token, "Bulk Delete TC").await;
        let tc1 = app.create_test_case(pid, &admin_token).await;

        let res = app
            .delete_with_body_and_token(
                &routes::test_cases_bulk(pid),
                &json!({"test_case_ids": [tc1]}),
                &contestant_token,
            )
            .await;

        assert_eq!(res.status, 403);
        assert_eq!(res.body["code"], "PERMISSION_DENIED");
    }
}

mod problem_contest_access {
    use super::*;

    #[tokio::test]
    async fn contestant_can_view_problem_via_active_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_pca1", "password123", "admin")
            .await;
        let contestant = app
            .create_authenticated_user("contestant_pca1", "password123")
            .await;

        let pid = app.create_problem(&admin, "Contest Problem").await;
        let cid = app
            .create_contest(&admin, "Active Contest", true, true)
            .await;
        app.add_problem_to_contest(cid, pid, &admin).await;

        let res = app.get_with_token(&routes::problem(pid), &contestant).await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["id"], pid);
        assert!(res.body["content"].is_string());
        assert!(res.body["samples"].is_array());
    }

    #[tokio::test]
    async fn contestant_cannot_view_problem_before_contest_starts() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_pca2", "password123", "admin")
            .await;
        let contestant = app
            .create_authenticated_user("contestant_pca2", "password123")
            .await;

        let pid = app.create_hidden_problem(&admin, "Future Problem").await;

        let body = json!({
            "title": "Future Contest",
            "description": "desc",
            "start_time": "2099-01-01T00:00:00Z",
            "end_time": "2099-01-02T00:00:00Z",
            "is_public": true,
            "contest_type": "standard",
        });
        let cid = app
            .post_with_token(routes::CONTESTS, &body, &admin)
            .await
            .id();
        app.add_problem_to_contest(cid, pid, &admin).await;

        let res = app.get_with_token(&routes::problem(pid), &contestant).await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn non_participant_cannot_view_problem_via_private_contest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_pca3", "password123", "admin")
            .await;
        let outsider = app
            .create_authenticated_user("outsider_pca3", "password123")
            .await;

        let pid = app.create_hidden_problem(&admin, "Private Problem").await;
        let cid = app
            .create_contest(&admin, "Private Contest", false, true)
            .await;
        app.add_problem_to_contest(cid, pid, &admin).await;

        let res = app.get_with_token(&routes::problem(pid), &outsider).await;
        assert_eq!(res.status, 404);
        assert_eq!(res.body["code"], "NOT_FOUND");
    }

    #[tokio::test]
    async fn problem_response_includes_only_sample_test_case_metadata() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_pca4", "password123", "admin")
            .await;
        let contestant = app
            .create_authenticated_user("contestant_pca4", "password123")
            .await;

        let pid = app.create_problem(&admin, "Samples Problem").await;

        let sample_res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "sample input",
                    "expected_output": "sample output",
                    "score": 10,
                    "is_sample": true,
                    "label": "sample_01",
                    "description": "Try choosing the first available pair.",
                }),
                &admin,
            )
            .await;
        assert_eq!(sample_res.status, 201);

        let hidden_res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "hidden input",
                    "expected_output": "hidden output",
                    "score": 90,
                    "is_sample": false,
                    "label": "hidden_01",
                }),
                &admin,
            )
            .await;
        assert_eq!(hidden_res.status, 201);

        let cid = app
            .create_contest(&admin, "Samples Contest", true, true)
            .await;
        app.add_problem_to_contest(cid, pid, &admin).await;

        let res = app.get_with_token(&routes::problem(pid), &contestant).await;
        assert_eq!(res.status, 200);

        let samples = res.body["samples"].as_array().expect("samples array");
        assert_eq!(samples.len(), 1);
        assert!(samples[0]["id"].is_number());
        assert_eq!(samples[0]["input_size"], "sample input".len());
        assert_eq!(samples[0]["output_size"], "sample output".len());
        assert_eq!(
            samples[0]["description"],
            "Try choosing the first available pair."
        );
        assert!(samples[0].get("input").is_none());
        assert!(samples[0].get("expected_output").is_none());
    }

    #[tokio::test]
    async fn admin_can_view_problem_before_contest_starts() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_pca5", "password123", "admin")
            .await;

        let pid = app.create_problem(&admin, "Admin View Problem").await;

        let res = app.get_with_token(&routes::problem(pid), &admin).await;
        assert_eq!(res.status, 200);
        assert_eq!(res.body["id"], pid);
    }
}

/// Insert a judged submission with one result row pointing at `tc_id`, the
/// state every problem with real traffic is in.
/// Seeds a judged submission with one result on `tc_id`; returns the result's
/// id.
async fn insert_judged_result(app: &TestApp, token: &str, pid: i32, tc_id: i32) -> i32 {
    use common::{SubmissionStatus, Verdict};
    use sea_orm::{ActiveModelTrait, Set};
    use server::entity::{submission, submission_judgement, test_case_result};

    let user_id = app.get_with_token(routes::ME, token).await.id();
    let now = chrono::Utc::now();
    let sub = submission::ActiveModel {
        contest_type: Set("standard".into()),
        files: Set(json!([{"filename": "main.cpp", "content": "int main(){}"}])),
        language: Set("cpp".into()),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(100.0)),
        user_id: Set(user_id),
        problem_id: Set(pid),
        created_at: Set(now),
        judged_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert submission");
    let judgement = submission_judgement::ActiveModel {
        submission_id: Set(sub.id),
        version: Set(1),
        is_current: Set(true),
        is_finalized: Set(true),
        status: Set(SubmissionStatus::Judged),
        verdict: Set(Some(Verdict::Accepted)),
        score: Set(Some(100.0)),
        created_at: Set(now),
        finalized_at: Set(Some(now)),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert judgement");
    test_case_result::ActiveModel {
        submission_id: Set(sub.id),
        judgement_id: Set(judgement.id),
        test_case_id: Set(Some(tc_id)),
        verdict: Set(Verdict::Accepted),
        score: Set(10.0),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(&app.db)
    .await
    .expect("insert test_case_result")
    .id
}

/// The test case a kept result points at, or `None` once its case is gone.
/// Panics if the result itself is gone.
async fn result_test_case(app: &TestApp, result_id: i32) -> Option<i32> {
    use sea_orm::EntityTrait;
    use server::entity::test_case_result;

    test_case_result::Entity::find_by_id(result_id)
        .one(&app.db)
        .await
        .expect("read test_case_result")
        .expect("the result is kept")
        .test_case_id
}

mod write_permission_before_body {
    use super::*;

    /// Large-body problem edit endpoints (test-case JSON, ZIP upload, checker
    /// source) check `PROBLEM_EDIT` before reading the body, so a caller without
    /// it gets 403 even for a malformed body and cannot make the server buffer up
    /// to 1 GiB first.
    #[tokio::test]
    async fn test_case_writes_check_permission_before_reading_body() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("ap_admin", "password123", "admin")
            .await;
        let contestant = app
            .create_user_with_role("ap_user", "password123", "contestant")
            .await;
        let pid = app.create_problem(&admin, "P").await;

        let res = app
            .post_with_token(&routes::test_cases(pid), &json!({}), &contestant)
            .await;
        assert_eq!(
            res.status, 403,
            "contestant got {} (body parsed before permission check): {}",
            res.status, res.text
        );

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "t.zip",
                b"not a zip".to_vec(),
                None,
                None,
                None,
                &contestant,
            )
            .await;
        assert_eq!(
            res.status, 403,
            "contestant upload got {} (body parsed before permission check): {}",
            res.status, res.text
        );
    }
}

mod zip_upload_interplay {
    use super::*;

    /// A `strategy=replace` ZIP upload on a problem whose test cases have judge
    /// results replaces them, and the results stay without their old cases.
    #[tokio::test]
    async fn replace_upload_on_judged_problem_replaces_the_test_data() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("ap_admin", "password123", "admin")
            .await;
        let pid = app.create_problem(&token, "P").await;
        let tc_id = app.create_test_case(pid, &token).await;
        let result_id = insert_judged_result(&app, &token, pid, tc_id).await;

        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "t.zip",
                build_zip(&[("1.in", "a"), ("1.ans", "b")]),
                Some("*.in"),
                Some("*.ans"),
                Some("replace"),
                &token,
            )
            .await;
        assert!(res.status < 300, "{}: {}", res.status, res.text);

        let list = app.get_with_token(&routes::test_cases(pid), &token).await;
        let data = list.body["data"].as_array().expect("test case list");
        assert_eq!(data.len(), 1, "only the uploaded case is left");
        assert_ne!(data[0]["id"], tc_id);
        assert_eq!(result_test_case(&app, result_id).await, None);
    }

    /// Creating a test case without a `label` picks the first free label, so it
    /// does not collide with the "1".."N" labels a 1-based ZIP upload assigns.
    #[tokio::test]
    async fn create_test_case_after_zip_upload_gets_a_free_label() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("ap_admin", "password123", "admin")
            .await;
        let pid = app.create_problem(&token, "P").await;

        let up = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "t.zip",
                build_zip(&[("1.in", "a"), ("1.ans", "b")]),
                Some("*.in"),
                Some("*.ans"),
                Some("abort"),
                &token,
            )
            .await;
        assert!(up.status < 300, "upload failed: {}", up.text);

        let res = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({"input": "x", "expected_output": "y", "score": 1, "is_sample": false}),
                &token,
            )
            .await;
        assert_eq!(
            res.status, 201,
            "server rejected a label it generated itself: {}",
            res.text
        );
    }

    /// A ZIP filename that matches both formats is classified by the more specific
    /// one, so overlapping patterns such as Polygon's `*` / `*.a` pair `01` with
    /// `01.a` into one test case.
    #[tokio::test]
    async fn zip_upload_with_overlapping_formats_pairs_files() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("ap_admin", "password123", "admin")
            .await;
        let pid = app.create_problem(&token, "P").await;
        let res = app
            .upload_with_token(
                &routes::test_cases_upload(pid),
                "t.zip",
                build_zip(&[("01", "in"), ("01.a", "out")]),
                Some("*"),
                Some("*.a"),
                Some("abort"),
                &token,
            )
            .await;
        assert!(
            res.status < 300,
            "expected one test case `01`, got {}: {}",
            res.status,
            res.text
        );
    }
}

mod submission_format_normalisation {
    use super::*;

    /// A problem that names no checker format compares line by line,
    /// ignoring trailing whitespace and trailing blank lines, so an expected
    /// output typed as `3` matches `print(3)`. The registries offer the same
    /// default to the problem form.
    #[tokio::test]
    async fn a_problem_without_a_checker_format_compares_lines() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("cf_admin", "password123", "admin")
            .await;
        let res = app
            .post_with_token(
                routes::PROBLEMS,
                &json!({
                    "title": "Default checker",
                    "content": "x",
                    "time_limit": 1000,
                    "memory_limit": 262144,
                    "problem_type": "standard",
                    "default_contest_type": "standard",
                }),
                &token,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        assert_eq!(res.body["checker_format"], "lines", "{}", res.text);

        let registries = app
            .get_with_token("/api/v1/plugins/registries", &token)
            .await;
        assert_eq!(registries.status, 200, "{}", registries.text);
        assert_eq!(registries.body["default_checker_format"], "lines");
    }

    /// A submission format with padded filenames is either rejected or stored
    /// trimmed, so a submission matching the validated format is accepted.
    #[tokio::test]
    async fn submission_format_with_padded_filename_is_normalised_or_rejected() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("ap_admin", "password123", "admin")
            .await;
        let res = app
            .post_with_token(
                routes::PROBLEMS,
                &json!({
                    "title": "Padded",
                    "content": "x",
                    "time_limit": 1000,
                    "memory_limit": 262144,
                    "problem_type": "standard",
                    "default_contest_type": "standard",
                    "checker_format": "exact",
                    "is_public": true,
                    "submission_format": {"cpp": [" solution.cpp"]},
                }),
                &token,
            )
            .await;
        if res.status == 400 {
            // Rejecting the padded name up front is also acceptable.
            return;
        }
        assert_eq!(res.status, 201, "{}", res.text);
        let pid = res.id();

        let sub = app
        .post_with_token(
            &routes::problem_submissions(pid),
            &json!({"language": "cpp", "files": [{"filename": "solution.cpp", "content": "int main(){}"}]}),
            &token,
        )
        .await;
        assert_eq!(
            sub.status, 201,
            "a submission matching the (validated) format was refused: {}",
            sub.text
        );
    }
}

mod broken_submission_format {
    use super::*;
    use sea_orm::ConnectionTrait;

    /// A stored submission format that does not parse (a manual edit: the
    /// write paths and bundle import refuse one) answers a designed code
    /// naming the problem, on its page and on submit, never a bare 500 and
    /// never a problem that accepts any files.
    #[tokio::test]
    async fn a_broken_submission_format_answers_its_code_on_the_page_and_on_submit() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("bf_admin", "password123", "admin")
            .await;
        let pid = app.create_problem(&token, "Broken format").await;
        app.db
            .execute_unprepared(&format!(
                r#"UPDATE problem SET submission_format = '{{"cpp": "main.cpp"}}', is_public = true WHERE id = {pid}"#
            ))
            .await
            .unwrap();

        let page = app.get_with_token(&routes::problem(pid), &token).await;
        assert_eq!(page.status, 500, "{}", page.text);
        assert_eq!(
            page.body["code"], "SUBMISSION_FORMAT_BROKEN",
            "{}",
            page.text
        );
        assert!(
            page.body["message"]
                .as_str()
                .unwrap()
                .contains(&format!("Problem {pid}")),
            "{}",
            page.text
        );

        let sub = app
            .post_with_token(
                &routes::problem_submissions(pid),
                &json!({"language": "cpp", "files": [{"filename": "main.cpp", "content": "int main(){}"}]}),
                &token,
            )
            .await;
        assert_eq!(sub.status, 500, "{}", sub.text);
        assert_eq!(sub.body["code"], "SUBMISSION_FORMAT_BROKEN", "{}", sub.text);
    }
}

mod soft_deleted_problem_children {
    use super::*;

    /// A soft-deleted problem's individual test cases 404, like its test case
    /// list, so hidden test data is not served after deletion.
    #[tokio::test]
    async fn soft_deleted_problem_hides_individual_test_cases() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("ap_admin", "password123", "admin")
            .await;
        let pid = app.create_problem(&token, "P").await;
        let tc_id = app.create_test_case(pid, &token).await;

        let del = app.delete_with_token(&routes::problem(pid), &token).await;
        assert_eq!(del.status, 204, "{}", del.text);

        let list = app.get_with_token(&routes::test_cases(pid), &token).await;
        assert_eq!(list.status, 404, "control: list already 404s");

        let one = app
            .get_with_token(&routes::test_case(pid, tc_id), &token)
            .await;
        assert_eq!(
            one.status, 404,
            "sibling endpoints disagree: list=404 but get={}",
            one.status
        );
    }

    /// Every problem child lookup requires an active problem, so additional files
    /// of a soft-deleted problem 404 for both download and delete.
    #[tokio::test]
    async fn soft_deleted_problem_hides_additional_files() {
        let app = TestApp::spawn().await;
        let token = app
            .create_user_with_role("ap_admin", "password123", "admin")
            .await;
        let pid = app.create_problem(&token, "P").await;
        let up = app
            .upload_additional_file(pid, "extra.txt", b"data".to_vec(), "cpp", &token)
            .await;
        assert_eq!(up.status, 201, "{}", up.text);
        let ref_id = up.body["id"].as_str().unwrap().to_string();

        let del = app.delete_with_token(&routes::problem(pid), &token).await;
        assert_eq!(del.status, 204, "{}", del.text);

        let download = app
            .get_with_token(&routes::additional_file(pid, &ref_id), &token)
            .await;
        assert_eq!(download.status, 404, "{}", download.text);
        let delete = app
            .delete_with_token(&routes::additional_file(pid, &ref_id), &token)
            .await;
        assert_eq!(delete.status, 404, "{}", delete.text);
    }
}

mod sample_check {
    use super::*;
    use broccoli_server_sdk::types::SampleCheck;
    use sea_orm::ConnectionTrait;
    use server::registry::{EvaluatorFunctions, EvaluatorHandler};

    /// The samples say how they are checked, as the problem type's evaluator
    /// declared: a client checks them locally only for `stdio_diff`, and a
    /// type no evaluator here answers for is `server_only`.
    #[tokio::test]
    async fn samples_carry_how_their_problem_type_checks_them() {
        let app = TestApp::spawn().await;
        app.state
            .registries
            .evaluator_registry
            .write()
            .await
            .insert(
                "relayed".into(),
                EvaluatorHandler {
                    plugin_id: "relay-stand-in".into(),
                    functions: EvaluatorFunctions::Direct {
                        function: "noop".into(),
                    },
                    uses_checker: false,
                    samples: SampleCheck::ServerOnly,
                },
            );
        let admin = app
            .create_user_with_role("admin_sample_check", "password123", "admin")
            .await;
        let contestant = app
            .create_authenticated_user("contestant_sample_check", "password123")
            .await;
        let mut answered = Vec::new();
        for (title, problem_type) in [
            ("Stdio", None),
            ("Relayed", Some("relayed")),
            ("Unevaluated", Some("nobody-evaluates-this")),
        ] {
            let pid = app.create_problem(&admin, title).await;
            let sample = app
                .post_with_token(
                    &routes::test_cases(pid),
                    &json!({
                        "input": "1 2",
                        "expected_output": "3",
                        "score": 10,
                        "is_sample": true,
                    }),
                    &admin,
                )
                .await;
            assert_eq!(sample.status, 201);
            if let Some(problem_type) = problem_type {
                app.db
                    .execute_unprepared(&format!(
                        "UPDATE problem SET problem_type = '{problem_type}' WHERE id = {pid}"
                    ))
                    .await
                    .unwrap();
            }
            let cid = app
                .create_contest(&admin, &format!("{title} Contest"), true, true)
                .await;
            app.add_problem_to_contest(cid, pid, &admin).await;
            let res = app
                .get_with_token(&routes::contest_problem_samples(cid, pid), &contestant)
                .await;
            assert_eq!(res.status, 200, "{title}: {:?}", res.body);
            answered.push(res.body["sample_check"].clone());
        }
        assert_eq!(
            answered,
            vec![
                json!("stdio_diff"),
                json!("server_only"),
                json!("server_only")
            ]
        );
    }
}

mod missing_from_storage {
    use super::*;
    use common::storage::ContentHash;
    use sea_orm::{ConnectionTrait, EntityTrait};
    use server::entity::{additional_file, problem_attachment};

    /// A well-formed hash the store holds nothing under.
    const LOST: &str = "abababababababababababababababababababababababababababababababab";

    /// The store has lost a test case's input: the samples and the test
    /// case answer with the rest of themselves, the input marked missing
    /// from storage, never 500.
    #[tokio::test]
    async fn a_test_case_body_missing_from_storage_is_marked_and_the_rest_answers() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_lost_body", "password123", "admin")
            .await;
        let contestant = app
            .create_authenticated_user("contestant_lost_body", "password123")
            .await;
        let pid = app.create_problem(&admin, "Lost Body").await;
        let created = app
            .post_with_token(
                &routes::test_cases(pid),
                &json!({
                    "input": "1 2",
                    "expected_output": "3",
                    "score": 10,
                    "is_sample": true,
                }),
                &admin,
            )
            .await;
        assert_eq!(created.status, 201);
        let tc = created.id();
        app.db
            .execute_unprepared(&format!(
                "UPDATE test_case SET input = '', input_blob_hash = '{LOST}' WHERE id = {tc}"
            ))
            .await
            .unwrap();
        let cid = app
            .create_contest(&admin, "Lost Body Contest", true, true)
            .await;
        app.add_problem_to_contest(cid, pid, &admin).await;

        let samples = app
            .get_with_token(&routes::contest_problem_samples(cid, pid), &contestant)
            .await;
        assert_eq!(samples.status, 200, "{}", samples.body);
        assert_eq!(
            samples.body["samples"][0]["input"],
            json!({"state": "missing_from_storage"})
        );
        assert_eq!(
            samples.body["samples"][0]["output"],
            json!({"state": "text", "text": "3"})
        );

        let detail = app
            .get_with_token(&routes::test_case(pid, tc), &admin)
            .await;
        assert_eq!(detail.status, 200, "{}", detail.body);
        assert_eq!(
            detail.body["input"],
            json!({"state": "missing_from_storage"})
        );
        assert_eq!(
            detail.body["expected_output"],
            json!({"state": "text", "text": "3"})
        );
    }

    /// A download whose bytes the store has lost answers `CONTENT_MISSING`,
    /// for an attachment and an additional file alike, never 500.
    #[tokio::test]
    async fn a_download_missing_from_storage_answers_content_missing() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin_lost_file", "password123", "admin")
            .await;
        let pid = app.create_problem(&admin, "Lost File").await;
        let attachment = app
            .upload_attachment(pid, "notes.txt", b"notes".to_vec(), None, &admin)
            .await;
        assert_eq!(attachment.status, 201, "{}", attachment.text);
        let additional = app
            .upload_additional_file(pid, "grader.h", b"// grader".to_vec(), "cpp", &admin)
            .await;
        assert_eq!(additional.status, 201, "{}", additional.text);

        for model_hash in [
            problem_attachment::Entity::find()
                .all(&app.db)
                .await
                .unwrap()
                .into_iter()
                .map(|m| m.content_hash)
                .collect::<Vec<_>>(),
            additional_file::Entity::find()
                .all(&app.db)
                .await
                .unwrap()
                .into_iter()
                .map(|m| m.content_hash)
                .collect(),
        ]
        .concat()
        {
            app.state
                .blob_store
                .delete(&ContentHash::from_hex(&model_hash).unwrap())
                .await
                .unwrap();
        }

        for path in [
            routes::attachment(pid, attachment.body["id"].as_str().unwrap()),
            routes::additional_file(pid, additional.body["id"].as_str().unwrap()),
        ] {
            let res = app.download_raw(&path, &admin).await;
            assert_eq!(res.status().as_u16(), 404, "{path}");
            let body: serde_json::Value = res.json().await.unwrap();
            assert_eq!(body["code"], "CONTENT_MISSING", "{path}: {body}");
        }
    }
}
