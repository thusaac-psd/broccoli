//! 下午场 (afternoon session) bracket plugin.
//!
//! Implements a single-elimination bracket in which each player ranks the
//! opponent's problems. All bracket state, ordering, visibility and judging
//! logic lives in this plugin; the host knows nothing about brackets, rounds,
//! matches or 小局.

pub mod bracket;
pub mod clock;
pub mod decide;
pub mod executor;
pub mod feedback;
pub mod gate;
pub mod judging;
pub mod machine;
pub mod model;
pub mod ordering;
pub mod refusal;
pub mod routes;
pub mod setup;
pub mod stages;
pub mod storage;
#[cfg(test)]
mod test_support;
pub mod timers;
pub mod visibility;

#[cfg(target_arch = "wasm32")]
use extism_pdk::{FnResult, plugin_fn};

#[cfg(target_arch = "wasm32")]
use broccoli_server_sdk::prelude::*;

#[cfg(target_arch = "wasm32")]
use crate::refusal::Refusal;

// -- Plugin entry points -------------------------------------------------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn init() -> FnResult<String> {
    let host = Host::new();
    // Games keep wall-clock deadlines and stages open at wall-clock starts,
    // so the type does not follow the contest clock, and the host refuses to
    // pause a bracket (`ContestTypeOptions::follows_contest_clock`). A game's
    // submission is accepted or not (score 1 or 0), so it shows no points.
    host.registry.register_contest_type_with_options(
        "codelink-bracket",
        "handle_codelink_bracket_submission",
        "handle_codelink_bracket_code_run",
        broccoli_server_sdk::ContestTypeOptions {
            submission_admission: true,
            pass_fail: true,
            ..Default::default()
        },
    )?;
    host.log
        .info("codelink-bracket contest plugin registered")?;
    Ok("ok".into())
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_get_setup(input: String) -> FnResult<String> {
    run_api_handler(&input, setup::handle_get_setup)
}

// -- API: POST /contests/{contest_id}/setup ------------------------------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_setup(input: String) -> FnResult<String> {
    run_api_handler(&input, |host, req| {
        setup::handle_setup(host, req, parse_body(req, Refusal::InvalidRequestBody)?)
    })
}

// -- API: POST /contests/{contest_id}/matches/{match_id}/order -----------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_order(input: String) -> FnResult<String> {
    run_api_handler(&input, |host, req| {
        ordering::handle_order(host, req, parse_body(req, Refusal::InvalidRequestBody)?)
    })
}

// -- API: POST /contests/{contest_id}/matches/{match_id}/start -----------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_start(input: String) -> FnResult<String> {
    run_api_handler(&input, routes::handle_start)
}

// -- API: POST /contests/{contest_id}/matches/{match_id}/force-decide ----

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_force_decide(input: String) -> FnResult<String> {
    run_api_handler(&input, |host, req| {
        routes::handle_force_decide(host, req, parse_body(req, Refusal::InvalidRequestBody)?)
    })
}

// -- API: GET /contests/{contest_id}/bracket ------------------------------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_get_bracket(input: String) -> FnResult<String> {
    run_api_handler(&input, routes::handle_get_bracket)
}

// -- API: GET /contests/{contest_id}/matches/{match_id} -------------------

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn api_get_match(input: String) -> FnResult<String> {
    run_api_handler(&input, routes::handle_get_match)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_frontend_contract_is_current() {
        broccoli_server_sdk::testing::Contract::new()
            .route("api_get_setup", crate::setup::handle_get_setup)
            .route_with_body("api_setup", crate::setup::handle_setup)
            .route_with_body("api_order", crate::ordering::handle_order)
            .route("api_start", crate::routes::handle_start)
            .route_with_body("api_force_decide", crate::routes::handle_force_decide)
            .route("api_get_bracket", crate::routes::handle_get_bracket)
            .route("api_get_match", crate::routes::handle_get_match)
            .check();
    }
}
