use broccoli_server_sdk::api::RouteAnswer;
use broccoli_server_sdk::prelude::*;
use codelink_qualifier::api;
use serde_json::json;

/// `handle_contest_info`'s answer as the caller reads it.
fn handle_contest_info(
    host: &Host,
    req: &PluginHttpRequest,
) -> Result<PluginHttpResponse, ApiError> {
    api::handle_contest_info(host, req).and_then(RouteAnswer::into_response)
}

/// `handle_standings`' answer as the caller reads it.
fn handle_standings(host: &Host, req: &PluginHttpRequest) -> Result<PluginHttpResponse, ApiError> {
    api::handle_standings(host, req).and_then(RouteAnswer::into_response)
}

/// A request to contest 7, as the host forwards it once it has checked the
/// caller may read the contest.
fn request() -> PluginHttpRequest {
    request_at("running")
}

/// The contest's clock, as `contest::clock` reads it: an hour from epoch 0,
/// never paused, nobody started late or given extra time.
fn queue_clock(host: &Host) {
    host.db.queue_query_result(json!([
        {"start_ms": 0, "end_ms": 3_600_000, "now_ms": 0, "pauses": [],
         "latest_lag_ms": 0, "latest_overtime_ms": 0, "held_since_ms": null}
    ]));
}

fn request_at(phase: &str) -> PluginHttpRequest {
    serde_json::from_value(json!({
        "method": "GET", "params": {"contest_id": "7"},
        "contest": {
            "id": 7, "contest_type": "codelink-qualifier", "is_public": true,
            "phase": phase, "participant": false
        }
    }))
    .unwrap()
}

#[test]
fn standings_show_global_slot_competition_and_unfinished_judgements() {
    let host = Host::mock();
    host.config
        .seed("contest_problem", "7:2", "problem", json!({"points": 2}));
    host.db.queue_query_result(json!([
        {"problem_id": 1, "label": "A"}, {"problem_id": 2, "label": "B"}
    ]));
    host.db.queue_query_result(json!([
        {"user_id": 1, "username": "one", "display_name": "  第一位选手  "},
        {"user_id": 2, "username": "two", "display_name": " \t"},
        {"user_id": 3, "username": "three", "display_name": null}
    ]));
    host.db.queue_query_result(json!([
        {"submission_id": 1, "user_id": 1, "problem_id": 1, "created_ms": 1000, "status": "Judged", "verdict": "Accepted"},
        {"submission_id": 2, "user_id": 2, "problem_id": 1, "created_ms": 2000, "status": "Judged", "verdict": "Accepted"},
        {"submission_id": 3, "user_id": 3, "problem_id": 1, "created_ms": 3000, "status": "Judged", "verdict": "Accepted"},
        {"submission_id": 4, "user_id": 1, "problem_id": 2, "created_ms": 4000, "status": "Judged", "verdict": "Accepted"},
        {"submission_id": 5, "user_id": 3, "problem_id": 2, "created_ms": 5000, "status": "Running", "verdict": null}
    ]));
    queue_clock(&host);
    let response = handle_standings(&host, &request()).unwrap();
    assert_eq!(response.status, 200);
    let body = response.body.unwrap();
    assert_eq!(body["phase"], "during");
    assert_eq!(body["ranking"], "points", "the ranking it was asked for");
    assert_eq!(body["expected_problem_count"], 20);
    assert_eq!(body["solves_to_qualify"], 3);
    assert_eq!(body["advancement_slots"], 16);
    assert_eq!(body["problem_count"], 2);
    assert_eq!(body["scoreboard_refresh_seconds"], 5);
    assert_eq!(body["qualified_count"], 1);
    assert_eq!(body["pending_submissions"], 1);
    assert_eq!(body["rows"][0]["user_id"], 1);
    assert_eq!(body["rows"][0]["username"], "one");
    assert_eq!(body["rows"][0]["display_name"], "第一位选手");
    assert_eq!(body["rows"][1]["display_name"], "two");
    assert_eq!(body["rows"][2]["display_name"], "three");
    assert_eq!(body["problems"][0]["awards"][0]["username"], "one");
    assert_eq!(
        body["problems"][0]["awards"][0]["display_name"],
        "第一位选手"
    );
    assert_eq!(body["problems"][0]["awards"][1]["display_name"], "two");
    assert_eq!(body["rows"][0]["credited"], 2);
    assert_eq!(body["rows"][0]["score"], 3);
    assert_eq!(body["rows"][0]["qualification_verdict"], "qualified");
    assert_eq!(body["rows"][2]["problems"]["1"]["status"], "slots_full");
    assert_eq!(body["problems"][1]["remaining"], 1);
    assert_eq!(body["problems"][1]["points"], 2);
    assert!(body["advancement"].is_null());
}

