//! What a change of the source did to the constraints: the answers of two analyses of
//! one crate, a base and a head, to the same questions.
//!
//! A question is what [`Analysis::explain`] takes: a using module, a path and what the
//! reference is assumed to be. Both analyses answer it with [`judge`], the function
//! `check` decides every extracted reference with, and the answers are compared by their
//! [`Strength`]. Nothing is decided here.
//!
//! The questions are those both analyses can answer:
//! - from every module both have to every other module both have, and to each
//!   definition of it that both have with the same kind; once as a plain reference,
//!   once for each usage a reference to the definition can have, and once written
//!   through the defining module where an ancestor of it declares `incoming(deep)` in
//!   either analysis;
//! - from every module both have to every external path a rule target or a reference
//!   of either analysis spells. An external path is judged by its spelling alone, so
//!   either analysis answers for a path only the other one names.
//!
//! Apart from the direct decisions, the `deny_transitive` rules that reach a pair of
//! modules and the `acyclic` rules of a module are compared by their presence.
use super::{
    Analysis, Definition, Direction, Domain, Kind, Operation, Scope, Usage,
    effective::OTHER_CRATES,
    evaluate::{Probe, judge},
    path,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// How firmly a question is answered with no, weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Strength {
    /// No check denies, with or without the expects: allowed or unconstrained.
    Free,
    /// No check denies, and one would with every `expect` removed.
    Excused,
    /// A check denies, none by a `forbid`.
    Denied,
    /// A `forbid` denies a check: no allow or default of any layer lifts it.
    Forbidden,
}

impl Strength {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Excused => "excused",
            Self::Denied => "denied",
            Self::Forbidden => "forbidden",
        }
    }
}

/// What kind of constraint changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Subject {
    /// The direct decision for a reference.
    Direct,
    /// Whether a `deny_transitive` forbids one module to reach another over any path.
    Transitive,
    /// Whether a module declares `acyclic`.
    Acyclic,
}

/// One answer that changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The using module. For [`Subject::Acyclic`], the module that declares `acyclic`.
    pub source: String,
    /// The path referred to: a definition, a module or an external path. For
    /// [`Subject::Transitive`] the module reached, and for [`Subject::Acyclic`] the
    /// declaring module again.
    pub target: String,
    /// The local module that defines `target`. None for an external path.
    pub module: Option<String>,
    /// The kind of the definition, as in [`crate::Explanation::kind`].
    pub kind: Option<Kind>,
    /// [`Scope::Usage`] or [`Scope::Deep`] for a question that assumes it, as
    /// [`crate::Query::assume`] does. Listed only when the plain question about the
    /// same reference did not change the same way.
    pub assume: Option<Scope>,
    pub before: Strength,
    pub after: Strength,
}

/// The answers that changed for one reason: a rule of the base and a rule of the head.
#[derive(Clone, Debug)]
pub struct Cause {
    /// A rule of the base analysis, an index into its [`Analysis::rules`]. Among the
    /// loosened causes, the rule that denied (or excused) there, the one of the first
    /// such check. Among the tightened ones, the rule that decided there the check the
    /// head now denies, if any did. The instances one `for(...)` section yields count
    /// as one rule, and the first of them stands here.
    pub base: Option<usize>,
    /// A rule of the head analysis, likewise: the rule that now denies (or excuses)
    /// among the tightened causes, and the rule that now decides the check the base
    /// denied among the loosened ones, if any does.
    pub head: Option<usize>,
    pub subject: Subject,
    /// In the order of source, then target, then assumption.
    pub changes: Vec<Change>,
}

/// A module whose `acyclic` rules changed their depth: both analyses check it for
/// cycles, over different units, and neither finds every cycle the other does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reshaped {
    pub owner: String,
    /// The `acyclic` rules of the owner in the base analysis.
    pub base: Vec<usize>,
    /// Those in the head analysis.
    pub head: Vec<usize>,
}

/// The result of [`diff`].
#[derive(Clone, Debug, Default)]
pub struct Diff {
    /// Answers that got weaker, by cause, the cause with the most changes first.
    pub loosened: Vec<Cause>,
    /// Answers that got stronger, likewise.
    pub tightened: Vec<Cause>,
    /// `acyclic` rules that changed their depth only, by owner.
    pub changed: Vec<Reshaped>,
    /// Modules only the head has, sorted. No question about them is compared.
    pub added_modules: Vec<String>,
    /// Modules only the base has, sorted.
    pub removed_modules: Vec<String>,
}

