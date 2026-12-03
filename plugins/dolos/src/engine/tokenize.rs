//! Source text to a token stream, the way Dolos tokenizes: a pre-order walk of
//! the tree-sitter syntax tree that emits `(`, the node's type, its named
//! children and `)`. Identifiers, literals, formatting and comments do not
//! appear, so renaming variables or reformatting leaves the stream unchanged.
//! Sources in a language without a grammar fall back to a lexical stream of
//! words and punctuation.

use tree_sitter::{Language, Node, Parser};

/// A position in the source, zero-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Point {
    pub row: u32,
    pub column: u32,
}

/// One token: a hash of its text and where it sits in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub hash: u64,
    pub at: Point,
}

/// The grammar a submission is parsed with. Submissions are compared only
/// with others parsed by the same grammar; C and C++ share one, so a C
/// solution copied into C++ is still found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Grammar {
    Cpp,
    Go,
    Java,
    JavaScript,
    Python,
    Rust,
    /// No grammar: words and punctuation.
    Text,
}

impl Grammar {
    /// The grammar for a submission's language id. The ids come from the
    /// language plugins; the common spellings of each language map to its
    /// grammar, and anything else is compared as text.
    pub fn for_language(language: &str) -> Self {
        let lang = language.to_ascii_lowercase();
        let base = lang.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        match base {
            "c" | "cpp" | "c++" | "cxx" | "cc" | "gnu++" | "g++" | "gcc" | "clang" | "clang++" => {
                Self::Cpp
            }
            "go" | "golang" => Self::Go,
            "java" => Self::Java,
            "javascript" | "js" | "node" | "nodejs" => Self::JavaScript,
            "python" | "py" | "pypy" => Self::Python,
            "rust" | "rs" => Self::Rust,
            _ if base.starts_with("cpp") || base.starts_with("c++") || base.starts_with("gnu") => {
                Self::Cpp
            }
            _ if base.starts_with("python") || base.starts_with("pypy") => Self::Python,
            _ => Self::Text,
        }
    }

    /// The name the API reports, stable across releases.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cpp => "cpp",
            Self::Go => "go",
            Self::Java => "java",
            Self::JavaScript => "javascript",
            Self::Python => "python",
            Self::Rust => "rust",
            Self::Text => "text",
        }
    }

    fn language(self) -> Option<Language> {
        Some(match self {
            Self::Cpp => tree_sitter_cpp::LANGUAGE.into(),
            Self::Go => tree_sitter_go::LANGUAGE.into(),
            Self::Java => tree_sitter_java::LANGUAGE.into(),
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::Text => return None,
        })
    }
}

/// FNV-1a: stable across builds and platforms, so stored results compare.
pub fn hash_str(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Where a node's last character sits. A node that ends with its line's
/// newline ends at column 0 of the next row, which holds none of it.
fn last_char(start: Point, end: Point) -> Point {
    if end.column == 0 && end.row > start.row {
        Point {
            row: end.row - 1,
            column: 0,
        }
    } else {
        end
    }
}

/// The token stream of `source` under `grammar`. A source the grammar cannot
/// parse at all is compared as text rather than dropped.
pub fn tokenize(grammar: Grammar, source: &str) -> Vec<Token> {
    let Some(language) = grammar.language() else {
        return tokenize_text(source);
    };
    let mut parser = Parser::new();
    if parser.set_language(&language).is_err() {
        return tokenize_text(source);
    }
    let Some(tree) = parser.parse(source, None) else {
        return tokenize_text(source);
    };
    let open = hash_str("(");
    let close = hash_str(")");
    let mut tokens = Vec::new();
    let mut cursor = tree.walk();
    walk(tree.root_node(), &mut cursor, open, close, &mut tokens);
    tokens
}

fn point(p: tree_sitter::Point) -> Point {
    Point {
        row: u32::try_from(p.row).unwrap_or(u32::MAX),
        column: u32::try_from(p.column).unwrap_or(u32::MAX),
    }
}

fn is_comment(node: Node<'_>) -> bool {
    node.kind().contains("comment")
}

/// Iterative pre-order walk; deep expressions must not exhaust the guest's
/// stack.
fn walk<'t>(
    root: Node<'t>,
    cursor: &mut tree_sitter::TreeCursor<'t>,
    open: u64,
    close: u64,
    out: &mut Vec<Token>,
) {
    enum Step<'t> {
        Enter(Node<'t>),
        Leave(Point),
    }
    let mut stack = vec![Step::Enter(root)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Leave(at) => out.push(Token { hash: close, at }),
            Step::Enter(node) => {
                let start = point(node.start_position());
                out.push(Token {
                    hash: open,
                    at: start,
                });
                out.push(Token {
                    hash: hash_str(node.kind()),
                    at: start,
                });
                stack.push(Step::Leave(last_char(start, point(node.end_position()))));
                let children: Vec<Node<'t>> = node
                    .named_children(cursor)
                    .filter(|child| !is_comment(*child))
                    .collect();
                for child in children.into_iter().rev() {
                    stack.push(Step::Enter(child));
                }
            }
        }
    }
}

