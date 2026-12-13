//! Directional coverage for version diffs and for reference matches after
//! removing the fingerprints the contestants share.

use std::collections::{HashMap, HashSet};

use super::Document;

#[derive(Debug, serde::Serialize)]
pub struct Coverage {
    pub left: f64,
    pub right: f64,
    pub distinct: usize,
    pub overlap: u32,
}

impl Coverage {
    pub fn similarity(&self) -> f64 {
        self.left.max(self.right)
    }
}

pub struct Counts {
    hashes: HashMap<u64, usize>,
    total: usize,
}

impl From<&Document> for Counts {
    fn from(doc: &Document) -> Self {
        Self::filtered(doc, &HashSet::new())
    }
}

impl Counts {
    pub fn filtered(doc: &Document, ignore: &HashSet<u64>) -> Self {
        let mut hashes = HashMap::new();
        for fp in &doc.prints {
            if !ignore.contains(&fp.hash) {
                *hashes.entry(fp.hash).or_default() += 1;
            }
        }
        Self {
            total: hashes.values().sum(),
            hashes,
        }
    }

    pub fn sufficient(&self, min: usize) -> bool {
        self.hashes.len() >= min && self.total > 0
    }
    pub fn total(&self) -> u32 {
        self.total as u32
    }
    pub fn coverage(&self, other: &Self) -> Option<Coverage> {
        if self.total == 0 || other.total == 0 {
            return None;
        }
        let mut left = 0;
        let mut right = 0;
        let mut distinct = 0;
        for (hash, n) in &self.hashes {
            if let Some(m) = other.hashes.get(hash) {
                left += n;
                right += m;
                distinct += 1;
            }
        }
        Some(Coverage {
            left: left as f64 / self.total as f64,
            right: right as f64 / other.total as f64,
            distinct,
            overlap: left.min(right) as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coverage_is_directional_and_counts_repetitions_on_their_own_side() {
        let a = Counts {
            hashes: HashMap::from([(1, 3)]),
            total: 3,
        };
        let b = Counts {
            hashes: HashMap::from([(1, 1), (2, 3)]),
            total: 4,
        };
        let c = a.coverage(&b).unwrap();
        assert_eq!((c.left, c.right, c.distinct), (1.0, 0.25, 1));
        assert!(
            a.coverage(&Counts {
                hashes: HashMap::new(),
                total: 0
            })
            .is_none()
        );
    }
}
