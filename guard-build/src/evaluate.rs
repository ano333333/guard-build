//! Compile the declared policies into layers and decide every extracted reference.
//!
//! Deciding is pure: each check returns its verdict with the ids of the rules that
//! matched, and [`Evaluation::matched`] collects them for the report. A rule counts as
//! matched here only when the declarations are valid and one of these happens:
//!
//! - a direct check of an extracted reference (outgoing and incoming of each edge,
//!   outgoing(kind) and incoming(kind) of each edge and qualifier, outgoing(usage) and
//!   incoming(usage) of each edge with a usage, incoming(item = ...) of each edge and
//!   qualifier a range names, incoming(deep) of each edge and qualifier a layer of it
//!   applies to)
//!   walks the layers from
//!   the owner up to, but not into, the referenced subtree, and
//!   - a forbid target of any visited layer matches the path, even above the nearest
//!     matching forbid or a layer that already decided, or
//!   - an allow, allow_only, expect or deny target of a visited layer matches the path, in every
//!     layer up to and including the first one that decides (by explicit rule or by
//!     default), even when another rule of that layer decides or an allow lifts the deny;
//! - a deny_transitive rule is the first of its block's transitive rules whose target
//!   matches an edge reached by the graph search, whether or not the path is reported.
//!
//! Defaults and acyclic() never match by themselves. The report adds decisions and
//! violations on top, except for acyclic(), whose `matched` stays false. Effective
//! pairs, lints and the forbid overlap check never count.
use super::{
    Check, Code, Diagnostic, Direction, Layers, Level, Note, Operation, PathViolation, Policies,
    Reference, RuleInfo, Scope, Side, Verdict, diagnostic, extract::Edge, graph, path, policy,
    specificity,
};
use policy::{Decision, Expects, Hit};
use specificity::Universe;

pub(crate) struct Evaluation {
    /// False when the declarations failed to parse, resolve or compile. The references
    /// are then unchecked and no graph checks ran.
    pub valid: bool,
    /// Edges first, then qualifiers, each in extraction order.
    pub references: Vec<Reference>,
    pub paths: Vec<PathViolation>,
    /// Sorted and deduplicated.
    pub errors: Vec<Diagnostic>,
    /// Indexed by rule id: whether a check matched the rule. All false when invalid.
    pub matched: Vec<bool>,
    /// Indexed by rule id: for an expect, the checks it was needed for. See
    /// [`RuleInfo::excused`]. All zero when invalid.
    pub excused: Vec<usize>,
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
        usage: edge.usage,
        named: edge.named.clone(),
        qualifier,
        checks: vec![],
    }
}

// The diagnostic of a reported path: located at its first step, with a note for the rule
// and one for each step. The message names the vertices of the path and each step the
// modules of the reference that makes it, which differ only under acyclic(depth = N). A deny_transitive path ends with the definition the rule
// matched in place of its module, since the message names the rule and not the match.
fn path_violation(found: &PathViolation, rules: &[RuleInfo]) -> Diagnostic {
    let rule = &rules[found.rule];
    let declaration = rule.declaration();
    let mut path: Vec<&str> = found.path.iter().map(String::as_str).collect();
    let mut steps: Vec<(&str, &str)> = (found.steps.iter())
        .map(|(from, to)| (from.as_str(), to.as_str()))
        .collect();
    if let (Some(last), Some(step), Some(item)) = (path.last_mut(), steps.last_mut(), &found.item) {
        *last = item;
        step.1 = item;
    }
    let steps = steps.into_iter().zip(&found.locations);
    Diagnostic {
        level: Level::Error,
        code: match rule.operation {
            Operation::Acyclic => Code::Acyclic,
            _ => Code::DenyTransitive,
        },
        message: format!("{} violates {declaration}", path.join(" -> ")),
        location: found.locations.first().cloned(),
        rule: Some(found.rule),
        notes: std::iter::once(Note::rule(declaration, &rule.location))
            .chain(rule.reason.as_deref().map(Note::reason))
            .chain(steps.map(|((from, to), location)| Note {
                label: "step".into(),
                message: format!("{from} -> {to}"),
                location: Some(location.clone()),
            }))
            .collect(),
    }
}

