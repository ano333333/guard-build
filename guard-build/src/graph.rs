//! Graph checks use all internal references, including those allowed by direct rules.
use super::{PathViolation, Policies, extract::Edge, path::within, policy::Rule};
use petgraph::{
    algo::{astar, kosaraju_scc},
    graphmap::DiGraphMap,
};
use std::collections::{HashMap, HashSet, VecDeque};

/// Vertices with, for each pair, the reference that stands for the step between them.
type Graph<'a> = DiGraphMap<&'a str, &'a Edge>;
/// Local edges by source module, each with its target module.
type Adjacency<'a> = HashMap<&'a str, Vec<(&'a str, &'a Edge)>>;

/// Sets `matched[id]` for each deny_transitive rule that is the first of its block to
/// match an edge reached from the owner.
pub fn check(
    policies: &Policies,
    edges: &[Edge],
    found: &mut Vec<PathViolation>,
    matched: &mut [bool],
) {
    let mut adjacency = Adjacency::new();
    if policies
        .values()
        .flatten()
        .any(|p| !p.transitive.is_empty())
    {
        for edge in edges {
            if let Some(target) = &edge.target
                && edge.source != *target
            {
                adjacency
                    .entry(&edge.source)
                    .or_default()
                    .push((target, edge));
            }
        }
    }
    for (owner, blocks) in policies {
        for policy in blocks {
            if !policy.transitive.is_empty() {
                transitive(&adjacency, owner, &policy.transitive, found, matched);
            }
            for acyclic in &policy.acyclic {
                let mut graph = Graph::new();
                for edge in edges {
                    let Some(to) = &edge.target else {
                        continue;
                    };
                    if !within(&edge.source, owner) || !within(to, owner) {
                        continue;
                    }
                    let from = vertex(&edge.source, owner, acyclic.depth);
                    let to = vertex(to, owner, acyclic.depth);
                    // Of the references between two vertices, the first in the source
                    // text stands for the step.
                    if from != to
                        && graph
                            .edge_weight(from, to)
                            .is_none_or(|shown| position(edge) < position(shown))
                    {
                        graph.add_edge(from, to, edge);
                    }
                }
                cycles(&graph, acyclic.id, found);
            }
        }
    }
}

fn position(edge: &Edge) -> (&str, usize, usize) {
    (&edge.loc.file, edge.loc.line, edge.loc.column)
}

/// The vertex of `module`, which lies in the subtree of `owner`, under
/// `acyclic(depth = N)`: its path cut to the first N segments below the owner. The owner
/// is its own vertex, and without a depth so is every module.
fn vertex<'a>(module: &'a str, owner: &str, depth: Option<usize>) -> &'a str {
    let Some(depth) = depth else {
        return module;
    };
    let below = &module[owner.len()..];
    match below.match_indices("::").nth(depth) {
        Some((cut, _)) => &module[..owner.len() + cut],
        None => module,
    }
}

// An SCC is not itself an ordered cycle. Follow a real edge and find a return path.
fn cycles(graph: &Graph<'_>, rule: usize, found: &mut Vec<PathViolation>) {
    for component in kosaraju_scc(graph) {
        if component.len() < 2 {
            continue;
        }
        let start = *component.iter().min().unwrap();
        let next = graph
            .neighbors(start)
            .filter(|n| component.contains(n))
            .min()
            .unwrap();
        let (_, mut path) =
            astar(graph, next, |n| n == start, |_| 1usize, |_| 0).expect("strongly connected");
        path.insert(0, start);
        let edges = || {
            path.windows(2)
                .map(|pair| *graph.edge_weight(pair[0], pair[1]).expect("path edge"))
        };
        found.push(PathViolation {
            rule,
            path: path.iter().map(|s| s.to_string()).collect(),
            locations: edges().map(|edge| edge.loc.clone()).collect(),
            steps: edges()
                .map(|edge| {
                    (
                        edge.source.clone(),
                        edge.target.clone().expect("local edge"),
                    )
                })
                .collect(),
            item: None,
        });
    }
}

