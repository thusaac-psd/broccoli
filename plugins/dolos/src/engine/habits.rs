//! The habits a C or C++ program shows, and a profile that weighs them.
//!
//! People trained on contests and general-purpose models write the same
//! algorithm with different habits: one reaches for global arrays, `cin.tie(0)`
//! and shorthand macros and leaves commented-out code behind, the other for
//! `cin.tie(nullptr)`, `reserve` and a guarded read. A [`Profile`] is fitted
//! from programs known to be a model's (the contest's AI reference answers)
//! against the contest's own submissions, and scores how much more a program's
//! habits look like the former. No habit reads a name the author chose or the
//! layout of the code, so renaming and reformatting leave the score unchanged.
//! The score is a reason to read a program and never a finding.

use super::tokenize::Grammar;

/// Programs with less code than this show too few habits to weigh.
pub const WEIGHED_CHARS: usize = 300;
/// A profile needs this many model programs, or its weights are noise.
pub const FIT_PROGRAMS: usize = 30;

/// One comment and the line it starts on, zero-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub line: u32,
    pub text: String,
}

/// Splits a source into its code and its comments. Strings and character
/// literals stay in the code, so a comment marker inside one is not a
/// comment.
fn split(grammar: Grammar, source: &str) -> (String, Vec<Comment>) {
    let hash_comments = grammar == Grammar::Python;
    let chars: Vec<char> = source.chars().collect();
    let mut code = String::with_capacity(source.len());
    let mut comments = Vec::new();
    let mut line = 0u32;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if !hash_comments && c == '/' && next == Some('/') {
            let start = i + 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            comments.push(Comment {
                line,
                text: chars[start..i].iter().collect(),
            });
        } else if !hash_comments && c == '/' && next == Some('*') {
            let from = line;
            let start = i + 2;
            i = start;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                if chars[i] == '\n' {
                    line += 1;
                    code.push('\n');
                }
                i += 1;
            }
            comments.push(Comment {
                line: from,
                text: chars[start..i.min(chars.len())].iter().collect(),
            });
            i = (i + 2).min(chars.len());
        } else if hash_comments && c == '#' {
            let start = i + 1;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            comments.push(Comment {
                line,
                text: chars[start..i].iter().collect(),
            });
        } else if c == '"' || (c == '\'' && !separates_digits(grammar, &chars, i)) {
            code.push(c);
            i += 1;
            while i < chars.len() && chars[i] != c && chars[i] != '\n' {
                if chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1] != '\n' {
                    code.push(chars[i]);
                    i += 1;
                }
                code.push(chars[i]);
                i += 1;
            }
            if i < chars.len() && chars[i] == c {
                code.push(c);
                i += 1;
            }
        } else {
            if c == '\n' {
                line += 1;
            }
            code.push(c);
            i += 1;
        }
    }
    (code, comments)
}

/// Whether the `'` at `at` sits inside a number, as in `1'000'000`.
fn separates_digits(grammar: Grammar, chars: &[char], at: usize) -> bool {
    grammar == Grammar::Cpp
        && at > 0
        && chars[at - 1].is_ascii_alphanumeric()
        && chars.get(at + 1).is_some_and(|c| c.is_ascii_alphanumeric())
}

/// One habit. The order is the bit each takes in [`Habits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Habit {
    // How a general-purpose model writes C++ by default.
    GuardedRead,
    TieNullptr,
    Reserve,
    StaticCast,
    SizeT,
    StdPrefix,
    NamedLambda,
    PreIncrementLoop,
    ConstReference,
    Emplace,
    StdArray,
    Constexpr,
    SentenceComment,
    // How contest-trained people write it.
    TieZero,
    IntLongLong,
    GlobalArray,
    SizeConstant,
    FastRead,
    OneIndexedLoop,
    ScanfPrintf,
    ShorthandMacro,
    Freopen,
    PostIncrementLoop,
    Endl,
    // Traces of a person at work and of their own setup.
    CommentedCode,
    HanComment,
    LocalBlock,
    DebugPrint,
    Assert,
    RandomSeed,
    OwnNamespace,
}