#[test]
fn standings_expose_only_pending_or_confirmed_verdicts_and_no_tentative_qualification() {
    let host = Host::mock();
    host.config
        .seed("contest_problem", "7:2", "problem", json!({"points": 2}));
    host.db.queue_query_result(json!([
        {"problem_id": 1, "label": "A"}, {"problem_id": 2, "label": "B"}
    ]));
    host.db.queue_query_result(json!([
        {"user_id": 1, "username": "one"}, {"user_id": 2, "username": "two"},
        {"user_id": 3, "username": "three"}
    ]));
    host.db.queue_query_result(json!([
        {"submission_id": 1, "user_id": 1, "problem_id": 1, "created_ms": 1000, "status": "Running", "verdict": null},
        {"submission_id": 2, "user_id": 2, "problem_id": 1, "created_ms": 2000, "status": "Judged", "verdict": "Accepted"},
        {"submission_id": 3, "user_id": 3, "problem_id": 1, "created_ms": 3000, "status": "Judged", "verdict": "Accepted"},
        {"submission_id": 4, "user_id": 3, "problem_id": 2, "created_ms": 4000, "status": "Judged", "verdict": "Accepted"}
    ]));
    queue_clock(&host);
    let body = handle_standings(&host, &request()).unwrap().body.unwrap();
    assert_eq!(body["qualified_count"], 0);
    assert!(body.get("confirmed_qualified_count").is_none());
    let rows = body["rows"].as_array().unwrap();
    for contestant in rows {
        assert!(contestant.get("qualified").is_none());
        assert!(contestant.get("qualification_confirmed").is_none());
        assert!(contestant["qualified_at_seconds"].is_null());
        assert_eq!(
            contestant["qualification_verdict"],
            if contestant["user_id"] == 3 {
                json!("pending")
            } else {
                json!(null)
            }
        );
    }
}

#[test]
fn rules_and_standings_use_the_same_contest_config_and_actual_problem_count() {
    let host = Host::mock();
    host.config.seed(
        "contest",
        "7",
        "contest",
        json!({
            "expected_problem_count": 8,
            "slots_per_problem": 3,
            "solves_to_qualify": 1,
            "scoreboard_refresh_seconds": 0,
        }),
    );
    host.db.queue_query_result(json!([{"problem_count": 1}]));
    let rules = handle_contest_info(&host, &request())
        .unwrap()
        .body
        .unwrap();

    host.db
        .queue_query_result(json!([{"problem_id": 1, "label": "A"}]));
    host.db.queue_query_result(json!([
        {"user_id": 1, "username": "one"}, {"user_id": 2, "username": "two"},
        {"user_id": 3, "username": "three"}, {"user_id": 4, "username": "four"}
    ]));
    host.db.queue_query_result(
        serde_json::to_value(
            (1..=4)
                .map(|id| {
                    json!({
                        "submission_id": id, "user_id": id, "problem_id": 1,
                        "created_ms": id * 1000, "status": "Judged", "verdict": "Accepted"
                    })
                })
                .collect::<Vec<_>>(),
        )
        .unwrap(),
    );
    queue_clock(&host);
    let standings = handle_standings(&host, &request()).unwrap().body.unwrap();
    for field in [
        "expected_problem_count",
        "slots_per_problem",
        "solves_to_qualify",
        "advancement_slots",
        "scoreboard_refresh_seconds",
        "problem_count",
    ] {
        assert_eq!(standings[field], rules[field], "{field}");
    }
    assert_eq!(rules["expected_problem_count"], 8);
    assert_eq!(rules["problem_count"], 1);
    assert_eq!(rules["scoreboard_refresh_seconds"], 0);
    assert_eq!(standings["qualified_count"], 3);
    assert_eq!(
        standings["problems"][0]["awards"].as_array().unwrap().len(),
        3
    );
    assert_eq!(standings["rows"][3]["credited"], 0);
}

