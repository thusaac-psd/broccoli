//! Expands a C or C++ program's own macros before it is tokenized, so code
//! hidden behind `#define` (keywords, braces or whole loops renamed) is
//! compared as the compiler sees it. Headers are not read: `#include` lines
//! are dropped and a name no `#define` in the program gives stays as written.
//!
//! The result has the source's line count and every piece of code stays on
//! the line it started on, so a match still points at the contestant's own
//! lines: a directive becomes an empty line, and an invocation that spans
//! several lines is replaced on its first line and followed by the line
//! breaks it held.

use std::collections::HashMap;

/// A program whose expansion grows past this many times its size (and past
/// [`MIN_BUDGET`] tokens) is compared as written: macros that double
/// themselves must not exhaust the guest's memory.
const GROWTH_LIMIT: usize = 16;
const MIN_BUDGET: usize = 20_000;
/// Macros nested deeper than this are left unexpanded.
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ident,
    Number,
    /// A string or character literal, with its prefix and quotes.
    Literal,
    Punct,
    Space,
    Newline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Tok {
    kind: Kind,
    text: String,
}

impl Tok {
    fn new(kind: Kind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
        }
    }
    fn space() -> Self {
        Self::new(Kind::Space, " ")
    }
    fn is(&self, punct: &str) -> bool {
        self.kind == Kind::Punct && self.text == punct
    }
    fn blank(&self) -> bool {
        matches!(self.kind, Kind::Space | Kind::Newline)
    }
}

#[derive(Debug, Clone)]
struct Macro {
    /// `None` for an object-like macro.
    params: Option<Vec<String>>,
    variadic: bool,
    body: Vec<Tok>,
}

/// One line of text as the preprocessor reads it: lines joined by a
/// trailing backslash, with the count of source lines it took.
struct Logical {
    text: String,
    lines: usize,
}

fn logical_lines(source: &str) -> Vec<Logical> {
    let mut out = Vec::new();
    let mut current: Option<Logical> = None;
    for line in source.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let entry = current.get_or_insert(Logical {
            text: String::new(),
            lines: 0,
        });
        entry.lines += 1;
        if let Some(head) = line.strip_suffix('\\') {
            entry.text.push_str(head);
            entry.text.push(' ');
        } else {
            entry.text.push_str(line);
            out.extend(current.take());
        }
    }
    out.extend(current);
    out
}

fn ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn ident_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Tokens of `text`, comments dropped. `in_comment` carries a block comment
/// across lines.
fn lex(text: &str, in_comment: &mut bool) -> Vec<Tok> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let take = |from: usize, to: usize| chars[from..to].iter().collect::<String>();
    while i < chars.len() {
        if *in_comment {
            match (chars[i], chars.get(i + 1)) {
                ('*', Some('/')) => {
                    *in_comment = false;
                    i += 2;
                    out.push(Tok::space());
                }
                _ => i += 1,
            }
            continue;
        }
        let c = chars[i];
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            break;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            *in_comment = true;
            i += 2;
            continue;
        }
        if c.is_whitespace() {
            let start = i;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            out.push(Tok::new(Kind::Space, take(start, i)));
            continue;
        }
        if ident_start(c) {
            let start = i;
            while i < chars.len() && ident_part(chars[i]) {
                i += 1;
            }
            // A literal's prefix (L"..", u8'..', R"(..)") belongs to it.
            if matches!(chars.get(i), Some('"' | '\'')) {
                let prefix = take(start, i);
                let raw = prefix.ends_with('R') && chars[i] == '"';
                if matches!(
                    prefix.as_str(),
                    "L" | "u" | "U" | "u8" | "R" | "LR" | "uR" | "UR" | "u8R"
                ) {
                    i = if raw {
                        raw_literal_end(&chars, i)
                    } else {
                        literal_end(&chars, i)
                    };
                    out.push(Tok::new(Kind::Literal, take(start, i)));
                    continue;
                }
            }
            out.push(Tok::new(Kind::Ident, take(start, i)));
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            i += 1;
            while i < chars.len() {
                let d = chars[i];
                let exponent_sign = matches!(d, '+' | '-')
                    && matches!(chars[i - 1], 'e' | 'E' | 'p' | 'P')
                    && !take(start, i).starts_with("0x")
                    && !take(start, i).starts_with("0X");
                if ident_part(d) || d == '.' || d == '\'' || exponent_sign {
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(Tok::new(Kind::Number, take(start, i)));
            continue;
        }
        if c == '"' || c == '\'' {
            let start = i;
            i = literal_end(&chars, i);
            out.push(Tok::new(Kind::Literal, take(start, i)));
            continue;
        }
        if c == '#' && chars.get(i + 1) == Some(&'#') {
            out.push(Tok::new(Kind::Punct, "##"));
            i += 2;
            continue;
        }
        out.push(Tok::new(Kind::Punct, c.to_string()));
        i += 1;
    }
    out
}