/// Why two analyses cannot be compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffError {
    /// The declarations of the base are invalid ([`Analysis::valid`] is false).
    InvalidBase,
    /// Those of the head are.
    InvalidHead,
}

impl std::fmt::Display for DiffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let side = match self {
            Self::InvalidBase => "base",
            Self::InvalidHead => "head",
        };
        write!(
            f,
            "the declarations of the {side} are invalid; decisions are unavailable"
        )
    }
}

impl std::error::Error for DiffError {}

/// One analysis's answer to a question.
struct Answer {
    strength: Strength,
    /// The rule that gives the strength and the check it decided: the forbid, else the
    /// deny or default, of the first check so denied; else the first expect of the
    /// first check that needs one. None when free.
    by: Option<(usize, Direction)>,
    /// For each check, the rule that decided it: the first expect that matched when it
    /// passed with one. None for an unconstrained check.
    checks: Vec<(Direction, Option<usize>)>,
}

impl Answer {
    fn decided(&self, direction: &Direction) -> Option<usize> {
        (self.checks.iter())
            .find(|(d, _)| d == direction)
            .and_then(|(_, rule)| *rule)
    }
}

struct Question<'a> {
    source: &'a str,
    /// The defining local module. None for an external path.
    module: Option<&'a str>,
    item: &'a str,
    kind: Option<Kind>,
    usage: Option<Usage>,
    deep: bool,
}

impl Analysis {
    fn answer(&self, question: &Question) -> Answer {
        let usages: Vec<Usage> = question.usage.into_iter().collect();
        // Written through the defining module, as `explain` assumes for `deep`.
        let mut named: Vec<String> = (question.module.filter(|_| question.deep).into_iter())
            .flat_map(path::ancestors)
            .map(str::to_owned)
            .collect();
        named.reverse();
        let probe = Probe {
            source: question.source,
            target: question.module,
            item: question.item,
            kind: question.kind,
            usages: &usages,
            named: &named,
            member: None,
            qualifier: false,
        };
        let judged = judge(&self.layers, &self.rules, &probe, false);
        let denial = |forbid: bool| {
            judged.iter().find_map(|j| match j.decision.verdict {
                Some(Err(hit))
                    if !forbid || self.rules[hit.rule].operation == Operation::Forbid =>
                {
                    Some((hit.rule, j.direction.clone()))
                }
                _ => None,
            })
        };
        let excuse = || {
            judged.iter().find_map(|j| {
                let needed = matches!(j.without_expects, Some(Some(Err(_))));
                (needed.then(|| j.expects.first().copied()).flatten())
                    .map(|rule| (rule, j.direction.clone()))
            })
        };
        let (strength, by) = if let Some(by) = denial(true) {
            (Strength::Forbidden, Some(by))
        } else if let Some(by) = denial(false) {
            (Strength::Denied, Some(by))
        } else if let Some(by) = excuse() {
            (Strength::Excused, Some(by))
        } else {
            (Strength::Free, None)
        };
        let checks = judged
            .into_iter()
            .map(|j| {
                let rule = match j.decision.verdict {
                    None => None,
                    Some(Err(hit)) => Some(hit.rule),
                    Some(Ok(hit)) => Some(j.expects.first().copied().unwrap_or(hit.rule)),
                };
                (j.direction, rule)
            })
            .collect();
        Answer {
            strength,
            by,
            checks,
        }
    }

    /// For each rule, the first rule declared at the same place with the same text: one
    /// `for(...)` section yields a rule per selected module.
    fn canonical(&self) -> Vec<usize> {
        let mut first = HashMap::new();
        (self.rules.iter())
            .map(|rule| {
                let location = &rule.location;
                let key = (
                    location.file.clone(),
                    location.line,
                    location.column,
                    rule.declaration(),
                );
                *first.entry(key).or_insert(rule.id)
            })
            .collect()
    }

    /// Whether a proper ancestor of `module` declares `incoming(deep)`.
    fn deep_above(&self, module: &str) -> bool {
        path::ancestors(module).skip(1).any(|at| {
            (self.layers.get(at)).is_some_and(|layers| layers.contains_key(&Direction::DEEP))
        })
    }

    /// The external paths to ask about: every concrete external rule target with a
    /// name below it, every external path a reference names, and, with a default for
    /// external paths, a crate nothing names.
    fn external_probes(&self, probes: &mut BTreeSet<String>) {
        for pattern in self.external_patterns() {
            probes.insert(format!("{pattern}::*"));
            probes.insert(pattern);
        }
        for reference in &self.references {
            if reference.target.is_none() {
                probes.insert(reference.item.clone());
            }
        }
        if (self.rules.iter()).any(|r| r.domains.contains(&Domain::External)) {
            probes.insert(OTHER_CRATES.to_owned());
            probes.insert(format!("{OTHER_CRATES}::*"));
        }
    }

