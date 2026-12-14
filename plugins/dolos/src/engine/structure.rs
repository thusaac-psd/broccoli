//! How much the structure of a program looks like a problem's AI references.
//!
//! Models asked for the same problem write the same shapes of code, whichever
//! model it is: the same loop around the same call, the same guard before the
//! same read. A problem's accepted submissions show which shapes people write
//! for it. A shape is a short run of a program's syntax-tree tokens, so it
//! holds no name and no layout. Each problem is scored on its own, from its
//! references against its accepted submissions, on the shapes common to
//! either side. The fit is repeated on resampled programs and a submission
//! keeps its lowest score, so a score that one lucky sample produced does not
//! stand. The score is a reason to read a program and never a finding.

use std::collections::{HashMap, HashSet};

use super::tokenize::{Grammar, tokenize};

/// Tokens in one shape.
const RUN: usize = 8;
/// Programs with fewer tokens show too few shapes to score.
const SCORED_TOKENS: usize = 200;
/// A shape counts once this share of the references or of the accepted
/// submissions shows it.
const COMMON: f64 = 0.2;
/// The accepted submissions the common shapes are first looked for in, and
/// the share of them that has to show one. The share is lower than
/// [`COMMON`] so that a shape near it is not lost to the sample.
pub const SAMPLE: usize = 200;
const SAMPLE_COMMON: f64 = 0.15;
/// Fewer references or accepted submissions than these fit nothing.
pub const FIT_REFERENCES: usize = 5;
pub const FIT_SUBMISSIONS: usize = 30;
/// A score under this many spreads above the problem's usual submission is
/// within what people's own submissions reach, and is never flagged.
pub const FLAGGED_FROM: f64 = 3.0;
/// Fits on resampled programs.
const ROUNDS: usize = 20;

