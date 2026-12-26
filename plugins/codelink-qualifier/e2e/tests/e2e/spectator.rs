//! What someone who has not signed in reads of a qualifier.

use serde_json::json;

use crate::common::E2eTestApp;

/// A guest reads the standings once the contest publishes its results, without
/// the submission ids only staff may open, and never the contest's rules page.
#[tokio::test(flavor = "multi_thread")]
async fn a_guest_reads_the_standings_of_a_qualifier_that_publishes_its_results() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("qguest_admin", "password", "admin")
        .await;
    let player = app
        .create_authenticated_user("qguest_player", "password")
        .await;
    let contest = app
        .create_typed_contest(&admin, "Public qualifier", "codelink-qualifier", true, true)
        .await;
    let problem = app.create_problem(&admin, "Public qualifier A").await;
    app.add_problem_to_contest_with_label(contest, problem, "A", &admin)
        .await;
    app.register_for_contest(contest, &player).await;
    let player_id = crate::clock::user_id(&app, "qguest_player").await;
    let submission =
        crate::clock::seed_accepted(&app, player_id, problem, contest, chrono::Utc::now()).await;
    let base =
        format!("/api/v1/p/codelink-qualifier/api/plugins/codelink-qualifier/contests/{contest}");
    let standings = format!("{base}/standings");

    let res = app.get_without_token(&standings).await;
    assert_eq!(res.status, 404, "{}", res.text);

    let res = app
        .patch_with_token(
            &format!("/api/v1/contests/{contest}"),
            &json!({ "public_results": true }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);

    let cell = problem.to_string();
    let res = app.get_without_token(&standings).await;
    assert_eq!(res.status, 200, "{}", res.text);
    let row = &res.body["rows"][0];
    assert_eq!(row["username"], "qguest_player", "{}", res.text);
    assert_eq!(row["problems"][&cell]["status"], "credited", "{}", res.text);
    assert!(!res.text.contains("submission_id"), "{}", res.text);

    // The board is shared by the viewers of one kind only: a contestant's has
    // no submission ids either, and staff's has them.
    let res = app.get_with_token(&standings, &player).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(!res.text.contains("submission_id"), "{}", res.text);
    let res = app.get_with_token(&standings, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(
        res.body["rows"][0]["problems"][&cell]["submission_id"], submission,
        "{}",
        res.text
    );

    let res = app.get_without_token(&format!("{base}/info")).await;
    assert_eq!(res.status, 401, "{}", res.text);
}
