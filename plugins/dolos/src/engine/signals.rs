//! Signals that order a contest's teams for an AI-use reading: what a team's
//! submissions leave behind in their comments, their timing and their look.
//! No signal is proof. Each one is weighed by how few teams in the same
//! contest show it, so the result is a reading order and never a verdict.

use std::collections::{HashMap, HashSet};

use super::tokenize::{Grammar, tokenize};

/// A program this small says too little about how it was written.
const SUBSTANTIAL_CHARS: usize = 500;
/// An accepted program this soon after the team's previous submission was not
/// typed in between.
const INSTANT_SECONDS: i64 = 180;
/// A first-try run needs this many problems to stand out.
const RUN_PROBLEMS: usize = 4;
/// Failed attempts that must come before an accepted rewrite.
const REWRITE_FAILURES: usize = 2;
/// An accepted program sharing less of its shape than this with the attempt
/// before it is a rewrite.
const REWRITE_OVERLAP: f64 = 0.3;
/// Comment text an attempt needs before a later copy can be said to have
/// lost it.
const STRIP_CHARS: usize = 200;
/// The share of the comment text a stripped copy keeps at most.
const STRIP_KEEPS: f64 = 0.2;
/// Problems with an AI reference match that make reference breadth.
const REFERENCE_PROBLEMS: usize = 2;
/// Robust deviations from the field that make a program's look an outlier.
const LAYOUT_DEVIATIONS: f64 = 5.0;
const NAME_DEVIATIONS: f64 = 4.0;
/// Programs a team needs before their styles can be said to differ.
const STYLE_PROGRAMS: usize = 3;
/// Tokens in one unit of a program's shape.
const SHAPE_GRAM: usize = 8;

/// The points a style break adds at most: teams of three share one account,
/// and about a fifth of honest teams show one.
const STYLE_BREAK_POINTS: f64 = 1.0;
/// A signal more common than this share of teams is capped like a style
/// break.
const COMMON_SHARE: f64 = 0.05;
/// Each further problem a signal fires on adds this share of its points.
const REPEAT_SHARE: f64 = 0.5;
/// Below this many teams the counts are too coarse to combine into a score.
pub const SCORED_TEAMS: usize = 100;

/// Comments the judge itself puts in a new submission.
const STUB_COMMENTS: [&str; 1] = ["your code here"];

/// Phrasing an assistant uses to narrate an answer or a change to it, in the
/// lower case the comments are compared in.
pub const DEFAULT_PHRASES: [&str; 24] = [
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

/// One kind of signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    AssistantNote,
    CommentStrip,
    RewriteBeforeAccept,
    InstantSolve,
    FirstTryRun,
    ReferenceBreadth,
    NameRarity,
    LayoutOutlier,
    StyleBreak,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::AssistantNote,
        Kind::CommentStrip,
        Kind::RewriteBeforeAccept,
        Kind::InstantSolve,
        Kind::FirstTryRun,
        Kind::ReferenceBreadth,
        Kind::NameRarity,
        Kind::LayoutOutlier,
        Kind::StyleBreak,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::AssistantNote => "assistant_note",
            Kind::CommentStrip => "comment_strip",
            Kind::RewriteBeforeAccept => "rewrite_before_accept",
            Kind::InstantSolve => "instant_solve",
            Kind::FirstTryRun => "first_try_run",
            Kind::ReferenceBreadth => "reference_breadth",
            Kind::NameRarity => "name_rarity",
            Kind::LayoutOutlier => "layout_outlier",
            Kind::StyleBreak => "style_break",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Kind::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    /// Evidence a reviewer can read directly in the code. A team with any of
    /// it sorts above every team without.
    pub fn pinned(self) -> bool {
        matches!(self, Kind::AssistantNote | Kind::CommentStrip)
    }

    /// Signals with one cause share a group, and only the strongest of a
    /// group counts toward a team's score.
    fn group(self) -> u8 {
        match self {
            Kind::AssistantNote => 0,
            Kind::CommentStrip => 1,
            Kind::RewriteBeforeAccept => 2,
            Kind::InstantSolve | Kind::FirstTryRun => 3,
            Kind::ReferenceBreadth => 4,
            Kind::NameRarity | Kind::LayoutOutlier => 5,
            Kind::StyleBreak => 6,
        }
    }
}

/// One comment and the line it starts on, zero-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub line: u32,
    pub text: String,
}

