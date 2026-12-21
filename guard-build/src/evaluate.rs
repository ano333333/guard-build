//! Compile the declared policies into layers and decide every extracted reference.
//!
//! Deciding records usage on the rules themselves, so the order and set of `verdict`
//! calls is part of the observable result.
use super::{
    Check, Definition, Direction, Layers, Operation, PathViolation, Policies, Reference, RuleInfo,
    Verdict, extract::Edge, graph, policy,
};
use policy::Hit;
use std::collections::HashMap;

pub(crate) struct Evaluation {
    /// False when the declarations failed to parse, resolve or compile. The references
    /// are then unchecked and no graph checks ran.
    pub valid: bool,
    /// Edges first, then qualifiers, each in extraction order.
    pub references: Vec<Reference>,
    pub paths: Vec<PathViolation>,
    /// Sorted and deduplicated.
    pub errors: Vec<String>,
}

fn unchecked(edge: &Edge, qualifier: bool) -> Reference {
    Reference {
        source: edge.source.clone(),
        target: (!edge.target.is_empty()).then(|| edge.target.clone()),
        item: edge.item.clone(),
        location: edge.loc.clone(),
        kind: edge.kind,
        qualifier,
        checks: vec![],
    }
}

/// `errors` holds the declaration errors so far.
pub(crate) fn evaluate(
    policies: &Policies,
    rules: &[RuleInfo],
    definitions: &[Definition],
    edges: &[Edge],
    qualifiers: &[Edge],
    mut errors: Vec<String>,
) -> Evaluation {
    let layers = compile(policies, &mut errors);
    check_forbidden(&layers, definitions, &mut errors);
    // Invalid declarations have no reliable edge decisions or usage counts.
    if !errors.is_empty() {
        errors.sort();
        errors.dedup();
        drop(layers);
        return Evaluation {
            valid: false,
            references: edges
                .iter()
                .map(|e| unchecked(e, false))
                .chain(qualifiers.iter().map(|e| unchecked(e, true)))
                .collect(),
            paths: vec![],
            errors,
        };
    }
    let mut paths = vec![];
    graph::check(policies, edges, &mut paths);
    errors.extend(paths.iter().map(|p| p.message.clone()));
    let mut references = vec![];
    for (edge, qualifier) in edges
        .iter()
        .map(|e| (e, false))
        .chain(qualifiers.iter().map(|e| (e, true)))
    {
        let Edge {
            source,
            target,
            item,
            loc,
            kind,
        } = edge;
        let mut reference = unchecked(edge, qualifier);
        let mut checks = vec![];
        if !qualifier {
            checks.push((
                Direction::Outgoing,
                verdict(&layers, source, Direction::Outgoing, target, item),
            ));
            if !target.is_empty() {
                checks.push((
                    Direction::Incoming,
                    verdict(&layers, target, Direction::Incoming, source, source),
                ));
            }
        }
        if let Some(kind) = kind {
            let dir = Direction::Classified(*kind);
            checks.push((dir, verdict(&layers, target, dir, source, source)));
        }
        for (dir, result) in checks {
            if let Some(Err(Hit { site, rule })) = result {
                let rule = match rules[rule].operation {
                    Operation::Forbid => format!("{} forbid", dir.keyword()),
                    _ => dir.keyword(),
                };
                errors.push(format!(
                    "{loc}: {source} -> {item} violates {rule} at {site}"
                ));
            }
            reference.checks.push(Check {
                direction: dir,
                verdict: match result {
                    None => Verdict::Unconstrained,
                    Some(Ok(hit)) => Verdict::Allowed(hit.rule),
                    Some(Err(hit)) => Verdict::Denied(hit.rule),
                },
            });
        }
        references.push(reference);
    }
    drop(layers);
    errors.sort();
    errors.dedup();
    Evaluation {
        valid: true,
        references,
        paths,
        errors,
    }
}

// Compile once per module and direction, including scopes with no actual references.
pub(crate) fn compile<'a>(policies: &'a Policies, errors: &mut Vec<String>) -> Layers<'a> {
    let mut layers = HashMap::new();
    for (owner, blocks) in policies {
        let directions = blocks
            .iter()
            .flat_map(|(block, _)| &block.rules)
            .flat_map(|rule| rule.directions.iter().copied())
            .collect::<std::collections::HashSet<_>>();
        for dir in directions {
            let layer = policy::Layer::compile(owner, dir, blocks, errors);
            layers.insert((owner.as_str(), dir), layer);
        }
    }
    layers
}

fn check_forbidden(layers: &Layers, definitions: &[Definition], errors: &mut Vec<String>) {
    for (&(owner, dir), layer) in layers {
        let mut at = owner;
        loop {
            if let Some(ancestor) = layers.get(&(at, dir)) {
                layer.check_forbidden(owner, dir, (at, ancestor), definitions, errors);
            }
            let Some((parent, _)) = at.rsplit_once("::") else {
                break;
            };
            at = parent;
        }
    }
}

// A forbid of the owner or an ancestor wins. Otherwise walk from the owner to the crate
// root and take the first layer with a decision. A layer never applies inside its subtree.
pub(crate) fn verdict<'a>(
    layers: &Layers<'a>,
    owner: &str,
    dir: Direction,
    module: &str,
    item: &str,
) -> Option<Result<Hit<'a>, Hit<'a>>> {
    let (mut forbidden, mut decided) = (None, None);
    let mut at = owner;
    while !policy::within(module, at) {
        if let Some(layer) = layers.get(&(at, dir)) {
            // Keep matching forbids above the nearest one, so each is recorded as matched.
            if let Some(hit) = layer.forbid(module, item) {
                forbidden.get_or_insert(hit);
            }
            if decided.is_none() {
                decided = layer.decide(module, item);
            }
        }
        let Some((parent, _)) = at.rsplit_once("::") else {
            break;
        };
        at = parent;
    }
    forbidden.map(Err).or(decided)
}
