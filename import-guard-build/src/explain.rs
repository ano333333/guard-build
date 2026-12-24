//! How a reference from one module to a path would be judged, check by check and layer
//! by layer.
//!
//! Nothing is decided here. [`Analysis::explain`] describes the reference as a
//! [`Probe`] and hands it to [`judge`], the function `check` decides every extracted
//! reference with; the traces are written by [`verdict_where`], [`Layer::forbid`] and
//! [`Layer::decide`] while they decide.
//!
//! [`verdict_where`]: crate::evaluate::verdict_where
//! [`Layer::forbid`]: crate::policy::Layer::forbid
//! [`Layer::decide`]: crate::policy::Layer::decide
use super::{
    Analysis, Direction, Kind, Scope, Target, Usage, Verdict,
    evaluate::{Probe, convert, judge},
    path, policy,
};

/// A reference to explain: one from the module `source` to the path `target`.
#[derive(Clone, Debug, Default)]
pub struct Query {
    /// The using module, such as `crate::widgets::editor`. It must exist.
    pub source: String,
    /// The path the reference names: a local path starting with `crate`, or with `self`
    /// or `super` as seen from `source`, or an external path starting with `::`. A raw
    /// identifier is read without its `r#`, as in a rule target.
    ///
    /// It is the path of the definition itself, where it is defined; a re-export is no
    /// definition. Read as, in this order:
    /// 1. a definition of the crate in the analysed configuration, which gives its
    ///    defining module and its kind. Of several definitions with the same path (a
    ///    function and a macro, say), the first with a kind rules can name, in the
    ///    order of [`Kind::ALL`];
    /// 2. a module, for a reference to the module itself, which has no kind;
    /// 3. any other local path, taken as a definition without a kind in the innermost
    ///    existing module that contains the path ([`Explanation::guessed`]);
    /// 4. an external path, which only `outgoing` checks.
    pub target: String,
    /// What the reference is assumed to be beyond its two ends: [`Scope::Usage`] for a
    /// reference that uses the definition that way, whatever its kind, and
    /// [`Scope::Deep`] for one written through the defining module, so that
    /// [`Reference::named`] holds that module and every ancestor of it. Without
    /// [`Scope::Deep`] the reference names no module, like a name a `use` brought in.
    /// Each scope once is enough; no other scope can be assumed, and none at all for an
    /// external path.
    ///
    /// [`Reference::named`]: crate::Reference::named
    pub assume: Vec<Scope>,
}

/// The overall result for one reference over all its checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// No check decides.
    Unconstrained,
    /// No check denies and at least one allows.
    Allowed,
    /// At least one check denies.
    Denied,
}

impl Outcome {
    /// `UNCONSTRAINED`, `ALLOW` or `DENY`.
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Unconstrained => "UNCONSTRAINED",
            Self::Allowed => "ALLOW",
            Self::Denied => "DENY",
        }
    }

    /// The result of one check.
    pub fn of(verdict: Verdict) -> Self {
        match verdict {
            Verdict::Unconstrained => Self::Unconstrained,
            Verdict::Allowed(_) => Self::Allowed,
            Verdict::Denied(_) => Self::Denied,
        }
    }

    fn overall(verdicts: impl IntoIterator<Item = Verdict> + Clone) -> Self {
        let any = |wanted| verdicts.clone().into_iter().any(|v| Self::of(v) == wanted);
        if any(Self::Denied) {
            Self::Denied
        } else if any(Self::Allowed) {
            Self::Allowed
        } else {
            Self::Unconstrained
        }
    }
}

/// The answer to a [`Query`]. Rule ids index [`Analysis::rules`].
#[derive(Clone, Debug)]
pub struct Explanation {
    pub source: String,
    /// The path judged: [`Query::target`], absolute and without `r#`.
    pub item: String,
    /// The local module that defines `item`, itself for a module. None for an external
    /// path.
    pub module: Option<String>,
    /// The kind of the definition. None for a module, an external path, a definition of
    /// a kind rules cannot name and a guessed one.
    pub kind: Option<Kind>,
    /// Whether no definition and no module has the path, so that it was judged by the
    /// path alone, as a definition without a kind in `module`.
    pub guessed: bool,
    /// What else has the path `item` and was not explained: the kind of every other
    /// definition with it, and None for a module of that name beside a definition.
    /// A query cannot choose among them.
    pub also: Vec<Option<Kind>>,
    /// For an associated item or a variant (`crate::a::Type::new`), the path of the
    /// type, trait or enum before its name, when that is a definition of the crate. A
    /// path written with it in the code (`Type::new()`) is a second reference, to that
    /// definition, which `check` judges apart and this explanation does not cover.
    pub qualifier: Option<String>,
    /// Whether `source` is the defining module. A reference inside one module is not
    /// checked: `checks` and `transitive` are empty and `decision` is unconstrained.
    pub same_module: bool,
    /// The usages of [`Query::assume`], in the order of [`Usage::ALL`], each once.
    pub usages: Vec<Usage>,
    /// Whether [`Query::assume`] has [`Scope::Deep`].
    pub deep: bool,
    /// Denied when a check denies, else allowed when one allows, else unconstrained.
    pub decision: Outcome,
    /// Every check that applies to the reference, in the order of
    /// [`Reference::checks`], with the same verdicts as a reference written in the
    /// code would get.
    ///
    /// [`Reference::checks`]: crate::Reference::checks
    pub checks: Vec<CheckTrace>,
    /// The `deny_transitive` rules that forbid `source` to reach `item` over any path
    /// of references, apart from `decision`: those of `source` and its ancestors with a
    /// target that matches. Sorted. `acyclic` rules are not listed.
    pub transitive: Vec<usize>,
}