impl Habit {
    pub const ALL: [Habit; 31] = [
        Habit::GuardedRead,
        Habit::TieNullptr,
        Habit::Reserve,
        Habit::StaticCast,
        Habit::SizeT,
        Habit::StdPrefix,
        Habit::NamedLambda,
        Habit::PreIncrementLoop,
        Habit::ConstReference,
        Habit::Emplace,
        Habit::StdArray,
        Habit::Constexpr,
        Habit::SentenceComment,
        Habit::TieZero,
        Habit::IntLongLong,
        Habit::GlobalArray,
        Habit::SizeConstant,
        Habit::FastRead,
        Habit::OneIndexedLoop,
        Habit::ScanfPrintf,
        Habit::ShorthandMacro,
        Habit::Freopen,
        Habit::PostIncrementLoop,
        Habit::Endl,
        Habit::CommentedCode,
        Habit::HanComment,
        Habit::LocalBlock,
        Habit::DebugPrint,
        Habit::Assert,
        Habit::RandomSeed,
        Habit::OwnNamespace,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Habit::GuardedRead => "guarded_read",
            Habit::TieNullptr => "tie_nullptr",
            Habit::Reserve => "reserve",
            Habit::StaticCast => "static_cast",
            Habit::SizeT => "size_t",
            Habit::StdPrefix => "std_prefix",
            Habit::NamedLambda => "named_lambda",
            Habit::PreIncrementLoop => "pre_increment_loop",
            Habit::ConstReference => "const_reference",
            Habit::Emplace => "emplace",
            Habit::StdArray => "std_array",
            Habit::Constexpr => "constexpr",
            Habit::SentenceComment => "sentence_comment",
            Habit::TieZero => "tie_zero",
            Habit::IntLongLong => "int_long_long",
            Habit::GlobalArray => "global_array",
            Habit::SizeConstant => "size_constant",
            Habit::FastRead => "fast_read",
            Habit::OneIndexedLoop => "one_indexed_loop",
            Habit::ScanfPrintf => "scanf_printf",
            Habit::ShorthandMacro => "shorthand_macro",
            Habit::Freopen => "freopen",
            Habit::PostIncrementLoop => "post_increment_loop",
            Habit::Endl => "endl",
            Habit::CommentedCode => "commented_code",
            Habit::HanComment => "han_comment",
            Habit::LocalBlock => "local_block",
            Habit::DebugPrint => "debug_print",
            Habit::Assert => "assert",
            Habit::RandomSeed => "random_seed",
            Habit::OwnNamespace => "own_namespace",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Habit::ALL.into_iter().find(|habit| habit.as_str() == text)
    }

    /// The bit the habit takes in [`Habits::bits`].
    pub fn bit(self) -> u64 {
        1 << (self as u8)
    }
}

/// The habits one program shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Habits(u64);

impl Habits {
    pub fn has(self, habit: Habit) -> bool {
        self.0 & habit.bit() != 0
    }

    fn set(&mut self, habit: Habit, shown: bool) {
        if shown {
            self.0 |= habit.bit();
        }
    }

    pub fn bits(self) -> u64 {
        self.0
    }

    pub fn from_bits(bits: u64) -> Self {
        Self(bits)
    }
}

/// Words, numbers and single punctuation characters of `code`, with `::`,
/// `++`, `--`, `>>`, `<<`, `<=` and `!=` kept whole. A line starting with `#`
/// yields `#` and its words like any other.
fn lex(code: &str) -> Vec<&str> {
    let bytes = code.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c.is_ascii_alphanumeric() || c == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            tokens.push(&code[start..i]);
        } else if c == b'"' || c == b'\'' {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != c && bytes[i] != b'\n' {
                i += if bytes[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(bytes.len());
            tokens.push(&code[start..start + 1]);
        } else if !c.is_ascii() {
            let width = code[i..].chars().next().map_or(1, char::len_utf8);
            i += width;
        } else {
            let pair = code.get(i..i + 2);
            if matches!(pair, Some("::" | "++" | "--" | ">>" | "<<" | "<=" | "!=")) {
                tokens.push(&code[i..i + 2]);
                i += 2;
            } else {
                tokens.push(&code[i..i + 1]);
                i += 1;
            }
        }
    }
    tokens
}

fn word(token: &str) -> bool {
    token
        .bytes()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
}

/// Whether `tokens` holds `pattern` in a row. `_` in the pattern is any word.
fn has(tokens: &[&str], pattern: &[&str]) -> bool {
    tokens.windows(pattern.len()).any(|run| {
        run.iter()
            .zip(pattern)
            .all(|(token, want)| token == want || (*want == "_" && word(token)))
    })
}

