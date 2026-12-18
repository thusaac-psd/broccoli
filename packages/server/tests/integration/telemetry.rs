//! The browser telemetry endpoints take no sign-in, so each is capped per
//! client address: a page stuck in an error loop, or a script posting in
//! one, is refused past its minute's share instead of filling the log.

use crate::common::TestApp;
use serde_json::json;
use server::services::ip_quota::{CLIENT_ERRORS, CLIENT_VITALS};

const ERRORS: &str = "/api/v1/telemetry/errors";
const VITALS: &str = "/api/v1/telemetry/vitals";

#[tokio::test]
async fn error_reports_past_an_addresss_share_are_rate_limited() {
    let app = TestApp::spawn().await;
    for i in 0..CLIENT_ERRORS.limit {
        // Repeats of one message are dropped quietly, not refused.
        let res = app
            .post_without_token(ERRORS, &json!({ "message": "Script error.", "repeats": i }))
            .await;
        assert_eq!(res.status, 204, "report {i}: {}", res.text);
    }
    let res = app
        .post_without_token(ERRORS, &json!({ "message": "another" }))
        .await;
    assert_eq!(res.status, 429, "{}", res.text);
    assert_eq!(res.body["code"], "RATE_LIMITED");

    // Vitals count apart: an error loop never costs a page its vitals.
    let res = app
        .post_without_token(
            VITALS,
            &json!({ "vitals": [{ "name": "LCP", "value": 1.0 }] }),
        )
        .await;
    assert_eq!(res.status, 204, "{}", res.text);
}

#[tokio::test]
async fn vitals_past_an_addresss_share_are_rate_limited() {
    let app = TestApp::spawn().await;
    let body = json!({ "vitals": [{ "name": "CLS", "value": 0.1 }] });
    for i in 0..CLIENT_VITALS.limit {
        let res = app.post_without_token(VITALS, &body).await;
        assert_eq!(res.status, 204, "batch {i}: {}", res.text);
    }
    let res = app.post_without_token(VITALS, &body).await;
    assert_eq!(res.status, 429, "{}", res.text);
    assert_eq!(res.body["code"], "RATE_LIMITED");
}
