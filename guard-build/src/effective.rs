//! Effective decisions for module pairs, whether or not any reference exists.
//!
//! Each pair is evaluated with the same layers as `check`, once per definition in the
//! target module (and the module itself), so item-level rules and incoming(kind) rules
//! show up as mixed results instead of being hidden by a module-level summary.
use super::{
    Analysis, Direction, Domain, Kind, Layers, Verdict,
    evaluate::{compile, verdict},
    policy,
};
use std::collections::{BTreeSet, HashMap};

/// The external group standing for crates that no rule target or reference names.
pub const OTHER_CRATES: &str = "::*";

/// Hypothetical references to evaluate: item path and the kind of its definition.
type Classes = Vec<(String, Option<Kind>)>;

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
    /// deny_transitive rules forbidding any path, independent of `status`.
    pub transitive: Vec<usize>,
    /// Number of definitions or paths evaluated for this pair.
    pub items: usize,
}

impl Analysis {
    /// The group shown for an external path: the longest concrete external rule target
    /// containing it, otherwise its crate.
    pub fn external_group(&self, item: &str) -> String {
        self.external_patterns()
            .into_iter()
            .filter(|p| policy::within(item, p))
            .max_by_key(|p| p.len())
            .unwrap_or_else(|| {
                let name = item.trim_start_matches("::");
                format!("::{}", name.split("::").next().unwrap_or(name))
            })
    }

    fn external_patterns(&self) -> BTreeSet<String> {
        self.rules
            .iter()
            .flat_map(|r| &r.targets)
            .filter(|t| t.path.starts_with("::") && !t.path.contains(['*', '{']))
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
        let mut ignored = vec![];
        let layers = compile(&self.policies, &mut ignored);
        let mut items = HashMap::<&str, Vec<(&str, Option<Kind>)>>::new();
        for (module, item, kind) in &self.definitions {
            items
                .entry(module.as_str())
                .or_default()
                .push((item.as_str(), *kind));
        }
        let groups = self.external_classes();
        let mut pairs = vec![];
        for source in &self.modules {
            for target in &self.modules {
                if source == target {
                    continue;
                }
                let mut classes: Vec<(String, Option<Kind>)> = if kinds.is_empty() {
                    std::iter::once((target.clone(), None))
                        .chain(
                            items
                                .get(target.as_str())
                                .into_iter()
                                .flatten()
                                .map(|(i, k)| (i.to_string(), *k)),
                        )
                        .collect()
                } else {
                    items
                        .get(target.as_str())
                        .into_iter()
                        .flatten()
                        .filter(|(_, k)| k.is_some_and(|k| kinds.contains(&k)))
                        .map(|(i, k)| (i.to_string(), *k))
                        .collect()
                };
                if classes.is_empty() {
                    // No such definition yet: describe a hypothetical one.
                    classes = kinds
                        .iter()
                        .map(|k| (format!("{target}::*"), Some(*k)))
                        .collect();
                }
                pairs.push(self.pair(&layers, source, target, false, &classes));
            }
            if kinds.is_empty() {
                for (group, classes) in &groups {
                    pairs.push(self.pair(&layers, source, group, true, classes));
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
            spelled.peek().is_some() && spelled.all(|t| t.exact)
        };
        let mut groups: Vec<_> = groups
            .into_iter()
            .map(|(group, used)| {
                let member = (!exact_only(&group)).then(|| format!("{group}::*"));
                let classes = std::iter::once(group.clone())
                    .chain(member)
                    .chain(used)
                    .map(|item| (item, None))
                    .collect();
                (group, classes)
            })
            .collect();
        groups.sort();
        groups
    }

    fn pair(
        &self,
        layers: &Layers<'_>,
        source: &str,
        target: &str,
        external: bool,
        classes: &[(String, Option<Kind>)],
    ) -> EffectivePair {
        let convert = |result: Option<Result<policy::Hit, policy::Hit>>| match result {
            None => Verdict::Unconstrained,
            Some(Ok(hit)) => Verdict::Allowed(hit.rule),
            Some(Err(hit)) => Verdict::Denied(hit.rule),
        };
        let module = if external { "" } else { target };
        let incoming = if external {
            Verdict::Unconstrained
        } else {
            convert(verdict(layers, target, Direction::Incoming, source, source).verdict)
        };
        let mut outgoing = vec![];
        let mut by_kind = HashMap::<Kind, Verdict>::new();
        let mut overall = vec![];
        for (item, kind) in classes {
            let out = convert(verdict(layers, source, Direction::Outgoing, module, item).verdict);
            outgoing.push(out);
            let mut checks = vec![out, incoming];
            if let Some(kind) = kind {
                let classified = *by_kind.entry(*kind).or_insert_with(|| {
                    let dir = Direction::Classified(*kind);
                    convert(verdict(layers, target, dir, source, source).verdict)
                });
                checks.push(classified);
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
        let mut transitive = BTreeSet::new();
        if !external {
            for (owner, blocks) in &self.policies {
                if !policy::within(source, owner) {
                    continue;
                }
                for rule in blocks.iter().flat_map(|(p, _)| &p.transitive) {
                    if std::iter::once(target)
                        .chain(classes.iter().map(|(i, _)| i.as_str()))
                        .any(|item| rule.decide(target, item) == Some(false))
                    {
                        transitive.insert(rule.id);
                    }
                }
            }
        }
        EffectivePair {
            source: source.to_owned(),
            target: target.to_owned(),
            external,
            status: Status::combine(overall),
            outgoing: Facet::new(&outgoing),
            incoming: Facet::new(&[incoming]),
            kinds,
            transitive: transitive.into_iter().collect(),
            items: classes.len(),
        }
    }
}
