//! Balloons for onsite contests: every problem a contestant solves earns a
//! balloon, which runners take to the contestant's seat. The queue is read
//! from the contest's accepted submissions (`board`); the plugin stores only
//! what runners did and each problem's balloon color.

pub mod board;
pub mod config;
pub mod handlers;
pub mod refusal;
pub mod schema;

#[cfg(target_arch = "wasm32")]
mod entry {
    use broccoli_server_sdk::prelude::*;
    use extism_pdk::{FnResult, plugin_fn};

    use crate::{handlers, schema};

    #[plugin_fn]
    pub fn init() -> FnResult<String> {
        let host = Host::new();
        schema::create_tables(&host)?;
        Ok("ok".into())
    }

    /// Tells the contest's runners, after each result, that the balloons
    /// may have moved (`balloons.board`).
    #[plugin_fn]
    pub fn announce_result(input: String) -> FnResult<String> {
        Ok(handlers::announce_result(&Host::new(), &input)?)
    }

    macro_rules! http_entry {
        ($name:ident => $handler:path) => {
            #[plugin_fn]
            pub fn $name(input: String) -> FnResult<String> {
                run_api_handler(&input, $handler)
            }
        };
        ($name:ident(body) => $handler:path) => {
            #[plugin_fn]
            pub fn $name(input: String) -> FnResult<String> {
                run_api_handler(&input, |host, req| {
                    $handler(
                        host,
                        req,
                        parse_body(req, crate::refusal::Refusal::InvalidRequestBody)?,
                    )
                })
            }
        };
    }

    http_entry!(api_board => handlers::handle_board);
    http_entry!(api_teams => handlers::handle_teams);
    http_entry!(api_lines => handlers::handle_lines);
    http_entry!(api_summary => handlers::handle_summary);
    http_entry!(api_mine => handlers::handle_mine);
    http_entry!(api_claim(body) => handlers::handle_claim);
    http_entry!(api_release(body) => handlers::handle_release);
    http_entry!(api_deliver(body) => handlers::handle_deliver);
    http_entry!(api_undeliver(body) => handlers::handle_undeliver);
    http_entry!(api_retrieved(body) => handlers::handle_retrieved);
    http_entry!(api_set_colors(body) => handlers::handle_set_colors);
    http_entry!(api_deliveries => handlers::handle_deliveries);
}
