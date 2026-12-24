//! Graph checks use all internal references, including those allowed by direct rules.
use super::{Location, PathViolation, Policies, extract::Edge, path::within, policy::Rule};
use petgraph::{
    algo::{astar, kosaraju_scc},
    graphmap::DiGraphMap,
};
use std::collections::{HashMap, HashSet, VecDeque};

type Graph<'a> = DiGraphMap<&'a str, &'a Location>;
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
            if policy.acyclic.is_some() {
                let mut graph = Graph::new();
                for Edge {
                    source: from,
                    target,
                    loc,
                    ..
                } in edges
                {
                    let Some(to) = target else {
                        continue;
                    };
                    if within(from, owner)
                        && within(to, owner)
                        && from != to
                        && !graph.contains_edge(from, to)
                    {
                        graph.add_edge(from, to, loc);
                    }
                }
                cycles(&graph, policy.id, found);
            }
        }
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
        let locations = path
            .windows(2)
            .map(|pair| (*graph.edge_weight(pair[0], pair[1]).expect("path edge")).clone())
            .collect();
        found.push(PathViolation {
            rule,
            path: path.iter().map(|s| s.to_string()).collect(),
            locations,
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
                found.push(PathViolation {
                    rule: rule.id,
                    path: path.iter().map(|s| s.to_string()).collect(),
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
