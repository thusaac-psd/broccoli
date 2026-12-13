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

/// A fingerprint held by this many documents or fewer is never shared
/// boilerplate, whatever share of the group that is: a ring of copiers in a
/// small contest must not read as starter code.
pub const COMMON_MIN_HOLDERS: usize = 10;

/// Documents with fewer distinct fingerprints than this, about 17 non-blank
/// lines, are not compared. Independent solutions to a short problem are as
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
    /// The share of documents above which a fingerprint is ignored, 0..=1,
    /// once more than [`COMMON_MIN_HOLDERS`] documents hold it.
    pub common_fraction: f64,
    /// Documents with fewer distinct fingerprints are short: not compared,
    /// unless `short_min_similarity` says how alike they must be.
    pub min_distinct: usize,
    /// When set, a pair with a short document is reported only at or above
    /// this similarity, 0..=1: near-identical copies of a short program,
    /// while the many independent solutions that merely look alike stay out.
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

/// One program to compare: a contestant's submission, or a reference
/// solution such as one an AI model wrote for the problem.
#[derive(Debug, Clone)]
pub struct Document {
    pub grammar: Grammar,
    pub tokens: Vec<Token>,
    /// A reference is matched against every contestant but never against
    /// another reference, and it never counts towards how common a
    /// fingerprint is: ten AI solutions that agree must not make their code
    /// look like the contest's starter code.
    pub reference: bool,
}

impl Document {
    pub fn submission(grammar: Grammar, tokens: Vec<Token>) -> Self {
        Self {
            grammar,
            tokens,
            reference: false,
        }
    }

    pub fn reference(grammar: Grammar, tokens: Vec<Token>) -> Self {
        Self {
            grammar,
            tokens,
            reference: true,
        }
    }
}

/// What a check finds: pairs of contestants, and each contestant's closest
/// reference.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Analysis {
    /// Pairs of submissions, most similar first.
    pub pairs: Vec<PairResult>,
    /// At most one per submission: its most similar reference, with the
    /// submission on the left and the reference on the right. Most similar
    /// first.
    pub reference_matches: Vec<PairResult>,
}

/// A kept k-gram: its hash and the source span its tokens cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint {
    pub hash: u64,
    pub start: Point,
    pub end: Point,
}

/// A matched region: one-based, inclusive line ranges on each side and its
/// length in fingerprints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Fragment {
    pub left: [u32; 2],
    pub right: [u32; 2],
    pub length: u32,
}

/// A reported pair, as indexes into the analysed documents: `left < right`
/// for two submissions, the submission on the left for a reference match.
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

