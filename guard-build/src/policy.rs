use syn::{
    Ident, Token, braced,
    ext::IdentExt,
    parenthesized,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

use crate::Definition;
use crate::model::{Action, Direction, Domain, Kind, Operation, Target};
use crate::path::{is_external, parent, within};
use crate::prelude::Prelude;

fn incoming(input: ParseStream) -> syn::Result<Vec<Direction>> {
    if !input.peek(syn::token::Paren) {
        return Ok(vec![Direction::Incoming]);
    }
    let args;
    parenthesized!(args in input);
    let kinds = Punctuated::<Ident, Token![,]>::parse_terminated_with(&args, Ident::parse_any)?;
    if kinds.is_empty() {
        return Err(args.error("expected at least one incoming item kind"));
    }
    let mut dirs = vec![];
    for ident in kinds {
        let Some(kind) = Kind::parse(&ident.to_string()) else {
            return Err(syn::Error::new(
                ident.span(),
                "expected trait, impl, fn, struct or enum",
            ));
        };
        let dir = Direction::Classified(kind);
        if dirs.contains(&dir) {
            return Err(syn::Error::new(
                ident.span(),
                "duplicate incoming item kind",
            ));
        }
        dirs.push(dir);
    }
    Ok(dirs)
}

#[derive(Clone)]
pub struct Rule {
    pub directions: Vec<Direction>,
    pub operation: Operation,
    pub targets: Vec<Target>,
    /// Domains whose default this rule sets: those of `default(...)`, or the domains
    /// `allow_only` denies by default. Empty for every other rule.
    pub domains: Vec<Domain>,
    /// Index into the analysis rule list, assigned after selector expansion.
    pub id: usize,
}

impl Rule {
    // None leaves the decision to another rule, a default or a parent module. Some means
    // a target matched the path.
    pub fn decide(&self, module: Option<&str>, item: &str) -> Option<bool> {
        let hit = self.targets.iter().any(|t| hits(t, module, item));
        hit.then_some(!self.operation.denies())
    }
}
#[derive(Clone)]
pub struct Policy {
    pub rules: Vec<Rule>,
    pub acyclic: bool,
    pub transitive: Vec<Rule>,
    /// Rule id of acyclic(), when present.
    pub id: usize,
}

// Match whole segments. ** can consume zero segments or retry at the next one.
pub fn matches_path(pattern: &str, path: &str, exact: bool) -> bool {
    if !pattern.contains(['*', '{']) {
        return pattern == path || (!exact && within(path, pattern));
    }
    let mut path = path.split("::").filter(|p| !p.is_empty()).peekable();
    let mut retry = None;
    let mut segments = pattern.split("::").filter(|p| !p.is_empty()).peekable();
    while let Some(part) = path.peek().copied() {
        match segments.peek().copied() {
            Some("**") => {
                segments.next();
                retry = Some((segments.clone(), path.clone()));
            }
            Some(s)
                if s == "*"
                    || s == part
                    || s.strip_prefix('{')
                        .and_then(|s| s.strip_suffix('}'))
                        .is_some_and(|names| names.split(',').any(|name| name == part)) =>
            {
                segments.next();
                path.next();
            }
            None if !exact => return true,
            _ => {
                let Some((rest, mut remaining)) = retry.take() else {
                    return false;
                };
                remaining.next();
                path = remaining.clone();
                segments = rest.clone();
                retry = Some((rest, remaining));
            }
        }
    }
    segments.all(|s| s == "**")
}

fn pattern(input: ParseStream, relative: bool) -> syn::Result<String> {
    let mut parts = vec![];
    if !relative && input.peek(Token![::]) {
        input.parse::<Token![::]>()?;
        parts.push(String::new());
    }
    loop {
        let segment = if relative && input.peek(syn::token::Brace) {
            let choices;
            braced!(choices in input);
            let names =
                Punctuated::<Ident, Token![,]>::parse_terminated_with(&choices, Ident::parse_any)?;
            if names.is_empty() {
                return Err(choices.error("expected at least one module name"));
            }
            let names = names
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{names}}}")
        } else if input.peek(Token![*]) {
            input.parse::<Token![*]>()?;
            if input.peek(Token![*]) {
                input.parse::<Token![*]>()?;
                "**".to_owned()
            } else {
                "*".to_owned()
            }
        } else {
            input.call(Ident::parse_any)?.to_string()
        };
        parts.push(segment);
        if !input.peek(Token![::]) {
            break;
        }
        input.parse::<Token![::]>()?;
    }
    if !relative && !matches!(parts[0].as_str(), "" | "crate" | "self" | "super") {
        return Err(input.error("expected crate::, self::, super:: or ::"));
    }
    Ok(parts.join("::"))
}

