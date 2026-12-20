//! Compare the languages of two segment globs, independently of observed imports.
use std::collections::{BTreeSet, HashSet, VecDeque};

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

pub fn compare(left: &(String, bool), right: &(String, bool)) -> Relation {
    let external = left.0.starts_with("::");
    if external != right.0.starts_with("::") {
        return Relation::Disjoint;
    }
    let a = segments(&left.0, left.1);
    let b = segments(&right.0, right.1);
    // Every name not spelled in the patterns induces the same transitions.
    let mut alphabet: BTreeSet<_> = a
        .iter()
        .chain(&b)
        .copied()
        .filter(|s| !matches!(*s, "*" | "**"))
        .collect();
    let mut other = "example".to_owned();
    while alphabet.contains(other.as_str()) {
        other.push('_')
    }
    alphabet.insert(&other);

    let mut queue = VecDeque::from([(closure(&a, [0]), closure(&b, [0]), String::new())]);
    let mut visited = HashSet::new();
    let (mut a_only, mut b_only, mut overlap) = (false, false, None);
    while let Some((x, y, path)) = queue.pop_front() {
        // The empty word is not a path, even when ** accepts it.
        if !path.is_empty() {
            if !visited.insert((x.clone(), y.clone())) {
                continue;
            }
            match (x.last() == Some(&a.len()), y.last() == Some(&b.len())) {
                (true, true) => {
                    overlap.get_or_insert(path.clone());
                }
                (true, false) => a_only = true,
                (false, true) => b_only = true,
                _ => {}
            }
            if a_only && b_only && overlap.is_some() {
                break;
            }
        }
        for &symbol in &alphabet {
            let next_a = step(&a, &x, symbol);
            let next_b = step(&b, &y, symbol);
            if next_a.is_empty() && next_b.is_empty() {
                continue;
            }
            let sep = if path.is_empty() && !external {
                ""
            } else {
                "::"
            };
            queue.push_back((next_a, next_b, format!("{path}{sep}{symbol}")));
        }
    }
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

#[cfg(test)]
mod tests {
    use super::{Relation, compare};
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
