//! How the view model looks: node ids, notes, edge labels and styles. Every displayed word
//! and every style choice is here; the facts themselves come from `views.rs`.
use crate::{
    model::{Checked, Covers, Decision, Dependency, Fact, NodeId, Note, ViewEdge, ViewModel},
    render::{Graph, Style},
};
use import_guard_build::{Action, Analysis, Direction, Domain, Operation, RuleInfo, Side, Status};
use std::collections::BTreeSet;

/// Lay out a view model as a graph of labeled, styled edges that keep their facts.
pub fn graph(analysis: &Analysis, model: ViewModel) -> Graph<Fact> {
    let mut graph = Graph::default();
    for (id, node) in &model.nodes {
        let id = node_id(id);
        graph.node(&id, node.shape);
        for note in &node.notes {
            graph.note(&id, note_text(note));
        }
    }
    for edge in model.edges {
        let (style, label) = edge_look(analysis, &edge);
        let (from, to) = (node_id(&edge.from), node_id(&edge.to));
        graph.edge(&from, &to, style, label, edge.fact);
    }
    graph
}

pub fn node_id(id: &NodeId) -> String {
    match id {
        NodeId::Path(path) => path.clone(),
        NodeId::Selector { glob, module } => format!("for({glob}) @ {module}"),
        NodeId::Others(Domain::Local) => "(境界外の自クレート)".into(),
        NodeId::Others(Domain::External) => "(外部クレート)".into(),
    }
}

fn note_text(note: &Note) -> String {
    match note {
        Note::NoMatch => "(一致するモジュールなし)".into(),
        Note::Acyclic { scope, depth } => {
            let rule = match depth {
                Some(depth) => format!("acyclic(depth = {depth})"),
                None => "acyclic()".to_owned(),
            };
            match scope {
                Some(scope) => format!("{rule} ({scope})"),
                None => rule,
            }
        }
    }
}

fn edge_look(analysis: &Analysis, edge: &ViewEdge) -> (Style, String) {
    match &edge.fact {
        Fact::Selects { .. } => (Style::Selects, "selects".into()),
        Fact::Rule {
            rule,
            covers,
            unused,
        } => rule_look(analysis, edge, &analysis.rules[*rule], covers, *unused),
        Fact::Dependency(dependency) => dependency_look(analysis, dependency),
        Fact::Decision(decision) => (status_style(decision.status), decision_label(decision)),
        Fact::Transitive { rules } => (Style::Transitive, transitive_label(analysis, rules)),
        Fact::Paths { paths } => (Style::Violation, path_labels(analysis, paths).join(" / ")),
    }
}

fn operation_style(operation: Operation) -> Style {
    match operation {
        Operation::Allow | Operation::Expect | Operation::Default(Action::Allow) => Style::Allow,
        Operation::AllowOnly => Style::AllowOnly,
        Operation::Deny | Operation::Default(Action::Deny) => Style::Deny,
        Operation::Forbid => Style::Forbid,
        Operation::DenyTransitive | Operation::Acyclic => Style::Transitive,
    }
}

fn rule_look(
    analysis: &Analysis,
    edge: &ViewEdge,
    rule: &RuleInfo,
    covers: &Covers,
    unused: bool,
) -> (Style, String) {
    let unused = match (unused, rule.operation) {
        (false, _) => "",
        (true, Operation::Expect) => " (未充足)",
        (true, _) => " (未使用)",
    };
    let declared = format!(
        "{}{} {}",
        selector(analysis, rule),
        Direction::spelling(&rule.directions),
        rule.operation.keyword()
    );
    let style = operation_style(rule.operation);
    match covers {
        Covers::Default => (style, format!("{declared}({}){unused}", rule.arguments())),
        // allow_only() permits nothing outside the owner: drawn as the denials it implies.
        Covers::Nothing => (Style::Deny, format!("{declared}() で禁止{unused}")),
        Covers::Target(target) => {
            // Incoming targets are users of the owner; arrows still point at the definer.
            let node = if rule.directions.iter().any(|d| d.side == Side::Outgoing) {
                &edge.to
            } else {
                &edge.from
            };
            let spelled = target.to_string();
            let suffix = if spelled == node_id(node) {
                String::new()
            } else {
                format!(" {spelled}")
            };
            (style, format!("{declared}{suffix}{unused}"))
        }
    }
}

fn dependency_look(analysis: &Analysis, dependency: &Dependency) -> (Style, String) {
    let mut labels = vec![format!("参照 {}", dependency.references)];
    if dependency.violations > 0 {
        labels.push(format!("違反 {}", dependency.violations));
    }
    labels.extend(path_labels(analysis, &dependency.paths));
    let style = if dependency.violating() {
        Style::Violation
    } else {
        Style::Reference
    };
    (style, labels.join(" / "))
}

