//! The staff search's names: each list goes only to whoever may read it.

use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::common::{TestApp, routes};

const INDEX: &str = "/api/v1/search/index";

fn names<'a>(body: &'a Value, list: &str, field: &str) -> Vec<&'a str> {
    let mut names: Vec<_> = body[list]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row[field].as_str().unwrap())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn each_list_goes_only_to_whoever_may_read_it() {
    let app = TestApp::spawn().await;
    let admin = app
        .create_user_with_role("admin1", "pass1234", "admin")
        .await;
    let setter = app
        .create_user_with_role("setter1", "pass1234", "problem_setter")
        .await;
    let team = app.create_authenticated_user("team1", "pass1234").await;
    let contest = app.create_contest(&admin, "Round 1", true, false).await;
    let other = app.create_contest(&admin, "Round 2", false, false).await;
    let gone = app.create_contest(&admin, "Gone", true, false).await;
    let problem = app.insert_public_problem("Two Sum").await;
    for id in [contest, gone] {
        app.add_problem_to_contest(id, problem, &admin).await;
    }
    let res = app
        .post_with_token(&routes::contest_register(contest), &json!({}), &team)
        .await;
    assert!(res.status == 200 || res.status == 201, "{}", res.text);
    app.db
        .execute_unprepared(&format!(
            "UPDATE contest_user SET room = 'Lab 1', seat = 'A7', members = '[\"王小明\"]'; \
             UPDATE contest SET deleted_at = now() WHERE id = {gone}"
        ))
        .await
        .unwrap();

    let read = app
        .get_with_token(&format!("{INDEX}?contest_id={contest}"), &admin)
        .await;
    assert_eq!(read.status, 200, "{}", read.text);
    assert_eq!(
        names(&read.body, "contests", "title"),
        ["Round 1", "Round 2"]
    );
    assert_eq!(names(&read.body, "problems", "title"), ["Two Sum"]);
    assert_eq!(
        names(&read.body, "users", "username"),
        ["admin1", "setter1", "team1"]
    );
    let labelled = read.body["contest_problems"].as_array().unwrap();
    assert_eq!(labelled.len(), 1, "a deleted contest's are left out");
    assert_eq!(labelled[0]["contest_id"], contest);
    assert_eq!(labelled[0]["title"], "Two Sum");
    let seated = &read.body["contestants"][0];
    assert_eq!(seated["username"], "team1");
    assert_eq!(seated["seat"], "A7");
    assert_eq!(seated["members"], json!(["王小明"]));
    assert_eq!(read.body["truncated"], false);

    let read = app
        .get_with_token(&format!("{INDEX}?contest_id={other}"), &admin)
        .await;
    assert_eq!(read.body["contestants"], json!([]));

    let read = app
        .get_with_token(&format!("{INDEX}?contest_id={contest}"), &setter)
        .await;
    assert_eq!(read.status, 200, "{}", read.text);
    assert_eq!(names(&read.body, "problems", "title"), ["Two Sum"]);
    for list in ["contests", "contest_problems", "contestants"] {
        assert_eq!(read.body[list], json!([]), "{list}");
    }

    let read = app.get_with_token(INDEX, &team).await;
    assert_eq!(read.status, 403, "{}", read.text);
}
