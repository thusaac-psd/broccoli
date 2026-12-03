pub mod api;
pub mod config;
pub mod judge;
pub mod refusal;
pub mod standings;

#[cfg(target_arch = "wasm32")]
mod plugin {
    use broccoli_server_sdk::prelude::*;
    use extism_pdk::{FnResult, plugin_fn};

    #[plugin_fn]
    pub fn init() -> FnResult<String> {
        let host = Host::new();
        // Submission times and the window are on the contest clock.
        host.registry.register_contest_type_with_options(
            "codelink-qualifier",
            "handle_codelink_submission",
            "handle_codelink_code_run",
            broccoli_server_sdk::ContestTypeOptions {
                follows_contest_clock: true,
                ..Default::default()
            },
        )?;
        Ok("ok".into())
    }

    #[plugin_fn]
    pub fn handle_codelink_submission(input: String) -> FnResult<String> {
        let host = Host::new();
        let req: OnSubmissionInput = serde_json::from_str(&input)?;
        let output = match crate::judge::judge(&host, &req) {
            Ok(()) | Err(SdkError::StaleEpoch) => OnSubmissionOutput::ok(),
            Err(e) => OnSubmissionOutput::failed(e.to_string()),
        };
        Ok(serde_json::to_string(&output)?)
    }

    #[plugin_fn]
    pub fn on_codelink_qualifier_eval_result(input: String) -> FnResult<String> {
        let input: DetachedEvaluateCallbackInput = serde_json::from_str(&input)?;
        let output = crate::judge::handle_eval_callback(&Host::new(), input);
        Ok(serde_json::to_string(&output)?)
    }

    #[plugin_fn]
    pub fn handle_codelink_code_run(input: String) -> FnResult<String> {
        Ok(broccoli_server_sdk::evaluator::handle_code_run(
            &Host::new(),
            &input,
        )?)
    }

    #[plugin_fn]
    pub fn api_contest_info(input: String) -> FnResult<String> {
        run_api_handler(&input, crate::api::handle_contest_info)
    }

    #[plugin_fn]
    pub fn api_standings(input: String) -> FnResult<String> {
        run_api_handler(&input, crate::api::handle_standings)
    }

    #[plugin_fn]
    pub fn validate_contest_config(input: String) -> FnResult<String> {
        let input: ConfigValidateInput = serde_json::from_str(&input)?;
        let output = crate::api::validate_contest_config(&Host::new(), &input)?;
        Ok(serde_json::to_string(&output)?)
    }
}