fn target(input: ParseStream) -> syn::Result<Target> {
    if input.peek(Ident) && input.fork().parse::<Ident>()? == "exact" {
        input.parse::<Ident>()?;
        let inner;
        parenthesized!(inner in input);
        let path = pattern(&inner, false)?;
        if !inner.is_empty() {
            return Err(inner.error("expected one path"));
        }
        Ok(Target { path, exact: true })
    } else {
        Ok(Target {
            path: pattern(input, false)?,
            exact: false,
        })
    }
}

// default(allow|deny) covers every domain of the direction, and
// default(local|external, allow|deny) one. incoming has no external domain.
fn default(input: ParseStream, outgoing: bool) -> syn::Result<(Action, Vec<Domain>)> {
    const USAGE: &str = "expected default(allow|deny) or default(local|external, allow|deny)";
    if input.is_empty() {
        return Err(input.error(USAGE));
    }
    let first: Ident = input.parse()?;
    let (domain, action) = if input.is_empty() {
        (None, first)
    } else {
        input.parse::<Token![,]>()?;
        (Some(first), input.parse::<Ident>()?)
    };
    if !input.is_empty() {
        return Err(input.error(USAGE));
    }
    let Some(action) = Action::parse(&action.to_string()) else {
        return Err(syn::Error::new(action.span(), "expected allow or deny"));
    };
    let domains = match domain.as_ref().map(|d| (d, d.to_string())) {
        None if outgoing => vec![Domain::Local, Domain::External],
        None => vec![Domain::Local],
        Some((_, d)) if d == "local" => vec![Domain::Local],
        Some((_, d)) if d == "external" && outgoing => vec![Domain::External],
        Some((span, d)) if d == "external" => {
            return Err(syn::Error::new(
                span.span(),
                "default(external, ...) requires outgoing; incoming rules match local modules only",
            ));
        }
        Some((span, _)) => {
            return Err(syn::Error::new(span.span(), "expected local or external"));
        }
    };
    Ok((action, domains))
}

pub struct Declaration(pub Vec<(Option<String>, Policy)>);
impl Parse for Declaration {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut blocks = vec![];
        while !input.is_empty() {
            if input.peek(Token![for]) {
                input.parse::<Token![for]>()?;
                let args;
                parenthesized!(args in input);
                let glob = pattern(&args, true)?;
                if !args.is_empty() {
                    return Err(args.error("expected one relative glob"));
                }
                let body;
                braced!(body in input);
                blocks.push((Some(glob), body.parse()?));
                if !body.is_empty() {
                    return Err(body.error("nested for is not supported"));
                }
            } else {
                blocks.push((None, input.parse()?));
            }
        }
        Ok(Self(blocks))
    }
}

pub fn selects(owner: &str, candidate: &str, glob: &str) -> bool {
    within(candidate, owner)
        && matches_path(
            glob,
            candidate[owner.len()..].trim_start_matches("::"),
            true,
        )
}

