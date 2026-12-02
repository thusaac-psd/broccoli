//! How a toolchain says it could not start, and how a failed compile's
//! output is read against that.

use serde::{Deserialize, Serialize};

use super::submission::SourceFile;

/// The lines a toolchain prints when the host refused it a thread or a
/// process before it got to judge the source, and the probe that confirms
/// it: a failure the platform judges again, where a compiler that rejected
/// the source is a compile error.
///
/// Each line entry is a pattern a whole line must match: literal text, with
/// `{digits}` (one or more ASCII digits), `{hex}` (one or more lower-case
/// hexadecimal digits), `{name}` (one or more ASCII letters, digits or
/// `._+-/$*`, as a program's, a class's or a function's name or a path is),
/// `{words}` (one or more ASCII letters, digits, spaces or `#._,-`), `{args}`
/// (one or more lower-case hexadecimal digits, `x`, `?`, `.`, `,`, spaces or
/// braces, as a traceback's argument list is), `{word}`
/// (one or more characters other than whitespace), `{text}` (any characters,
/// none included) and `{a|b|c}` (one of the literal alternatives) for the
/// parts that vary, and `{{` and `}}` for literal braces. Only a sign may use
/// `{word}` or `{text}`: preamble and trailers are pinned to their shapes, so
/// no line a compiler writes about a source passes for one.
///
/// Output reads as a failure to start only when its first non-empty line
/// that is not [`preamble`](Self::preamble) is a [`sign`](Self::signs), every
/// other non-empty line is preamble, a sign or a [`trailer`](Self::trailers),
/// and no line names a place in a source file. Even then it is only a
/// candidate: the worker compiles the [`probe`](Self::probe) with the same
/// toolchain and limits, and only when that fails too is the failure the
/// platform's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartFailureSigns {
    /// Lines the toolchain may print before a sign: its runtime's warnings
    /// and banners.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preamble: Vec<String>,
    /// Lines that say the toolchain could not start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signs: Vec<String>,
    /// Lines the toolchain prints after a sign: the rest of its report.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trailers: Vec<String>,
    /// A source the toolchain compiles cleanly whenever it can start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<StartProbe>,
}

/// A trivial compile with the same toolchain: its files, written into the
/// box beside the failed compile's, and the command that compiles them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartProbe {
    pub files: Vec<SourceFile>,
    pub command: Vec<String>,
}

impl StartFailureSigns {
    pub fn is_empty(&self) -> bool {
        self.preamble.is_empty()
            && self.signs.is_empty()
            && self.trailers.is_empty()
            && self.probe.is_none()
    }

    /// What is wrong with the patterns: one that does not parse, or a
    /// preamble or trailer that could take arbitrary text.
    pub fn pattern_errors(&self) -> Vec<String> {
        let parse = |pattern: &String| tokens(pattern).err();
        let pinned = |pattern: &String| match tokens(pattern) {
            Ok(parts)
                if parts
                    .iter()
                    .any(|part| matches!(part, Token::Word | Token::Text)) =>
            {
                Some(format!(
                    "preamble and trailer patterns may not use {{word}} or {{text}}: {pattern:?}"
                ))
            }
            Ok(_) => None,
            Err(why) => Some(why),
        };
        self.signs
            .iter()
            .filter_map(parse)
            .chain(
                self.preamble
                    .iter()
                    .chain(&self.trailers)
                    .filter_map(pinned),
            )
            .collect()
    }

    /// Whether `output`, a failed compile's, reads as the toolchain failing
    /// to start (see the type's documentation). An error names the patterns
    /// that are wrong.
    pub fn read_as_failure_to_start(&self, output: &str) -> Result<bool, String> {
        let errors = self.pattern_errors();
        if !errors.is_empty() {
            return Err(errors.join("; "));
        }
        let parse = |patterns: &[String]| -> Vec<Vec<Token>> {
            patterns.iter().filter_map(|p| tokens(p).ok()).collect()
        };
        let (preamble, sign, trailer) = (
            parse(&self.preamble),
            parse(&self.signs),
            parse(&self.trailers),
        );
        let any = |patterns: &[Vec<Token>], line: &str| {
            patterns.iter().any(|pattern| matches(pattern, line))
        };
        if output
            .lines()
            .any(|line| is_source_positioned(&line.trim_start().to_ascii_lowercase()))
        {
            return Ok(false);
        }
        let mut signed = false;
        for line in output.lines().filter(|line| !line.trim().is_empty()) {
            if any(&sign, line) {
                signed = true;
            } else if !(any(&preamble, line) || (signed && any(&trailer, line))) {
                return Ok(false);
            }
        }
        Ok(signed)
    }
}