fn any(tokens: &[&str], words: &[&str]) -> bool {
    tokens.iter().any(|token| words.contains(token))
}

const SIZE_NAMES: [&str; 12] = [
    "N", "M", "MAXN", "maxn", "MAX", "mxn", "MX", "maxN", "INF", "inf", "mod", "MOD",
];
const SHORTHANDS: [&str; 9] = ["pb", "fi", "se", "mp", "rep", "per", "FOR", "REP", "all"];
const LOCAL_NAMES: [&str; 7] = [
    "LOCAL",
    "ONLINE_JUDGE",
    "DEBUG",
    "_DEBUG",
    "LOCAL_JUDGE",
    "local",
    "debug",
];
const ELEMENT_TYPES: [&str; 8] = ["int", "ll", "LL", "long", "char", "bool", "double", "i64"];

/// A declaration outside every function that declares an array: an element
/// type, then a `[` before the statement's `;`, with no `(` in between.
fn global_array(tokens: &[&str]) -> bool {
    let mut depth = 0usize;
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i] {
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            token if depth == 0 && ELEMENT_TYPES.contains(&token) => {
                let rest = &tokens[i + 1..];
                let end = rest
                    .iter()
                    .position(|t| matches!(*t, ";" | "(" | "{" | "="))
                    .unwrap_or(rest.len());
                if rest.get(end) == Some(&";") && rest[..end].contains(&"[") {
                    return true;
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// `const` type `&` name, as a parameter is passed by constant reference.
fn const_reference(tokens: &[&str]) -> bool {
    tokens.iter().enumerate().any(|(at, token)| {
        if *token != "const" || !matches!(at.checked_sub(1).map(|i| tokens[i]), Some("(" | ",")) {
            return false;
        }
        let rest = &tokens[at + 1..tokens.len().min(at + 16)];
        let Some(amp) = rest.iter().position(|t| *t == "&") else {
            return false;
        };
        !rest[..amp].iter().any(|t| matches!(*t, ")" | ";" | "{"))
            && rest.get(amp + 1).is_some_and(|t| word(t))
            && matches!(rest.get(amp + 2), Some(&"," | &")"))
    })
}

fn guarded_read(tokens: &[&str]) -> bool {
    if has(tokens, &["if", "(", "!", "(", "cin", ">>"])
        || has(tokens, &["if", "(", "!", "(", "std", "::", "cin", ">>"])
    {
        return true;
    }
    tokens.windows(3).enumerate().any(|(at, run)| {
        run == ["if", "(", "scanf"]
            && tokens[at..tokens.len().min(at + 40)]
                .windows(2)
                .any(|pair| pair[0] == ")" && pair[1] == "!=")
    })
}

fn int_long_long(tokens: &[&str]) -> bool {
    has(tokens, &["#", "define", "int", "long", "long"]) || has(tokens, &["signed", "main"])
}

fn size_constant(tokens: &[&str]) -> bool {
    tokens.windows(3).any(|run| {
        ((run[0] == "const" && run[1] == "int") || (run[0] == "#" && run[1] == "define"))
            && SIZE_NAMES.contains(&run[2])
    })
}

fn one_indexed_loop(tokens: &[&str]) -> bool {
    tokens.windows(5).any(|run| {
        run[0] == "=" && run[1] == "1" && run[2] == ";" && word(run[3]) && run[4] == "<="
    })
}

fn own_namespace(tokens: &[&str]) -> bool {
    tokens
        .windows(3)
        .any(|run| run[0] == "namespace" && word(run[1]) && run[1] != "std" && run[2] == "{")
}

fn local_block(tokens: &[&str]) -> bool {
    tokens.iter().enumerate().any(|(at, token)| {
        *token == "#"
            && matches!(tokens.get(at + 1), Some(&"if" | &"ifdef" | &"ifndef"))
            && tokens[at + 2..tokens.len().min(at + 6)]
                .iter()
                .any(|name| LOCAL_NAMES.contains(name))
    })
}

/// A comment that reads as prose: four words or more and nothing that marks
/// code.
fn sentence(comment: &str) -> bool {
    let code = comment.contains([';', '{', '}', '=']);
    let words = comment
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| w.len() >= 2)
        .count();
    !code && words >= 4
}

/// A comment that holds code put aside: a statement end, a brace or a call.
fn code_put_aside(comment: &str) -> bool {
    if comment.contains([';', '{', '}']) {
        return true;
    }
    let bytes = comment.as_bytes();
    bytes
        .windows(2)
        .any(|pair| (pair[0].is_ascii_alphanumeric() || pair[0] == b'_') && pair[1] == b'(')
}

fn han(comment: &str) -> bool {
    comment
        .chars()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        .count()
        >= 4
}

/// Phrasing an assistant uses to narrate an answer or a change to it, in the
/// lower case comments are compared in.
const NOTE_PHRASES: [&str; 24] = [
    "修复",
    "修正",
    "改成了",
    "改为了",
    "修改后",
    "优化后",
    "更新后",
    "原代码",
    "原来的代码",
    "你的代码",
    "根据题意",
    "以下是",
    "完整代码",
    "fixed:",
    "fix:",
    "the fix",
    "changed to",
    "changed from",
    "updated to",
    "your code",
    "original code",
    "as requested",
    "here is the",
    "here's the",
];
/// What a template's placeholder comment says, which is addressed to the
/// contestant and not by an assistant.
const PLACEHOLDER: &str = "code her";
/// The longest quote kept of a note.
const NOTE_CHARS: usize = 200;

/// The first comment that reads as an assistant talking to the person it
/// answers, trimmed to a quotable length.
fn assistant_note(comments: &[Comment]) -> Option<String> {
    comments.iter().find_map(|comment| {
        let text = comment.text.to_lowercase();
        if text.contains(PLACEHOLDER) {
            return None;
        }
        NOTE_PHRASES
            .iter()
            .any(|phrase| text.contains(phrase))
            .then(|| comment.text.trim().chars().take(NOTE_CHARS).collect())
    })
}

/// A hash of the code that stays the same across builds and machines.
fn stable_hash(code: impl Iterator<Item = char>) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut bytes = [0; 4];
    for c in code {
        for byte in c.encode_utf8(&mut bytes).bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// What one program shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub habits: Habits,
    /// The code it holds, without whitespace or comments.
    pub chars: usize,
    /// A hash of that code: equal for two programs that differ only in
    /// comments and spacing.
    pub code_hash: u64,
    /// The text its comments hold.
    pub comment_chars: usize,
    /// A comment written by an assistant to the person it answers.
    pub note: Option<String>,
}

/// The habits `source` shows and how much code it holds, or `None` for a
/// language the habits are not defined for.
pub fn habits(grammar: Grammar, source: &str) -> Option<(Habits, usize)> {
    read(grammar, source).map(|reading| (reading.habits, reading.chars))
}

/// Reads `source`, or `None` for a language the habits are not defined for.
pub fn read(grammar: Grammar, source: &str) -> Option<Reading> {
    if grammar != Grammar::Cpp {
        return None;
    }
    let (code, comments) = split(grammar, source);
    let chars = code.chars().filter(|c| !c.is_whitespace()).count();
    let code_hash = stable_hash(code.chars().filter(|c| !c.is_whitespace()));
    let comment_chars = comments.iter().map(|c| c.text.trim().chars().count()).sum();
    let note = assistant_note(&comments);
    let tokens = lex(&code);
    let t = tokens.as_slice();
    let mut shown = Habits::default();
    shown.set(Habit::GuardedRead, guarded_read(t));
    shown.set(Habit::TieNullptr, has(t, &["tie", "(", "nullptr"]));
    shown.set(Habit::Reserve, has(t, &[".", "reserve", "("]));
    shown.set(Habit::StaticCast, has(t, &["static_cast", "<"]));
    shown.set(Habit::SizeT, any(t, &["size_t"]));
    shown.set(Habit::StdPrefix, has(t, &["std", "::", "_"]));
    shown.set(Habit::NamedLambda, has(t, &["auto", "_", "=", "["]));
    shown.set(Habit::PreIncrementLoop, has(t, &[";", "++", "_", ")"]));
    shown.set(Habit::ConstReference, const_reference(t));
    shown.set(Habit::Emplace, any(t, &["emplace_back", "emplace"]));
    shown.set(Habit::StdArray, has(t, &["array", "<"]));
    shown.set(Habit::Constexpr, any(t, &["constexpr"]));
    shown.set(
        Habit::SentenceComment,
        comments.iter().any(|c| sentence(&c.text)),
    );
    shown.set(
        Habit::TieZero,
        has(t, &["tie", "(", "0"]) || has(t, &["tie", "(", "NULL"]),
    );
    shown.set(Habit::IntLongLong, int_long_long(t));
    shown.set(Habit::GlobalArray, global_array(t));
    shown.set(Habit::SizeConstant, size_constant(t));
    shown.set(
        Habit::FastRead,
        any(t, &["getchar", "getchar_unlocked", "fread"]),
    );
    shown.set(Habit::OneIndexedLoop, one_indexed_loop(t));
    shown.set(Habit::ScanfPrintf, any(t, &["scanf", "printf"]));
    shown.set(
        Habit::ShorthandMacro,
        t.windows(2)
            .any(|run| SHORTHANDS.contains(&run[0]) && run[1] == "("),
    );
    shown.set(Habit::Freopen, any(t, &["freopen"]));
    shown.set(Habit::PostIncrementLoop, has(t, &[";", "_", "++", ")"]));
    shown.set(Habit::Endl, any(t, &["endl"]));
    shown.set(
        Habit::CommentedCode,
        comments.iter().any(|c| code_put_aside(&c.text)),
    );
    shown.set(Habit::HanComment, comments.iter().any(|c| han(&c.text)));
    shown.set(Habit::LocalBlock, local_block(t));
    shown.set(
        Habit::DebugPrint,
        has(t, &["cerr", "<<"]) || has(t, &["clog", "<<"]) || has(t, &["(", "stderr"]),
    );
    shown.set(Habit::Assert, has(t, &["assert", "("]));
    shown.set(
        Habit::RandomSeed,
        any(t, &["mt19937", "mt19937_64", "chrono", "srand"]),
    );
    shown.set(Habit::OwnNamespace, own_namespace(t));
    Some(Reading {
        habits: shown,
        chars,
        code_hash,
        comment_chars,
        note,
    })
}

/// A copy keeps at most one part in this many of the comment text it is
/// stripped of.
pub const STRIP_KEEPS_ONE_IN: usize = 5;
/// Comment text shorter than this is too little to call its removal a strip.
pub const STRIP_CHARS: usize = 80;

/// How many of a set of programs show each habit, in the order of
/// [`Habit::ALL`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tally {
    pub programs: usize,
    pub showing: [usize; Habit::ALL.len()],
}

/// What each habit says about where a program comes from: the log of how much
/// more often a model's programs show it, and of how much more often they
/// lack it.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    shown: [f64; Habit::ALL.len()],
    absent: [f64; Habit::ALL.len()],
}

