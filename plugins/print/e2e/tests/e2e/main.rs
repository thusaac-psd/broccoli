// Tests are clients: they read the wall clock the way a contestant's machine
// does. The server itself keeps time by the platform clock.
#![allow(clippy::disallowed_methods)]

mod common {
    pub use plugin_e2e_support::*;
    use serde_json::{Value, json};

    /// The plugins these tests boot the server with.
    pub fn stack() -> E2eOptions {
        plugin_e2e_support::stack_with(&["print"])
    }

    /// Where the print plugin's routes are served.
    pub const ROUTES: &str = "/api/v1/p/print/api/plugins/print";

    /// One print station: its token, and the contest it names on every
    /// request when that contest lists it.
    pub struct Desk<'a> {
        pub app: &'a E2eTestApp,
        pub token: &'a str,
        pub contest: Option<i32>,
    }

    /// A deployment-wide station.
    pub fn desk<'a>(app: &'a E2eTestApp, token: &'a str) -> Desk<'a> {
        Desk {
            app,
            token,
            contest: None,
        }
    }

    impl Desk<'_> {
        /// The status and JSON the server answers the station's request with.
        async fn call(
            &self,
            method: reqwest::Method,
            path: &str,
            query: &[(&str, String)],
            body: Option<Value>,
        ) -> (u16, Value) {
            let mut req = self
                .app
                .client
                .request(
                    method,
                    format!("{}{ROUTES}/stations{path}", self.app.base_url),
                )
                .query(query)
                .header("Authorization", format!("PrintStation {}", self.token));
            if let Some(contest) = self.contest {
                req = req.query(&[("contest_id", contest)]);
            }
            if let Some(body) = body {
                req = req.json(&body);
            }
            let res = req.send().await.expect("station request");
            let status = res.status().as_u16();
            (status, res.json().await.unwrap_or(Value::Null))
        }

        /// Checks in holding `holding`, and answers the voided job ids.
        pub async fn check_in(&self, printers: Value, holding: &[(i64, &str)]) -> Vec<i64> {
            let holding: Vec<Value> = holding
                .iter()
                .map(|(job, claim)| json!({ "job_id": job, "claim_id": claim }))
                .collect();
            let (status, body) = self
                .call(
                    reqwest::Method::POST,
                    "/heartbeat",
                    &[],
                    Some(json!({ "printers": printers, "holding": holding })),
                )
                .await;
            assert_eq!(status, 200, "{body}");
            serde_json::from_value(body["void"].clone()).expect("voided jobs")
        }

        /// Checks in with each of `printers` ready.
        pub async fn ready(&self, printers: &[&str]) {
            let printers: Vec<Value> = printers
                .iter()
                .map(|name| json!({ "name": name, "state": "ready" }))
                .collect();
            self.check_in(json!(printers), &[]).await;
        }

        /// The jobs offered while `free` printers wait for one.
        pub async fn offered(&self, free: &[&str], limit: usize) -> Vec<Value> {
            let query = [
                ("printers", json!(free).to_string()),
                ("limit", limit.to_string()),
            ];
            let (status, body) = self.call(reqwest::Method::GET, "/jobs", &query, None).await;
            assert_eq!(status, 200, "{body}");
            body["data"].as_array().expect("jobs").clone()
        }

        /// The ids of the offered jobs.
        pub async fn offered_ids(&self, free: &[&str]) -> Vec<i64> {
            let jobs = self.offered(free, 20).await;
            jobs.iter().map(|j| j["id"].as_i64().unwrap()).collect()
        }

        /// The claim's name, or the status that refused it.
        pub async fn claim(&self, id: i64, printer: &str) -> Result<String, u16> {
            let (status, body) = self
                .call(
                    reqwest::Method::POST,
                    &format!("/jobs/{id}/claim"),
                    &[],
                    Some(json!({ "printer": printer })),
                )
                .await;
            if status != 200 {
                return Err(status);
            }
            Ok(body["claim_id"].as_str().expect("claim id").to_string())
        }

        /// Reports on job `id` under `claim`, answering the status.
        pub async fn report(&self, id: i64, claim: &str, mut body: Value) -> u16 {
            body["claim_id"] = json!(claim);
            let path = format!("/jobs/{id}/status");
            self.call(reqwest::Method::POST, &path, &[], Some(body))
                .await
                .0
        }
    }
}

mod config;
mod queue;
mod station;
mod stations;
