//! LaTeX statement text as Markdown: the subset problem statements use
//! (Polygon's, Kattis's), with math left as it is between `$` signs, which
//! the problem page renders.
//!
//! What it knows: text styles (`\textbf`, `\emph`, Polygon's `\t`, `{\bf
//! ..}`), sections, line and paragraph breaks, lists, `center`, `verbatim`
//! and `lstlisting`, `tabular` (as a Markdown table), links, images
//! (`\includegraphics`, through a callback that says what URL each file
//! gets), escaped characters, dashes, quotes and `~`. A command it does not
//! know is dropped and its arguments kept as text, so no text is lost.

/// The Markdown of `source`; `image` maps an `\includegraphics` file name to
/// the URL the image is linked by.
pub fn to_markdown(source: &str, image: &mut dyn FnMut(&str) -> String) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut parser = Parser {
        chars: &chars,
        at: 0,
        image,
        list: Vec::new(),
    };
    let text = parser.until(&|_| false);
    tidy(&text).replace(LITERAL_AMP, "&")
}

/// Stands for `\&` until tables are split on `&`.
const LITERAL_AMP: char = '\u{E000}';

/// Math `source` without its comments: `%` through the end of its line,
/// unless escaped.
fn strip_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    for line in source.split_inclusive('\n') {
        let mut escaped = false;
        let mut cut = line.len();
        for (i, c) in line.char_indices() {
            match c {
                '\\' => escaped = !escaped,
                '%' if !escaped => {
                    cut = i;
                    break;
                }
                _ => escaped = false,
            }
        }
        out.push_str(&line[..cut]);
    }
    out
}

/// Runs of blank lines as one, no trailing spaces before a paragraph
/// break, no blank lines at either end.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for line in text.lines() {
        let kept = if line.ends_with("  ") && !line.trim().is_empty() {
            line
        } else {
            line.trim_end()
        };
        if kept.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(kept);
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum ListKind {
    Bullets,
    Numbers,
}

struct Parser<'a, 'f> {
    chars: &'a [char],
    at: usize,
    image: &'f mut dyn FnMut(&str) -> String,
    /// The lists open around the text, innermost last.
    list: Vec<ListKind>,
}