/// Where a program's braces open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Braces {
    /// On the line of the statement they belong to.
    Same,
    /// On a line of their own.
    Own,
    None,
}

/// What a program indents with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Indent {
    Tabs,
    Spaces(u8),
    None,
}

/// What one program looks like apart from what it computes.
#[derive(Debug, Clone, PartialEq)]
pub struct Traits {
    pub comments: Vec<Comment>,
    /// Characters of comment text, whitespace aside.
    pub comment_chars: usize,
    /// Lines holding code.
    pub code_lines: usize,
    /// Characters of code, whitespace and comments aside.
    pub code_chars: usize,
    /// The mean length of the distinct names the program uses.
    pub name_length: f64,
    pub braces: Braces,
    pub indent: Indent,
    /// The code with comments and all whitespace removed.
    pub squashed: String,
}

impl Traits {
    pub fn substantial(&self) -> bool {
        self.code_chars >= SUBSTANTIAL_CHARS
    }

    /// Characters of code per line of code.
    pub fn density(&self) -> f64 {
        if self.code_lines == 0 {
            return 0.0;
        }
        self.code_chars as f64 / self.code_lines as f64
    }
}

/// Splits a source into its code and its comments. Strings and character
/// literals stay in the code, so a comment marker inside one is not a
/// comment.
pub(crate) fn split(grammar: Grammar, source: &str) -> (String, Vec<Comment>) {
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

const KEYWORDS: [&str; 76] = [
    "alignas",
    "auto",
    "bool",
    "break",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "constexpr",
    "continue",
    "def",
    "default",
    "define",
    "delete",
    "do",
    "double",
    "elif",
    "else",
    "endif",
    "enum",
    "except",
    "explicit",
    "extern",
    "false",
    "final",
    "float",
    "fn",
    "for",
    "friend",
    "func",
    "function",
    "if",
    "ifdef",
    "ifndef",
    "impl",
    "import",
    "in",
    "include",
    "inline",
    "int",
    "lambda",
    "let",
    "long",
    "mut",
    "namespace",
    "new",
    "not",
    "nullptr",
    "operator",
    "package",
    "pragma",
    "private",
    "protected",
    "public",
    "pub",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "template",
    "this",
    "throw",
    "true",
    "try",
    "typedef",
    "typename",
    "unsigned",
    "using",
    "var",
    "void",
    "volatile",
    "while",
];

/// The mean length of the distinct words in `code` that are not keywords or
/// numbers.
fn name_length(code: &str) -> f64 {
    let mut names: HashSet<&str> = HashSet::new();
    for word in code.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
        let Some(first) = word.chars().next() else {
            continue;
        };
        if first.is_ascii_digit() || KEYWORDS.contains(&word) {
            continue;
        }
        names.insert(word);
    }
    if names.is_empty() {
        return 0.0;
    }
    names.iter().map(|name| name.chars().count()).sum::<usize>() as f64 / names.len() as f64
}

fn braces(code: &str) -> Braces {
    let (mut own, mut same) = (0usize, 0usize);
    for line in code.lines() {
        let line = line.trim();
        if line == "{" {
            own += 1;
        } else if line.ends_with('{') {
            same += 1;
        }
    }
    match (own, same) {
        (0, 0) => Braces::None,
        _ if own > same => Braces::Own,
        _ => Braces::Same,
    }
}

fn indent(code: &str) -> Indent {
    let (mut tabs, mut spaces) = (0usize, HashMap::<usize, usize>::new());
    for line in code.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('\t') {
            tabs += 1;
            continue;
        }
        let width = line.len() - line.trim_start_matches(' ').len();
        if width > 0 {
            *spaces.entry(width).or_default() += 1;
        }
    }
    let spaced: usize = spaces.values().sum();
    if tabs == 0 && spaced == 0 {
        return Indent::None;
    }
    if tabs >= spaced {
        return Indent::Tabs;
    }
    let unit = spaces.keys().copied().min().unwrap_or(0);
    Indent::Spaces(u8::try_from(unit).unwrap_or(u8::MAX))
}

/// What `source` looks like.
pub fn traits(grammar: Grammar, source: &str) -> Traits {
    let (code, comments) = split(grammar, source);
    let comment_chars = comments
        .iter()
        .map(|comment| comment.text.chars().filter(|c| !c.is_whitespace()).count())
        .sum();
    let squashed: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    Traits {
        comment_chars,
        code_lines: code.lines().filter(|line| !line.trim().is_empty()).count(),
        code_chars: squashed.chars().count(),
        name_length: name_length(&code),
        braces: braces(&code),
        indent: indent(&code),
        comments,
        squashed,
    }
}

