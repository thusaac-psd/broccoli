use std::any::TypeId;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

use broccoli_types::manifest::{PluginManifest, RouteList, ServerRouteConfig};
use broccoli_types::types::PluginHttpRequest;
use ts_rs::{Config, TS, TypeVisitor};

use crate::api::{ApiError, TypedAnswer};
use crate::sdk::Host;

/// Where a plugin keeps its contract, from its crate's directory.
const CONTRACT_FILE: &str = "frontend/src/contract.gen.ts";
/// Set to write the contract instead of checking it.
const WRITE_ENV: &str = "WRITE_PLUGIN_CONTRACT";
/// What the host adds to the answer of a route that declares `list`, a type
/// of the web SDK.
const PAGE_TYPE: &str = "ScoreboardPageBody";

/// The TypeScript contract between a plugin's routes and its frontend, written
/// from the plugin's Rust types to `frontend/src/contract.gen.ts`: every type
/// its routes answer with or read, and a `Routes` interface that says which
/// route answers with what. The frontend calls the routes through
/// `usePluginRoutes<Routes>` of the web SDK, so a field renamed in Rust fails
/// the frontend's type check.
///
/// Each route is named by its handler's export in `plugin.toml` and given the
/// handler itself, so its types are the ones the handler compiles with. A
/// plugin's test builds the contract and ends with [`Contract::check`]:
///
/// ```ignore
/// #[test]
/// fn the_frontend_contract_is_current() {
///     Contract::new()
///         .route("api_board", handlers::handle_board)
///         .route_with_body("api_claim", handlers::handle_claim)
///         .limit("MAX_ITEMS", MAX_ITEMS)
///         .check();
/// }
/// ```
///
/// A route that declares `list` answers with what its handler computes plus
/// what the host adds to a page of it (`ScoreboardPageBody` of the web SDK).
///
/// The types derive `ts_rs::TS`, under `#[cfg_attr(test, ...)]` so the WASM
/// module never carries it. A field with `skip_serializing_if` also needs
/// `#[serde(default)]`: only then is it written as one that may be missing.
#[derive(Default)]
pub struct Contract {
    /// What each handler's route answers with and reads, as TypeScript.
    routes: BTreeMap<String, Option<Route>>,
    limits: Vec<(String, u64)>,
    types: Types,
}

struct Route {
    answer: String,
    body: Option<String>,
}

impl Contract {
    pub fn new() -> Self {
        Self::default()
    }

    /// A route whose handler reads no body.
    pub fn route<A>(
        self,
        export: &str,
        _handler: fn(&Host, &PluginHttpRequest) -> Result<A, ApiError>,
    ) -> Self
    where
        A: TypedAnswer<Body: TS + 'static>,
    {
        self.named::<A::Body>(export, None)
    }

    /// A route whose handler takes the parsed body `B`.
    pub fn route_with_body<B, A>(
        mut self,
        export: &str,
        _handler: fn(&Host, &PluginHttpRequest, B) -> Result<A, ApiError>,
    ) -> Self
    where
        B: TS + 'static,
        A: TypedAnswer<Body: TS + 'static>,
    {
        let body = self.types.name::<B>();
        self.named::<A::Body>(export, Some(body))
    }

    /// A route the frontend does not call: the contract leaves it out.
    pub fn not_for_the_frontend(mut self, export: &str) -> Self {
        self.insert(export, None);
        self
    }