impl Parser<'_, '_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.at + offset).copied()
    }

    fn starts_with(&self, s: &str) -> bool {
        s.chars()
            .enumerate()
            .all(|(i, c)| self.peek_at(i) == Some(c))
    }

    /// Skips blanks and comments, none of which are text between a command
    /// and its argument.
    fn skip_spaces(&mut self) {
        while let Some(c) = self.peek() {
            match c {
                ' ' | '\t' | '\n' => self.at += 1,
                '%' => self.comment(),
                _ => break,
            }
        }
    }

    /// Skips a comment at `%`, with the line break that ends it, as in TeX;
    /// the break before a blank line stays, since it ends a paragraph.
    ///
    /// Only what reads text skips comments, never a pass over the source
    /// before it is read: a `%` in a listing or a URL is itself.
    fn comment(&mut self) {
        while self.peek().is_some_and(|c| c != '\n') {
            self.at += 1;
        }
        if self.peek_at(1) != Some('\n') {
            self.at = (self.at + 1).min(self.chars.len());
        }
    }

    /// Text up to (not past) where `stop` says, or the end.
    fn until(&mut self, stop: &dyn Fn(&Self) -> bool) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if stop(self) {
                break;
            }
            match c {
                '\\' => out.push_str(&self.command()),
                '{' => {
                    self.at += 1;
                    out.push_str(&self.group_body());
                }
                '}' => {
                    // An unbalanced brace: dropped.
                    self.at += 1;
                }
                '$' => out.push_str(&self.dollar_math()),
                '%' => self.comment(),
                '~' => {
                    self.at += 1;
                    out.push('\u{a0}');
                }
                '-' if self.starts_with("---") => {
                    self.at += 3;
                    out.push('—');
                }
                '-' if self.starts_with("--") => {
                    self.at += 2;
                    out.push('–');
                }
                '`' if self.starts_with("``") => {
                    self.at += 2;
                    out.push('“');
                }
                '\'' if self.starts_with("''") => {
                    self.at += 2;
                    out.push('”');
                }
                '<' if self.starts_with("<<") => {
                    self.at += 2;
                    out.push('«');
                }
                '>' if self.starts_with(">>") => {
                    self.at += 2;
                    out.push('»');
                }
                '*' | '_' | '`' | '<' | '>' | '#' | '|' => {
                    self.at += 1;
                    out.push('\\');
                    out.push(c);
                }
                '\n' => {
                    self.at += 1;
                    // A line break inside a list item continues the item.
                    if !self.list.is_empty() && self.peek() != Some('\n') {
                        out.push(' ');
                    } else {
                        out.push('\n');
                    }
                }
                _ => {
                    self.at += 1;
                    out.push(c);
                }
            }
        }
        out
    }

    /// The text of a group whose `{` is consumed, through its `}`.
    fn group_body(&mut self) -> String {
        // `{\bf text}` and its kin style the rest of the group.
        let styles: [(&str, &str); 7] = [
            ("\\bf", "**"),
            ("\\bfseries", "**"),
            ("\\it", "*"),
            ("\\itshape", "*"),
            ("\\em", "*"),
            ("\\tt", "`"),
            ("\\ttfamily", "`"),
        ];
        self.skip_spaces();
        for (command, mark) in styles {
            let len = command.chars().count();
            if self.starts_with(command)
                && !self.peek_at(len).is_some_and(|c| c.is_ascii_alphabetic())
            {
                self.at += len;
                // The spaces ending a command word are not text.
                self.skip_spaces();
                let inner = self.group_rest();
                return styled(&inner, mark);
            }
        }
        self.group_rest()
    }

    /// The rest of a group, through its `}`.
    fn group_rest(&mut self) -> String {
        let text = self.until(&|p| p.peek() == Some('}'));
        if self.peek() == Some('}') {
            self.at += 1;
        }
        text
    }

    /// A required argument `{...}` as text; empty when there is none.
    fn argument(&mut self) -> String {
        self.skip_spaces();
        if self.peek() == Some('{') {
            self.at += 1;
            self.group_rest()
        } else {
            String::new()
        }
    }

    /// A required argument as its raw source, unconverted.
    fn raw_argument(&mut self) -> String {
        self.skip_spaces();
        if self.peek() != Some('{') {
            return String::new();
        }
        self.at += 1;
        let start = self.at;
        let mut depth = 1;
        while let Some(c) = self.peek() {
            match c {
                '\\' => self.at += 1,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        let raw: String = self.chars[start..self.at].iter().collect();
                        self.at += 1;
                        return raw;
                    }
                }
                _ => {}
            }
            self.at += 1;
        }
        self.chars[start..].iter().collect()
    }

    /// An optional argument `[...]`, raw; none when absent.
    fn optional(&mut self) -> Option<String> {
        let save = self.at;
        self.skip_spaces();
        if self.peek() != Some('[') {
            self.at = save;
            return None;
        }
        self.at += 1;
        let start = self.at;
        while let Some(c) = self.peek() {
            if c == ']' {
                let raw: String = self.chars[start..self.at].iter().collect();
                self.at += 1;
                return Some(raw);
            }
            self.at += 1;
        }
        Some(self.chars[start..].iter().collect())
    }

    /// The math from `start` to here, without its comments.
    fn math(&self, start: usize) -> String {
        let end = self.at.min(self.chars.len());
        strip_comments(&self.chars[start..end].iter().collect::<String>())
    }

    /// Math between `$` or `$$`, as it is.
    fn dollar_math(&mut self) -> String {
        let display = self.starts_with("$$");
        let fence = if display { "$$" } else { "$" };
        self.at += fence.len();
        let start = self.at;
        while self.at < self.chars.len() {
            if self.peek() == Some('\\') {
                self.at += 2;
                continue;
            }
            if self.starts_with(fence) {
                let body = self.math(start);
                self.at += fence.len();
                return format!("{fence}{body}{fence}");
            }
            self.at += 1;
        }
        let body = self.math(start);
        format!("{fence}{body}{fence}")
    }

    /// Math between `\(`..`\)` or `\[`..`\]`, whose opener is consumed, in
    /// `$` signs.
    fn bracket_math(&mut self, close: &str, fence: &str) -> String {
        let start = self.at;
        while self.at < self.chars.len() {
            if self.starts_with(close) {
                let body = self.math(start);
                self.at += close.len();
                return format!("{fence}{body}{fence}");
            }
            self.at += 1;
        }
        let body = self.math(start);
        format!("{fence}{body}{fence}")
    }

    /// A command at `\`.
    fn command(&mut self) -> String {
        self.at += 1;
        let Some(first) = self.peek() else {
            return String::new();
        };
        if !first.is_ascii_alphabetic() {
            self.at += 1;
            return match first {
                '\\' => {
                    self.optional();
                    "  \n".into()
                }
                '(' => self.bracket_math("\\)", "$"),
                '[' => self.bracket_math("\\]", "$$"),
                ',' | ';' | ':' | '!' | ' ' => " ".into(),
                '$' => "\\$".into(),
                // An escaped `&` is a character, not a column break: it
                // stays a placeholder until tables are split.
                '&' => LITERAL_AMP.to_string(),
                '%' | '#' | '{' | '}' => first.to_string(),
                '_' => "\\_".into(),
                '-' => String::new(),
                _ => first.to_string(),
            };
        }
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.at += 1;
        }
        let name: String = self.chars[start..self.at].iter().collect();
        if self.peek() == Some('*') {
            self.at += 1;
        }
        match name.as_str() {
            "textbf" => styled(&self.argument(), "**"),
            "textit" | "emph" | "textsl" => styled(&self.argument(), "*"),
            "texttt" | "t" | "code" => {
                let raw = self.argument();
                styled(&raw.replace('\\', ""), "`")
            }
            "verb" | "lstinline" => {
                // Between two of the same character, whatever they hold.
                let Some(fence) = self.peek() else {
                    return String::new();
                };
                let close = if fence == '{' { '}' } else { fence };
                self.at += 1;
                let start = self.at;
                while self.peek().is_some_and(|c| c != close && c != '\n') {
                    self.at += 1;
                }
                let body: String = self.chars[start..self.at].iter().collect();
                if self.peek() == Some(close) {
                    self.at += 1;
                }
                styled(&body, "`")
            }
            "underline" | "textsc" | "textrm" | "textsf" | "textnormal" | "mbox" | "text"
            | "textup" | "hbox" => self.argument(),
            "section" | "subsection" | "subsubsection" | "paragraph" => {
                self.optional();
                let title = self.argument();
                let level = match name.as_str() {
                    "section" => "##",
                    "subsection" => "###",
                    "subsubsection" => "####",
                    _ => return format!("\n\n**{}**\n\n", title.trim()),
                };
                format!("\n\n{level} {}\n\n", title.trim())
            }
            "problemname" | "title" => {
                // The title is the problem's, not part of the statement.
                self.argument();
                String::new()
            }
            "par" | "bigskip" | "medskip" | "smallskip" => "\n\n".into(),
            "newline" | "linebreak" => "  \n".into(),
            "ldots" | "dots" | "cdots" => "…".into(),
            "textbackslash" => "\\\\".into(),
            "textasciitilde" => "~".into(),
            "le" | "leq" => "≤".into(),
            "ge" | "geq" => "≥".into(),
            "ne" | "neq" => "≠".into(),
            "times" => "×".into(),
            "LaTeX" => "LaTeX".into(),
            "TeX" => "TeX".into(),
            "url" => {
                let url = self.raw_argument();
                format!("<{}>", url.trim())
            }
            "href" => {
                let url = self.raw_argument();
                let text = self.argument();
                format!("[{}]({})", text.trim(), url.trim())
            }
            "includegraphics" | "includegraphicsmaybe" | "illustration" => {
                self.optional();
                let file = self.raw_argument();
                if name == "illustration" {
                    // Kattis: \illustration{width}{file}{caption}
                    let file = self.raw_argument();
                    let caption = self.argument();
                    return format!(
                        "\n\n![{}]({})\n\n",
                        caption.trim(),
                        (self.image)(file.trim())
                    );
                }
                format!("![]({})", (self.image)(file.trim()))
            }
            "exmp" | "exmpfile" => {
                let input = self.raw_argument();
                let output = self.raw_argument();
                format!(
                    "\n\n```\n{}\n```\n\n```\n{}\n```\n\n",
                    input.trim(),
                    output.trim()
                )
            }
            "begin" => self.environment(),
            "end" => {
                self.raw_argument();
                String::new()
            }
            "item" => {
                let label = self.optional();
                let depth = self.list.len().saturating_sub(1);
                let indent = "  ".repeat(depth);
                let marker = match (self.list.last(), label) {
                    (_, Some(label)) => format!("- **{}**", label.trim()),
                    (Some(ListKind::Numbers), None) => "1.".into(),
                    _ => "-".into(),
                };
                self.skip_spaces();
                format!("\n{indent}{marker} ")
            }
            "hline" | "centering" | "noindent" | "indent" | "small" | "footnotesize" | "large"
            | "Large" | "normalsize" | "clearpage" | "newpage" | "vfill" | "hfill" | "label"
            | "vspace" | "hspace" | "def" | "sample" => {
                if matches!(name.as_str(), "label" | "vspace" | "hspace") {
                    self.raw_argument();
                }
                String::new()
            }
            _ => {
                // A command this does not know: its optional and required
                // arguments as text.
                self.optional();
                let mut text = String::new();
                while self.peek() == Some('{') {
                    text.push_str(&self.argument());
                }
                text
            }
        }
    }

    /// An environment whose `\begin` is consumed.
    fn environment(&mut self) -> String {
        let name = self.raw_argument();
        let name = name.trim().trim_end_matches('*').to_string();
        let end = format!("\\end{{{name}}}");
        match name.as_str() {
            "verbatim" | "lstlisting" | "Verbatim" | "minted" => {
                if name == "minted" {
                    self.raw_argument();
                }
                // Options stand right after the opening; anything later is
                // the listing's.
                if name != "verbatim" && self.peek() == Some('[') {
                    self.optional();
                }
                let start = self.at;
                while self.at < self.chars.len() && !self.starts_with(&end) {
                    self.at += 1;
                }
                let body: String = self.chars[start..self.at].iter().collect();
                self.at = (self.at + end.chars().count()).min(self.chars.len());
                format!("\n\n```\n{}\n```\n\n", body.trim_matches('\n'))
            }
            "itemize" | "enumerate" | "description" => {
                self.list.push(if name == "enumerate" {
                    ListKind::Numbers
                } else {
                    ListKind::Bullets
                });
                let body = self.until(&|p| p.starts_with(&end));
                self.list.pop();
                self.at = (self.at + end.chars().count()).min(self.chars.len());
                if self.list.is_empty() {
                    format!("\n{}\n\n", body.trim_end())
                } else {
                    body.trim_end().to_string()
                }
            }
            "tabular" | "tabularx" | "array" => {
                if name == "tabularx" {
                    self.raw_argument();
                }
                self.optional();
                self.raw_argument();
                let body = self.until(&|p| p.starts_with(&end));
                self.at = (self.at + end.chars().count()).min(self.chars.len());
                table(&body)
            }
            "equation" | "align" | "eqnarray" | "displaymath" | "gather" | "multline" => {
                let start = self.at;
                while self.at < self.chars.len() && !self.starts_with(&end) {
                    self.at += 1;
                }
                let body = self.math(start);
                self.at = (self.at + end.chars().count()).min(self.chars.len());
                let body = if name == "equation" || name == "displaymath" {
                    body.trim().to_string()
                } else {
                    format!("\\begin{{aligned}}{}\\end{{aligned}}", body.trim())
                };
                format!("\n\n$${body}$$\n\n")
            }
            "quote" | "quotation" => {
                let body = self.until(&|p| p.starts_with(&end));
                self.at = (self.at + end.chars().count()).min(self.chars.len());
                let quoted: Vec<String> = tidy(&body).lines().map(|l| format!("> {l}")).collect();
                format!("\n\n{}\n\n", quoted.join("\n"))
            }
            "figure" | "center" | "flushleft" | "flushright" | "minipage" | "problem"
            | "legend" | "document" => {
                if name == "minipage" {
                    self.optional();
                    self.raw_argument();
                }
                if name == "problem" {
                    // Polygon's problem environment: title, files, limits.
                    for _ in 0..5 {
                        self.raw_argument();
                    }
                }
                self.optional();
                let body = self.until(&|p| p.starts_with(&end));
                self.at = (self.at + end.chars().count()).min(self.chars.len());
                format!("\n\n{}\n\n", body.trim())
            }
            _ => {
                let body = self.until(&|p| p.starts_with(&end));
                self.at = (self.at + end.chars().count()).min(self.chars.len());
                body
            }
        }
    }
}

