//! A C and C++ tokenizer just precise enough to find directives and
//! attributes: it skips comments and literals, joins spliced lines and tells
//! which tokens start a line.
//!
//! How a source splits into tokens depends on the language mode the compiler
//! runs in (raw strings exist only in C++11 and later, and in GNU C; digit
//! separators only in C++14 and later and C23), which the guard does not know.
//! So the scanner lexes a source once under every combination of
//! [`Dialect`]s and reports what any of them finds.

/// The language features that change where a token ends.
#[derive(Clone, Copy, Debug)]
pub struct Dialect {
    /// `R"delim(...)delim"` is one string literal, newlines included.
    pub raw_strings: bool,
    /// `1'000` is one number rather than `1` and a character literal.
    pub digit_separators: bool,
}

impl Dialect {
    /// Every dialect the scanner lexes a source in.
    pub const ALL: [Dialect; 4] = [
        Dialect {
            raw_strings: true,
            digit_separators: true,
        },
        Dialect {
            raw_strings: true,
            digit_separators: false,
        },
        Dialect {
            raw_strings: false,
            digit_separators: true,
        },
        Dialect {
            raw_strings: false,
            digit_separators: false,
        },
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ident,
    Number,
    /// A string literal; [`Token::text`] is the whole literal with its quotes.
    Str,
    Char,
    /// `#`, or its spellings `%:` and `??=`.
    Hash,
    Punct,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: Kind,
    /// The token's spelling, with `[` and `]` for the digraphs `<:` and `:>`.
    pub text: String,
    /// The 1-based physical line the token starts on.
    pub line: usize,
    /// Whether the token is the first one on its logical line, the place a
    /// directive's `#` stands.
    pub bol: bool,
    /// Where the token starts and ends in the spliced source.
    pub start: usize,
    pub end: usize,
}

/// The source with its line splices (a backslash, optional blanks, a newline)
/// removed, as the compiler sees it before tokenizing.
pub struct Spliced {
    pub chars: Vec<char>,
    /// The 1-based physical line of each char in `chars`.
    lines: Vec<usize>,
}

impl Spliced {
    pub fn new(source: &str) -> Self {
        let raw: Vec<char> = source.chars().collect();
        let mut chars = Vec::with_capacity(raw.len());
        let mut lines = Vec::with_capacity(raw.len());
        let mut line = 1;
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == '\\' {
                let mut j = i + 1;
                while j < raw.len() && (raw[j] == ' ' || raw[j] == '\t') {
                    j += 1;
                }
                if j < raw.len() && raw[j] == '\r' && raw.get(j + 1) == Some(&'\n') {
                    j += 1;
                }
                if j < raw.len() && raw[j] == '\n' {
                    line += 1;
                    i = j + 1;
                    continue;
                }
            }
            chars.push(raw[i]);
            lines.push(line);
            if raw[i] == '\n' {
                line += 1;
            }
            i += 1;
        }
        Self { chars, lines }
    }

    /// The text between two positions, on one line.
    pub fn text(&self, start: usize, end: usize) -> String {
        self.chars[start..end.min(self.chars.len())]
            .iter()
            .map(|&c| if c == '\n' || c == '\r' { ' ' } else { c })
            .collect()
    }
}

