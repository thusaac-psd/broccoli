//! What a policy refuses in a contestant's source, found two ways:
//!
//! * [`directives`] reads the source as written. It sees every directive,
//!   those the preprocessor consumes without a trace (`#pragma GCC poison`,
//!   `#pragma push_macro`, `#line`) included.
//! * [`preprocessed`] reads the compiler's `-E` output. It sees what macros
//!   build: a `_Pragma` operator comes out as a `#pragma` line, and an
//!   attribute name pasted together with `##` comes out whole.
//!
//! The preprocessed output marks which file each line comes from. A source
//! can write those markers itself (`#line`, `# 1 "x.h" 1 3`), so
//! [`directives`] refuses them: only then do the markers say truthfully which
//! lines are the contestant's.

use std::collections::BTreeSet;

use crate::lex::{Dialect, Kind, Spliced, Token, tokenize};

/// Which pragmas and attributes a submission may not use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Every pragma but `#pragma once`, and the attributes that change
    /// optimization or target options.
    All,
    /// Only the pragmas and attributes that change optimization or target
    /// options.
    Optimize,
}

impl Policy {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "all" => Some(Policy::All),
            "optimize" => Some(Policy::Optimize),
            _ => None,
        }
    }

    /// The note printed below the findings.
    pub fn note(self) -> &'static str {
        match self {
            Policy::All => {
                "submissions here may not use #pragma (other than #pragma once) or the \
                 optimize and target attributes"
            }
            Policy::Optimize => {
                "submissions here may not use pragmas or attributes that change \
                 optimization or target options"
            }
        }
    }
}

/// One refused construct.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub file: String,
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: error: {}", self.file, self.line, self.message)
    }
}

/// The attribute names that change optimization or target options, in
/// their plain and reserved spellings.
const DENIED_ATTRIBUTES: &[&str] = &[
    "optimize",
    "__optimize__",
    "target",
    "__target__",
    "target_clones",
    "__target_clones__",
];

/// The name a file is reported under: its path without a leading `./`.
pub fn display_name(path: &str) -> String {
    let mut name = path;
    while let Some(rest) = name.strip_prefix("./") {
        name = rest;
    }
    name.to_string()
}

/// Whether `policy` refuses the pragma whose tokens, after `pragma`, are
/// `words`.
fn pragma_denied(policy: Policy, words: &[&str]) -> bool {
    match words {
        ["once", ..] => false,
        // A contestant's file declared a system header would hide its lines.
        ["GCC", "system_header", ..] => true,
        _ if policy == Policy::All => true,
        ["GCC", "optimize" | "target", ..] => true,
        _ => false,
    }
}

const SHOWN_CHARS: usize = 80;

fn shown(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() > SHOWN_CHARS {
        let cut: String = text.chars().take(SHOWN_CHARS).collect();
        format!("{cut}...")
    } else {
        text.to_string()
    }
}

fn pragma_finding(file: &str, line: usize, text: &str) -> Finding {
    Finding {
        file: file.to_string(),
        line,
        message: format!("'{}' is not allowed", shown(text)),
    }
}

/// A directive: its `#` token, where that is in the token list, and the
/// tokens after it on its logical line.
struct Directive<'a> {
    index: usize,
    hash: &'a Token,
    rest: &'a [Token],
}

/// Splits `tokens` into directives and the indices of the code between them.
fn split(tokens: &[Token]) -> (Vec<Directive<'_>>, Vec<usize>) {
    let mut directives = Vec::new();
    let mut code = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].kind == Kind::Hash && tokens[i].bol {
            let mut j = i + 1;
            while j < tokens.len() && !tokens[j].bol {
                j += 1;
            }
            directives.push(Directive {
                index: i,
                hash: &tokens[i],
                rest: &tokens[i + 1..j],
            });
            i = j;
        } else {
            code.push(i);
            i += 1;
        }
    }
    (directives, code)
}