/// `text` between `mark`s, the marks hugging the words.
fn styled(text: &str, mark: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return text.to_string();
    }
    let lead = &text[..text.len() - text.trim_start().len()];
    let trail = &text[text.trim_end().len()..];
    format!("{lead}{mark}{trimmed}{mark}{trail}")
}

/// A `tabular` body (cells split by `&`, rows by line breaks) as a Markdown
/// table, the first row its header.
fn table(body: &str) -> String {
    let rows: Vec<Vec<String>> = body
        .split("  \n")
        .map(|row| {
            row.split('&')
                .map(|cell| {
                    // Text is escaped already, math is not: escape every bar
                    // once, since any bar would end the cell.
                    cell.split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .replace("\\|", "|")
                        .replace('|', "\\|")
                        .replace(LITERAL_AMP, "&")
                })
                .collect::<Vec<_>>()
        })
        .filter(|cells| cells.iter().any(|c| !c.is_empty()))
        .collect();
    let Some(width) = rows.iter().map(Vec::len).max() else {
        return String::new();
    };
    let line = |cells: &[String]| {
        let mut cells = cells.to_vec();
        cells.resize(width, String::new());
        format!("| {} |", cells.join(" | "))
    };
    let mut out = vec![line(&rows[0]), format!("|{}", " --- |".repeat(width))];
    out.extend(rows[1..].iter().map(|r| line(r)));
    format!("\n\n{}\n\n", out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(source: &str) -> String {
        to_markdown(source, &mut |file| format!("package:{file}"))
    }

    #[test]
    fn math_stays_as_it_is() {
        assert_eq!(
            md("Given $1 \\le n \\le 10^5$ and $$\\sum a_i$$."),
            "Given $1 \\le n \\le 10^5$ and $$\\sum a_i$$."
        );
        assert_eq!(md("\\(x_1\\) and \\[y\\]"), "$x_1$ and $$y$$");
    }

    #[test]
    fn text_styles_become_markdown() {
        assert_eq!(
            md("\\textbf{bold} \\emph{it} \\t{code} {\\bf b2} {\\it i2}"),
            "**bold** *it* `code` **b2** *i2*"
        );
    }

    #[test]
    fn plain_markdown_characters_are_escaped() {
        assert_eq!(md("a*b_c and 5 < 6"), "a\\*b\\_c and 5 \\< 6");
        assert_eq!(md("100\\% \\& \\$5 \\#1"), "100% & \\$5 #1");
    }

    #[test]
    fn comments_dashes_quotes_and_ties_are_typeset() {
        assert_eq!(md("a % comment\nb"), "a b");
        assert_eq!(md("1--2 --- ``q'' <<r>> a~b"), "1–2 — “q” «r» a\u{a0}b");
    }

    #[test]
    fn a_percent_sign_in_a_listing_or_url_starts_no_comment() {
        assert_eq!(
            md(
                "\\begin{lstlisting}[language=C]\nprintf(\"%d\", n); % 2\n\\end{lstlisting}% end\nx"
            ),
            "```\nprintf(\"%d\", n); % 2\n```\n\nx"
        );
        assert_eq!(
            md("\\begin{verbatim}\n% a\n\\end{verbatim}"),
            "```\n% a\n```"
        );
        assert_eq!(
            md("\\verb|%d|, \\url{https://x.org/%20a}"),
            "`%d`, <https://x.org/%20a>"
        );
    }

    #[test]
    fn comments_go_from_math_and_between_arguments() {
        assert_eq!(md("$a % one\n+ b\\%$"), "$a + b\\%$");
        assert_eq!(
            md("\\illustration{0.3}%\n  {pic.png}% two\n{Cap}"),
            "![Cap](package:pic.png)"
        );
        assert_eq!(md("a% one\n\nb"), "a\n\nb");
        assert_eq!(md("a\n% one\nb"), "a\nb");
    }

    #[test]
    fn lists_nest() {
        let text = md(
            "\\begin{itemize}\n\\item one\n\\item two\n\\begin{enumerate}\\item deep\\end{enumerate}\n\\end{itemize}\nafter",
        );
        assert_eq!(text, "- one\n- two\n  1. deep\n\nafter");
    }

    #[test]
    fn sections_paragraphs_and_breaks() {
        assert_eq!(
            md("\\section*{Input}\nThe line.\n\nNext\\\\line"),
            "## Input\n\nThe line.\n\nNext  \nline"
        );
    }

    #[test]
    fn images_and_links_go_through_the_callback() {
        assert_eq!(
            md("\\includegraphics[width=5cm]{pic.png}"),
            "![](package:pic.png)"
        );
        assert_eq!(
            md("\\href{https://x.org}{site} \\url{https://y.org}"),
            "[site](https://x.org) <https://y.org>"
        );
    }

    #[test]
    fn verbatim_and_tables() {
        assert_eq!(
            md("\\begin{verbatim}\na_b *\n\\end{verbatim}"),
            "```\na_b *\n```"
        );
        let table =
            md("\\begin{tabular}{|c|c|}\\hline a & b \\\\ \\hline 1 & 2 \\\\ \\end{tabular}");
        assert_eq!(table, "| a | b |\n| --- | --- |\n| 1 | 2 |");
    }

    #[test]
    fn a_table_cell_keeps_its_bars_and_ampersands() {
        let table = md("\\begin{tabular}{cc} a|b & $|x|$ \\\\ R\\&D & c \\\\ \\end{tabular}");
        assert_eq!(table, "| a\\|b | $\\|x\\|$ |\n| --- | --- |\n| R&D | c |");
        assert_eq!(md("Q\\&A"), "Q&A");
    }

    #[test]
    fn an_unknown_command_keeps_its_text() {
        assert_eq!(md("\\foo{kept} \\bar[opt]{also}"), "kept also");
    }

    #[test]
    fn polygon_examples_are_code_blocks() {
        assert_eq!(md("\\exmp{1 2}{3}"), "```\n1 2\n```\n\n```\n3\n```");
    }
}
