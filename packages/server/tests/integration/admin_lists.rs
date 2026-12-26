//! The admin lists find records by what people know them by, filter by what
//! an admin narrows by, and act on many records at once, each refused record
//! saying why without holding up the rest.

use sea_orm::ConnectionTrait;
use serde_json::json;

use crate::common::{TestApp, routes};

fn ids(body: &serde_json::Value) -> Vec<i64> {
    body["data"]
        .as_array()
        .expect("a page of records")
        .iter()
        .map(|r| r["id"].as_i64().expect("an id"))
        .collect()
}

mod problems {
    use super::*;

    #[tokio::test]
    async fn a_problem_is_found_by_its_id_or_its_title() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let sum = app.create_problem(&admin, "Sum of Two").await;
        let other = app.create_problem(&admin, "Graph Walk").await;

        let res = app
            .get_with_token(&format!("{}?search={sum}", routes::PROBLEMS), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(ids(&res.body), vec![i64::from(sum)]);

        let res = app
            .get_with_token(&format!("{}?search=graph", routes::PROBLEMS), &admin)
            .await;
        assert_eq!(ids(&res.body), vec![i64::from(other)]);
    }

    #[tokio::test]
    async fn problems_filter_by_visibility() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let public = app.create_problem(&admin, "Public").await;
        let hidden = app.create_hidden_problem(&admin, "Hidden").await;

        let res = app
            .get_with_token(&format!("{}?is_public=false", routes::PROBLEMS), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(ids(&res.body), vec![i64::from(hidden)]);
        let res = app
            .get_with_token(&format!("{}?is_public=true", routes::PROBLEMS), &admin)
            .await;
        assert_eq!(ids(&res.body), vec![i64::from(public)]);
    }

    #[tokio::test]
    async fn problems_filter_by_type_and_checker_format() {
        use sea_orm::{ActiveModelTrait, Set};
        use server::entity::problem;

        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let standard = app.create_problem(&admin, "Standard").await;
        let interactive = app.create_problem(&admin, "Interactive").await;
        problem::ActiveModel {
            id: Set(interactive),
            problem_type: Set("interactive".into()),
            checker_format: Set("testlib".into()),
            ..Default::default()
        }
        .update(&app.db)
        .await
        .unwrap();

        let res = app
            .get_with_token(
                &format!("{}?problem_type=interactive", routes::PROBLEMS),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(ids(&res.body), vec![i64::from(interactive)]);
        let res = app
            .get_with_token(
                &format!("{}?checker_format=exact", routes::PROBLEMS),
                &admin,
            )
            .await;
        assert_eq!(ids(&res.body), vec![i64::from(standard)]);
    }

    #[tokio::test]
    async fn a_bulk_delete_deletes_each_problem_it_may_and_says_why_it_kept_the_rest() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let free = app.create_problem(&admin, "Free").await;
        let in_contest = app.create_problem(&admin, "In a contest").await;
        let contest = app.create_contest(&admin, "Round", false, false).await;
        app.add_problem_to_contest(contest, in_contest, &admin)
            .await;

        let res = app
            .delete_with_body_and_token(
                &format!("{}/bulk", routes::PROBLEMS),
                &json!({ "problem_ids": [free, in_contest, 999_999] }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["done"], json!([free]));
        let refused = res.body["refused"].as_array().expect("refused");
        assert_eq!(refused.len(), 2, "{}", res.text);
        assert_eq!(refused[0]["id"], in_contest);
        assert_eq!(refused[0]["code"], "CONFLICT");
        assert_eq!(refused[1]["id"], 999_999);
        assert_eq!(refused[1]["code"], "NOT_FOUND");

        let res = app.get_with_token(&routes::problem(free), &admin).await;
        assert_eq!(res.status, 404, "the free problem is deleted");
        let res = app
            .get_with_token(&routes::problem(in_contest), &admin)
            .await;
        assert_eq!(res.status, 200, "the contest's problem stays");
    }

    #[tokio::test]
    async fn a_bulk_delete_needs_the_delete_permission() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let setter = app
            .create_user_with_permissions("setter", "password123", &["problem:edit"])
            .await;
        let problem = app.create_problem(&admin, "Kept").await;
        let res = app
            .delete_with_body_and_token(
                &format!("{}/bulk", routes::PROBLEMS),
                &json!({ "problem_ids": [problem] }),
                &setter,
            )
            .await;
        assert_eq!(res.status, 403, "{}", res.text);
    }