/// One label per violated rule, sorted and without duplicates.
fn path_labels(analysis: &Analysis, paths: &[usize]) -> Vec<String> {
    let labels: BTreeSet<_> = paths
        .iter()
        .map(|&index| {
            let rule = &analysis.rules[analysis.paths[index].rule];
            match rule.operation {
                Operation::Acyclic => format!("{} 違反 ({})", rule.declaration(), rule.owner),
                _ => format!("deny_transitive 違反 ({})", rule.owner),
            }
        })
        .collect();
    labels.into_iter().collect()
}

fn status_style(status: Status) -> Style {
    match status {
        Status::Unconstrained => Style::Unconstrained,
        Status::PartlyAllowed => Style::PartlyAllowed,
        Status::Allowed => Style::Allow,
        Status::Mixed => Style::Mixed,
        Status::Denied => Style::Deny,
    }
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

/// The short name of a direction in an effective label: `out`, `in`, `out(fn)`,
/// `in(trait)`, `in(implement)` or, for the `incoming(item = ...)` ranges together,
/// `in(item)`.
fn direction_label(direction: &Checked) -> String {
    let Checked::Direction(direction) = direction else {
        return "in(item)".to_owned();
    };
    let side = match direction.side {
        Side::Outgoing => "out",
        Side::Incoming => "in",
    };
    match direction.scope.keyword() {
        None => side.to_owned(),
        Some(scope) => format!("{side}({scope})"),
    }
}

fn decision_label(decision: &Decision) -> String {
    let mut label = status_label(decision.status).to_owned();
    let summary: Vec<_> = decision
        .facets
        .iter()
        .filter(|f| f.status != Status::Unconstrained)
        .map(|f| {
            format!(
                "{}:{}",
                direction_label(&f.direction),
                facet_label(f.status)
            )
        })
        .collect();
    if !summary.is_empty() {
        label.push_str(&format!(" [{}]", summary.join(" ")));
    }
    if decision.references > 0 {
        label.push_str(&format!(" 参照 {}", decision.references));
    }
    if decision.violations > 0 {
        label.push_str(&format!(" 違反 {}", decision.violations));
    }
    label
}

fn transitive_label(analysis: &Analysis, rules: &BTreeSet<usize>) -> String {
    let owners: BTreeSet<_> = rules
        .iter()
        .map(|&id| analysis.rules[id].owner.as_str())
        .collect();
    format!(
        "推移的に禁止 deny_transitive ({})",
        owners.into_iter().collect::<Vec<_>>().join(", ")
    )
}

/// A rule as declared, with its owner and site.
pub fn describe(analysis: &Analysis, id: usize) -> String {
    let rule = &analysis.rules[id];
    format!(
        "{}: {}{} at {}",
        rule.owner,
        selector(analysis, rule),
        rule.declaration(),
        analysis.blocks[rule.block].site
    )
}

fn selector(analysis: &Analysis, rule: &RuleInfo) -> String {
    analysis.blocks[rule.block]
        .selector
        .as_ref()
        .map(|s| format!("for({s}) "))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FacetSummary;
    use import_guard_build::Kind;

    #[test]
    fn decision_labels_name_constrained_directions_in_order() {
        let facet = |direction, status| FacetSummary {
            direction: Checked::Direction(direction),
            status,
            rules: BTreeSet::new(),
        };
        let decision = Decision {
            status: Status::Mixed,
            pairs: 2,
            references: 3,
            violations: 1,
            facets: vec![
                facet(Direction::OUTGOING, Status::Allowed),
                facet(Direction::INCOMING, Status::Unconstrained),
                facet(
                    Direction::kind(Side::Outgoing, Kind::Function),
                    Status::Denied,
                ),
                facet(Direction::kind(Side::Incoming, Kind::Trait), Status::Mixed),
                FacetSummary {
                    direction: Checked::Items,
                    status: Status::Denied,
                    rules: BTreeSet::new(),
                },
            ],
        };
        assert_eq!(
            decision_label(&decision),
            "混在 [out:許可 out(fn):禁止 in(trait):混在 in(item):禁止] 参照 3 違反 1"
        );
        assert_eq!(status_style(decision.status), Style::Mixed);
    }

    #[test]
    fn placeholders_and_selectors_have_fixed_ids() {
        assert_eq!(
            node_id(&NodeId::Others(Domain::Local)),
            "(境界外の自クレート)"
        );
        assert_eq!(node_id(&NodeId::Others(Domain::External)), "(外部クレート)");
        let selector = NodeId::Selector {
            glob: "*".into(),
            module: "crate".into(),
        };
        assert_eq!(node_id(&selector), "for(*) @ crate");
    }
}
