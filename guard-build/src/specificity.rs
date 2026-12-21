//! Compare the languages of two segment globs, independently of observed imports.
use crate::{model::Target, path::is_external};
use std::collections::{BTreeSet, HashSet, VecDeque};

/// A rule target as a path and its `exact` flag.
pub trait Pattern {
    fn parts(&self) -> (&str, bool);
}

impl Pattern for Target {
    fn parts(&self) -> (&str, bool) {
        (&self.path, self.exact)
    }
}

// The unit tests below spell targets as tuples.
#[cfg(test)]
impl Pattern for (String, bool) {
    fn parts(&self) -> (&str, bool) {
        (&self.0, self.1)
    }
}

#[derive(Debug, PartialEq)]
pub enum Relation {
    Disjoint,
    Narrower,
    Broader,
    Ambiguous { equivalent: bool, witness: String },
}

fn segments(path: &str, exact: bool) -> Vec<&str> {
    let mut parts: Vec<_> = path.trim_start_matches("::").split("::").collect();
    if !exact {
        parts.push("**");
    }
    parts
}

// Each position denotes the next segment to match. A ** can also be skipped.
fn closure(pattern: &[&str], starts: impl IntoIterator<Item = usize>) -> Vec<usize> {
    let mut out = Vec::new();
    for mut i in starts {
        if out.last().is_some_and(|&last| last >= i) {
            continue;
        }
        out.push(i);
        while pattern.get(i) == Some(&"**") {
            i += 1;
            out.push(i);
        }
    }
    out
}

fn step(pattern: &[&str], positions: &[usize], symbol: &str) -> Vec<usize> {
    closure(
        pattern,
        positions.iter().filter_map(|&i| match *pattern.get(i)? {
            "**" => Some(i),
            "*" => Some(i + 1),
            s if s == symbol => Some(i + 1),
            _ => None,
        }),
    )
}

// Breadth-first over the product of the patterns' position sets, so paths come shortest
// first. `visit` sees each reachable state once, with whether each pattern accepts its
// path, and returns true to stop.
fn explore(patterns: &[Vec<&str>], external: bool, mut visit: impl FnMut(&[bool], &str) -> bool) {
    // Every name not spelled in the patterns induces the same transitions.
    let mut alphabet: BTreeSet<_> = patterns
        .iter()
        .flatten()
        .copied()
        .filter(|s| !matches!(*s, "*" | "**"))
        .collect();
    let mut other = "example".to_owned();
    while alphabet.contains(other.as_str()) {
        other.push('_')
    }
    alphabet.insert(&other);

    let start = patterns.iter().map(|p| closure(p, [0])).collect::<Vec<_>>();
    let mut queue = VecDeque::from([(start, String::new())]);
    let mut visited = HashSet::new();
    while let Some((states, path)) = queue.pop_front() {
        // The empty word is not a path, even when ** accepts it.
        if !path.is_empty() {
            if !visited.insert(states.clone()) {
                continue;
            }
            let accepts = states
                .iter()
                .zip(patterns)
                .map(|(x, p)| x.last() == Some(&p.len()))
                .collect::<Vec<_>>();
            if visit(&accepts, &path) {
                return;
            }
        }
        // `crate` is a keyword, so it only starts a local path.
        let first = path.is_empty() && !external;
        for &symbol in alphabet.iter().filter(|&&s| (s == "crate") == first) {
            let next = states
                .iter()
                .zip(patterns)
                .map(|(x, p)| step(p, x, symbol))
                .collect::<Vec<_>>();
            if next.iter().all(Vec::is_empty) {
                continue;
            }
            let sep = if first { "" } else { "::" };
            queue.push_back((next, format!("{path}{sep}{symbol}")));
        }
    }
}