/// `errors` holds the declaration errors so far.
pub(crate) fn evaluate(
    policies: &Policies,
    rules: &[RuleInfo],
    universe: Universe,
    edges: &[Edge],
    qualifiers: &[Edge],
    mut errors: Vec<Diagnostic>,
) -> Evaluation {
    let layers = compile(policies, universe, &mut errors);
    check_forbidden(&layers, universe, &mut errors);
    // Invalid declarations have no reliable edge decisions or usage counts.
    if !errors.is_empty() {
        diagnostic::normalize(&mut errors);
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
            excused: vec![0; rules.len()],
            layers,
        };
    }
    let mut matched = vec![false; rules.len()];
    let mut excused = vec![0; rules.len()];
    let mut paths = vec![];
    graph::check(policies, edges, &mut paths, &mut matched);
    errors.extend(paths.iter().map(|p| path_violation(p, rules)));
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
            usage,
            named,
            member,
        } = edge;
        // The layers of incoming(deep) that take this reference: those it is deep for.
        // A qualifier leaves a layer to the reference of its member when the member
        // is defined in that layer's subtree, which the layer checks with the same
        // path; it stands in where the member is defined outside, or nowhere.
        let takes = |at: &str| {
            deep(named, at)
                && !(qualifier && member.as_deref().is_some_and(|m| path::within(m, at)))
        };
        let mut reference = unchecked(edge, qualifier);
        // In this order: outgoing and incoming, which leave qualifiers alone, then
        // outgoing(kind) and incoming(kind), then outgoing(usage) and incoming(usage),
        // then the incoming(item = ...) of each range that names the item, then
        // incoming(deep) where a layer of it applies.
        // The outgoing side walks up from the using module and matches the item; the
        // incoming side walks up from the defining module and matches the using module.
        let mut checks = vec![];
        let mut check = |dir: Direction| {
            let judge =
                |expects| match (dir.side, target) {
                    (Side::Incoming, Some(target)) if dir.scope == Scope::Deep => Some(
                        verdict_where(&layers, target, &dir, Some(source), source, expects, &takes),
                    ),
                    (Side::Outgoing, _) => Some(verdict(
                        &layers,
                        source,
                        &dir,
                        target.as_deref(),
                        item,
                        expects,
                    )),
                    (Side::Incoming, Some(target)) => Some(verdict(
                        &layers,
                        target,
                        &dir,
                        Some(source),
                        source,
                        expects,
                    )),
                    (Side::Incoming, None) => None,
                };
            let Some(decision) = judge(Expects::Kept) else {
                return;
            };
            // An expect is needed for this check when it matched, the check passed and
            // the same check without any expect is denied. Every expect is removed, not
            // one at a time: of two that cover the reference, each alone would look
            // unneeded.
            let mut expects: Vec<usize> = (decision.matched.iter().copied())
                .filter(|&id| rules[id].operation == Operation::Expect)
                .collect();
            expects.sort_unstable();
            expects.dedup();
            if !expects.is_empty()
                && matches!(decision.verdict, Some(Ok(_)))
                && matches!(
                    judge(Expects::Removed).map(|d| d.verdict),
                    Some(Some(Err(_)))
                )
            {
                for id in expects {
                    excused[id] += 1;
                }
            }
            checks.push((dir, decision));
        };
        if !qualifier {
            check(Direction::OUTGOING);
            check(Direction::INCOMING);
        }
        // Only local definitions have a kind, and a usage is on local, unqualified edges
        // only.
        if target.is_some() {
            if let Some(kind) = kind {
                check(Direction::kind(Side::Outgoing, *kind));
                check(Direction::kind(Side::Incoming, *kind));
            }
            if let Some(usage) = usage {
                check(Direction::usage(Side::Outgoing, *usage));
                check(Direction::usage(Side::Incoming, *usage));
            }
        }
        if let Some(target) = target {
            ranges(&layers, target, item, source)
                .into_iter()
                .for_each(&mut check);
            if deep_checked(&layers, target, source, &takes) {
                check(Direction::DEEP);
            }
        }
        for (dir, decision) in checks {
            for &id in &decision.matched {
                matched[id] = true;
            }
            let result = decision.verdict;
            if let Some(Err(Hit { rule, explained_by })) = result {
                let info = &rules[rule];
                let declaration = info.declaration();
                let reason = rules[explained_by].reason.as_deref();
                errors.push(Diagnostic {
                    level: Level::Error,
                    code: match dir.side {
                        Side::Outgoing => Code::Outgoing,
                        Side::Incoming => Code::Incoming,
                    },
                    message: format!("{source} -> {item} violates {declaration}"),
                    location: Some(loc.clone()),
                    rule: Some(rule),
                    notes: std::iter::once(Note::rule(declaration, &info.location))
                        .chain(reason.map(Note::reason))
                        .collect(),
                });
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
    diagnostic::normalize(&mut errors);
    Evaluation {
        valid: true,
        references,
        paths,
        errors,
        matched,
        excused,
        layers,
    }
}

// Compile once per module and direction, including scopes with no actual references.
fn compile(policies: &Policies, universe: Universe, errors: &mut Vec<Diagnostic>) -> Layers {
    let mut layers = Layers::new();
    for (owner, blocks) in policies {
        let directions = blocks
            .iter()
            .flat_map(|block| &block.rules)
            .flat_map(|rule| &rule.directions)
            .collect::<std::collections::HashSet<_>>();
        for dir in directions {
            let layer = policy::Layer::compile(owner, dir, blocks, universe, errors);
            let of_owner = layers.entry(owner.clone()).or_default();
            of_owner.insert(dir.clone(), layer);
        }
    }
    layers
}

fn layer<'a>(layers: &'a Layers, owner: &str, dir: &Direction) -> Option<&'a policy::Layer> {
    layers.get(owner)?.get(dir)
}