impl Rule {
    /// The targets of an allow(...) that no checked path matched, as `matched` says.
    pub fn unused_allow(&self, matched: &[bool]) -> Option<String> {
        (matches!(self.operation, Operation::Allow) && !matched[self.id]).then(|| {
            self.targets
                .iter()
                .map(|t| t.path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
    }
}

impl Policy {
    /// Make every target absolute: resolve `self` and `super` from `owner`, and read the
    /// former root path `::println` of a std macro as its std path `::std::println`.
    pub fn resolve(&mut self, owner: &str, prelude: Prelude) -> Result<(), &'static str> {
        for target in self
            .rules
            .iter_mut()
            .chain(&mut self.transitive)
            .flat_map(|r| &mut r.targets)
        {
            if let Some((path, exact)) = prelude.macro_alias(&target.path, target.exact) {
                *target = Target { path, exact };
                continue;
            }
            let target = &mut target.path;
            let mut parts = target.split("::").peekable();
            if !matches!(parts.peek(), Some(&"self" | &"super")) {
                continue;
            }
            let mut base = owner;
            if parts.peek() == Some(&"self") {
                parts.next();
            }
            while parts.peek() == Some(&"super") {
                base = parent(base).ok_or("super above crate root")?;
                parts.next();
            }
            *target = std::iter::once(base)
                .chain(parts)
                .collect::<Vec<_>>()
                .join("::");
        }
        Ok(())
    }
}

impl Parse for Policy {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut rules = vec![];
        let mut acyclic = false;
        let mut transitive = vec![];
        while !input.is_empty() && !input.peek(Token![for]) {
            let name: Ident = input.parse()?;
            if name == "acyclic" {
                let args;
                parenthesized!(args in input);
                if !args.is_empty() {
                    return Err(args.error("acyclic takes no arguments"));
                }
                input.parse::<Token![;]>()?;
                acyclic = true;
                continue;
            }
            let directions = match name.to_string().as_str() {
                "outgoing" => vec![Direction::Outgoing],
                "incoming" => incoming(input)?,
                "reexport" => {
                    return Err(syn::Error::new(
                        name.span(),
                        "reexport was removed; incoming now covers both use and pub use",
                    ));
                }
                _ => return Err(input.error("expected acyclic(), outgoing or incoming")),
            };
            let outgoing = directions == [Direction::Outgoing];
            let body;
            braced!(body in input);
            while !body.is_empty() {
                let operation: Ident = body.parse()?;
                if operation == "default" {
                    let args;
                    parenthesized!(args in body);
                    let (action, domains) = default(&args, outgoing)?;
                    body.parse::<Token![;]>()?;
                    rules.push(Rule {
                        directions: directions.clone(),
                        operation: Operation::Default(action),
                        targets: vec![],
                        domains,
                        id: 0,
                    });
                    continue;
                }
                let operation = match operation.to_string().as_str() {
                    "allow_only" => Operation::AllowOnly,
                    "allow" => Operation::Allow,
                    "deny" => Operation::Deny,
                    "forbid" => Operation::Forbid,
                    "deny_transitive" if directions == [Direction::Outgoing] => {
                        Operation::DenyTransitive
                    }
                    "deny_transitive" => {
                        return Err(syn::Error::new(
                            operation.span(),
                            "deny_transitive requires outgoing",
                        ));
                    }
                    _ => {
                        return Err(body.error(
                            "expected allow, allow_only, deny, deny_transitive, forbid or default",
                        ));
                    }
                };
                let args;
                parenthesized!(args in body);
                let targets: Vec<_> =
                    Punctuated::<_, Token![,]>::parse_terminated_with(&args, target)?
                        .into_iter()
                        .collect();
                if operation == Operation::Forbid && targets.is_empty() {
                    return Err(args.error("forbid requires at least one path"));
                }
                body.parse::<Token![;]>()?;
                // allow_only denies by default in each domain its targets name, and
                // allow_only() in every domain, like default(deny). incoming has no
                // external domain.
                let mut domains = vec![];
                if operation == Operation::AllowOnly {
                    if targets.is_empty() || targets.iter().any(|t| !t.external()) {
                        domains.push(Domain::Local);
                    }
                    if outgoing && (targets.is_empty() || targets.iter().any(Target::external)) {
                        domains.push(Domain::External);
                    }
                }
                let destination = if operation == Operation::DenyTransitive {
                    if targets.is_empty() || targets.iter().any(Target::external) {
                        return Err(args.error("deny_transitive requires local crate paths"));
                    }
                    &mut transitive
                } else {
                    &mut rules
                };
                destination.push(Rule {
                    directions: directions.clone(),
                    operation,
                    targets,
                    domains,
                    id: 0,
                });
            }
        }
        Ok(Self {
            rules,
            acyclic,
            transitive,
            id: 0,
        })
    }
}

/// Whether the target matches the item or, for a local item, its defining module.
pub fn hits(target: &Target, module: Option<&str>, item: &str) -> bool {
    let Target { path, exact } = target;
    target.external() == is_external(item)
        && (module.is_some_and(|module| matches_path(path, module, true))
            || matches_path(path, item, *exact))
}

// An exact module and an item can match the same definition despite disjoint paths.
fn shared_definition(
    allow: &Target,
    forbid: &Target,
    owner: &str,
    definitions: &[Definition],
) -> Option<String> {
    if !(allow.exact || forbid.exact) || allow.external() || forbid.external() {
        return None;
    }
    definitions
        .iter()
        .find_map(|Definition { module, item, .. }| {
            (!within(module, owner)
                && hits(allow, Some(module), item)
                && hits(forbid, Some(module), item))
            .then(|| item.clone())
        })
}

struct Denial {
    target: Target,
    rule: usize,
    site: String,
    exceptions: Vec<Target>,
}

/// The rule that decided one layer, with the site of its declaration.
#[derive(Clone, Copy, Debug)]
pub struct Hit<'a> {
    pub site: &'a str,
    pub rule: usize,
}

