//! Problem package formats: each reads one kind of package another judge or
//! problem preparation system exports and answers the problem it holds as a
//! [`PackagePlan`](broccoli_server_sdk::types::PackagePlan), which the host shows a setter for review and imports.
//!
//! - [`polygon`]: Polygon packages (Codeforces too).
//! - [`icpc`]: ICPC problem packages, the Kattis format DOMjudge imports.
//! - [`cms`]: CMS tasks in the Italian format.
//!
//! A plan names the keys and settings of the judging plugins Broccoli ships
//! ([`stack`]); the host refuses or leaves out, with a note, whatever the
//! plugins it serves do not provide.

pub mod cms;
pub mod common;
pub mod icpc;
pub mod latex;
pub mod polygon;
pub mod stack;

#[cfg(any(target_arch = "wasm32", test))]
use broccoli_server_sdk::types::{PackageAnalyzeInput, PackagePlan};

#[cfg(target_arch = "wasm32")]
use extism_pdk::{FnResult, plugin_fn};

/// Answers `input` as `analyze` reads it, as the JSON the host reads.
#[cfg(any(target_arch = "wasm32", test))]
fn answer(
    input: &str,
    analyze: fn(&PackageAnalyzeInput) -> PackagePlan,
) -> Result<String, serde_json::Error> {
    let input: PackageAnalyzeInput = serde_json::from_str(input)?;
    serde_json::to_string(&analyze(&input))
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn init() -> FnResult<String> {
    Ok("ok".to_string())
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn analyze_polygon(input: String) -> FnResult<String> {
    Ok(answer(&input, polygon::analyze)?)
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn analyze_icpc(input: String) -> FnResult<String> {
    Ok(answer(&input, icpc::analyze)?)
}

#[cfg(target_arch = "wasm32")]
#[plugin_fn]
pub fn analyze_cms(input: String) -> FnResult<String> {
    Ok(answer(&input, cms::analyze)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_input_the_host_sends_is_answered_as_a_plan() {
        let input = r#"{"format":"cms","files":[],"texts":{}}"#;
        let plan: PackagePlan =
            serde_json::from_str(&answer(input, cms::analyze).unwrap()).unwrap();
        assert!(!plan.notes.is_empty());
        assert!(answer("not json", cms::analyze).is_err());
    }

    /// Every package format and every note the plugin writes is worded in
    /// each pack it ships, with the same placeholders in each.
    #[test]
    fn every_text_is_in_every_pack() {
        use std::collections::{BTreeMap, BTreeSet};
        let packs: Vec<BTreeMap<String, String>> = [
            include_str!("../i18n/en.toml"),
            include_str!("../i18n/zh-CN.toml"),
        ]
        .iter()
        .map(|text| toml::from_str(text).expect("a pack"))
        .collect();
        let manifest: toml::Value =
            toml::from_str(include_str!("../plugin.toml")).expect("plugin.toml");
        let mut keys: BTreeSet<String> = manifest["package_formats"]
            .as_table()
            .expect("formats")
            .keys()
            .flat_map(|id| {
                ["title", "hint"].map(|part| format!("problem-importers.packageFormat.{id}.{part}"))
            })
            .collect();
        for source in [
            include_str!("common.rs"),
            include_str!("polygon.rs"),
            include_str!("icpc.rs"),
            include_str!("cms.rs"),
        ] {
            let code = source.split("#[cfg(test)]").next().unwrap_or(source);
            for call in ["info(", "warning(", "error("] {
                for (at, _) in code.match_indices(call) {
                    let rest = code[at + call.len()..].trim_start();
                    if let Some(name) = rest.strip_prefix('"').and_then(|r| r.split('"').next()) {
                        keys.insert(format!("problem-importers.note.{name}"));
                    }
                }
            }
        }
        // A `{` at an even depth opens a placeholder (`{name}` or
        // `{name, plural, ...}`); one at an odd depth opens a plural branch.
        let placeholders = |text: &str| -> BTreeSet<String> {
            let mut names = BTreeSet::new();
            let mut depth = 0usize;
            for (at, c) in text.char_indices() {
                match c {
                    '{' => {
                        if depth.is_multiple_of(2) {
                            let name: String = text[at + 1..]
                                .chars()
                                .take_while(|c| c.is_alphanumeric() || *c == '_')
                                .collect();
                            names.insert(name);
                        }
                        depth += 1;
                    }
                    '}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            names
        };
        for key in &keys {
            let texts: Vec<&String> = packs
                .iter()
                .map(|pack| pack.get(key).unwrap_or_else(|| panic!("{key}")))
                .collect();
            assert!(
                texts
                    .windows(2)
                    .all(|w| placeholders(w[0]) == placeholders(w[1])),
                "{key}"
            );
        }
        for pack in &packs {
            let worded: BTreeSet<&String> =
                pack.keys().filter(|k| !k.starts_with("plugin.")).collect();
            assert_eq!(
                worded,
                keys.iter().collect(),
                "a pack words only what the plugin writes"
            );
        }
    }
}
