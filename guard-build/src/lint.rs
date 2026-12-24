//! Warnings for rules that cannot do what they say. They are judged from the declarations,
//! modules and definitions of the active configuration, never from observed references.
//! (The universe handed to the target comparisons also lists referenced items, but no
//! comparison a lint makes involves a `direct` target and reads them.)
//!
//! `unfulfilled_expect` is the exception: it is about the references, like the
//! `unused_allow` of the report, and is here to leave out the rules another lint explains.
use super::{
    Analysis, Code, Diagnostic, Direction, Domain, Level, Location, Match, Note, Operation,
    RuleInfo, Side, Target, model,
};
use crate::path::within;
use crate::policy::matches_path;
use crate::specificity::{Relation, Universe, compare};
use std::collections::HashSet;

fn local(target: &Target) -> bool {
    !target.external()
}

// incoming rules match the module that uses the owner, never an item or external path.
fn incoming(rule: &RuleInfo) -> bool {
    rule.directions
        .first()
        .is_some_and(|d| d.side == Side::Incoming)
}

// outgoing rules of a kind or a usage match definitions of the crate, never an external
// path, which has neither.
fn local_outgoing(rule: &RuleInfo) -> bool {
    rule.directions
        .first()
        .is_some_and(|d| d.side == Side::Outgoing && d.scoped())
}

fn text<'a>(rule: &RuleInfo, targets: impl IntoIterator<Item = &'a Target>) -> String {
    if rule.operation == Operation::Acyclic {
        return rule.declaration();
    }
    model::declaration(&rule.directions, rule.operation, &rule.domains, targets)
}

// Every path the target denotes lies in the owner's subtree, where the owner's own
// direct rules never apply. `direct(P)` is judged as the subtree of `P`.
fn inside(target: &Target, owner: &str, universe: Universe) -> bool {
    let subtree = |path: &str| Target {
        path: path.to_owned(),
        mode: Match::Subtree,
    };
    let target = match target.mode {
        Match::Direct => &subtree(&target.path),
        _ => target,
    };
    matches!(
        compare(target, &subtree(owner), universe),
        Relation::Narrower
            | Relation::Ambiguous {
                equivalent: true,
                ..
            }
    )
}

// Two `direct` targets are the same when their module patterns are equivalent. A
// `direct` target and another kind of target never are.
fn equivalent(a: &Target, b: &Target, universe: Universe) -> bool {
    a == b
        || matches!(
            compare(a, b, universe),
            Relation::Ambiguous {
                equivalent: true,
                ..
            }
        )
}

fn same_targets(a: &[Target], b: &[Target], universe: Universe) -> bool {
    a.iter()
        .all(|x| b.iter().any(|y| equivalent(x, y, universe)))
        && b.iter()
            .all(|y| a.iter().any(|x| equivalent(x, y, universe)))
}

fn same_directions(a: &RuleInfo, b: &RuleInfo) -> bool {
    let mut x = a.directions.clone();
    let mut y = b.directions.clone();
    x.sort();
    y.sort();
    x == y
}

// Whether a local target matches something of the active configuration: a module, or a
// definition unless the target names modules only. direct(P) names modules by P: known
// when a module matches P, even one that defines nothing.
fn known(analysis: &Analysis, target: &Target, modules_only: bool) -> bool {
    let direct = target.mode == Match::Direct;
    let mut candidates = analysis.modules.iter().map(String::as_str).chain(
        analysis
            .definitions
            .iter()
            .filter(|_| !modules_only && !direct)
            .map(|d| d.item.as_str()),
    );
    candidates.any(|c| matches_path(&target.path, c, target.mode != Match::Subtree))
}

/// A warning of the lint `name`, located at the rule or `for` it is about.
pub fn warning(
    name: &'static str,
    location: Option<&Location>,
    rule: Option<usize>,
    message: String,
) -> Diagnostic {
    Diagnostic {
        level: Level::Warning,
        code: Code::Lint(name),
        message,
        location: location.cloned(),
        rule,
        notes: vec![],
    }
}