/// A verdict with the ids of the rules that matched the path while reaching it. A
/// matched rule need not be the deciding one, and an id may repeat.
#[derive(Debug)]
pub struct Decision<V> {
    pub verdict: V,
    pub matched: Vec<usize>,
}

// Compile once per module and direction, including scopes with no actual references.
// A layer owns copies of its rules, so the analysis can keep it after compiling.
#[derive(Default)]
pub struct Layer {
    positive: Vec<(Rule, String)>,
    negative: Vec<Denial>,
    /// forbid(...) targets with their rule id, kept apart so no allow or default can
    /// lift them.
    forbidden: Vec<(Target, usize, String)>,
    defaults: Vec<(Domain, Action, Rule, String)>,
}

// How a rule is spelled in diagnostics, such as allow_only(crate::a) or default(local, deny).
fn spelling(rule: &Rule) -> String {
    crate::model::call(rule.operation, &rule.domains, &rule.targets)
}

// One target of a rule, such as allow(exact(crate::a)).
fn spelling_of(rule: &Rule, target: &Target) -> String {
    crate::model::call(rule.operation, &rule.domains, [target])
}

impl Layer {
    pub fn compile(
        owner: &str,
        dir: Direction,
        blocks: &[(Policy, String)],
        errors: &mut Vec<String>,
    ) -> Self {
        use crate::specificity::{Relation, compare};
        let mut layer = Self::default();
        for (block, site) in blocks {
            for rule in block.rules.iter().filter(|r| r.directions.contains(&dir)) {
                // Equal defaults merge, so allow_only rules form a union in any order.
                if let Some(action) = rule.operation.default_action() {
                    for &domain in &rule.domains {
                        match layer.defaults.iter().find(|d| d.0 == domain) {
                            Some((_, other, first, at)) if *other != action => {
                                errors.push(format!(
                                    "{owner} {}: conflicting defaults for {} paths: \
                                     {} at {at} and {} at {site}",
                                    dir.keyword(),
                                    domain.keyword(),
                                    spelling(first),
                                    spelling(rule),
                                ))
                            }
                            Some(_) => {}
                            None => {
                                layer
                                    .defaults
                                    .push((domain, action, rule.clone(), site.clone()))
                            }
                        }
                    }
                }
                match rule.operation {
                    // Graph constraints live outside the layers.
                    Operation::Default(_) | Operation::DenyTransitive | Operation::Acyclic => {}
                    Operation::Deny => {
                        for target in &rule.targets {
                            layer.negative.push(Denial {
                                target: target.clone(),
                                rule: rule.id,
                                site: site.clone(),
                                exceptions: vec![],
                            });
                        }
                    }
                    Operation::Forbid => {
                        for target in &rule.targets {
                            layer
                                .forbidden
                                .push((target.clone(), rule.id, site.clone()));
                        }
                    }
                    Operation::Allow | Operation::AllowOnly => {
                        layer.positive.push((rule.clone(), site.clone()))
                    }
                }
            }
        }
        for deny in &mut layer.negative {
            for (rule, site) in &layer.positive {
                for allow in &rule.targets {
                    match compare(allow, &deny.target) {
                        Relation::Narrower => deny.exceptions.push(allow.clone()),
                        Relation::Ambiguous {
                            equivalent,
                            witness,
                        } => {
                            let kind = if equivalent {
                                "equivalent"
                            } else {
                                "incomparable"
                            };
                            // The direction is printed with Debug (`Incoming`, `Classified(Trait)`)
                            // unlike every other diagnostic. Kept deliberately so the output
                            // does not change.
                            errors.push(format!(
                                "{owner} {dir:?}: ambiguous architecture rules ({kind}): \
                                 {} at {site} and deny({}) at {}; overlapping path: {witness}",
                                spelling_of(rule, allow),
                                deny.target,
                                deny.site
                            ));
                        }
                        Relation::Disjoint | Relation::Broader => {}
                    }
                }
            }
        }
        layer
    }

