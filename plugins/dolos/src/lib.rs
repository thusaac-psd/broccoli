//! Source code similarity checks for contests, powered by a port of Dolos.
//! Results are flags for staff to review; nothing here changes a verdict.

pub mod config;
pub mod engine;
pub mod handlers;
pub mod jobs;
pub mod refusal;
pub mod schema;
pub mod store;

#[cfg(target_arch = "wasm32")]
mod entry {
    use broccoli_server_sdk::prelude::*;
    use extism_pdk::{FnResult, plugin_fn};
    use serde::Deserialize;

    use crate::{handlers, jobs, schema};

    #[plugin_fn]
    pub fn init() -> FnResult<String> {
        let host = Host::new();
        schema::create_tables(&host)?;
        // The sweep fails lost runs and queues after-contest checks; booking
        // it now replaces any booking an earlier start made.
        jobs::schedule_sweep(&host, jobs::now_ms(&host)?)?;
        Ok("ok".into())
    }

    /// `[[server.timers]] function = "on_timer"`.
    #[plugin_fn]
    pub fn on_timer(input: String) -> FnResult<String> {
        #[derive(Deserialize)]
        struct TimerCallbackInput {
            key: String,
        }
        let host = Host::new();
        let input: TimerCallbackInput = serde_json::from_str(&input)?;
        jobs::on_timer(&host, &input.key)?;
        Ok("ok".into())
    }

    macro_rules! http_entry {
        ($name:ident => $handler:path) => {
            #[plugin_fn]
            pub fn $name(input: String) -> FnResult<String> {
                run_api_handler(&input, $handler)
            }
        };
    }

    http_entry!(api_overview => handlers::handle_overview);
    http_entry!(api_start_runs => handlers::handle_start_runs);
    http_entry!(api_list_pairs => handlers::handle_list_pairs);
    http_entry!(api_get_pair => handlers::handle_get_pair);
    http_entry!(api_clusters => handlers::handle_clusters);
    http_entry!(api_review => handlers::handle_review);
}
