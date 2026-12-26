use std::sync::Arc;

use extism::{Function, UserData, Val, ValType};

use crate::registry::LanguageResolverRegistry;

use broccoli_server_sdk::types::{LanguageResolution, ResolveLanguageInput};

struct ResolveLanguageContext {
    caller_plugin_id: String,
    resolver_registry: LanguageResolverRegistry,
    plugin_lifecycle: Arc<crate::plugin_lifecycle::PluginLifecycle>,
    plugin_manager: super::context::ManagerRef,
}

impl super::HostFnContext for ResolveLanguageContext {
    fn plugin_id(&self) -> &str {
        &self.caller_plugin_id
    }
}

pub fn create_resolve_language_function(
    plugin_id: String,
    resolver_registry: LanguageResolverRegistry,
    plugin_lifecycle: Arc<crate::plugin_lifecycle::PluginLifecycle>,
    plugin_manager: super::context::ManagerRef,
) -> Function {
    super::host_function(
        "resolve_language",
        [ValType::I64],
        [ValType::I64],
        super::host_data(ResolveLanguageContext {
            caller_plugin_id: plugin_id,
            resolver_registry,
            plugin_lifecycle,
            plugin_manager,
        }),
        super::Waits::Blocks,
        resolve_language_fn,
    )
}

fn resolve_language_fn(
    plugin: &mut extism::CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    user_data: UserData<Arc<ResolveLanguageContext>>,
) -> Result<(), extism::Error> {
    let input: ResolveLanguageInput = super::read_json(plugin, inputs, "input")?;
    let ctx = super::HostCall::enter(&user_data, "resolve_language")?;

    let kind = crate::providers::Provided::Language;
    let resolver = tokio::runtime::Handle::current().block_on(async {
        crate::providers::resolve(
            &*ctx.resolver_registry.read().await,
            ctx.plugin_lifecycle.provider(kind, &input.language_id),
            kind,
            &input.language_id,
        )
    });
    let handler = match resolver {
        Ok(handler) => handler,
        Err(unresolved) => {
            // Handed back or standing, by how the unit was claimed (see
            // `Dispatch::missing_plugin`).
            if let Some(dispatch) = crate::services::judging::Dispatch::of_current_call() {
                dispatch.missing_plugin(&unresolved);
            }
            return Err(extism::Error::msg(unresolved.to_string()));
        }
    };

    if handler.plugin_id == ctx.caller_plugin_id {
        return Err(extism::Error::msg(
            "Language resolver cannot be called by the plugin that registered it",
        ));
    }

    tracing::debug!(
        caller = %ctx.caller_plugin_id,
        resolver_plugin = %handler.plugin_id,
        language = %input.language_id,
        "Dispatching to plugin language resolver"
    );

    let input_bytes = serde_json::to_vec(&input)
        .map_err(|e| extism::Error::new(e).context("Failed to serialize resolver input"))?;

    let output_bytes = tokio::runtime::Handle::current()
        .block_on(async {
            ctx.plugin_manager
                .get()?
                .call_raw(
                    &handler.plugin_id,
                    &handler.function_name,
                    input_bytes,
                    plugin_core::executor::CallOptions::nested(),
                )
                .await
        })
        .map_err(|e| extism::Error::new(e).context("Language resolver plugin error"))?;

    let resolution: LanguageResolution = serde_json::from_slice(&output_bytes)
        .map_err(|e| extism::Error::new(e).context("Failed to deserialize resolver output"))?;
    let result = match resolution {
        LanguageResolution::Resolved(output) => *output,
        // Settings of the problem that no submission can compile under fail
        // every attempt alike: the dispatch's system error stands under
        // `PROBLEM_FAILED`, instead of being judged again.
        LanguageResolution::ProblemFailed { problem_failure } => {
            if let Some(dispatch) = crate::services::judging::Dispatch::of_current_call() {
                tracing::warn!(
                    language = %input.language_id,
                    failure = %problem_failure,
                    "The problem's language settings are broken"
                );
                dispatch.faults().record(
                    crate::services::judging::DispatchFault::ProblemFailed,
                    problem_failure.clone(),
                );
            }
            return Err(extism::Error::msg(problem_failure));
        }
    };

    if let Some(compile) = &result.compile {
        for output in &compile.outputs {
            output
                .validate()
                .map_err(|why| extism::Error::msg(format!("Invalid compile output: {why}")))?;
        }
    }

    super::write_json(plugin, outputs, &result, "output")
}
