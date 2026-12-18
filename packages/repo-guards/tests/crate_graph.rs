//! The crate graph is a rule, read from `cargo metadata`, not a habit.
//!
//! - Every workspace crate depends only on the local crates its row below
//!   allows. A new crate, or a new edge between local crates, is a change
//!   to this table, made on purpose.
//! - No workspace crate depends on a plugin crate (anything under
//!   `plugins/`): the host knows nothing about individual plugins.
//! - A plugin crate, and a server test fixture plugin, depends only on the
//!   plugin-facing crates (`broccoli-server-sdk`, `broccoli-types`) and on
//!   crates of its own plugin directory; never on a host crate.
//! - A plugin's native tool (a workspace crate in the plugin's directory
//!   that is not its test crate) has a row of its own, and only that
//!   plugin's test crate may depend on it.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use repo_guards::{Finding, assert_no_findings, relative, repo_root, source_files};
use serde_json::Value;

const FIX: &str = "depend on what the row of `ALLOWED` in \
    packages/repo-guards/tests/crate_graph.rs allows; a new crate or edge \
    between host crates is added to the table on purpose; a plugin reaches \
    the host only through broccoli-server-sdk";

/// Each workspace crate and the local crates it may depend on, by package
/// name, normal, dev and build dependencies alike.
const ALLOWED: &[(&str, &[&str])] = &[
    // The plugin-facing crates: published, and free of every host crate.
    ("broccoli-types", &[]),
    ("broccoli-server-sdk", &["broccoli-types"]),
    ("broccoli-api-types", &["broccoli-types"]),
    // The host.
    ("common", &["broccoli-api-types", "broccoli-types"]),
    ("mq", &["common"]),
    (
        "plugin-core",
        &["broccoli-api-types", "broccoli-types", "common"],
    ),
    ("worker", &["broccoli-types", "common", "mq", "worker"]),
    (
        "server",
        &[
            "broccoli-api-types",
            "broccoli-server-sdk",
            "common",
            "mq",
            "plugin-core",
            // Dev-dependencies: the e2e harness runs a worker and the CLI
            // client in-process.
            "broccoli-cli-core",
            "test-support",
            "worker",
        ],
    ),
    (
        "test-support",
        &[
            "broccoli-api-types",
            "broccoli-server-sdk",
            "common",
            "mq",
            "plugin-core",
            "server",
            "worker",
        ],
    ),
    // The plugins' host-side tests: the shared harness, and one crate per
    // plugin at `plugins/<plugin>/e2e` (see `PLUGIN_TESTS`).
    (
        "plugin-e2e-support",
        &[
            "test-support",
            // Dev-dependency: the contest-day test replays a scenario through
            // the stress-test client against the in-process stack.
            "stress-test",
        ],
    ),
    ("broccoli-compare", &[]),
    ("broccoli-source-guard", &[]),
    // Clients of the server's API.
    ("broccoli-cli-core", &["broccoli-api-types"]),
    ("broccoli-contestant-cli", &["broccoli-cli-core"]),
    (
        "broccoli-dev-cli",
        &["broccoli-api-types", "broccoli-cli-core", "broccoli-types"],
    ),
    ("stress-test", &["broccoli-api-types", "common"]),
    ("repo-guards", &[]),
    // Plugins' native tools: standalone programs that reach the server over
    // HTTP only. The feeds tool reads the board and run feeds in their SDK
    // shapes, signs staff in through the CLI's device flow, and runs its
    // plugin's broadcast engine.
    (
        "broccoli-feeds",
        &[
            "broccoli-server-sdk",
            "broccoli-cli-core",
            "broccoli-studio-engine",
        ],
    ),
    // A broadcast engine ranks the moments worth a cut from the feeds in
    // their SDK shapes; the feeds tool runs it.
    ("broccoli-studio-engine", &["broccoli-server-sdk"]),
];

