//! Compare what two rule targets match, independently of observed imports.
//!
//! Targets without `direct(...)` are compared as the languages of their segment globs
//! alone. What `direct(P)` matches depends on where modules end and definitions begin,
//! so a comparison with one also reads the modules and definitions of the crate.
use crate::{
    Definition,
    model::{Match, Target},
    path::{is_external, within},
    policy::hits,
};
use std::collections::{BTreeSet, HashSet, VecDeque};

/// The modules and the definitions of the active configuration, with the other local
/// items its references name: everything a rule with a local target can be asked about.
#[derive(Clone, Copy)]
pub struct Universe<'a> {
    pub modules: &'a [String],
    pub definitions: &'a [Definition],
    /// The defining module and the path of each referenced item that is neither a module
    /// nor a definition, such as a path in macro tokens that goes through a re-export.
    pub referenced: &'a [(String, String)],
}

impl<'a> Universe<'a> {
    // Each module, definition and referenced item as its defining module and its path. A module defines
    // itself, as in a reference to it.
    fn items(self) -> impl Iterator<Item = (&'a str, &'a str)> {
        let modules = self.modules.iter().map(|m| (m.as_str(), m.as_str()));
        let definitions = self
            .definitions
            .iter()
            .map(|d| (d.module.as_str(), d.item.as_str()));
        let referenced = self
            .referenced
            .iter()
            .map(|(module, item)| (module.as_str(), item.as_str()));
        modules.chain(definitions).chain(referenced)
    }
}

