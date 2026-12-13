//! Dolos's comparison: k-grams of the token stream are hashed, winnowing keeps
//! a sample of them as each document's fingerprints, and a pair is as similar
//! as the share of either document's fingerprints found in the other, the
//! larger of the two, with fingerprints many documents hold counting less.
//! Runs of
//! fingerprints shared in the same order in both form fragments, the matched
//! regions shown side by side.

use std::collections::{HashMap, HashSet};

use super::tokenize::{Grammar, Point, Token};

/// Dolos's defaults: k-grams of 23 tokens, one fingerprint kept per window of
/// 17 k-grams.
pub const DEFAULT_KGRAM: usize = 23;
pub const DEFAULT_WINDOW: usize = 17;

/// A fingerprint held by this many contestants or fewer is never shared
/// boilerplate, whatever share of the group that is: a ring of copiers in a
/// small contest must not read as starter code.
pub const COMMON_MIN_HOLDERS: usize = 10;

/// Documents with fewer distinct fingerprints than this, about 17 non-blank
/// lines, need the configured short-program rule for a contestant match. Independent solutions to a short problem are as
/// alike as copies, since there is one obvious program, so a score between
/// them says nothing: on 23,713 accepted CodeNet solutions, a check that
/// compared them flagged hundreds of independent pairs per problem.
pub const MIN_DISTINCT_FINGERPRINTS: usize = 25;

/// At most this many fragments are kept per pair, longest first, once those
/// inside a longer one are dropped.
pub const MAX_FRAGMENTS: usize = 100;

/// A fingerprint occurrence that pairs with this many occurrences on the
/// other side is matched against only the first of them, so one repeated
/// line cannot make a pair quadratic.
const MAX_OCCURRENCE_MATCHES: usize = 8;

#[derive(Debug, Clone)]
pub struct Options {
    pub kgram: usize,
    pub window: usize,
    /// The share of contestants above which a fingerprint is ignored, 0..=1,
    /// once more than [`COMMON_MIN_HOLDERS`] contestants hold it.
    pub common_fraction: f64,
    /// Reference matches require this many distinct, non-template fingerprints.
    pub min_distinct: usize,
    /// Contestant pairs below the size cutoff must reach this score, if enabled.
    pub short_min_similarity: Option<f64>,
    /// Pairs below this similarity are not reported.
    pub min_similarity: f64,
    /// At most this many pairs are reported, most similar first.
    pub max_pairs: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            kgram: DEFAULT_KGRAM,
            window: DEFAULT_WINDOW,
            common_fraction: 1.0,
            min_distinct: MIN_DISTINCT_FINGERPRINTS,
            short_min_similarity: None,
            min_similarity: 0.3,
            max_pairs: 5000,
        }
    }
}

/// One submission to compare.
#[derive(Debug, Clone)]
pub struct Document {
    pub user_id: i32,
    pub grammar: Grammar,
    pub prints: Vec<Fingerprint>,
}

/// A kept k-gram: its hash and the source span its tokens cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint {
    pub hash: u64,
    pub start: Point,
    pub end: Point,
}

/// A matched region: one-based, inclusive line ranges on each side, the
/// exact spans they cover, and its length in fingerprints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Fragment {
    pub left: [u32; 2],
    pub right: [u32; 2],
    /// `[start row, start column, end row, end column]`, zero-based, columns
    /// in bytes, the end inclusive: where the first matched token starts and
    /// where the last one ends. A program written on one line has every match
    /// on line 1, so the review tells its matches apart, and maps them onto a
    /// reformatted copy, by these.
    pub left_span: [u32; 4],
    pub right_span: [u32; 4],
    pub length: u32,
}

/// A reported pair, `left < right` as indexes into the analysed documents.
#[derive(Debug, Clone, PartialEq)]
pub struct PairResult {
    pub left: usize,
    pub right: usize,
    /// The share of either document found in the other, the larger of the
    /// two, 0..=1. Each fingerprint counts by how rare it is in the group.
    pub similarity: f64,
    /// The longest fragment, in fingerprints.
    pub longest: u32,
    /// Fingerprints the two documents share, counted on the side with fewer.
    pub overlap: u32,
    pub left_total: u32,
    pub right_total: u32,
    pub fragments: Vec<Fragment>,
}

