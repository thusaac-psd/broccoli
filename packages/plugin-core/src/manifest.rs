//! The manifest types live in `broccoli_types::manifest` so tooling outside
//! the host parses `plugin.toml` with the same definitions; this module adds
//! the host-side loading steps.

use std::collections::HashMap;
use std::path::Path;

pub use broccoli_types::manifest::*;

use crate::error::PluginError;

/// Parses a `plugin.toml`. Config schema includes are left unresolved (see
/// [`resolve_schema_includes_with`]).
pub fn parse_manifest(toml_content: &str) -> Result<PluginManifest, PluginError> {
    let manifest: PluginManifest = toml::from_str(toml_content)
        .map_err(|e| PluginError::LoadFailed(format!("Invalid manifest syntax: {}", e)))?;
    if let Some(server) = &manifest.server
        && !server.sql.read.is_empty()
        && !server.permissions.iter().any(|p| p == "sql")
    {
        return Err(PluginError::LoadFailed(
            "[server.sql] read scopes need the \"sql\" permission".into(),
        ));
    }
    let checker_sources: Vec<(&String, &ConfigNamespace)> = manifest
        .config
        .iter()
        .filter(|(_, ns)| ns.checker_source)
        .collect();
    if checker_sources.len() > 1 {
        return Err(PluginError::LoadFailed(
            "at most one config namespace may set checker_source".into(),
        ));
    }
    if let Some((name, ns)) = checker_sources.first()
        && ns.scopes != [ConfigScope::Problem]
    {
        return Err(PluginError::LoadFailed(format!(
            "config namespace '{name}' sets checker_source, so its scopes must be [\"problem\"]"
        )));
    }
    for (id, format) in &manifest.package_formats {
        if manifest.server.is_none() {
            return Err(PluginError::LoadFailed(format!(
                "package format '{id}' needs a [server] entry to run its analyze function"
            )));
        }
        if !is_key(id) {
            return Err(PluginError::LoadFailed(format!(
                "package format id '{id}' must be lowercase letters, digits and dashes"
            )));
        }
        if format.detect.is_empty() || format.detect.iter().any(|path| !is_package_path(path)) {
            return Err(PluginError::LoadFailed(format!(
                "package format '{id}' must detect by at least one relative file path"
            )));
        }
        if format.analyze.is_empty() {
            return Err(PluginError::LoadFailed(format!(
                "package format '{id}' names no analyze function"
            )));
        }
    }
    if let Some(web) = &manifest.web {
        for route in &web.routes {
            let screen = route.path.starts_with(SCREEN_PATH_PREFIX);
            if screen != (route.frame == PageFrame::None) {
                return Err(PluginError::LoadFailed(format!(
                    "web route {}: a page with frame = \"none\" lives under {SCREEN_PATH_PREFIX}, \
                     and only such a page",
                    route.path
                )));
            }
        }
    }
    if let Some(server) = &manifest.server {
        for route in &server.routes {
            route
                .access()
                .and_then(|_| route.shared())
                .and_then(|_| route.list())
                .map_err(|e| {
                    PluginError::LoadFailed(format!(
                        "Invalid route {} {}: {}",
                        route.method, route.path, e
                    ))
                })?;
        }
        server
            .feed_contest_params()
            .map_err(|e| PluginError::LoadFailed(format!("Invalid feed: {e}")))?;
    }
    Ok(manifest)
}