// The path of a target that is not `direct`, and whether it is exact.
fn parts(target: &Target) -> (&str, bool) {
    (&target.path, target.mode == Match::Exact)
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

// Compare the languages of two globs, each with whether it is exact.
fn languages(left: (&str, bool), right: (&str, bool)) -> Relation {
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

/// How what `left` matches relates to what `right` matches.
///
/// - Neither is `direct`: the languages of the two patterns are compared, whatever the
///   crate defines.
/// - `direct(P)` and `direct(Q)`: as `exact(P)` and `exact(Q)`, the module patterns.
/// - `direct(P)` and another target `Q`: when `Q` covers the whole subtree of `P`,
///   `direct(P)` is narrower. Otherwise the two are compared by the modules and
///   definitions of `universe` each matches, A for `direct(P)` and B for `Q`: disjoint
///   when no item is in both; `Q` is narrower when B lies in A, also when the two are
///   equal; `direct(P)` is narrower when A lies strictly in B; else ambiguous, with the
///   smallest shared item as the witness.
pub fn compare(left: &Target, right: &Target, universe: Universe) -> Relation {
    match (left.mode, right.mode) {
        (Match::Direct, Match::Direct) => languages((&left.path, true), (&right.path, true)),
        (Match::Direct, _) => direct(left, right, universe),
        (_, Match::Direct) => match direct(right, left, universe) {
            Relation::Narrower => Relation::Broader,
            Relation::Broader => Relation::Narrower,
            other => other,
        },
        _ => languages(parts(left), parts(right)),
    }
}

// `direct(P)` against a target that is not `direct`, from the side of `direct(P)`.
fn direct(direct: &Target, other: &Target, universe: Universe) -> Relation {
    if matches!(
        languages((&direct.path, false), parts(other)),
        Relation::Narrower
            | Relation::Ambiguous {
                equivalent: true,
                ..
            }
    ) {
        return Relation::Narrower;
    }
    let (mut shared, mut direct_only, mut other_only) = (None::<&str>, false, false);
    for (module, item) in universe.items() {
        match (
            hits(direct, Some(module), item),
            hits(other, Some(module), item),
        ) {
            (true, true) => shared = Some(shared.map_or(item, |least| least.min(item))),
            (true, false) => direct_only = true,
            (false, true) => other_only = true,
            (false, false) => {}
        }
    }
    let Some(witness) = shared else {
        return Relation::Disjoint;
    };
    if !other_only {
        Relation::Broader
    } else if !direct_only {
        Relation::Narrower
    } else {
        Relation::Ambiguous {
            equivalent: false,
            witness: witness.to_owned(),
        }
    }
}

/// A path both targets match outside the subtree of the local module `owner`, or None
/// when they meet only inside it or not at all. Without `direct` it is a shortest path
/// both patterns denote. With a `direct` target on either side it is the smallest
/// definition of `universe`, made outside the subtree, that both match.
pub fn overlap_outside(
    left: &Target,
    right: &Target,
    owner: &str,
    universe: Universe,
) -> Option<String> {
    if left.mode == Match::Direct || right.mode == Match::Direct {
        return universe
            .items()
            .filter(|(module, item)| {
                !within(module, owner)
                    && hits(left, Some(module), item)
                    && hits(right, Some(module), item)
            })
            .map(|(_, item)| item)
            .min()
            .map(str::to_owned);
    }
    let (left, right) = (parts(left), parts(right));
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
    use super::{Relation, Universe, compare, overlap_outside};
    use crate::{
        Definition,
        model::{Match, Target},
    };

    const NOTHING: Universe = Universe {
        modules: &[],
        definitions: &[],
        referenced: &[],
    };

    fn t(path: &str, mode: Match) -> Target {
        Target {
            path: path.to_owned(),
            mode,
        }
    }

    fn plain(path: &str) -> Target {
        t(path, Match::Subtree)
    }

    fn exact(path: &str) -> Target {
        t(path, Match::Exact)
    }

    fn direct(path: &str) -> Target {
        t(path, Match::Direct)
    }

    #[test]
    fn overlaps_skip_the_owner_subtree() {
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
                overlap_outside(&plain(allow), &plain(forbid), "crate::p", NOTHING).as_deref(),
                witness,
                "{allow} {forbid}"
            );
        }
        assert_eq!(
            overlap_outside(
                &exact("crate::a"),
                &plain("crate::a::*"),
                "crate::p",
                NOTHING
            ),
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
            let (n, w) = (plain(narrow), plain(wide));
            assert_eq!(compare(&n, &w, NOTHING), Relation::Narrower);
            assert_eq!(compare(&w, &n, NOTHING), Relation::Broader);
        }
    }

    #[test]
    fn exact_and_recursive_patterns() {
        let a = exact("crate::ui");
        let b = plain("crate::ui");
        assert_eq!(compare(&a, &b, NOTHING), Relation::Narrower);
        assert_eq!(
            compare(&a, &plain("crate::ui::*"), NOTHING),
            Relation::Disjoint
        );
        assert_eq!(
            compare(&b, &exact("crate::ui::**::**"), NOTHING),
            Relation::Ambiguous {
                equivalent: true,
                witness: "crate::ui".into()
            }
        );
        assert_eq!(compare(&b, &plain("::ui"), NOTHING), Relation::Disjoint);
    }

    // crate::domain { User { new }, load, sub { f } }, crate::empty and crate::other { g }.
    fn sample() -> (Vec<String>, Vec<Definition>) {
        let modules = [
            "crate",
            "crate::domain",
            "crate::domain::sub",
            "crate::empty",
            "crate::other",
        ]
        .map(String::from)
        .to_vec();
        let definitions = [
            ("crate::domain", "crate::domain::User"),
            ("crate::domain", "crate::domain::User::new"),
            ("crate::domain", "crate::domain::load"),
            ("crate::domain::sub", "crate::domain::sub::f"),
            ("crate::other", "crate::other::g"),
        ]
        .map(|(module, item)| Definition {
            module: module.into(),
            item: item.into(),
            kind: None,
            usage: None,
        })
        .to_vec();
        (modules, definitions)
    }

    fn ambiguous(witness: &str) -> Relation {
        Relation::Ambiguous {
            equivalent: false,
            witness: witness.into(),
        }
    }

    #[test]
    fn direct_targets_compare_as_their_module_patterns() {
        let equivalent = |witness: &str| Relation::Ambiguous {
            equivalent: true,
            witness: witness.into(),
        };
        for (left, right, expected) in [
            ("crate::a", "crate::a", equivalent("crate::a")),
            ("crate::a", "crate::b", Relation::Disjoint),
            // The definitions of a module are not those of its child.
            ("crate::a", "crate::a::b", Relation::Disjoint),
            ("crate::a", "crate::*", Relation::Narrower),
            ("crate::*", "crate::a", Relation::Broader),
            ("crate::*::x", "crate::a::*", ambiguous("crate::a::x")),
            ("crate::**::**", "crate::**", equivalent("crate")),
        ] {
            assert_eq!(
                compare(&direct(left), &direct(right), NOTHING),
                expected,
                "{left} {right}"
            );
        }
    }

    #[test]
    fn direct_and_another_target_compare_by_what_the_crate_defines() {
        let (modules, definitions) = sample();
        let universe = Universe {
            modules: &modules,
            definitions: &definitions,
            referenced: &[],
        };
        for (path, other, expected) in [
            // The other target covers the whole subtree, whatever is defined.
            ("crate::domain", plain("crate::domain"), Relation::Narrower),
            ("crate::domain", plain("crate"), Relation::Narrower),
            ("crate::domain", plain("crate::*"), Relation::Narrower),
            (
                "crate::missing",
                plain("crate::missing"),
                Relation::Narrower,
            ),
            (
                "crate::domain",
                exact("crate::domain::**"),
                Relation::Narrower,
            ),
            // A type with its members lies in the direct definitions.
            (
                "crate::domain",
                plain("crate::domain::User"),
                Relation::Broader,
            ),
            (
                "crate::domain",
                exact("crate::domain::User::new"),
                Relation::Broader,
            ),
            (
                "crate::domain",
                plain("crate::domain::User::*"),
                Relation::Broader,
            ),
            // Nothing is in both: the module itself, a child module, another module.
            ("crate::domain", exact("crate::domain"), Relation::Disjoint),
            (
                "crate::domain",
                plain("crate::domain::sub"),
                Relation::Disjoint,
            ),
            ("crate::domain", plain("crate::other"), Relation::Disjoint),
            ("crate::domain", plain("::std"), Relation::Disjoint),
            // Nothing defined is in both, though the patterns could meet.
            (
                "crate::domain",
                plain("crate::domain::Missing"),
                Relation::Disjoint,
            ),
            ("crate::empty", plain("crate::empty::*"), Relation::Disjoint),
            // Every direct definition and more: the child module and its function.
            (
                "crate::domain",
                plain("crate::domain::*"),
                Relation::Narrower,
            ),
            // The same set: the other target wins.
            ("crate::other", plain("crate::other::*"), Relation::Broader),
            ("crate::other", exact("crate::other::g"), Relation::Broader),
            // Each has what the other lacks.
            (
                "crate::**",
                plain("crate::**::sub"),
                ambiguous("crate::domain::sub::f"),
            ),
            (
                "crate::*",
                exact("crate::*::*"),
                ambiguous("crate::domain::User"),
            ),
        ] {
            let target = direct(path);
            assert_eq!(
                compare(&target, &other, universe),
                expected,
                "direct({path}) {other}"
            );
            let reverse = match expected {
                Relation::Narrower => Relation::Broader,
                Relation::Broader => Relation::Narrower,
                same => same,
            };
            assert_eq!(
                compare(&other, &target, universe),
                reverse,
                "{other} direct({path})"
            );
        }
    }

    #[test]
    fn a_direct_overlap_is_a_shared_definition_outside_the_owner() {
        let (modules, definitions) = sample();
        let universe = Universe {
            modules: &modules,
            definitions: &definitions,
            referenced: &[],
        };
        for (left, right, owner, witness) in [
            (
                direct("crate::domain"),
                plain("crate::domain::User"),
                "crate::other",
                Some("crate::domain::User"),
            ),
            (
                plain("crate::domain"),
                direct("crate::domain"),
                "crate::other",
                Some("crate::domain::User"),
            ),
            (
                direct("crate::*"),
                direct("crate::domain"),
                "crate::other",
                Some("crate::domain::User"),
            ),
            // Only what is defined counts, and not what the owner's subtree defines.
            (
                direct("crate::domain"),
                plain("crate::domain::Missing"),
                "crate::other",
                None,
            ),
            (
                direct("crate::domain"),
                plain("crate::domain::sub"),
                "crate::other",
                None,
            ),
            (
                direct("crate::domain"),
                exact("crate::domain"),
                "crate::other",
                None,
            ),
            (
                direct("crate::domain"),
                plain("crate::domain"),
                "crate::domain",
                None,
            ),
            (
                direct("crate::*"),
                plain("crate"),
                "crate::domain",
                Some("crate::other::g"),
            ),
        ] {
            assert_eq!(
                overlap_outside(&left, &right, owner, universe).as_deref(),
                witness,
                "{left} {right} {owner}"
            );
        }
    }
}