/// The index after the quoted literal that opens at `open`, or the end of
/// the line when it is never closed.
fn literal_end(chars: &[char], open: usize) -> usize {
    let quote = chars[open];
    let mut i = open + 1;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 2,
            c if c == quote => return i + 1,
            _ => i += 1,
        }
    }
    chars.len()
}

/// The index after the raw string `"delim( ... )delim"` that opens at `open`.
fn raw_literal_end(chars: &[char], open: usize) -> usize {
    let Some(paren) = chars[open..].iter().position(|&c| c == '(') else {
        return literal_end(chars, open);
    };
    let delim: Vec<char> = chars[open + 1..open + paren].to_vec();
    let mut close = vec![')'];
    close.extend(&delim);
    close.push('"');
    let from = open + paren + 1;
    chars[from..]
        .windows(close.len())
        .position(|w| w == close.as_slice())
        .map_or(chars.len(), |at| from + at + close.len())
}

/// One open `#if` group.
struct Group {
    /// Whether the enclosing code is compiled.
    outer: bool,
    /// Whether a branch of this group was already compiled.
    taken: bool,
    /// Whether the current branch is compiled.
    active: bool,
}

struct Expander {
    macros: HashMap<String, Macro>,
    budget: usize,
    spent: usize,
}

/// The work an expansion may not exceed, as an error to unwind with.
struct OverBudget;

impl Expander {
    fn defined(&self, name: &str) -> bool {
        name == "ONLINE_JUDGE" || self.macros.contains_key(name)
    }

    fn define(&mut self, rest: &[Tok]) {
        let mut it = rest.iter().skip_while(|t| t.blank());
        let Some(name) = it.next().filter(|t| t.kind == Kind::Ident) else {
            return;
        };
        let after: Vec<Tok> = it.cloned().collect();
        // Function-like only when `(` follows the name with no space.
        let (params, variadic, body) = if after.first().is_some_and(|t| t.is("(")) {
            let Some(close) = after.iter().position(|t| t.is(")")) else {
                return;
            };
            let mut params = Vec::new();
            let mut variadic = false;
            for t in &after[1..close] {
                match t.kind {
                    Kind::Ident => params.push(t.text.clone()),
                    Kind::Punct if t.text == "." => variadic = true,
                    _ => {}
                }
            }
            (Some(params), variadic, after[close + 1..].to_vec())
        } else {
            (None, false, after)
        };
        let body = trim(&body).to_vec();
        self.macros.insert(
            name.text.clone(),
            Macro {
                params,
                variadic,
                body,
            },
        );
    }