impl Profile {
    /// The profile that tells `model` programs from the `field`. `None` with
    /// too few model programs to count habits in.
    pub fn fit(model: &[Habits], field: &[Habits]) -> Option<Self> {
        let count = |programs: &[Habits]| Tally {
            programs: programs.len(),
            showing: Habit::ALL.map(|habit| programs.iter().filter(|p| p.has(habit)).count()),
        };
        Self::from_tallies(&count(model), &count(field))
    }

    /// [`Profile::fit`] from how many programs of each side show each habit.
    pub fn from_tallies(model: &Tally, field: &Tally) -> Option<Self> {
        if model.programs < FIT_PROGRAMS || field.programs == 0 {
            return None;
        }
        let mut shown = [0.0; Habit::ALL.len()];
        let mut absent = [0.0; Habit::ALL.len()];
        for at in 0..Habit::ALL.len() {
            let share =
                |tally: &Tally| (tally.showing[at] as f64 + 1.0) / (tally.programs as f64 + 2.0);
            let (in_model, in_field) = (share(model), share(field));
            shown[at] = (in_model / in_field).ln();
            absent[at] = ((1.0 - in_model) / (1.0 - in_field)).ln();
        }
        Some(Self { shown, absent })
    }

    /// A stored profile. `None` unless both lists hold a weight per habit.
    pub fn from_weights(shown: &[f64], absent: &[f64]) -> Option<Self> {
        Some(Self {
            shown: shown.try_into().ok()?,
            absent: absent.try_into().ok()?,
        })
    }

