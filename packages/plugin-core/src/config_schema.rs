//! Plugin config schemas: the `[config.<namespace>]` declarations of a
//! manifest are the one description of a plugin's configuration. The host
//! checks every write against them ([`validate`]) and hands a plugin its
//! config with every declared default filled in
//! ([`ConfigNamespace::resolve`]), so a plugin never invents defaults of its
//! own and never sees a value its schema forbids.

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::manifest::{ConfigNamespace, PluginManifest, SchemaProperty, TEXT_FILE_FORMAT};

pub use broccoli_api_types::plugin::{FieldError, FieldErrorKind};

/// The value types a schema property can declare.
const TYPES: &[&str] = &["string", "integer", "number", "boolean", "array", "object"];

/// Checks `config` against the namespace's schema. A namespace that declares
/// no properties accepts any object; otherwise every field must be declared.
pub fn validate(ns: &ConfigNamespace, config: &Value) -> Result<(), Vec<FieldError>> {
    let mut errors = Vec::new();
    match config {
        Value::Object(fields) if !ns.properties.is_empty() => {
            validate_fields(&ns.properties, None, false, fields, "", &mut errors);
        }
        Value::Object(_) => {}
        other => errors.push(FieldError::new(
            "",
            FieldErrorKind::Type {
                expected: "object".into(),
                got: kind(other).into(),
            },
        )),
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Checks that every namespace of a manifest is a schema the host can
/// enforce: known types, consistent bounds, patterns that compile, and
/// defaults and enum values that satisfy their own property. A schema that
/// fails this would reject its own defaults, so the plugin does not load.
pub fn check_manifest(manifest: &PluginManifest) -> Result<(), String> {
    for (name, ns) in &manifest.config {
        if ns.validate.is_some() && !manifest.has_server() {
            return Err(format!(
                "config namespace '{name}' names a validate function but the plugin has no [server] module"
            ));
        }
        for (field, prop) in &ns.properties {
            check_property(prop, field)
                .map_err(|e| format!("config namespace '{name}', field {e}"))?;
        }
        validate(ns, &ns.defaults()).map_err(|errors| {
            format!(
                "config namespace '{name}': its defaults break its schema: {}",
                describe(&errors)
            )
        })?;
    }
    Ok(())
}

/// The errors as one line, for logs and messages.
pub fn describe(errors: &[FieldError]) -> String {
    errors
        .iter()
        .map(|e| {
            if e.path.is_empty() {
                e.message.clone()
            } else {
                format!("{}: {}", e.path, e.message)
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn check_property(prop: &SchemaProperty, path: &str) -> Result<(), String> {
    if !TYPES.contains(&prop.schema_type.as_str()) {
        return Err(format!(
            "'{path}': unknown type '{}' (expected one of {})",
            prop.schema_type,
            TYPES.join(", ")
        ));
    }
    if let (Some(min), Some(max)) = (prop.min, prop.max)
        && min > max
    {
        return Err(format!("'{path}': min {min} exceeds max {max}"));
    }
    if let (Some(min), Some(max)) = (prop.min_length, prop.max_length)
        && min > max
    {
        return Err(format!(
            "'{path}': min_length {min} exceeds max_length {max}"
        ));
    }
    if let Some(pattern) = &prop.pattern {
        regex::Regex::new(pattern).map_err(|e| format!("'{path}': invalid pattern: {e}"))?;
    }
    if let Some(required) = &prop.required
        && let Some(missing) = required.iter().find(|r| !prop.properties.contains_key(*r))
    {
        return Err(format!("'{path}': requires undeclared field '{missing}'"));
    }
    let mut errors = Vec::new();
    if let Some(default) = &prop.default {
        validate_value(prop, default, path, &mut errors);
    }
    for value in prop.enum_values.iter().flatten() {
        let mut probe = prop.clone();
        probe.enum_values = None;
        validate_value(&probe, value, path, &mut errors);
    }
    if !errors.is_empty() {
        return Err(format!("'{path}': {}", describe(&errors)));
    }
    check_key(prop, path)?;
    check_text_file(prop, path)?;
    if let Some(titles) = &prop.enum_titles
        && prop.enum_values.as_ref().map(Vec::len) != Some(titles.len())
    {
        return Err(format!(
            "'{path}': its enum_titles name each of its enum values, in order"
        ));
    }
    if let Some(items) = &prop.items {
        check_property(items, &format!("{path}[]"))?;
    }
    for (name, child) in &prop.properties {
        check_property(child, &join(path, name))?;
    }
    Ok(())
}

/// A [`TEXT_FILE_FORMAT`] property is an object that requires a string
/// `filename` and a string `content`, the shape the settings form edits as
/// a file.
fn check_text_file(prop: &SchemaProperty, path: &str) -> Result<(), String> {
    if prop.format.as_deref() != Some(TEXT_FILE_FORMAT) {
        return Ok(());
    }
    let required = prop.required.as_deref().unwrap_or_default();
    let holds = |field: &str| {
        prop.properties
            .get(field)
            .is_some_and(|p| p.schema_type == "string")
            && required.iter().any(|r| r == field)
    };
    if prop.schema_type != "object" || !holds("filename") || !holds("content") {
        return Err(format!(
            "'{path}': a `{TEXT_FILE_FORMAT}` is an object that requires a string `filename` \
             and a string `content`"
        ));
    }
    Ok(())
}

/// An array whose items hold a secret names them by a key field, a string
/// each item requires, so a secret is matched to the item it was set on and
/// never to a position. A `key` names a field only on an array of objects.
fn check_key(prop: &SchemaProperty, path: &str) -> Result<(), String> {
    let items = prop
        .items
        .as_deref()
        .filter(|_| prop.schema_type == "array");
    let Some(key) = &prop.key else {
        return match items {
            Some(items) if items.holds_secret() => Err(format!(
                "'{path}': its items hold a secret, so it names them by a key field (`key`)"
            )),
            _ => Ok(()),
        };
    };
    let Some(items) = items else {
        return Err(format!("'{path}': only an array names a key field"));
    };
    let field = items
        .properties
        .get(key)
        .filter(|f| f.schema_type == "string");
    let required = items.required.iter().flatten().any(|r| r == key);
    if field.is_none() || !required {
        return Err(format!(
            "'{path}': its key field '{key}' is a string each item requires"
        ));
    }
    if field.is_some_and(|f| f.secret) {
        return Err(format!("'{path}': its key field '{key}' is a secret"));
    }
    Ok(())
}

fn validate_fields(
    properties: &HashMap<String, SchemaProperty>,
    required: Option<&[String]>,
    additional: bool,
    fields: &Map<String, Value>,
    path: &str,
    errors: &mut Vec<FieldError>,
) {
    let mut names: Vec<&String> = fields.keys().collect();
    names.sort();
    for name in names {
        let field_path = join(path, name);
        match properties.get(name) {
            Some(prop) => validate_value(prop, &fields[name], &field_path, errors),
            None if additional => {}
            None => errors.push(FieldError::new(field_path, FieldErrorKind::UnknownField)),
        }
    }
    for name in required.into_iter().flatten() {
        if !fields.contains_key(name) {
            errors.push(FieldError::new(join(path, name), FieldErrorKind::Missing));
        }
    }
}

/// The fields every `format = "blob-ref"` object holds, whatever its manifest
/// declares: the stored file's name and its content hash, the pair the config
/// upload answers. A plugin reads both, so the schema refuses a blob ref
/// without either before any plugin sees it.
pub const BLOB_REF_FIELDS: [&str; 2] = ["filename", "hash"];

/// What a `format = "blob-ref"` object at `path` lacks of
/// [`BLOB_REF_FIELDS`], beyond what `prop` itself checks: each one absent
/// that `prop` does not require, or, where `prop` declares no such field,
/// not a string.
fn validate_blob_ref(
    prop: &SchemaProperty,
    fields: &Map<String, Value>,
    path: &str,
    errors: &mut Vec<FieldError>,
) {
    let required = |name: &str| prop.required.iter().flatten().any(|r| r == name);
    for name in BLOB_REF_FIELDS {
        match fields.get(name) {
            None if !required(name) => {
                errors.push(FieldError::new(join(path, name), FieldErrorKind::Missing));
            }
            Some(value) if !value.is_string() && !prop.properties.contains_key(name) => {
                errors.push(FieldError::new(
                    join(path, name),
                    FieldErrorKind::Type {
                        expected: "string".into(),
                        got: kind(value).into(),
                    },
                ));
            }
            _ => {}
        }
    }
}

fn validate_value(prop: &SchemaProperty, value: &Value, path: &str, errors: &mut Vec<FieldError>) {
    let mut fail = |kind: FieldErrorKind| errors.push(FieldError::new(path, kind));
    let type_matches = match prop.schema_type.as_str() {
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => false,
    };
    if !type_matches {
        fail(FieldErrorKind::Type {
            expected: prop.schema_type.clone(),
            got: kind(value).into(),
        });
        return;
    }
    if let Some(allowed) = &prop.enum_values
        && !allowed.contains(value)
    {
        fail(FieldErrorKind::NotAllowed {
            allowed: allowed.clone(),
        });
        return;
    }
    match value {
        Value::Number(n) => {
            let n = n.as_f64().unwrap_or(f64::NAN);
            if let Some(min) = prop.min
                && n < min
            {
                fail(FieldErrorKind::Min { limit: min });
            }
            if let Some(max) = prop.max
                && n > max
            {
                fail(FieldErrorKind::Max { limit: max });
            }
        }
        Value::String(s) => {
            let len = s.chars().count();
            if let Some(min) = prop.min_length
                && len < min as usize
            {
                fail(FieldErrorKind::MinLength { limit: min.into() });
            }
            if let Some(max) = prop.max_length
                && len > max as usize
            {
                fail(FieldErrorKind::MaxLength { limit: max.into() });
            }
            if let Some(pattern) = &prop.pattern
                && !regex::Regex::new(pattern).is_ok_and(|re| re.is_match(s))
            {
                fail(FieldErrorKind::Pattern {
                    pattern: pattern.clone(),
                });
            }
        }
        Value::Array(items) => {
            if let Some(item) = &prop.items {
                for (i, v) in items.iter().enumerate() {
                    validate_value(item, v, &format!("{path}[{i}]"), errors);
                }
            }
            // A key field names one item: two items with the same key would
            // share whatever belongs to it, a secret included.
            if let Some(key) = &prop.key {
                let mut seen = Vec::new();
                for (i, value) in items.iter().enumerate() {
                    let Some(named) = value.get(key) else {
                        continue;
                    };
                    if seen.contains(&named) {
                        errors.push(FieldError::new(
                            format!("{path}[{i}].{key}"),
                            FieldErrorKind::DuplicateKey {
                                value: named.clone(),
                            },
                        ));
                    } else {
                        seen.push(named);
                    }
                }
            }
        }
        Value::Object(fields) if prop.format.as_deref() == Some("blob-ref") => {
            validate_blob_ref(prop, fields, path, errors);
            if !prop.properties.is_empty() {
                validate_fields(
                    &prop.properties,
                    prop.required.as_deref(),
                    prop.additional_properties == Some(true),
                    fields,
                    path,
                    errors,
                );
            }
        }
        Value::Object(fields) if !prop.properties.is_empty() => validate_fields(
            &prop.properties,
            prop.required.as_deref(),
            prop.additional_properties == Some(true),
            fields,
            path,
            errors,
        ),
        _ => {}
    }
}

fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_string()
    } else {
        format!("{path}.{name}")
    }
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ns(toml_src: &str) -> ConfigNamespace {
        toml::from_str(toml_src).expect("namespace parses")
    }

    fn alpha() -> ConfigNamespace {
        ns(r#"
            scopes = ["contest"]
            [properties.penalty_minutes]
            type = "integer"
            default = 20
            min = 0
            [properties.public_standings]
            type = "boolean"
            default = false
            [properties.freeze_minutes]
            type = "integer"
            default = 0
            min = 0
        "#)
    }

    fn paths(result: Result<(), Vec<FieldError>>) -> Vec<(String, String)> {
        result
            .expect_err("invalid")
            .into_iter()
            .map(|e| (e.path, e.message))
            .collect()
    }

    /// A blob ref holds the uploaded file's name and hash whatever its
    /// manifest declares, so an item without either is refused by the
    /// schema, at its path, before any plugin reads it.
    #[test]
    fn a_blob_ref_without_its_name_or_hash_is_refused() {
        let sources = ns(r#"
            scopes = ["problem"]
            [properties.sources]
            type = "array"
            [properties.sources.items]
            type = "object"
            format = "blob-ref"
            [properties.sources.items.properties.filename]
            type = "string"
            [properties.sources.items.properties.hash]
            type = "string"
        "#);
        assert_eq!(
            validate(
                &sources,
                &json!({"sources": [{"filename": "m.cpp", "hash": "ab"}]})
            ),
            Ok(())
        );
        let errors: Vec<String> = validate(
            &sources,
            &json!({"sources": [{"filename": "m.cpp"}, {"hash": 7}]}),
        )
        .expect_err("refused")
        .into_iter()
        .map(|e| e.path)
        .collect();
        assert_eq!(
            errors,
            ["sources[0].hash", "sources[1].filename", "sources[1].hash"]
        );
    }

    #[test]
    fn a_value_of_the_wrong_type_is_reported_at_its_path() {
        let errors = paths(validate(
            &alpha(),
            &json!({"freeze_minutes": 15, "penalty_minutes": "20"}),
        ));
        assert_eq!(
            errors,
            [(
                "penalty_minutes".into(),
                "expected integer, got string".into()
            )]
        );
    }

    #[test]
    fn bounds_enums_and_unknown_fields_are_enforced() {
        let errors = paths(validate(
            &alpha(),
            &json!({"penalty_minutes": -1, "bogus": 1}),
        ));
        assert_eq!(
            errors,
            [
                ("bogus".into(), "unknown field".into()),
                ("penalty_minutes".into(), "must be at least 0".into()),
            ]
        );

        let modes = ns(r#"
            [properties.scoring_mode]
            type = "string"
            enum = ["max_submission", "sum_best_subtask"]
            default = "max_submission"
        "#);
        let errors = paths(validate(&modes, &json!({"scoring_mode": "bogus"})));
        assert_eq!(errors[0].0, "scoring_mode");
        assert!(validate(&modes, &json!({"scoring_mode": "sum_best_subtask"})).is_ok());
    }

    #[test]
    fn a_field_error_names_its_kind_and_the_schema_numbers_beside_the_message() {
        let errors = validate(&alpha(), &json!({"penalty_minutes": -1})).expect_err("invalid");
        assert_eq!(
            serde_json::to_value(&errors).expect("serializes"),
            json!([{
                "path": "penalty_minutes",
                "message": "must be at least 0",
                "kind": "min",
                "limit": 0.0,
            }])
        );
    }

    #[test]
    fn nested_objects_and_array_items_are_checked_with_their_paths() {
        let task = ns(r#"
            [properties.subtasks]
            type = "array"
            [properties.subtasks.items]
            type = "object"
            [properties.subtasks.items.properties.max_score]
            type = "number"
            min = 0
            [properties.subtasks.items.properties.name]
            type = "string"
            default = ""
        "#);
        let errors = paths(validate(
            &task,
            &json!({"subtasks": [{"max_score": 10}, {"max_score": -5, "extra": true}]}),
        ));
        assert_eq!(
            errors,
            [
                ("subtasks[1].extra".into(), "unknown field".into()),
                ("subtasks[1].max_score".into(), "must be at least 0".into()),
            ]
        );
    }

    /// `step` is the form's increment, not a constraint: a score of 12.5 on
    /// a field stepping by 1 is fine.
    #[test]
    fn integers_reject_fractions_and_numbers_accept_both() {
        let schema = ns(r#"
            [properties.count]
            type = "integer"
            [properties.ratio]
            type = "number"
            step = 1.0
        "#);
        assert!(validate(&schema, &json!({"count": 3, "ratio": 12.5})).is_ok());
        assert!(validate(&schema, &json!({"ratio": 2})).is_ok());
        assert_eq!(
            paths(validate(&schema, &json!({"count": 1.5})))[0].0,
            "count"
        );
    }

    #[test]
    fn a_non_object_config_is_rejected() {
        assert_eq!(paths(validate(&alpha(), &json!([1])))[0].0, "");
        assert!(validate(&ns("scopes = []"), &json!({"anything": 1})).is_ok());
    }

    #[test]
    fn resolve_fills_every_default_the_stored_config_leaves_out() {
        assert_eq!(
            alpha().resolve(Some(&json!({"freeze_minutes": 15}))),
            json!({"freeze_minutes": 15, "penalty_minutes": 20, "public_standings": false})
        );
        assert_eq!(
            alpha().resolve(None),
            json!({"freeze_minutes": 0, "penalty_minutes": 20, "public_standings": false})
        );
    }

    #[test]
    fn resolve_fills_defaults_inside_nested_objects_and_array_items() {
        let schema = ns(r#"
            [properties.tokens]
            type = "object"
            [properties.tokens.properties.mode]
            type = "string"
            default = "none"
            [properties.tokens.properties.initial]
            type = "integer"
            default = 0
            [properties.subtasks]
            type = "array"
            default = []
            [properties.subtasks.items]
            type = "object"
            [properties.subtasks.items.properties.scoring_method]
            type = "string"
            default = "group_min"
        "#);
        assert_eq!(
            schema.resolve(Some(
                &json!({"tokens": {"initial": 2}, "subtasks": [{}, {"scoring_method": "sum"}]})
            )),
            json!({
                "tokens": {"mode": "none", "initial": 2},
                "subtasks": [{"scoring_method": "group_min"}, {"scoring_method": "sum"}],
            })
        );
    }

    #[test]
    fn a_manifest_whose_defaults_break_its_schema_is_refused() {
        let manifest: PluginManifest = toml::from_str(
            r#"
            name = "p"
            version = "1.0.0"
            [config.limits]
            scopes = ["contest"]
            [config.limits.properties.max]
            type = "integer"
            default = 5
            min = 10
        "#,
        )
        .unwrap();
        let err = check_manifest(&manifest).expect_err("default below min");
        assert!(
            err.contains("'max'") && err.contains("at least 10"),
            "{err}"
        );
    }

    #[test]
    fn a_text_file_is_an_object_with_a_required_string_filename_and_content() {
        let file = |fields: &str| -> PluginManifest {
            toml::from_str(&format!(
                r#"
                name = "p"
                version = "1.0.0"
                [config.task]
                scopes = ["problem"]
                [config.task.properties.grader]
                type = "object"
                format = "text-file"
                {fields}
            "#
            ))
            .unwrap()
        };
        let both = r#"required = ["filename", "content"]
                [config.task.properties.grader.properties.filename]
                type = "string"
                [config.task.properties.grader.properties.content]
                type = "string""#;
        check_manifest(&file(both)).expect("a text file");
        let err = check_manifest(&file("")).expect_err("no fields");
        assert!(
            err.contains("'grader'") && err.contains("text-file"),
            "{err}"
        );
        let err = check_manifest(&file(
            &both.replace(r#"required = ["filename", "content"]"#, ""),
        ))
        .expect_err("not required");
        assert!(err.contains("text-file"), "{err}");
        let err = check_manifest(&file(&both.replacen(
            r#"type = "string""#,
            r#"type = "integer""#,
            1,
        )))
        .expect_err("a number for a name");
        assert!(err.contains("text-file"), "{err}");
    }

    #[test]
    fn a_manifest_with_an_unknown_type_is_refused() {
        let manifest: PluginManifest = toml::from_str(
            r#"
            name = "p"
            version = "1.0.0"
            [config.limits.properties.max]
            type = "int"
        "#,
        )
        .unwrap();
        let err = check_manifest(&manifest).expect_err("unknown type");
        assert!(err.contains("unknown type 'int'"), "{err}");
    }

    #[test]
    fn a_validate_function_without_a_server_module_is_refused() {
        let manifest: PluginManifest = toml::from_str(
            r#"
            name = "p"
            version = "1.0.0"
            [config.task]
            scopes = ["contest_problem"]
            validate = "validate_task"
        "#,
        )
        .unwrap();
        let err = check_manifest(&manifest).expect_err("no server module");
        assert!(err.contains("validate function"), "{err}");
    }

    #[test]
    fn enum_titles_name_each_enum_value_in_order() {
        let mode = |titles: &str| -> PluginManifest {
            toml::from_str(&format!(
                r#"
                name = "p"
                version = "1.0.0"
                [config.task]
                scopes = ["contest"]
                [config.task.properties.mode]
                type = "string"
                enum = ["fast", "slow"]
                {titles}
            "#
            ))
            .unwrap()
        };
        check_manifest(&mode(r#"enum_titles = ["Fast", "Slow"]"#)).expect("a title each");
        check_manifest(&mode("")).expect("no titles");
        let err = check_manifest(&mode(r#"enum_titles = ["Fast"]"#)).expect_err("one short");
        assert!(err.contains("enum_titles"), "{err}");
        assert_eq!(
            mode(r#"enum_titles = ["Fast", "Slow"]"#).config["task"].to_json_schema()["properties"]
                ["mode"]["x-enum-titles"],
            serde_json::json!(["Fast", "Slow"])
        );
    }

    fn stations_manifest(array: &str, items: &str) -> PluginManifest {
        toml::from_str(&format!(
            r#"
            name = "p"
            version = "1.0.0"
            [config.stations]
            scopes = ["contest"]
            [config.stations.properties.stations]
            type = "array"
            {array}
            [config.stations.properties.stations.items]
            type = "object"
            {items}
            [config.stations.properties.stations.items.properties.name]
            type = "string"
            [config.stations.properties.stations.items.properties.token]
            type = "string"
            secret = true
        "#
        ))
        .unwrap()
    }

    #[test]
    fn an_array_whose_items_hold_a_secret_names_them_by_a_required_key_field() {
        let err = check_manifest(&stations_manifest("", "")).expect_err("no key field");
        assert!(err.contains("key field"), "{err}");
        let err = check_manifest(&stations_manifest(r#"key = "name""#, ""))
            .expect_err("a key field the items may leave out");
        assert!(err.contains("each item requires"), "{err}");
        let err = check_manifest(&stations_manifest(
            r#"key = "token""#,
            r#"required = ["token"]"#,
        ))
        .expect_err("a secret key field");
        assert!(err.contains("is a secret"), "{err}");
        check_manifest(&stations_manifest(
            r#"key = "name""#,
            r#"required = ["name"]"#,
        ))
        .expect("a required string key field");
    }

    #[test]
    fn a_keyed_array_refuses_two_items_with_one_key() {
        let manifest = stations_manifest(r#"key = "name""#, r#"required = ["name"]"#);
        let ns = &manifest.config["stations"];
        let errors = validate(
            ns,
            &serde_json::json!({"stations": [
                {"name": "a"}, {"name": "b"}, {"name": "a"},
            ]}),
        )
        .expect_err("a duplicate key");
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].path, "stations[2].name");
        assert_eq!(
            errors[0].kind,
            FieldErrorKind::DuplicateKey {
                value: serde_json::json!("a")
            }
        );
        validate(
            ns,
            &serde_json::json!({"stations": [{"name": "a"}, {"name": "b"}]}),
        )
        .expect("distinct keys");
    }
}
