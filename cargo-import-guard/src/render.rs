//! A small graph model and its Mermaid, Graphviz and JSON renderings.
use crate::View;
use import_guard_build::Analysis;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shape {
    Module,
    External,
    /// A rule target that is not a module, such as a glob or an item.
    Pattern,
    /// A `for(...)` selector.
    Selector,
    /// A placeholder, such as the paths an empty allow_only() or a default(...) covers.
    Placeholder,
}

impl Shape {
    fn keyword(self) -> &'static str {
        match self {
            Self::Module => "module",
            Self::External => "external",
            Self::Pattern => "pattern",
            Self::Selector => "selector",
            Self::Placeholder => "placeholder",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Style {
    Allow,
    AllowOnly,
    Deny,
    Forbid,
    Transitive,
    Selects,
    Reference,
    Violation,
    PartlyAllowed,
    Mixed,
    Unconstrained,
}

impl Style {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::AllowOnly => "allow-only",
            Self::Deny => "deny",
            Self::Forbid => "forbid",
            Self::Transitive => "transitive",
            Self::Selects => "selects",
            Self::Reference => "reference",
            Self::Violation => "violation",
            Self::PartlyAllowed => "partly-allowed",
            Self::Mixed => "mixed",
            Self::Unconstrained => "unconstrained",
        }
    }

    fn color(self) -> &'static str {
        match self {
            Self::Allow | Self::Reference => "#2e7d32",
            Self::AllowOnly => "#1565c0",
            Self::PartlyAllowed => "#66bb6a",
            Self::Deny | Self::Violation => "#c62828",
            Self::Forbid => "#7f0000",
            Self::Mixed => "#ef6c00",
            Self::Transitive => "#6a1b9a",
            Self::Selects | Self::Unconstrained => "#9e9e9e",
        }
    }

    fn dashed(self) -> bool {
        matches!(
            self,
            Self::Deny | Self::Forbid | Self::Transitive | Self::Selects | Self::Unconstrained
        )
    }

    fn thick(self) -> bool {
        matches!(self, Self::Violation | Self::Forbid | Self::Transitive)
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: String,
    pub shape: Shape,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub labels: Vec<String>,
    pub style: Style,
    pub data: Value,
}

#[derive(Default, Debug)]
pub struct Graph {
    pub nodes: BTreeMap<String, Node>,
    pub edges: Vec<Edge>,
}

impl Graph {
    pub fn node(&mut self, id: &str, shape: Shape) {
        let node = self.nodes.entry(id.to_owned()).or_insert_with(|| Node {
            id: id.to_owned(),
            shape,
            notes: vec![],
        });
        // A module wins over a pattern spelled the same way.
        node.shape = node.shape.min(shape);
    }

    pub fn note(&mut self, id: &str, note: String) {
        if !self.nodes.contains_key(id) {
            self.node(id, Shape::Module);
        }
        let notes = &mut self.nodes.get_mut(id).unwrap().notes;
        if !notes.contains(&note) {
            notes.push(note)
        }
    }

    /// Merge with an existing edge of the same endpoints and style.
    pub fn edge(&mut self, from: &str, to: &str, style: Style, label: String, data: Value) {
        if let Some(edge) = self
            .edges
            .iter_mut()
            .find(|e| e.from == from && e.to == to && e.style == style)
        {
            if !edge.labels.contains(&label) {
                edge.labels.push(label);
            }
            if let Value::Array(items) = &mut edge.data {
                items.push(data);
            }
            return;
        }
        self.edges.push(Edge {
            from: from.to_owned(),
            to: to.to_owned(),
            labels: vec![label],
            style,
            data: Value::Array(vec![data]),
        });
    }

    fn ids(&self) -> BTreeMap<&str, String> {
        self.nodes
            .keys()
            .enumerate()
            .map(|(i, id)| (id.as_str(), format!("n{i}")))
            .collect()
    }
}

fn mermaid_text(text: &str) -> String {
    text.replace('"', "#quot;")
        .replace('<', "#lt;")
        .replace('>', "#gt;")
        .replace('|', "#124;")
}