    /// The weight of each habit when shown and when absent, in the order of
    /// [`Habit::ALL`].
    pub fn weights(&self) -> (&[f64], &[f64]) {
        (&self.shown, &self.absent)
    }

    /// How much more `program` looks like a model's than like the field's.
    /// Above zero leans toward a model.
    pub fn score(&self, program: Habits) -> f64 {
        Habit::ALL
            .into_iter()
            .enumerate()
            .map(|(at, habit)| {
                if program.has(habit) {
                    self.shown[at]
                } else {
                    self.absent[at]
                }
            })
            .sum()
    }

    /// The habits that moved `program`'s score the most toward a model, the
    /// strongest first: ones it shows that models show, and ones it lacks
    /// that people show.
    pub fn reasons(&self, program: Habits, most: usize) -> Vec<(Habit, bool, f64)> {
        let mut reasons: Vec<(Habit, bool, f64)> = Habit::ALL
            .into_iter()
            .enumerate()
            .map(|(at, habit)| {
                let shown = program.has(habit);
                let weight = if shown {
                    self.shown[at]
                } else {
                    self.absent[at]
                };
                (habit, shown, weight)
            })
            .filter(|(_, _, weight)| *weight > 0.0)
            .collect();
        reasons.sort_by(|left, right| right.2.total_cmp(&left.2));
        reasons.truncate(most);
        reasons
    }
}

