//! Effective decisions for module pairs, whether or not any reference exists.
//!
//! Each pair is evaluated with the same layers as `check`, once per definition in the
//! target module (and the module itself), so item-level rules and the rules of
//! outgoing(kind) and incoming(kind) show up as mixed results instead of being hidden by
//! a module-level summary.
//!
//! The `incoming(item = ...)` ranges that name a definition are judged for it as well and
//! are part of the overall status; [`EffectivePair::items`] sums them up.
//!
//! A hypothetical reference has no usage, so the rules of outgoing(usage) and
//! incoming(usage) are no part of the overall status. They are reported beside it, in
//! [`EffectivePair::usages`], for the definitions a reference with the usage could name.
//!
//! A hypothetical reference has no written path either, so the rules of incoming(deep)
//! are no part of the overall status. [`EffectivePair::deep`] reports what a reference
//! that names the target module would get.
use super::{
    Analysis, Direction, Domain, Kind, Match, Side, Usage, Verdict,
    evaluate::{deep, ranges, verdict, verdict_where},
    path,
    policy::{self, Expects},
};
use std::collections::{BTreeSet, HashMap};

/// The external group standing for crates that no rule target or reference names.
pub const OTHER_CRATES: &str = "::*";

/// Hypothetical references to evaluate: item path, the kind of its definition and the
/// usage a reference to it could have.
type Classes = Vec<(String, Option<Kind>, Option<Usage>)>;

/// Summary of decisions over a set of hypothetical references.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Status {
    /// No rule decides any of them.
    Unconstrained,
    /// Some are explicitly allowed, the rest are undecided. None is denied.
    PartlyAllowed,
    /// Every one is explicitly allowed.
    Allowed,
    /// Some are denied and some are not.
    Mixed,
    /// Every one is denied.
    Denied,
}

impl Status {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Unconstrained => "unconstrained",
            Self::PartlyAllowed => "partly-allowed",
            Self::Allowed => "allowed",
            Self::Mixed => "mixed",
            Self::Denied => "denied",
        }
    }

    /// Combine summaries of disjoint sets of references.
    pub fn combine(statuses: impl IntoIterator<Item = Status>) -> Status {
        let (mut deny, mut allow, mut free) = (false, false, false);
        let mut any = false;
        for status in statuses {
            any = true;
            match status {
                Self::Unconstrained => free = true,
                Self::Allowed => allow = true,
                Self::PartlyAllowed => {
                    allow = true;
                    free = true
                }
                Self::Denied => deny = true,
                Self::Mixed => {
                    deny = true;
                    free = true
                }
            }
        }
        match (deny, allow, free) {
            _ if !any => Self::Unconstrained,
            (true, false, false) => Self::Denied,
            (true, _, _) => Self::Mixed,
            (false, true, true) => Self::PartlyAllowed,
            (false, true, false) => Self::Allowed,
            (false, false, _) => Self::Unconstrained,
        }
    }

    fn of(verdict: Verdict) -> Self {
        match verdict {
            Verdict::Unconstrained => Self::Unconstrained,
            Verdict::Allowed(_) => Self::Allowed,
            Verdict::Denied(_) => Self::Denied,
        }
    }
}

/// The decisions of one direction, with the rules that made them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facet {
    pub status: Status,
    pub rules: Vec<usize>,
}

impl Facet {
    fn new(verdicts: &[Verdict]) -> Self {
        let rules: BTreeSet<_> = verdicts
            .iter()
            .filter_map(|v| match v {
                Verdict::Allowed(id) | Verdict::Denied(id) => Some(*id),
                Verdict::Unconstrained => None,
            })
            .collect();
        Self {
            status: Status::combine(verdicts.iter().map(|v| Status::of(*v))),
            rules: rules.into_iter().collect(),
        }
    }
}

