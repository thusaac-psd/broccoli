use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use clap::Args;
use console::style;
use dialoguer::Select;

use crate::template::sdk::SdkSource;
use crate::template::variables::{
    TemplateVars, to_pascal_case, to_snake_case, validate_plugin_name,
};
use crate::template::write_template;

const TMPL_PLUGIN_HEADER: &str = include_str!("../../../templates/plugin_header.toml.tmpl");
const TMPL_PLUGIN_SERVER: &str = include_str!("../../../templates/plugin_server.toml.tmpl");
const TMPL_PLUGIN_WEB: &str = include_str!("../../../templates/plugin_web.toml.tmpl");

const TMPL_CARGO_TOML: &str = include_str!("../../../templates/backend/Cargo.toml.tmpl");
const TMPL_RUST_TOOLCHAIN: &str =
    include_str!("../../../templates/backend/rust-toolchain.toml.tmpl");
const TMPL_LIB_RS: &str = include_str!("../../../templates/backend/src/lib.rs.tmpl");
const TMPL_GITIGNORE: &str = include_str!("../../../templates/backend/.gitignore.tmpl");

const TMPL_PACKAGE_JSON: &str = include_str!("../../../templates/frontend/package.json.tmpl");
const TMPL_TSCONFIG: &str = include_str!("../../../templates/frontend/tsconfig.json.tmpl");
const TMPL_INDEX_TSX: &str = include_str!("../../../templates/frontend/src/index.tsx.tmpl");
const TMPL_I18N_EN: &str = include_str!("../../../templates/i18n/en.toml.tmpl");
const STATIC_STYLES_CSS: &str = include_str!("../../../templates/frontend/src/styles.css");
const STATIC_POSTCSS_CONFIG: &str = include_str!("../../../templates/frontend/postcss.config.js");

#[derive(Args)]
pub struct NewPluginArgs {
    /// Plugin id: lowercase letters, digits and single hyphens
    pub name: String,

    /// Scaffold a backend (Rust compiled to WASM) only
    #[arg(long, conflicts_with_all = ["frontend", "full"])]
    pub backend: bool,

    /// Scaffold a frontend (React) only
    #[arg(long, conflicts_with_all = ["backend", "full"])]
    pub frontend: bool,

    /// Scaffold a backend and a frontend
    #[arg(long, conflicts_with_all = ["backend", "frontend"])]
    pub full: bool,

    /// The plugin's own directory, whose name must be NAME, since a plugin's
    /// id is its directory's name [default: ./NAME]
    #[arg(long, short)]
    pub output: Option<PathBuf>,

    /// Directory holding the Broccoli SDKs: the sdk/ directory of a release
    /// bundle or the packages/ directory of a Broccoli checkout. Found
    /// automatically when the plugin is created inside a checkout or
    /// broccoli-dev runs from a checkout or a bundle.
    #[arg(long, value_name = "DIR")]
    pub sdk: Option<PathBuf>,
}

/// What to say when no flag chose the scaffold and none was picked.
const NO_KIND: &str = "Choose what to scaffold: pass --backend (a Rust/WASM server module), \
                       --frontend (a React frontend) or --full (both).";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaffoldKind {
    Backend,
    Frontend,
    Full,
}

pub fn run(args: NewPluginArgs) -> Result<()> {
    validate_plugin_name(&args.name)?;

    // The prompt reads the keyboard and draws on stderr.
    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let kind = determine_kind(&args, interactive)?;
    let output_dir = args.output.unwrap_or_else(|| PathBuf::from(&args.name));
    check_named_after_plugin(&output_dir, &args.name)?;

    if output_dir.exists() {
        bail!(
            "Directory '{}' already exists. Remove it or choose a different name.",
            output_dir.display()
        );
    }

    let web_root = match kind {
        ScaffoldKind::Frontend => "dist".to_string(),
        ScaffoldKind::Full => "frontend/dist".to_string(),
        ScaffoldKind::Backend => String::new(),
    };

    let sdk = SdkSource::locate(args.sdk.as_deref(), &output_dir)?;
    let has_backend = matches!(kind, ScaffoldKind::Backend | ScaffoldKind::Full);
    let frontend_dir = match kind {
        ScaffoldKind::Full => Some(output_dir.join("frontend")),
        ScaffoldKind::Frontend => Some(output_dir.clone()),
        ScaffoldKind::Backend => None,
    };
    let vars = TemplateVars {
        plugin_name: args.name.clone(),
        plugin_name_snake: to_snake_case(&args.name),
        plugin_name_pascal: to_pascal_case(&args.name),
        server_sdk_dep: match has_backend {
            true => sdk.server_sdk_dep(&output_dir)?,
            false => String::new(),
        },
        web_sdk_dep: match &frontend_dir {
            Some(dir) => sdk.web_sdk_dep(dir)?,
            None => String::new(),
        },
        web_root,
    };

    let mut created_files: Vec<String> = Vec::new();

    write_plugin_toml(&output_dir, &vars, kind)?;
    created_files.push("plugin.toml".into());

    if matches!(kind, ScaffoldKind::Backend | ScaffoldKind::Full) {
        write_backend_files(&output_dir, &vars, &mut created_files)?;
    }

    if matches!(kind, ScaffoldKind::Frontend | ScaffoldKind::Full) {
        let fe_root = match kind {
            ScaffoldKind::Full => output_dir.join("frontend"),
            _ => output_dir.clone(),
        };
        let prefix = match kind {
            ScaffoldKind::Full => "frontend/",
            _ => "",
        };
        write_frontend_files(&fe_root, &vars, prefix, &mut created_files)?;

        write_template(TMPL_I18N_EN, &output_dir.join("i18n/en.toml"), &vars)?;
        created_files.push("i18n/en.toml".into());
    }

    print_summary(&args.name, kind, &output_dir, &created_files);

    Ok(())
}