    /// The `acyclic` rules by owner.
    fn acyclic(&self) -> BTreeMap<&str, Vec<usize>> {
        let mut found = BTreeMap::<&str, Vec<usize>>::new();
        for rule in &self.rules {
            if rule.operation == Operation::Acyclic {
                found.entry(&rule.owner).or_default().push(rule.id);
            }
        }
        found
    }
}

/// The causes of one side of the comparison, loosened or tightened, while they grow.
#[derive(Default)]
struct Causes {
    index: HashMap<(Option<usize>, Option<usize>, Subject), usize>,
    causes: Vec<Cause>,
}

impl Causes {
    fn add(&mut self, base: Option<usize>, head: Option<usize>, subject: Subject, change: Change) {
        let causes = &mut self.causes;
        let at = *self.index.entry((base, head, subject)).or_insert_with(|| {
            causes.push(Cause {
                base,
                head,
                subject,
                changes: vec![],
            });
            causes.len() - 1
        });
        causes[at].changes.push(change);
    }

    /// The cause with the most changes first, then by subject and rule.
    fn finish(mut self) -> Vec<Cause> {
        self.causes.sort_by(|a, b| {
            (b.changes.len().cmp(&a.changes.len()))
                .then_with(|| (a.subject, a.base, a.head).cmp(&(b.subject, b.base, b.head)))
        });
        self.causes
    }
}

struct Comparison<'a> {
    base: &'a Analysis,
    head: &'a Analysis,
    base_canonical: Vec<usize>,
    head_canonical: Vec<usize>,
    loosened: Causes,
    tightened: Causes,
}

impl Comparison<'_> {
    /// Ask both analyses and file the change, if any. Returns the two strengths.
    /// `plain` holds those of the question without the assumption: an assumed question
    /// that changed the same way says nothing more and is not filed.
    fn ask(
        &mut self,
        question: &Question,
        plain: Option<(Strength, Strength)>,
    ) -> (Strength, Strength) {
        let before = self.base.answer(question);
        let after = self.head.answer(question);
        let strengths = (before.strength, after.strength);
        if before.strength == after.strength || plain == Some(strengths) {
            return strengths;
        }
        let assume = match (question.usage, question.deep) {
            (Some(usage), _) => Some(Scope::Usage(usage)),
            (None, true) => Some(Scope::Deep),
            (None, false) => None,
        };
        let change = Change {
            source: question.source.to_owned(),
            target: question.item.to_owned(),
            module: question.module.map(str::to_owned),
            kind: question.kind,
            assume,
            before: before.strength,
            after: after.strength,
        };
        let canonical = |ids: &[usize], rule: Option<usize>| rule.map(|rule| ids[rule]);
        if before.strength > after.strength {
            let (rule, direction) = before.by.expect("a constraint has a rule");
            let now = after.decided(&direction);
            self.loosened.add(
                canonical(&self.base_canonical, Some(rule)),
                canonical(&self.head_canonical, now),
                Subject::Direct,
                change,
            );
        } else {
            let (rule, direction) = after.by.expect("a constraint has a rule");
            let was = before.decided(&direction);
            self.tightened.add(
                canonical(&self.base_canonical, was),
                canonical(&self.head_canonical, Some(rule)),
                Subject::Direct,
                change,
            );
        }
        strengths
    }

    /// File the presence of a path constraint that changed.
    fn presence(
        &mut self,
        subject: Subject,
        source: &str,
        target: &str,
        base: Option<usize>,
        head: Option<usize>,
    ) {
        let strength = |rule: Option<usize>| match rule {
            Some(_) => Strength::Denied,
            None => Strength::Free,
        };
        let change = Change {
            source: source.to_owned(),
            target: target.to_owned(),
            module: Some(target.to_owned()),
            kind: None,
            assume: None,
            before: strength(base),
            after: strength(head),
        };
        let base = base.map(|rule| self.base_canonical[rule]);
        let head = head.map(|rule| self.head_canonical[rule]);
        match (base, head) {
            (Some(_), None) => self.loosened.add(base, None, subject, change),
            (None, Some(_)) => self.tightened.add(None, head, subject, change),
            _ => {}
        }
    }
}