    /// Whether an `#if` or `#elif` condition holds. Only `defined`, integer
    /// literals, `!`, `&&`, `||` and parentheses are understood; any other
    /// condition counts as true, so code under a version or compiler check
    /// is kept.
    fn condition(&self, tokens: &[Tok]) -> bool {
        let toks: Vec<&Tok> = tokens.iter().filter(|t| !t.blank()).collect();
        let mut i = 0;
        // Reduce to a string over {0, 1, !, &, |, (, )} and evaluate it.
        let mut expr = String::new();
        while i < toks.len() {
            let t = toks[i];
            match t.kind {
                Kind::Ident if t.text == "defined" => {
                    let paren = toks.get(i + 1).is_some_and(|n| n.is("("));
                    let name = toks.get(i + 1 + usize::from(paren));
                    let Some(name) = name.filter(|n| n.kind == Kind::Ident) else {
                        return true;
                    };
                    expr.push(if self.defined(&name.text) { '1' } else { '0' });
                    i += 2 + 2 * usize::from(paren);
                    continue;
                }
                Kind::Ident => match self.macros.get(&t.text) {
                    None => expr.push('0'),
                    Some(_) => return true,
                },
                Kind::Number => {
                    match t.text.trim_end_matches(['u', 'U', 'l', 'L']).parse::<i64>() {
                        Ok(n) => expr.push(if n != 0 { '1' } else { '0' }),
                        Err(_) => return true,
                    }
                }
                Kind::Punct if matches!(t.text.as_str(), "!" | "(" | ")") => {
                    // `!=` is a comparison, which is not understood.
                    if t.text == "!" && toks.get(i + 1).is_some_and(|n| n.is("=")) {
                        return true;
                    }
                    expr.push_str(&t.text);
                }
                Kind::Punct if matches!(t.text.as_str(), "&" | "|") => {
                    if !toks.get(i + 1).is_some_and(|n| n.text == t.text) {
                        return true;
                    }
                    expr.push_str(&t.text);
                    i += 1;
                }
                _ => return true,
            }
            i += 1;
        }
        let chars: Vec<char> = expr.chars().collect();
        let mut at = 0;
        match eval_or(&chars, &mut at) {
            Some(value) if at == chars.len() => value,
            _ => true,
        }
    }

    /// `tokens` with every macro call replaced. `hidden` holds the macros
    /// being expanded, which are not expanded again inside themselves.
    fn expand(
        &mut self,
        tokens: &[Tok],
        hidden: &mut Vec<String>,
        out: &mut Vec<Tok>,
    ) -> Result<(), OverBudget> {
        let mut i = 0;
        while i < tokens.len() {
            let t = &tokens[i];
            i += 1;
            self.spent += 1;
            if self.spent > self.budget {
                return Err(OverBudget);
            }
            let known = t.kind == Kind::Ident
                && hidden.len() < MAX_DEPTH
                && !hidden.contains(&t.text)
                && self.macros.contains_key(&t.text);
            if !known {
                out.push(t.clone());
                continue;
            }
            let mac = self.macros[&t.text].clone();
            let Some(params) = &mac.params else {
                // A body that ends in a function-like macro's name takes
                // its arguments from the code after it.
                let mut body = mac.body.clone();
                let mut breaks = 0;
                let calls = body.last().is_some_and(|last| {
                    last.kind == Kind::Ident
                        && self
                            .macros
                            .get(&last.text)
                            .is_some_and(|m| m.params.is_some())
                });
                if calls {
                    let mut open = i;
                    while tokens.get(open).is_some_and(Tok::blank) {
                        open += 1;
                    }
                    if tokens.get(open).is_some_and(|n| n.is("("))
                        && let Some((_, end)) = arguments(tokens, open)
                    {
                        breaks = tokens[i..end]
                            .iter()
                            .filter(|a| a.kind == Kind::Newline)
                            .count();
                        body.extend(
                            tokens[open..end]
                                .iter()
                                .filter(|a| a.kind != Kind::Newline)
                                .cloned(),
                        );
                        i = end;
                    }
                }
                hidden.push(t.text.clone());
                out.push(Tok::space());
                let result = self.expand(&body, hidden, out);
                out.push(Tok::space());
                hidden.pop();
                result?;
                out.extend((0..breaks).map(|_| Tok::new(Kind::Newline, "\n")));
                continue;
            };
            // A function-like macro's name without `(` is an ordinary name.
            let mut open = i;
            while tokens.get(open).is_some_and(Tok::blank) {
                open += 1;
            }
            if !tokens.get(open).is_some_and(|n| n.is("(")) {
                out.push(t.clone());
                continue;
            }
            let Some((args, end)) = arguments(tokens, open) else {
                out.push(t.clone());
                continue;
            };
            let breaks = tokens[i..end]
                .iter()
                .filter(|a| a.kind == Kind::Newline)
                .count();
            i = end;
            let body = self.substitute(&mac, params, &args, hidden)?;
            hidden.push(t.text.clone());
            out.push(Tok::space());
            let result = self.expand(&body, hidden, out);
            out.push(Tok::space());
            hidden.pop();
            result?;
            // The line breaks the call held follow it, so later code keeps
            // its line.
            out.extend((0..breaks).map(|_| Tok::new(Kind::Newline, "\n")));
        }
        Ok(())
    }