/// The effective constraint from `source` to `target`, arrows pointing at the definer.
#[derive(Clone, Debug)]
pub struct EffectivePair {
    pub source: String,
    /// A local module, or an external path group starting with `::`. [`OTHER_CRATES`]
    /// stands for unnamed crates when a rule sets an external default.
    pub target: String,
    pub external: bool,
    /// Overall result for direct references, combining every applicable check.
    pub status: Status,
    pub outgoing: Facet,
    /// Always unconstrained for external targets.
    pub incoming: Facet,
    /// incoming(kind) results for the kinds present among the evaluated items.
    pub kinds: Vec<(Kind, Facet)>,
    /// outgoing(kind) results for the same kinds, each over the evaluated items of its
    /// kind. Empty for external targets, which have no kind.
    pub outgoing_kinds: Vec<(Kind, Facet)>,
    /// outgoing(usage) and incoming(usage) results, apart from `status`: what a
    /// reference with that usage would get on top. A usage is listed, its outgoing side
    /// first, only when an evaluated item is a definition a reference can use that way:
    /// a trait for `implement`; a struct, a union, an enum or an enum variant for
    /// `construct` (the enum stands for its variants, also when it has none).
    /// In the order of [`Usage::ALL`].
    pub usages: Vec<(Side, Usage, Facet)>,
    /// deny_transitive rules forbidding any path, independent of `status`.
    pub transitive: Vec<usize>,
    /// The `incoming(item = ...)` results of every range that names an evaluated item,
    /// one verdict per item and range. Unconstrained without rules when no range names
    /// any, and always for external targets.
    pub items: Facet,
    /// The `incoming(deep)` result, apart from `status`, for a reference from `source`
    /// written through the module `target` itself, such as `target::Item`, with its
    /// definition in `target`. Some only when a proper ancestor of `target` declares
    /// `incoming(deep)`, whether or not that ancestor's rules reach `source`: they do
    /// not when `source` is in its subtree, and the result is then unconstrained. None
    /// for every other pair and for external targets.
    pub deep: Option<Facet>,
    /// Number of definitions or paths evaluated for this pair.
    pub count: usize,
}

impl Analysis {
    /// The group shown for an external path: the longest concrete external rule target
    /// containing it, otherwise its crate.
    pub fn external_group(&self, item: &str) -> String {
        path::innermost(&self.external_patterns(), item)
            .cloned()
            .unwrap_or_else(|| {
                let name = item.trim_start_matches("::");
                format!("::{}", name.split("::").next().unwrap_or(name))
            })
    }

    fn external_patterns(&self) -> BTreeSet<String> {
        self.rules
            .iter()
            .flat_map(|r| &r.targets)
            .filter(|t| t.external() && !t.path.contains('*'))
            .map(|t| t.path.clone())
            .collect()
    }

    /// Whether a module or external path is matched by a rule target pattern.
    pub fn matches(pattern: &str, path: &str) -> bool {
        policy::matches_path(pattern, path, false)
    }

    /// Evaluate every ordered pair of distinct modules and every module against each
    /// external group. With `kinds`, only definitions of those kinds are evaluated and
    /// external groups are skipped. Empty when the declarations are invalid.
    pub fn effective(&self, kinds: &[Kind]) -> Vec<EffectivePair> {
        if !self.valid {
            return vec![];
        }
        let mut items = HashMap::<&str, Classes>::new();
        for definition in &self.definitions {
            // No reference constructs an enum by its own path, but its variants are
            // made under its path and an enum may have none yet. So the enum stands for
            // them here, and a module with an enum always reports `construct`.
            let usage = definition
                .usage
                .or((definition.kind == Some(Kind::Enum)).then_some(Usage::Construct));
            items.entry(definition.module.as_str()).or_default().push((
                definition.item.clone(),
                definition.kind,
                usage,
            ));
        }
        let groups = self.external_classes();
        let mut pairs = vec![];
        for source in &self.modules {
            for target in &self.modules {
                if source == target {
                    continue;
                }
                let defined = items.get(target.as_str()).into_iter().flatten().cloned();
                let mut classes: Classes = if kinds.is_empty() {
                    std::iter::once((target.clone(), None, None))
                        .chain(defined)
                        .collect()
                } else {
                    defined
                        .filter(|(_, k, _)| k.is_some_and(|k| kinds.contains(&k)))
                        .collect()
                };
                if classes.is_empty() {
                    // No such definition yet: describe a hypothetical one. It has no
                    // usage, which is reported for actual definitions only.
                    classes = kinds
                        .iter()
                        .map(|k| (format!("{target}::*"), Some(*k), None))
                        .collect();
                }
                pairs.push(self.pair(source, target, false, &classes));
            }
            if kinds.is_empty() {
                for (group, classes) in &groups {
                    pairs.push(self.pair(source, group, true, classes));
                }
            }
        }
        pairs
    }