/// Compare the constraints of two analyses of one crate: its source before a change
/// (`base`) and after it (`head`), analysed with the same configuration. See the
/// [module documentation](self) for what is compared.
///
/// An error when the declarations of either are invalid.
pub fn diff(base: &Analysis, head: &Analysis) -> Result<Diff, DiffError> {
    if !base.valid {
        return Err(DiffError::InvalidBase);
    }
    if !head.valid {
        return Err(DiffError::InvalidHead);
    }
    let base_modules: BTreeSet<&str> = base.modules.iter().map(String::as_str).collect();
    let head_modules: BTreeSet<&str> = head.modules.iter().map(String::as_str).collect();
    let modules: Vec<&str> = (base_modules.intersection(&head_modules).copied()).collect();
    let only = |a: &BTreeSet<&str>, b: &BTreeSet<&str>| -> Vec<String> {
        a.difference(b).map(|m| (*m).to_owned()).collect()
    };

    // The definitions both have, by module. A module stands first, for itself.
    let base_definitions: BTreeSet<&Definition> = base.definitions.iter().collect();
    let mut items = BTreeMap::<&str, BTreeSet<(&str, Option<Kind>, Option<Usage>)>>::new();
    for definition in &head.definitions {
        if base_definitions.contains(definition) && definition.item != definition.module {
            // An enum stands for its variants, as in `Analysis::effective`.
            let usage = definition
                .usage
                .or((definition.kind == Some(Kind::Enum)).then_some(Usage::Construct));
            items.entry(&definition.module).or_default().insert((
                &definition.item,
                definition.kind,
                usage,
            ));
        }
    }

    let mut comparison = Comparison {
        base,
        head,
        base_canonical: base.canonical(),
        head_canonical: head.canonical(),
        loosened: Causes::default(),
        tightened: Causes::default(),
    };
    let mut probes = BTreeSet::new();
    base.external_probes(&mut probes);
    head.external_probes(&mut probes);
    let transitive = |analysis: &Analysis| {
        (analysis.rules.iter()).any(|r| r.operation == Operation::DenyTransitive)
    };
    let transitive = transitive(base) || transitive(head);
    let none = BTreeSet::new();

    for &source in &modules {
        for &module in &modules {
            if source == module {
                continue;
            }
            let defined = items.get(module).unwrap_or(&none);
            let deep = base.deep_above(module) || head.deep_above(module);
            let own = std::iter::once((module, None, None));
            for (item, kind, usage) in own.chain(defined.iter().copied()) {
                let mut question = Question {
                    source,
                    module: Some(module),
                    item,
                    kind,
                    usage: None,
                    deep: false,
                };
                let plain = comparison.ask(&question, None);
                if usage.is_some() {
                    question.usage = usage;
                    comparison.ask(&question, Some(plain));
                    question.usage = None;
                }
                if deep {
                    question.deep = true;
                    comparison.ask(&question, Some(plain));
                }
            }
            if transitive {
                let paths = || std::iter::once(module).chain(defined.iter().map(|d| d.0));
                let before = base.transitive(source, module, paths());
                let after = head.transitive(source, module, paths());
                comparison.presence(
                    Subject::Transitive,
                    source,
                    module,
                    before.first().copied(),
                    after.first().copied(),
                );
            }
        }
        for probe in &probes {
            let question = Question {
                source,
                module: None,
                item: probe,
                kind: None,
                usage: None,
                deep: false,
            };
            comparison.ask(&question, None);
        }
    }

    let (before, after) = (base.acyclic(), head.acyclic());
    let mut changed = vec![];
    for &owner in &modules {
        let was = before.get(owner).map(Vec::as_slice).unwrap_or_default();
        let now = after.get(owner).map(Vec::as_slice).unwrap_or_default();
        let depths = |analysis: &Analysis, rules: &[usize]| -> BTreeSet<Option<usize>> {
            rules.iter().map(|&id| analysis.rules[id].depth).collect()
        };
        if !was.is_empty() && !now.is_empty() {
            if depths(base, was) != depths(head, now) {
                changed.push(Reshaped {
                    owner: owner.to_owned(),
                    base: was.to_vec(),
                    head: now.to_vec(),
                });
            }
            continue;
        }
        comparison.presence(
            Subject::Acyclic,
            owner,
            owner,
            was.first().copied(),
            now.first().copied(),
        );
    }

    Ok(Diff {
        loosened: comparison.loosened.finish(),
        tightened: comparison.tightened.finish(),
        changed,
        added_modules: only(&head_modules, &base_modules),
        removed_modules: only(&base_modules, &head_modules),
    })
}