/// One check: a direction that applies to the reference, and how it was decided.
#[derive(Clone, Debug)]
pub struct CheckTrace {
    pub direction: Direction,
    pub verdict: Verdict,
    /// The modules whose rules the check walked, from the one it starts at (the using
    /// module for an outgoing direction, the defining module for an incoming one)
    /// upward.
    pub layers: Vec<LayerTrace>,
    /// The `expect` rules that matched, when the check passed with one. Sorted.
    pub expects: Vec<usize>,
    /// What the check decides with every `expect` removed, when `expects` is not empty.
    /// The expects are needed here (fulfilled) when this is a denial.
    pub without_expects: Option<Verdict>,
}

/// What one module's rules of the direction did for the check.
#[derive(Clone, Debug)]
pub struct LayerTrace {
    pub owner: String,
    /// Whether the module has rules in this direction. A module without is listed up
    /// to the layer that decides, and never as skipped.
    pub declared: bool,
    /// Whether a layer below had already decided, so that only the `forbid` rules of
    /// this one were asked. Modules above the deciding layer are listed only when they
    /// have rules in the direction.
    pub above: bool,
    /// Why the rules were not applied at all, if they were not.
    pub skipped: Option<Skip>,
    /// The rules that matched or decided, in the order asked: forbids, then allows,
    /// allow_onlys and expects, then denies, then the default if it decided.
    pub rules: Vec<RuleTrace>,
    /// What this layer decided, before a forbid of another layer: denied by its own
    /// matching forbid, else the result of its allows, denies and default when no
    /// layer below had decided. None when it decided nothing.
    pub outcome: Option<Verdict>,
    /// The rule whose reason explains `outcome`: its rule, or for a default several
    /// rules declare, the first of them with a reason.
    pub explained_by: Option<usize>,
}

impl LayerTrace {
    pub(crate) fn skipped(owner: &str, skip: Skip) -> Self {
        Self {
            owner: owner.to_owned(),
            declared: true,
            above: false,
            skipped: Some(skip),
            rules: vec![],
            outcome: None,
            explained_by: None,
        }
    }
}

/// Why a layer's rules do not apply to a reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// The reference stays inside the module's subtree. Every layer above is skipped
    /// for the same reason.
    Subtree,
    /// An `incoming(deep)` layer for which the reference is not deep: it names no
    /// module below this one.
    NotDeep,
}

/// One rule a layer asked that matched the reference or decided it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleTrace {
    pub rule: usize,
    /// The first target of the rule that matched. None for a default.
    pub target: Option<Target>,
    pub effect: Effect,
}

/// What a matching rule did for the check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// The nearest matching `forbid`: it denies whatever else matched, in any layer.
    Forbids,
    /// An allow, allow_only, expect or deny that decided its layer and, with it, the
    /// check.
    Decided,
    /// Matched without deciding, because of the rule `by`: an allow under a more
    /// specific deny of its layer, or the rule that decided a layer under a forbid.
    Overridden { by: usize },
    /// A deny that a more specific allow, allow_only or expect of its layer lifted.
    Lifted { by: usize },
    /// Matched without any effect: another rule of the same kind came first.
    MatchedOnly,
    /// No explicit rule of the layer decided, so this rule's default did. A forbid can
    /// still deny the reference.
    DefaultUsed,
}