/// The score that `share` of `scores` reach or pass, the line a program is
/// flagged from. `None` when the share leaves no program above the line.
pub fn flag_line(scores: &[f64], share: f64) -> Option<f64> {
    let mut sorted = scores.to_vec();
    sorted.sort_by(|left, right| right.total_cmp(left));
    let flagged = (sorted.len() as f64 * share).floor() as usize;
    flagged.checked_sub(1).map(|last| sorted[last])
}

#[cfg(test)]
mod tests {
    use super::*;

    const NATIVE: &str = r#"
#include <bits/stdc++.h>
#define int long long
#define pb push_back
using namespace std;
const int N = 2e5 + 5;
int a[N], n;
vector<int> g[N];
// int old(int x){return x+1;}
signed main() {
    ios::sync_with_stdio(0); cin.tie(0);
#ifdef LOCAL
    freopen("in.txt", "r", stdin);
#endif
    scanf("%lld", &n);
    for (int i = 1; i <= n; i++) g[i].pb(a[i]);
    cerr << n << endl;
    assert(n > 0);
    return 0;
}
"#;

    const MODEL: &str = r#"
#include <iostream>
#include <vector>
#include <array>
// Reads the test cases and prints the answer for each one.
static std::vector<int> solve(const std::vector<int>& values) {
    std::vector<int> out;
    out.reserve(values.size());
    auto add = [&](int v) { out.emplace_back(v); };
    for (std::size_t i = 0; i < values.size(); ++i) add(static_cast<int>(values[i]));
    return out;
}
int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    int n;
    if (!(std::cin >> n)) return 0;
    constexpr int limit = 5;
    std::array<int, 4> q{n, 0, 0, limit};
    return q[0] > 0 ? 0 : 0;
}
"#;

    fn of(source: &str) -> Habits {
        habits(Grammar::Cpp, source).expect("C++ has habits").0
    }

    #[test]
    fn comments_are_split_from_code_and_strings_are_not() {
        let source = "int a = 1'000; // one\nchar* s = \"// two\"; /* three\nfour */ int b;\n";
        let (code, comments) = split(Grammar::Cpp, source);
        let texts: Vec<&str> = comments.iter().map(|c| c.text.trim()).collect();
        assert_eq!(texts, vec!["one", "three\nfour"]);
        assert_eq!(comments[1].line, 1);
        assert!(code.contains("\"// two\""));
        assert!(code.contains("1'000"));
    }

    #[test]
    fn a_contest_native_program_shows_its_habits() {
        let shown = of(NATIVE);
        for habit in [
            Habit::TieZero,
            Habit::IntLongLong,
            Habit::GlobalArray,
            Habit::SizeConstant,
            Habit::OneIndexedLoop,
            Habit::ScanfPrintf,
            Habit::ShorthandMacro,
            Habit::Freopen,
            Habit::PostIncrementLoop,
            Habit::Endl,
            Habit::CommentedCode,
            Habit::LocalBlock,
            Habit::DebugPrint,
            Habit::Assert,
        ] {
            assert!(shown.has(habit), "{}", habit.as_str());
        }
        for habit in [
            Habit::TieNullptr,
            Habit::GuardedRead,
            Habit::Reserve,
            Habit::StdPrefix,
        ] {
            assert!(!shown.has(habit), "{}", habit.as_str());
        }
    }

    #[test]
    fn a_model_default_program_shows_its_habits() {
        let shown = of(MODEL);
        for habit in [
            Habit::GuardedRead,
            Habit::TieNullptr,
            Habit::Reserve,
            Habit::StaticCast,
            Habit::SizeT,
            Habit::StdPrefix,
            Habit::NamedLambda,
            Habit::PreIncrementLoop,
            Habit::ConstReference,
            Habit::Emplace,
            Habit::StdArray,
            Habit::Constexpr,
            Habit::SentenceComment,
        ] {
            assert!(shown.has(habit), "{}", habit.as_str());
        }
        for habit in [
            Habit::TieZero,
            Habit::GlobalArray,
            Habit::CommentedCode,
            Habit::LocalBlock,
            Habit::IntLongLong,
        ] {
            assert!(!shown.has(habit), "{}", habit.as_str());
        }
    }

    #[test]
    fn renaming_and_reformatting_leave_the_habits_unchanged() {
        let renamed = MODEL
            .replace("values", "v")
            .replace("solve", "f")
            .replace("limit", "k")
            .replace("    ", "\t")
            .replace(" = ", "=");
        assert_eq!(of(MODEL), of(&renamed));
    }

    #[test]
    fn a_local_array_and_a_function_are_not_global_arrays() {
        assert!(!of("int f(int x) { int a[10]; return a[x]; }").has(Habit::GlobalArray));
        assert!(of("long long dp[105][105];\nint main() {}").has(Habit::GlobalArray));
    }

    #[test]
    fn habits_are_defined_for_c_and_cpp_only() {
        assert!(habits(Grammar::Python, "print(1)").is_none());
    }

    #[test]
    fn a_profile_scores_model_programs_above_the_field() {
        let model = vec![of(MODEL); FIT_PROGRAMS];
        let field = vec![of(NATIVE); 200];
        let profile = Profile::fit(&model, &field).expect("enough model programs");
        assert!(profile.score(of(MODEL)) > 0.0);
        assert!(profile.score(of(NATIVE)) < 0.0);
        let reasons = profile.reasons(of(MODEL), 3);
        assert_eq!(reasons.len(), 3);
        assert!(reasons[0].2 >= reasons[2].2);
    }

    #[test]
    fn too_few_model_programs_fit_no_profile() {
        let model = vec![of(MODEL); FIT_PROGRAMS - 1];
        assert!(Profile::fit(&model, &[of(NATIVE)]).is_none());
    }

    #[test]
    fn the_flag_line_is_the_score_the_share_reaches() {
        let scores: Vec<f64> = (0..1000).map(f64::from).collect();
        assert_eq!(flag_line(&scores, 0.005), Some(995.0));
        assert_eq!(flag_line(&scores[..100], 0.005), None);
    }

    #[test]
    fn an_assistant_note_is_quoted_and_a_template_placeholder_is_not() {
        let note = read(
            Grammar::Cpp,
            "int main() {\n  // Fixed: the loop now starts at one\n  return 0;\n}\n",
        )
        .unwrap()
        .note;
        assert_eq!(note.as_deref(), Some("Fixed: the loop now starts at one"));
        for placeholder in ["// fill your code here", "/* Your code her */"] {
            let source = format!("int main() {{\n  {placeholder}\n  return 0;\n}}\n");
            assert_eq!(read(Grammar::Cpp, &source).unwrap().note, None);
        }
    }

    #[test]
    fn a_copy_without_its_comments_keeps_the_code_hash() {
        let commented = "// reads the count\nint main() {\n  int n; /* count */\n  return n;\n}\n";
        let bare = "int main(){int n;return n;}";
        let (with, without) = (
            read(Grammar::Cpp, commented).unwrap(),
            read(Grammar::Cpp, bare).unwrap(),
        );
        assert_eq!(with.code_hash, without.code_hash);
        assert_eq!((with.comment_chars, without.comment_chars), (20, 0));
        let changed = read(Grammar::Cpp, "int main(){int m;return m;}").unwrap();
        assert_ne!(changed.code_hash, without.code_hash);
    }

    #[test]
    fn every_habit_has_its_own_name() {
        for habit in Habit::ALL {
            assert_eq!(Habit::parse(habit.as_str()), Some(habit));
        }
    }
}