/// The `incoming(item = ...)` directions that check a reference from `source` to `item`,
/// a definition of the local module `module`: those of `module` and its ancestors, up
/// to but not into the first one with `source` in its subtree, whose range names the
/// item. Sorted by spelling, each once, however many of the modules declare it.
pub(crate) fn ranges(layers: &Layers, module: &str, item: &str, source: &str) -> Vec<Direction> {
    let mut found = vec![];
    for at in path::ancestors(module) {
        if path::within(source, at) {
            break;
        }
        for dir in layers.get(at).into_iter().flat_map(|l| l.keys()) {
            if let Scope::Item(range) = &dir.scope
                && range.iter().any(|t| policy::hits(t, Some(module), item))
            {
                found.push((dir.keyword(), dir));
            }
        }
    }
    found.sort();
    found.dedup();
    found.into_iter().map(|(_, dir)| dir.clone()).collect()
}

/// Whether a reference that names the modules `named` as written is deep with respect
/// to `owner`: one of them is a proper descendant of `owner`.
pub(crate) fn deep(named: &[String], owner: &str) -> bool {
    named.iter().any(|m| m != owner && path::within(m, owner))
}

/// Whether an `incoming(deep)` layer applies to a reference from `source` whose
/// definition is in the local module `module`: `module` or an ancestor of it, up to but
/// not into the first one with `source` in its subtree, declares `incoming(deep)` and
/// `takes` the reference. Only then is the reference checked by `incoming(deep)`.
fn deep_checked(layers: &Layers, module: &str, source: &str, takes: &dyn Fn(&str) -> bool) -> bool {
    path::ancestors(module)
        .take_while(|at| !path::within(source, at))
        .any(|at| layer(layers, at, &Direction::DEEP).is_some() && takes(at))
}

fn check_forbidden(layers: &Layers, universe: Universe, errors: &mut Vec<Diagnostic>) {
    for (owner, by_direction) in layers {
        for (dir, layer) in by_direction {
            for at in path::ancestors(owner) {
                if let Some(ancestor) = self::layer(layers, at, dir) {
                    layer.check_forbidden(owner, dir, (at, ancestor), universe, errors);
                }
            }
        }
    }
}

// A forbid of the owner or an ancestor wins. Otherwise walk from the owner to the crate
// root and take the first layer with a decision. A layer never applies inside its subtree.
// `expects` says whether the expect rules take part; see [`Expects`].
// `module` is the local module defining `item`, or None for an external path.
pub(crate) fn verdict(
    layers: &Layers,
    owner: &str,
    dir: &Direction,
    module: Option<&str>,
    item: &str,
    expects: Expects,
) -> Decision<Option<Result<Hit, Hit>>> {
    verdict_where(layers, owner, dir, module, item, expects, &|_| true)
}

// Like `verdict`, over the layers of the modules `applies` accepts only; the others are
// passed over as if they declared nothing. `incoming(deep)` takes the layers the
// reference is deep for.
pub(crate) fn verdict_where(
    layers: &Layers,
    owner: &str,
    dir: &Direction,
    module: Option<&str>,
    item: &str,
    expects: Expects,
    applies: &dyn Fn(&str) -> bool,
) -> Decision<Option<Result<Hit, Hit>>> {
    let (mut forbidden, mut decided) = (None, None);
    let mut matched = vec![];
    for at in path::ancestors(owner) {
        if module.is_some_and(|module| path::within(module, at)) {
            break;
        }
        if !applies(at) {
            continue;
        }
        if let Some(layer) = layer(layers, at, dir) {
            // Keep matching forbids above the nearest one, so each is reported as matched.
            let forbid = layer.forbid(module, item);
            matched.extend(forbid.matched);
            if let Some(hit) = forbid.verdict {
                forbidden.get_or_insert(hit);
            }
            if decided.is_none() {
                let decision = layer.decide(module, item, expects);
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