fn mix(hash: u64, value: u64) -> u64 {
    let mut hash = hash;
    for byte in value.to_le_bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The shapes `source` shows, or `None` for a language shapes are not read
/// in or a program too short to score.
pub fn shapes(grammar: Grammar, source: &str) -> Option<HashSet<u64>> {
    if grammar != Grammar::Cpp {
        return None;
    }
    let tokens = tokenize(grammar, source);
    if tokens.len() < SCORED_TOKENS {
        return None;
    }
    Some(
        tokens
            .windows(RUN)
            .map(|run| {
                run.iter()
                    .fold(0xcbf2_9ce4_8422_2325, |hash, t| mix(hash, t.hash))
            })
            .collect(),
    )
}

/// The shapes worth scoring a problem on: those common among its references
/// or among a sample of its accepted submissions, in a fixed order.
pub fn vocabulary(references: &[HashSet<u64>], sample: &[HashSet<u64>]) -> Vec<u64> {
    let mut vocabulary = HashSet::new();
    for (programs, share) in [(references, COMMON), (sample, SAMPLE_COMMON)] {
        let mut shown: HashMap<u64, usize> = HashMap::new();
        for program in programs {
            for shape in program {
                *shown.entry(*shape).or_default() += 1;
            }
        }
        let needed = programs.len() as f64 * share;
        vocabulary.extend(
            shown
                .into_iter()
                .filter(|(_, count)| *count as f64 >= needed && *count > 0)
                .map(|(shape, _)| shape),
        );
    }
    let mut vocabulary: Vec<u64> = vocabulary.into_iter().collect();
    vocabulary.sort_unstable();
    vocabulary
}

/// Which shapes of a vocabulary a program shows, one bit each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown(Vec<u8>);

impl Shown {
    pub fn of(vocabulary: &[u64], shapes: &HashSet<u64>) -> Self {
        let mut bits = vec![0u8; vocabulary.len().div_ceil(8)];
        for (at, shape) in vocabulary.iter().enumerate() {
            if shapes.contains(shape) {
                bits[at / 8] |= 1 << (at % 8);
            }
        }
        Self(bits)
    }

    fn has(&self, at: usize) -> bool {
        self.0
            .get(at / 8)
            .is_some_and(|byte| byte >> (at % 8) & 1 == 1)
    }

    /// The bits as text, for storing.
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn from_hex(text: &str) -> Option<Self> {
        if !text.len().is_multiple_of(2) {
            return None;
        }
        (0..text.len() / 2)
            .map(|at| u8::from_str_radix(text.get(at * 2..at * 2 + 2)?, 16).ok())
            .collect::<Option<Vec<u8>>>()
            .map(Self)
    }

    /// The share of the shapes either shows that both show.
    pub fn alike(&self, other: &Self) -> f64 {
        let (mut both, mut either) = (0u32, 0u32);
        for (a, b) in self.0.iter().zip(&other.0) {
            both += (a & b).count_ones();
            either += (a | b).count_ones();
        }
        if either == 0 {
            0.0
        } else {
            f64::from(both) / f64::from(either)
        }
    }
}

/// The reference a program's shapes are most like, and how alike.
pub fn nearest(references: &[Shown], program: &Shown) -> Option<(usize, f64)> {
    references
        .iter()
        .map(|reference| program.alike(reference))
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// A repeatable stream of picks, so a recheck scores the same.
struct Picks(u64);

impl Picks {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }
}

/// The weight of each shape when shown and when absent, from how many of
/// the picked programs of each side show it. A shape common to neither side
/// weighs nothing.
fn fit(model: &[&Shown], field: &[&Shown], features: usize) -> (Vec<f64>, f64) {
    let count = |programs: &[&Shown], at: usize| programs.iter().filter(|p| p.has(at)).count();
    let (models, fields) = (model.len() as f64, field.len() as f64);
    let mut shown = vec![0.0; features];
    let mut base = 0.0;
    for (at, weight) in shown.iter_mut().enumerate() {
        let (m, f) = (count(model, at) as f64, count(field, at) as f64);
        if (m / models).max(f / fields) < COMMON {
            continue;
        }
        let (pm, pf) = ((m + 0.5) / (models + 1.0), (f + 0.5) / (fields + 1.0));
        let absent = ((1.0 - pm) / (1.0 - pf)).ln();
        base += absent;
        *weight = (pm / pf).ln() - absent;
    }
    (shown, base)
}

fn middle(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// Each submission's score: how far above the problem's usual submission
/// its shapes sit toward the references, in the spread of the problem's
/// submissions, at the lowest of the resampled fits. `None` with too few
/// programs on either side to fit from.
pub fn scores(model: &[Shown], field: &[Shown], features: usize, seed: u64) -> Option<Vec<f64>> {
    if model.len() < FIT_REFERENCES || field.len() < FIT_SUBMISSIONS || features == 0 {
        return None;
    }
    let mut picks = Picks(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut lowest = vec![f64::INFINITY; field.len()];
    for _ in 0..ROUNDS {
        let picked_model: Vec<&Shown> = (0..model.len())
            .map(|_| &model[picks.below(model.len())])
            .collect();
        let picked_field: Vec<&Shown> = (0..field.len())
            .map(|_| &field[picks.below(field.len())])
            .collect();
        let (shown, base) = fit(&picked_model, &picked_field, features);
        let raw: Vec<f64> = field
            .iter()
            .map(|program| {
                base + shown
                    .iter()
                    .enumerate()
                    .filter(|(at, weight)| **weight != 0.0 && program.has(*at))
                    .map(|(_, weight)| weight)
                    .sum::<f64>()
            })
            .collect();
        let usual = middle(&mut raw.clone());
        let mut away: Vec<f64> = raw.iter().map(|score| (score - usual).abs()).collect();
        let spread = middle(&mut away);
        let spread = if spread > 0.0 { spread } else { 1.0 };
        for (lowest, score) in lowest.iter_mut().zip(&raw) {
            *lowest = lowest.min((score - usual) / spread);
        }
    }
    Some(lowest)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program whose body repeats one statement shape `times` over.
    fn program(statement: &str, times: usize) -> String {
        let body: String = (0..times)
            .map(|i| statement.replace("{i}", &i.to_string()))
            .collect();
        format!("int main() {{\n int n = 0;\n{body} return n;\n}}\n")
    }

    const MODEL: &str = " for (int i = 0; i < n; ++i) { total += values.at(i) * {i}; }\n";
    const PERSON: &str = " while (n--) { scanf(\"%d\", &a[n]); s = s + a[n] - {i}; }\n";

    fn shown(vocabulary: &[u64], source: &str) -> Shown {
        Shown::of(vocabulary, &shapes(Grammar::Cpp, source).unwrap())
    }

    #[test]
    fn shapes_ignore_names_and_layout_and_short_programs_have_none() {
        let written = program(MODEL, 6);
        let renamed = written
            .replace("total", "t")
            .replace("values", "v")
            .replace('\n', " ");
        assert_eq!(
            shapes(Grammar::Cpp, &written),
            shapes(Grammar::Cpp, &renamed)
        );
        assert_eq!(shapes(Grammar::Cpp, "int main() { return 0; }"), None);
        assert_eq!(shapes(Grammar::Python, &written), None);
    }

    #[test]
    fn the_bits_survive_storing() {
        let source = program(MODEL, 6);
        let vocabulary = vocabulary(&[shapes(Grammar::Cpp, &source).unwrap()], &[]);
        let bits = shown(&vocabulary, &source);
        assert_eq!(Shown::from_hex(&bits.to_hex()), Some(bits.clone()));
        assert_eq!(Shown::from_hex("0g"), None);
        assert_eq!(bits.alike(&bits), 1.0);
    }

    #[test]
    fn a_submission_shaped_like_the_references_scores_far_above_the_field() {
        let references: Vec<String> = (4..10).map(|n| program(MODEL, n)).collect();
        let mut field: Vec<String> = (4..44).map(|n| program(PERSON, n)).collect();
        field.push(program(MODEL, 7));
        let sets = |programs: &[String]| -> Vec<HashSet<u64>> {
            programs
                .iter()
                .map(|p| shapes(Grammar::Cpp, p).unwrap())
                .collect()
        };
        let vocabulary = vocabulary(&sets(&references), &sets(&field));
        let bits = |programs: &[String]| -> Vec<Shown> {
            programs.iter().map(|p| shown(&vocabulary, p)).collect()
        };
        let (model, field) = (bits(&references), bits(&field));
        let scores = scores(&model, &field, vocabulary.len(), 7).unwrap();
        let (planted, people) = scores.split_last().unwrap();
        let highest = people.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(*planted > highest + 3.0, "{planted} against {highest}");
        assert_eq!(
            scores,
            super::scores(&model, &field, vocabulary.len(), 7).unwrap()
        );
        let (at, alike) = nearest(&model, field.last().unwrap()).unwrap();
        assert!(alike > 0.9 && at < model.len());
    }

    #[test]
    fn too_few_programs_fit_nothing() {
        let source = program(MODEL, 6);
        let vocabulary = vocabulary(&[shapes(Grammar::Cpp, &source).unwrap()], &[]);
        let one = vec![shown(&vocabulary, &source); 4];
        let many = vec![shown(&vocabulary, &source); 40];
        assert_eq!(scores(&one, &many, vocabulary.len(), 1), None);
        assert_eq!(scores(&many, &one, vocabulary.len(), 1), None);
    }
}