    #[tokio::test]
    async fn problems_join_a_contest_together_labelled_after_its_last() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let contest = app.create_contest(&admin, "Round", false, false).await;
        let first = app.create_problem(&admin, "First").await;
        app.add_problem_to_contest(contest, first, &admin).await;
        let second = app.create_problem(&admin, "Second").await;
        let third = app.create_problem(&admin, "Third").await;

        let res = app
            .post_with_token(
                &routes::contest_problems_bulk(contest),
                &json!({ "problem_ids": [second, third, first] }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["done"], json!([second, third]));
        assert_eq!(res.body["refused"][0]["id"], first);
        assert_eq!(res.body["refused"][0]["code"], "CONFLICT");

        let res = app
            .get_with_token(&routes::contest_problems(contest), &admin)
            .await;
        let labels: Vec<(i64, String)> = res
            .body
            .as_array()
            .expect("contest problems")
            .iter()
            .map(|p| {
                (
                    p["problem_id"].as_i64().unwrap(),
                    p["label"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        assert_eq!(
            labels,
            vec![
                (i64::from(first), "A".into()),
                (i64::from(second), "B".into()),
                (i64::from(third), "C".into()),
            ]
        );
    }
}

mod contests {
    use super::*;

    async fn contest_at(app: &TestApp, token: &str, title: &str, start: &str, end: &str) -> i32 {
        let res = app
            .post_with_token(
                routes::CONTESTS,
                &json!({
                    "title": title,
                    "description": "A round.",
                    "activate_time": "2020-01-01T00:00:00Z",
                    "start_time": start,
                    "end_time": end,
                    "is_public": false,
                    "contest_type": "standard",
                }),
                token,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        res.id()
    }

    #[tokio::test]
    async fn contests_are_found_by_id_and_filtered_by_phase() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let past = contest_at(
            &app,
            &admin,
            "Past",
            "2020-01-01T00:00:00Z",
            "2020-01-02T00:00:00Z",
        )
        .await;
        let running = contest_at(
            &app,
            &admin,
            "Now",
            "2020-01-01T00:00:00Z",
            "2099-01-02T00:00:00Z",
        )
        .await;
        let future = contest_at(
            &app,
            &admin,
            "Later",
            "2098-01-01T00:00:00Z",
            "2099-01-02T00:00:00Z",
        )
        .await;

        let res = app
            .get_with_token(&format!("{}?search={future}", routes::CONTESTS), &admin)
            .await;
        assert_eq!(ids(&res.body), vec![i64::from(future)]);

        for (phase, expected) in [("ended", past), ("running", running), ("upcoming", future)] {
            let res = app
                .get_with_token(&format!("{}?phase={phase}", routes::CONTESTS), &admin)
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            assert_eq!(ids(&res.body), vec![i64::from(expected)], "{phase}");
        }
        let res = app
            .get_with_token(&format!("{}?phase=someday", routes::CONTESTS), &admin)
            .await;
        assert_eq!(res.status, 400, "{}", res.text);
    }

    #[tokio::test]
    async fn contests_filter_by_type() {
        use sea_orm::{ActiveModelTrait, Set};
        use server::entity::contest;

        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let relay = app.create_contest(&admin, "Regional", false, false).await;
        let _other = app.create_contest(&admin, "Practice", false, false).await;
        contest::ActiveModel {
            id: Set(relay),
            contest_type: Set(Some("relay".into())),
            ..Default::default()
        }
        .update(&app.db)
        .await
        .unwrap();

        let res = app
            .get_with_token(&format!("{}?contest_type=relay", routes::CONTESTS), &admin)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(ids(&res.body), vec![i64::from(relay)]);
    }

    #[tokio::test]
    async fn a_bulk_delete_deletes_the_contests_it_names() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let a = app.create_contest(&admin, "A", false, false).await;
        let b = app.create_contest(&admin, "B", false, false).await;
        let kept = app.create_contest(&admin, "Kept", false, false).await;

        let res = app
            .delete_with_body_and_token(
                &format!("{}/bulk", routes::CONTESTS),
                &json!({ "contest_ids": [a, b, 424_242] }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["done"], json!([a, b]));
        assert_eq!(res.body["refused"][0]["id"], 424_242);
        assert_eq!(res.body["refused"][0]["code"], "NOT_FOUND");

        let res = app.get_with_token(routes::CONTESTS, &admin).await;
        assert_eq!(ids(&res.body), vec![i64::from(kept)]);
    }
}

mod submissions {
    use super::*;

    #[tokio::test]
    async fn a_contests_submissions_are_found_by_text_as_every_submission_is() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let sums = app.create_problem(&admin, "Sums").await;
        let paths = app.create_problem(&admin, "Paths").await;
        let contest = app.create_contest(&admin, "Round", true, true).await;
        let added = app
            .post_with_token(
                &format!("/api/v1/contests/{contest}/problems/bulk"),
                &json!({ "problem_ids": [sums, paths] }),
                &admin,
            )
            .await;
        assert_eq!(added.body["done"], json!([sums, paths]), "{}", added.text);
        let mut ids = Vec::new();
        for problem in [sums, paths] {
            let res = app
                .post_with_token(
                    &routes::contest_problem_submissions(contest, problem),
                    &json!({ "language": "cpp", "files": [{ "filename": "main.cpp", "content": "int main(){}" }] }),
                    &admin,
                )
                .await;
            assert_eq!(res.status, 201, "{}", res.text);
            ids.push(res.body["id"].as_i64().unwrap());
        }

        let res = app
            .get_with_token(
                &format!("/api/v1/contests/{contest}/submissions?q=PATH"),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(super::ids(&res.body), vec![ids[1]]);
    }

    #[tokio::test]
    async fn a_contests_submissions_are_found_by_their_users_display_name() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let sums = app.create_problem(&admin, "Sums").await;
        let contest = app.create_contest(&admin, "Round", true, true).await;
        let added = app
            .post_with_token(
                &format!("/api/v1/contests/{contest}/problems/bulk"),
                &json!({ "problem_ids": [sums] }),
                &admin,
            )
            .await;
        assert_eq!(added.body["done"], json!([sums]), "{}", added.text);
        let mut ids = Vec::new();
        for name in ["thupc506", "thupc507"] {
            let token = app
                .create_user_with_role(name, "password123", "contestant")
                .await;
            app.register_for_contest(contest, &token).await;
            let res = app
                .post_with_token(
                    &routes::contest_problem_submissions(contest, sums),
                    &json!({ "language": "cpp", "files": [{ "filename": "main.cpp", "content": "int main(){}" }] }),
                    &token,
                )
                .await;
            assert_eq!(res.status, 201, "{}", res.text);
            ids.push(res.body["id"].as_i64().unwrap());
        }
        let users = app.get_with_token(routes::USERS, &admin).await;
        let renamed = users.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["username"] == "thupc506")
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let res = app
            .patch_with_token(
                &format!("{}/{renamed}", routes::USERS),
                &json!({ "display_name": "花花龙" }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);

        let res = app
            .get_with_token(
                // `花花`, percent-encoded.
                &format!("/api/v1/contests/{contest}/submissions?q=%E8%8A%B1%E8%8A%B1"),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(super::ids(&res.body), vec![ids[0]]);

        // Every row is in this contest, so a word of its title finds none.
        let res = app
            .get_with_token(
                &format!("/api/v1/contests/{contest}/submissions?q=round"),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(super::ids(&res.body), Vec::<i64>::new());
    }

    #[tokio::test]
    async fn submissions_are_filtered_by_verdict_in_a_contest_and_across_the_platform() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        let sums = app.create_problem(&admin, "Sums").await;
        let contest = app.create_contest(&admin, "Round", true, true).await;
        let added = app
            .post_with_token(
                &format!("/api/v1/contests/{contest}/problems/bulk"),
                &json!({ "problem_ids": [sums] }),
                &admin,
            )
            .await;
        assert_eq!(added.body["done"], json!([sums]), "{}", added.text);
        let mut ids = Vec::new();
        for verdict in ["Accepted", "WrongAnswer", "WrongAnswer"] {
            let res = app
                .post_with_token(
                    &routes::contest_problem_submissions(contest, sums),
                    &json!({ "language": "cpp", "files": [{ "filename": "main.cpp", "content": "int main(){}" }] }),
                    &admin,
                )
                .await;
            assert_eq!(res.status, 201, "{}", res.text);
            let id = res.body["id"].as_i64().unwrap();
            app.db
                .execute_unprepared(&format!(
                    "UPDATE submission SET verdict = '{verdict}' WHERE id = {id}"
                ))
                .await
                .unwrap();
            ids.push(id);
        }

        for list in [
            format!("/api/v1/contests/{contest}/submissions"),
            "/api/v1/submissions".to_string(),
        ] {
            let res = app
                .get_with_token(&format!("{list}?verdict=WrongAnswer"), &admin)
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            assert_eq!(super::ids(&res.body), vec![ids[2], ids[1]], "{list}");
            assert_eq!(res.body["pagination"]["total"], 2, "{list}");

            let res = app
                .get_with_token(&format!("{list}?verdict=TimeLimitExceeded"), &admin)
                .await;
            assert_eq!(res.status, 200, "{}", res.text);
            assert_eq!(super::ids(&res.body), Vec::<i64>::new(), "{list}");
        }
    }
}

mod users {
    use super::*;

    #[tokio::test]
    async fn users_take_a_role_together_and_give_it_back() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        app.create_user_with_role("alice", "password123", "contestant")
            .await;
        app.create_user_with_role("bob", "password123", "contestant")
            .await;
        let users = app.get_with_token(routes::USERS, &admin).await;
        let id_of = |name: &str| {
            users.body["data"]
                .as_array()
                .unwrap()
                .iter()
                .find(|u| u["username"] == name)
                .unwrap()["id"]
                .as_i64()
                .unwrap()
        };
        let (alice, bob) = (id_of("alice"), id_of("bob"));

        let res = app
            .post_with_token(
                &format!("{}/bulk/roles", routes::USERS),
                &json!({ "user_ids": [alice, bob, 777_777], "role": "problem_setter", "action": "add" }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["done"], json!([alice, bob]));
        assert_eq!(res.body["refused"][0]["id"], 777_777);

        let (app_ref, admin_ref) = (&app, &admin);
        let roles = |id: i64| async move {
            app_ref
                .get_with_token(&routes::user(id as i32), admin_ref)
                .await
                .body["roles"]
                .clone()
        };
        assert!(
            roles(alice)
                .await
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r == "problem_setter")
        );

        let res = app
            .post_with_token(
                &format!("{}/bulk/roles", routes::USERS),
                &json!({ "user_ids": [alice, bob], "role": "problem_setter", "action": "remove" }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["done"], json!([alice, bob]));
        assert!(
            !roles(bob)
                .await
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r == "problem_setter")
        );
    }

    #[tokio::test]
    async fn a_bulk_delete_never_deletes_the_admin_doing_it() {
        let app = TestApp::spawn().await;
        let admin = app
            .create_user_with_role("admin", "password123", "admin")
            .await;
        app.create_user_with_role("carol", "password123", "contestant")
            .await;
        let users = app.get_with_token(routes::USERS, &admin).await;
        let id_of = |name: &str| {
            users.body["data"]
                .as_array()
                .unwrap()
                .iter()
                .find(|u| u["username"] == name)
                .unwrap()["id"]
                .as_i64()
                .unwrap()
        };
        let (me, carol) = (id_of("admin"), id_of("carol"));

        let res = app
            .delete_with_body_and_token(
                &format!("{}/bulk", routes::USERS),
                &json!({ "user_ids": [carol, me] }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        assert_eq!(res.body["done"], json!([carol]));
        assert_eq!(res.body["refused"][0]["id"], me);
        let left = app.get_with_token(routes::USERS, &admin).await;
        let names: Vec<&str> = left.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["username"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["admin"]);
    }
}