/// What `policy` refuses among the directives of `source`, the file `file`
/// as the contestant wrote it.
pub fn directives(policy: Policy, file: &str, source: &str) -> BTreeSet<Finding> {
    let spliced = Spliced::new(source);
    let mut findings = BTreeSet::new();
    for dialect in Dialect::ALL {
        let tokens = tokenize(&spliced, dialect);
        for directive in split(&tokens).0 {
            let Some(first) = directive.rest.first() else {
                continue;
            };
            let end = directive.rest.last().map_or(first.end, |t| t.end);
            let text = spliced.text(directive.hash.start, end);
            let line = directive.hash.line;
            if first.kind == Kind::Number || (first.kind == Kind::Ident && first.text == "line") {
                findings.insert(Finding {
                    file: file.to_string(),
                    line,
                    message: format!(
                        "'{}': line directives are not allowed in submissions",
                        shown(&text)
                    ),
                });
            } else if first.kind == Kind::Ident && first.text == "pragma" {
                let words: Vec<&str> = directive.rest[1..]
                    .iter()
                    .map(|t| t.text.as_str())
                    .collect();
                if pragma_denied(policy, &words) {
                    findings.insert(pragma_finding(file, line, &text));
                }
            }
        }
    }
    findings
}

/// One file on the preprocessed output's include stack.
struct Frame {
    /// The name the file is reported under.
    name: String,
    /// Whether its lines are the contestant's: not a system header, not a
    /// trusted file and not the compiler's own `<built-in>` text.
    owned: bool,
    /// The source line of the output line `base_output_line`.
    base_line: usize,
    base_output_line: usize,
}

/// What `policy` refuses in `output`, the compiler's `-E` output for one of
/// the contestant's files. Lines of system headers and of the `trusted` files
/// (a problem's grader, by the name it is included under) are not checked.
pub fn preprocessed(policy: Policy, output: &str, trusted: &BTreeSet<String>) -> BTreeSet<Finding> {
    let spliced = Spliced::new(output);
    let mut findings = BTreeSet::new();
    for dialect in Dialect::ALL {
        let tokens = tokenize(&spliced, dialect);
        let places = places(&tokens, trusted);
        let (directives, code) = split(&tokens);
        for directive in directives {
            let Some((file, line)) = &places[directive.index] else {
                continue;
            };
            let rest = directive.rest;
            if rest
                .first()
                .is_some_and(|t| t.kind == Kind::Ident && t.text == "pragma")
            {
                let words: Vec<&str> = rest[1..].iter().map(|t| t.text.as_str()).collect();
                if pragma_denied(policy, &words) {
                    let end = rest.last().map_or(directive.hash.end, |t| t.end);
                    findings.insert(pragma_finding(
                        file,
                        *line,
                        &spliced.text(directive.hash.start, end),
                    ));
                }
            }
        }
        for (index, name) in denied_attributes(&tokens, &code) {
            if let Some((file, line)) = &places[index] {
                findings.insert(Finding {
                    file: file.clone(),
                    line: *line,
                    message: format!("the '{name}' attribute is not allowed"),
                });
            }
        }
    }
    findings
}