/// Compare every two documents of the same grammar and report the pairs at
/// or above `options.min_similarity`, most similar first, and each
/// submission's closest reference at or above it.
pub fn analyze(documents: &[Document], options: &Options) -> Analysis {
    let prints: Vec<Vec<Fingerprint>> = documents
        .iter()
        .map(|d| fingerprints(&d.tokens, options.kgram, options.window))
        .collect();

    let mut groups: HashMap<Grammar, Vec<usize>> = HashMap::new();
    for (i, d) in documents.iter().enumerate() {
        groups.entry(d.grammar).or_default().push(i);
    }

    // Score every pair first and keep the top `max_pairs`; only the kept
    // pairs pay for their fragments.
    let mut ignored: Vec<HashSet<u64>> = Vec::new();
    let mut candidates: Vec<Candidate> = Vec::new();
    for members in groups.values() {
        let group = ignored.len();
        ignored.push(compare_group(
            members,
            documents,
            &prints,
            options,
            group,
            &mut candidates,
        ));
    }
    let by_similarity = |a: &Candidate, b: &Candidate| {
        b.similarity
            .total_cmp(&a.similarity)
            .then((a.left, a.right).cmp(&(b.left, b.right)))
    };
    let (mut matches, mut candidates): (Vec<Candidate>, Vec<Candidate>) =
        candidates.into_iter().partition(|c| c.reference);
    candidates.sort_by(by_similarity);
    candidates.truncate(options.max_pairs);
    // Each submission keeps only its closest reference: the list answers
    // "which contestants handed in AI code", once per contestant.
    matches.sort_by(by_similarity);
    let mut seen = HashSet::new();
    matches.retain(|c| seen.insert(c.left));

    let finish = |candidates: Vec<Candidate>| {
        let mut results: Vec<PairResult> = candidates
            .into_iter()
            .map(|c| {
                let fragments = fragments(&prints[c.left], &prints[c.right], &ignored[c.group]);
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
        results
    };
    Analysis {
        pairs: finish(candidates),
        reference_matches: finish(matches),
    }
}

/// A scored pair whose fragments are not computed yet.
struct Candidate {
    left: usize,
    right: usize,
    similarity: f64,
    overlap: u32,
    left_total: u32,
    right_total: u32,
    /// The grammar group, whose ignored fingerprints its fragments skip.
    group: usize,
    /// A submission (left) and a reference (right).
    reference: bool,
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
    prints: &[Vec<Fingerprint>],
    options: &Options,
    group: usize,
    out: &mut Vec<Candidate>,
) -> HashSet<u64> {
    if members.len() < 2 {
        return HashSet::new();
    }
    let is_reference: Vec<bool> = members.iter().map(|&d| documents[d].reference).collect();
    let submissions = is_reference.iter().filter(|r| !**r).count();
    // Occurrences of each hash per document; how many submissions hold it.
    let mut occurrences: Vec<HashMap<u64, u32>> = Vec::with_capacity(members.len());
    let mut doc_freq: HashMap<u64, u32> = HashMap::new();
    for (local, &doc) in members.iter().enumerate() {
        let mut counts: HashMap<u64, u32> = HashMap::new();
        for fp in &prints[doc] {
            *counts.entry(fp.hash).or_default() += 1;
        }
        if !is_reference[local] {
            for hash in counts.keys() {
                *doc_freq.entry(*hash).or_default() += 1;
            }
        }
        occurrences.push(counts);
    }
    // Shared code is measured over every submission, short ones included.
    let limit = (options.common_fraction * submissions as f64).max(COMMON_MIN_HOLDERS as f64);
    let ignored: HashSet<u64> = doc_freq
        .iter()
        .filter(|&(_, &n)| f64::from(n) > limit)
        .map(|(h, _)| *h)
        .collect();
    let short: Vec<bool> = occurrences
        .iter()
        .map(|counts| counts.len() < options.min_distinct)
        .collect();

    // A fingerprint counts by how rare it is: ln((n + 1) / holders), with
    // both floored at COMMON_MIN_HOLDERS so that in a small contest, where
    // rarity says nothing, every fingerprint counts the same.
    let floor = COMMON_MIN_HOLDERS as f64;
    let n = (submissions as f64).max(floor);
    let weight = |hash: &u64| {
        let holders = doc_freq.get(hash).copied().unwrap_or(0);
        ((n + 1.0) / f64::from(holders).max(floor)).ln()
    };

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

    // Inverted index, then one pass that sums each pair's covered counts:
    // a pair covers, on each side, every occurrence of a hash both hold.
    let mut index: HashMap<u64, Vec<usize>> = HashMap::new();
    for (local, counts) in occurrences.iter().enumerate() {
        if short[local] && options.short_min_similarity.is_none() {
            continue;
        }
        for hash in counts.keys() {
            if !ignored.contains(hash) {
                index.entry(*hash).or_default().push(local);
            }
        }
    }
    let mut index: Vec<(u64, Vec<usize>)> = index.into_iter().collect();
    index.sort_unstable_by_key(|&(h, _)| h);
    let mut covered: HashMap<(usize, usize), Covered> = HashMap::new();
    for (hash, holders) in &index {
        if holders.len() < 2 {
            continue;
        }
        let w = weight(hash);
        for (x, &a) in holders.iter().enumerate() {
            for &b in &holders[x + 1..] {
                if is_reference[a] && is_reference[b] {
                    continue;
                }
                let (a, b) = if a < b { (a, b) } else { (b, a) };
                let (on_a, on_b) = (occurrences[a][hash], occurrences[b][hash]);
                let entry = covered.entry((a, b)).or_default();
                entry.count[0] += on_a;
                entry.count[1] += on_b;
                entry.weight[0] += w * f64::from(on_a);
                entry.weight[1] += w * f64::from(on_b);
            }
        }
    }

    for ((a, b), cov) in covered {
        let share = |covered: f64, total: f64| if total > 0.0 { covered / total } else { 0.0 };
        let similarity = share(cov.weight[0], totals[a].1)
            .max(share(cov.weight[1], totals[b].1))
            .min(1.0);
        if similarity < options.min_similarity {
            continue;
        }
        if (short[a] || short[b])
            && options
                .short_min_similarity
                .is_none_or(|floor| similarity < floor)
        {
            continue;
        }
        let reference = is_reference[a] || is_reference[b];
        let (left, right) = (members[a], members[b]);
        // A submission and a reference: the submission on the left. Two
        // submissions: the lower index on the left.
        let swap = if reference {
            is_reference[a]
        } else {
            right < left
        };
        let (left, right, left_total, right_total) = if swap {
            (right, left, totals[b].0, totals[a].0)
        } else {
            (left, right, totals[a].0, totals[b].0)
        };
        out.push(Candidate {
            left,
            right,
            similarity,
            overlap: cov.count[0].min(cov.count[1]),
            left_total,
            right_total,
            group,
            reference,
        });
    }
    ignored
}

/// Runs of fingerprints shared in order by both documents, longest first.
fn fragments(left: &[Fingerprint], right: &[Fingerprint], ignored: &HashSet<u64>) -> Vec<Fragment> {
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

impl Fragment {
    /// Whether `other`'s lines lie within this fragment's on both sides.
    fn covers(&self, other: &Fragment) -> bool {
        let within =
            |outer: [u32; 2], inner: [u32; 2]| outer[0] <= inner[0] && inner[1] <= outer[1];
        within(self.left, other.left) && within(self.right, other.right)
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
    use crate::engine::tokenize::tokenize;

    fn doc(grammar: Grammar, source: &str) -> Document {
        Document::submission(grammar, tokenize(grammar, source))
    }

    fn reference(grammar: Grammar, source: &str) -> Document {
        Document::reference(grammar, tokenize(grammar, source))
    }

    fn pairs_of(documents: &[Document], options: &Options) -> Vec<PairResult> {
        analyze(documents, options).pairs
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
        let pairs = pairs_of(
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
        let pairs = pairs_of(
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
    fn documents_of_different_grammars_are_never_paired() {
        let docs = vec![doc(Grammar::Cpp, ORIGINAL), doc(Grammar::Java, ORIGINAL)];
        assert!(
            pairs_of(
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
        let pairs = pairs_of(&docs, &options);
        assert_eq!(pairs.len(), 1);
        assert_eq!((pairs[0].left, pairs[0].right), (0, 1));
        assert!(!pairs[0].fragments.is_empty());
        assert!(pairs[0].longest > 0);
    }

    #[test]
    fn identical_documents_are_fully_similar() {
        let docs = vec![doc(Grammar::Cpp, ORIGINAL), doc(Grammar::Cpp, ORIGINAL)];
        let pairs = pairs_of(&docs, &Options::default());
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
        let pairs = pairs_of(&docs, &Options::default());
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
        let with = pairs_of(
            &docs,
            &Options {
                common_fraction: 1.0,
                min_distinct: 0,
                min_similarity: 0.0,
                ..Options::default()
            },
        );
        let without = pairs_of(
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
        let pairs = pairs_of(&docs, &Options::default());
        assert!(!pairs.iter().any(|p| p.left == 0), "{pairs:?}");
        assert!(pairs.iter().any(|p| (p.left, p.right) == (2, 3)));

        let unguarded = pairs_of(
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
        let pairs = pairs_of(&docs, &options);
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
        let pairs = pairs_of(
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
        let tokens = tokenize(Grammar::Cpp, "int x;");
        assert!(fingerprints(&tokens, DEFAULT_KGRAM, DEFAULT_WINDOW).is_empty());
    }

    #[test]
    fn a_submission_that_matches_a_reference_is_reported_against_it() {
        // An AI wrote ORIGINAL; one contestant handed it in disguised, one
        // wrote something else. The reference never pairs with itself.
        let docs = vec![
            doc(Grammar::Cpp, DISGUISED),
            doc(Grammar::Cpp, UNRELATED),
            reference(Grammar::Cpp, ORIGINAL),
            reference(Grammar::Cpp, ORIGINAL),
        ];
        let found = analyze(
            &docs,
            &Options {
                min_distinct: 0,
                min_similarity: 0.0,
                ..Options::default()
            },
        );
        assert!(found.pairs.iter().all(|p| p.left < 2 && p.right < 2));
        let best = &found.reference_matches[0];
        assert_eq!(best.left, 0, "the submission is on the left");
        assert_eq!(best.right, 2, "the first of two equal references");
        assert!(best.similarity > 0.95, "similarity {}", best.similarity);
        assert!(!best.fragments.is_empty());
        assert!(
            found
                .reference_matches
                .iter()
                .filter(|m| m.left == 0)
                .count()
                == 1,
            "one match per submission"
        );
        assert!(
            found
                .reference_matches
                .iter()
                .all(|m| m.left != 1 || m.similarity < 0.3)
        );
    }

    #[test]
    fn references_never_make_code_look_shared() {
        // Twelve references of the same program next to two contestants who
        // copied it: were references counted, the program would pass for
        // starter code and the contestants' pair would vanish.
        let mut docs = vec![doc(Grammar::Cpp, ORIGINAL), doc(Grammar::Cpp, DISGUISED)];
        docs.extend((0..12).map(|_| reference(Grammar::Cpp, ORIGINAL)));
        let found = analyze(
            &docs,
            &Options {
                common_fraction: 0.2,
                ..Options::default()
            },
        );
        let pair = found
            .pairs
            .iter()
            .find(|p| (p.left, p.right) == (0, 1))
            .expect("the copy is still reported");
        assert!(pair.similarity > 0.95);
        assert_eq!(found.reference_matches.len(), 2);
    }

    #[test]
    fn a_reference_in_another_language_is_not_compared() {
        let docs = vec![
            doc(Grammar::Cpp, ORIGINAL),
            reference(Grammar::Python, ORIGINAL),
        ];
        let found = analyze(
            &docs,
            &Options {
                min_distinct: 0,
                min_similarity: 0.0,
                ..Options::default()
            },
        );
        assert!(found.reference_matches.is_empty());
    }

    #[test]
    fn clusters_join_documents_through_shared_partners() {
        let pairs = [(0, 1, 0.9), (1, 2, 0.8), (3, 4, 0.95), (2, 5, 0.2)];
        assert_eq!(clusters(&pairs, 0.75), vec![vec![0, 1, 2], vec![3, 4]]);
        assert_eq!(clusters(&pairs, 0.85), vec![vec![0, 1], vec![3, 4]]);
    }
}