    // Each group is evaluated for itself, an unnamed member and every observed path in it.
    fn external_classes(&self) -> Vec<(String, Classes)> {
        let mut groups = HashMap::<String, BTreeSet<String>>::new();
        for pattern in self.external_patterns() {
            groups.entry(self.external_group(&pattern)).or_default();
        }
        // An external default also decides crates no rule or reference names.
        if self
            .rules
            .iter()
            .any(|r| r.domains.contains(&Domain::External))
        {
            groups.entry(OTHER_CRATES.to_owned()).or_default();
        }
        for reference in &self.references {
            if reference.target.is_none() {
                groups
                    .entry(self.external_group(&reference.item))
                    .or_default()
                    .insert(reference.item.clone());
            }
        }
        // exact(...) denotes the path alone, so an unnamed member is not part of it.
        let targets: Vec<_> = self.rules.iter().flat_map(|r| &r.targets).collect();
        let exact_only = |group: &str| {
            let mut spelled = targets.iter().filter(|t| t.path == group).peekable();
            spelled.peek().is_some() && spelled.all(|t| t.mode == Match::Exact)
        };
        let mut groups: Vec<_> = groups
            .into_iter()
            .map(|(group, used)| {
                let member = (!exact_only(&group)).then(|| format!("{group}::*"));
                let classes = std::iter::once(group.clone())
                    .chain(member)
                    .chain(used)
                    .map(|item| (item, None, None))
                    .collect();
                (group, classes)
            })
            .collect();
        groups.sort();
        groups
    }