/// The winnowed fingerprints of a token stream. A stream shorter than one
/// k-gram has none.
pub fn fingerprints(tokens: &[Token], kgram: usize, window: usize) -> Vec<Fingerprint> {
    let kgram = kgram.max(1);
    let window = window.max(1);
    if tokens.len() < kgram {
        return Vec::new();
    }
    // Polynomial rolling hash over the token hashes.
    const BASE: u64 = 0x100_0000_01b3;
    let mut top = 1u64;
    for _ in 1..kgram {
        top = top.wrapping_mul(BASE);
    }
    let count = tokens.len() - kgram + 1;
    let mut hashes = Vec::with_capacity(count);
    let mut h = 0u64;
    for token in &tokens[..kgram] {
        h = h.wrapping_mul(BASE).wrapping_add(token.hash);
    }
    hashes.push(h);
    for i in 1..count {
        h = h
            .wrapping_sub(tokens[i - 1].hash.wrapping_mul(top))
            .wrapping_mul(BASE)
            .wrapping_add(tokens[i + kgram - 1].hash);
        hashes.push(h);
    }

    let span = |i: usize| {
        let covered = &tokens[i..i + kgram];
        let start = covered.iter().map(|t| t.at).min().unwrap_or_default();
        let end = covered.iter().map(|t| t.at).max().unwrap_or_default();
        Fingerprint {
            hash: hashes[i],
            start,
            end,
        }
    };

    // Robust winnowing: the rightmost minimum of each window, recorded when
    // the selection moves. A monotonic deque keeps it linear.
    let window = window.min(count);
    let mut selected = Vec::new();
    let mut deque: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    let mut last: Option<usize> = None;
    for i in 0..count {
        while deque.back().is_some_and(|&j| hashes[j] >= hashes[i]) {
            deque.pop_back();
        }
        deque.push_back(i);
        if i + 1 >= window {
            let start = i + 1 - window;
            while deque.front().is_some_and(|&j| j < start) {
                deque.pop_front();
            }
            let min = *deque.front().expect("window is never empty");
            if last != Some(min) {
                selected.push(span(min));
                last = Some(min);
            }
        }
    }
    selected
}

impl Document {
    pub fn parse(user_id: i32, grammar: Grammar, source: &str, opts: &Options) -> Self {
        // A C or C++ program is compared with its own macros expanded, so a
        // copy cannot hide behind `#define`. The expansion keeps every line.
        let tokens = match grammar {
            Grammar::Cpp => super::tokenize(grammar, &super::expand::expand_macros(source)),
            _ => super::tokenize(grammar, source),
        };
        Self {
            user_id,
            grammar,
            prints: fingerprints(&tokens, opts.kgram, opts.window),
        }
    }
}

/// One example of a run of filtered fingerprints. The holder count is the
/// minimum per fingerprint in the passage, not a claim about the whole run.
#[derive(Debug)]
pub struct Shared {
    pub document: usize,
    pub first_line: u32,
    pub last_line: u32,
    pub holders: u32,
    pub shared_by: Vec<i32>,
    pub length: u32,
}

/// How many of a problem's strongest pairs describe its field.
pub const FIELD_PAIRS: usize = 200;
/// Fewer pairs than this say too little about the field to fit it.
const FIELD_MIN_PAIRS: usize = 20;

/// The strongest similarity of each pair of contestants, bounded to the
/// [`FIELD_PAIRS`] highest.
#[derive(Default)]
struct Field {
    best: HashMap<(i32, i32), f64>,
    /// No pair below this can be among the highest.
    cut: f64,
}

impl Field {
    fn offer(&mut self, a: i32, b: i32, similarity: f64) {
        if similarity < self.cut {
            return;
        }
        let best = self.best.entry((a.min(b), a.max(b))).or_insert(similarity);
        *best = best.max(similarity);
        if self.best.len() > FIELD_PAIRS * 4 {
            let kept = self.highest();
            self.cut = kept.last().copied().unwrap_or(0.0);
            self.best.retain(|_, s| *s >= self.cut);
        }
    }

    /// The highest scores, strongest first.
    fn highest(&self) -> Vec<f64> {
        let mut scores: Vec<f64> = self.best.values().copied().collect();
        scores.sort_by(|a, b| b.total_cmp(a));
        scores.truncate(FIELD_PAIRS);
        scores
    }
}

/// The similarity above which `expected` pairs of a problem are expected by
/// chance, from its strongest pairs (`field`, strongest first). Unrelated
/// programs for one problem look alike to a degree that depends on the
/// problem, and the strongest of those scores fall off exponentially; the
/// fall-off is taken from their median, which a few copied pairs at the top
/// do not move. `None` when the pairs are too few, or too alike, to fit.
pub fn chance_threshold(field: &[f64], expected: f64) -> Option<f64> {
    if field.len() < FIELD_MIN_PAIRS {
        return None;
    }
    let base = *field.last()?;
    let median = field[field.len() / 2] - base;
    let scale = median / std::f64::consts::LN_2;
    (scale > 0.0).then(|| base + scale * (field.len() as f64 / expected).ln())
}

#[derive(Default)]
pub struct Analysis {
    pub pairs: Vec<PairResult>,
    /// The strongest similarity of each pair of contestants whose programs
    /// are both long enough to compare, strongest first, at most
    /// [`FIELD_PAIRS`]. Pairs below `min_similarity` are counted too.
    pub field: Vec<f64>,
    pub shared: Vec<Shared>,
    /// Only contestant votes determine the masks for the reference pass.
    pub ignored: HashMap<String, HashSet<u64>>,
}

