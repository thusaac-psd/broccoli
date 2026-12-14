//! What a broadcast source reports going wrong on its own page: kept short,
//! without any key or address fragment, and folded by condition so a page
//! that keeps failing only counts.

/// Characters kept of a report's summary and of its detail.
pub const SUMMARY_CHARS: usize = 300;
pub const DETAIL_CHARS: usize = 4_000;

/// The most bytes a report's body may take.
pub const BODY_LIMIT_BYTES: usize = 16 * 1024;

/// Reports one key may send a minute, every source that uses it together.
pub const REPORTS_PER_KEY_PER_MINUTE: u64 = 30;

/// The most conditions one contest keeps: four for each of its sources.
pub const ISSUES_PER_CONTEST: u64 = 4 * crate::handlers::contest::SOURCES_PER_CONTEST;

const KEY_PREFIX: &str = "bk_";
/// The fewest characters after `bk_` that make a key-like token.
const KEY_TAIL_MIN: usize = 16;

fn key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// `text` as a report may keep it: `key` and anything shaped like a
/// broadcast key masked, and the fragment of any address dropped, since a
/// screen reads its key from there. Trimmed and cut to `chars`.
pub fn redact(text: &str, key: &str, chars: usize) -> String {
    let text = if key.is_empty() {
        text.to_string()
    } else {
        text.replace(key, "bk_…")
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find(['#', 'b']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if let Some(fragment) = tail.strip_prefix('#') {
            // A fragment runs to the next blank or quote.
            let end = fragment
                .find(|c: char| c.is_whitespace() || "\"'`<>)".contains(c))
                .unwrap_or(fragment.len());
            if fragment[..end].contains('=') {
                rest = &fragment[end..];
                continue;
            }
            out.push('#');
            rest = fragment;
        } else if let Some(after) = tail.strip_prefix(KEY_PREFIX) {
            let len = after.find(|c| !key_char(c)).unwrap_or(after.len());
            if len >= KEY_TAIL_MIN {
                out.push_str("bk_…");
                rest = &after[len..];
            } else {
                out.push('b');
                rest = &tail[1..];
            }
        } else {
            out.push('b');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out.trim().chars().take(chars).collect()
}

/// A condition's name: 1 to 32 of `a-z`, `0-9`, `_` and `-`.
pub fn valid_condition(condition: &str) -> bool {
    (1..=32).contains(&condition.len())
        && condition
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "bk_Q2xhdWRlIHdhcyBoZXJlIGZvciB0aGUgZmluYWxz";

    #[test]
    fn a_report_keeps_no_key_and_no_address_fragment() {
        let stack = format!(
            "TypeError: x is undefined\n at https://c.example/screen/contests/3/program#key={KEY}&source=program:12:4"
        );
        let clean = redact(&stack, KEY, DETAIL_CHARS);
        assert!(!clean.contains(KEY), "{clean}");
        assert!(!clean.contains("source=program"), "{clean}");
        assert!(clean.contains("https://c.example/screen/contests/3/program"));

        // Another key, or one the page split or encoded, is masked by shape.
        let other = "bk_AAAAAAAAAAAAAAAAAAAAAAAA failed";
        assert_eq!(redact(other, KEY, 300), "bk_… failed");
        assert_eq!(redact(&format!("key {KEY}"), "", 300), "key bk_…");
    }

    #[test]
    fn plain_words_pass_through_and_are_cut() {
        assert_eq!(
            redact("  board failed to draw #3 bbk_x  ", KEY, 300),
            "board failed to draw #3 bbk_x"
        );
        assert_eq!(redact("abcdef", KEY, 3), "abc");
    }

    #[test]
    fn a_condition_is_a_short_word() {
        assert!(valid_condition("crash"));
        assert!(valid_condition("feed-failed"));
        assert!(!valid_condition(""));
        assert!(!valid_condition("Crash"));
        assert!(!valid_condition(&"a".repeat(33)));
    }
}