    fn pair(
        &self,
        source: &str,
        target: &str,
        external: bool,
        classes: &[(String, Option<Kind>, Option<Usage>)],
    ) -> EffectivePair {
        let convert = |result: Option<Result<policy::Hit, policy::Hit>>| match result {
            None => Verdict::Unconstrained,
            Some(Ok(hit)) => Verdict::Allowed(hit.rule),
            Some(Err(hit)) => Verdict::Denied(hit.rule),
        };
        let layers = &self.layers;
        let module = (!external).then_some(target);
        let incoming = if external {
            Verdict::Unconstrained
        } else {
            convert(
                verdict(
                    layers,
                    target,
                    &Direction::INCOMING,
                    Some(source),
                    source,
                    Expects::Kept,
                )
                .verdict,
            )
        };
        let mut outgoing = vec![];
        let mut by_kind = HashMap::<Kind, Verdict>::new();
        // outgoing(kind) matches the item like outgoing, so one verdict per item.
        let mut out_by_kind = HashMap::<Kind, Vec<Verdict>>::new();
        // outgoing(usage) likewise, over the items a reference can use that way.
        let mut out_by_usage = HashMap::<Usage, Vec<Verdict>>::new();
        let mut by_range = vec![];
        let mut overall = vec![];
        for (item, kind, usage) in classes {
            if let Some(usage) = usage {
                let dir = Direction::usage(Side::Outgoing, *usage);
                let out =
                    convert(verdict(layers, source, &dir, module, item, Expects::Kept).verdict);
                out_by_usage.entry(*usage).or_default().push(out);
            }
            let out = convert(
                verdict(
                    layers,
                    source,
                    &Direction::OUTGOING,
                    module,
                    item,
                    Expects::Kept,
                )
                .verdict,
            );
            outgoing.push(out);
            let mut checks = vec![out, incoming];
            if let Some(kind) = kind {
                let dir = Direction::kind(Side::Outgoing, *kind);
                let out =
                    convert(verdict(layers, source, &dir, module, item, Expects::Kept).verdict);
                out_by_kind.entry(*kind).or_default().push(out);
                checks.push(out);
                let classified = *by_kind.entry(*kind).or_insert_with(|| {
                    let dir = Direction::kind(Side::Incoming, *kind);
                    convert(
                        verdict(layers, target, &dir, Some(source), source, Expects::Kept).verdict,
                    )
                });
                checks.push(classified);
            }
            if !external {
                for dir in ranges(layers, target, item, source) {
                    let ranged = convert(
                        verdict(layers, target, &dir, Some(source), source, Expects::Kept).verdict,
                    );
                    by_range.push(ranged);
                    checks.push(ranged);
                }
            }
            // One reference is denied by any check, and allowed when one allows it.
            overall.push(if checks.iter().any(|v| matches!(v, Verdict::Denied(_))) {
                Status::Denied
            } else if checks.iter().any(|v| matches!(v, Verdict::Allowed(_))) {
                Status::Allowed
            } else {
                Status::Unconstrained
            });
        }
        let mut kinds: Vec<_> = by_kind
            .into_iter()
            .map(|(kind, v)| (kind, Facet::new(&[v])))
            .collect();
        kinds.sort_by_key(|(k, _)| Kind::ALL.iter().position(|x| x == k));
        let mut outgoing_kinds: Vec<_> = out_by_kind
            .into_iter()
            .map(|(kind, verdicts)| (kind, Facet::new(&verdicts)))
            .collect();
        outgoing_kinds.sort_by_key(|(k, _)| Kind::ALL.iter().position(|x| x == k));
        let mut usages = vec![];
        for usage in Usage::ALL {
            if let Some(verdicts) = out_by_usage.get(&usage) {
                usages.push((Side::Outgoing, usage, Facet::new(verdicts)));
                // incoming(usage) matches the using module, the same for every item.
                let dir = Direction::usage(Side::Incoming, usage);
                let incoming = convert(
                    verdict(layers, target, &dir, Some(source), source, Expects::Kept).verdict,
                );
                usages.push((Side::Incoming, usage, Facet::new(&[incoming])));
            }
        }
        let mut transitive = BTreeSet::new();
        if !external {
            for (owner, blocks) in &self.policies {
                if !path::within(source, owner) {
                    continue;
                }
                for rule in blocks.iter().flat_map(|p| &p.transitive) {
                    if std::iter::once(target)
                        .chain(classes.iter().map(|(i, _, _)| i.as_str()))
                        .any(|item| rule.decide(Some(target), item) == Some(false))
                    {
                        transitive.insert(rule.id);
                    }
                }
            }
        }
        // The reference names `target` alone: deep for every proper ancestor of it.
        let named = [target.to_owned()];
        let deep = (!external
            && (path::ancestors(target).skip(1)).any(|at| {
                layers
                    .get(at)
                    .is_some_and(|l| l.contains_key(&Direction::DEEP))
            }))
        .then(|| {
            let found = verdict_where(
                layers,
                target,
                &Direction::DEEP,
                Some(source),
                source,
                Expects::Kept,
                &|at| deep(&named, at),
            );
            Facet::new(&[convert(found.verdict)])
        });
        EffectivePair {
            source: source.to_owned(),
            target: target.to_owned(),
            external,
            status: Status::combine(overall),
            outgoing: Facet::new(&outgoing),
            incoming: Facet::new(&[incoming]),
            kinds,
            outgoing_kinds,
            usages,
            transitive: transitive.into_iter().collect(),
            items: Facet::new(&by_range),
            deep,
            count: classes.len(),
        }
    }
}