/// The tokens of `source` in `dialect`.
pub fn tokenize(source: &Spliced, dialect: Dialect) -> Vec<Token> {
    let s = &source.chars;
    let at = |i: usize| s.get(i).copied().unwrap_or('\0');
    let mut tokens = Vec::new();
    let mut bol = true;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == '\n' {
            bol = true;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && at(i + 1) == '/' {
            while i < s.len() && s[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && at(i + 1) == '*' {
            // A comment is one space: a line it spans does not start a new
            // logical line, so a directive continues past it.
            i += 2;
            while i < s.len() && !(s[i] == '*' && at(i + 1) == '/') {
                i += 1;
            }
            i = (i + 2).min(s.len());
            continue;
        }

        let start = i;
        let (kind, end) = if is_ident_start(c) {
            let mut j = i;
            while j < s.len() && is_ident_continue(s[j]) {
                j += 1;
            }
            let ident: String = s[i..j].iter().collect();
            if at(j) == '"' && dialect.raw_strings && RAW_PREFIXES.contains(&ident.as_str()) {
                (Kind::Str, raw_string_end(s, j))
            } else if at(j) == '"' && STRING_PREFIXES.contains(&ident.as_str()) {
                (Kind::Str, quoted_end(s, j, '"'))
            } else if at(j) == '\'' && STRING_PREFIXES.contains(&ident.as_str()) {
                (Kind::Char, quoted_end(s, j, '\''))
            } else {
                (Kind::Ident, j)
            }
        } else if c.is_ascii_digit() || (c == '.' && at(i + 1).is_ascii_digit()) {
            let mut j = i + 1;
            loop {
                let d = at(j);
                let exponent = matches!(d, 'e' | 'E' | 'p' | 'P') && matches!(at(j + 1), '+' | '-');
                let separator = d == '\''
                    && dialect.digit_separators
                    && (at(j + 1).is_ascii_alphanumeric() || at(j + 1) == '_');
                if exponent || separator {
                    j += 2;
                } else if d.is_ascii_alphanumeric() || d == '_' || d == '.' {
                    j += 1;
                } else {
                    break;
                }
            }
            (Kind::Number, j)
        } else if c == '"' {
            (Kind::Str, quoted_end(s, i, '"'))
        } else if c == '\'' {
            (Kind::Char, quoted_end(s, i, '\''))
        } else if c == '#' && at(i + 1) != '#' {
            (Kind::Hash, i + 1)
        } else if c == '%' && at(i + 1) == ':' && !(at(i + 2) == '%' && at(i + 3) == ':') {
            (Kind::Hash, i + 2)
        } else if c == '?' && at(i + 1) == '?' && at(i + 2) == '=' {
            (Kind::Hash, i + 3)
        } else {
            let two: String = [c, at(i + 1)].iter().collect();
            let len = match two.as_str() {
                // C++11: `<::` not followed by `:` or `>` is `<` then `::`.
                "<:" if at(i + 2) == ':' && !matches!(at(i + 3), ':' | '>') => 1,
                "##" | "::" | "<:" | ":>" | "%:" | "->" | "<<" | ">>" | "&&" | "||" => 2,
                _ => 1,
            };
            (Kind::Punct, i + len)
        };

        let mut text: String = s[start..end.min(s.len())].iter().collect();
        if kind == Kind::Punct {
            text = match text.as_str() {
                "<:" => "[".to_string(),
                ":>" => "]".to_string(),
                _ => text,
            };
        }
        tokens.push(Token {
            kind,
            text,
            line: source.lines.get(start).copied().unwrap_or(1),
            bol,
            start,
            end: end.min(s.len()),
        });
        bol = false;
        i = end.max(i + 1);
    }
    tokens
}

const STRING_PREFIXES: &[&str] = &["L", "u", "U", "u8"];
const RAW_PREFIXES: &[&str] = &["R", "LR", "uR", "UR", "u8R"];

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$' || !c.is_ascii()
}

fn is_ident_continue(c: char) -> bool {
    is_ident_start(c) || c.is_ascii_digit()
}

/// Where a quoted literal opening at `open` ends: after its closing quote, or
/// at the end of the line when it has none.
fn quoted_end(s: &[char], open: usize, quote: char) -> usize {
    let mut j = open + 1;
    while j < s.len() && s[j] != '\n' {
        if s[j] == '\\' {
            j += 2;
            continue;
        }
        if s[j] == quote {
            return j + 1;
        }
        j += 1;
    }
    j.min(s.len())
}

/// Where the raw string whose `"` is at `quote` ends: after `)delim"`. A
/// malformed delimiter makes the literal end at the end of its line.
fn raw_string_end(s: &[char], quote: usize) -> usize {
    let mut j = quote + 1;
    let mut delim = Vec::new();
    while j < s.len() && s[j] != '(' {
        if s[j] == ')' || s[j] == '\\' || s[j].is_whitespace() || delim.len() > 16 {
            return quoted_end(s, quote, '"');
        }
        delim.push(s[j]);
        j += 1;
    }
    j += 1;
    while j < s.len() {
        if s[j] == ')' && s[j + 1..].starts_with(&delim) && s.get(j + 1 + delim.len()) == Some(&'"')
        {
            return j + delim.len() + 2;
        }
        j += 1;
    }
    s.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex(source: &str, dialect: Dialect) -> Vec<(Kind, String, usize, bool)> {
        tokenize(&Spliced::new(source), dialect)
            .into_iter()
            .map(|t| (t.kind, t.text, t.line, t.bol))
            .collect()
    }

    const CPP: Dialect = Dialect::ALL[0];
    const C: Dialect = Dialect::ALL[3];

    #[test]
    fn a_hash_after_a_spliced_line_does_not_start_a_line() {
        let tokens = lex("int x; \\\n#pragma a\n#b\n", CPP);
        let hashes: Vec<_> = tokens.iter().filter(|t| t.0 == Kind::Hash).collect();
        assert!(!hashes[0].3);
        assert_eq!(hashes[1].2, 3);
        assert!(hashes[1].3);
    }

    #[test]
    fn comments_and_literals_hide_hashes() {
        let tokens = lex("// #pragma a\n/* \n#pragma b */ \"#pragma c\" '#'\n", CPP);
        assert!(tokens.iter().all(|t| t.0 != Kind::Hash), "{tokens:?}");
    }

    #[test]
    fn a_hash_after_a_comment_opening_a_line_starts_it() {
        let tokens = lex("/* a\n b */ #pragma x\n", CPP);
        assert_eq!(tokens[0].0, Kind::Hash);
        assert!(tokens[0].3);
        assert_eq!(tokens[0].2, 2);
    }

    #[test]
    fn digraph_and_trigraph_spellings_are_hashes_and_brackets() {
        let tokens = lex("%:pragma a\n??=pragma b\n<:<:x:>:>\n", CPP);
        assert_eq!(tokens[0].0, Kind::Hash);
        assert_eq!(tokens[3].0, Kind::Hash);
        let brackets: String = tokens[6..].iter().map(|t| t.1.as_str()).collect();
        assert_eq!(brackets, "[[x]]");
    }

    #[test]
    fn raw_strings_span_lines_only_where_the_dialect_has_them() {
        let source = "auto s = R\"x(\n#pragma a\n)x\";\n";
        assert!(lex(source, CPP).iter().all(|t| t.0 != Kind::Hash));
        assert!(lex(source, C).iter().any(|t| t.0 == Kind::Hash && t.3));
    }

    #[test]
    fn digit_separators_only_where_the_dialect_has_them() {
        let tokens = lex("int x = 1'000; y\n", CPP);
        assert!(tokens.iter().any(|t| t.1 == "1'000"));
        let tokens = lex("int x = 1'000; y\n", C);
        assert!(tokens.iter().any(|t| t.0 == Kind::Char));
    }
}
