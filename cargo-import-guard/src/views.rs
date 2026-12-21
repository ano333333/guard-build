//! Build graphs from an [`Analysis`]. Decisions come from the library; this module only
//! filters, groups and labels them. Filters see the original paths; --depth collapses
//! afterwards. Arrows always point from the user to the definer.
use crate::{
    Filters,
    render::{Graph, Shape, Style},
};
use import_guard_build::{
    Action, Analysis, Direction, Domain, Operation, Reference, RuleInfo, Status, Verdict,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const OUTSIDE: &str = "(境界外の自クレート)";
const EXTERNAL: &str = "(外部クレート)";

fn within(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|tail| tail.starts_with("::"))
}

fn is_glob(path: &str) -> bool {
    path.contains(['*', '{'])
}

fn module_of<'a>(analysis: &'a Analysis, path: &str) -> Option<&'a str> {
    analysis
        .modules
        .iter()
        .filter(|m| within(path, m))
        .max_by_key(|m| m.len())
        .map(String::as_str)
}

/// The node of a local module, collapsed by --depth.
fn module_node(module: &str, filters: &Filters) -> String {
    match filters.depth {
        Some(depth) => module
            .split("::")
            .take(depth + 1)
            .collect::<Vec<_>>()
            .join("::"),
        None => module.to_owned(),
    }
}

/// Whether an edge between these original paths survives --focus.
fn focused(filters: &Filters, ends: &[&str]) -> bool {
    let Some(focus) = &filters.focus else {
        return true;
    };
    // A glob only matches paths of its own kind, local or external.
    ends.iter().any(|id| {
        within(id, focus)
            || (is_glob(id)
                && id.starts_with("::") == focus.starts_with("::")
                && Analysis::matches(id, focus))
    })
}

fn describe(analysis: &Analysis, id: usize) -> String {
    let rule = &analysis.rules[id];
    let block = &analysis.blocks[rule.block];
    let directions = directions(rule);
    format!(
        "{}: {}{directions}{}{}({}) at {}",
        rule.owner,
        selector(analysis, rule),
        if directions.is_empty() { "" } else { " " },
        rule.operation.keyword(),
        rule.arguments(),
        block.site
    )
}

fn selector(analysis: &Analysis, rule: &RuleInfo) -> String {
    analysis.blocks[rule.block]
        .selector
        .as_ref()
        .map(|s| format!("for({s}) "))
        .unwrap_or_default()
}

/// `outgoing`, `incoming` or `incoming(struct, enum)`, as declared.
fn directions(rule: &RuleInfo) -> String {
    let kinds: Vec<_> = rule
        .directions
        .iter()
        .filter_map(|d| match d {
            Direction::Classified(k) => Some(k.keyword()),
            _ => None,
        })
        .collect();
    if !kinds.is_empty() {
        return format!("incoming({})", kinds.join(", "));
    }
    rule.directions
        .iter()
        .map(|d| d.keyword())
        .collect::<Vec<_>>()
        .join(", ")
}

fn wanted(reference: &Reference, filters: &Filters) -> bool {
    (filters.kinds.is_empty() || reference.kind.is_some_and(|k| filters.kinds.contains(&k)))
        && (!filters.local_only || reference.target.is_some())
}

/// Violations per rule, counting only references that pass --kind and --local-only.
/// Graph paths have no kind, so they count only without --kind.
fn violations(analysis: &Analysis, filters: &Filters) -> BTreeMap<usize, usize> {
    let mut found = BTreeMap::new();
    for reference in analysis.references.iter().filter(|r| wanted(r, filters)) {
        for check in &reference.checks {
            if let Verdict::Denied(id) = check.verdict {
                *found.entry(id).or_default() += 1;
            }
        }
    }
    if filters.kinds.is_empty() {
        for path in &analysis.paths {
            *found.entry(path.rule).or_default() += 1;
        }
    }
    found
}