/// A path as the analysis spells it: `crate::a::b` or `::std::fs`, each segment an
/// identifier without `r#`. `self` and `super` are resolved from `owner` when given.
fn normalize(written: &str, owner: Option<&str>) -> Result<String, String> {
    use syn::{Ident, ext::IdentExt, parse::Parser};
    let invalid = || format!("invalid path {written}");
    let (external, local) = match written.strip_prefix("::") {
        Some(rest) => (true, rest),
        None => (false, written),
    };
    // Each segment is an identifier as a rule target reads one: any name Rust takes,
    // a keyword included, and a raw one without its `r#`.
    let mut segments = vec![];
    for segment in local.split("::") {
        let name = Ident::parse_any
            .parse_str(segment)
            .map_err(|_| invalid())?
            .unraw()
            .to_string();
        segments.push(name);
    }
    let mut path = segments.join("::");
    let keyword = |segment: &str| ["crate", "self", "super"].contains(&segment);
    if external {
        // No segment of an external path is one of these.
        if path.split("::").any(keyword) {
            return Err(invalid());
        }
        return Ok(format!("::{path}"));
    }
    match (segments[0].as_str(), owner) {
        ("crate", _) => {}
        ("self" | "super", Some(owner)) => {
            policy::absolute(&mut path, owner).map_err(|e| format!("{written}: {e}"))?
        }
        _ => {
            return Err(format!(
                "{written}: expected a path starting with crate{}",
                if owner.is_some() {
                    ", self, super or ::"
                } else {
                    ""
                }
            ));
        }
    }
    // Only the first segment may be one of these.
    if path.split("::").skip(1).any(keyword) {
        return Err(invalid());
    }
    Ok(path)
}

impl Analysis {
    /// What to say beside "no such module": the modules with the same last segment,
    /// else the child modules of the innermost ancestor that exists.
    fn candidates(&self, missing: &str) -> String {
        let last = |path: &str| path.rsplit("::").next().map(str::to_owned);
        let mut same: Vec<&str> = (self.modules.iter())
            .filter(|m| last(m) == last(missing))
            .map(String::as_str)
            .collect();
        same.sort_unstable();
        if !same.is_empty() {
            return format!("; did you mean {}?", same.join(" or "));
        }
        let Some(ancestor) = path::innermost(&self.modules, missing) else {
            return String::new();
        };
        let mut children: Vec<&str> = (self.modules.iter())
            .filter(|m| path::parent(m) == Some(ancestor))
            .map(String::as_str)
            .collect();
        children.sort_unstable();
        if children.is_empty() {
            format!("; {ancestor} has no child modules")
        } else {
            format!("; the modules of {ancestor} are {}", children.join(", "))
        }
    }

