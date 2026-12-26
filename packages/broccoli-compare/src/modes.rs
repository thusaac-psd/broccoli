//! Comparison modes for `broccoli-compare`.
//!
//! Each mode reads a solution's output and an expected answer and returns a
//! [`Verdict`]. The verdict maps to the process exit code in `main`.
//!
//! The `output` side is borrowed as `&mut impl Read` (rather than taken by
//! value) so that `main` retains ownership of the underlying stdin reader and
//! can keep draining it to EOF after the verdict is decided, so a still-running
//! solution is never killed by SIGPIPE. The `answer` side is a file and
//! is taken by value; it does not need draining.

use std::io::Read;

/// The result of a comparison. The numeric values are the process exit codes
/// defined by the CLI contract: 0 = Accepted, 1 = WrongAnswer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Accepted,
    WrongAnswer,
}

impl Verdict {
    /// The process exit code for this verdict.
    pub fn exit_code(self) -> i32 {
        match self {
            Verdict::Accepted => 0,
            Verdict::WrongAnswer => 1,
        }
    }

    /// A short human-readable message for stderr.
    pub fn message(self) -> &'static str {
        match self {
            Verdict::Accepted => "Accepted",
            Verdict::WrongAnswer => "Wrong Answer",
        }
    }
}

/// Strict byte-for-byte comparison of `output` against `answer`.
///
/// There is **no** trailing-whitespace or trailing-newline normalization: the
/// two streams must contain the identical sequence of
/// bytes and end at the same position. A trailing newline (or any other byte)
/// present in one stream but not the other is a [`Verdict::WrongAnswer`].
///
/// Both readers are consumed in fixed-size chunks so ~10 MB inputs do not need
/// to be buffered in full. `output` is borrowed so the caller keeps the reader
/// (and can drain any unread bytes after this returns early).
pub fn compare_exact<O: Read, A: Read>(output: &mut O, mut answer: A) -> std::io::Result<Verdict> {
    const CHUNK: usize = 64 * 1024;
    let mut out_buf = vec![0u8; CHUNK];
    let mut ans_buf = vec![0u8; CHUNK];

    // Carry-over slices: leftover, still-unmatched bytes from a previous read
    // of each side (one side may yield a longer chunk than the other).
    let mut out_lo = 0usize;
    let mut out_hi = 0usize;
    let mut ans_lo = 0usize;
    let mut ans_hi = 0usize;

    let mut out_done = false;
    let mut ans_done = false;

    loop {
        if out_lo == out_hi && !out_done {
            out_lo = 0;
            out_hi = read_some(output, &mut out_buf)?;
            if out_hi == 0 {
                out_done = true;
            }
        }
        if ans_lo == ans_hi && !ans_done {
            ans_lo = 0;
            ans_hi = read_some(&mut answer, &mut ans_buf)?;
            if ans_hi == 0 {
                ans_done = true;
            }
        }

        let out_avail = out_hi - out_lo;
        let ans_avail = ans_hi - ans_lo;
        let n = out_avail.min(ans_avail);

        if out_buf[out_lo..out_lo + n] != ans_buf[ans_lo..ans_lo + n] {
            return Ok(Verdict::WrongAnswer);
        }
        out_lo += n;
        ans_lo += n;

        let out_empty = out_lo == out_hi && out_done;
        let ans_empty = ans_lo == ans_hi && ans_done;

        // Both streams exhausted simultaneously -> identical content -> AC.
        if out_empty && ans_empty {
            return Ok(Verdict::Accepted);
        }
        // One stream exhausted while the other still has unmatched bytes -> WA.
        if (out_empty && ans_lo < ans_hi) || (ans_empty && out_lo < out_hi) {
            return Ok(Verdict::WrongAnswer);
        }
    }
}