    /// A type a query parameter of the routes takes.
    pub fn query_value<T: TS + 'static>(mut self) -> Self {
        self.types.name::<T>();
        self
    }

    /// A number the plugin holds its callers to, in the contract's `LIMITS`.
    pub fn limit(mut self, name: &str, value: usize) -> Self {
        self.limits.push((name.to_string(), value as u64));
        self
    }

    fn named<T: TS + 'static>(mut self, export: &str, body: Option<String>) -> Self {
        let answer = self.types.name::<T>();
        self.insert(export, Some(Route { answer, body }));
        self
    }

    fn insert(&mut self, export: &str, route: Option<Route>) {
        let twice = self.routes.insert(export.to_string(), route).is_some();
        assert!(!twice, "the contract names {export} twice");
    }

    /// Fails when the plugin's contract file is not the one its Rust types
    /// make, and names the command that writes it. Fails too when the
    /// contract misses a route of `plugin.toml` or names one it lacks.
    pub fn check(self) {
        let (dir, manifest) = super::plugin_under_test();
        let text = self.render(&manifest);
        let path = dir.join(CONTRACT_FILE);
        if std::env::var_os(WRITE_ENV).is_some() {
            std::fs::write(&path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            return;
        }
        let held = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            held == text,
            "{} is not what the plugin's Rust types make. Run this test with \
             {WRITE_ENV}=1 to write it",
            path.display(),
        );
    }

    fn render(&self, manifest: &PluginManifest) -> String {
        let declared = manifest.server.as_ref().map_or(&[][..], |s| &s.routes[..]);
        let exports: HashSet<&str> = declared.iter().map(|r| r.handler.as_str()).collect();
        let missing: Vec<&&str> = exports
            .iter()
            .filter(|e| !self.routes.contains_key(**e))
            .collect();
        assert!(
            missing.is_empty(),
            "plugin.toml has routes the contract does not name: {missing:?}"
        );
        let unknown: Vec<&String> = self
            .routes
            .keys()
            .filter(|e| !exports.contains(e.as_str()))
            .collect();
        assert!(
            unknown.is_empty(),
            "the contract names handlers plugin.toml has no route for: {unknown:?}"
        );

        let mut out = String::from(
            "// Written from the plugin's Rust types: change those, then run its tests with\n\
             // WRITE_PLUGIN_CONTRACT=1. The tests fail while the two differ.\n",
        );
        let called = |r: &&ServerRouteConfig| matches!(self.routes.get(&r.handler), Some(Some(_)));
        if declared.iter().filter(called).any(|r| r.list.is_some()) {
            let _ = writeln!(
                out,
                "\nimport type {{ {PAGE_TYPE} }} from '@broccoli/web-sdk/contest';"
            );
        }
        if !self.limits.is_empty() {
            out.push_str("\n/** What the plugin holds its callers to. */\n");
            out.push_str("export const LIMITS = {\n");
            for (name, value) in &self.limits {
                let _ = writeln!(out, "  {name}: {value},");
            }
            out.push_str("} as const;\n");
        }
        for decl in self.types.decls.values() {
            let _ = write!(out, "\n{decl}");
        }
        out.push_str("\n/** What each route answers with, and the body it reads. */\n");
        out.push_str("export interface Routes {\n");
        for route in declared {
            let Some(Some(types)) = self.routes.get(&route.handler) else {
                continue;
            };
            let (method, path) = (&route.method, &route.path);
            let _ = writeln!(out, "  '{method} {path}': {{");
            let answer = match &route.list {
                Some(RouteList { field, .. }) => {
                    let whole = &types.answer;
                    format!("{whole} & {PAGE_TYPE}<{whole}['{field}'][number]>")
                }
                None => types.answer.clone(),
            };
            let _ = writeln!(out, "    answer: {answer};");
            if let Some(body) = &types.body {
                let _ = writeln!(out, "    body: {body};");
            }
            out.push_str("  };\n");
        }
        out.push_str("}\n");
        out
    }
}

/// The declarations of every type the contract reaches, by TypeScript name.
#[derive(Default)]
struct Types {
    seen: HashSet<TypeId>,
    decls: BTreeMap<String, String>,
}

/// Every integer is a JSON number, which `JSON.parse` reads as `number`.
fn config() -> Config {
    Config::new().with_large_int("number")
}

impl Types {
    /// How TypeScript writes `T`, declaring it and every type it names.
    fn name<T: TS + 'static>(&mut self) -> String {
        self.visit::<T>();
        T::name(&config())
    }
}

impl TypeVisitor for Types {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        if !self.seen.insert(TypeId::of::<T>()) {
            return;
        }
        // Only a type that derives `TS` has a file, so a declaration.
        if T::output_path().is_some() {
            let cfg = config();
            let docs = T::docs().unwrap_or_default();
            let decl = laid_out(&format!("{docs}export {}", T::decl(&cfg)));
            let name = T::ident(&cfg);
            let held = self.decls.entry(name.clone()).or_insert(decl.clone());
            assert!(
                *held == decl,
                "two types are both named {name} in TypeScript: rename one with \
                 #[ts(rename = \"...\")]"
            );
        }
        T::visit_dependencies(self);
        T::visit_generics(self);
    }
}