/// The first comment of a program that carries one of `phrases`, which are
/// in lower case.
fn assistant_note<'a>(traits: &'a Traits, phrases: &[String]) -> Option<(&'a Comment, String)> {
    traits.comments.iter().find_map(|comment| {
        let text = comment.text.to_lowercase();
        if STUB_COMMENTS.iter().any(|stub| text.trim() == *stub) {
            return None;
        }
        phrases
            .iter()
            .find(|phrase| !phrase.is_empty() && text.contains(phrase.as_str()))
            .map(|phrase| (comment, phrase.clone()))
    })
}

/// The shape of a program: its syntax-tree token stream in overlapping runs.
fn shape(grammar: Grammar, source: &str) -> HashSet<u64> {
    let tokens = tokenize(grammar, source);
    tokens
        .windows(SHAPE_GRAM)
        .map(|run| {
            run.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, token| {
                (hash ^ token.hash).wrapping_mul(0x0000_0100_0000_01b3)
            })
        })
        .collect()
}

/// The share of the smaller shape found in the other.
fn overlap(left: &HashSet<u64>, right: &HashSet<u64>) -> f64 {
    let smaller = left.len().min(right.len());
    if smaller == 0 {
        return 0.0;
    }
    left.intersection(right).count() as f64 / smaller as f64
}

/// One submission of a team.
#[derive(Debug, Clone)]
pub struct Attempt<'a> {
    pub id: i32,
    pub problem: i32,
    /// Seconds on any clock shared by the contest's submissions.
    pub at: i64,
    pub accepted: bool,
    pub grammar: Grammar,
    pub source: &'a str,
}

/// One signal found on a team.
#[derive(Debug, Clone, PartialEq)]
pub struct Fired {
    pub kind: Kind,
    pub problem: Option<i32>,
    /// The submission the signal shows on.
    pub submission: Option<i32>,
    /// The earlier submission it is read against.
    pub against: Option<i32>,
    /// What the reviewer should look at, such as the phrase found.
    pub detail: String,
}

/// The middle of the contest's programs and how far they spread around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spread {
    pub median: f64,
    /// The median distance from the median.
    pub deviation: f64,
}

impl Spread {
    pub fn of(mut values: Vec<f64>) -> Option<Self> {
        if values.is_empty() {
            return None;
        }
        let median = middle(&mut values);
        let mut distances: Vec<f64> = values.iter().map(|v| (v - median).abs()).collect();
        let deviation = middle(&mut distances);
        Some(Self { median, deviation })
    }

    /// How many deviations `value` sits above the median.
    fn above(&self, value: f64) -> f64 {
        if self.deviation <= f64::EPSILON {
            return 0.0;
        }
        (value - self.median) / self.deviation
    }
}

fn middle(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2.0
    }
}

/// What the contest's accepted programs look like, which a team's programs
/// are measured against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Field {
    pub density: Spread,
    pub name_length: Spread,
}

impl Field {
    /// The field of the accepted, substantial programs in `programs`.
    pub fn of<'a>(programs: impl Iterator<Item = &'a Traits>) -> Option<Self> {
        let (mut density, mut names) = (Vec::new(), Vec::new());
        for program in programs.filter(|program| program.substantial()) {
            density.push(program.density());
            names.push(program.name_length);
        }
        Some(Self {
            density: Spread::of(density)?,
            name_length: Spread::of(names)?,
        })
    }
}

/// A team's submissions with what each looks like.
pub struct Team<'a> {
    attempts: Vec<(Attempt<'a>, Traits)>,
}

impl<'a> Team<'a> {
    /// `attempts` in any order; they are read in the order they were made.
    pub fn new(mut attempts: Vec<Attempt<'a>>) -> Self {
        attempts.sort_by_key(|attempt| (attempt.at, attempt.id));
        let attempts = attempts
            .into_iter()
            .map(|attempt| {
                let traits = traits(attempt.grammar, attempt.source);
                (attempt, traits)
            })
            .collect();
        Self { attempts }
    }

