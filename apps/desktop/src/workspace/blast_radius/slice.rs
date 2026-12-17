//! The part of a file's diff that belongs to one changed symbol.

use crate::workspace::blast_radius::{ChangeKind, SymbolNode};
use crate::workspace::diff::model::{DiffData, Row};

/// Unchanged lines kept around a symbol's changes.
const CONTEXT: usize = 3;

/// The part of a file's diff that belongs to `node`: its lines, with their paired old lines.
pub fn symbol_diff(diff: &DiffData, node: &SymbolNode) -> DiffData {
    let (start, end) = (node.id.start_line, node.end_line.max(node.id.start_line));
    if node.change == Some(ChangeKind::Deleted) {
        return diff.slice_lines(Some((start, end)), None, CONTEXT);
    }
    // The old lines are those paired with the new ones in range.
    let paired = diff.slice_lines(None, Some((start, end)), 0);
    let old: Vec<usize> = paired
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::Pair(Some(l), _) => Some(l.line_no),
            _ => None,
        })
        .collect();
    let old_range = old
        .iter()
        .min()
        .zip(old.iter().max())
        .map(|(a, b)| (*a, *b));
    diff.slice_lines(old_range, Some((start, end)), CONTEXT)
}
