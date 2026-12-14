//! A port of Dolos (<https://dolos.ugent.be>, MIT), the source code
//! plagiarism detector: tree-sitter tokenization, winnowed k-gram
//! fingerprints, pair similarity, fragments and clusters. It has no host
//! dependency, so it unit-tests natively.

pub mod analyze;
pub mod coverage;
pub mod expand;
pub mod habits;
pub mod structure;
pub mod tokenize;

pub use analyze::{Document, Fragment, Options, PairResult, analyze, clusters};
pub use tokenize::{Grammar, tokenize};