#[test]
fn final_advancement_is_available_only_after_the_contest_and_all_judging_finish() {
    for (phase, pending) in [
        ("upcoming", false),
        ("running", false),
        ("ended", true),
        ("ended", false),
    ] {
        let host = Host::mock();
        host.config
            .seed("contest_problem", "7:2", "problem", json!({"points": 2}));
        host.db.queue_query_result(json!([
            {"problem_id": 1, "label": "A"}, {"problem_id": 2, "label": "B"}
        ]));
        host.db.queue_query_result(json!([
            {"user_id": 1, "username": "one"}, {"user_id": 2, "username": "two"},
            {"user_id": 3, "username": "three"}, {"user_id": 4, "username": "four"}
        ]));
        // Before the start a contestant's board reads nobody's submissions.
        if phase != "upcoming" {
            host.db.queue_query_result(json!([
            {"submission_id": 1, "user_id": 1, "problem_id": 1, "created_ms": 1000, "status": "Judged", "verdict": "Accepted"},
            {"submission_id": 2, "user_id": 1, "problem_id": 2, "created_ms": 2000, "status": "Judged", "verdict": "Accepted"},
            {"submission_id": 3, "user_id": 2, "problem_id": 2, "created_ms": 3000, "status": "Judged", "verdict": "Accepted"},
            {"submission_id": 4, "user_id": 3, "problem_id": 1, "created_ms": 4000, "status": (if pending { "Running" } else { "Judged" }), "verdict": (if pending { None } else { Some("Accepted") })}
        ]));
        }
        queue_clock(&host);
        let body = handle_standings(&host, &request_at(phase))
            .unwrap()
            .body
            .unwrap();
        if phase != "ended" || pending {
            assert!(body["advancement"].is_null());
        } else {
            assert_eq!(
                body["advancement"],
                json!({
                    "direct_user_ids": [1], "reserve_user_ids": [2, 3], "unfilled_slots": 13,
                    "over_capacity": 0
                })
            );
            assert_eq!(body["qualified_count"], 1);
        }
    }
}

#[test]
fn invalid_problem_configuration_is_not_treated_as_a_one_point_problem() {
    let host = Host::mock();
    host.config
        .seed("contest_problem", "7:1", "problem", json!({"points": 3}));
    host.db
        .queue_query_result(json!([{"problem_id": 1, "label": "A"}]));
    assert_eq!(
        handle_standings(&host, &request())
            .unwrap_err()
            .into_response()
            .status,
        500
    );
    assert_eq!(host.db.queries().len(), 1);
}

#[test]
fn rules_endpoint_does_not_mask_bad_configuration() {
    let host = Host::mock();
    host.config
        .seed("contest", "7", "contest", json!({"solves_to_qualify": 0}));
    for handler in [handle_contest_info, handle_standings] {
        let error = handler(&host, &request()).unwrap_err().into_response();
        assert_eq!(error.status, 500);
    }
}

/// More direct qualifiers than advancement places is a conflict for the
/// organizers, which the standings report: the route still answers every
/// viewer.
#[test]
fn standings_report_more_direct_qualifiers_than_places() {
    let host = Host::mock();
    host.config.seed(
        "contest",
        "7",
        "contest",
        json!({ "solves_to_qualify": 1, "advancement_slots": 1 }),
    );
    host.db
        .queue_query_result(json!([{"problem_id": 1, "label": "A"}]));
    host.db.queue_query_result(json!([
        {"user_id": 1, "username": "one"}, {"user_id": 2, "username": "two"}
    ]));
    host.db.queue_query_result(json!([
        {"submission_id": 1, "user_id": 1, "problem_id": 1, "created_ms": 1000, "status": "Judged", "verdict": "Accepted"},
        {"submission_id": 2, "user_id": 2, "problem_id": 1, "created_ms": 2000, "status": "Judged", "verdict": "Accepted"}
    ]));
    queue_clock(&host);
    let response = handle_standings(&host, &request_at("ended")).unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(
        response.body.unwrap()["advancement"],
        json!({
            "direct_user_ids": [1, 2], "reserve_user_ids": [], "unfilled_slots": 0,
            "over_capacity": 1
        })
    );
}

#[test]
fn standings_in_an_unknown_ranking_are_refused() {
    let host = Host::mock();
    let mut req = request();
    req.query.insert("ranking".into(), "time".into());
    let refused = handle_standings(&host, &req).unwrap_err();
    let response = refused.into_response();
    assert_eq!(response.status, 400);
    assert_eq!(response.body.unwrap()["code"], "UNKNOWN_RANKING");
}