/// Declared rules, including those no reference has used.
pub fn rules(analysis: &Analysis, filters: &Filters) -> Graph {
    let mut graph = Graph::default();
    let violations = violations(analysis, filters);
    let keep = |rule: &RuleInfo| {
        let kind_ok = filters.kinds.is_empty()
            || rule.directions.is_empty()
            || rule.directions.iter().any(|d| match d {
                Direction::Classified(k) => filters.kinds.contains(k),
                _ => true,
            });
        let allows = matches!(
            rule.operation,
            Operation::Allow | Operation::Default(Action::Allow)
        );
        kind_ok
            && !(filters.deny_only && allows)
            && (!filters.violations || violations.contains_key(&rule.id))
    };
    for (index, block) in analysis.blocks.iter().enumerate() {
        let Some(glob) = &block.selector else {
            continue;
        };
        let id = format!("for({glob}) @ {}", block.module);
        if block.selected.is_empty() {
            // A selector matching nothing has no rules, hence no violations.
            if !filters.violations && focused(filters, &[&block.module]) {
                graph.node(&id, Shape::Selector);
                graph.note(&id, "(一致するモジュールなし)".into());
            }
            continue;
        }
        for module in &block.selected {
            let shown = analysis
                .rules
                .iter()
                .any(|r| r.block == index && &r.owner == module && keep(r));
            if shown && focused(filters, &[module]) {
                graph.node(&id, Shape::Selector);
                let owner = module_node(module, filters);
                graph.node(&owner, Shape::Module);
                graph.edge(&id, &owner, Style::Selects, "selects".into(), json!(module));
            }
        }
    }
    for rule in analysis.rules.iter().filter(|r| keep(r)) {
        let owner = module_node(&rule.owner, filters);
        let details = json!({"rule": rule.id, "description": describe(analysis, rule.id)});
        if rule.operation == Operation::Acyclic {
            if focused(filters, &[&rule.owner]) {
                let scope = if owner == rule.owner {
                    String::new()
                } else {
                    format!(" ({})", rule.owner)
                };
                graph.note(&owner, format!("acyclic(){scope}"));
            }
            continue;
        }
        // Without valid declarations no reference was checked, so usage is unknown.
        let unused = if analysis.valid && !rule.matched {
            " (未使用)"
        } else {
            ""
        };
        let style = match rule.operation {
            Operation::Allow | Operation::Default(Action::Allow) => Style::Allow,
            Operation::AllowOnly => Style::AllowOnly,
            Operation::Deny | Operation::Default(Action::Deny) => Style::Deny,
            Operation::Forbid => Style::Forbid,
            _ => Style::Transitive,
        };
        let outgoing = rule.directions.contains(&Direction::Outgoing);
        let label = format!(
            "{}{} {}",
            selector(analysis, rule),
            directions(rule),
            rule.operation.keyword()
        );
        // A default covers whatever no explicit rule names, drawn per domain. allow_only()
        // permits nothing outside the owner, so it is drawn as the denials it implies.
        if matches!(rule.operation, Operation::Default(_)) || rule.targets.is_empty() {
            let (label, style) = match rule.operation {
                Operation::Default(_) => (format!("{label}({}){unused}", rule.arguments()), style),
                _ => (format!("{label}() で禁止{unused}"), Style::Deny),
            };
            for domain in &rule.domains {
                let others = match domain {
                    Domain::Local => OUTSIDE,
                    Domain::External if filters.local_only => continue,
                    Domain::External => EXTERNAL,
                };
                if !focused(filters, &[&rule.owner]) {
                    continue;
                }
                graph.node(&owner, Shape::Module);
                graph.node(others, Shape::Placeholder);
                let (from, to) = if outgoing {
                    (owner.as_str(), others)
                } else {
                    (others, owner.as_str())
                };
                graph.edge(from, to, style, label.clone(), details.clone());
            }
            continue;
        }
        for target in &rule.targets {
            let path = &target.path;
            if (filters.local_only && path.starts_with("::"))
                || !focused(filters, &[&rule.owner, path])
            {
                continue;
            }
            let (id, shape) = if path.starts_with("::") {
                let shape = if is_glob(path) {
                    Shape::Pattern
                } else {
                    Shape::External
                };
                (path.clone(), shape)
            } else if is_glob(path) {
                (path.clone(), Shape::Pattern)
            } else if filters.depth.is_some() {
                let module = module_of(analysis, path).unwrap_or(path);
                (module_node(module, filters), Shape::Module)
            } else if analysis.modules.contains(path) {
                (path.clone(), Shape::Module)
            } else {
                (path.clone(), Shape::Pattern)
            };
            if id == owner {
                continue;
            }
            let spelled = target.to_string();
            let suffix = if spelled == id {
                String::new()
            } else {
                format!(" {spelled}")
            };
            graph.node(&owner, Shape::Module);
            graph.node(&id, shape);
            // Incoming targets are users of the owner; arrows still point at the definer.
            let (from, to) = if outgoing {
                (&owner, &id)
            } else {
                (&id, &owner)
            };
            let label = format!("{label}{suffix}{unused}");
            graph.edge(from, to, style, label, details.clone());
        }
    }
    graph
}