    /// The `deny_transitive` rules of `source` and its ancestors with a target that
    /// matches one of `items`, definitions of the local module `module`.
    pub(crate) fn transitive<'a>(
        &self,
        source: &str,
        module: &str,
        items: impl IntoIterator<Item = &'a str> + Clone,
    ) -> Vec<usize> {
        let mut found = std::collections::BTreeSet::new();
        for (owner, blocks) in &self.policies {
            if !path::within(source, owner) {
                continue;
            }
            for rule in blocks.iter().flat_map(|p| &p.transitive) {
                if (items.clone().into_iter())
                    .any(|item| rule.decide(Some(module), item) == Some(false))
                {
                    found.insert(rule.id);
                }
            }
        }
        found.into_iter().collect()
    }

    /// How a reference from one module to a path would be judged: every check that
    /// applies, with the layers it walks and what each matching rule does. The checks
    /// are made by the functions that decide the extracted references, so the verdicts
    /// are those `check` gives the same reference written in the code.
    ///
    /// An error when the declarations are invalid ([`Analysis::valid`] is false, with
    /// the reasons in [`Analysis::errors`]), when [`Query::source`] is no module of the
    /// crate, when a path does not parse, or when [`Query::assume`] holds what cannot
    /// be assumed.
    pub fn explain(&self, query: &Query) -> Result<Explanation, String> {
        if !self.valid {
            return Err("declarations are invalid; decisions are unavailable".to_owned());
        }
        let source = normalize(&query.source, None)?;
        if !self.modules.contains(&source) {
            return Err(format!(
                "no module {source} in the crate{}",
                self.candidates(&source)
            ));
        }
        let item = normalize(&query.target, Some(&source))?;
        let (mut usages, mut deep) = (vec![], false);
        for scope in &query.assume {
            match scope {
                Scope::Usage(usage) => usages.push(*usage),
                Scope::Deep => deep = true,
                Scope::All | Scope::Kind(_) | Scope::Item(_) => {
                    return Err(format!(
                        "cannot assume {}: expected implement, construct or deep",
                        scope.keyword().unwrap_or_default()
                    ));
                }
            }
        }
        usages.sort_by_key(|u| Usage::ALL.iter().position(|x| x == u));
        usages.dedup();
        let external = path::is_external(&item);
        if external && !query.assume.is_empty() {
            return Err(format!(
                "nothing can be assumed about the external path {item}: only outgoing checks it"
            ));
        }
        // A definition first, then a module, then the path alone.
        let found: Vec<_> = (self.definitions.iter())
            .filter(|d| !external && d.item == item)
            .collect();
        let chosen =
            (found.iter().position(|d| d.kind.is_some())).or((!found.is_empty()).then_some(0));
        let mut also = vec![];
        let (module, kind, guessed) = if external {
            (None, None, false)
        } else if let Some(chosen) = chosen {
            let others = found
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != chosen);
            also.extend(others.map(|(_, d)| d.kind));
            if self.modules.contains(&item) {
                also.push(None);
            }
            (
                Some(found[chosen].module.clone()),
                found[chosen].kind,
                false,
            )
        } else if self.modules.contains(&item) {
            (Some(item.clone()), None, false)
        } else {
            let Some(module) = path::innermost(&self.modules, &item) else {
                return Err(format!("no module of the crate contains {item}"));
            };
            (Some(module.clone()), None, true)
        };
        // The definitions of a module are named by the module, not by a qualifier.
        let qualifier = path::parent(&item)
            .filter(|_| !external && !guessed && module.as_ref() != Some(&item))
            .filter(|outer| module.as_deref() != Some(outer))
            .filter(|outer| self.definitions.iter().any(|d| d.item == *outer))
            .map(str::to_owned);
        let mut explanation = Explanation {
            source,
            item,
            module,
            kind,
            guessed,
            also,
            qualifier,
            same_module: false,
            usages,
            deep,
            decision: Outcome::Unconstrained,
            checks: vec![],
            transitive: vec![],
        };
        let Explanation {
            source,
            item,
            module,
            ..
        } = &explanation;
        if module.as_ref() == Some(source) {
            explanation.same_module = true;
            return Ok(explanation);
        }
        // Written through the defining module: the path names it and its ancestors,
        // outermost first.
        let mut named: Vec<String> = (module.as_deref().filter(|_| deep).into_iter())
            .flat_map(path::ancestors)
            .map(str::to_owned)
            .collect();
        named.reverse();
        let probe = Probe {
            source,
            target: module.as_deref(),
            item,
            kind,
            usages: &explanation.usages,
            named: &named,
            member: None,
            qualifier: false,
        };
        let checks: Vec<CheckTrace> = judge(&self.layers, &self.rules, &probe, true)
            .into_iter()
            .map(|judged| CheckTrace {
                direction: judged.direction,
                verdict: convert(judged.decision.verdict),
                layers: judged.trace,
                expects: judged.expects,
                without_expects: judged.without_expects.map(convert),
            })
            .collect();
        let transitive = match module {
            Some(module) => self.transitive(source, module, [item.as_str()]),
            None => vec![],
        };
        explanation.decision = Outcome::overall(checks.iter().map(|c| c.verdict));
        explanation.checks = checks;
        explanation.transitive = transitive;
        Ok(explanation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_read_like_rule_targets() {
        let read = |written| normalize(written, Some("crate::a::b"));
        assert_eq!(read("crate").as_deref(), Ok("crate"));
        assert_eq!(read("crate::r#type::X").as_deref(), Ok("crate::type::X"));
        assert_eq!(read("::std::fs::read").as_deref(), Ok("::std::fs::read"));
        assert_eq!(read("self::c::X").as_deref(), Ok("crate::a::b::c::X"));
        assert_eq!(read("super::X").as_deref(), Ok("crate::a::X"));
        assert_eq!(read("super::super::X").as_deref(), Ok("crate::X"));
        // Any identifier Rust takes, as the analysis spells the names it extracts.
        assert_eq!(read("crate::b::नमस्ते").as_deref(), Ok("crate::b::नमस्ते"));
        assert_eq!(read("crate::_x::r#fn").as_deref(), Ok("crate::_x::fn"));
        assert_eq!(read("::r#std::fs").as_deref(), Ok("::std::fs"));
        for bad in [
            "",
            "::",
            "crate::",
            "crate::a b",
            "crate::*",
            "crate::a::self",
            "crate::crate",
            "std::fs",
            "super::super::super::X",
            "crate::1a",
            "crate:a",
            "crate::a-b",
            "::std::super::bad",
            "::crate::a",
            "::self",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
        // A using module is written from the crate root.
        assert!(normalize("self::a", None).is_err());
        assert_eq!(normalize("crate::r#mod", None).as_deref(), Ok("crate::mod"));
    }

    #[test]
    fn the_overall_result_is_the_strictest_check() {
        let overall = |verdicts: &[Verdict]| Outcome::overall(verdicts.iter().copied());
        assert_eq!(overall(&[]), Outcome::Unconstrained);
        assert_eq!(overall(&[Verdict::Unconstrained]), Outcome::Unconstrained);
        assert_eq!(
            overall(&[Verdict::Unconstrained, Verdict::Allowed(1)]),
            Outcome::Allowed
        );
        assert_eq!(
            overall(&[Verdict::Allowed(1), Verdict::Denied(2)]),
            Outcome::Denied
        );
        assert_eq!(Outcome::Denied.keyword(), "DENY");
    }
}