    /// The team's last accepted substantial program on each problem.
    pub fn solutions(&self) -> Vec<&(Attempt<'a>, Traits)> {
        let mut last: HashMap<i32, &(Attempt<'a>, Traits)> = HashMap::new();
        for entry in &self.attempts {
            if entry.0.accepted && entry.1.substantial() {
                last.insert(entry.0.problem, entry);
            }
        }
        let mut solutions: Vec<_> = last.into_values().collect();
        solutions.sort_by_key(|entry| (entry.0.at, entry.0.id));
        solutions
    }

    /// Whether the team has anything the signals can be read on.
    pub fn eligible(&self) -> bool {
        !self.solutions().is_empty()
    }

    /// Every signal the team shows. `reference_problems` are the problems
    /// where the team's program matches an AI reference answer.
    pub fn fired(
        &self,
        field: &Field,
        phrases: &[String],
        reference_problems: &[i32],
    ) -> Vec<Fired> {
        let mut fired = Vec::new();
        self.notes(phrases, &mut fired);
        self.strips(&mut fired);
        self.rewrites(&mut fired);
        self.pace(&mut fired);
        self.look(field, &mut fired);
        if reference_problems.len() >= REFERENCE_PROBLEMS {
            fired.push(Fired {
                kind: Kind::ReferenceBreadth,
                problem: None,
                submission: None,
                against: None,
                detail: reference_problems.len().to_string(),
            });
        }
        fired
    }

    fn notes(&self, phrases: &[String], fired: &mut Vec<Fired>) {
        let mut seen = HashSet::new();
        for (attempt, traits) in &self.attempts {
            let Some((comment, phrase)) = assistant_note(traits, phrases) else {
                continue;
            };
            if !seen.insert(attempt.problem) {
                continue;
            }
            fired.push(Fired {
                kind: Kind::AssistantNote,
                problem: Some(attempt.problem),
                submission: Some(attempt.id),
                against: None,
                detail: format!("{}:{}", comment.line + 1, phrase),
            });
        }
    }

    fn strips(&self, fired: &mut Vec<Fired>) {
        let mut seen = HashSet::new();
        for (later_at, (later, after)) in self.attempts.iter().enumerate() {
            if !after.substantial() || seen.contains(&later.problem) {
                continue;
            }
            let stripped = self.attempts[..later_at].iter().find(|(earlier, before)| {
                earlier.problem == later.problem
                    && before.comment_chars >= STRIP_CHARS
                    && after.comment_chars as f64 <= before.comment_chars as f64 * STRIP_KEEPS
                    && before.squashed == after.squashed
            });
            if let Some((earlier, before)) = stripped {
                seen.insert(later.problem);
                fired.push(Fired {
                    kind: Kind::CommentStrip,
                    problem: Some(later.problem),
                    submission: Some(later.id),
                    against: Some(earlier.id),
                    detail: format!("{}>{}", before.comment_chars, after.comment_chars),
                });
            }
        }
    }

    fn rewrites(&self, fired: &mut Vec<Fired>) {
        let mut failed: HashMap<i32, Vec<&Attempt<'a>>> = HashMap::new();
        let mut solved = HashSet::new();
        for (attempt, traits) in &self.attempts {
            if !traits.substantial() || solved.contains(&attempt.problem) {
                continue;
            }
            if !attempt.accepted {
                failed.entry(attempt.problem).or_default().push(attempt);
                continue;
            }
            solved.insert(attempt.problem);
            let before = failed.get(&attempt.problem).map_or(&[][..], Vec::as_slice);
            let Some(last) = before.last() else {
                continue;
            };
            if before.len() < REWRITE_FAILURES {
                continue;
            }
            let shared = overlap(
                &shape(attempt.grammar, attempt.source),
                &shape(last.grammar, last.source),
            );
            if shared < REWRITE_OVERLAP {
                fired.push(Fired {
                    kind: Kind::RewriteBeforeAccept,
                    problem: Some(attempt.problem),
                    submission: Some(attempt.id),
                    against: Some(last.id),
                    detail: format!("{:.0}", shared * 100.0),
                });
            }
        }
    }

    /// Instant solves, and a run of problems accepted at the first try.
    fn pace(&self, fired: &mut Vec<Fired>) {
        let mut tried = HashSet::new();
        let (mut first_try, mut later_try) = (Vec::new(), 0usize);
        let mut solved = HashSet::new();
        for (index, (attempt, traits)) in self.attempts.iter().enumerate() {
            if !traits.substantial() {
                continue;
            }
            let first = tried.insert(attempt.problem);
            if !attempt.accepted || !solved.insert(attempt.problem) {
                continue;
            }
            if !first {
                later_try += 1;
                continue;
            }
            first_try.push(attempt.id);
            let previous = index.checked_sub(1).map(|at| &self.attempts[at].0);
            if let Some(previous) = previous
                && attempt.at - previous.at <= INSTANT_SECONDS
            {
                fired.push(Fired {
                    kind: Kind::InstantSolve,
                    problem: Some(attempt.problem),
                    submission: Some(attempt.id),
                    against: Some(previous.id),
                    detail: (attempt.at - previous.at).to_string(),
                });
            }
        }
        if later_try == 0 && first_try.len() >= RUN_PROBLEMS {
            fired.push(Fired {
                kind: Kind::FirstTryRun,
                problem: None,
                submission: None,
                against: None,
                detail: first_try.len().to_string(),
            });
        }
    }

    /// Programs that look unlike the field, and a team whose own programs
    /// look unlike each other.
    fn look(&self, field: &Field, fired: &mut Vec<Fired>) {
        let solutions = self.solutions();
        for (attempt, traits) in solutions.iter().map(|entry| (&entry.0, &entry.1)) {
            let dense = field.density.above(traits.density());
            if dense >= LAYOUT_DEVIATIONS {
                fired.push(Fired {
                    kind: Kind::LayoutOutlier,
                    problem: Some(attempt.problem),
                    submission: Some(attempt.id),
                    against: None,
                    detail: format!("{:.0}", traits.density()),
                });
            }
            let long = field.name_length.above(traits.name_length);
            if long >= NAME_DEVIATIONS {
                fired.push(Fired {
                    kind: Kind::NameRarity,
                    problem: Some(attempt.problem),
                    submission: Some(attempt.id),
                    against: None,
                    detail: format!("{:.1}", traits.name_length),
                });
            }
        }
        let styles: HashSet<(Braces, Indent)> = solutions
            .iter()
            .map(|entry| (entry.1.braces, entry.1.indent))
            .collect();
        if solutions.len() >= STYLE_PROGRAMS && styles.len() > 1 {
            fired.push(Fired {
                kind: Kind::StyleBreak,
                problem: None,
                submission: None,
                against: None,
                detail: styles.len().to_string(),
            });
        }
    }
}

/// How one kind of signal counts in a contest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Weight {
    /// Teams showing the signal.
    pub teams: usize,
    /// The points one firing adds: the surprise of seeing it, in bits.
    pub points: f64,
}

