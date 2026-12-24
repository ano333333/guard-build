//! Build the view model of each view from an [`Analysis`]. Decisions come from the
//! library; this module only filters, groups and collapses them into typed facts, and
//! `presentation.rs` labels and styles them. Filters see the original paths; --depth
//! collapses afterwards. Arrows always point from the user to the definer.
use crate::{
    Filters,
    model::{Checked, Covers, Decision, Dependency, FacetSummary, Fact, NodeId, Note, ViewModel},
    render::Shape,
};
use import_guard_build::{
    Action, Analysis, Direction, Domain, EffectivePair, Kind, Operation, Reference, RuleInfo,
    Scope, Side, Status, Usage as UsageKind, Verdict,
};
use std::collections::{BTreeMap, BTreeSet};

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

/// Whether --kind names a classification: a kind of definition, a kind of usage or deep.
fn classified(filters: &Filters) -> bool {
    !filters.kinds.is_empty() || !filters.usages.is_empty() || filters.deep
}

/// With --kind, a reference to a definition of one of the kinds, with one of the usages
/// or, for deep, one an incoming(deep) checked: not every reference written through a
/// submodule, only those a declared incoming(deep) applies to.
fn wanted(reference: &Reference, filters: &Filters) -> bool {
    let deep = || (reference.checks.iter()).any(|c| c.direction == Direction::DEEP);
    (!classified(filters)
        || reference.kind.is_some_and(|k| filters.kinds.contains(&k))
        || reference.usage.is_some_and(|u| filters.usages.contains(&u))
        || (filters.deep && deep()))
        && (!filters.local_only || reference.target.is_some())
}

/// Violations per rule, counting only references that pass --kind and --local-only.
/// Graph paths have no kind and no usage, so they count only without --kind.
fn violations(analysis: &Analysis, filters: &Filters) -> BTreeMap<usize, usize> {
    let mut found = BTreeMap::new();
    for reference in analysis.references.iter().filter(|r| wanted(r, filters)) {
        for check in &reference.checks {
            if let Verdict::Denied(id) = check.verdict {
                *found.entry(id).or_default() += 1;
            }
        }
    }
    if !classified(filters) {
        for path in &analysis.paths {
            *found.entry(path.rule).or_default() += 1;
        }
    }
    found
}

/// Declared rules, including those no reference has used.
pub fn rules(analysis: &Analysis, filters: &Filters) -> ViewModel {
    let mut model = ViewModel::default();
    let violations = violations(analysis, filters);
    let keep = |rule: &RuleInfo| {
        let kind_ok = !classified(filters)
            || rule.directions.is_empty()
            || rule.directions.iter().any(|d| match &d.scope {
                Scope::Kind(k) => filters.kinds.contains(k),
                Scope::Usage(u) => filters.usages.contains(u),
                // A range names definitions of any kind, so --kind leaves it out.
                Scope::Item(_) => false,
                Scope::Deep => filters.deep,
                Scope::All => true,
            });
        let allows = matches!(
            rule.operation,
            Operation::Allow | Operation::Expect | Operation::Default(Action::Allow)
        );
        kind_ok
            && !(filters.deny_only && allows)
            && (!filters.violations || violations.contains_key(&rule.id))
    };
    selectors(analysis, filters, &keep, &mut model);
    for rule in analysis.rules.iter().filter(|r| keep(r)) {
        rule_edges(analysis, filters, rule, &mut model);
    }
    model
}

/// Selectors and the owners they select, where a kept rule of the block is shown.
fn selectors(
    analysis: &Analysis,
    filters: &Filters,
    keep: &dyn Fn(&RuleInfo) -> bool,
    model: &mut ViewModel,
) {
    for (index, block) in analysis.blocks.iter().enumerate() {
        let Some(glob) = &block.selector else {
            continue;
        };
        let id = NodeId::Selector {
            glob: glob.clone(),
            module: block.module.clone(),
        };
        if block.selected.is_empty() {
            // A selector matching nothing has no rules, hence no violations.
            if !filters.violations && focused(filters, &[&block.module]) {
                model.node(&id, Shape::Selector);
                model.note(&id, Note::NoMatch);
            }
            continue;
        }
        for module in &block.selected {
            let shown = analysis
                .rules
                .iter()
                .any(|r| r.block == index && &r.owner == module && keep(r));
            if shown && focused(filters, &[module]) {
                model.node(&id, Shape::Selector);
                let owner = NodeId::path(module_node(module, filters));
                model.node(&owner, Shape::Module);
                let fact = Fact::Selects {
                    module: module.clone(),
                };
                model.edge(&id, &owner, fact);
            }
        }
    }
}

