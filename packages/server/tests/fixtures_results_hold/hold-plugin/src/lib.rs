use extism_pdk::{FnResult, host_fn, plugin_fn};
use serde::Deserialize;

#[host_fn]
extern "ExtismHost" {
    fn register_contest_type(input: String);
    fn store_set(input: String);
    fn store_get(input: String) -> String;
    fn live_hold_changed(input: String);
}

#[derive(Deserialize)]
struct Request {
    #[serde(default)]
    params: std::collections::HashMap<String, String>,
    #[serde(default)]
    body: Option<serde_json::Value>,
    #[serde(default)]
    contest: Option<serde_json::Value>,
}

fn ok(body: serde_json::Value) -> FnResult<String> {
    Ok(serde_json::json!({ "status": 200, "body": body }).to_string())
}

fn get(key: &str) -> FnResult<Option<String>> {
    let raw = unsafe { store_get(serde_json::json!({ "keys": [key] }).to_string())? };
    Ok(serde_json::from_str::<serde_json::Value>(&raw)?
        .get("values")
        .and_then(|values| values.get(key))
        .and_then(|value| value.as_str())
        .map(str::to_owned))
}

fn set(key: &str, value: &str) -> FnResult<()> {
    let entries = serde_json::json!({ "entries": [{ "key": key, "value": value }] });
    unsafe { store_set(entries.to_string())? };
    Ok(())
}

#[plugin_fn]
pub fn init() -> FnResult<String> {
    let input = serde_json::json!({
        "type": "held-x",
        "submission_handler": "noop",
        "code_run_handler": "noop",
    });
    unsafe { register_contest_type(input.to_string())? };
    Ok("ok".into())
}

#[plugin_fn]
pub fn noop(_input: String) -> FnResult<String> {
    Ok("{}".into())
}

#[plugin_fn]
pub fn results_hold(_input: String) -> FnResult<String> {
    let asked = get("asked")?
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(0)
        + 1;
    set("asked", &asked.to_string())?;
    let rule = get("rule")?.unwrap_or_else(|| r#"{"kind":"never"}"#.into());
    match rule.as_str() {
        "slow" => {
            // Guest code that never returns: only its deadline stops it.
            let mut spins: u64 = 0;
            loop {
                spins = std::hint::black_box(spins.wrapping_add(1));
            }
        }
        "error" => Err(extism_pdk::Error::msg("the rule cannot be read").into()),
        _ => Ok(rule),
    }
}

#[plugin_fn]
pub fn set_rule(input: String) -> FnResult<String> {
    let req: Request = serde_json::from_str(&input)?;
    let rule = match req.body {
        Some(serde_json::Value::String(text)) => text,
        Some(value) => value.to_string(),
        None => String::new(),
    };
    set("rule", &rule)?;
    ok(serde_json::json!({}))
}

#[plugin_fn]
pub fn asked(_input: String) -> FnResult<String> {
    let asked = get("asked")?
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(0);
    ok(serde_json::json!({ "asked": asked }))
}

#[plugin_fn]
pub fn echo_contest(input: String) -> FnResult<String> {
    let req: Request = serde_json::from_str(&input)?;
    ok(serde_json::json!({ "contest": req.contest }))
}

#[plugin_fn]
pub fn hold_changed(input: String) -> FnResult<String> {
    let req: Request = serde_json::from_str(&input)?;
    let contest_id: i32 = req
        .params
        .get("contest_id")
        .and_then(|id| id.parse().ok())
        .unwrap_or(0);
    unsafe { live_hold_changed(serde_json::json!({ "contest_id": contest_id }).to_string())? };
    ok(serde_json::json!({}))
}