    /// A function-like macro's body with its parameters replaced.
    fn substitute(
        &mut self,
        mac: &Macro,
        params: &[String],
        args: &[Vec<Tok>],
        hidden: &mut Vec<String>,
    ) -> Result<Vec<Tok>, OverBudget> {
        let argument = |name: &str| -> Option<Vec<Tok>> {
            if let Some(at) = params.iter().position(|p| p == name) {
                return Some(args.get(at).cloned().unwrap_or_default());
            }
            (mac.variadic && name == "__VA_ARGS__").then(|| {
                let mut rest = Vec::new();
                for (n, arg) in args.iter().skip(params.len()).enumerate() {
                    if n > 0 {
                        rest.push(Tok::new(Kind::Punct, ","));
                    }
                    rest.extend(arg.iter().cloned());
                }
                rest
            })
        };
        let body = &mac.body;
        let mut out: Vec<Tok> = Vec::new();
        let mut i = 0;
        while i < body.len() {
            let t = &body[i];
            // `#param` is the argument's text as a string literal.
            if t.is("#") {
                let mut next = i + 1;
                while body.get(next).is_some_and(Tok::blank) {
                    next += 1;
                }
                if let Some(arg) = body
                    .get(next)
                    .filter(|n| n.kind == Kind::Ident)
                    .and_then(|n| argument(&n.text))
                {
                    let text = spell(trim(&arg)).replace('\\', "\\\\").replace('"', "\\\"");
                    out.push(Tok::new(Kind::Literal, format!("\"{text}\"")));
                    i = next + 1;
                    continue;
                }
            }
            // `a ## b` joins its neighbours' spellings into one token.
            if t.is("##") {
                while out.last().is_some_and(Tok::blank) {
                    out.pop();
                }
                let mut next = i + 1;
                while body.get(next).is_some_and(Tok::blank) {
                    next += 1;
                }
                let right = match body.get(next) {
                    Some(n) if n.kind == Kind::Ident => {
                        argument(&n.text).map_or_else(|| n.text.clone(), |a| spell(trim(&a)))
                    }
                    Some(n) => n.text.clone(),
                    None => String::new(),
                };
                let left = out.pop().map(|l| l.text).unwrap_or_default();
                let joined = format!("{left}{right}");
                let mut in_comment = false;
                out.extend(lex(&joined, &mut in_comment));
                i = next + 1;
                continue;
            }
            if t.kind == Kind::Ident
                && let Some(arg) = argument(&t.text)
            {
                // An operand of `##` is pasted as spelled; any other
                // use is expanded first.
                let mut next = i + 1;
                while body.get(next).is_some_and(Tok::blank) {
                    next += 1;
                }
                if body.get(next).is_some_and(|n| n.is("##")) {
                    out.extend(trim(&arg).iter().cloned());
                } else {
                    out.push(Tok::space());
                    self.expand(&arg, hidden, &mut out)?;
                    out.push(Tok::space());
                }
                i += 1;
                continue;
            }
            out.push(t.clone());
            i += 1;
        }
        // The call's line breaks are added once, after the expansion.
        out.retain(|t| t.kind != Kind::Newline);
        Ok(out)
    }
}

fn eval_or(e: &[char], at: &mut usize) -> Option<bool> {
    let mut value = eval_and(e, at)?;
    while e.get(*at) == Some(&'|') {
        *at += 1;
        value |= eval_and(e, at)?;
    }
    Some(value)
}

