//! The view model: which nodes and edges a view shows and why, as typed facts taken from
//! the [`Analysis`](import_guard_build::Analysis). `views.rs` builds it (filtering, grouping,
//! collapsing), `presentation.rs` turns it into labels and styles, and `json.rs` turns the
//! facts into JSON details.
use crate::render::Shape;
use import_guard_build::{Direction, Domain, Status, Target};
use std::collections::{BTreeMap, BTreeSet};

/// What a node stands for. Its displayed id comes from `presentation::node_id`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NodeId {
    /// A module (collapsed by --depth), an external path or a pattern.
    Path(String),
    /// A `for(glob)` selector of the block declared in `module`.
    Selector { glob: String, module: String },
    /// The paths of a domain outside the owner, as a default or an empty allow_only()
    /// covers them.
    Others(Domain),
}

impl NodeId {
    pub fn path(path: impl Into<String>) -> Self {
        Self::Path(path.into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// A selector that selects no module.
    NoMatch,
    /// The node declares acyclic() or, with a `depth`, acyclic(depth = N), or a module
    /// collapsed into it, `scope`, does.
    Acyclic {
        scope: Option<String>,
        depth: Option<usize>,
    },
}

#[derive(Clone, Debug)]
pub struct Node {
    pub shape: Shape,
    pub notes: Vec<Note>,
}

/// Which paths a rule edge stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Covers {
    /// A `default(...)` in one domain, drawn to [`NodeId::Others`].
    Default,
    /// An empty allow_only(), drawn to [`NodeId::Others`] as the denial it implies.
    Nothing,
    /// One target of the rule.
    Target(Target),
}

/// Observed references between two nodes, and graph path violations passing between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    /// References, not counting qualifiers.
    pub references: usize,
    pub violations: usize,
    /// Indexes into `Analysis::references`.
    pub samples: Vec<usize>,
    /// Indexes into `Analysis::paths`.
    pub paths: Vec<usize>,
}

impl Dependency {
    pub fn violating(&self) -> bool {
        self.violations > 0 || !self.paths.is_empty()
    }
}

/// What one facet of an effective decision sums up.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Checked {
    Direction(Direction),
    /// Every `incoming(item = ...)` whose range names a definition of the pair, as
    /// [`EffectivePair::items`] sums them up.
    ///
    /// [`EffectivePair::items`]: import_guard_build::EffectivePair::items
    Items,
}

impl Checked {
    /// The direction as declared, or `incoming(item)` for the ranges together.
    pub fn keyword(&self) -> String {
        match self {
            Self::Direction(direction) => direction.keyword(),
            Self::Items => "incoming(item)".to_owned(),
        }
    }
}

/// The combined decisions of one direction over the grouped pairs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FacetSummary {
    pub direction: Checked,
    pub status: Status,
    pub rules: BTreeSet<usize>,
}

/// The effective decision for direct references between two nodes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub status: Status,
    /// Module pairs grouped into this edge.
    pub pairs: usize,
    pub references: usize,
    pub violations: usize,
    /// Outgoing, incoming, then outgoing(kind) and incoming(kind), each in [`Kind::ALL`]
    /// order, then outgoing(usage) and incoming(usage), each in [`Usage::ALL`] order, for
    /// the directions evaluated, then the `incoming(item = ...)` ranges together when
    /// one names a definition of the pairs.
    ///
    /// [`Kind::ALL`]: import_guard_build::Kind::ALL
    /// [`Usage::ALL`]: import_guard_build::Usage::ALL
    pub facets: Vec<FacetSummary>,
}

/// Why an edge is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    /// A selector selects the owner module `module`.
    Selects { module: String },
    /// A declared rule; `unused` when no reference matched it or, for an expect, when
    /// no reference needs it.
    Rule {
        rule: usize,
        covers: Covers,
        unused: bool,
    },
    /// Observed references (dependencies view).
    Dependency(Dependency),
    /// The direct decision (effective view).
    Decision(Decision),
    /// deny_transitive rules forbidding any path (effective view).
    Transitive { rules: BTreeSet<usize> },
    /// acyclic(...) and deny_transitive violations passing this step (effective view), as
    /// indexes into `Analysis::paths`.
    Paths { paths: Vec<usize> },
}

#[derive(Clone, Debug)]
pub struct ViewEdge {
    pub from: NodeId,
    pub to: NodeId,
    pub fact: Fact,
}

/// Nodes and edges of one view. Edges keep their insertion order and are merged only when
/// presented.
#[derive(Clone, Debug, Default)]
pub struct ViewModel {
    pub nodes: BTreeMap<NodeId, Node>,
    pub edges: Vec<ViewEdge>,
}

impl ViewModel {
    pub fn node(&mut self, id: &NodeId, shape: Shape) {
        let node = self.nodes.entry(id.clone()).or_insert_with(|| Node {
            shape,
            notes: vec![],
        });
        // A module wins over a pattern spelled the same way.
        node.shape = node.shape.min(shape);
    }

    pub fn note(&mut self, id: &NodeId, note: Note) {
        if !self.nodes.contains_key(id) {
            self.node(id, Shape::Module);
        }
        let notes = &mut self.nodes.get_mut(id).unwrap().notes;
        if !notes.contains(&note) {
            notes.push(note)
        }
    }

    pub fn edge(&mut self, from: &NodeId, to: &NodeId, fact: Fact) {
        self.edges.push(ViewEdge {
            from: from.clone(),
            to: to.clone(),
            fact,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_win_over_patterns_and_notes_are_unique() {
        let mut model = ViewModel::default();
        let id = NodeId::path("crate::a");
        let note = Note::Acyclic {
            scope: None,
            depth: None,
        };
        model.note(&id, note.clone());
        model.node(&id, Shape::Pattern);
        model.note(&id, note.clone());
        let node = &model.nodes[&id];
        assert_eq!(node.shape, Shape::Module);
        assert_eq!(node.notes, [note]);
    }
}