pub fn mermaid(graph: &Graph) -> String {
    let ids = graph.ids();
    let mut out = String::from("flowchart LR\n");
    for node in graph.nodes.values() {
        let mut label = mermaid_text(&node.id);
        for note in &node.notes {
            label.push_str("<br/>");
            label.push_str(&mermaid_text(note));
        }
        let (open, close) = match node.shape {
            Shape::Module => ("[\"", "\"]"),
            Shape::External => ("([\"", "\"])"),
            Shape::Pattern => ("[/\"", "\"/]"),
            Shape::Selector => ("{{\"", "\"}}"),
            Shape::Placeholder => ("((\"", "\"))"),
        };
        out.push_str(&format!(
            "    {}{open}{label}{close}\n",
            ids[node.id.as_str()]
        ));
    }
    let mut styles = vec![];
    for (index, edge) in graph.edges.iter().enumerate() {
        let arrow = match edge.style {
            Style::Selects => "-.-",
            s if s.thick() && !s.dashed() => "==>",
            s if s.dashed() => "-.->",
            _ => "-->",
        };
        let label = mermaid_text(&edge.labels.join(" / "));
        out.push_str(&format!(
            "    {} {arrow}|\"{label}\"| {}\n",
            ids[edge.from.as_str()],
            ids[edge.to.as_str()]
        ));
        let width = if edge.style.thick() { 3 } else { 1 };
        styles.push(format!(
            "    linkStyle {index} stroke:{},stroke-width:{width}px\n",
            edge.style.color()
        ));
    }
    out.extend(styles);
    out
}

fn dot_text(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn dot(graph: &Graph) -> String {
    let ids = graph.ids();
    let mut out = String::from(
        "digraph import_guard {\n    rankdir=LR;\n    node [fontname=\"monospace\"];\n    edge [fontname=\"monospace\", fontsize=10];\n",
    );
    for node in graph.nodes.values() {
        let mut label = dot_text(&node.id);
        for note in &node.notes {
            label.push_str("\\n");
            label.push_str(&dot_text(note));
        }
        let shape = match node.shape {
            Shape::Module => "box",
            Shape::External => "ellipse",
            Shape::Pattern => "parallelogram",
            Shape::Selector => "hexagon",
            Shape::Placeholder => "circle",
        };
        let peripheries = if node.notes.iter().any(|n| n.starts_with("acyclic")) {
            ", peripheries=2"
        } else {
            ""
        };
        out.push_str(&format!(
            "    {} [label=\"{label}\", shape={shape}{peripheries}];\n",
            ids[node.id.as_str()]
        ));
    }
    for edge in &graph.edges {
        let mut style = vec![];
        if edge.style.dashed() {
            style.push("dashed")
        }
        if edge.style.thick() {
            style.push("bold")
        }
        let arrow = if edge.style == Style::Selects {
            ", arrowhead=none"
        } else {
            ""
        };
        out.push_str(&format!(
            "    {} -> {} [label=\"{}\", color=\"{}\", fontcolor=\"{}\", style=\"{}\"{arrow}];\n",
            ids[edge.from.as_str()],
            ids[edge.to.as_str()],
            dot_text(&edge.labels.join("\n")).replace('\n', "\\n"),
            edge.style.color(),
            edge.style.color(),
            if style.is_empty() {
                "solid".to_owned()
            } else {
                style.join(",")
            },
        ));
    }
    out.push_str("}\n");
    out
}

pub fn json(graph: &Graph, analysis: &Analysis, view: View) -> String {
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
                "details": e.data,
            })
        })
        .collect();
    let rules: Vec<_> = analysis
        .rules
        .iter()
        .map(|r| {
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
                "decisions": r.decisions,
                "violations": r.violations,
            })
        })
        .collect();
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
        "errors": analysis.errors,
        "warnings": analysis.warnings,
    });
    let mut text = serde_json::to_string_pretty(&document).expect("json");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Graph {
        let mut graph = Graph::default();
        graph.node("crate::a", Shape::Module);
        graph.node("::std::fs", Shape::External);
        graph.note("crate::a", "acyclic()".into());
        graph.edge(
            "crate::a",
            "::std::fs",
            Style::Deny,
            "outgoing deny".into(),
            json!(1),
        );
        graph.edge(
            "crate::a",
            "::std::fs",
            Style::Deny,
            "for(**) outgoing deny".into(),
            json!(2),
        );
        graph.edge(
            "crate::a",
            "::std::fs",
            Style::Deny,
            "outgoing deny".into(),
            json!(3),
        );
        graph
    }

    #[test]
    fn edges_merge_and_render_with_styles() {
        let graph = sample();
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].labels.len(), 2);
        let text = mermaid(&graph);
        assert!(text.starts_with("flowchart LR\n"), "{text}");
        assert!(text.contains("n1[\"crate::a<br/>acyclic()\"]"), "{text}");
        assert!(
            text.contains("n1 -.->|\"outgoing deny / for(**) outgoing deny\"| n0"),
            "{text}"
        );
        assert!(text.contains("linkStyle 0 stroke:#c62828"), "{text}");
        let text = dot(&graph);
        assert!(
            text.contains("peripheries=2") && text.contains("style=\"dashed\""),
            "{text}"
        );
    }

    #[test]
    fn labels_are_escaped() {
        assert_eq!(mermaid_text("a<\"b\">|c"), "a#lt;#quot;b#quot;#gt;#124;c");
        assert_eq!(dot_text("a\"b"), "a\\\"b");
    }
}