/// Score each version but keep a single strongest match per contestant pair,
/// across all grammars, before limiting the report or computing fragments.
pub fn analyze(documents: &[Document], options: &Options) -> Analysis {
    let mut shared = Vec::new();
    let mut groups: HashMap<Grammar, Vec<usize>> = HashMap::new();
    for (i, d) in documents.iter().enumerate() {
        groups.entry(d.grammar).or_default().push(i);
    }

    // Score every pair first and keep the top `max_pairs`; only the kept
    // pairs pay for their fragments.
    let mut ignored = HashMap::new();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut field = Field::default();
    for (grammar, members) in &groups {
        ignored.insert(
            grammar.as_str().to_owned(),
            compare_group(
                members,
                documents,
                options,
                &mut candidates,
                &mut shared,
                &mut field,
            ),
        );
    }
    strongest(&mut candidates, documents, options.max_pairs);
    let mut results: Vec<PairResult> = candidates
        .into_iter()
        .map(|c| {
            let fragments = fragments(
                &documents[c.left].prints,
                &documents[c.right].prints,
                &ignored[documents[c.left].grammar.as_str()],
            );
            PairResult {
                left: c.left,
                right: c.right,
                similarity: c.similarity,
                longest: fragments.iter().map(|f| f.length).max().unwrap_or(0),
                overlap: c.overlap,
                left_total: c.left_total,
                right_total: c.right_total,
                fragments,
            }
        })
        .collect();
    results.sort_by(|a, b| {
        b.similarity
            .total_cmp(&a.similarity)
            .then(b.longest.cmp(&a.longest))
            .then((a.left, a.right).cmp(&(b.left, b.right)))
    });
    shared.sort_by_key(|s| (s.document, s.first_line, s.last_line));
    Analysis {
        pairs: results,
        field: field.highest(),
        shared,
        ignored,
    }
}

fn strongest(candidates: &mut Vec<Candidate>, documents: &[Document], max_pairs: usize) {
    candidates.sort_by(|a, b| {
        b.similarity
            .total_cmp(&a.similarity)
            .then((a.left, a.right).cmp(&(b.left, b.right)))
    });
    let mut seen = HashSet::new();
    candidates.retain(|c| {
        let (a, b) = (documents[c.left].user_id, documents[c.right].user_id);
        seen.insert((a.min(b), a.max(b)))
    });
    candidates.truncate(max_pairs);
}

/// A scored pair whose fragments are not computed yet.
struct Candidate {
    left: usize,
    right: usize,
    similarity: f64,
    overlap: u32,
    left_total: u32,
    right_total: u32,
}

/// What a pair covers on each side: fingerprint occurrences, and the same
/// weighted by rarity.
#[derive(Default)]
struct Covered {
    count: [u32; 2],
    weight: [f64; 2],
}