/// Where in the contestant's files each token of the preprocessed output
/// comes from, as (file, line), from the output's line markers
/// (`# <line> "<file>" <flags>`: flag 1 enters an included file, flag 2
/// returns to the includer, flag 3 marks a system header). `None` for a
/// marker's own tokens and for lines that are not the contestant's.
fn places(tokens: &[Token], trusted: &BTreeSet<String>) -> Vec<Option<(String, usize)>> {
    let mut stack: Vec<Frame> = Vec::new();
    let mut places = vec![None; tokens.len()];
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        let marker = token.kind == Kind::Hash
            && token.bol
            && tokens
                .get(i + 1)
                .is_some_and(|t| t.kind == Kind::Number && !t.bol);
        if !marker {
            if let Some(frame) = stack.last().filter(|f| f.owned) {
                let line = frame.base_line + token.line.saturating_sub(frame.base_output_line);
                places[i] = Some((frame.name.clone(), line));
            }
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < tokens.len() && !tokens[j].bol {
            j += 1;
        }
        let line: usize = tokens[i + 1].text.parse().unwrap_or(1);
        let name = tokens[i + 2..j]
            .iter()
            .find(|t| t.kind == Kind::Str)
            .map(|t| display_name(&unquote(&t.text)))
            .unwrap_or_default();
        let flags: Vec<&str> = tokens[i + 2..j]
            .iter()
            .filter(|t| t.kind == Kind::Number)
            .map(|t| t.text.as_str())
            .collect();
        let system = flags.contains(&"3");
        // The compiler's own text (`<built-in>`, `<command-line>`) and what
        // it includes (a `-include` flag's file) are not the contestant's.
        let pseudo = name.starts_with('<');
        let base_output_line = token.line + 1;
        if flags.contains(&"1") || stack.is_empty() {
            let from_compiler = stack.last().is_some_and(|f| f.name.starts_with('<'));
            stack.push(Frame {
                owned: !system && !pseudo && !from_compiler && !trusted.contains(&name),
                name,
                base_line: line,
                base_output_line,
            });
        } else {
            if flags.contains(&"2") && stack.len() > 1 {
                stack.pop();
            }
            let bottom = stack.len() == 1;
            let top = stack.last_mut().expect("the stack holds the main file");
            // The bottom frame moves between the main file and the compiler's
            // own text; an included file keeps the name it was entered under.
            if bottom {
                top.owned = !system && !pseudo && !trusted.contains(&name);
                top.name = name;
            }
            top.base_line = line;
            top.base_output_line = base_output_line;
        }
        i = j;
    }
    places
}