// Multi-source BFS gives a shortest witness from any module in the selected subtree.
// Examine each final edge before deduplicating vertices: two items can share a module.
fn transitive<'a>(
    adjacency: &Adjacency<'a>,
    owner: &str,
    rules: &[Rule],
    found: &mut Vec<PathViolation>,
    matched: &mut [bool],
) {
    let mut roots: Vec<_> = adjacency
        .keys()
        .copied()
        .filter(|m| within(m, owner))
        .collect();
    roots.sort_unstable();
    let mut seen: HashSet<_> = roots.iter().copied().collect();
    let mut queue = VecDeque::from(roots);
    let mut parent = HashMap::<&str, &Edge>::new();
    let mut reported = HashSet::new();
    while let Some(from) = queue.pop_front() {
        for &(to, edge) in adjacency.get(from).into_iter().flatten() {
            let Edge { item, loc, .. } = edge;
            // Only the first matching rule counts as matched, whether or not it is reported.
            let denying = rules
                .iter()
                .find(|rule| rule.decide(Some(to), item) == Some(false));
            if let Some(rule) = denying {
                matched[rule.id] = true;
            }
            if !reported.contains(to)
                && let Some(rule) = denying
            {
                reported.insert(to);
                let mut path = vec![to, from];
                let mut locations = vec![loc.clone()];
                let mut current = from;
                while let Some(previous) = parent.get(current) {
                    current = &previous.source;
                    path.push(current);
                    locations.push(previous.loc.clone());
                }
                path.reverse();
                locations.reverse();
                let path: Vec<_> = path.iter().map(|s| s.to_string()).collect();
                found.push(PathViolation {
                    rule: rule.id,
                    steps: (path.windows(2))
                        .map(|pair| (pair[0].clone(), pair[1].clone()))
                        .collect(),
                    path,
                    locations,
                    item: Some(item.clone()),
                });
            }
            if seen.insert(to) {
                parent.insert(to, edge);
                queue.push_back(to);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Location,
        policy::{Acyclic, Policy},
    };

    fn location(file: &str, line: usize, column: usize) -> Location {
        Location {
            file: file.into(),
            line,
            column,
            end_line: line,
            end_column: column + 1,
        }
    }

    fn edge(source: &str, target: &str, loc: Location) -> Edge {
        Edge {
            source: source.into(),
            target: Some(target.into()),
            item: format!("{target}::Item"),
            loc,
            kind: None,
            usage: None,
            named: vec![],
            member: None,
        }
    }

    fn cycles(owner: &str, depth: Option<usize>, edges: &[Edge]) -> Vec<PathViolation> {
        let acyclic = Acyclic {
            location: location("lib.rs", 1, 1),
            depth,
            reason: None,
            id: 0,
        };
        let policy = Policy {
            rules: vec![],
            acyclic: vec![acyclic],
            transitive: vec![],
            ranges: vec![],
        };
        let policies = Policies::from([(owner.to_owned(), vec![policy])]);
        let mut found = vec![];
        check(&policies, edges, &mut found, &mut [false]);
        found
    }

    #[test]
    fn a_vertex_is_the_module_cut_to_the_depth_below_the_owner() {
        for (module, owner, depth, expected) in [
            ("crate::a::b::c", "crate", None, "crate::a::b::c"),
            ("crate", "crate", Some(1), "crate"),
            ("crate::a", "crate", Some(1), "crate::a"),
            ("crate::a::b::c", "crate", Some(1), "crate::a"),
            ("crate::a::b::c", "crate", Some(2), "crate::a::b"),
            ("crate::a::b::c", "crate", Some(3), "crate::a::b::c"),
            ("crate::a::b::c", "crate", Some(9), "crate::a::b::c"),
            ("crate::a::b::c", "crate::a", Some(1), "crate::a::b"),
            (
                "crate::a::b::c",
                "crate::a::b::c",
                Some(1),
                "crate::a::b::c",
            ),
            (
                "crate::a::r#type::c",
                "crate::a",
                Some(1),
                "crate::a::r#type",
            ),
        ] {
            assert_eq!(
                vertex(module, owner, depth),
                expected,
                "{module} in {owner}"
            );
        }
    }

    #[test]
    fn the_first_reference_in_the_source_stands_for_a_step() {
        // Extraction order is not source order here: by file, then line, then column.
        let edges = [
            edge(
                "crate::a::two",
                "crate::b::one",
                location("src/a/two.rs", 1, 1),
            ),
            edge(
                "crate::a::one",
                "crate::b::two",
                location("src/a/one.rs", 9, 30),
            ),
            edge(
                "crate::a::one",
                "crate::b::one",
                location("src/a/one.rs", 9, 5),
            ),
            edge(
                "crate::a::one",
                "crate::b::one",
                location("src/a/one.rs", 10, 1),
            ),
            edge(
                "crate::b::two",
                "crate::a::two",
                location("src/b/two.rs", 20, 1),
            ),
            edge(
                "crate::b::one",
                "crate::a::one",
                location("src/b/one.rs", 30, 1),
            ),
            // Inside one vertex: no edge at depth 1.
            edge(
                "crate::a::one",
                "crate::a::two",
                location("src/a/one.rs", 1, 1),
            ),
            edge(
                "crate::a::two",
                "crate::a::one",
                location("src/a/two.rs", 1, 1),
            ),
        ];
        let [found] = &cycles("crate", Some(1), &edges)[..] else {
            panic!("one cycle expected");
        };
        assert_eq!(found.path, ["crate::a", "crate::b", "crate::a"]);
        let pair = |from: &str, to: &str| (from.to_owned(), to.to_owned());
        assert_eq!(
            found.steps,
            [
                pair("crate::a::one", "crate::b::one"),
                pair("crate::b::one", "crate::a::one"),
            ]
        );
        assert_eq!(
            found.locations,
            [
                location("src/a/one.rs", 9, 5),
                location("src/b/one.rs", 30, 1)
            ]
        );
        // As modules, the four are one component, reported once.
        let plain = cycles("crate", None, &edges);
        let paths: Vec<_> = plain.iter().map(|p| p.path.join(" -> ")).collect();
        assert_eq!(paths, ["crate::a::one -> crate::a::two -> crate::a::one"]);
        // An owner below the root sees only its subtree.
        assert_eq!(cycles("crate::a", Some(1), &edges).len(), 1);
        assert!(cycles("crate::b", Some(1), &edges).is_empty());
    }
}