/// `decl` with one field a line, so a change to one field is one line of a
/// diff. Comments and string literals are copied as they are.
fn laid_out(decl: &str) -> String {
    let mut out = String::new();
    let mut open: Vec<char> = Vec::new();
    let mut rest = decl;
    let depth = |open: &[char]| "  ".repeat(open.iter().filter(|c| **c == '{').count());
    let newline = |out: &mut String, open: &[char]| {
        out.truncate(out.trim_end().len());
        out.push('\n');
        out.push_str(&depth(open));
    };
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("/**") {
            let end = rest.find("*/").map_or(rest.len(), |i| i + 2);
            let lines: Vec<&str> = rest[..end].lines().collect();
            out.push_str(&lines.join(&format!("\n{}", depth(&open))));
            newline(&mut out, &open);
            rest = rest[end..].trim_start();
            continue;
        }
        if c == '"' {
            let end = rest[1..].find('"').map_or(rest.len(), |i| i + 2);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        rest = &rest[c.len_utf8()..];
        match c {
            '{' => {
                open.push(c);
                out.push(c);
                newline(&mut out, &open);
                rest = rest.trim_start();
            }
            '}' => {
                open.pop();
                newline(&mut out, &open);
                out.push(c);
            }
            ',' if open.last() == Some(&'{') => {
                out.push(';');
                newline(&mut out, &open);
                rest = rest.trim_start();
            }
            '<' | '[' | '(' => {
                open.push(c);
                out.push(c);
            }
            '>' | ']' | ')' => {
                open.pop();
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Answer;

    /// One thing.
    #[derive(serde::Serialize, TS)]
    struct Thing {
        /// Its number.
        id: i64,
        state: Option<Stand>,
    }

    #[derive(serde::Serialize, TS)]
    #[serde(rename_all = "snake_case")]
    enum Stand {
        AtRest,
        Moving,
    }

    #[derive(serde::Serialize, TS)]
    struct Paged<T> {
        data: Vec<T>,
    }

    #[derive(serde::Deserialize, TS)]
    struct Push {
        by: u32,
    }

    fn things(_: &Host, _: &PluginHttpRequest) -> Result<Answer<Paged<Thing>>, ApiError> {
        Ok(Answer(Paged { data: Vec::new() }))
    }

    fn push(_: &Host, _: &PluginHttpRequest, body: Push) -> Result<Answer<Thing>, ApiError> {
        Ok(Answer(Thing {
            id: body.by.into(),
            state: Some(if body.by == 0 {
                Stand::AtRest
            } else {
                Stand::Moving
            }),
        }))
    }

    fn manifest() -> PluginManifest {
        toml::from_str(
            r#"
            name = "things"
            version = "0.1.0"
            [server]
            entry = "things.wasm"
            [[server.routes]]
            method = "GET"
            path = "/things"
            handler = "api_things"
            [[server.routes]]
            method = "POST"
            path = "/things/{id}/push"
            handler = "api_push"
            [[server.routes]]
            method = "GET"
            path = "/feed"
            handler = "api_feed"
            "#,
        )
        .unwrap()
    }

    #[test]
    fn a_contract_types_every_route_from_its_handler() {
        let text = Contract::new()
            .route("api_things", things)
            .route_with_body("api_push", push)
            .not_for_the_frontend("api_feed")
            .limit("MAX_PUSH", 9)
            .render(&manifest());
        let (_, body) = text.split_once("two differ.\n").unwrap();
        assert_eq!(body, CONTRACT);
    }

    const CONTRACT: &str = r#"
/** What the plugin holds its callers to. */
export const LIMITS = {
  MAX_PUSH: 9,
} as const;

export type Paged<T> = {
  data: Array<T>;
};

export type Push = {
  by: number;
};

export type Stand = "at_rest" | "moving";

/**
 * One thing.
 */
export type Thing = {
  /**
   * Its number.
   */
  id: number;
  state: Stand | null;
};

/** What each route answers with, and the body it reads. */
export interface Routes {
  'GET /things': {
    answer: Paged<Thing>;
  };
  'POST /things/{id}/push': {
    answer: Thing;
    body: Push;
  };
}
"#;

    #[test]
    fn a_listed_route_answers_with_a_page() {
        let mut manifest = manifest();
        manifest.server.as_mut().unwrap().routes[0].list = Some(RouteList {
            field: "data".into(),
            key: "id".into(),
            search: Vec::new(),
        });
        let text = Contract::new()
            .route("api_things", things)
            .route_with_body("api_push", push)
            .not_for_the_frontend("api_feed")
            .render(&manifest);
        assert!(
            text.contains("import type { ScoreboardPageBody } from '@broccoli/web-sdk/contest';")
        );
        assert!(text.contains(
            "    answer: Paged<Thing> & ScoreboardPageBody<Paged<Thing>['data'][number]>;"
        ));
    }

    #[test]
    #[should_panic(expected = "does not name: [\"api_feed\"]")]
    fn a_route_left_out_fails() {
        Contract::new()
            .route("api_things", things)
            .route_with_body("api_push", push)
            .render(&manifest());
    }

    #[test]
    #[should_panic(expected = "no route for: [\"api_gone\"]")]
    fn a_handler_without_a_route_fails() {
        Contract::new()
            .route("api_things", things)
            .route_with_body("api_push", push)
            .not_for_the_frontend("api_feed")
            .route("api_gone", things)
            .render(&manifest());
    }

    #[test]
    #[should_panic(expected = "two types are both named Thing")]
    fn two_types_of_one_name_fail() {
        #[derive(TS)]
        #[ts(rename = "Thing")]
        #[allow(dead_code)]
        struct Other {
            name: String,
        }
        let mut types = Types::default();
        types.name::<Thing>();
        types.name::<Other>();
    }
}