/// What a plugin's host-side test crate (`plugins/<plugin>/e2e`) may depend
/// on: it drives a real server through the test harness, never through
/// another plugin's crate.
const PLUGIN_TESTS: &[&str] = &[
    "broccoli-api-types",
    "broccoli-server-sdk",
    "common",
    "plugin-e2e-support",
    "server",
    "test-support",
];

/// Whether a crate directory holds a plugin's test crate, or the shared
/// harness they use, rather than a plugin crate.
fn is_plugin_test_dir(dir: &str) -> bool {
    let parts: Vec<&str> = dir.split('/').collect();
    matches!(
        parts.as_slice(),
        ["plugins", "e2e-support"] | ["plugins", _, "e2e"]
    )
}

/// The row a workspace crate is checked against.
fn row_of<'a>(
    name: &str,
    dir: &str,
    allowed: &BTreeMap<&str, &'a [&'a str]>,
) -> Option<&'a [&'a str]> {
    match allowed.get(name) {
        Some(row) => Some(row),
        None if is_plugin_test_dir(dir) => Some(PLUGIN_TESTS),
        None => None,
    }
}

/// What a plugin crate may depend on outside its own plugin directory.
const PLUGIN_FACING: &[&str] = &["packages/server-sdk", "packages/broccoli-types"];

/// One local (path) dependency of a package.
struct LocalDep {
    name: String,
    /// The dependency's directory, relative to the repository root.
    dir: String,
}

/// The packages `cargo metadata` reads from `manifest`, each with its local
/// dependencies. `--no-deps` resolves nothing, so it runs offline.
fn local_graph(manifest: &Path) -> Vec<(String, String, Vec<LocalDep>)> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .arg("--manifest-path")
        .arg(manifest)
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "cargo metadata --manifest-path {}: {}",
        manifest.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: Value = serde_json::from_slice(&out.stdout).expect("cargo metadata prints JSON");
    meta["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .map(|p| {
            let name = p["name"].as_str().unwrap().to_string();
            let dir = relative(
                Path::new(p["manifest_path"].as_str().unwrap())
                    .parent()
                    .unwrap(),
            );
            let deps = p["dependencies"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|d| {
                    let path = d["path"].as_str()?;
                    Some(LocalDep {
                        name: d["name"].as_str().unwrap().to_string(),
                        dir: relative(Path::new(path)),
                    })
                })
                .collect();
            (name, dir, deps)
        })
        .collect()
}

/// The plugin directory (`plugins/<plugin>`) `dir` is in, if any.
fn plugin_home(dir: &str) -> Option<String> {
    let parts: Vec<&str> = dir.split('/').collect();
    match parts.as_slice() {
        ["plugins", plugin, ..] => Some(format!("plugins/{plugin}")),
        _ => None,
    }
}

/// Whether a crate at `dir`, a plugin's test crate, may depend on the
/// workspace crate at `dep_dir`: a native tool of its own plugin.
fn own_native_tool(dir: &str, dep_dir: &str, members: &[&str]) -> bool {
    is_plugin_test_dir(dir)
        && members.contains(&dep_dir)
        && !is_plugin_test_dir(dep_dir)
        && plugin_home(dir).is_some()
        && plugin_home(dir) == plugin_home(dep_dir)
}

/// Whether a workspace crate at `dir` may reach the plugin directory's
/// crate at `dep_dir`: both are root workspace members of one plugin, as a
/// plugin's native tool and the library it runs are. Its row still has to
/// list the edge.
fn own_plugin_member(dir: &str, dep_dir: &str, members: &[&str]) -> bool {
    members.contains(&dep_dir)
        && plugin_home(dir).is_some()
        && plugin_home(dir) == plugin_home(dep_dir)
}