fn verdict(v: Verdict) -> Value {
    match v {
        Verdict::Unconstrained => json!({"verdict": "unconstrained"}),
        Verdict::Allowed(rule) => json!({"verdict": "allowed", "rule": rule}),
        Verdict::Denied(rule) => json!({"verdict": "denied", "rule": rule}),
    }
}

fn reference_json(reference: &Reference) -> Value {
    json!({
        "source": reference.source,
        "item": reference.item,
        "location": reference.location,
        "kind": reference.kind.map(|k| k.keyword()),
        "qualifier": reference.qualifier,
        "checks": reference.checks.iter().map(|c| {
            let mut v = verdict(c.verdict);
            v["direction"] = json!(c.direction.keyword());
            v
        }).collect::<Vec<_>>(),
    })
}

#[derive(Default)]
struct Usage {
    references: usize,
    violations: usize,
    samples: Vec<Value>,
}

// Qualifiers (the `Type` in `Type::new`) only count when an incoming(kind) rule rejects them.
fn usage(analysis: &Analysis, filters: &Filters) -> BTreeMap<(String, String), Usage> {
    let mut found = BTreeMap::<_, Usage>::new();
    for reference in &analysis.references {
        if !wanted(reference, filters) || (reference.qualifier && !reference.violates()) {
            continue;
        }
        let target = reference.target.as_deref().unwrap_or(&reference.item);
        if !focused(filters, &[&reference.source, target]) {
            continue;
        }
        let to = match &reference.target {
            Some(target) => module_node(target, filters),
            None => analysis.external_group(&reference.item),
        };
        let from = module_node(&reference.source, filters);
        if from == to {
            continue;
        }
        let entry = found.entry((from, to)).or_default();
        entry.references += usize::from(!reference.qualifier);
        entry.violations += usize::from(reference.violates());
        entry.samples.push(reference_json(reference));
    }
    found
}

/// acyclic() and deny_transitive violations, keyed by every collapsed step they pass.
/// Paths have no kind, so --kind hides them.
fn path_steps(analysis: &Analysis, filters: &Filters) -> BTreeMap<(String, String), Vec<usize>> {
    let mut steps = BTreeMap::<_, Vec<usize>>::new();
    if !filters.kinds.is_empty() {
        return steps;
    }
    for (index, path) in analysis.paths.iter().enumerate() {
        for pair in path.path.windows(2) {
            if !focused(filters, &[&pair[0], &pair[1]]) {
                continue;
            }
            let (from, to) = (
                module_node(&pair[0], filters),
                module_node(&pair[1], filters),
            );
            if from != to {
                steps.entry((from, to)).or_default().push(index);
            }
        }
    }
    steps
}