fn eval_and(e: &[char], at: &mut usize) -> Option<bool> {
    let mut value = eval_not(e, at)?;
    while e.get(*at) == Some(&'&') {
        *at += 1;
        value &= eval_not(e, at)?;
    }
    Some(value)
}

fn eval_not(e: &[char], at: &mut usize) -> Option<bool> {
    match e.get(*at)? {
        '!' => {
            *at += 1;
            eval_not(e, at).map(|v| !v)
        }
        '(' => {
            *at += 1;
            let value = eval_or(e, at)?;
            (e.get(*at) == Some(&')')).then(|| {
                *at += 1;
                value
            })
        }
        '0' | '1' => {
            *at += 1;
            Some(e[*at - 1] == '1')
        }
        _ => None,
    }
}

/// The arguments of the call whose `(` is at `open`, split at top-level
/// commas, and the index after its `)`. `None` when the call never closes.
fn arguments(tokens: &[Tok], open: usize) -> Option<(Vec<Vec<Tok>>, usize)> {
    let mut args = vec![Vec::new()];
    let mut depth = 0usize;
    for (i, t) in tokens.iter().enumerate().skip(open) {
        if t.kind == Kind::Punct {
            match t.text.as_str() {
                "(" | "[" | "{" => {
                    depth += 1;
                    if depth == 1 {
                        continue;
                    }
                }
                ")" | "]" | "}" => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        if args.len() == 1 && args[0].iter().all(Tok::blank) {
                            args.clear();
                        }
                        return Some((args, i + 1));
                    }
                }
                "," if depth == 1 => {
                    args.push(Vec::new());
                    continue;
                }
                _ => {}
            }
        }
        args.last_mut()
            .expect("one argument is always open")
            .push(t.clone());
    }
    None
}

fn trim(tokens: &[Tok]) -> &[Tok] {
    let start = tokens
        .iter()
        .position(|t| !t.blank())
        .unwrap_or(tokens.len());
    let end = tokens
        .iter()
        .rposition(|t| !t.blank())
        .map_or(start, |e| e + 1);
    &tokens[start..end]
}

fn spell(tokens: &[Tok]) -> String {
    tokens
        .iter()
        .map(|t| if t.blank() { " " } else { t.text.as_str() })
        .collect()
}