pub fn warnings(analysis: &Analysis) -> Vec<Diagnostic> {
    let mut out = vec![];
    let universe = Universe {
        modules: &analysis.modules,
        definitions: &analysis.definitions,
        referenced: &analysis.referenced,
    };
    let site = |rule: &RuleInfo| analysis.blocks[rule.block].site.as_str();
    let about = |rule: &RuleInfo, name, message| {
        warning(name, Some(&rule.location), Some(rule.id), message)
    };

    for block in &analysis.blocks {
        if let Some(glob) = &block.selector
            && block.selected.is_empty()
        {
            out.push(warning(
                "unmatched_selector",
                Some(&block.location),
                None,
                format!("for({glob}) in {} selects no module", block.module),
            ));
        }
    }

    // Rules already explained by one warning are left out of the later checks. A target
    // repeated within one invocation is reported once, at the first rule naming it.
    let mut flagged = HashSet::new();
    let mut seen = HashSet::new();
    for rule in &analysis.rules {
        let incoming = incoming(rule);
        for target in rule.targets.iter().filter(|t| local(t)) {
            if known(analysis, target, incoming) {
                continue;
            }
            let direct = target.mode == Match::Direct;
            flagged.insert(rule.id);
            if seen.insert((site(rule), target.to_string(), incoming)) {
                let what = if incoming {
                    "module (incoming targets name the using module)"
                } else if direct {
                    "module (direct targets name the defining module)"
                } else {
                    "module or definition"
                };
                out.push(about(
                    rule,
                    "unknown_target",
                    format!(
                        "{target} in {} of {} matches no active {what}",
                        text(rule, &rule.targets),
                        rule.owner
                    ),
                ));
            }
        }
    }

    // The range of an incoming(item = ...) names definitions like an outgoing target.
    // Reported at the range, once for each owner, whether or not the section has rules:
    // those still apply to the targets of the range that match something.
    for (owner, policies) in &analysis.policies {
        for range in policies.iter().flat_map(|p| &p.ranges) {
            for target in range.targets.iter().filter(|t| !known(analysis, t, false)) {
                let what = if target.mode == Match::Direct {
                    "module (direct targets name the defining module)"
                } else {
                    "module or definition"
                };
                out.push(warning(
                    "unknown_target",
                    Some(&range.location),
                    None,
                    format!(
                        "{target} in {} of {owner} matches no active {what}",
                        Direction::item(range.targets.clone()).keyword()
                    ),
                ));
            }
        }
    }

    for rule in &analysis.rules {
        if flagged.contains(&rule.id) {
            continue;
        }
        let owner = rule.owner.as_str();
        // Nothing is below a module without submodules, so no reference is deep for it.
        // A rule that is also in another scope keeps that half and its other checks.
        if rule.directions.contains(&Direction::DEEP)
            && !(analysis.modules.iter()).any(|m| m != owner && within(m, owner))
        {
            let declaration = model::declaration(
                &[Direction::DEEP],
                rule.operation,
                &rule.domains,
                &rule.targets,
            );
            out.push(about(
                rule,
                "ineffective_rule",
                format!("{declaration} in {owner} never applies: it has no submodules"),
            ));
            if rule.directions.iter().all(|d| *d == Direction::DEEP) {
                flagged.insert(rule.id);
                continue;
            }
        }
        let incoming = incoming(rule);
        let local_outgoing = local_outgoing(rule);
        let (dead, has_local, has_external) = match rule.operation {
            Operation::Allow | Operation::Expect | Operation::Deny | Operation::Forbid => {
                let dead = rule
                    .targets
                    .iter()
                    .filter(|t| {
                        if local(t) {
                            inside(t, owner, universe)
                        } else {
                            incoming || local_outgoing
                        }
                    })
                    .collect::<Vec<_>>();
                if dead.is_empty() {
                    continue;
                }
                let has_local = dead.iter().any(|t| local(t));
                let has_external = dead.iter().any(|t| !local(t));
                (text(rule, dead), has_local, has_external)
            }
            // A default decides every path of its domains that leaves the owner, so only
            // the domains matter, not whether the targets can match. Nothing local leaves
            // the crate root, while external paths always do.
            Operation::AllowOnly | Operation::Default(_) => {
                let has_local = rule.domains.contains(&Domain::Local);
                if rule.domains.contains(&Domain::External) || (has_local && owner != "crate") {
                    continue;
                }
                // allow_only(::x) in incoming or a scoped outgoing sets no default at all.
                let has_external = rule.targets.iter().any(|t| !local(t));
                (text(rule, &rule.targets), has_local, has_external)
            }
            // A cycle needs two vertices, and the owner is the only one without a
            // submodule, whatever the depth.
            Operation::Acyclic => {
                if analysis
                    .modules
                    .iter()
                    .any(|m| m != owner && within(m, owner))
                {
                    continue;
                }
                flagged.insert(rule.id);
                out.push(about(
                    rule,
                    "ineffective_rule",
                    format!(
                        "{} in {owner} never applies: it has no submodules",
                        rule.declaration()
                    ),
                ));
                continue;
            }
            // Paths may leave and re-enter the owner, so no target is out of reach.
            Operation::DenyTransitive => continue,
        };
        let mut reasons = vec![];
        if has_local {
            reasons.push(format!(
                "{owner} does not check references within its own subtree"
            ));
        }
        if has_external && local_outgoing {
            reasons.push(format!(
                "outgoing({}) rules match definitions of this crate, never external paths",
                rule.directions[0].scope.noun()
            ));
        } else if has_external {
            reasons.push("incoming rules match local modules, never external paths".into());
        }
        flagged.insert(rule.id);
        out.push(about(
            rule,
            "ineffective_rule",
            format!("{dead} in {owner} never applies: {}", reasons.join("; ")),
        ));
    }

    // An expect no check needed: nothing matches it, or what it matches is allowed
    // without it. Not when a warning above already says why it cannot be needed.
    for rule in &analysis.rules {
        if rule.operation == Operation::Expect && rule.excused == 0 && !flagged.contains(&rule.id) {
            let mut warning = about(
                rule,
                "unfulfilled_expect",
                format!(
                    "{} in {}: no reference needs this exception",
                    model::call(rule.operation, &rule.domains, &rule.targets),
                    rule.owner
                ),
            );
            warning
                .notes
                .extend(rule.reason.as_deref().map(Note::reason));
            out.push(warning);
        }
    }

    let mut pairs = HashSet::new();
    for (index, b) in analysis.rules.iter().enumerate() {
        if flagged.contains(&b.id) {
            continue;
        }
        for a in &analysis.rules[..index] {
            if a.owner != b.owner || flagged.contains(&a.id) {
                continue;
            }
            // Only when both rules reach the same modules is one of them removable.
            if a.operation == b.operation
                && a.domains == b.domains
                && a.depth == b.depth
                && analysis.blocks[a.block].selected == analysis.blocks[b.block].selected
                && same_directions(a, b)
                && same_targets(&a.targets, &b.targets, universe)
            {
                let (x, y) = (text(a, &a.targets), text(b, &b.targets));
                // The instances a for section yields share their places and are
                // reported once. Two rules of one block that read the same, such as
                // the second and third of three acyclic(), are told apart by theirs.
                let places = (a.location.clone(), b.location.clone());
                if pairs.insert((a.block, b.block, x.clone(), y.clone(), places)) {
                    out.push(about(
                        b,
                        "redundant_rule",
                        format!("{y} in {} repeats {x} at {}", b.owner, a.location),
                    ));
                }
                // One warning for a rule, about the first rule it repeats.
                break;
            }
        }
    }
    out
}
