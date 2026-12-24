//! The JSON output: the whole document schema and the details of each edge fact.
//!
//! Objects are `serde_json::Value` maps, which (without serde_json's `preserve_order`)
//! serialize their keys sorted, so the key order in the output is alphabetical whatever
//! the order written here.
use crate::{
    View,
    model::{Dependency, FacetSummary, Fact},
    presentation::describe,
    render::Graph,
};
use import_guard_build::{Analysis, Reference, RuleInfo, Verdict};
use serde_json::{Value, json};

pub fn document(graph: &Graph<Fact>, analysis: &Analysis, view: View) -> String {
    let nodes: Vec<_> = graph
        .nodes
        .values()
        .map(|n| json!({"id": n.id, "kind": n.shape.keyword(), "notes": n.notes}))
        .collect();
    let edges: Vec<_> = graph
        .edges
        .iter()
        .map(|e| {
            json!({
                "from": e.from,
                "to": e.to,
                "style": e.style.keyword(),
                "labels": e.labels,
                "details": e.details.iter().map(|f| details(analysis, f)).collect::<Vec<_>>(),
            })
        })
        .collect();
    let rules: Vec<_> = analysis.rules.iter().map(|r| rule(analysis, r)).collect();
    let view = match view {
        View::Rules => "rules",
        View::Dependencies => "dependencies",
        View::Effective => "effective",
    };
    let document = json!({
        "view": view,
        "arrow": "user -> definer",
        "valid": analysis.valid,
        "nodes": nodes,
        "edges": edges,
        "rules": rules,
        "errors": import_guard_build::display_lines(&analysis.errors),
        "warnings": import_guard_build::display_lines(&analysis.warnings),
    });
    let mut text = serde_json::to_string_pretty(&document).expect("json");
    text.push('\n');
    text
}

fn rule(analysis: &Analysis, r: &RuleInfo) -> Value {
    let block = &analysis.blocks[r.block];
    json!({
        "id": r.id,
        "owner": r.owner,
        "operation": r.operation.keyword(),
        "directions": r.directions.iter().map(|d| d.keyword()).collect::<Vec<_>>(),
        "targets": r.targets.iter().map(ToString::to_string).collect::<Vec<_>>(),
        // default(...) and the deny default implied by allow_only.
        "default": r.operation.default_action().filter(|_| !r.domains.is_empty()).map(|action| json!({
            "action": action.keyword(),
            "domains": r.domains.iter().map(|d| d.keyword()).collect::<Vec<_>>(),
        })),
        "declared_in": block.module,
        "site": block.site,
        "selector": block.selector,
        // The globs the groups of the selector expand to.
        "selectors": block.selectors,
        // The N of acyclic(depth = N); null for acyclic() and every other rule.
        "depth": r.depth,
        "reason": r.reason,
        "decisions": r.decisions,
        "violations": r.violations,
        "excused": r.excused,
    })
}

/// The details of one fact merged into an edge.
fn details(analysis: &Analysis, fact: &Fact) -> Value {
    match fact {
        Fact::Selects { module } => json!(module),
        Fact::Rule { rule, .. } => json!({"rule": rule, "description": describe(analysis, *rule)}),
        Fact::Dependency(dependency) => dependency_details(analysis, dependency),
        Fact::Decision(decision) => json!({
            "status": decision.status.keyword(),
            "pairs": decision.pairs,
            "references": decision.references,
            "violations": decision.violations,
            "facets": decision.facets.iter().map(|f| facet(analysis, f)).collect::<Vec<_>>(),
        }),
        Fact::Transitive { rules } => json!({
            "status": "transitive-denied",
            "rules": rules.iter().map(|&id| rule_ref(analysis, id)).collect::<Vec<_>>(),
        }),
        Fact::Paths { paths: indexes } => {
            json!({"status": "path-violation", "paths": paths(analysis, indexes)})
        }
    }
}

fn dependency_details(analysis: &Analysis, dependency: &Dependency) -> Value {
    json!({
        "references": dependency.references,
        "violations": dependency.violations,
        "samples": dependency
            .samples
            .iter()
            .map(|&index| reference(&analysis.references[index]))
            .collect::<Vec<_>>(),
        "paths": paths(analysis, &dependency.paths),
    })
}

fn facet(analysis: &Analysis, facet: &FacetSummary) -> Value {
    json!({
        "direction": facet.direction.keyword(),
        "status": facet.status.keyword(),
        "rules": facet.rules.iter().map(|&id| rule_ref(analysis, id)).collect::<Vec<_>>(),
    })
}

fn rule_ref(analysis: &Analysis, id: usize) -> Value {
    json!({"id": id, "description": describe(analysis, id)})
}

fn paths(analysis: &Analysis, indexes: &[usize]) -> Vec<Value> {
    indexes
        .iter()
        .map(|&i| {
            let p = &analysis.paths[i];
            json!({"rule": p.rule, "description": describe(analysis, p.rule), "path": p.path, "steps": p.steps.iter().map(|(from, to)| json!({"from": from, "to": to})).collect::<Vec<_>>(), "locations": p.locations.iter().map(ToString::to_string).collect::<Vec<_>>()})
        })
        .collect()
}

fn verdict(v: Verdict) -> Value {
    match v {
        Verdict::Unconstrained => json!({"verdict": "unconstrained"}),
        Verdict::Allowed(rule) => json!({"verdict": "allowed", "rule": rule}),
        Verdict::Denied(rule) => json!({"verdict": "denied", "rule": rule}),
    }
}

fn reference(reference: &Reference) -> Value {
    json!({
        "source": reference.source,
        "item": reference.item,
        "location": reference.location.to_string(),
        "kind": reference.kind.map(|k| k.keyword()),
        "usage": reference.usage.map(|u| u.keyword()),
        "named": reference.named,
        "qualifier": reference.qualifier,
        "checks": reference.checks.iter().map(|c| {
            let mut v = verdict(c.verdict);
            v["direction"] = json!(c.direction.keyword());
            v
        }).collect::<Vec<_>>(),
    })
}