fn unquote(literal: &str) -> String {
    let inner = literal
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(literal);
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The denied attribute names among the `code` tokens of `tokens`, as
/// (index into `tokens`, name): any inside `__attribute__((...))`, and those
/// in a `[[...]]` attribute list in the `gnu` namespace (`gnu::optimize`, or
/// after `using gnu:`).
fn denied_attributes(tokens: &[Token], code: &[usize]) -> Vec<(usize, String)> {
    let text = |i: usize| code.get(i).map_or("", |&t| tokens[t].text.as_str());
    let denied =
        |i: usize| tokens[code[i]].kind == Kind::Ident && DENIED_ATTRIBUTES.contains(&text(i));
    let gnu = |i: usize| matches!(text(i), "gnu" | "__gnu__");
    let mut found = Vec::new();
    let mut i = 0;
    while i < code.len() {
        if matches!(text(i), "__attribute__" | "__attribute") && text(i + 1) == "(" {
            let mut depth = 0;
            let mut j = i + 1;
            while j < code.len() {
                match text(j) {
                    "(" => depth += 1,
                    ")" => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ if denied(j) => found.push((code[j], text(j).to_string())),
                    _ => {}
                }
                j += 1;
            }
            i = j + 1;
        } else if text(i) == "[" && text(i + 1) == "[" {
            let using_gnu = text(i + 2) == "using" && gnu(i + 3);
            let mut depth = 0;
            let mut j = i;
            while j < code.len() {
                match text(j) {
                    "[" => depth += 1,
                    "]" => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ if denied(j) && (using_gnu || (text(j - 1) == "::" && gnu(j - 2))) => {
                        found.push((code[j], text(j).to_string()))
                    }
                    _ => {}
                }
                j += 1;
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(findings: &BTreeSet<Finding>) -> Vec<String> {
        findings.iter().map(|f| f.to_string()).collect()
    }

    #[test]
    fn every_pragma_but_once_is_refused_under_all() {
        let source = "#pragma once\n#pragma GCC optimize(\"O3\")\n  # pragma GCC unroll 4\n#pragma pack(1)\nint main() {}\n";
        assert_eq!(
            lines(&directives(Policy::All, "main.cpp", source)),
            [
                "main.cpp:2: error: '#pragma GCC optimize(\"O3\")' is not allowed",
                "main.cpp:3: error: '# pragma GCC unroll 4' is not allowed",
                "main.cpp:4: error: '#pragma pack(1)' is not allowed",
            ]
        );
    }

    #[test]
    fn only_optimization_pragmas_are_refused_under_optimize() {
        let source = "#pragma GCC unroll 4\n#pragma GCC target(\"avx2\")\n#pragma GCC diagnostic ignored \"-Wall\"\n#pragma GCC optimize \"Ofast\"\n";
        assert_eq!(
            lines(&directives(Policy::Optimize, "a.c", source)),
            [
                "a.c:2: error: '#pragma GCC target(\"avx2\")' is not allowed",
                "a.c:4: error: '#pragma GCC optimize \"Ofast\"' is not allowed",
            ]
        );
    }

    #[test]
    fn line_directives_and_system_header_are_refused_under_either_policy() {
        let source = "#line 5 \"grader.h\"\n# 1 \"x.h\" 1 3\n#pragma GCC system_header\n";
        for policy in [Policy::All, Policy::Optimize] {
            assert_eq!(directives(policy, "m.cpp", source).len(), 3, "{policy:?}");
        }
    }

    #[test]
    fn directives_hidden_in_spellings_and_splices_are_found() {
        let source = "%:pragma GCC optimize(\"O1\")\n#pra\\\ngma GCC optimize(\"O2\")\n#/**/pragma GCC optimize(\"O3\")\n";
        assert_eq!(directives(Policy::Optimize, "m.cpp", source).len(), 3);
    }

    #[test]
    fn pragmas_in_comments_and_strings_are_not_directives() {
        let source = "// #pragma GCC optimize(\"O3\")\n/*\n#pragma GCC optimize(\"O3\")\n*/\nconst char *s = \"#pragma GCC optimize\";\n";
        assert!(directives(Policy::All, "m.cpp", source).is_empty());
    }

    fn trusted(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    /// The `-E` output gcc 9 prints for a main file including a system
    /// header and a grader, with a `_Pragma` and pasted attributes.
    const OUTPUT: &str = r#"# 1 "./main.cpp"
# 1 "<built-in>"
# 1 "<command-line>"
# 1 "/usr/include/stdc-predef.h" 1 3 4
#pragma GCC system_header
# 1 "<command-line>" 2
# 1 "./main.cpp"
# 1 "/usr/include/c++/9/vector" 1 3
#pragma GCC visibility push(default)
__attribute__((__target__("sse"))) void lib();
# 2 "./main.cpp" 2
# 1 "grader.h" 1
#pragma GCC optimize("O2")
# 3 "./main.cpp" 2

int a;
# 4 "./main.cpp"
#pragma GCC optimize("Ofast")
# 4 "./main.cpp"

__attribute__((noinline, optimize("O3"))) int f() { return 1; }
[[gnu::target("avx2")]] int g();
[[using gnu: hot, target_clones("avx2", "default")]] int h();
[[nodiscard]] int target();
int main() {}
"#;

    #[test]
    fn the_preprocessed_scan_reports_only_the_contestants_lines() {
        assert_eq!(
            lines(&preprocessed(Policy::All, OUTPUT, &trusted(&["grader.h"]))),
            [
                "main.cpp:4: error: '#pragma GCC optimize(\"Ofast\")' is not allowed",
                "main.cpp:5: error: the 'optimize' attribute is not allowed",
                "main.cpp:6: error: the 'target' attribute is not allowed",
                "main.cpp:7: error: the 'target_clones' attribute is not allowed",
            ]
        );
    }

    #[test]
    fn an_untrusted_include_is_the_contestants() {
        let found = lines(&preprocessed(Policy::All, OUTPUT, &trusted(&[])));
        assert!(
            found.contains(
                &"grader.h:1: error: '#pragma GCC optimize(\"O2\")' is not allowed".to_string()
            ),
            "{found:?}"
        );
    }
}