/// Scores every pair of one grammar group into `out`, and returns the
/// fingerprints the group ignores as shared code.
fn compare_group(
    members: &[usize],
    documents: &[Document],
    options: &Options,
    out: &mut Vec<Candidate>,
    shared: &mut Vec<Shared>,
    field: &mut Field,
) -> HashSet<u64> {
    if members.len() < 2 {
        return HashSet::new();
    }
    // Occurrences of each hash per document.
    let mut occurrences: Vec<HashMap<u64, u32>> = Vec::with_capacity(members.len());
    let mut doc_freq: HashMap<u64, u32> = HashMap::new();
    let mut voters: HashMap<i32, HashSet<u64>> = HashMap::new();
    for &doc in members {
        let mut counts: HashMap<u64, u32> = HashMap::new();
        for fp in &documents[doc].prints {
            *counts.entry(fp.hash).or_default() += 1;
        }
        voters
            .entry(documents[doc].user_id)
            .or_default()
            .extend(counts.keys());
        occurrences.push(counts);
    }
    let users = voters.len();
    for hashes in voters.values() {
        for &hash in hashes {
            *doc_freq.entry(hash).or_default() += 1;
        }
    }
    // Every contestant votes once per grammar, including short programs.
    let limit = (options.common_fraction * users as f64).max(COMMON_MIN_HOLDERS as f64);
    let ignored: HashSet<u64> = doc_freq
        .iter()
        .filter(|&(_, &n)| f64::from(n) > limit)
        .map(|(h, _)| *h)
        .collect();
    let mut holders: HashMap<u64, Vec<i32>> = HashMap::new();
    for (user, votes) in voters {
        for hash in votes.intersection(&ignored) {
            holders.entry(*hash).or_default().push(user);
        }
    }
    let mut sampled = HashSet::new();
    for &document in members {
        let prints = &documents[document].prints;
        for run in prints.split(|fp| !ignored.contains(&fp.hash)) {
            if run.is_empty() {
                continue;
            }
            // One representative for boilerplate repeated across the group.
            let mut fresh = false;
            for fp in run {
                fresh |= sampled.insert(fp.hash);
            }
            if fresh {
                let mut shared_by = run
                    .iter()
                    .map(|f| f.hash)
                    .collect::<HashSet<_>>()
                    .into_iter()
                    .flat_map(|h| holders[&h].iter().copied())
                    .collect::<Vec<_>>();
                shared_by.sort_unstable();
                shared_by.dedup();
                shared.push(Shared {
                    shared_by,
                    document,
                    first_line: run.iter().map(|fp| fp.start.row).min().unwrap() + 1,
                    last_line: run.iter().map(|fp| fp.end.row).max().unwrap() + 1,
                    holders: run.iter().map(|fp| doc_freq[&fp.hash]).min().unwrap(),
                    length: run.len() as u32,
                });
            }
        }
    }
    let short: Vec<bool> = occurrences
        .iter()
        .map(|counts| counts.len() < options.min_distinct)
        .collect();

    // A fingerprint counts by how rare it is: ln((n + 1) / holders), with
    // both floored at COMMON_MIN_HOLDERS so that in a small contest, where
    // rarity says nothing, every fingerprint counts the same.
    let floor = COMMON_MIN_HOLDERS as f64;
    let n = (users as f64).max(floor);
    let weight = |hash: &u64| ((n + 1.0) / f64::from(doc_freq[hash]).max(floor)).ln();

    // Weights are summed in hash order, here and for each pair below, so a
    // pair that covers a whole document scores exactly 1 on every run.
    let totals: Vec<(u32, f64)> = occurrences
        .iter()
        .map(|counts| {
            let mut counts: Vec<(&u64, &u32)> = counts.iter().collect();
            counts.sort_unstable_by_key(|&(h, _)| *h);
            counts
                .into_iter()
                .filter(|(h, _)| !ignored.contains(h))
                .fold((0, 0.0), |(count, weighted), (h, &m)| {
                    (count + m, weighted + weight(h) * f64::from(m))
                })
        })
        .collect();

    // Accumulate a row at a time. Even when thousands of versions have the
    // same fingerprints, no quadratic map of pairs lives in the WASM heap.
    let mut index: HashMap<u64, Vec<(usize, u32)>> = HashMap::new();
    let mut covered: Vec<Covered> = (0..members.len()).map(|_| Covered::default()).collect();
    let mut touched = Vec::new();
    for (a, counts) in occurrences.iter().enumerate() {
        if short[a] && options.short_min_similarity.is_none() {
            continue;
        }
        let mut hashes: Vec<_> = counts
            .iter()
            .filter(|(h, _)| !ignored.contains(h))
            .collect();
        hashes.sort_unstable_by_key(|&(h, _)| *h);
        for (hash, &on_a) in hashes {
            let w = weight(hash);
            let earlier = index.entry(*hash).or_default();
            for &(b, on_b) in earlier.iter() {
                if documents[members[a]].user_id == documents[members[b]].user_id {
                    continue;
                }
                let entry = &mut covered[b];
                if entry.count[0] == 0 {
                    touched.push(b);
                }
                entry.count[0] += on_b;
                entry.count[1] += on_a;
                entry.weight[0] += w * f64::from(on_b);
                entry.weight[1] += w * f64::from(on_a);
            }
            earlier.push((a, on_a));
        }
        for b in touched.drain(..) {
            let cov = std::mem::take(&mut covered[b]);
            let similarity = (cov.weight[0] / totals[b].1)
                .max(cov.weight[1] / totals[a].1)
                .min(1.0);
            if !short[a] && !short[b] {
                field.offer(
                    documents[members[a]].user_id,
                    documents[members[b]].user_id,
                    similarity,
                );
            }
            if similarity < options.min_similarity
                || ((short[a] || short[b])
                    && options
                        .short_min_similarity
                        .is_none_or(|floor| similarity < floor))
            {
                continue;
            }
            out.push(Candidate {
                left: members[b],
                right: members[a],
                similarity,
                overlap: cov.count[0].min(cov.count[1]),
                left_total: totals[b].0,
                right_total: totals[a].0,
            });
        }
        if out.len() > options.max_pairs.saturating_mul(2) {
            strongest(out, documents, options.max_pairs);
        }
    }
    ignored
}

/// Runs of fingerprints shared in order by both documents, longest first.
pub(crate) fn fragments(
    left: &[Fingerprint],
    right: &[Fingerprint],
    ignored: &HashSet<u64>,
) -> Vec<Fragment> {
    let mut positions: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, fp) in left.iter().enumerate() {
        if !ignored.contains(&fp.hash) {
            positions.entry(fp.hash).or_default().push(i);
        }
    }
    // Matched (left, right) ordinals, grouped by diagonal.
    let mut diagonals: HashMap<i64, Vec<usize>> = HashMap::new();
    for (j, fp) in right.iter().enumerate() {
        if let Some(lefts) = positions.get(&fp.hash) {
            for &i in lefts.iter().take(MAX_OCCURRENCE_MATCHES) {
                diagonals.entry(i as i64 - j as i64).or_default().push(i);
            }
        }
    }
    let mut out = Vec::new();
    for (diagonal, mut lefts) in diagonals {
        lefts.sort_unstable();
        lefts.dedup();
        let mut run_start = lefts[0];
        let mut prev = lefts[0];
        for &i in lefts[1..].iter().chain(std::iter::once(&usize::MAX)) {
            if i == prev + 1 {
                prev = i;
                continue;
            }
            let (ls, le) = (run_start, prev);
            let (rs, re) = (
                (ls as i64 - diagonal) as usize,
                (le as i64 - diagonal) as usize,
            );
            out.push(Fragment {
                left: [left[ls].start.row + 1, left[le].end.row + 1],
                right: [right[rs].start.row + 1, right[re].end.row + 1],
                left_span: span(left[ls].start, left[le].end),
                right_span: span(right[rs].start, right[re].end),
                length: u32::try_from(le - ls + 1).unwrap_or(u32::MAX),
            });
            run_start = i;
            prev = i;
        }
    }
    out.sort_by(|a, b| b.length.cmp(&a.length).then(a.left.cmp(&b.left)));
    // A run whose lines on both sides already lie inside a longer run shows
    // nothing new: the same lines reached by another diagonal, or a stray
    // fingerprint inside a matched block. Listing it again only adds noise.
    let mut kept: Vec<Fragment> = Vec::new();
    for fragment in out {
        if kept.len() == MAX_FRAGMENTS {
            break;
        }
        if !kept.iter().any(|k| k.covers(&fragment)) {
            kept.push(fragment);
        }
    }
    kept
}