/// Read into `buf`, retrying on a zero-length non-EOF read so that a single
/// short read does not look like EOF. Returns the number of bytes read; 0 means
/// genuine EOF.
fn read_some<R: Read>(reader: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    loop {
        match reader.read(buf) {
            Ok(n) => return Ok(n),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
}

// ---------------------------------------------------------------------------
// Streaming unit source
// ---------------------------------------------------------------------------

/// One unit of a stream: a decoded `char`, or a byte that is not part of any
/// UTF-8 code point. Test data and output may be binary; such bytes are
/// compared as they are, never decoded or refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Char(char),
    Byte(u8),
}

impl Unit {
    fn is_whitespace(self) -> bool {
        matches!(self, Unit::Char(c) if c.is_whitespace())
    }

    fn push_to(self, bytes: &mut Vec<u8>) {
        match self {
            Unit::Char(c) => {
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
            Unit::Byte(b) => bytes.push(b),
        }
    }
}

/// Pulls [`Unit`]s out of a byte `Read` one at a time, buffering only the few
/// bytes needed to complete a multi-byte code point. A byte sequence that is
/// not UTF-8 (including one cut off at the end of the stream) yields its
/// bytes as [`Unit::Byte`]. A byte order mark that opens the stream is not
/// content (an editor on Windows writes one at the start of a saved answer
/// file), so it is skipped: U+FEFF is not whitespace, and kept it would glue
/// itself to the first token and fail every submission.
struct UnitStream<R: Read> {
    reader: R,
    /// Whether the first unit has been yielded (or skipped as a BOM).
    started: bool,
    /// Bytes read but not yet decoded.
    pending: Vec<u8>,
    /// Decoded-but-not-yet-yielded units.
    units: std::collections::VecDeque<Unit>,
    eof: bool,
}

impl<R: Read> UnitStream<R> {
    fn new(reader: R) -> Self {
        Self {
            reader,
            started: false,
            pending: Vec::new(),
            units: std::collections::VecDeque::new(),
            eof: false,
        }
    }

    fn next_unit(&mut self) -> std::io::Result<Option<Unit>> {
        loop {
            if let Some(unit) = self.units.pop_front() {
                if !std::mem::replace(&mut self.started, true) && unit == Unit::Char('\u{FEFF}') {
                    continue;
                }
                return Ok(Some(unit));
            }
            if self.eof {
                if self.pending.is_empty() {
                    return Ok(None);
                }
                // A code point cut off by the end of the stream: its bytes.
                self.units.extend(self.pending.drain(..).map(Unit::Byte));
                continue;
            }
            self.fill()?;
        }
    }

    fn fill(&mut self) -> std::io::Result<()> {
        const CHUNK: usize = 64 * 1024;
        let mut buf = [0u8; CHUNK];
        let n = read_some(&mut self.reader, &mut buf)?;
        if n == 0 {
            self.eof = true;
        } else {
            self.pending.extend_from_slice(&buf[..n]);
        }
        let mut consumed = 0;
        loop {
            match std::str::from_utf8(&self.pending[consumed..]) {
                Ok(valid) => {
                    self.units.extend(valid.chars().map(Unit::Char));
                    consumed = self.pending.len();
                    break;
                }
                Err(e) => {
                    let valid_up_to = consumed + e.valid_up_to();
                    let valid = std::str::from_utf8(&self.pending[consumed..valid_up_to])
                        .expect("from_utf8 reported this prefix valid");
                    self.units.extend(valid.chars().map(Unit::Char));
                    match e.error_len() {
                        Some(len) => {
                            self.units.extend(
                                self.pending[valid_up_to..valid_up_to + len]
                                    .iter()
                                    .copied()
                                    .map(Unit::Byte),
                            );
                            consumed = valid_up_to + len;
                        }
                        // The rest may be the start of a code point whose
                        // bytes have not arrived yet.
                        None => {
                            consumed = valid_up_to;
                            break;
                        }
                    }
                }
            }
        }
        self.pending.drain(..consumed);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Token comparison (tokens / tokens-case-insensitive / tokens-float)
// ---------------------------------------------------------------------------

/// How two tokens at the same position are considered equal.
#[derive(Debug, Clone, Copy)]
pub enum TokenMode {
    /// Byte-for-byte token equality.
    Exact,
    /// Unicode-case-folded equality (`str::to_lowercase`) of text tokens;
    /// a token that is not UTF-8 compares byte for byte.
    CaseInsensitive,
    /// Numeric tokens compare within tolerance; anything else compares byte
    /// for byte.
    Float { abs_tol: f64, rel_tol: f64 },
}

/// Splits a [`UnitStream`] into whitespace-delimited tokens, as bytes. A
/// "token" is a maximal run of units that are not whitespace; whitespace is
/// anything Rust's `char::is_whitespace` (Unicode) reports, matching
/// `str::split_whitespace` on text. Leading, trailing, and repeated whitespace
/// produce no empty tokens.
struct TokenStream<R: Read> {
    units: UnitStream<R>,
    partial: Vec<u8>,
}

/// A token or a line of a stream, read by a caller that names the longest one
/// it can use. Reading stops at the first byte past that, so a program that
/// prints one endless token costs the comparison no more memory than the
/// answer it is compared with.
#[derive(Debug, PartialEq, Eq)]
enum Piece {
    Whole(Vec<u8>),
    TooLong,
}

impl<R: Read> TokenStream<R> {
    fn new(reader: R) -> Self {
        Self {
            units: UnitStream::new(reader),
            partial: Vec::new(),
        }
    }

    /// The next token, [`Piece::TooLong`] when it is longer than `limit`
    /// bytes. A stream is not read on after a token that is.
    fn next_token(&mut self, limit: usize) -> std::io::Result<Option<Piece>> {
        while let Some(unit) = self.units.next_unit()? {
            if unit.is_whitespace() {
                if !self.partial.is_empty() {
                    return Ok(Some(Piece::Whole(std::mem::take(&mut self.partial))));
                }
            } else {
                unit.push_to(&mut self.partial);
                if self.partial.len() > limit {
                    return Ok(Some(Piece::TooLong));
                }
            }
        }
        if self.partial.is_empty() {
            Ok(None)
        } else {
            Ok(Some(Piece::Whole(std::mem::take(&mut self.partial))))
        }
    }
}

/// The longest numeric token `tokens-float` reads. A number has no longest
/// spelling (`1.000...`), and no solution writes one this long.
const MAX_NUMBER_BYTES: usize = 1024 * 1024;

/// How many times longer than its lower case a text can be, in bytes: U+212A,
/// the Kelvin sign, takes three and its lower case `k` one.
const MAX_LOWERCASE_SHRINK: usize = 3;

/// The length past which no token matches `expected`.
fn longest_match(expected: &[u8], mode: &TokenMode) -> usize {
    let text = std::str::from_utf8(expected).ok();
    match (mode, text) {
        (TokenMode::CaseInsensitive, Some(text)) => {
            text.to_lowercase().len() * MAX_LOWERCASE_SHRINK
        }
        (TokenMode::Float { .. }, Some(text)) if text.parse::<f64>().is_ok() => {
            expected.len().max(MAX_NUMBER_BYTES)
        }
        _ => expected.len(),
    }
}

fn tokens_match(expected: &[u8], actual: &[u8], mode: &TokenMode) -> bool {
    let text = || {
        Some((
            std::str::from_utf8(expected).ok()?,
            std::str::from_utf8(actual).ok()?,
        ))
    };
    match mode {
        TokenMode::Exact => expected == actual,
        TokenMode::CaseInsensitive => match text() {
            Some((e, a)) => e.to_lowercase() == a.to_lowercase(),
            None => expected == actual,
        },
        TokenMode::Float { abs_tol, rel_tol } => {
            let numbers =
                text().and_then(|(e, a)| Some((e.parse::<f64>().ok()?, a.parse::<f64>().ok()?)));
            match numbers {
                Some((exp_f, act_f)) => {
                    if !exp_f.is_finite() || !act_f.is_finite() {
                        // Both must be the same non-finite value (NaN==NaN, or
                        // equal infinities).
                        (exp_f.is_nan() && act_f.is_nan()) || exp_f == act_f
                    } else {
                        let diff = (exp_f - act_f).abs();
                        let tolerance = abs_tol.max(rel_tol * exp_f.abs().max(act_f.abs()));
                        diff <= tolerance
                    }
                }
                // At least one token is not numeric - compare byte for byte.
                None => expected == actual,
            }
        }
    }
}

/// Compare `output` and `answer` as whitespace-delimited token sequences using
/// `mode`. Returns [`Verdict::Accepted`] iff the two sequences have equal length
/// and every paired token matches; otherwise [`Verdict::WrongAnswer`].
///
/// Only AC/WA are ever returned. `output` is borrowed so the
/// caller keeps the reader (and can drain any unread bytes after an early WA).
pub fn compare_tokens<O: Read, A: Read>(
    output: &mut O,
    answer: A,
    mode: TokenMode,
) -> std::io::Result<Verdict> {
    let mut out = TokenStream::new(output);
    let mut ans = TokenStream::new(answer);

    loop {
        let Some(Piece::Whole(expected)) = ans.next_token(usize::MAX)? else {
            // The answer has ended: any further token is one too many.
            return Ok(match out.next_token(0)? {
                None => Verdict::Accepted,
                Some(_) => Verdict::WrongAnswer,
            });
        };
        match out.next_token(longest_match(&expected, &mode))? {
            Some(Piece::Whole(token)) if tokens_match(&expected, &token, &mode) => {}
            _ => return Ok(Verdict::WrongAnswer),
        }
    }
}

// ---------------------------------------------------------------------------
// Line comparison (lines)
// ---------------------------------------------------------------------------

/// `line` without its trailing whitespace: trailing units that are Unicode
/// whitespace (`str::trim_end` on text); a byte that is not UTF-8 is never
/// whitespace.
fn trim_end(mut line: Vec<u8>) -> Vec<u8> {
    loop {
        let start = line.len().saturating_sub(4);
        let last = (start..line.len()).find_map(|i| {
            let tail = std::str::from_utf8(&line[i..]).ok()?;
            let mut chars = tail.chars();
            let c = chars.next()?;
            chars.next().is_none().then_some((i, c))
        });
        match last {
            Some((i, c)) if c.is_whitespace() => line.truncate(i),
            _ => return line,
        }
    }
}

/// Yields logical lines, as bytes, from a [`UnitStream`]:
///
/// - lines are split on `\n`; a `\r` immediately before the `\n` is dropped
///   (CRLF handling, matching `str::lines`),
/// - each line has trailing whitespace removed (see [`trim_end`]),
/// - empty lines are only emitted when a later non-empty line follows, which
///   has the effect of dropping all *trailing* empty lines while preserving
///   internal blank lines.
struct LineStream<R: Read> {
    units: UnitStream<R>,
    /// The line read so far, less the whitespace in `cut`.
    current: Vec<u8>,
    /// Whether `current` holds anything but whitespace.
    has_content: bool,
    /// Whether whitespace that did not fit was left out of `current`: any
    /// content after it makes the line too long.
    cut: bool,
    /// A unit read before the blank lines ahead of it were handed out.
    held: Option<Unit>,
    /// Count of blank lines seen but not yet confirmed internal.
    pending_empty: usize,
    /// Count of confirmed-internal empty lines still to be emitted, one at a time.
    /// Held as a COUNTER (not materialized entries) so a contestant cannot
    /// OOM the checker by emitting a huge run of blank lines before a non-empty
    /// one.
    flush_empty: usize,
}

/// The most whitespace kept from the start of a line whose place among the
/// lines, and so its longest useful length, is not known until it has content.
const MAX_INDENT_BYTES: usize = 1024 * 1024;

impl<R: Read> LineStream<R> {
    fn new(reader: R) -> Self {
        Self {
            units: UnitStream::new(reader),
            current: Vec::new(),
            has_content: false,
            cut: false,
            held: None,
            pending_empty: 0,
            flush_empty: 0,
        }
    }

    /// The next line, [`Piece::TooLong`] when it is longer than `limit` bytes
    /// without its trailing whitespace. A stream is not read on after a line
    /// that is.
    fn next_line(&mut self, limit: usize) -> std::io::Result<Option<Piece>> {
        loop {
            // Emit confirmed-internal blank lines one at a time from the
            // counter, BEFORE the line that confirmed them (a run of N blanks
            // costs O(1) memory, not O(N) lines). `limit` is the longest
            // useful length of the line handed out now, so the one after the
            // blanks is read only when it is asked for.
            if self.flush_empty > 0 {
                self.flush_empty -= 1;
                return Ok(Some(Piece::Whole(Vec::new())));
            }
            let unit = match self.held.take() {
                Some(unit) => Some(unit),
                None => self.units.next_unit()?,
            };
            match unit {
                None | Some(Unit::Char('\n')) => {
                    if self.has_content {
                        self.has_content = false;
                        self.cut = false;
                        return Ok(Some(Piece::Whole(trim_end(std::mem::take(
                            &mut self.current,
                        )))));
                    }
                    if unit.is_none() {
                        // Trailing empty lines are dropped.
                        return Ok(None);
                    }
                    self.current.clear();
                    self.cut = false;
                    self.pending_empty += 1;
                }
                Some(space) if space.is_whitespace() => {
                    let room = if self.has_content {
                        limit
                    } else {
                        limit.max(MAX_INDENT_BYTES)
                    };
                    if self.cut || self.current.len() >= room {
                        self.cut = true;
                    } else {
                        space.push_to(&mut self.current);
                    }
                }
                Some(content) if self.pending_empty > 0 => {
                    // Content confirms the blank lines before it were internal.
                    self.flush_empty = std::mem::take(&mut self.pending_empty);
                    self.held = Some(content);
                }
                Some(content) => {
                    content.push_to(&mut self.current);
                    self.has_content = true;
                    if self.cut || self.current.len() > limit {
                        return Ok(Some(Piece::TooLong));
                    }
                }
            }
        }
    }
}

/// Compare `output` and `answer` line by line. Trailing per-line whitespace is
/// ignored, CRLF is normalized to LF, and trailing empty lines are dropped.
/// Returns AC iff both have the same number of normalized lines and every pair
/// is byte-equal. `output` is borrowed so the caller keeps the reader.
pub fn compare_lines<O: Read, A: Read>(output: &mut O, answer: A) -> std::io::Result<Verdict> {
    let mut out = LineStream::new(output);
    let mut ans = LineStream::new(answer);

    loop {
        let expected = ans.next_line(usize::MAX)?;
        // Once the answer has ended, any further line is one too many.
        let limit = match &expected {
            Some(Piece::Whole(line)) => line.len(),
            _ => 0,
        };
        let line = out.next_line(limit)?;
        if line != expected {
            return Ok(Verdict::WrongAnswer);
        }
        if line.is_none() {
            return Ok(Verdict::Accepted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exact(output: &[u8], answer: &[u8]) -> Verdict {
        let mut output = output;
        compare_exact(&mut output, answer).unwrap()
    }

    #[test]
    fn identical_is_ac() {
        assert_eq!(exact(b"hello\n", b"hello\n"), Verdict::Accepted);
    }

    #[test]
    fn differing_is_wa() {
        assert_eq!(exact(b"hello\n", b"world\n"), Verdict::WrongAnswer);
    }

    #[test]
    fn trailing_newline_only_in_output_is_wa() {
        assert_eq!(exact(b"42\n", b"42"), Verdict::WrongAnswer);
    }

    #[test]
    fn trailing_newline_only_in_answer_is_wa() {
        assert_eq!(exact(b"42", b"42\n"), Verdict::WrongAnswer);
    }

    #[test]
    fn trailing_space_is_significant() {
        assert_eq!(exact(b"42 \n", b"42\n"), Verdict::WrongAnswer);
    }

    #[test]
    fn both_empty_is_ac() {
        assert_eq!(exact(b"", b""), Verdict::Accepted);
    }

    #[test]
    fn empty_vs_nonempty_is_wa() {
        assert_eq!(exact(b"", b"hello"), Verdict::WrongAnswer);
    }

    /// A `Read` that hands out at most one byte per call, to exercise the
    /// carry-over logic across asymmetric chunk boundaries.
    struct OneByteAtATime<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl Read for OneByteAtATime<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pos >= self.bytes.len() || buf.is_empty() {
                return Ok(0);
            }
            buf[0] = self.bytes[self.pos];
            self.pos += 1;
            Ok(1)
        }
    }

    #[test]
    fn detects_mismatch_across_chunk_boundaries() {
        let mut out = OneByteAtATime {
            bytes: b"42\n",
            pos: 0,
        };
        let ans = OneByteAtATime {
            bytes: b"42",
            pos: 0,
        };
        assert_eq!(compare_exact(&mut out, ans).unwrap(), Verdict::WrongAnswer);
    }

    // -----------------------------------------------------------------------
    // tokens
    // -----------------------------------------------------------------------

    fn tokens(output: &[u8], answer: &[u8]) -> Verdict {
        let mut output = output;
        compare_tokens(&mut output, answer, TokenMode::Exact).unwrap()
    }

    #[test]
    fn tokens_different_whitespace_same_tokens() {
        assert_eq!(tokens(b"  1   2  3  \n", b"1 2 3"), Verdict::Accepted);
    }

    #[test]
    fn tokens_on_different_lines() {
        assert_eq!(tokens(b"1\n2\n3\n", b"1 2 3"), Verdict::Accepted);
    }

    #[test]
    fn tokens_count_mismatch_is_wa() {
        // The output has fewer tokens.
        assert_eq!(tokens(b"1 2", b"1 2 3"), Verdict::WrongAnswer);
    }

    #[test]
    fn tokens_value_mismatch_is_wa() {
        assert_eq!(tokens(b"1 X 3", b"1 2 3"), Verdict::WrongAnswer);
    }

    #[test]
    fn tokens_empty_vs_nonempty_is_wa() {
        assert_eq!(tokens(b"", b"hello"), Verdict::WrongAnswer);
    }

    #[test]
    fn tokens_trailing_newline_tolerant() {
        // A trailing newline is just whitespace -> same token sequence -> AC.
        assert_eq!(tokens(b"42\n", b"42"), Verdict::Accepted);
    }

    #[test]
    fn tokens_both_empty_is_ac() {
        // No tokens on either side -> equal sequences -> AC.
        assert_eq!(tokens(b"", b""), Verdict::Accepted);
        assert_eq!(tokens(b"   \n\t ", b""), Verdict::Accepted);
    }

    #[test]
    fn tokens_accepts_large_chunked_output() {
        // Token sequences are equal regardless of which whitespace separates them.
        let expected = format!("{} tail", "123 ".repeat(100_000));
        let actual = format!("{} tail", "123\n".repeat(100_000));
        let mut actual_bytes = actual.as_bytes();
        assert_eq!(
            compare_tokens(&mut actual_bytes, expected.as_bytes(), TokenMode::Exact).unwrap(),
            Verdict::Accepted
        );
    }

    // -----------------------------------------------------------------------
    // tokens-case-insensitive
    // -----------------------------------------------------------------------

    fn tokens_ci(output: &[u8], answer: &[u8]) -> Verdict {
        let mut output = output;
        compare_tokens(&mut output, answer, TokenMode::CaseInsensitive).unwrap()
    }

    #[test]
    fn tokens_ci_yes_vs_yes() {
        assert_eq!(tokens_ci(b"YES\n", b"yes"), Verdict::Accepted);
    }

    #[test]
    fn tokens_ci_hello_world() {
        assert_eq!(
            tokens_ci(b"Hello World\n", b"hello world"),
            Verdict::Accepted
        );
    }

    #[test]
    fn tokens_ci_different_tokens_regardless_of_case() {
        assert_eq!(tokens_ci(b"abc\n", b"xyz"), Verdict::WrongAnswer);
    }

    #[test]
    fn tokens_ci_unicode() {
        assert_eq!(
            tokens_ci("Ü Ö Ä\n".as_bytes(), "ü ö ä".as_bytes()),
            Verdict::Accepted
        );
    }

    // -----------------------------------------------------------------------
    // lines
    // -----------------------------------------------------------------------

    fn lines(output: &[u8], answer: &[u8]) -> Verdict {
        let mut output = output;
        compare_lines(&mut output, answer).unwrap()
    }

    #[test]
    fn lines_trailing_whitespace_per_line_ignored() {
        assert_eq!(
            lines(b"hello  \nworld  \n", b"hello\nworld\n"),
            Verdict::Accepted
        );
    }

    #[test]
    fn lines_trailing_empty_lines_ignored() {
        assert_eq!(lines(b"hello\n\n\n", b"hello\n"), Verdict::Accepted);
    }

    #[test]
    fn lines_internal_whitespace_preserved() {
        assert_eq!(
            lines(b"hello  world\n", b"hello world\n"),
            Verdict::WrongAnswer
        );
    }

    #[test]
    fn lines_different_line_count_is_wa() {
        assert_eq!(lines(b"a\nb\n", b"a\nb\nc\n"), Verdict::WrongAnswer);
    }

    #[test]
    fn lines_first_diff_line_is_wa() {
        assert_eq!(lines(b"a\nX\nc\n", b"a\nb\nc\n"), Verdict::WrongAnswer);
    }

    #[test]
    fn lines_preserves_internal_empty_lines_but_drops_trailing() {
        assert_eq!(lines(b"a\n\nb\n\n", b"a\n\nb\n"), Verdict::Accepted);
    }

    #[test]
    fn lines_crlf_normalized() {
        // str::lines drops the \r before \n; CRLF output matches LF answer.
        assert_eq!(lines(b"a\r\nb\r\n", b"a\nb\n"), Verdict::Accepted);
    }

    #[test]
    fn lines_both_empty_is_ac() {
        assert_eq!(lines(b"", b""), Verdict::Accepted);
        assert_eq!(lines(b"\n\n", b""), Verdict::Accepted);
    }

    // -----------------------------------------------------------------------
    // tokens-float
    // -----------------------------------------------------------------------

    const ABS: f64 = 1e-9;
    const REL: f64 = 1e-6;

    fn float_default(output: &[u8], answer: &[u8]) -> Verdict {
        let mut output = output;
        compare_tokens(
            &mut output,
            answer,
            TokenMode::Float {
                abs_tol: ABS,
                rel_tol: REL,
            },
        )
        .unwrap()
    }

    #[test]
    fn float_exact_match() {
        assert_eq!(float_default(b"3.14159", b"3.14159"), Verdict::Accepted);
    }

    #[test]
    fn float_within_abs_tolerance() {
        // Default abs_tol = 1e-9.
        assert_eq!(
            float_default(b"1.0000000001", b"1.0000000000"),
            Verdict::Accepted
        );
    }

    #[test]
    fn float_within_rel_tolerance() {
        assert_eq!(float_default(b"1000.0005", b"1000.0000"), Verdict::Accepted);
    }

    #[test]
    fn float_outside_both_tolerances() {
        assert_eq!(float_default(b"1.0", b"2.0"), Verdict::WrongAnswer);
    }

    #[test]
    fn float_nan_vs_nan() {
        assert_eq!(float_default(b"NaN", b"NaN"), Verdict::Accepted);
        assert_eq!(float_default(b"nan", b"1"), Verdict::WrongAnswer);
        assert_eq!(float_default(b"1", b"nan"), Verdict::WrongAnswer);
    }

    #[test]
    fn float_inf_vs_inf() {
        assert_eq!(float_default(b"inf", b"inf"), Verdict::Accepted);
    }

    #[test]
    fn float_mixed_float_string_tokens() {
        assert_eq!(float_default(b"YES 3.14", b"YES 3.14"), Verdict::Accepted);
    }

    #[test]
    fn float_non_numeric_mismatch_is_wa() {
        // Non-numeric tokens fall through to string compare.
        assert_eq!(float_default(b"YES", b"NO"), Verdict::WrongAnswer);
    }

    #[test]
    fn float_custom_abs_tol_overrides() {
        // With abs_tol = 1.0 a diff of 0.5 is accepted. (The CLI's --epsilon maps to
        // abs_tol; rel_tol stays at its default.)
        let mut output = b"1.5".as_slice();
        let v = compare_tokens(
            &mut output,
            b"1.0".as_slice(),
            TokenMode::Float {
                abs_tol: 1.0,
                rel_tol: REL,
            },
        )
        .unwrap();
        assert_eq!(v, Verdict::Accepted);
    }

    #[test]
    fn float_count_mismatch_is_wa() {
        assert_eq!(float_default(b"1.0 2.0", b"1.0"), Verdict::WrongAnswer);
    }

    // -----------------------------------------------------------------------
    // exact - asymmetric chunk carry-over. compare_exact's whole reason for the
    // out_lo/out_hi vs ans_lo/ans_hi index bookkeeping is to compare two readers
    // that yield DIFFERENT amounts per read; feed it exactly that.
    // -----------------------------------------------------------------------

    /// A `Read` that hands out at most `chunk` bytes per call.
    struct ChunkedReader<'a> {
        bytes: &'a [u8],
        pos: usize,
        chunk: usize,
    }

    impl Read for ChunkedReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let remaining = &self.bytes[self.pos..];
            let n = remaining.len().min(self.chunk).min(buf.len());
            buf[..n].copy_from_slice(&remaining[..n]);
            self.pos += n;
            Ok(n)
        }
    }

    #[test]
    fn exact_asymmetric_chunks_identical_is_ac() {
        // output 3 bytes/read, answer 2 bytes/read; identical content -> AC.
        let mut out = ChunkedReader {
            bytes: b"abcdefg",
            pos: 0,
            chunk: 3,
        };
        let ans = ChunkedReader {
            bytes: b"abcdefg",
            pos: 0,
            chunk: 2,
        };
        assert_eq!(compare_exact(&mut out, ans).unwrap(), Verdict::Accepted);
    }

    #[test]
    fn exact_asymmetric_chunks_interior_diff_is_wa() {
        // Differ at an interior byte that straddles the asymmetric boundaries.
        let mut out = ChunkedReader {
            bytes: b"abcXefg",
            pos: 0,
            chunk: 3,
        };
        let ans = ChunkedReader {
            bytes: b"abcdefg",
            pos: 0,
            chunk: 2,
        };
        assert_eq!(compare_exact(&mut out, ans).unwrap(), Verdict::WrongAnswer);
    }

    #[test]
    fn exact_asymmetric_chunks_length_diff_is_wa() {
        // Identical prefix, output longer -> exercises the one-side-empty path.
        let mut out = ChunkedReader {
            bytes: b"abcdefg",
            pos: 0,
            chunk: 3,
        };
        let ans = ChunkedReader {
            bytes: b"abcde",
            pos: 0,
            chunk: 2,
        };
        assert_eq!(compare_exact(&mut out, ans).unwrap(), Verdict::WrongAnswer);
    }

    // -----------------------------------------------------------------------
    // Multi-byte UTF-8 split across a read boundary. OneByteAtATime forces
    // CharStream to assemble each multi-byte code point from its partial-prefix
    // branch (fill() Err/valid_up_to path) - the path real piped stdin hits for
    // any non-ASCII output.
    // -----------------------------------------------------------------------

    #[test]
    fn tokens_multibyte_utf8_split_across_reads_is_ac() {
        let mut out = OneByteAtATime {
            bytes: "café α β\n".as_bytes(),
            pos: 0,
        };
        assert_eq!(
            compare_tokens(&mut out, "café α β".as_bytes(), TokenMode::Exact).unwrap(),
            Verdict::Accepted
        );
    }

    #[test]
    fn tokens_multibyte_utf8_split_mismatch_is_wa() {
        let mut out = OneByteAtATime {
            bytes: "café α β\n".as_bytes(),
            pos: 0,
        };
        assert_eq!(
            compare_tokens(&mut out, "café α γ".as_bytes(), TokenMode::Exact).unwrap(),
            Verdict::WrongAnswer
        );
    }

    #[test]
    fn tokens_ci_multibyte_utf8_split_is_ac() {
        // Case-fold across split reads: "CAFÉ Ω" lowercases to "café ω".
        let mut out = OneByteAtATime {
            bytes: "CAFÉ Ω\n".as_bytes(),
            pos: 0,
        };
        assert_eq!(
            compare_tokens(&mut out, "café ω".as_bytes(), TokenMode::CaseInsensitive).unwrap(),
            Verdict::Accepted
        );
    }

    #[test]
    fn lines_multibyte_utf8_split_across_reads_is_ac() {
        let mut out = OneByteAtATime {
            bytes: "café\nα β\n".as_bytes(),
            pos: 0,
        };
        assert_eq!(
            compare_lines(&mut out, "café\nα β\n".as_bytes()).unwrap(),
            Verdict::Accepted
        );
    }

    // -----------------------------------------------------------------------
    // float accept/reject boundary - pins the `<=` at the tolerance edge and the
    // max(abs_tol, rel_tol*max(|a|,|b|)) formula in both the abs- and rel-driven
    // regimes (all values exactly representable in f64).
    // -----------------------------------------------------------------------

    fn float_tol(output: &[u8], answer: &[u8], abs_tol: f64, rel_tol: f64) -> Verdict {
        let mut output = output;
        compare_tokens(&mut output, answer, TokenMode::Float { abs_tol, rel_tol }).unwrap()
    }

    #[test]
    fn float_diff_exactly_abs_tol_is_ac() {
        // diff |1.5-1.0| = 0.5 == abs_tol 0.5 -> AC (the `<=` boundary).
        assert_eq!(float_tol(b"1.5", b"1.0", 0.5, 0.0), Verdict::Accepted);
    }

    #[test]
    fn float_diff_just_over_abs_tol_is_wa() {
        // diff 0.5 > abs_tol 0.25 -> WA.
        assert_eq!(float_tol(b"1.5", b"1.0", 0.25, 0.0), Verdict::WrongAnswer);
    }

    #[test]
    fn float_rel_tol_regime_is_ac() {
        // abs_tol 0; tol = rel_tol*max(|a|,|b|) = 1e-3*1001 = 1.001; diff 1.0 -> AC.
        assert_eq!(
            float_tol(b"1001.0", b"1000.0", 0.0, 1e-3),
            Verdict::Accepted
        );
    }

    #[test]
    fn float_rel_tol_just_over_is_wa() {
        // tol = 1e-4*1000.5 = 0.10005; diff 0.5 -> WA.
        assert_eq!(
            float_tol(b"1000.5", b"1000.0", 0.0, 1e-4),
            Verdict::WrongAnswer
        );
    }

    // -----------------------------------------------------------------------
    // float - signed and overflow-to-infinity tokens (sign/.abs() handling and
    // the non-finite branch for parse-overflow inputs).
    // -----------------------------------------------------------------------

    #[test]
    fn float_negative_tokens() {
        assert_eq!(float_default(b"-3.5", b"-3.5"), Verdict::Accepted);
        assert_eq!(float_default(b"-3.5", b"3.5"), Verdict::WrongAnswer);
    }

    #[test]
    fn float_signed_zero_is_ac() {
        // -0.0 == 0.0 in f64 -> diff 0 -> AC.
        assert_eq!(float_default(b"-0.0", b"0.0"), Verdict::Accepted);
    }

    #[test]
    fn float_overflow_parses_to_infinity() {
        // "1e400" overflows f64 to +inf in Rust's FromStr (Ok, not Err).
        assert_eq!(float_default(b"1e400", b"1e400"), Verdict::Accepted);
        assert_eq!(float_default(b"1e400", b"1.0"), Verdict::WrongAnswer);
    }

    // -----------------------------------------------------------------------
    // lines - lone CR (not a separator, matching str::lines) and trailing
    // Unicode whitespace trimming.
    // -----------------------------------------------------------------------

    #[test]
    fn lines_lone_cr_is_interior_not_a_separator() {
        // Only '\n' splits; a bare '\r' stays inside the line. A regression
        // treating '\r' as a separator would change the line count and flip this.
        assert_eq!(lines(b"a\rb\n", b"a\rb\n"), Verdict::Accepted);
        assert_eq!(lines(b"a\rb\n", b"a\nb\n"), Verdict::WrongAnswer);
    }

    #[test]
    fn lines_trailing_unicode_whitespace_trimmed() {
        // trim_end strips Unicode White_Space: a trailing ideographic space
        // (U+3000) is removed, matching the answer without it.
        assert_eq!(
            lines("hello\u{3000}\n".as_bytes(), b"hello\n"),
            Verdict::Accepted
        );
    }

    // -----------------------------------------------------------------------
    // exact - multi-byte content (byte-level identity over non-ASCII).
    // -----------------------------------------------------------------------

    #[test]
    fn exact_multibyte_unicode_ac_and_wa() {
        assert_eq!(
            exact("café α\n".as_bytes(), "café α\n".as_bytes()),
            Verdict::Accepted
        );
        assert_eq!(
            exact("café α\n".as_bytes(), "café β\n".as_bytes()),
            Verdict::WrongAnswer
        );
    }

    // -----------------------------------------------------------------------
    // Invalid UTF-8 on the OUTPUT side is the contestant's fault: their output
    // cannot match a (valid UTF-8) answer, so it is a WrongAnswer - NOT a
    // comparator IO error. The interpreter maps a comparator IO error (exit 64)
    // to a checker SystemError, which would wrongly reject a legal submission
    // (invariant violation). The ANSWER side staying a hard error preserves
    // setup-bug detection (a non-UTF-8 jury answer -> SystemError, author's bug).
    // exact mode is byte-level and already tolerates arbitrary bytes.
    // -----------------------------------------------------------------------

    #[test]
    fn tokens_invalid_utf8_output_is_wa() {
        let mut out = b"\xff\xfe\xfd".as_slice();
        assert_eq!(
            compare_tokens(&mut out, b"5".as_slice(), TokenMode::Exact).unwrap(),
            Verdict::WrongAnswer
        );
    }

    #[test]
    fn tokens_ci_invalid_utf8_output_is_wa() {
        let mut out = b"\xff\xfe".as_slice();
        assert_eq!(
            compare_tokens(&mut out, b"yes".as_slice(), TokenMode::CaseInsensitive).unwrap(),
            Verdict::WrongAnswer
        );
    }

    #[test]
    fn tokens_float_invalid_utf8_output_is_wa() {
        let mut out = b"\xff\xfe".as_slice();
        assert_eq!(
            compare_tokens(
                &mut out,
                b"1.0".as_slice(),
                TokenMode::Float {
                    abs_tol: ABS,
                    rel_tol: REL
                }
            )
            .unwrap(),
            Verdict::WrongAnswer
        );
    }

    #[test]
    fn lines_invalid_utf8_output_is_wa() {
        let mut out = b"\xff\xfe".as_slice();
        assert_eq!(
            compare_lines(&mut out, b"hello".as_slice()).unwrap(),
            Verdict::WrongAnswer
        );
    }

    #[test]
    fn tokens_partial_utf8_at_eof_output_is_wa() {
        // A truncated multi-byte sequence at EOF (lead byte, no continuation) is
        // incomplete -> not valid text -> WrongAnswer, not a comparator error.
        let mut out = b"caf\xc3".as_slice();
        assert_eq!(
            compare_tokens(&mut out, b"cafe".as_slice(), TokenMode::Exact).unwrap(),
            Verdict::WrongAnswer
        );
    }

    #[test]
    fn lines_invalid_utf8_output_is_wa_mid_stream() {
        // Invalid byte after a valid prefix is still WrongAnswer for the line mode.
        let mut out = b"hello\n\xff".as_slice();
        assert_eq!(
            compare_lines(&mut out, b"hello\n".as_slice()).unwrap(),
            Verdict::WrongAnswer
        );
    }

    #[test]
    fn binary_tokens_compare_byte_for_byte() {
        // Binary test data: the same bytes are accepted, whatever the mode.
        for mode in [
            TokenMode::Exact,
            TokenMode::CaseInsensitive,
            TokenMode::Float {
                abs_tol: ABS,
                rel_tol: REL,
            },
        ] {
            let mut out = b"\x00\xff \xfe\x80\n".as_slice();
            assert_eq!(
                compare_tokens(&mut out, b"\x00\xff\n\xfe\x80".as_slice(), mode).unwrap(),
                Verdict::Accepted
            );
            let mut out = b"\x00\xfe".as_slice();
            assert_eq!(
                compare_tokens(&mut out, b"\x00\xff".as_slice(), mode).unwrap(),
                Verdict::WrongAnswer
            );
        }
    }

    #[test]
    fn binary_lines_compare_byte_for_byte() {
        let mut out = b"a\xff \r\n\xc3\n\n".as_slice();
        assert_eq!(
            compare_lines(&mut out, b"a\xff\n\xc3".as_slice()).unwrap(),
            Verdict::Accepted
        );
        let mut out = b"a\xff\n".as_slice();
        assert_eq!(
            compare_lines(&mut out, b"a\xfe\n".as_slice()).unwrap(),
            Verdict::WrongAnswer
        );
    }

    #[test]
    fn a_code_point_split_across_reads_is_still_one_char() {
        // "é" arrives one byte per read; it must not decay into two bytes.
        struct OneByte<'a>(&'a [u8]);
        impl Read for OneByte<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let Some((&b, rest)) = self.0.split_first() else {
                    return Ok(0);
                };
                buf[0] = b;
                self.0 = rest;
                Ok(1)
            }
        }
        let mut out = OneByte("CAFÉ".as_bytes());
        assert_eq!(
            compare_tokens(&mut out, "café".as_bytes(), TokenMode::CaseInsensitive).unwrap(),
            Verdict::Accepted
        );
    }

    #[test]
    fn a_byte_order_mark_opening_either_file_is_not_content() {
        let bom_answer = "\u{FEFF}42 7\n";
        for mode in [
            TokenMode::Exact,
            TokenMode::CaseInsensitive,
            TokenMode::Float {
                abs_tol: 1e-6,
                rel_tol: 1e-6,
            },
        ] {
            let mut out = b"42 7\n".as_slice();
            assert_eq!(
                compare_tokens(&mut out, bom_answer.as_bytes(), mode).unwrap(),
                Verdict::Accepted,
                "{mode:?}"
            );
            let mut out = "\u{FEFF}42 7\n".as_bytes();
            assert_eq!(
                compare_tokens(&mut out, b"42 7".as_slice(), mode).unwrap(),
                Verdict::Accepted,
                "{mode:?}"
            );
        }
        let mut out = b"42 7\n".as_slice();
        assert_eq!(
            compare_lines(&mut out, bom_answer.as_bytes()).unwrap(),
            Verdict::Accepted
        );
        // Only a mark that opens the stream is skipped.
        let mut out = b"42 7\n".as_slice();
        assert_eq!(
            compare_tokens(&mut out, "42 \u{FEFF}7".as_bytes(), TokenMode::Exact).unwrap(),
            Verdict::WrongAnswer
        );
    }

    /// Hands out at most `step` bytes per read, as a pipe may.
    struct Chunks<'a> {
        bytes: &'a [u8],
        step: usize,
    }

    impl Read for Chunks<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.step.min(self.bytes.len()).min(buf.len());
            let (now, later) = self.bytes.split_at(n);
            buf[..n].copy_from_slice(now);
            self.bytes = later;
            Ok(n)
        }
    }

    /// A read a signal interrupts is tried again, and any other failure is
    /// reported, never taken for the end of the output.
    #[test]
    fn an_interrupted_read_is_retried_and_a_failed_one_is_an_error() {
        struct Failing(Option<std::io::ErrorKind>);
        impl Read for Failing {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                match self.0.take() {
                    Some(kind) => Err(kind.into()),
                    None => std::io::Read::read(&mut std::io::empty(), buf),
                }
            }
        }
        let verdict = |kind| compare_exact(&mut Failing(Some(kind)), b"".as_slice());
        assert_eq!(
            verdict(std::io::ErrorKind::Interrupted).unwrap(),
            Verdict::Accepted
        );
        assert!(verdict(std::io::ErrorKind::BrokenPipe).is_err());
    }

    /// Every stream of up to `max` pieces, the pieces being what the modes
    /// treat apart: text, a space, both halves of a line ending, a byte order
    /// mark, and the two bytes of U+0085, which is whitespace when whole and
    /// binary when split.
    fn streams(max: usize) -> Vec<Vec<u8>> {
        let pieces: [&[u8]; 7] = [b"a", b" ", b"\n", b"\r", b"\xC2", b"\x85", b"\xEF\xBB\xBF"];
        let mut all = vec![Vec::new()];
        let mut longest = all.clone();
        for _ in 0..max {
            longest = longest
                .iter()
                .flat_map(|s: &Vec<u8>| pieces.map(|p| [s, p].concat()))
                .collect();
            all.extend(longest.iter().cloned());
        }
        all
    }

    /// `bytes` read whole: each character, or byte that is part of none, and
    /// whether it is whitespace, without a byte order mark that opens it.
    fn units(bytes: &[u8]) -> Vec<(Vec<u8>, bool)> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let mut units = Vec::new();
        for chunk in bytes.utf8_chunks() {
            for c in chunk.valid().chars() {
                units.push((c.to_string().into_bytes(), c.is_whitespace()));
            }
            units.extend(chunk.invalid().iter().map(|&b| (vec![b], false)));
        }
        units
    }

    fn joined(units: &[(Vec<u8>, bool)]) -> Vec<u8> {
        units.iter().flat_map(|(bytes, _)| bytes.clone()).collect()
    }

    fn expected_tokens(bytes: &[u8]) -> Vec<Vec<u8>> {
        units(bytes)
            .split(|(_, space)| *space)
            .filter(|token| !token.is_empty())
            .map(joined)
            .collect()
    }

    fn expected_lines(bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut lines: Vec<Vec<u8>> = units(bytes)
            .split(|(unit, _)| unit == b"\n")
            .map(|line| {
                let end = line.iter().rposition(|(_, space)| !space);
                joined(&line[..end.map_or(0, |i| i + 1)])
            })
            .collect();
        while lines.last().is_some_and(Vec::is_empty) {
            lines.pop();
        }
        lines
    }

    fn whole(piece: std::io::Result<Option<Piece>>) -> Option<Vec<u8>> {
        match piece.unwrap()? {
            Piece::Whole(bytes) => Some(bytes),
            Piece::TooLong => panic!("nothing is too long without a limit"),
        }
    }

    /// The streaming readers, on every short stream and however its bytes
    /// arrive, split it as reading it whole does.
    #[test]
    fn every_short_stream_splits_as_it_does_read_whole() {
        for bytes in streams(4) {
            for step in [1, 2, usize::MAX] {
                let reader = || Chunks {
                    bytes: &bytes,
                    step,
                };
                let mut tokens = TokenStream::new(reader());
                let tokens: Vec<_> =
                    std::iter::from_fn(|| whole(tokens.next_token(usize::MAX))).collect();
                assert_eq!(tokens, expected_tokens(&bytes), "{bytes:?} by {step}");
                let mut lines = LineStream::new(reader());
                let lines: Vec<_> =
                    std::iter::from_fn(|| whole(lines.next_line(usize::MAX))).collect();
                assert_eq!(lines, expected_lines(&bytes), "{bytes:?} by {step}");
            }
        }
    }

    /// Every pair of short streams gets the verdict its whole contents call
    /// for, however the bytes of each side arrive.
    #[test]
    fn every_pair_of_short_streams_gets_the_verdict_of_its_contents() {
        let verdict = |same: bool| match same {
            true => Verdict::Accepted,
            false => Verdict::WrongAnswer,
        };
        let all = streams(2);
        for output in &all {
            for answer in &all {
                for (out_step, ans_step) in [(1, 1), (1, 2), (3, 2), (usize::MAX, 1)] {
                    let out = || Chunks {
                        bytes: output,
                        step: out_step,
                    };
                    let ans = || Chunks {
                        bytes: answer,
                        step: ans_step,
                    };
                    let context = || format!("{output:?} by {out_step}, {answer:?} by {ans_step}");
                    assert_eq!(
                        compare_exact(&mut out(), ans()).unwrap(),
                        verdict(output == answer),
                        "exact: {}",
                        context()
                    );
                    assert_eq!(
                        compare_tokens(&mut out(), ans(), TokenMode::Exact).unwrap(),
                        verdict(expected_tokens(output) == expected_tokens(answer)),
                        "tokens: {}",
                        context()
                    );
                    assert_eq!(
                        compare_lines(&mut out(), ans()).unwrap(),
                        verdict(expected_lines(output) == expected_lines(answer)),
                        "lines: {}",
                        context()
                    );
                }
            }
        }
    }

    /// Every stream of up to five pieces against itself and against itself
    /// less its last piece, so each limit a stream is read under meets lines
    /// and tokens of just that length, blank lines and indents among them.
    #[test]
    fn a_limit_never_changes_the_verdict_of_a_close_pair() {
        for bytes in streams(5) {
            let shorter = &bytes[..bytes.len().saturating_sub(1)];
            for (output, answer) in [
                (&bytes[..], &bytes[..]),
                (&bytes, shorter),
                (shorter, &bytes),
            ] {
                let verdict = |same| match same {
                    true => Verdict::Accepted,
                    false => Verdict::WrongAnswer,
                };
                let same_tokens = verdict(expected_tokens(output) == expected_tokens(answer));
                for mode in [TokenMode::Exact, TokenMode::CaseInsensitive] {
                    assert_eq!(
                        compare_tokens(&mut { output }, answer, mode).unwrap(),
                        same_tokens,
                        "{mode:?}: {output:?}, {answer:?}"
                    );
                }
                assert_eq!(
                    compare_lines(&mut { output }, answer).unwrap(),
                    verdict(expected_lines(output) == expected_lines(answer)),
                    "lines: {output:?}, {answer:?}"
                );
            }
        }
    }

    /// `start`, then `byte` without end. Reading past `allowed` bytes panics:
    /// the comparison should have decided.
    struct Endless {
        start: &'static [u8],
        byte: u8,
        allowed: usize,
    }

    impl Read for Endless {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if !self.start.is_empty() {
                return self.start.read(buf);
            }
            self.allowed = self
                .allowed
                .checked_sub(buf.len())
                .expect("the comparison reads on after it could decide");
            buf.fill(self.byte);
            Ok(buf.len())
        }
    }

    #[test]
    fn an_endless_token_or_line_is_wrong_once_it_can_no_longer_match() {
        const CHUNKS: usize = 2 * 64 * 1024;
        let endless = |start, byte, allowed| Endless {
            start,
            byte,
            allowed,
        };
        let float = TokenMode::Float {
            abs_tol: ABS,
            rel_tol: REL,
        };
        for (start, byte, answer, mode, allowed) in [
            (&b""[..], b'a', &b"aaaa"[..], TokenMode::Exact, CHUNKS),
            (b"1 2 ", b'3', b"1 2", TokenMode::Exact, CHUNKS),
            (b"", b'A', b"aaaa", TokenMode::CaseInsensitive, CHUNKS),
            (b"yes", b'a', b"yes", float, CHUNKS),
            // Every prefix of it is the right number.
            (b"1.", b'0', b"1", float, MAX_NUMBER_BYTES + CHUNKS),
        ] {
            assert_eq!(
                compare_tokens(&mut endless(start, byte, allowed), answer, mode).unwrap(),
                Verdict::WrongAnswer,
                "{mode:?} {answer:?}"
            );
        }
        for (start, answer) in [
            (&b""[..], &b"aaaa"[..]),
            (b"\n\n", b"\n\naaaa"),
            (b"x\n", b"x"),
        ] {
            assert_eq!(
                compare_lines(&mut endless(start, b'a', CHUNKS), answer).unwrap(),
                Verdict::WrongAnswer,
                "lines {answer:?}"
            );
        }
    }

    /// Whitespace at a line's end is ignored however long it runs, and never
    /// kept.
    #[test]
    fn long_whitespace_at_the_end_of_a_line_is_ignored_and_not_kept() {
        const SPACES: u64 = 8 * MAX_INDENT_BYTES as u64;
        let spaces = || std::io::repeat(b' ').take(SPACES);
        let padded = b"42".chain(spaces()).chain(&b"\n"[..]).chain(spaces());
        let mut lines = LineStream::new(padded);
        assert_eq!(whole(lines.next_line(2)), Some(b"42".to_vec()));
        assert_eq!(whole(lines.next_line(2)), None);
        assert!(lines.current.capacity() <= 2 * MAX_INDENT_BYTES);

        // The same whitespace inside the line is content.
        let mut inner = b"42".chain(spaces()).chain(&b"7"[..]);
        assert_eq!(
            compare_lines(&mut inner, b"42".as_slice()).unwrap(),
            Verdict::WrongAnswer
        );
    }

    /// The bound `tokens-case-insensitive` reads by holds for every character.
    #[test]
    fn no_lower_case_is_shorter_than_the_bound_allows() {
        for c in char::MIN..=char::MAX {
            let lower: usize = c.to_lowercase().map(char::len_utf8).sum();
            assert!(c.len_utf8() <= lower * MAX_LOWERCASE_SHRINK, "{c:?}");
        }
        let kelvin = "\u{212A}".repeat(9);
        assert_eq!(
            tokens_ci(kelvin.as_bytes(), b"kkkkkkkkk"),
            Verdict::Accepted
        );
    }
}
