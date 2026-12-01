#[cfg(target_arch = "wasm32")]
use broccoli_server_sdk::prelude::*;
#[cfg(target_arch = "wasm32")]
use broccoli_server_sdk::types::ResolveLanguageInput;
#[cfg(target_arch = "wasm32")]
use extism_pdk::{FnResult, plugin_fn};

pub mod config;
pub mod interpret;
pub mod operation;

#[cfg(target_arch = "wasm32")]
fn load_comm_config(host: &Host, problem_id: i32) -> Result<config::CommConfig, SdkError> {
    host.config
        .get_problem(problem_id, "communication")?
        .parse()
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn init() -> FnResult<String> {
    let host = Host::new();
    host.registry.register_evaluator(
        "communication",
        "evaluate_communication",
        false,
        SampleCheck::ServerOnly,
    )?;
    host.log.info("Communication evaluator registered")?;
    Ok("ok".to_string())
}

/// The `communication` namespace's validate function: it refuses what is
/// wrong whatever the data ([`config::CommConfig::violations`]) and lists as
/// the problem's config issues what keeps it from being judged until the
/// setter fixes it, by the same rules judging reads, so the setter sees each
/// before a contestant does.
#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn validate_communication_config(input: String) -> FnResult<String> {
    let host = Host::new();
    let req: ConfigValidateInput = serde_json::from_str(&input)?;
    let config: config::CommConfig = req.parse()?;
    let errors = config.violations();
    let issues = match config.unjudgeable() {
        Some(issue) => vec![issue],
        None => resolve_manager(&host, &config, req.problem_id, req.contest_id)
            .err()
            .map(|why| {
                ConfigViolation::new("manager_language", why.clone())
                    .key("communication-evaluator.config.managerLanguageUnresolved")
                    .param("language", config.manager_language.as_str())
            })
            .into_iter()
            .collect(),
    };
    Ok(serde_json::to_string(&ConfigValidateOutput {
        errors,
        issues,
    })?)
}

/// How the problem's manager compiles and runs, or why it cannot.
#[cfg(target_arch = "wasm32")]
fn resolve_manager(
    host: &Host,
    config: &config::CommConfig,
    problem_id: Option<i32>,
    contest_id: Option<i32>,
) -> Result<broccoli_server_sdk::types::ResolveLanguageOutput, String> {
    host.language
        .resolve(&ResolveLanguageInput {
            language_id: config.manager_language.clone(),
            submitted_files: config
                .manager_sources
                .iter()
                .map(|s| s.filename.clone())
                .collect(),
            additional_files: vec![],
            problem_id,
            contest_id,
            overrides: None,
        })
        .map_err(|e| {
            format!(
                "the manager's language '{}' does not resolve: {e}",
                config.manager_language
            )
        })
}

/// A case of a problem that cannot be judged until its setter fixes it:
/// the problem's failure, which stands, never a retry.
#[cfg(target_arch = "wasm32")]
fn problem_failure(test_case_id: i32, failure: String) -> TestCaseVerdict {
    TestCaseVerdict {
        test_case_id,
        verdict: Verdict::SystemError,
        score: 0.0,
        time_used_ms: None,
        memory_used_kb: None,
        message: Some(failure.clone()),
        stdout: None,
        stderr: None,
        problem_failure: Some(failure),
    }
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn evaluate_communication(input: String) -> FnResult<String> {
    let host = Host::new();
    let req: BuildEvalOpsInput = serde_json::from_str(&input)?;
    let tc_id = req.test_case_id;
    let problem_id = req.problem_id;

    let sandbox_config = evaluator::SandboxConfig::load(&host)?;
    let comm_config = load_comm_config(&host, problem_id)?;

    let additional_filenames: std::collections::HashSet<&str> = req
        .additional_file_refs
        .iter()
        .map(|f| f.filename.as_str())
        .collect();
    let submitted_files: Vec<String> = req
        .solution_source
        .iter()
        .filter(|f| !additional_filenames.contains(f.filename.as_str()))
        .map(|f| f.filename.clone())
        .collect();
    let contestant_lang = host
        .language
        .resolve(&ResolveLanguageInput {
            language_id: req.solution_language.clone(),
            submitted_files,
            additional_files: req.additional_file_refs.clone(),
            problem_id: Some(problem_id),
            contest_id: req.contest_id,
            overrides: None,
        })
        .map_err(|e| extism_pdk::Error::msg(e.to_string()))?;

    // What validation lists as the problem's config issues fails judging as
    // the problem's own fault.
    if let Some(issue) = comm_config.unjudgeable() {
        return Ok(serde_json::to_string(&problem_failure(
            tc_id,
            issue.message,
        ))?);
    }
    let manager_lang = match resolve_manager(&host, &comm_config, Some(problem_id), req.contest_id)
    {
        Ok(lang) => lang,
        Err(why) => return Ok(serde_json::to_string(&problem_failure(tc_id, why))?),
    };

    let operations = operation::build_operation(
        &req,
        &contestant_lang,
        &manager_lang,
        &comm_config.manager_sources,
        &comm_config,
        &sandbox_config,
    )
    .map_err(|e| extism_pdk::Error::msg(e.to_string()))?;

    let compile_units = u32::from(manager_lang.compile.is_some())
        + if contestant_lang.compile.is_some() {
            comm_config.num_processes
        } else {
            0
        };
    let result_timeout_ms = config::result_timeout_ms(
        &sandbox_config,
        req.time_limit_ms,
        compile_units,
        comm_config.manager_time_limit_s,
    );

    let mut results = host
        .operations
        .windowed(&operations)
        .collect(result_timeout_ms)
        .map_err(|e| extism_pdk::Error::msg(e.to_string()))?;
    if results.len() != 1 {
        return Err(extism_pdk::Error::msg(format!(
            "expected exactly one operation result, got {}",
            results.len()
        ))
        .into());
    }
    let result = results.remove(0);

    let verdict = interpret::interpret_result(
        tc_id,
        &result,
        comm_config.num_processes as usize,
        comm_config.manager_protocol,
        req.time_limit_ms,
    );

    Ok(serde_json::to_string(&verdict)?)
}