pub fn compare(left: &impl Pattern, right: &impl Pattern) -> Relation {
    let (left, right) = (left.parts(), right.parts());
    let external = is_external(left.0);
    if external != is_external(right.0) {
        return Relation::Disjoint;
    }
    let patterns = [segments(left.0, left.1), segments(right.0, right.1)];
    let (mut a_only, mut b_only, mut overlap) = (false, false, None);
    explore(&patterns, external, |accepts, path| {
        match (accepts[0], accepts[1]) {
            (true, true) => {
                overlap.get_or_insert(path.to_owned());
            }
            (true, false) => a_only = true,
            (false, true) => b_only = true,
            _ => {}
        }
        a_only && b_only && overlap.is_some()
    });
    let Some(witness) = overlap else {
        return Relation::Disjoint;
    };
    match (a_only, b_only) {
        (false, true) => Relation::Narrower,
        (true, false) => Relation::Broader,
        _ => Relation::Ambiguous {
            equivalent: !a_only,
            witness,
        },
    }
}

/// A shortest path both patterns denote outside the subtree of the local module `owner`,
/// or None when they meet only inside it or not at all.
pub fn overlap_outside(left: &impl Pattern, right: &impl Pattern, owner: &str) -> Option<String> {
    let (left, right) = (left.parts(), right.parts());
    let external = is_external(left.0);
    if external != is_external(right.0) {
        return None;
    }
    let mut patterns = vec![segments(left.0, left.1), segments(right.0, right.1)];
    // External paths never lie inside a local subtree.
    if !external {
        patterns.push(segments(owner, false));
    }
    let mut witness = None;
    explore(&patterns, external, |accepts, path| {
        let found = accepts[0] && accepts[1] && !accepts.get(2).copied().unwrap_or(false);
        if found {
            witness = Some(path.to_owned());
        }
        found
    });
    witness
}

#[cfg(test)]
mod tests {
    use super::{Relation, compare, overlap_outside};

    #[test]
    fn overlaps_skip_the_owner_subtree() {
        let t = |p: &str, exact| (p.to_owned(), exact);
        for (allow, forbid, witness) in [
            // Broader, narrower and partial overlaps all count.
            ("crate::a", "crate::a::b", Some("crate::a::b")),
            ("crate::a::b", "crate::a", Some("crate::a::b")),
            (
                "crate::**::widget",
                "crate::ui::**",
                Some("crate::ui::widget"),
            ),
            ("::std::fs", "::std", Some("::std::fs")),
            ("crate::b", "crate::a", None),
            // Wildcards that meet only inside the owner are exempt, until they leave it.
            ("crate::p::**", "crate::**::x", None),
            ("crate::*::x", "crate::**::x", Some("crate::example::x")),
        ] {
            assert_eq!(
                overlap_outside(&t(allow, false), &t(forbid, false), "crate::p").as_deref(),
                witness,
                "{allow} {forbid}"
            );
        }
        assert_eq!(
            overlap_outside(&t("crate::a", true), &t("crate::a::*", false), "crate::p"),
            None
        );
    }
    #[test]
    fn glob_inclusion_is_strict_and_directional() {
        for (narrow, wide) in [
            ("::std::string", "::std"),
            ("crate::ui::*::widget", "crate::ui::**::widget"),
            ("crate::ui::**::widget", "crate::**::widget"),
            ("crate::a::b", "crate::a::*"),
            ("crate::a::*", "crate::a::**"),
        ] {
            let (n, w) = ((narrow.to_owned(), false), (wide.to_owned(), false));
            assert_eq!(compare(&n, &w), Relation::Narrower);
            assert_eq!(compare(&w, &n), Relation::Broader);
        }
    }

    #[test]
    fn exact_and_recursive_patterns() {
        let a = ("crate::ui".to_owned(), true);
        let b = ("crate::ui".to_owned(), false);
        assert_eq!(compare(&a, &b), Relation::Narrower);
        assert_eq!(
            compare(&a, &("crate::ui::*".into(), false)),
            Relation::Disjoint
        );
        assert_eq!(
            compare(&b, &("crate::ui::**::**".into(), true)),
            Relation::Ambiguous {
                equivalent: true,
                witness: "crate::ui".into()
            }
        );
        assert_eq!(compare(&b, &("::ui".into(), false)), Relation::Disjoint);
    }
}
