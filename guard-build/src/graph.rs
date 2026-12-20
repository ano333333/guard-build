//! Graph checks use all internal references, including those allowed by direct rules.
use super::{
    Edge, Policies,
    policy::{Rule, within},
};
use petgraph::{
    algo::{astar, kosaraju_scc},
    graphmap::DiGraphMap,
};
use std::collections::{HashMap, HashSet, VecDeque};

type Graph<'a> = DiGraphMap<&'a str, &'a str>;

pub fn check(policies: &Policies, edges: &[Edge], errors: &mut Vec<String>) {
    let mut adjacency = HashMap::<&str, Vec<&Edge>>::new();
    if policies
        .values()
        .flatten()
        .any(|(p, _)| !p.transitive.is_empty())
    {
        for edge in edges {
            if !edge.target.is_empty() && edge.source != edge.target {
                adjacency.entry(&edge.source).or_default().push(edge);
            }
        }
    }
    for (owner, blocks) in policies {
        for (policy, site) in blocks {
            if !policy.transitive.is_empty() {
                transitive(&adjacency, owner, &policy.transitive, site, errors);
            }
            if policy.acyclic {
                let mut graph = Graph::new();
                for Edge {
                    source: from,
                    target: to,
                    loc,
                    ..
                } in edges
                {
                    if within(from, owner)
                        && within(to, owner)
                        && from != to
                        && !graph.contains_edge(from, to)
                    {
                        graph.add_edge(from, to, loc);
                    }
                }
                cycles(&graph, site, errors);
            }
        }
    }
}

fn diagnostic(graph: &Graph<'_>, path: &[&str], rule: &str, site: &str) -> String {
    let mut message = format!("{} violates {rule} at {site}", path.join(" -> "));
    for pair in path.windows(2) {
        let [from, to] = [pair[0], pair[1]];
        let loc = graph.edge_weight(from, to).expect("path edge");
        message.push_str(&format!("\n  {loc}: {from} -> {to}"));
    }
    message
}

// An SCC is not itself an ordered cycle. Follow a real edge and find a return path.
fn cycles(graph: &Graph<'_>, site: &str, errors: &mut Vec<String>) {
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
        errors.push(diagnostic(graph, &path, "acyclic()", site));
    }
}

// Multi-source BFS gives a shortest witness from any module in the selected subtree.
// Examine each final edge before deduplicating vertices: two items can share a module.
fn transitive<'a>(
    adjacency: &HashMap<&'a str, Vec<&'a Edge>>,
    owner: &str,
    rules: &[Rule],
    site: &str,
    errors: &mut Vec<String>,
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
        for &edge in adjacency.get(from).into_iter().flatten() {
            let Edge {
                target: to,
                item,
                loc,
                ..
            } = edge;
            if !reported.contains(to)
                && rules
                    .iter()
                    .any(|rule| rule.decide(to, item) == Some(false))
            {
                reported.insert(to);
                let mut path = vec![to.as_str(), from];
                let mut locations = vec![loc.as_str()];
                let mut current = from;
                while let Some(previous) = parent.get(current) {
                    current = &previous.source;
                    path.push(current);
                    locations.push(&previous.loc);
                }
                path.reverse();
                locations.reverse();
                let mut msg = format!(
                    "{} violates deny_transitive({item}) at {site}",
                    path.join(" -> ")
                );
                for (pair, location) in path.windows(2).zip(locations) {
                    msg.push_str(&format!("\n  {location}: {} -> {}", pair[0], pair[1]));
                }
                errors.push(msg);
            }
            if seen.insert(to) {
                parent.insert(to, edge);
                queue.push_back(to);
            }
        }
    }
}
