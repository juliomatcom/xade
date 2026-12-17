//! Blast Radius: what a set of code changes touches. `analyze` turns a [`CompareSpec`] (a turn's
//! edits, the working tree, two refs or a GitHub PR) into a [`BlastGraph`] of the changed symbols,
//! the code that references them and the tests among it. Pure data and git plumbing: no UI.

pub mod ai;
mod analyze;
pub mod layout;
mod model;
mod slice;
mod symbols;

pub use analyze::{analyze, list_branches};
pub use model::*;
pub use slice::symbol_diff;