/// One team's place in the reading order.
#[derive(Debug, Clone, PartialEq)]
pub struct Lead {
    pub team: i32,
    /// Whether the team shows evidence a reviewer can read directly.
    pub pinned: bool,
    /// `None` when the contest has too few teams to score.
    pub score: Option<f64>,
}

/// Each kind's weight among `eligible` teams, from what every team fired.
pub fn weights(teams: &[(i32, Vec<Fired>)], eligible: usize) -> HashMap<Kind, Weight> {
    let mut showing: HashMap<Kind, usize> = HashMap::new();
    for (_, fired) in teams {
        let kinds: HashSet<Kind> = fired.iter().map(|one| one.kind).collect();
        for kind in kinds {
            *showing.entry(kind).or_default() += 1;
        }
    }
    let eligible = eligible.max(1) as f64;
    showing
        .into_iter()
        .map(|(kind, count)| {
            let share = count as f64 / eligible;
            let surprise = -(share.min(1.0)).log2();
            let common = kind == Kind::StyleBreak || share > COMMON_SHARE;
            let points = if common {
                surprise.min(STYLE_BREAK_POINTS)
            } else {
                surprise
            };
            (
                kind,
                Weight {
                    teams: count,
                    points,
                },
            )
        })
        .collect()
}

/// The teams in reading order: those with readable evidence first, then by
/// score, then by team for a stable order. Teams that fired nothing are left
/// out.
pub fn rank(teams: &[(i32, Vec<Fired>)], eligible: usize) -> Vec<Lead> {
    rank_with(&weights(teams, eligible), teams, eligible >= SCORED_TEAMS)
}