    /// Report each allow of this layer that `ancestor`, the owner or one of its ancestors,
    /// forbids for some path outside the ancestor's subtree, where its forbid applies.
    pub fn check_forbidden(
        &self,
        owner: &str,
        dir: Direction,
        ancestor: (&str, &Layer),
        definitions: &[Definition],
        errors: &mut Vec<String>,
    ) {
        let (at, other) = ancestor;
        let items = if dir == Direction::Outgoing {
            definitions
        } else {
            &[]
        };
        for (rule, site) in &self.positive {
            for allow in &rule.targets {
                for (forbid, _, forbid_site) in &other.forbidden {
                    if let Some(path) = crate::specificity::overlap_outside(allow, forbid, at)
                        .or_else(|| shared_definition(allow, forbid, at, items))
                    {
                        errors.push(format!(
                            "{owner} {}: {} at {site} overlaps forbid({forbid}) of {at} at \
                             {forbid_site}, which cannot be overridden; forbidden path: {path}",
                            dir.keyword(),
                            spelling_of(rule, allow),
                        ));
                    }
                }
            }
        }
    }

    /// The first forbid of this layer the path matches. Every matching one is reported
    /// as matched.
    pub fn forbid(&self, module: Option<&str>, item: &str) -> Decision<Option<Hit<'_>>> {
        let mut found = None;
        let mut matched = vec![];
        for (target, rule, site) in &self.forbidden {
            if hits(target, module, item) {
                matched.push(*rule);
                found.get_or_insert(Hit { site, rule: *rule });
            }
        }
        Decision {
            verdict: found,
            matched,
        }
    }

    /// Every allow, allow_only and deny whose target matches the path is reported as
    /// matched, including a deny lifted by a narrower allow. A default never is.
    pub fn decide(
        &self,
        module: Option<&str>,
        item: &str,
    ) -> Decision<Option<Result<Hit<'_>, Hit<'_>>>> {
        let mut allowed = None;
        let mut matched = vec![];
        // Visit every rule so each matching one is reported, not only the deciding one.
        for (rule, site) in &self.positive {
            if rule.decide(module, item).is_some() {
                matched.push(rule.id);
                allowed.get_or_insert(Hit {
                    site,
                    rule: rule.id,
                });
            }
        }
        let mut denied = None;
        for deny in &self.negative {
            if hits(&deny.target, module, item) {
                matched.push(deny.rule);
                if !deny.exceptions.iter().any(|t| hits(t, module, item)) {
                    denied.get_or_insert(Hit {
                        site: &deny.site,
                        rule: deny.rule,
                    });
                }
            }
        }
        // Explicit rules first, then the default of the path's domain, else the parent.
        let fallback = || {
            let domain = Domain::of(item);
            let (_, action, rule, site) = self.defaults.iter().find(|d| d.0 == domain)?;
            let hit = Hit {
                site,
                rule: rule.id,
            };
            Some(match *action {
                Action::Allow => Ok(hit),
                Action::Deny => Err(hit),
            })
        };
        Decision {
            verdict: denied.map(Err).or(allowed.map(Ok)).or_else(fallback),
            matched,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::Declaration;

    #[test]
    fn reject_invalid_kinds() {
        for declaration in [
            "incoming() {}",
            "incoming(foo) {}",
            "outgoing(fn) {}",
            "incoming(trait,trait) {}",
            "incoming(fn) { deny_transitive(crate::foo); }",
        ] {
            assert!(
                syn::parse_str::<Declaration>(declaration).is_err(),
                "{declaration}"
            );
        }
    }

    #[test]
    fn parse_defaults_strictly() {
        for declaration in [
            "outgoing { default(local, deny); default(external, allow); }",
            "outgoing { default(deny); } incoming { default(allow); }",
            "incoming(struct, enum) { default(local, deny); allow(crate::a); }",
        ] {
            assert!(
                syn::parse_str::<Declaration>(declaration).is_ok(),
                "{declaration}"
            );
        }
        for declaration in [
            "outgoing { default(); }",
            "outgoing { default(local); }",
            "outgoing { default(deny,); }",
            "outgoing { default(local, deny,); }",
            "outgoing { default(deny, local); }",
            "outgoing { default(local, deny, allow); }",
            "outgoing { default(any, deny); }",
            "outgoing { default(crate::a); }",
            "outgoing { default(local, deny) }",
            "incoming { default(external, deny); }",
            "incoming(fn) { default(external, allow); }",
        ] {
            assert!(
                syn::parse_str::<Declaration>(declaration).is_err(),
                "{declaration}"
            );
        }
    }

    #[test]
    fn forbid_takes_paths_in_every_direction() {
        for declaration in [
            "outgoing { forbid(crate::a, ::std::fs, exact(crate::b)); }",
            "incoming { forbid(crate::**::c); }",
            "incoming(trait, fn) { forbid(super::d); }",
        ] {
            assert!(
                syn::parse_str::<Declaration>(declaration).is_ok(),
                "{declaration}"
            );
        }
        for declaration in [
            "outgoing { forbid(); }",
            "outgoing { default(forbid); }",
            "outgoing { default(local, forbid); }",
            "outgoing { forbid_transitive(crate::a); }",
            "outgoing { forbid(a); }",
        ] {
            assert!(
                syn::parse_str::<Declaration>(declaration).is_err(),
                "{declaration}"
            );
        }
    }

    #[test]
    fn reject_unsupported_graph_rules() {
        for declaration in [
            "acyclic(crate::foo);",
            "incoming { deny_transitive(crate::foo); }",
            "reexport { deny(crate::foo); }",
            "outgoing { deny_transitive(); }",
            "outgoing { deny_transitive(::std); }",
        ] {
            assert!(
                syn::parse_str::<Declaration>(declaration).is_err(),
                "{declaration}"
            );
        }
    }
}