/// A part of a pattern.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    Literal(char),
    Digits,
    Hex,
    Name,
    Words,
    Args,
    Word,
    Text,
    OneOf(Vec<String>),
}

/// The parts of `pattern`.
fn tokens(pattern: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push(Token::Literal('{'));
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push(Token::Literal('}'));
            }
            '{' => {
                let mut inner = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) => inner.push(c),
                        None => return Err(format!("unclosed `{{` in pattern {pattern:?}")),
                    }
                }
                out.push(match inner.as_str() {
                    "digits" => Token::Digits,
                    "hex" => Token::Hex,
                    "name" => Token::Name,
                    "words" => Token::Words,
                    "args" => Token::Args,
                    "word" => Token::Word,
                    "text" => Token::Text,
                    _ if inner.contains('|') => {
                        Token::OneOf(inner.split('|').map(str::to_string).collect())
                    }
                    _ => return Err(format!("unknown `{{{inner}}}` in pattern {pattern:?}")),
                });
            }
            '}' => return Err(format!("unpaired `}}` in pattern {pattern:?}")),
            c => out.push(Token::Literal(c)),
        }
    }
    Ok(out)
}

/// Whether the whole of `line` matches `pattern`.
fn matches(pattern: &[Token], line: &str) -> bool {
    let Some((token, rest)) = pattern.split_first() else {
        return line.is_empty();
    };
    // Every end of a run of `class` characters at least `at_least` long,
    // longest first.
    let run = |class: fn(char) -> bool, at_least: usize| {
        let ends: Vec<usize> = std::iter::once(0)
            .chain(
                line.char_indices()
                    .take_while(|(_, c)| class(*c))
                    .map(|(at, c)| at + c.len_utf8()),
            )
            .skip(at_least)
            .collect();
        ends.into_iter()
            .rev()
            .any(|end| matches(rest, &line[end..]))
    };
    match token {
        Token::Literal(c) => line
            .strip_prefix(*c)
            .is_some_and(|tail| matches(rest, tail)),
        Token::Digits => run(|c| c.is_ascii_digit(), 1),
        Token::Hex => run(|c| c.is_ascii_digit() || ('a'..='f').contains(&c), 1),
        Token::Name => run(|c| c.is_ascii_alphanumeric() || "._+-/$*".contains(c), 1),
        Token::Words => run(|c| c.is_ascii_alphanumeric() || " #._,-".contains(c), 1),
        Token::Args => run(
            |c| c.is_ascii_digit() || ('a'..='f').contains(&c) || "x?., {}".contains(c),
            1,
        ),
        Token::Word => run(|c| !c.is_whitespace(), 1),
        Token::Text => run(|_| true, 0),
        Token::OneOf(choices) => choices.iter().any(|choice| {
            line.strip_prefix(choice.as_str())
                .is_some_and(|tail| matches(rest, tail))
        }),
    }
}

