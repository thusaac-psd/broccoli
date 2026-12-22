//! Where a contestant stands on each problem of a contest: only their own
//! submissions count, and only as far as they may see each result.

use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Set};
use serde_json::{Value, json};
use server::entity::{submission, user};

use crate::common::{TestApp, routes};

fn progress(contest: i32) -> String {
    format!("{}/progress", routes::contest_submissions(contest))
}

async fn judge(app: &TestApp, submission: i32, status: &str, verdict: Option<&str>) {
    let verdict = verdict.map_or("NULL".to_owned(), |v| format!("'{v}'"));
    app.db
        .execute_unprepared(&format!(
            "UPDATE submission SET status = '{status}', verdict = {verdict} WHERE id = {submission}"
        ))
        .await
        .unwrap();
}

struct Fixture {
    app: TestApp,
    contest: i32,
    problems: Vec<i32>,
    alice: String,
    bob: String,
}

/// A running contest that shows every participant's submissions, so another
/// contestant's rows are within reach of a list and must still not count.
async fn fixture(app: TestApp) -> Fixture {
    let admin = app
        .create_user_with_role("admin", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Progress", true, true).await;
    let mut problems = Vec::new();
    for label in ["A", "B", "C"] {
        let problem = app.insert_public_problem(label).await;
        let res = app
            .post_with_token(
                &routes::contest_problems(contest),
                &json!({ "problem_id": problem, "label": label }),
                &admin,
            )
            .await;
        assert_eq!(res.status, 201, "{}", res.text);
        problems.push(problem);
    }
    let alice = app.create_authenticated_user("alice", "pass1234").await;
    let bob = app.create_authenticated_user("bob", "pass1234").await;
    for token in [&alice, &bob] {
        let res = app
            .post_with_token(&routes::contest_register(contest), &json!({}), token)
            .await;
        assert!(res.status == 200 || res.status == 201, "{}", res.text);
    }
    Fixture {
        app,
        contest,
        problems,
        alice,
        bob,
    }
}

impl Fixture {
    /// Insert `username`'s submission, still waiting to be judged.
    async fn submit(&self, problem: usize, username: &str) -> i32 {
        let owner = user::Entity::find()
            .filter(user::Column::Username.eq(username))
            .one(&self.app.db)
            .await
            .unwrap()
            .unwrap();
        self.app
            .insert_submission(submission::ActiveModel {
                files: Set(json!([{ "filename": "main.cpp", "content": "int main() {}" }])),
                language: Set("cpp".into()),
                user_id: Set(owner.id),
                problem_id: Set(self.problems[problem]),
                contest_id: Set(Some(self.contest)),
                contest_type: Set("standard".into()),
                status: Set(common::SubmissionStatus::Queued),
                judge_epoch: Set(0),
                created_at: Set(chrono::Utc::now()),
                ..Default::default()
            })
            .await
            .id
    }

    async fn judged(&self, problem: usize, username: &str, verdict: &str) -> i32 {
        let id = self.submit(problem, username).await;
        judge(&self.app, id, "Judged", Some(verdict)).await;
        id
    }

    async fn progress(&self, token: &str) -> Value {
        let res = self
            .app
            .get_with_token(&progress(self.contest), token)
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
        res.body
    }
}

#[tokio::test]
async fn progress_is_the_furthest_of_the_callers_own_submissions() {
    let f = fixture(TestApp::spawn().await).await;
    let (a, b) = (f.problems[0], f.problems[1]);
    assert_eq!(f.progress(&f.alice).await, json!([]));

    f.judged(0, "alice", "Accepted").await;
    f.judged(0, "alice", "WrongAnswer").await;
    let failed = f.submit(1, "alice").await;
    judge(&f.app, failed, "CompilationError", None).await;
    f.judged(2, "bob", "Accepted").await;

    assert_eq!(
        f.progress(&f.alice).await,
        json!([
            { "problem_id": a, "progress": "solved" },
            { "problem_id": b, "progress": "tried" },
        ])
    );
    assert_eq!(
        f.progress(&f.bob).await,
        json!([{ "problem_id": f.problems[2], "progress": "solved" }])
    );

    f.submit(1, "alice").await;
    assert_eq!(
        f.progress(&f.alice).await[1],
        json!({ "problem_id": b, "progress": "judging" })
    );
}

/// A hidden result reads the same whatever it is, or the mark would tell it.
#[tokio::test]
async fn a_result_hidden_from_the_caller_says_only_that_it_is_hidden() {
    let f = fixture(TestApp::spawn_with_plugins().await).await;
    let accepted = f.judged(0, "alice", "Accepted").await;
    let wrong = f.judged(1, "alice", "WrongAnswer").await;
    for (key, value) in [
        (
            "redact_resource_keys",
            format!("submission:{accepted},submission:{wrong}"),
        ),
        ("redact_resource_fields", "status".to_owned()),
    ] {
        let route = routes::plugin_proxy("server-plugin", &format!("kv/{key}"));
        let res = f
            .app
            .post_without_token(&route, &json!({ "value": value }))
            .await;
        assert_eq!(res.status, 200, "{}", res.text);
    }

    assert_eq!(
        f.progress(&f.alice).await,
        json!([
            { "problem_id": f.problems[0], "progress": "withheld" },
            { "problem_id": f.problems[1], "progress": "withheld" },
        ])
    );
}

#[tokio::test]
async fn a_contest_out_of_reach_has_no_progress() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin", "pass1234", "admin")
        .await;
    let contest = app.create_contest(&admin, "Private", false, true).await;
    let outsider = app.create_authenticated_user("outsider", "pass1234").await;
    let res = app.get_with_token(&progress(contest), &outsider).await;
    assert_eq!(res.status, 404, "{}", res.text);
}
