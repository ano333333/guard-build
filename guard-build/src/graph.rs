//! Graph checks use all internal references, including those allowed by direct rules.
use super::{Policies, policy::within};
use petgraph::{
    algo::{astar, kosaraju_scc},
    graphmap::DiGraphMap,
};

// Source module, defining module, item, re-export flag, source location.
type Edge = (String, String, String, bool, String);
type Graph<'a> = DiGraphMap<&'a str, &'a str>;

pub fn check(policies: &Policies, edges: &[Edge], errors: &mut Vec<String>) {
    for (owner, blocks) in policies {
        for (policy, site) in blocks {
            if policy.acyclic {
                let mut graph = Graph::new();
                for (from, to, _, _, loc) in edges {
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
