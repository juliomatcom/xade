//! Changes Review's engine: what a branch, PR or working tree changes, as a treemap of files with a
//! heuristic risk each, and the structured AI review that refines it. No symbol or reference
//! analysis lives here: a model reads the code, this only shows what changed and where.

pub mod ai;
pub mod model;
pub mod risk;
pub mod source;
pub mod treemap;

pub use model::*;