fn path_label(analysis: &Analysis, paths: &[usize]) -> Vec<String> {
    let labels: BTreeSet<_> = paths
        .iter()
        .map(|&index| {
            let rule = &analysis.rules[analysis.paths[index].rule];
            match rule.operation {
                Operation::Acyclic => format!("acyclic() 違反 ({})", rule.owner),
                _ => format!("deny_transitive 違反 ({})", rule.owner),
            }
        })
        .collect();
    labels.into_iter().collect()
}

fn path_json(analysis: &Analysis, paths: &[usize]) -> Vec<Value> {
    paths
        .iter()
        .map(|&i| {
            let p = &analysis.paths[i];
            json!({"rule": p.rule, "description": describe(analysis, p.rule), "path": p.path, "locations": p.locations})
        })
        .collect()
}

fn shape(id: &str) -> Shape {
    if id.starts_with("::") {
        Shape::External
    } else {
        Shape::Module
    }
}

/// Observed references with counts and violations, including graph path violations.
/// With --violations a violating pair keeps its total reference count.
pub fn dependencies(analysis: &Analysis, filters: &Filters) -> Graph {
    let mut graph = Graph::default();
    let usage = usage(analysis, filters);
    let steps = path_steps(analysis, filters);
    let keys: BTreeSet<_> = usage.keys().chain(steps.keys()).cloned().collect();
    for key in keys {
        let (from, to) = &key;
        let used = usage.get(&key);
        let paths = steps.get(&key).cloned().unwrap_or_default();
        let violations = used.map_or(0, |u| u.violations);
        let violating = violations > 0 || !paths.is_empty();
        if (filters.violations || filters.deny_only) && !violating {
            continue;
        }
        let mut labels = vec![format!("参照 {}", used.map_or(0, |u| u.references))];
        if violations > 0 {
            labels.push(format!("違反 {violations}"));
        }
        labels.extend(path_label(analysis, &paths));
        graph.node(from, shape(from));
        graph.node(to, shape(to));
        let style = if violating {
            Style::Violation
        } else {
            Style::Reference
        };
        let details = json!({
            "references": used.map_or(0, |u| u.references),
            "violations": violations,
            "samples": used.map_or(vec![], |u| u.samples.clone()),
            "paths": path_json(analysis, &paths),
        });
        graph.edge(from, to, style, labels.join(" / "), details);
    }
    graph
}

fn status_label(status: Status) -> &'static str {
    match status {
        Status::Unconstrained => "制約なし",
        Status::PartlyAllowed => "一部明示許可",
        Status::Allowed => "明示許可",
        Status::Mixed => "混在",
        Status::Denied => "禁止",
    }
}

fn facet_label(status: Status) -> &'static str {
    match status {
        Status::Unconstrained => "制約なし",
        Status::PartlyAllowed => "一部許可",
        Status::Allowed => "許可",
        Status::Mixed => "混在",
        Status::Denied => "禁止",
    }
}

#[derive(Default)]
struct Group {
    statuses: Vec<Status>,
    facets: BTreeMap<String, (Vec<Status>, BTreeSet<usize>)>,
    transitive: BTreeSet<usize>,
    pairs: usize,
}