/// The edges of one rule, or the acyclic(...) note on its owner.
fn rule_edges(analysis: &Analysis, filters: &Filters, rule: &RuleInfo, model: &mut ViewModel) {
    let owner_path = module_node(&rule.owner, filters);
    let owner = NodeId::path(owner_path.as_str());
    if rule.operation == Operation::Acyclic {
        if focused(filters, &[&rule.owner]) {
            let scope = (owner_path != rule.owner).then(|| rule.owner.clone());
            let depth = rule.depth;
            model.note(&owner, Note::Acyclic { scope, depth });
        }
        return;
    }
    // Without valid declarations no reference was checked, so usage is unknown.
    // An expect is judged by whether a reference needs it, not by whether one matches.
    let unused = analysis.valid
        && match rule.operation {
            Operation::Expect => rule.excused == 0,
            _ => !rule.matched,
        };
    let fact = |covers| Fact::Rule {
        rule: rule.id,
        covers,
        unused,
    };
    // Incoming targets are users of the owner; arrows still point at the definer. An
    // outgoing rule with a scope is drawn like an outgoing one, from the owner to its target.
    let outgoing = rule.directions.iter().any(|d| d.side == Side::Outgoing);
    let ends = |other: NodeId| {
        if outgoing {
            (owner.clone(), other)
        } else {
            (other, owner.clone())
        }
    };
    // A default covers whatever no explicit rule names, drawn per domain. allow_only()
    // permits nothing outside the owner, so it is drawn as the denials it implies.
    if matches!(rule.operation, Operation::Default(_)) || rule.targets.is_empty() {
        let covers = match rule.operation {
            Operation::Default(_) => Covers::Default,
            _ => Covers::Nothing,
        };
        for &domain in &rule.domains {
            if (domain == Domain::External && filters.local_only)
                || !focused(filters, &[&rule.owner])
            {
                continue;
            }
            let others = NodeId::Others(domain);
            model.node(&owner, Shape::Module);
            model.node(&others, Shape::Placeholder);
            let (from, to) = ends(others);
            model.edge(&from, &to, fact(covers.clone()));
        }
        return;
    }
    for target in &rule.targets {
        let path = &target.path;
        if (filters.local_only && path.starts_with("::")) || !focused(filters, &[&rule.owner, path])
        {
            continue;
        }
        let (id, shape) = target_node(analysis, filters, path);
        if id == owner_path {
            continue;
        }
        let id = NodeId::Path(id);
        model.node(&owner, Shape::Module);
        model.node(&id, shape);
        let (from, to) = ends(id);
        model.edge(&from, &to, fact(Covers::Target(target.clone())));
    }
}

/// The node of a rule target: an external path, a pattern, or a (collapsed) module.
fn target_node(analysis: &Analysis, filters: &Filters, path: &str) -> (String, Shape) {
    if path.starts_with("::") {
        let shape = if is_glob(path) {
            Shape::Pattern
        } else {
            Shape::External
        };
        (path.to_owned(), shape)
    } else if is_glob(path) {
        (path.to_owned(), Shape::Pattern)
    } else if filters.depth.is_some() {
        let module = module_of(analysis, path).unwrap_or(path);
        (module_node(module, filters), Shape::Module)
    } else if analysis.modules.iter().any(|m| m == path) {
        (path.to_owned(), Shape::Module)
    } else {
        (path.to_owned(), Shape::Pattern)
    }
}

#[derive(Default)]
struct Usage {
    references: usize,
    violations: usize,
    /// Indexes into `Analysis::references`.
    samples: Vec<usize>,
}