/// Where the workspace graph breaks a rule.
fn workspace_findings<'a>(
    graph: &[(String, String, Vec<LocalDep>)],
    allowed: &BTreeMap<&str, &'a [&'a str]>,
) -> Vec<Finding> {
    let members: Vec<&str> = graph.iter().map(|(_, dir, _)| dir.as_str()).collect();
    let mut findings = Vec::new();
    for (name, dir, deps) in graph {
        let manifest = format!("{dir}/Cargo.toml");
        let Some(allowed_deps) = row_of(name, dir, allowed) else {
            findings.push(Finding {
                path: manifest,
                line: 1,
                what: format!("crate `{name}` has no row in the allowed crate graph"),
            });
            continue;
        };
        for dep in deps {
            if own_native_tool(dir, &dep.dir, &members) {
                continue;
            }
            if dep.dir.starts_with("plugins/")
                && !is_plugin_test_dir(&dep.dir)
                && !own_plugin_member(dir, &dep.dir, &members)
            {
                findings.push(Finding {
                    path: manifest.clone(),
                    line: 1,
                    what: format!("`{name}` depends on plugin crate `{}`", dep.name),
                });
            } else if !allowed_deps.contains(&dep.name.as_str()) {
                findings.push(Finding {
                    path: manifest.clone(),
                    line: 1,
                    what: format!(
                        "`{name}` depends on `{}`, which its row does not allow",
                        dep.name
                    ),
                });
            }
        }
    }
    findings
}

/// Where a plugin crate reaches past the plugin-facing crates. `home` is
/// the plugin's own directory.
fn plugin_findings(home: &str, graph: &[(String, String, Vec<LocalDep>)]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (name, dir, deps) in graph {
        for dep in deps {
            let own = dep.dir == home || dep.dir.starts_with(&format!("{home}/"));
            if !own && !PLUGIN_FACING.contains(&dep.dir.as_str()) {
                findings.push(Finding {
                    path: format!("{dir}/Cargo.toml"),
                    line: 1,
                    what: format!(
                        "plugin crate `{name}` depends on `{}` ({}), not a plugin-facing crate",
                        dep.name, dep.dir
                    ),
                });
            }
        }
    }
    findings
}

#[test]
fn workspace_crates_depend_only_on_what_the_graph_allows() {
    let graph = local_graph(&repo_root().join("Cargo.toml"));
    let allowed: BTreeMap<_, _> = ALLOWED.iter().copied().collect();
    let mut findings = workspace_findings(&graph, &allowed);
    for (name, _) in ALLOWED {
        if !graph.iter().any(|(n, _, _)| n == name) {
            findings.push(Finding {
                path: "packages/repo-guards/tests/crate_graph.rs".into(),
                line: 1,
                what: format!("`{name}` has a row but is not a workspace crate"),
            });
        }
    }
    assert_no_findings(&findings, FIX);
}

#[test]
fn plugin_crates_reach_the_host_only_through_the_sdk() {
    let manifests: Vec<_> = source_files(
        &[
            "plugins",
            "packages/server/tests/fixtures",
            "packages/server/tests/fixtures_timer_negative",
        ],
        &["Cargo.toml"],
    );
    assert!(!manifests.is_empty(), "no plugin crates found");
    let members: Vec<String> = local_graph(&repo_root().join("Cargo.toml"))
        .into_iter()
        .map(|(_, dir, _)| dir)
        .collect();
    let mut findings = Vec::new();
    for manifest in manifests {
        let rel = relative(manifest.parent().unwrap());
        // A plugin's test crate and its native tools are workspace crates,
        // checked by their rows.
        if members.contains(&rel) {
            continue;
        }
        // The plugin's own directory: `plugins/<name>`, or the fixture's.
        let parts: Vec<&str> = rel.split('/').collect();
        let home = if parts[0] == "plugins" {
            parts[..2].join("/")
        } else {
            rel.clone()
        };
        findings.extend(plugin_findings(&home, &local_graph(&manifest)));
    }
    assert_no_findings(&findings, FIX);
}

fn dep(name: &str, dir: &str) -> LocalDep {
    LocalDep {
        name: name.into(),
        dir: dir.into(),
    }
}