fn span(start: Point, end: Point) -> [u32; 4] {
    [start.row, start.column, end.row, end.column]
}

impl Fragment {
    /// Whether `other`'s spans lie within this fragment's on both sides.
    fn covers(&self, other: &Fragment) -> bool {
        let within = |outer: [u32; 4], inner: [u32; 4]| {
            (outer[0], outer[1]) <= (inner[0], inner[1])
                && (inner[2], inner[3]) <= (outer[2], outer[3])
        };
        within(self.left_span, other.left_span) && within(self.right_span, other.right_span)
    }
}

/// Groups of documents connected by pairs at or above `threshold`: the
/// clusters of Dolos's report. Each group lists document indexes, sorted;
/// groups come largest first.
pub fn clusters(pairs: &[(usize, usize, f64)], threshold: f64) -> Vec<Vec<usize>> {
    let mut parent: HashMap<usize, usize> = HashMap::new();
    fn find(parent: &mut HashMap<usize, usize>, x: usize) -> usize {
        let mut root = x;
        while let Some(&p) = parent.get(&root) {
            if p == root {
                break;
            }
            root = p;
        }
        let mut node = x;
        while node != root {
            let next = parent[&node];
            parent.insert(node, root);
            node = next;
        }
        root
    }
    for &(a, b, similarity) in pairs {
        if similarity < threshold {
            continue;
        }
        parent.entry(a).or_insert(a);
        parent.entry(b).or_insert(b);
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra != rb {
            parent.insert(ra.max(rb), ra.min(rb));
        }
    }
    let nodes: Vec<usize> = parent.keys().copied().collect();
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for node in nodes {
        let root = find(&mut parent, node);
        groups.entry(root).or_default().push(node);
    }
    let mut out: Vec<Vec<usize>> = groups
        .into_values()
        .map(|mut g| {
            g.sort_unstable();
            g
        })
        .collect();
    out.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn analyze(docs: &[Document], opts: &Options) -> Vec<PairResult> {
        let mut docs = docs.to_vec();
        for (i, doc) in docs.iter_mut().enumerate() {
            doc.user_id = i as i32;
        }
        super::analyze(&docs, opts).pairs
    }

    fn doc(grammar: Grammar, source: &str) -> Document {
        Document::parse(0, grammar, source, &Options::default())
    }

    const ORIGINAL: &str = r#"
#include <bits/stdc++.h>
using namespace std;
int main() {
    int n; cin >> n;
    vector<long long> a(n);
    for (auto &x : a) cin >> x;
    sort(a.begin(), a.end());
    long long best = 0, sum = 0;
    for (int i = 0; i < n; i++) {
        sum += a[i];
        if (sum > best) best = sum;
        if (sum < 0) sum = 0;
    }
    map<long long, int> seen;
    for (int i = 0; i < n; i++) {
        seen[a[i]]++;
        if (seen[a[i]] > 2) best -= a[i];
    }
    cout << best << endl;
    return 0;
}
"#;

    // ORIGINAL with every name changed, comments added and reformatted.
    const DISGUISED: &str = r#"
#include <bits/stdc++.h>
using namespace std;
// my own solution
int main()
{
    int count;
    cin >> count;
    vector<long long> values(count);
    for (auto &v : values)
        cin >> v;
    sort(values.begin(), values.end());
    long long answer = 0, running = 0;
    for (int j = 0; j < count; j++)
    {
        running += values[j];
        if (running > answer) answer = running;
        if (running < 0) running = 0;
    }
    map<long long, int> freq;
    for (int j = 0; j < count; j++)
    {
        freq[values[j]]++;
        if (freq[values[j]] > 2) answer -= values[j];
    }
    cout << answer << endl;
    return 0;
}
"#;

    const UNRELATED: &str = r#"
#include <cstdio>
int gcd(int a, int b) { return b == 0 ? a : gcd(b, a % b); }
int main() {
    int t;
    scanf("%d", &t);
    while (t--) {
        int x, y;
        scanf("%d %d", &x, &y);
        printf("%d\n", gcd(x, y) * 2 + (x ^ y));
    }
}
"#;

    #[test]
    fn a_disguised_copy_is_found_and_an_unrelated_solution_is_not() {
        let docs = vec![
            doc(Grammar::Cpp, ORIGINAL),
            doc(Grammar::Cpp, DISGUISED),
            doc(Grammar::Cpp, UNRELATED),
        ];
        let pairs = analyze(
            &docs,
            &Options {
                min_similarity: 0.0,
                ..Options::default()
            },
        );
        let copy = pairs
            .iter()
            .find(|p| (p.left, p.right) == (0, 1))
            .expect("the copy is reported");
        assert!(copy.similarity > 0.95, "similarity {}", copy.similarity);
        assert!(copy.longest > 5);
        assert!(!copy.fragments.is_empty());
        assert!(copy.fragments[0].left[0] >= 2);
        for p in pairs.iter().filter(|p| p.right == 2) {
            assert!(p.similarity < 0.3, "unrelated similarity {}", p.similarity);
        }
    }

    /// A longer program of the contestant's own, which ORIGINAL is pasted into.
    const OWN_CODE: &str = r#"
#include <string>
#include <map>
std::map<std::string, int> tally(const std::vector<std::string> &words) {
    std::map<std::string, int> seen;
    for (const auto &w : words) {
        if (w.empty()) continue;
        seen[w] += 1;
    }
    return seen;
}
struct Fenwick {
    std::vector<long long> tree;
    explicit Fenwick(int n) : tree(n + 1, 0) {}
    void add(int i, long long v) {
        for (; i < (int)tree.size(); i += i & -i) tree[i] += v;
    }
    long long sum(int i) const {
        long long s = 0;
        for (; i > 0; i -= i & -i) s += tree[i];
        return s;
    }
};
double mean_of(const std::vector<int> &xs) {
    if (xs.empty()) return 0.0;
    double total = 0;
    for (int x : xs) total += x;
    return total / xs.size();
}
"#;

    #[test]
    fn a_program_pasted_into_a_longer_one_is_found() {
        let docs = vec![
            doc(Grammar::Cpp, ORIGINAL),
            doc(Grammar::Cpp, &format!("{OWN_CODE}{ORIGINAL}")),
            doc(Grammar::Cpp, UNRELATED),
        ];
        let pairs = analyze(
            &docs,
            &Options {
                min_similarity: 0.0,
                ..Options::default()
            },
        );
        let pasted = pairs
            .iter()
            .find(|p| (p.left, p.right) == (0, 1))
            .expect("the pasted copy is reported");
        // All of ORIGINAL is in the longer program, though it is under half
        // of that program.
        assert!(pasted.right_total > 2 * pasted.overlap, "{pasted:?}");
        assert!(pasted.similarity > 0.95, "similarity {}", pasted.similarity);
    }

    #[test]
    fn the_chance_threshold_follows_the_fields_fall_off() {
        // 200 scores falling off exponentially from 0.2 with scale 0.05.
        let field: Vec<f64> = (0..200)
            .map(|i| 0.2 + 0.05 * (200.0 / (f64::from(i) + 0.5)).ln())
            .collect();
        let one = chance_threshold(&field, 1.0).expect("200 pairs fit");
        let base = field[199];
        assert!((one - (base + 0.05 * 200f64.ln())).abs() < 0.01, "{one}");
        // Expecting more chance pairs lowers it.
        assert!(chance_threshold(&field, 3.0).unwrap() < one);

        // Copied pairs at the top do not move it.
        let mut copied = field.clone();
        for score in copied.iter_mut().take(8) {
            *score = 1.0;
        }
        assert_eq!(chance_threshold(&copied, 1.0), Some(one));

        // Too few pairs, or pairs all alike, give no threshold.
        assert_eq!(chance_threshold(&field[..19], 1.0), None);
        assert_eq!(chance_threshold(&[1.0; 200], 1.0), None);
    }

    #[test]
    fn the_field_holds_each_pair_of_contestants_once() {
        let mut docs = vec![
            doc(Grammar::Cpp, ORIGINAL),
            doc(Grammar::Cpp, &format!("{OWN_CODE}{ORIGINAL}")),
            doc(Grammar::Cpp, ORIGINAL),
        ];
        // Two versions by contestant 1 and one by contestant 2.
        for (doc, user) in docs.iter_mut().zip([1, 1, 2]) {
            doc.user_id = user;
        }
        let analysis = super::analyze(&docs, &Options::default());
        assert_eq!(analysis.field, vec![1.0]);
    }

    #[test]
    fn documents_of_different_grammars_are_never_paired() {
        let docs = vec![doc(Grammar::Cpp, ORIGINAL), doc(Grammar::Java, ORIGINAL)];
        assert!(
            analyze(
                &docs,
                &Options {
                    min_similarity: 0.0,
                    ..Options::default()
                }
            )
            .is_empty()
        );
    }

    #[test]
    fn only_the_most_similar_pairs_are_kept_and_they_keep_their_matches() {
        let docs = vec![
            doc(Grammar::Cpp, ORIGINAL),
            doc(Grammar::Cpp, ORIGINAL),
            doc(Grammar::Cpp, DISGUISED),
        ];
        let options = Options {
            max_pairs: 1,
            ..Options::default()
        };
        let pairs = analyze(&docs, &options);
        assert_eq!(pairs.len(), 1);
        assert_eq!((pairs[0].left, pairs[0].right), (0, 1));
        assert!(!pairs[0].fragments.is_empty());
        assert!(pairs[0].longest > 0);
    }

    #[test]
    fn revisions_share_one_vote_and_one_pair_per_contestant() {
        let mut docs: Vec<_> = (0..12).map(|_| doc(Grammar::Cpp, ORIGINAL)).collect();
        docs[10].user_id = 1;
        docs[11].user_id = 2;
        let opts = Options {
            common_fraction: 0.2,
            max_pairs: 3,
            ..Options::default()
        };
        let pairs = super::analyze(&docs, &opts).pairs;
        assert_eq!(pairs.len(), 3);
        let owners: HashSet<_> = pairs
            .iter()
            .map(|p| (docs[p.left].user_id, docs[p.right].user_id))
            .collect();
        assert_eq!(owners, HashSet::from([(0, 1), (0, 2), (1, 2)]));
    }

    #[test]
    fn common_passages_have_one_example_and_count_independent_users() {
        let docs: Vec<_> = (0..12)
            .map(|i| Document::parse(i.min(10), Grammar::Cpp, ORIGINAL, &Options::default()))
            .collect();
        let result = super::analyze(
            &docs,
            &Options {
                common_fraction: 0.2,
                ..Options::default()
            },
        );
        assert!(result.pairs.is_empty());
        assert_eq!(result.shared.len(), 1);
        let sample = &result.shared[0];
        assert_eq!(sample.holders, 11);
        assert_eq!(sample.shared_by, (0..11).collect::<Vec<_>>());
        assert!(sample.first_line < sample.last_line);
    }

    #[test]
    fn identical_documents_are_fully_similar() {
        let docs = vec![doc(Grammar::Cpp, ORIGINAL), doc(Grammar::Cpp, ORIGINAL)];
        let pairs = analyze(&docs, &Options::default());
        assert_eq!(pairs.len(), 1);
        assert!((pairs[0].similarity - 1.0).abs() < 1e-9);
        assert_eq!(pairs[0].left_total, pairs[0].right_total);
    }

    #[test]
    fn a_copy_shared_by_most_contestants_is_still_found_by_default() {
        // Seven of twelve contestants hand in the same program in disguise:
        // the ring is over half the field, and must not vanish as boilerplate.
        let mut docs: Vec<Document> = (0..7)
            .map(|i| doc(Grammar::Cpp, if i % 2 == 0 { ORIGINAL } else { DISGUISED }))
            .collect();
        docs.extend((0..5).map(|_| doc(Grammar::Cpp, UNRELATED)));
        let pairs = analyze(&docs, &Options::default());
        let ring = pairs
            .iter()
            .filter(|p| p.left < 7 && p.right < 7 && p.similarity >= 0.75)
            .count();
        assert_eq!(ring, 21, "every pair of the seven copies is flagged");
    }

    #[test]
    fn boilerplate_shared_by_most_documents_is_ignored() {
        // Twelve documents that share only a long common prefix: with
        // boilerplate ignored they are not similar.
        let prefix = ORIGINAL;
        let docs: Vec<Document> = (0..12)
            .map(|i| {
                let mut body = String::from(prefix);
                for k in 0..=i {
                    body.push_str(&format!(
                        "int f{k}(int x) {{ if (x > {k}) {{ while (x % {k} == 1) x /= 3; }} return x * {k}; }}\n"
                    ));
                }
                doc(Grammar::Text, &body)
            })
            .collect();
        let with = analyze(
            &docs,
            &Options {
                common_fraction: 1.0,
                min_distinct: 0,
                min_similarity: 0.0,
                ..Options::default()
            },
        );
        let without = analyze(
            &docs,
            &Options {
                common_fraction: 0.5,
                min_distinct: 0,
                min_similarity: 0.0,
                ..Options::default()
            },
        );
        let max = |pairs: &[PairResult], a, b| {
            pairs
                .iter()
                .find(|p| (p.left, p.right) == (a, b))
                .map_or(0.0, |p| p.similarity)
        };
        assert!(max(&with, 0, 11) > max(&without, 0, 11));
    }

    #[test]
    fn a_program_too_short_to_judge_is_not_compared() {
        // Two people writing the one obvious program for a tiny problem are
        // as alike as a copy: nothing is reported. Longer copies still are.
        let tiny = "n = int(input())\nvals = list(map(int, input().split()))\nprint(sum(vals) - min(vals))\n";
        let docs = vec![
            doc(Grammar::Python, tiny),
            doc(Grammar::Python, tiny),
            doc(Grammar::Cpp, ORIGINAL),
            doc(Grammar::Cpp, DISGUISED),
        ];
        let pairs = analyze(&docs, &Options::default());
        assert!(!pairs.iter().any(|p| p.left == 0), "{pairs:?}");
        assert!(pairs.iter().any(|p| (p.left, p.right) == (2, 3)));

        let unguarded = analyze(
            &docs,
            &Options {
                min_distinct: 0,
                ..Options::default()
            },
        );
        assert!(unguarded.iter().any(|p| (p.left, p.right) == (0, 1)));
    }

    #[test]
    fn short_programs_are_reported_only_when_near_identical() {
        let tiny = "n = int(input())\nvals = list(map(int, input().split()))\nprint(sum(vals) - min(vals))\n";
        let other = "n = int(input())\nvals = list(map(int, input().split()))\nvals.sort()\nprint(vals[-1] * n - vals[0])\n";
        let docs = vec![
            doc(Grammar::Python, tiny),
            doc(Grammar::Python, tiny),
            doc(Grammar::Python, other),
        ];
        let options = Options {
            short_min_similarity: Some(0.95),
            min_similarity: 0.0,
            ..Options::default()
        };
        let pairs = analyze(&docs, &options);
        let copy = pairs
            .iter()
            .find(|p| (p.left, p.right) == (0, 1))
            .expect("the identical short copy is reported");
        assert!(copy.similarity >= 0.95);
        assert!(pairs.iter().all(|p| p.similarity >= 0.95), "{pairs:?}");
    }

    #[test]
    fn a_small_ring_is_never_read_as_shared_code() {
        // Three of twelve contestants share a program: past a 20% share, but
        // ten or fewer holders are never boilerplate, so the ring is found.
        let mut docs: Vec<Document> = (0..3).map(|_| doc(Grammar::Cpp, ORIGINAL)).collect();
        docs.extend((0..9).map(|i| {
            let mut body = String::from(UNRELATED);
            for k in 0..=i {
                body.push_str(&format!(
                    "int g{k}(int x) {{ return x > {k} ? g{k}(x - 2) * {k} : x; }}\n"
                ));
            }
            doc(Grammar::Cpp, &body)
        }));
        let pairs = analyze(
            &docs,
            &Options {
                common_fraction: 0.2,
                min_distinct: 0,
                ..Options::default()
            },
        );
        let ring = pairs
            .iter()
            .filter(|p| p.right < 3 && p.similarity > 0.95)
            .count();
        assert_eq!(ring, 3, "{pairs:?}");
    }

    fn fp(hash: u64, row: u32) -> Fingerprint {
        let at = Point { row, column: 0 };
        Fingerprint {
            hash,
            start: at,
            end: at,
        }
    }

    #[test]
    fn matches_on_one_line_keep_their_own_spans() {
        // A program written on one line: every match sits on line 1, and
        // the spans are what tell two of them apart.
        let at = |column: u32| Point { row: 0, column };
        let print = |hash: u64, column: u32| Fingerprint {
            hash,
            start: at(column),
            end: at(column + 5),
        };
        let left = vec![print(1, 0), print(2, 10), print(9, 40), print(5, 60)];
        let right = vec![print(5, 0), print(1, 30), print(2, 40)];

        let found = fragments(&left, &right, &HashSet::new());
        let spans: Vec<_> = found.iter().map(|f| (f.left_span, f.right_span)).collect();
        assert_eq!(
            spans,
            vec![
                ([0, 0, 0, 15], [0, 30, 0, 45]),
                ([0, 60, 0, 65], [0, 0, 0, 5]),
            ],
            "{found:?}"
        );
        assert!(found.iter().all(|f| f.left == [1, 1] && f.right == [1, 1]));
    }

    #[test]
    fn a_match_inside_a_longer_match_is_not_listed_again() {
        // Rows 0..9 match in order on both sides. Hashes 7 and 8 also sit
        // on row 20 of each side in swapped order, so each forms its own
        // one-fingerprint run over the same lines; and hash 3 recurs on the
        // right at row 4, a stray match inside the long run's lines.
        let mut left: Vec<Fingerprint> = (0..10).map(|r| fp(100 + u64::from(r), r)).collect();
        let mut right = left.clone();
        right.insert(5, fp(103, 4));
        left.extend([fp(7, 20), fp(8, 20)]);
        right.extend([fp(8, 20), fp(7, 20)]);

        let found = fragments(&left, &right, &HashSet::new());
        let ranges: Vec<_> = found.iter().map(|f| (f.left, f.right)).collect();
        assert_eq!(
            ranges,
            vec![([1, 5], [1, 5]), ([6, 10], [6, 10]), ([21, 21], [21, 21])],
            "{found:?}"
        );
    }

    #[test]
    fn winnowing_keeps_at_least_one_fingerprint_per_window() {
        let tokens: Vec<Token> = (0..200u64)
            .map(|i| Token {
                hash: i.wrapping_mul(2_654_435_761) % 97,
                at: Point {
                    row: i as u32,
                    column: 0,
                },
            })
            .collect();
        let fps = fingerprints(&tokens, 5, 4);
        assert!(!fps.is_empty());
        // Any 4 consecutive k-grams contain a selected one: consecutive
        // selections are never more than a window apart.
        let rows: Vec<u32> = fps.iter().map(|f| f.start.row).collect();
        for w in rows.windows(2) {
            assert!(w[1] > w[0] && w[1] - w[0] <= 4, "{w:?}");
        }
    }

    #[test]
    fn short_documents_have_no_fingerprints() {
        let tokens = crate::engine::tokenize(Grammar::Cpp, "int x;");
        assert!(fingerprints(&tokens, DEFAULT_KGRAM, DEFAULT_WINDOW).is_empty());
    }

    #[test]
    fn clusters_join_documents_through_shared_partners() {
        let pairs = [(0, 1, 0.9), (1, 2, 0.8), (3, 4, 0.95), (2, 5, 0.2)];
        assert_eq!(clusters(&pairs, 0.75), vec![vec![0, 1, 2], vec![3, 4]]);
        assert_eq!(clusters(&pairs, 0.85), vec![vec![0, 1], vec![3, 4]]);
    }
}