/// A package format id: lowercase ASCII letters, digits and dashes.
fn is_key(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A path inside a package: relative, `/`-separated, no empty, `.` or `..`
/// segment.
fn is_package_path(path: &str) -> bool {
    !path.is_empty()
        && path
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

/// A reader of the files in plugin directory `root_dir`, given each path
/// as the manifest names it, relative to the directory. A path that leaves
/// the directory (through `..` or a link) is refused.
pub fn dir_reader(
    root_dir: &Path,
) -> Result<impl FnMut(&str) -> Result<String, String> + use<'_>, PluginError> {
    let canonical_root = root_dir.canonicalize().map_err(|e| {
        PluginError::LoadFailed(format!(
            "Failed to canonicalize plugin root '{}': {}",
            root_dir.display(),
            e
        ))
    })?;
    Ok(move |path: &str| {
        let full_path = root_dir.join(path);
        let canonical_path = full_path
            .canonicalize()
            .map_err(|e| format!("Failed to resolve '{}': {e}", full_path.display()))?;
        if !canonical_path.starts_with(&canonical_root) {
            return Err(format!("'{path}' escapes plugin directory"));
        }
        std::fs::read_to_string(&canonical_path)
            .map_err(|e| format!("Failed to read '{}': {e}", full_path.display()))
    })
}

/// Replaces the properties of every config namespace that names an external
/// `schema` file with the properties read from that file, through `read`
/// (given each `schema` path as the manifest names it), so a plugin that is
/// not on disk yet (an uploaded archive) resolves its includes exactly as
/// loading it will.
pub fn resolve_schema_includes_with(
    manifest: &mut PluginManifest,
    mut read: impl FnMut(&str) -> Result<String, String>,
) -> Result<(), PluginError> {
    for (ns_name, ns) in &mut manifest.config {
        if let Some(ref schema_path) = ns.schema {
            let content = read(schema_path).map_err(|e| {
                PluginError::LoadFailed(format!(
                    "Schema file for config namespace '{ns_name}': {e}"
                ))
            })?;
            let properties: HashMap<String, SchemaProperty> =
                toml::from_str(&content).map_err(|e| {
                    PluginError::LoadFailed(format!(
                        "Invalid schema file '{schema_path}' for config namespace '{ns_name}': {e}"
                    ))
                })?;
            ns.properties = properties;
        }
        if let Some(why) = ns.checker_source_mismatch() {
            return Err(PluginError::LoadFailed(format!(
                "config namespace '{ns_name}' sets checker_source, but its schema does not \
                 declare the shape the host stores checker sources in: {why}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schema_include_loads_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let schema_dir = dir.path().join("config");
        std::fs::create_dir_all(&schema_dir).unwrap();

        std::fs::write(
            schema_dir.join("settings.schema.toml"),
            r#"
                [timeout]
                type = "number"
                default = 30.0

                [name]
                type = "string"
                default = "test"
            "#,
        )
        .unwrap();

        let mut manifest = PluginManifest {
            name: "test".into(),
            version: "1.0.0".into(),
            description: None,
            server: None,
            web: None,
            translations: HashMap::new(),
            language_pack: None,
            config: HashMap::from([(
                "settings".into(),
                ConfigNamespace {
                    title: None,
                    description: Some("External".into()),
                    scopes: vec![ConfigScope::Plugin],
                    schema: Some("config/settings.schema.toml".into()),
                    properties: HashMap::new(),
                    checker_source: false,
                    judging_input: false,
                    checker_languages: Default::default(),
                    compiles: Vec::new(),
                    validate: None,
                },
            )]),
            package_formats: Default::default(),
        };

        resolve_schema_includes_with(&mut manifest, dir_reader(dir.path()).unwrap()).unwrap();

        let ns = &manifest.config["settings"];
        assert_eq!(ns.properties.len(), 2);
        assert_eq!(ns.properties["timeout"].schema_type, "number");
        assert_eq!(ns.properties["name"].schema_type, "string");
    }

    #[test]
    fn a_schema_include_outside_the_plugin_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let outside_file = dir.path().join("secret.toml");
        std::fs::write(
            &outside_file,
            r#"
                [timeout]
                type = "number"
            "#,
        )
        .unwrap();

        let plugin_dir = dir.path().join("my-plugin");
        std::fs::create_dir_all(&plugin_dir).unwrap();

        let mut manifest = PluginManifest {
            name: "test".into(),
            version: "1.0.0".into(),
            description: None,
            server: None,
            web: None,
            translations: HashMap::new(),
            language_pack: None,
            config: HashMap::from([(
                "evil".into(),
                ConfigNamespace {
                    title: None,
                    description: None,
                    scopes: vec![ConfigScope::Plugin],
                    schema: Some("../secret.toml".into()),
                    properties: HashMap::new(),
                    checker_source: false,
                    judging_input: false,
                    checker_languages: Default::default(),
                    compiles: Vec::new(),
                    validate: None,
                },
            )]),
            package_formats: Default::default(),
        };

        let err = resolve_schema_includes_with(&mut manifest, dir_reader(&plugin_dir).unwrap())
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("escapes plugin directory"),
            "Expected path traversal error, got: {}",
            msg,
        );
    }

    fn with_namespaces(namespaces: &str) -> Result<PluginManifest, PluginError> {
        parse_manifest(&format!(
            "name = \"demo\"\nversion = \"0.1.0\"\n{namespaces}"
        ))
    }

    fn with_page(path: &str, frame: Option<&str>) -> Result<PluginManifest, PluginError> {
        let frame = frame
            .map(|f| format!("frame = \"{f}\"\n"))
            .unwrap_or_default();
        parse_manifest(&format!(
            "name = \"demo\"\nversion = \"0.1.0\"\n\
             [web]\nroot = \"frontend\"\nentry = \"index.js\"\n\
             [[web.routes]]\npath = \"{path}\"\ncomponent = \"Page\"\ntitle = \"demo.page\"\n{frame}"
        ))
    }

    #[test]
    fn a_page_without_the_app_frame_lives_under_screen_and_only_it_does() {
        let page = with_page("/screen/contests/:contestId/board", Some("none")).unwrap();
        assert_eq!(page.web.unwrap().routes[0].frame, PageFrame::None);
        let page = with_page("/contests/:contestId/board", None).unwrap();
        assert_eq!(page.web.unwrap().routes[0].frame, PageFrame::App);
        assert!(with_page("/contests/:contestId/board", Some("none")).is_err());
        assert!(with_page("/screen/contests/:contestId/board", None).is_err());
        assert!(with_page("/screen/contests/:contestId/board", Some("app")).is_err());
        assert!(with_page("/screen/board", Some("sideways")).is_err());
    }

    #[test]
    fn a_checker_source_namespace_is_problem_scoped_and_unique() {
        let one =
            with_namespaces("[config.sources]\nscopes = [\"problem\"]\nchecker_source = true\n")
                .unwrap();
        assert!(one.config["sources"].checker_source);

        let wrong_scope = with_namespaces(
            "[config.sources]\nscopes = [\"problem\", \"contest\"]\nchecker_source = true\n",
        );
        assert!(wrong_scope.is_err());

        let two = with_namespaces(
            "[config.a]\nscopes = [\"problem\"]\nchecker_source = true\n\
             [config.b]\nscopes = [\"problem\"]\nchecker_source = true\n",
        );
        assert!(two.is_err());
    }

    #[test]
    fn a_checker_source_schema_must_declare_the_files_the_host_reads() {
        let resolved = |namespaces: &str| {
            let mut manifest = with_namespaces(namespaces).unwrap();
            resolve_schema_includes_with(&mut manifest, |_| Err("no files".into()))
        };
        let header = "[config.sources]\nscopes = [\"problem\"]\nchecker_source = true\n";
        let files = "[config.sources.properties.files]\ntype = \"array\"\nkey = \"filename\"\n\
                     [config.sources.properties.files.items]\ntype = \"object\"\n\
                     format = \"text-file\"\n\
                     required = [\"filename\", \"content\"]\n\
                     [config.sources.properties.files.items.properties.filename]\ntype = \"string\"\n";
        let content =
            "[config.sources.properties.files.items.properties.content]\ntype = \"string\"\n";

        assert!(resolved(&format!("{header}{files}{content}")).is_ok());
        let refused = |toml: String, why: &str| {
            let err = resolved(&toml).expect_err(why).to_string();
            assert!(err.contains(why), "{err}");
        };
        refused(header.to_string(), "declares no `files`");
        refused(format!("{header}{files}"), "declare no `content`");
        refused(
            format!("{header}{files}{}", content.replace("string", "integer")),
            "`content` is a integer",
        );
        refused(
            format!(
                "{header}{}{content}",
                files.replace("required = [\"filename\", \"content\"]\n", "")
            ),
            "do not require `filename`",
        );
        // The settings form edits it as files, each named once.
        refused(
            format!(
                "{header}{}{content}",
                files.replace("format = \"text-file\"\n", "")
            ),
            "items are not `text-file`",
        );
        refused(
            format!(
                "{header}{}{content}",
                files.replace("key = \"filename\"\n", "")
            ),
            "not keyed by `filename`",
        );
    }

    #[test]
    fn a_package_format_detects_by_a_relative_path_and_runs_on_the_server() {
        let server = "[server]\nentry = \"p.wasm\"\n";
        let format = "[package_formats.demo]\ndetect = [\"problem.xml\"]\nanalyze = \"analyze\"\n";
        let manifest = with_namespaces(&format!("{server}{format}")).unwrap();
        assert_eq!(manifest.package_formats["demo"].detect, ["problem.xml"]);

        let err = with_namespaces(format).expect_err("no server").to_string();
        assert!(err.contains("needs a [server] entry"), "{err}");
        for detect in ["[]", "[\"../x\"]", "[\"\"]", "[\"a//b\"]"] {
            let bad = format.replace("[\"problem.xml\"]", detect);
            let err = with_namespaces(&format!("{server}{bad}"))
                .expect_err(detect)
                .to_string();
            assert!(err.contains("relative file path"), "{detect}: {err}");
        }
        let bad_id = format.replace("demo", "Demo");
        assert!(with_namespaces(&format!("{server}{bad_id}")).is_err());
    }

    const SQL_PLUGIN: &str = r#"
name = "p"
version = "1.0.0"
[server]
entry = "p.wasm"
permissions = ["sql"]
"#;

    #[test]
    fn a_declared_sql_read_scope_parses() {
        let manifest = parse_manifest(&format!(
            "{SQL_PLUGIN}[server.sql]\nread = [\"submission.files\"]\n"
        ))
        .expect("a grantable scope");
        let read = &manifest.server.unwrap().sql.read;
        assert_eq!(read.len(), 1);
        assert_eq!((read[0].table(), read[0].column()), ("submission", "files"));
    }

    #[test]
    fn no_sql_section_grants_no_content_columns() {
        let manifest = parse_manifest(SQL_PLUGIN).expect("manifest");
        assert!(manifest.server.unwrap().sql.read.is_empty());
    }

    #[test]
    fn an_unknown_sql_read_scope_is_rejected() {
        for scope in [
            "user.password",
            "refresh_tokens.token_hash",
            "submission",
            "nope.x",
        ] {
            let err = parse_manifest(&format!("{SQL_PLUGIN}[server.sql]\nread = [\"{scope}\"]\n"))
                .expect_err(scope)
                .to_string();
            assert!(err.contains("unknown SQL read scope"), "{scope}: {err}");
        }
        let err = parse_manifest(&format!("{SQL_PLUGIN}[server.sql]\nwrite = []\n"))
            .expect_err("unknown key")
            .to_string();
        assert!(err.contains("unknown field"), "{err}");
    }

    #[test]
    fn read_scopes_without_the_sql_permission_are_rejected() {
        let manifest = SQL_PLUGIN.replace(r#"["sql"]"#, r#"["logger"]"#);
        let err = parse_manifest(&format!(
            "{manifest}[server.sql]\nread = [\"submission.files\"]\n"
        ))
        .expect_err("scope without the permission")
        .to_string();
        assert!(err.contains("\"sql\" permission"), "{err}");
    }
}