/// Effective decisions for every module pair, used or not. Graph constraints and their
/// violations are drawn as separate edges from the direct decision.
pub fn effective(analysis: &Analysis, filters: &Filters) -> Graph {
    let mut graph = Graph::default();
    let usage = usage(analysis, filters);
    let mut groups = BTreeMap::<(String, String), Group>::new();
    for pair in analysis.effective(&filters.kinds) {
        if (filters.local_only && pair.external) || !focused(filters, &[&pair.source, &pair.target])
        {
            continue;
        }
        let from = module_node(&pair.source, filters);
        let to = if pair.external {
            pair.target.clone()
        } else {
            module_node(&pair.target, filters)
        };
        if from == to {
            continue;
        }
        let group = groups.entry((from, to)).or_default();
        group.statuses.push(pair.status);
        group.pairs += 1;
        group.transitive.extend(&pair.transitive);
        let mut facets = vec![("out".to_owned(), &pair.outgoing)];
        if !pair.external {
            facets.push(("in".to_owned(), &pair.incoming));
        }
        for (kind, facet) in &pair.kinds {
            facets.push((kind.keyword().to_owned(), facet));
        }
        for (name, facet) in facets {
            let entry = group.facets.entry(name).or_default();
            entry.0.push(facet.status);
            entry.1.extend(&facet.rules);
        }
    }
    for ((from, to), group) in &groups {
        let status = Status::combine(group.statuses.iter().copied());
        let used = usage.get(&(from.clone(), to.clone()));
        let (references, violations) = used.map_or((0, 0), |u| (u.references, u.violations));
        let facets: Vec<_> = ["out", "in", "trait", "impl", "fn", "struct", "enum"]
            .iter()
            .filter_map(|name| {
                let (statuses, rules) = group.facets.get(*name)?;
                Some((*name, Status::combine(statuses.iter().copied()), rules))
            })
            .collect();
        let mut show =
            status != Status::Unconstrained || references > 0 || filters.include_unconstrained;
        if filters.deny_only {
            show &= matches!(status, Status::Denied | Status::Mixed);
        }
        if filters.violations {
            show &= violations > 0;
        }
        if show {
            let mut label = status_label(status).to_owned();
            let summary: Vec<_> = facets
                .iter()
                .filter(|(_, s, _)| *s != Status::Unconstrained)
                .map(|(name, s, _)| format!("{name}:{}", facet_label(*s)))
                .collect();
            if !summary.is_empty() {
                label.push_str(&format!(" [{}]", summary.join(" ")));
            }
            if references > 0 {
                label.push_str(&format!(" 参照 {references}"));
            }
            if violations > 0 {
                label.push_str(&format!(" 違反 {violations}"));
            }
            let style = match status {
                Status::Unconstrained => Style::Unconstrained,
                Status::PartlyAllowed => Style::PartlyAllowed,
                Status::Allowed => Style::Allow,
                Status::Mixed => Style::Mixed,
                Status::Denied => Style::Deny,
            };
            let details = json!({
                "status": status.keyword(),
                "pairs": group.pairs,
                "references": references,
                "violations": violations,
                "facets": facets.iter().map(|(name, s, rules)| json!({
                    "direction": match *name { "out" => "outgoing".to_owned(), "in" => "incoming".to_owned(), k => format!("incoming({k})") },
                    "status": s.keyword(),
                    "rules": rules.iter().map(|&id| json!({"id": id, "description": describe(analysis, id)})).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            });
            graph.node(from, shape(from));
            graph.node(to, shape(to));
            graph.edge(from, to, style, label, details);
        }
        // The constraint itself; actual violating paths follow below.
        if !group.transitive.is_empty() && !filters.violations {
            let owners: BTreeSet<_> = group
                .transitive
                .iter()
                .map(|&id| analysis.rules[id].owner.as_str())
                .collect();
            let label = format!(
                "推移的に禁止 deny_transitive ({})",
                owners.into_iter().collect::<Vec<_>>().join(", ")
            );
            let details = json!({
                "status": "transitive-denied",
                "rules": group.transitive.iter().map(|&id| json!({"id": id, "description": describe(analysis, id)})).collect::<Vec<_>>(),
            });
            graph.node(from, shape(from));
            graph.node(to, shape(to));
            graph.edge(from, to, Style::Transitive, label, details);
        }
    }
    for ((from, to), paths) in path_steps(analysis, filters) {
        graph.node(&from, shape(&from));
        graph.node(&to, shape(&to));
        let details = json!({"status": "path-violation", "paths": path_json(analysis, &paths)});
        let label = path_label(analysis, &paths).join(" / ");
        graph.edge(&from, &to, Style::Violation, label, details);
    }
    for rule in analysis
        .rules
        .iter()
        .filter(|r| r.operation == Operation::Acyclic)
    {
        let owner = module_node(&rule.owner, filters);
        if graph.nodes.contains_key(&owner) {
            graph.note(&owner, "acyclic()".into());
        }
    }
    graph
}