#[test]
fn the_guard_fires_on_a_plugin_edge_and_an_unlisted_edge() {
    let allowed: BTreeMap<_, _> = ALLOWED.iter().copied().collect();
    let graph = vec![
        (
            "server".to_string(),
            "packages/server".to_string(),
            vec![dep("alpha-plugin", "plugins/alpha")],
        ),
        (
            "common".to_string(),
            "packages/common".to_string(),
            vec![dep("server", "packages/server")],
        ),
        (
            "new-crate".to_string(),
            "packages/new-crate".to_string(),
            vec![],
        ),
    ];
    let findings = workspace_findings(&graph, &allowed);
    assert_eq!(findings.len(), 3, "{findings:#?}");

    // A plugin's test crate takes the harness, never a plugin crate.
    let tests = vec![
        (
            "alpha-e2e".to_string(),
            "plugins/alpha/e2e".to_string(),
            vec![
                dep("server", "packages/server"),
                dep("plugin-e2e-support", "plugins/e2e-support"),
            ],
        ),
        (
            "beta-e2e".to_string(),
            "plugins/beta/e2e".to_string(),
            vec![dep("alpha-plugin", "plugins/alpha")],
        ),
        (
            "server".to_string(),
            "packages/server".to_string(),
            vec![dep("plugin-e2e-support", "plugins/e2e-support")],
        ),
    ];
    let findings = workspace_findings(&tests, &allowed);
    assert_eq!(findings.len(), 2, "{findings:#?}");

    // A plugin's test crate may take its own plugin's native tool; another
    // plugin's test crate and a host crate may not.
    let tools = vec![
        (
            "broccoli-feeds".to_string(),
            "plugins/alpha/feeds".to_string(),
            vec![],
        ),
        (
            "alpha-e2e".to_string(),
            "plugins/alpha/e2e".to_string(),
            vec![dep("broccoli-feeds", "plugins/alpha/feeds")],
        ),
        (
            "beta-e2e".to_string(),
            "plugins/beta/e2e".to_string(),
            vec![dep("broccoli-feeds", "plugins/alpha/feeds")],
        ),
        (
            "common".to_string(),
            "packages/common".to_string(),
            vec![dep("broccoli-feeds", "plugins/alpha/feeds")],
        ),
    ];
    let findings = workspace_findings(&tools, &allowed);
    assert_eq!(findings.len(), 2, "{findings:#?}");

    // A native tool may run a library of its own plugin that the root
    // workspace builds, when its row lists it; never another plugin's, and
    // never the plugin's WASM crate.
    let engines = vec![
        (
            "broccoli-studio-engine".to_string(),
            "plugins/alpha/engine".to_string(),
            vec![],
        ),
        (
            "broccoli-feeds".to_string(),
            "plugins/alpha/feeds".to_string(),
            vec![dep("broccoli-studio-engine", "plugins/alpha/engine")],
        ),
        (
            "broccoli-feeds".to_string(),
            "plugins/beta/feeds".to_string(),
            vec![
                dep("broccoli-studio-engine", "plugins/alpha/engine"),
                dep("beta-plugin", "plugins/beta"),
            ],
        ),
    ];
    let findings = workspace_findings(&engines, &allowed);
    assert_eq!(findings.len(), 2, "{findings:#?}");

    let plugin = vec![(
        "alpha-plugin".to_string(),
        "plugins/alpha".to_string(),
        vec![
            dep("broccoli-server-sdk", "packages/server-sdk"),
            dep("common", "packages/common"),
        ],
    )];
    assert_eq!(plugin_findings("plugins/alpha", &plugin).len(), 1);
    let client = vec![(
        "gamma-client".to_string(),
        "plugins/gamma/client".to_string(),
        vec![dep("gamma-plugin", "plugins/gamma")],
    )];
    assert!(plugin_findings("plugins/gamma", &client).is_empty());
}
