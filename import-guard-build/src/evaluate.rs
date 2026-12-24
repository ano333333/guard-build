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
    Check, Code, Diagnostic, Direction, Kind, Layers, Level, Note, Operation, PathViolation,
    Policies, Reference, RuleInfo, Scope, Side, Usage, Verdict, diagnostic,
    explain::{Effect, LayerTrace, Skip},
    extract::Edge,
    graph, path, policy, specificity,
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
        let mut reference = unchecked(edge, qualifier);
        let probe = Probe {
            source: &edge.source,
            target: edge.target.as_deref(),
            item: &edge.item,
            kind: edge.kind,
            usages: edge.usage.as_slice(),
            named: &edge.named,
            member: edge.member.as_deref(),
            qualifier,
        };
        for judged in judge(&layers, rules, &probe, false) {
            let Judged {
                direction,
                decision,
                expects,
                without_expects,
                trace: _,
            } = judged;
            if matches!(without_expects, Some(Some(Err(_)))) {
                for id in expects {
                    excused[id] += 1;
                }
            }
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
                    code: match direction.side {
                        Side::Outgoing => Code::Outgoing,
                        Side::Incoming => Code::Incoming,
                    },
                    message: format!("{} -> {} violates {declaration}", edge.source, edge.item),
                    location: Some(edge.loc.clone()),
                    rule: Some(rule),
                    notes: std::iter::once(Note::rule(declaration, &info.location))
                        .chain(reason.map(Note::reason))
                        .collect(),
                });
            }
            reference.checks.push(Check {
                direction,
                verdict: convert(result),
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

/// One reference as the checks see it, whether extracted from the source or assumed by
/// [`crate::Analysis::explain`].
pub(crate) struct Probe<'a> {
    pub source: &'a str,
    /// The local module that defines `item`, or None for an external path.
    pub target: Option<&'a str>,
    pub item: &'a str,
    pub kind: Option<Kind>,
    /// At most one for an extracted reference.
    pub usages: &'a [Usage],
    /// See [`Reference::named`].
    pub named: &'a [String],
    /// See [`Edge::member`].
    pub member: Option<&'a str>,
    pub qualifier: bool,
}

/// One check of a reference: a direction that applies to it and what it decided.
pub(crate) struct Judged {
    pub direction: Direction,
    pub decision: Decision<Option<Result<Hit, Hit>>>,
    /// The expects that matched, sorted and each once, when there is one and the check
    /// passed. Empty otherwise.
    pub expects: Vec<usize>,
    /// The verdict of the same check with every expect removed, when `expects` is not
    /// empty. An expect is needed for this check when that verdict denies. Every expect
    /// is removed, not one at a time: of two that cover the reference, each alone would
    /// look unneeded.
    pub without_expects: Option<Option<Result<Hit, Hit>>>,
    /// The layers the check walked, when asked for. Empty otherwise.
    pub trace: Vec<LayerTrace>,
}

pub(crate) fn convert(result: Option<Result<Hit, Hit>>) -> Verdict {
    match result {
        None => Verdict::Unconstrained,
        Some(Ok(hit)) => Verdict::Allowed(hit.rule),
        Some(Err(hit)) => Verdict::Denied(hit.rule),
    }
}

/// Every check of one reference, in the order of [`Reference::checks`]: outgoing and
/// incoming, which leave qualifiers alone, then outgoing(kind) and incoming(kind), then
/// outgoing(usage) and incoming(usage), then the incoming(item = ...) of each range that
/// names the item, then incoming(deep) where a layer of it applies.
///
/// The outgoing side walks up from the using module and matches the item; the incoming
/// side walks up from the defining module and matches the using module.
///
/// `check` and `explain` both decide here. With `traced`, each check also keeps the
/// layers it walked, written by the functions that decide.
pub(crate) fn judge(
    layers: &Layers,
    rules: &[RuleInfo],
    probe: &Probe,
    traced: bool,
) -> Vec<Judged> {
    let &Probe {
        source,
        target,
        item,
        kind,
        usages,
        named,
        member,
        qualifier,
    } = probe;
    // The layers of incoming(deep) that take this reference: those it is deep for.
    // A qualifier leaves a layer to the reference of its member when the member
    // is defined in that layer's subtree, which the layer checks with the same
    // path; it stands in where the member is defined outside, or nowhere.
    let takes =
        |at: &str| deep(named, at) && !(qualifier && member.is_some_and(|m| path::within(m, at)));
    let mut checks = vec![];
    let mut check = |dir: Direction| {
        let judge = |expects, trace: Option<&mut Vec<LayerTrace>>| match (dir.side, target) {
            (Side::Incoming, Some(target)) if dir.scope == Scope::Deep => Some(verdict_where(
                layers,
                target,
                &dir,
                Some(source),
                source,
                expects,
                &takes,
                trace,
            )),
            (Side::Outgoing, _) => Some(verdict_where(
                layers,
                source,
                &dir,
                target,
                item,
                expects,
                &|_| true,
                trace,
            )),
            (Side::Incoming, Some(target)) => Some(verdict_where(
                layers,
                target,
                &dir,
                Some(source),
                source,
                expects,
                &|_| true,
                trace,
            )),
            (Side::Incoming, None) => None,
        };
        let mut trace = vec![];
        let Some(decision) = judge(Expects::Kept, traced.then_some(&mut trace)) else {
            return;
        };
        // An expect is needed for this check when it matched, the check passed and
        // the same check without any expect is denied.
        let mut expects: Vec<usize> = (decision.matched.iter().copied())
            .filter(|&id| rules[id].operation == Operation::Expect)
            .collect();
        expects.sort_unstable();
        expects.dedup();
        if !matches!(decision.verdict, Some(Ok(_))) {
            expects.clear();
        }
        let without_expects = (!expects.is_empty())
            .then(|| judge(Expects::Removed, None).map(|d| d.verdict))
            .flatten();
        checks.push(Judged {
            direction: dir,
            decision,
            expects,
            without_expects,
            trace,
        });
    };
    if !qualifier {
        check(Direction::OUTGOING);
        check(Direction::INCOMING);
    }
    // Only local definitions have a kind, and a usage is on local, unqualified edges
    // only.
    if target.is_some() {
        if let Some(kind) = kind {
            check(Direction::kind(Side::Outgoing, kind));
            check(Direction::kind(Side::Incoming, kind));
        }
        for &usage in usages {
            check(Direction::usage(Side::Outgoing, usage));
            check(Direction::usage(Side::Incoming, usage));
        }
    }
    if let Some(target) = target {
        ranges(layers, target, item, source)
            .into_iter()
            .for_each(&mut check);
        if deep_checked(layers, target, source, &takes) {
            check(Direction::DEEP);
        }
    }
    checks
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
    verdict_where(layers, owner, dir, module, item, expects, &|_| true, None)
}

// Like `verdict`, over the layers of the modules `applies` accepts only; the others are
// passed over as if they declared nothing. `incoming(deep)` takes the layers the
// reference is deep for.
//
// With `trace`, the walk is also written there, one entry per module from the owner
// upward. The verdict is made the same way with or without it:
// - a module without rules in this direction is listed up to the layer that decides;
// - a layer above the one that decides is listed as `above`, with the forbids that match;
// - a layer `applies` passes over, and every layer from the first one whose subtree
//   holds the reference upward, is listed as skipped. Modules without rules in this
//   direction are left out there.
#[allow(clippy::too_many_arguments)]
pub(crate) fn verdict_where(
    layers: &Layers,
    owner: &str,
    dir: &Direction,
    module: Option<&str>,
    item: &str,
    expects: Expects,
    applies: &dyn Fn(&str) -> bool,
    mut trace: Option<&mut Vec<LayerTrace>>,
) -> Decision<Option<Result<Hit, Hit>>> {
    let (mut forbidden, mut decided) = (None, None);
    let mut matched = vec![];
    for at in path::ancestors(owner) {
        if module.is_some_and(|module| path::within(module, at)) {
            if let Some(trace) = trace.as_deref_mut() {
                let skipped = path::ancestors(at)
                    .filter(|up| layer(layers, up, dir).is_some())
                    .map(|up| LayerTrace::skipped(up, Skip::Subtree));
                trace.extend(skipped);
            }
            break;
        }
        if !applies(at) {
            if let Some(trace) = trace.as_deref_mut()
                && layer(layers, at, dir).is_some()
            {
                trace.push(LayerTrace::skipped(at, Skip::NotDeep));
            }
            continue;
        }
        let above = decided.is_some();
        let mut walked = trace.is_some().then(|| LayerTrace {
            owner: at.to_owned(),
            declared: false,
            above,
            skipped: None,
            rules: vec![],
            outcome: None,
            explained_by: None,
        });
        if let Some(layer) = layer(layers, at, dir) {
            // Keep matching forbids above the nearest one, so each is reported as matched.
            let forbid = layer.forbid(module, item, walked.as_mut().map(|w| &mut w.rules));
            matched.extend(forbid.matched);
            if let (Some(_), Some(walked)) = (forbidden, &mut walked) {
                // Only the nearest forbid decides.
                for rule in &mut walked.rules {
                    rule.effect = Effect::MatchedOnly;
                }
            }
            let mut outcome = None;
            if decided.is_none() {
                let rules = walked.as_mut().map(|w| &mut w.rules);
                let decision = layer.decide(module, item, expects, rules);
                matched.extend(decision.matched);
                decided = decision.verdict;
                outcome = decided;
            }
            if let Some(hit) = forbid.verdict {
                forbidden.get_or_insert(hit);
                outcome = Some(Err(hit));
            }
            if let Some(walked) = &mut walked {
                walked.declared = true;
                walked.outcome = outcome.map(|found| convert(Some(found)));
                walked.explained_by = outcome.map(|(Ok(hit) | Err(hit))| hit.explained_by);
            }
        }
        if let (Some(trace), Some(walked)) = (trace.as_deref_mut(), walked)
            && (!above || walked.declared)
        {
            trace.push(walked);
        }
    }
    // No allow, deny or default stands against a forbid.
    if let (Some(trace), Some(forbid)) = (trace, forbidden) {
        for rule in trace.iter_mut().flat_map(|layer| &mut layer.rules) {
            if rule.effect == Effect::Decided {
                rule.effect = Effect::Overridden { by: forbid.rule };
            }
        }
    }
    Decision {
        verdict: forbidden.map(Err).or(decided),
        matched,
    }
}
