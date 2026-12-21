//! Compile the declared policies into layers and decide every extracted reference.
//!
//! Deciding is pure: each check returns its verdict with the ids of the rules that
//! matched, and [`Evaluation::matched`] collects them for the report. A rule counts as
//! matched here only when the declarations are valid and one of these happens:
//!
//! - a direct check of an extracted reference (outgoing and incoming of each edge,
//!   incoming(kind) of each edge and qualifier) walks the layers from the owner up to,
//!   but not into, the referenced subtree, and
//!   - a forbid target of any visited layer matches the path, even above the nearest
//!     matching forbid or a layer that already decided, or
//!   - an allow, allow_only or deny target of a visited layer matches the path, in every
//!     layer up to and including the first one that decides (by explicit rule or by
//!     default), even when another rule of that layer decides or an allow lifts the deny;
//! - a deny_transitive rule is the first of its block's transitive rules whose target
//!   matches an edge reached by the graph search, whether or not the path is reported.
//!
//! Defaults and acyclic() never match by themselves. The report adds decisions and
//! violations on top, except for acyclic(), whose `matched` stays false. Effective
//! pairs, lints and the forbid overlap check never count.
use super::{
    Check, Definition, Direction, Layers, Operation, PathViolation, Policies, Reference, RuleInfo,
    Verdict, extract::Edge, graph, path, policy,
};
use policy::{Decision, Hit};

pub(crate) struct Evaluation {
    /// False when the declarations failed to parse, resolve or compile. The references
    /// are then unchecked and no graph checks ran.
    pub valid: bool,
    /// Edges first, then qualifiers, each in extraction order.
    pub references: Vec<Reference>,
    pub paths: Vec<PathViolation>,
    /// Sorted and deduplicated.
    pub errors: Vec<String>,
    /// Indexed by rule id: whether a check matched the rule. All false when invalid.
    pub matched: Vec<bool>,
    /// Compiled once here and kept by the analysis. Incomplete when invalid.
    pub layers: Layers,
}

fn unchecked(edge: &Edge, qualifier: bool) -> Reference {
    Reference {
        source: edge.source.clone(),
        target: edge.target.clone(),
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
        return Evaluation {
            valid: false,
            references: edges
                .iter()
                .map(|e| unchecked(e, false))
                .chain(qualifiers.iter().map(|e| unchecked(e, true)))
                .collect(),
            paths: vec![],
            errors,
            matched: vec![false; rules.len()],
            layers,
        };
    }
    let mut matched = vec![false; rules.len()];
    let mut paths = vec![];
    graph::check(policies, edges, &mut paths, &mut matched);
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
                verdict(
                    &layers,
                    source,
                    Direction::Outgoing,
                    target.as_deref(),
                    item,
                ),
            ));
            if let Some(target) = target {
                checks.push((
                    Direction::Incoming,
                    verdict(&layers, target, Direction::Incoming, Some(source), source),
                ));
            }
        }
        // Only local definitions have a kind.
        if let Some(kind) = kind
            && let Some(target) = target
        {
            let dir = Direction::Classified(*kind);
            checks.push((dir, verdict(&layers, target, dir, Some(source), source)));
        }
        for (dir, decision) in checks {
            for &id in &decision.matched {
                matched[id] = true;
            }
            let result = decision.verdict;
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
    errors.sort();
    errors.dedup();
    Evaluation {
        valid: true,
        references,
        paths,
        errors,
        matched,
        layers,
    }
}

// Compile once per module and direction, including scopes with no actual references.
fn compile(policies: &Policies, errors: &mut Vec<String>) -> Layers {
    let mut layers = Layers::new();
    for (owner, blocks) in policies {
        let directions = blocks
            .iter()
            .flat_map(|(block, _)| &block.rules)
            .flat_map(|rule| rule.directions.iter().copied())
            .collect::<std::collections::HashSet<_>>();
        for dir in directions {
            let layer = policy::Layer::compile(owner, dir, blocks, errors);
            layers.entry(owner.clone()).or_default().insert(dir, layer);
        }
    }
    layers
}

fn layer<'a>(layers: &'a Layers, owner: &str, dir: Direction) -> Option<&'a policy::Layer> {
    layers.get(owner)?.get(&dir)
}

fn check_forbidden(layers: &Layers, definitions: &[Definition], errors: &mut Vec<String>) {
    for (owner, by_direction) in layers {
        for (&dir, layer) in by_direction {
            for at in path::ancestors(owner) {
                if let Some(ancestor) = self::layer(layers, at, dir) {
                    layer.check_forbidden(owner, dir, (at, ancestor), definitions, errors);
                }
            }
        }
    }
}

// A forbid of the owner or an ancestor wins. Otherwise walk from the owner to the crate
// root and take the first layer with a decision. A layer never applies inside its subtree.
// `module` is the local module defining `item`, or None for an external path.
pub(crate) fn verdict<'a>(
    layers: &'a Layers,
    owner: &str,
    dir: Direction,
    module: Option<&str>,
    item: &str,
) -> Decision<Option<Result<Hit<'a>, Hit<'a>>>> {
    let (mut forbidden, mut decided) = (None, None);
    let mut matched = vec![];
    for at in path::ancestors(owner) {
        if module.is_some_and(|module| path::within(module, at)) {
            break;
        }
        if let Some(layer) = layer(layers, at, dir) {
            // Keep matching forbids above the nearest one, so each is reported as matched.
            let forbid = layer.forbid(module, item);
            matched.extend(forbid.matched);
            if let Some(hit) = forbid.verdict {
                forbidden.get_or_insert(hit);
            }
            if decided.is_none() {
                let decision = layer.decide(module, item);
                matched.extend(decision.matched);
                decided = decision.verdict;
            }
        }
    }
    Decision {
        verdict: forbidden.map(Err).or(decided),
        matched,
    }
}