/// Refuse a directory not named after the plugin. Building, uploading and
/// loading all take a plugin's id from its directory's name, while the
/// scaffold writes `name` into its routes and message keys, so under another
/// name none of those would be the plugin's own.
fn check_named_after_plugin(dir: &Path, name: &str) -> Result<()> {
    if dir.file_name().is_some_and(|last| last == name) {
        return Ok(());
    }
    bail!(
        "'{}' is not named '{name}'. A plugin's directory is named after its ID: pass -o '{}' to \
         create it there.",
        dir.display(),
        dir.join(name).display()
    )
}

/// The commands that take a new plugin in `dir` to a running server.
fn next_steps(dir: &Path) -> [String; 3] {
    let dir = dir.display();
    [
        format!("broccoli-dev plugin build {dir}"),
        "broccoli-dev login --server <URL>".to_string(),
        format!("broccoli-dev plugin watch {dir}"),
    ]
}

/// What to scaffold: the flag given, else what the user picks when there is
/// a terminal to ask on. Without one, the error names the flags.
fn determine_kind(args: &NewPluginArgs, interactive: bool) -> Result<ScaffoldKind> {
    if args.backend {
        return Ok(ScaffoldKind::Backend);
    }
    if args.frontend {
        return Ok(ScaffoldKind::Frontend);
    }
    if args.full {
        return Ok(ScaffoldKind::Full);
    }

    if !interactive {
        bail!(NO_KIND);
    }

    let options = &[
        "Backend (Rust/WASM)",
        "Frontend (React/TypeScript)",
        "Full (Backend + Frontend)",
    ];
    let selection = Select::new()
        .with_prompt("What kind of plugin would you like to create?")
        .items(options)
        .default(2)
        .interact_opt()?;

    match selection {
        Some(0) => Ok(ScaffoldKind::Backend),
        Some(1) => Ok(ScaffoldKind::Frontend),
        Some(_) => Ok(ScaffoldKind::Full),
        None => bail!(NO_KIND),
    }
}

fn render_plugin_toml(vars: &TemplateVars, kind: ScaffoldKind) -> String {
    let mut content = crate::template::render(TMPL_PLUGIN_HEADER, vars);

    if matches!(kind, ScaffoldKind::Backend | ScaffoldKind::Full) {
        content.push_str(&crate::template::render(TMPL_PLUGIN_SERVER, vars));
    }

    if matches!(kind, ScaffoldKind::Frontend | ScaffoldKind::Full) {
        content.push_str(&crate::template::render(TMPL_PLUGIN_WEB, vars));
    }

    content
}

fn write_plugin_toml(dir: &Path, vars: &TemplateVars, kind: ScaffoldKind) -> Result<()> {
    let content = render_plugin_toml(vars, kind);
    let path = dir.join("plugin.toml");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)?;
    Ok(())
}

fn write_backend_files(dir: &Path, vars: &TemplateVars, files: &mut Vec<String>) -> Result<()> {
    let mut templates: Vec<(&str, &str)> = vec![
        ("Cargo.toml", TMPL_CARGO_TOML),
        ("src/lib.rs", TMPL_LIB_RS),
        (".gitignore", TMPL_GITIGNORE),
    ];
    // rustup resolves `rust-toolchain.toml` upward from the build directory, so
    // a plugin created inside a project that pins a toolchain (the Broccoli
    // repository does) builds with that pin. Only a standalone plugin gets
    // its own file.
    if !inherits_toolchain(dir) {
        templates.push(("rust-toolchain.toml", TMPL_RUST_TOOLCHAIN));
    }

    for (rel_path, template) in templates {
        write_template(template, &dir.join(rel_path), vars)?;
        files.push((*rel_path).to_string());
    }

    Ok(())
}

/// Whether a directory above `dir` pins a Rust toolchain that rustup applies
/// to builds in `dir`.
fn inherits_toolchain(dir: &Path) -> bool {
    dir.canonicalize().is_ok_and(|dir| {
        dir.ancestors()
            .skip(1)
            .any(|a| a.join("rust-toolchain.toml").is_file() || a.join("rust-toolchain").is_file())
    })
}