/// `source` with its own macros expanded and its directives removed, line
/// for line. A program whose expansion is too large is returned as written.
pub fn expand_macros(source: &str) -> String {
    let lines = logical_lines(source);
    let mut expander = Expander {
        macros: HashMap::new(),
        budget: 0,
        spent: 0,
    };
    // Text between directives, expanded as one run so a call may span lines.
    let mut pending: Vec<Tok> = Vec::new();
    let mut out: Vec<Tok> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut in_comment = false;
    let mut total = 0usize;
    let newline = || Tok::new(Kind::Newline, "\n");

    let flush =
        |expander: &mut Expander, pending: &mut Vec<Tok>, out: &mut Vec<Tok>, total: usize| {
            expander.budget = (total * GROWTH_LIMIT).max(MIN_BUDGET);
            let mut hidden = Vec::new();
            let run = std::mem::take(pending);
            expander.expand(&run, &mut hidden, out)
        };

    for (n, line) in lines.iter().enumerate() {
        let was_in_comment = in_comment;
        let tokens = lex(&line.text, &mut in_comment);
        total += tokens.len();
        let breaks = line.lines - usize::from(n + 1 == lines.len());
        let active = groups.last().is_none_or(|g| g.active);
        let first = tokens.iter().position(|t| !t.blank());
        let directive = !was_in_comment && first.is_some_and(|f| tokens[f].is("#"));
        if !directive {
            if active {
                pending.extend(tokens);
            }
            pending.extend((0..breaks).map(|_| newline()));
            continue;
        }
        let rest = &tokens[first.expect("a directive has a first token") + 1..];
        let name_at = rest.iter().position(|t| !t.blank());
        let name = name_at.map_or("", |i| rest[i].text.as_str());
        let args = name_at.map_or(&[][..], |i| &rest[i + 1..]);
        match name {
            "define" if active => {
                if flush(&mut expander, &mut pending, &mut out, total).is_err() {
                    return source.to_owned();
                }
                expander.define(args);
            }
            "undef" if active => {
                if flush(&mut expander, &mut pending, &mut out, total).is_err() {
                    return source.to_owned();
                }
                if let Some(t) = args.iter().find(|t| t.kind == Kind::Ident) {
                    expander.macros.remove(&t.text);
                }
            }
            "ifdef" | "ifndef" | "if" => {
                let holds = match name {
                    "if" => expander.condition(args),
                    _ => {
                        let defined = args
                            .iter()
                            .find(|t| t.kind == Kind::Ident)
                            .is_some_and(|t| expander.defined(&t.text));
                        defined == (name == "ifdef")
                    }
                };
                groups.push(Group {
                    outer: active,
                    taken: active && holds,
                    active: active && holds,
                });
            }
            "elif" | "else" => {
                if let Some(group) = groups.last() {
                    let holds =
                        group.outer && !group.taken && (name == "else" || expander.condition(args));
                    let group = groups.last_mut().expect("checked above");
                    group.active = holds;
                    group.taken |= holds;
                }
            }
            "endif" => {
                groups.pop();
            }
            _ => {}
        }
        pending.extend((0..breaks).map(|_| newline()));
    }
    if flush(&mut expander, &mut pending, &mut out, total).is_err() {
        return source.to_owned();
    }

    let mut text = String::with_capacity(source.len());
    for t in &out {
        text.push_str(&t.text);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Grammar, tokenize};

    fn stream(source: &str) -> Vec<u64> {
        tokenize(Grammar::Cpp, &expand_macros(source))
            .iter()
            .map(|t| t.hash)
            .collect()
    }

    fn squeeze(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn object_and_function_macros_expand() {
        let source = "#define N 100\n#define SQ(x) ((x) * (x))\nint a[N]; int b = SQ(a[0] + 1);\n";
        let out = expand_macros(source);
        assert_eq!(
            squeeze(&out),
            "int a[ 100 ]; int b = (( a[0] + 1 ) * ( a[0] + 1 )) ;"
        );
    }

    #[test]
    fn the_line_count_and_each_statements_line_are_kept() {
        let source = "#include <cstdio>\n#define FOR(i, n) \\\n    for (int i = 0; i < n; i++)\nint main() {\n    FOR(i,\n        10)\n        puts(\"x\");\n    return 0;\n}\n";
        let out = expand_macros(source);
        assert_eq!(out.split('\n').count(), source.split('\n').count());
        let lines: Vec<&str> = out.split('\n').collect();
        assert!(lines[..3].iter().all(|l| l.trim().is_empty()), "{out:?}");
        assert!(lines[3].contains("int main"));
        assert!(
            lines[4].contains("for (int i = 0; i < 10 ; i++)")
                || squeeze(lines[4]).contains("for (int i = 0; i < 10 ; i ++)"),
            "{out:?}"
        );
        assert!(lines[6].contains("puts"));
        assert!(lines[7].contains("return 0"));
    }

    #[test]
    fn a_macro_is_not_expanded_inside_itself() {
        assert_eq!(
            squeeze(&expand_macros("#define a a + b\n#define b a\nint x = a;\n")),
            "int x = a + a ;"
        );
    }

    #[test]
    fn a_macro_that_grows_without_bound_leaves_the_program_as_written() {
        let mut source = String::from("#define A0 x x\n");
        for i in 1..40 {
            source.push_str(&format!("#define A{i} A{} A{}\n", i - 1, i - 1));
        }
        source.push_str("int y = A39;\n");
        assert_eq!(expand_macros(&source), source);
    }

    #[test]
    fn strings_and_comments_are_not_expanded() {
        let out = expand_macros(
            "#define x y\nconst char *s = \"x\"; // x\nint x; /* x\n x */ int z = x;\n",
        );
        assert_eq!(squeeze(&out), "const char *s = \"x\"; int y ; int z = y ;");
        assert_eq!(out.split('\n').count(), 5);
    }

    #[test]
    fn stringify_paste_and_variadic_arguments_work() {
        let out = expand_macros(
            "#define STR(x) #x\n#define CAT(a, b) a##b\n#define LOG(fmt, ...) printf(fmt, __VA_ARGS__)\nconst char *s = STR(a + b); int CAT(foo, 1) = 2; LOG(\"%d %d\", p, q);\n",
        );
        assert_eq!(
            squeeze(&out),
            "const char *s = \"a + b\" ; int foo1 = 2; printf( \"%d %d\" , p, q ) ;"
        );
    }

    #[test]
    fn conditionals_keep_the_branch_that_compiles() {
        let source = "#define LOCAL_OFF 0\n#ifdef LOCAL\nint debug;\n#else\nint judge;\n#endif\n#ifdef ONLINE_JUDGE\nint online;\n#endif\n#if defined(LOCAL) || 0\nint never;\n#elif !defined(LOCAL)\nint other;\n#endif\n#if __cplusplus >= 201103L\nint modern;\n#endif\n";
        let out = expand_macros(source);
        assert_eq!(
            squeeze(&out),
            "int judge; int online; int other; int modern;"
        );
        assert_eq!(out.split('\n').count(), source.split('\n').count());
    }

    #[test]
    fn a_function_like_name_without_a_call_is_kept() {
        assert_eq!(
            squeeze(&expand_macros("#define f(x) x\nint f;\n")),
            "int f;"
        );
    }

    const PLAIN: &str = "#include <bits/stdc++.h>\nusing namespace std;\nint main() {\n    int n;\n    cin >> n;\n    long long sum = 0;\n    for (int i = 0; i < n; i++) {\n        int x;\n        cin >> x;\n        if (x > 0) {\n            sum += x;\n        } else {\n            sum -= x;\n        }\n    }\n    cout << sum << endl;\n    return 0;\n}\n";

    #[test]
    fn code_hidden_behind_macros_has_the_plain_programs_stream() {
        let hidden = "#include <bits/stdc++.h>\n#define OO for\n#define QQ if\n#define LL {\n#define RR }\n#define II int\n#define SS ;\n#define EE else\n#define ll long long\n#define rep(i, n) OO (II i = 0; i < n; i++)\nusing namespace std SS\nII main() LL\n    II n SS\n    cin >> n SS\n    ll sum = 0 SS\n    rep(i, n) LL\n        II x SS\n        cin >> x SS\n        QQ (x > 0) LL\n            sum += x SS\n        RR EE LL\n            sum -= x SS\n        RR\n    RR\n    cout << sum << endl SS\n    return 0 SS\nRR\n";
        assert_eq!(stream(hidden), stream(PLAIN));
        // Unexpanded, the two do not even parse alike.
        let raw = |s: &str| {
            tokenize(Grammar::Cpp, s)
                .iter()
                .map(|t| t.hash)
                .collect::<Vec<_>>()
        };
        assert_ne!(raw(hidden), raw(PLAIN));
    }

    #[test]
    fn an_alias_of_a_function_like_macro_takes_the_arguments_after_it() {
        let out = expand_macros("#define SQ(x) x * x\n#define sq SQ\nint y = sq(3);\n");
        assert_eq!(squeeze(&out), "int y = 3 * 3 ;");
    }

    #[test]
    fn a_keyword_can_be_redefined() {
        let out = expand_macros(
            "#define int long long\nint x;\nsigned main() { int y = 0; return y; }\n",
        );
        assert_eq!(
            squeeze(&out),
            "long long x; signed main() { long long y = 0; return y; }"
        );
    }

    #[test]
    fn a_program_without_directives_only_loses_its_comments() {
        let source = "int main() {\n    return 0; // done\n}\n";
        assert_eq!(expand_macros(source), "int main() {\n    return 0; \n}\n");
    }
}