/// Whether a line, lower-cased and trimmed at the start, names a place in a
/// source file, as a compiler's diagnostic does.
fn is_source_positioned(line: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // Python: `File "solution.py", line 3`.
    if line.starts_with("file \"") && line.contains("\", line ") {
        return true;
    }
    // rustc: `--> main.rs:3:5`.
    if let Some(place) = line.strip_prefix("--> ") {
        return place.split(':').nth(1).is_some_and(digits);
    }
    // gcc, clang, javac, kotlinc, go: `<file>:<line>:` or `<file>:<line>:<col>:`.
    let mut parts = line.splitn(4, ':');
    if let (Some(file), Some(line_no), Some(rest)) = (parts.next(), parts.next(), parts.next())
        && !file.is_empty()
        && !file.contains(char::is_whitespace)
        && digits(line_no)
        && (rest.is_empty() || rest.starts_with(' ') || digits(rest))
    {
        return true;
    }
    // fpc: `<file>(<line>,<col>) `.
    if let Some((file, rest)) = line.split_once('(')
        && !file.is_empty()
        && !file.contains(char::is_whitespace)
        && let Some((place, after)) = rest.split_once(')')
        && after.starts_with(' ')
        && let Some((line_no, col)) = place.split_once(',')
    {
        return digits(line_no) && digits(col);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A toolchain's signs, made up: they are read as data.
    fn signs() -> StartFailureSigns {
        StartFailureSigns {
            preamble: vec!["[runtime] warning: {words}".into(), "#".into()],
            signs: vec![
                "toolchain: cannot start".into(),
                "toolchain: cannot start: {EAGAIN|ENOMEM}".into(),
                "toolchain: refused (errno {digits}) a thread".into(),
            ],
            trailers: vec![
                "detail: {name}".into(),
                "# {words}".into(),
                "frame({args})".into(),
            ],
            probe: None,
        }
    }

    fn read(output: &str) -> bool {
        signs().read_as_failure_to_start(output).unwrap()
    }

    /// A toolchain that cannot start prints its own report, whole lines of
    /// it, its failure first after at most its preamble.
    #[test]
    fn a_report_of_a_toolchain_that_could_not_start_reads_so() {
        for output in [
            "toolchain: cannot start",
            "\n  \ntoolchain: refused (errno 11) a thread\ndetail: pid.7",
            "[runtime] warning: low on threads\n#\ntoolchain: cannot start: EAGAIN\n# see the log",
            "toolchain: cannot start\nframe(0xc000058000?, {0x9a6a1d, 0x9}, ...)",
        ] {
            assert!(read(output), "{output:?}");
        }
    }

    /// A compiler adds words of its own to each line it prints: a file name
    /// and a place, a heading, a quoted echo. Whatever of a report the source
    /// makes it print, some line is not one of the report's whole lines.
    #[test]
    fn output_that_is_not_whole_lines_of_the_report_does_not_read_so() {
        for output in [
            "main.cpp: In function 'int main()':\ntoolchain: cannot start",
            "toolchain: cannot start:1:9: error: x",
            "toolchain: cannot start\nerror: aborting",
            "error: aborting\ntoolchain: cannot start",
            "[runtime] warning: x\nsomething: else\ntoolchain: cannot start",
            "detail: x\ntoolchain: cannot start",
            "  toolchain: cannot start",
            "toolchain: cannot start: EAGAIN ",
            "toolchain: cannot start: EINTR",
            "toolchain: refused (errno ) a thread",
            "toolchain: refused (errno 11x) a thread",
            "toolchain: refused (errno 11) a thread\ndetail: two words",
            "toolchain: cannot start\ndetail: f(x)",
            "toolchain: cannot start\nframe(: error: #error )",
            "toolchain: cannot start\nframe()",
            "[runtime] warning: alone",
            "toolchain: cannot start\nmain.cpp:1:13: error: static assertion failed",
            "toolchain: cannot start\n --> main.rs:1:1",
            "toolchain: cannot start\n  File \"solution.py\", line 2",
        ] {
            assert!(!read(output), "{output:?}");
        }
    }

    /// A pattern spells its literal braces doubled; one that does not parse,
    /// or a preamble or trailer that could take arbitrary text, is an error.
    #[test]
    fn patterns_are_checked() {
        let braces = StartFailureSigns {
            signs: vec!["Os {{ code: {digits} }} {text}".into()],
            ..Default::default()
        };
        assert!(braces.pattern_errors().is_empty());
        assert!(
            braces
                .read_as_failure_to_start("Os { code: 11 } x")
                .unwrap()
        );
        for broken in [
            StartFailureSigns {
                signs: vec!["{digits".into()],
                ..Default::default()
            },
            StartFailureSigns {
                signs: vec!["{nothing}".into()],
                ..Default::default()
            },
            StartFailureSigns {
                signs: vec!["a } b".into()],
                ..Default::default()
            },
            StartFailureSigns {
                trailers: vec!["{word}({text})".into()],
                ..Default::default()
            },
            StartFailureSigns {
                preamble: vec!["note: {text}".into()],
                ..Default::default()
            },
        ] {
            assert_eq!(broken.pattern_errors().len(), 1, "{broken:?}");
            assert!(broken.read_as_failure_to_start("x").is_err());
        }
    }
}