fn write_frontend_files(
    dir: &Path,
    vars: &TemplateVars,
    prefix: &str,
    files: &mut Vec<String>,
) -> Result<()> {
    let templates: &[(&str, &str)] = &[
        ("package.json", TMPL_PACKAGE_JSON),
        ("tsconfig.json", TMPL_TSCONFIG),
        ("src/index.tsx", TMPL_INDEX_TSX),
    ];

    for (rel_path, template) in templates {
        write_template(template, &dir.join(rel_path), vars)?;
        files.push(format!("{prefix}{rel_path}"));
    }

    let static_files: &[(&str, &str)] = &[
        ("src/styles.css", STATIC_STYLES_CSS),
        ("postcss.config.js", STATIC_POSTCSS_CONFIG),
    ];

    for (rel_path, content) in static_files {
        let path = dir.join(rel_path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, content)?;
        files.push(format!("{prefix}{rel_path}"));
    }

    Ok(())
}

fn print_summary(name: &str, kind: ScaffoldKind, dir: &Path, files: &[String]) {
    let kind_label = match kind {
        ScaffoldKind::Backend => "backend",
        ScaffoldKind::Frontend => "frontend",
        ScaffoldKind::Full => "full",
    };

    println!(
        "\n{}  Created {} plugin {}",
        style("✓").green().bold(),
        kind_label,
        style(name).cyan().bold()
    );
    println!("   {}\n", style(dir.display()).dim());

    for (i, file) in files.iter().enumerate() {
        let connector = if i == files.len() - 1 {
            "└──"
        } else {
            "├──"
        };
        println!("   {connector} {file}");
    }

    println!();

    println!("   Next steps:");
    for step in next_steps(dir) {
        println!("     {step}");
    }

    println!();
}

#[cfg(test)]
mod tests {
    use broccoli_types::manifest::PluginManifest;

    use super::*;

    /// Without a terminal there is nothing to ask on: the error names the
    /// flags that choose the scaffold, never a terminal IO error.
    #[test]
    fn without_a_terminal_the_scaffold_kind_comes_from_a_flag() {
        let args = |backend, frontend, full| NewPluginArgs {
            name: "my-plugin".into(),
            backend,
            frontend,
            full,
            output: None,
            sdk: None,
        };
        let err = determine_kind(&args(false, false, false), false)
            .unwrap_err()
            .to_string();
        for flag in ["--backend", "--frontend", "--full"] {
            assert!(err.contains(flag), "{err}");
        }
        assert!(!err.contains("terminal"), "{err}");
        assert_eq!(
            determine_kind(&args(true, false, false), false).unwrap(),
            ScaffoldKind::Backend
        );
        assert_eq!(
            determine_kind(&args(false, false, true), false).unwrap(),
            ScaffoldKind::Full
        );
    }

    #[test]
    fn the_directory_must_be_named_after_the_plugin() {
        for dir in ["demo", "plugins/demo", "/srv/plugins/demo/", "./demo"] {
            check_named_after_plugin(Path::new(dir), "demo").unwrap();
        }
        for dir in ["plugins", "demo-plugin", "demo/..", ".", "/"] {
            let err = check_named_after_plugin(Path::new(dir), "demo")
                .unwrap_err()
                .to_string();
            let instead = Path::new(dir).join("demo");
            assert!(
                err.contains(&format!("-o '{}'", instead.display())),
                "{err}"
            );
        }
    }

    #[test]
    fn scaffolded_plugin_toml_parses_for_every_kind() {
        let vars = TemplateVars {
            plugin_name: "my-plugin".into(),
            plugin_name_snake: "my_plugin".into(),
            plugin_name_pascal: "MyPlugin".into(),
            server_sdk_dep: String::new(),
            web_sdk_dep: String::new(),
            web_root: "web/dist".into(),
        };

        for kind in [
            ScaffoldKind::Backend,
            ScaffoldKind::Frontend,
            ScaffoldKind::Full,
        ] {
            let manifest: PluginManifest = toml::from_str(&render_plugin_toml(&vars, kind))
                .unwrap_or_else(|e| panic!("{kind:?} scaffold manifest does not parse: {e}"));
            assert_eq!(manifest.name, "my-plugin");
            assert_eq!(
                manifest.has_server(),
                kind != ScaffoldKind::Frontend,
                "{kind:?}"
            );
            assert_eq!(
                manifest.has_web(),
                kind != ScaffoldKind::Backend,
                "{kind:?}"
            );
        }
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("broccoli-dev-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("plugins/demo")).unwrap();
        dir
    }

    #[test]
    fn a_plugin_inside_a_pinned_project_inherits_its_toolchain() {
        let root = scratch_dir("pinned");
        std::fs::write(root.join("rust-toolchain.toml"), "[toolchain]\n").unwrap();
        assert!(inherits_toolchain(&root.join("plugins/demo")));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_standalone_plugin_pins_its_own_toolchain() {
        let root = scratch_dir("standalone");
        assert!(!inherits_toolchain(&root.join("plugins/demo")));
        std::fs::remove_dir_all(root).unwrap();
    }
}