/// Words (runs of letters, digits and `_`) and single punctuation characters,
/// with whitespace dropped.
pub fn tokenize_text(source: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    for (row, line) in source.lines().enumerate() {
        let row = u32::try_from(row).unwrap_or(u32::MAX);
        let mut chars = line.char_indices().peekable();
        while let Some((start, c)) = chars.next() {
            if c.is_whitespace() {
                continue;
            }
            let mut end = start + c.len_utf8();
            if c.is_alphanumeric() || c == '_' {
                while let Some(&(i, next)) = chars.peek() {
                    if next.is_alphanumeric() || next == '_' {
                        end = i + next.len_utf8();
                        chars.next();
                    } else {
                        break;
                    }
                }
            }
            tokens.push(Token {
                hash: hash_str(&line[start..end]),
                at: Point {
                    row,
                    column: u32::try_from(start).unwrap_or(u32::MAX),
                },
            });
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hashes(tokens: &[Token]) -> Vec<u64> {
        tokens.iter().map(|t| t.hash).collect()
    }

    #[test]
    fn renaming_and_reformatting_leave_the_ast_stream_unchanged() {
        let a =
            "int main() { int total = 0; for (int i = 0; i < 10; i++) total += i; return total; }";
        let b = "int main()\n{\n    // sum\n    int s = 0;\n    for (int k = 0; k < 99; k++)\n        s += k;\n    return s;\n}\n";
        assert_eq!(
            hashes(&tokenize(Grammar::Cpp, a)),
            hashes(&tokenize(Grammar::Cpp, b))
        );
    }

    #[test]
    fn no_token_sits_past_the_last_line() {
        // Nodes that end with a newline end at column 0 of the next row; a
        // match must not highlight that row.
        for (grammar, source) in [
            (Grammar::Python, "def f(x):\n    return x + 1\n"),
            (
                Grammar::Cpp,
                "#include <cstdio>\nint main() { return 0; }\n",
            ),
        ] {
            let last_row = u32::try_from(source.trim_end().lines().count() - 1).unwrap();
            let tokens = tokenize(grammar, source);
            assert!(
                tokens.iter().all(|t| t.at.row <= last_row),
                "{grammar:?}: {:?}",
                tokens.iter().map(|t| t.at.row).max()
            );
        }
    }

    #[test]
    fn a_different_structure_changes_the_stream() {
        let a = "def f(x):\n    return x + 1\n";
        let b = "def f(x):\n    while x:\n        x -= 1\n    return x\n";
        assert_ne!(
            hashes(&tokenize(Grammar::Python, a)),
            hashes(&tokenize(Grammar::Python, b))
        );
    }

    #[test]
    fn every_grammar_parses() {
        let samples = [
            (Grammar::Cpp, "int main(){return 0;}"),
            (Grammar::Go, "package main\nfunc main() {}\n"),
            (Grammar::Java, "class A { void f() {} }"),
            (Grammar::JavaScript, "const f = (x) => x * 2;"),
            (Grammar::Python, "print(1)\n"),
            (Grammar::Rust, "fn main() { let x = 1; }"),
        ];
        for (grammar, source) in samples {
            assert!(tokenize(grammar, source).len() > 4, "{grammar:?}");
        }
    }

    #[test]
    fn languages_map_to_grammars() {
        assert_eq!(Grammar::for_language("c"), Grammar::Cpp);
        assert_eq!(Grammar::for_language("cpp"), Grammar::Cpp);
        assert_eq!(Grammar::for_language("cpp17"), Grammar::Cpp);
        assert_eq!(Grammar::for_language("python3"), Grammar::Python);
        assert_eq!(Grammar::for_language("java"), Grammar::Java);
        assert_eq!(Grammar::for_language("javascript"), Grammar::JavaScript);
        assert_eq!(Grammar::for_language("go"), Grammar::Go);
        assert_eq!(Grammar::for_language("rust"), Grammar::Rust);
        assert_eq!(Grammar::for_language("kotlin"), Grammar::Text);
        assert_eq!(Grammar::for_language("pascal"), Grammar::Text);
    }

    #[test]
    fn text_tokens_skip_whitespace_and_keep_positions() {
        let tokens = tokenize_text("begin  x:=1;\n  end.");
        assert_eq!(tokens.len(), 8);
        assert_eq!(tokens[0].at, Point { row: 0, column: 0 });
        assert_eq!(tokens[6].at, Point { row: 1, column: 2 });
    }
}