// Qualifiers (the `Type` in `Type::new`) only count when an incoming(kind) rule rejects them.
fn usage(analysis: &Analysis, filters: &Filters) -> BTreeMap<(String, String), Usage> {
    let mut found = BTreeMap::<_, Usage>::new();
    for (index, reference) in analysis.references.iter().enumerate() {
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
        entry.samples.push(index);
    }
    found
}

/// acyclic(...) and deny_transitive violations, keyed by every collapsed step they pass.
/// A step is the pair of modules its reference leads between ([`PathViolation::steps`]),
/// which under acyclic(depth = N) lie inside the vertices the diagnostic names.
/// Paths have no kind and no usage, so --kind hides them.
///
/// [`PathViolation::steps`]: import_guard_build::PathViolation::steps
fn path_steps(analysis: &Analysis, filters: &Filters) -> BTreeMap<(String, String), Vec<usize>> {
    let mut steps = BTreeMap::<_, Vec<usize>>::new();
    if classified(filters) {
        return steps;
    }
    for (index, path) in analysis.paths.iter().enumerate() {
        for (source, target) in &path.steps {
            if !focused(filters, &[source, target]) {
                continue;
            }
            let (from, to) = (module_node(source, filters), module_node(target, filters));
            if from != to {
                steps.entry((from, to)).or_default().push(index);
            }
        }
    }
    steps
}

fn shape(id: &str) -> Shape {
    if id.starts_with("::") {
        Shape::External
    } else {
        Shape::Module
    }
}

/// The nodes of an edge between two (collapsed) module or external paths.
fn ends(model: &mut ViewModel, from: &str, to: &str) -> (NodeId, NodeId) {
    let (from_id, to_id) = (NodeId::path(from), NodeId::path(to));
    model.node(&from_id, shape(from));
    model.node(&to_id, shape(to));
    (from_id, to_id)
}

/// Observed references with counts and violations, including graph path violations.
/// With --violations a violating pair keeps its total reference count.
pub fn dependencies(analysis: &Analysis, filters: &Filters) -> ViewModel {
    let mut model = ViewModel::default();
    let mut usage = usage(analysis, filters);
    let mut steps = path_steps(analysis, filters);
    let keys: BTreeSet<_> = usage.keys().chain(steps.keys()).cloned().collect();
    for key in keys {
        let used = usage.remove(&key).unwrap_or_default();
        let dependency = Dependency {
            references: used.references,
            violations: used.violations,
            samples: used.samples,
            paths: steps.remove(&key).unwrap_or_default(),
        };
        if (filters.violations || filters.deny_only) && !dependency.violating() {
            continue;
        }
        let (from, to) = ends(&mut model, &key.0, &key.1);
        model.edge(&from, &to, Fact::Dependency(dependency));
    }
    model
}

/// Effective decisions of the module pairs collapsed into one edge.
#[derive(Default)]
struct Group {
    statuses: Vec<Status>,
    facets: BTreeMap<Checked, (Vec<Status>, BTreeSet<usize>)>,
    transitive: BTreeSet<usize>,
    pairs: usize,
}

impl Group {
    fn add(&mut self, pair: &EffectivePair) {
        self.statuses.push(pair.status);
        self.pairs += 1;
        self.transitive.extend(&pair.transitive);
        let mut facets = vec![(Direction::OUTGOING, &pair.outgoing)];
        if !pair.external {
            facets.push((Direction::INCOMING, &pair.incoming));
        }
        for (kind, facet) in &pair.outgoing_kinds {
            facets.push((Direction::kind(Side::Outgoing, *kind), facet));
        }
        for (kind, facet) in &pair.kinds {
            facets.push((Direction::kind(Side::Incoming, *kind), facet));
        }
        for (side, usage, facet) in &pair.usages {
            facets.push((Direction::usage(*side, *usage), facet));
        }
        let mut facets: Vec<_> = facets
            .into_iter()
            .map(|(direction, facet)| (Checked::Direction(direction), facet))
            .collect();
        // Only where a range decided something: most pairs have none.
        if pair.items.status != Status::Unconstrained {
            facets.push((Checked::Items, &pair.items));
        }
        if let Some(deep) = &pair.deep {
            facets.push((Checked::Direction(Direction::DEEP), deep));
        }
        for (direction, facet) in facets {
            let entry = self.facets.entry(direction).or_default();
            entry.0.push(facet.status);
            entry.1.extend(&facet.rules);
        }
    }

