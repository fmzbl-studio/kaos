//! Helpers shared by the tests that read the standard library as *source*
//! rather than running it.

use std::collections::BTreeSet;

/// Which lines of `source` belong to a `(_ ...)` type declaration.
///
/// A declaration sits between a macro's doc comment and its definition, so
/// a scanner looking for that comment has to walk past one exactly as it
/// walks past a comment: a declaration is part of what documents a macro,
/// not a separator between one macro and the next.
///
/// Declarations span several lines often enough — a nested signature does
/// not fit on one — that matching a line prefix is not enough, so this
/// tracks paren depth forward, ignoring parens inside quoted text and
/// after a `;`.
#[must_use]
pub fn declaration_lines(source: &str) -> BTreeSet<usize> {
    let mut inside = BTreeSet::new();
    let mut depth = 0usize;
    let mut in_string = false;
    for (index, line) in source.lines().enumerate() {
        if depth == 0 && !line.trim_start().starts_with("(_ ") {
            continue;
        }
        inside.insert(index);
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' if in_string => {
                    chars.next();
                }
                '"' => in_string = !in_string,
                ';' if !in_string => break,
                '(' if !in_string => depth += 1,
                ')' if !in_string => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        if depth == 0 {
            in_string = false;
        }
    }
    inside
}