/// [`rank`] under weights counted elsewhere, such as on another part of the
/// contest.
pub fn rank_with(
    weights: &HashMap<Kind, Weight>,
    teams: &[(i32, Vec<Fired>)],
    scored: bool,
) -> Vec<Lead> {
    let mut leads: Vec<(Lead, f64)> = teams
        .iter()
        .filter(|(_, fired)| !fired.is_empty())
        .map(|(team, fired)| {
            let mut times: HashMap<Kind, usize> = HashMap::new();
            for one in fired {
                *times.entry(one.kind).or_default() += 1;
            }
            let mut groups: HashMap<u8, f64> = HashMap::new();
            for (kind, count) in times {
                let Some(weight) = weights.get(&kind) else {
                    continue;
                };
                let repeats = (count - 1) as f64 * REPEAT_SHARE;
                let points = weight.points * (1.0 + repeats);
                let best = groups.entry(kind.group()).or_default();
                *best = best.max(points);
            }
            let total: f64 = groups.values().sum();
            let lead = Lead {
                team: *team,
                pinned: fired.iter().any(|one| one.kind.pinned()),
                score: scored.then_some(total),
            };
            (lead, total)
        })
        .collect();
    leads.sort_by(|(left, left_total), (right, right_total)| {
        right
            .pinned
            .cmp(&left.pinned)
            .then(right_total.total_cmp(left_total))
            .then(left.team.cmp(&right.team))
    });
    leads.into_iter().map(|(lead, _)| lead).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phrases() -> Vec<String> {
        DEFAULT_PHRASES.iter().map(|p| (*p).to_owned()).collect()
    }

    /// A program long enough to be substantial, with `body` in its loop.
    fn program(body: &str) -> String {
        let mut source =
            String::from("#include <cstdio>\nint main() {\n    long long total = 0;\n");
        for i in 0..40 {
            source.push_str(&format!("    for (int i = 0; i < {i}; i++) {{ {body} }}\n"));
        }
        source.push_str("    printf(\"%lld\\n\", total);\n    return 0;\n}\n");
        source
    }

    fn attempt(id: i32, problem: i32, at: i64, accepted: bool, source: &str) -> Attempt<'_> {
        Attempt {
            id,
            problem,
            at,
            accepted,
            grammar: Grammar::Cpp,
            source,
        }
    }

    fn field() -> Field {
        Field {
            density: Spread {
                median: 20.0,
                deviation: 4.0,
            },
            name_length: Spread {
                median: 3.0,
                deviation: 0.5,
            },
        }
    }

    fn kinds(fired: &[Fired]) -> Vec<Kind> {
        let mut kinds: Vec<Kind> = fired.iter().map(|one| one.kind).collect();
        kinds.sort();
        kinds.dedup();
        kinds
    }

    #[test]
    fn comments_are_split_from_code_and_strings_are_not() {
        let source = "int a = 1'000; // one\nchar* s = \"// two\"; /* three\nfour */ int b;\n";
        let traits = traits(Grammar::Cpp, source);
        let texts: Vec<&str> = traits.comments.iter().map(|c| c.text.trim()).collect();
        assert_eq!(texts, vec!["one", "three\nfour"]);
        assert_eq!(traits.comments[1].line, 1);
        assert!(traits.squashed.contains("\"//two\""));
        assert_eq!(traits.code_lines, 3);
    }

    #[test]
    fn python_comments_start_at_a_hash() {
        let traits = traits(Grammar::Python, "x = 1 # note\ny = '#' // 2\n");
        assert_eq!(traits.comments.len(), 1);
        assert_eq!(traits.comments[0].text.trim(), "note");
    }

    #[test]
    fn an_assistant_note_is_found_and_the_judges_stub_is_not() {
        let noted = program("total += i; // changed to += so the sum is kept");
        let stub = format!("{}// Your code here\n", program("total += i;"));
        let noted = Team::new(vec![attempt(1, 1, 0, false, &noted)]);
        let stub = Team::new(vec![attempt(2, 1, 0, true, &stub)]);
        let fired = noted.fired(&field(), &phrases(), &[]);
        assert_eq!(kinds(&fired), vec![Kind::AssistantNote]);
        assert_eq!(fired[0].submission, Some(1));
        assert!(stub.fired(&field(), &phrases(), &[]).is_empty());
    }

    #[test]
    fn the_same_code_resubmitted_without_its_comments_is_a_comment_strip() {
        let mut commented = String::new();
        for line in program("total += i;").lines() {
            commented.push_str(line);
            commented.push_str(" // adds this step of the loop to the running sum\n");
        }
        let bare = program("total += i;");
        let team = Team::new(vec![
            attempt(1, 1, 0, true, &commented),
            attempt(2, 1, 36, true, &bare),
        ]);
        let fired = team.fired(&field(), &[], &[]);
        assert_eq!(kinds(&fired), vec![Kind::CommentStrip]);
        assert_eq!((fired[0].submission, fired[0].against), (Some(2), Some(1)));

        let other = program("total -= i;");
        let changed = Team::new(vec![
            attempt(1, 1, 0, true, &commented),
            attempt(2, 1, 36, true, &other),
        ]);
        assert!(changed.fired(&field(), &[], &[]).is_empty());
    }

    #[test]
    fn an_accepted_rewrite_after_failures_fires_and_a_fix_does_not() {
        let first = program("total += i;");
        let fix = program("total += i + 1;");
        let mut rewrite = String::from("#include <vector>\nstruct Tree { std::vector<int> v;\n");
        for i in 0..40 {
            rewrite.push_str(&format!(
                "  int get{i}(int at) const {{ return at < 0 ? 0 : v[at] ^ {i}; }}\n"
            ));
        }
        rewrite.push_str("};\nint main() { Tree t; return t.get1(0); }\n");

        let fixed = Team::new(vec![
            attempt(1, 1, 0, false, &first),
            attempt(2, 1, 600, false, &first),
            attempt(3, 1, 1200, true, &fix),
        ]);
        assert!(fixed.fired(&field(), &[], &[]).is_empty());

        let rewritten = Team::new(vec![
            attempt(1, 1, 0, false, &first),
            attempt(2, 1, 600, false, &fix),
            attempt(3, 1, 1200, true, &rewrite),
        ]);
        let wide = Field {
            density: Spread {
                median: 60.0,
                deviation: 40.0,
            },
            ..field()
        };
        let fired = rewritten.fired(&wide, &[], &[]);
        assert_eq!(kinds(&fired), vec![Kind::RewriteBeforeAccept]);
        assert_eq!(fired[0].against, Some(2));
    }

    #[test]
    fn a_long_program_accepted_right_after_another_submission_is_an_instant_solve() {
        let one = program("total += i;");
        let two = program("total ^= i;");
        let quick = Team::new(vec![
            attempt(1, 1, 0, true, &one),
            attempt(2, 2, 60, true, &two),
        ]);
        let fired = quick.fired(&field(), &[], &[]);
        assert_eq!(kinds(&fired), vec![Kind::InstantSolve]);
        assert_eq!(fired[0].problem, Some(2));

        let slow = Team::new(vec![
            attempt(1, 1, 0, true, &one),
            attempt(2, 2, 1800, true, &two),
        ]);
        assert!(slow.fired(&field(), &[], &[]).is_empty());
    }

    #[test]
    fn a_first_try_run_needs_every_solved_problem_accepted_at_once() {
        let sources: Vec<String> = (0..5).map(|i| program(&format!("total += {i};"))).collect();
        let run: Vec<Attempt<'_>> = sources
            .iter()
            .take(4)
            .enumerate()
            .map(|(i, source)| attempt(i as i32, i as i32, i as i64 * 3600, true, source))
            .collect();
        let team = Team::new(run.clone());
        assert_eq!(
            kinds(&team.fired(&field(), &[], &[])),
            vec![Kind::FirstTryRun]
        );

        let mut broken = run;
        broken.push(attempt(10, 9, 20_000, false, &sources[4]));
        broken.push(attempt(11, 9, 24_000, true, &sources[4]));
        let team = Team::new(broken);
        assert!(team.fired(&field(), &[], &[]).is_empty());
    }

    #[test]
    fn a_minified_program_is_a_layout_outlier() {
        let minified: String = program("total += i;").replace('\n', " ");
        let team = Team::new(vec![attempt(1, 1, 0, true, &minified)]);
        assert_eq!(
            kinds(&team.fired(&field(), &[], &[])),
            vec![Kind::LayoutOutlier]
        );
    }

    #[test]
    fn long_names_are_a_name_outlier() {
        let wordy = program("accumulatedRunningTotalOfAllIterations += currentLoopIndexValue;")
            .replace("total", "accumulatedRunningTotalOfAllIterations")
            .replace(" i ", " currentLoopIndexValue ")
            .replace("int i", "int currentLoopIndexValue")
            .replace("i++", "currentLoopIndexValue++");
        let team = Team::new(vec![attempt(1, 1, 0, true, &wordy)]);
        let field = Field {
            density: Spread {
                median: 60.0,
                deviation: 40.0,
            },
            ..field()
        };
        assert_eq!(kinds(&team.fired(&field, &[], &[])), vec![Kind::NameRarity]);
    }

    #[test]
    fn programs_in_different_styles_are_a_style_break() {
        let same = program("total += i;");
        let own = same
            .replace("int main() {", "int main()\n{")
            .replace("    ", "\t");
        let own = own.replace("{ total", "\n\t{\n total");
        let team = Team::new(vec![
            attempt(1, 1, 0, true, &same),
            attempt(2, 2, 4000, true, &same),
            attempt(3, 3, 8000, true, &own),
        ]);
        let fired = team.fired(&field(), &[], &[]);
        assert!(kinds(&fired).contains(&Kind::StyleBreak));
    }

    #[test]
    fn reference_breadth_needs_two_problems() {
        let source = program("total += i;");
        let team = Team::new(vec![attempt(1, 1, 0, true, &source)]);
        assert!(team.fired(&field(), &[], &[1]).is_empty());
        let fired = team.fired(&field(), &[], &[1, 2]);
        assert_eq!(kinds(&fired), vec![Kind::ReferenceBreadth]);
    }

    fn one(kind: Kind, problem: i32) -> Fired {
        Fired {
            kind,
            problem: Some(problem),
            submission: None,
            against: None,
            detail: String::new(),
        }
    }

    #[test]
    fn rarer_signals_weigh_more_and_a_style_break_is_capped() {
        let mut teams: Vec<(i32, Vec<Fired>)> = (0..40)
            .map(|team| (team, vec![one(Kind::StyleBreak, 1)]))
            .collect();
        teams[0].1.push(one(Kind::RewriteBeforeAccept, 1));
        teams[1].1.push(one(Kind::InstantSolve, 1));
        teams[2].1.push(one(Kind::InstantSolve, 1));
        let weights = weights(&teams, 200);
        assert!(weights[&Kind::RewriteBeforeAccept].points > weights[&Kind::InstantSolve].points);
        assert_eq!(weights[&Kind::StyleBreak].teams, 40);
        assert!((weights[&Kind::StyleBreak].points - STYLE_BREAK_POINTS).abs() < 1e-9);
    }

    #[test]
    fn a_signal_most_teams_show_is_capped() {
        let teams: Vec<(i32, Vec<Fired>)> = (0..30)
            .map(|team| (team, vec![one(Kind::InstantSolve, 1)]))
            .collect();
        let weights = weights(&teams, 200);
        assert!(weights[&Kind::InstantSolve].points <= STYLE_BREAK_POINTS);
    }

    #[test]
    fn readable_evidence_sorts_first_and_one_cause_counts_once() {
        let teams = vec![
            (1, vec![one(Kind::AssistantNote, 1)]),
            (
                2,
                vec![
                    one(Kind::RewriteBeforeAccept, 1),
                    one(Kind::InstantSolve, 2),
                    one(Kind::LayoutOutlier, 3),
                ],
            ),
            (
                3,
                vec![one(Kind::NameRarity, 1), one(Kind::LayoutOutlier, 1)],
            ),
            (4, vec![one(Kind::LayoutOutlier, 1)]),
            (5, vec![]),
        ];
        let leads = rank(&teams, 200);
        let order: Vec<i32> = leads.iter().map(|lead| lead.team).collect();
        assert_eq!(order[0], 1);
        assert_eq!(order[1], 2);
        assert!(!order.contains(&5));
        let score = |team: i32| leads.iter().find(|l| l.team == team).and_then(|l| l.score);
        let name = -(1.0f64 / 200.0).log2();
        assert!((score(3).unwrap() - name).abs() < 1e-9);
        assert!(score(3).unwrap() > score(4).unwrap());
    }

    #[test]
    fn a_repeat_on_another_problem_adds_half() {
        let teams = vec![
            (
                1,
                vec![one(Kind::LayoutOutlier, 1), one(Kind::LayoutOutlier, 2)],
            ),
            (2, vec![one(Kind::LayoutOutlier, 1)]),
        ];
        let leads = rank(&teams, 200);
        let (twice, once) = (leads[0].score.unwrap(), leads[1].score.unwrap());
        assert!((twice - once * 1.5).abs() < 1e-9);
    }

    #[test]
    fn a_small_contest_is_ordered_without_a_score() {
        let teams = vec![(1, vec![one(Kind::LayoutOutlier, 1)])];
        assert_eq!(rank(&teams, 14)[0].score, None);
    }
}