    fn decision(&self, used: Option<&Usage>) -> Decision {
        let (references, violations) = used.map_or((0, 0), |u| (u.references, u.violations));
        let directions = [Direction::OUTGOING, Direction::INCOMING]
            .into_iter()
            .chain(Kind::ALL.map(|k| Direction::kind(Side::Outgoing, k)))
            .chain(Kind::ALL.map(|k| Direction::kind(Side::Incoming, k)))
            .chain(UsageKind::ALL.map(|u| Direction::usage(Side::Outgoing, u)))
            .chain(UsageKind::ALL.map(|u| Direction::usage(Side::Incoming, u)))
            .map(Checked::Direction)
            .chain([Checked::Items, Checked::Direction(Direction::DEEP)]);
        let facets = directions
            .filter_map(|direction| {
                let (statuses, rules) = self.facets.get(&direction)?;
                Some(FacetSummary {
                    direction,
                    status: Status::combine(statuses.iter().copied()),
                    rules: rules.clone(),
                })
            })
            .collect();
        Decision {
            status: Status::combine(self.statuses.iter().copied()),
            pairs: self.pairs,
            references,
            violations,
            facets,
        }
    }
}

/// Effective pairs that pass the filters, grouped by their collapsed ends.
fn groups(analysis: &Analysis, filters: &Filters) -> BTreeMap<(String, String), Group> {
    let mut groups = BTreeMap::<_, Group>::new();
    // A usage stands for the definitions a reference can use that way: traits for
    // implement; structs, enums and unions for construct.
    let mut kinds = filters.kinds.clone();
    for kind in filters.usages.iter().flat_map(|u| u.kinds()) {
        if !kinds.contains(kind) {
            kinds.push(*kind)
        }
    }
    for pair in analysis.effective(&kinds) {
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
        if from != to {
            groups.entry((from, to)).or_default().add(&pair);
        }
    }
    groups
}

/// Whether the direct decision is drawn: constrained or used, unless filtered out.
fn shown(decision: &Decision, filters: &Filters) -> bool {
    let mut show = decision.status != Status::Unconstrained
        || decision.references > 0
        || filters.include_unconstrained;
    if filters.deny_only {
        show &= matches!(decision.status, Status::Denied | Status::Mixed);
    }
    if filters.violations {
        show &= decision.violations > 0;
    }
    show
}

/// Effective decisions for every module pair, used or not. Graph constraints and their
/// violations are drawn as separate edges from the direct decision.
pub fn effective(analysis: &Analysis, filters: &Filters) -> ViewModel {
    let mut model = ViewModel::default();
    let usage = usage(analysis, filters);
    for (key, group) in groups(analysis, filters) {
        let decision = group.decision(usage.get(&key));
        let (from, to) = key;
        if shown(&decision, filters) {
            let (from, to) = ends(&mut model, &from, &to);
            model.edge(&from, &to, Fact::Decision(decision));
        }
        // The constraint itself; actual violating paths follow below.
        if !group.transitive.is_empty() && !filters.violations {
            let (from, to) = ends(&mut model, &from, &to);
            let rules = group.transitive;
            model.edge(&from, &to, Fact::Transitive { rules });
        }
    }
    for ((from, to), paths) in path_steps(analysis, filters) {
        let (from, to) = ends(&mut model, &from, &to);
        model.edge(&from, &to, Fact::Paths { paths });
    }
    for rule in analysis
        .rules
        .iter()
        .filter(|r| r.operation == Operation::Acyclic)
    {
        let owner = NodeId::path(module_node(&rule.owner, filters));
        if model.nodes.contains_key(&owner) {
            let depth = rule.depth;
            model.note(&owner, Note::Acyclic { scope: None, depth });
        }
    }
    model
}
