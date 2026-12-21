use syn::{
    Ident, Token, braced,
    ext::IdentExt,
    parenthesized,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Direction {
    Outgoing,
    Incoming,
    Classified(Kind),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Kind {
    Trait,
    Impl,
    Function,
    Struct,
    Enum,
}

impl Kind {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Trait => "trait",
            Self::Impl => "impl",
            Self::Function => "fn",
            Self::Struct => "struct",
            Self::Enum => "enum",
        }
    }
}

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
        let kind = match ident.to_string().as_str() {
            "trait" => Kind::Trait,
            "impl" => Kind::Impl,
            "fn" => Kind::Function,
            "struct" => Kind::Struct,
            "enum" => Kind::Enum,
            _ => {
                return Err(syn::Error::new(
                    ident.span(),
                    "expected trait, impl, fn, struct or enum",
                ));
            }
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

/// The kind of path a `default(...)` covers. Incoming rules only have local paths.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Domain {
    Local,
    External,
}

impl Domain {
    pub fn of(item: &str) -> Self {
        if item.starts_with("::") {
            Self::External
        } else {
            Self::Local
        }
    }

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::External => "external",
        }
    }
}

/// The decision of a `default(...)`, used when no explicit rule of the layer matches.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Action {
    Allow,
    Deny,
}

impl Action {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }
}

#[derive(Clone)]
pub struct Rule {
    pub directions: Vec<Direction>,
    pub operation: Operation,
    pub targets: Vec<(String, bool)>,
    /// Domains whose default this rule sets: those of `default(...)`, or the domains
    /// `allow_only` denies by default. Empty for every other rule.
    pub domains: Vec<Domain>,
    used: std::cell::Cell<bool>,
    /// Index into the analysis rule list, assigned after selector expansion.
    pub id: usize,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Operation {
    Allow,
    Deny,
    /// `allow_only(...)`: allow the targets and deny by default in `domains`.
    Only,
    /// `forbid(...)`: deny the targets in the owner and every descendant. No allow may
    /// overlap them outside the owner's subtree.
    Forbid,
    Default(Action),
}

impl Operation {
    /// The default this rule sets in its domains, if any.
    fn default(self) -> Option<Action> {
        match self {
            Self::Only | Self::Default(Action::Deny) => Some(Action::Deny),
            Self::Default(Action::Allow) => Some(Action::Allow),
            Self::Allow | Self::Deny | Self::Forbid => None,
        }
    }
}

pub fn within(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|tail| tail.starts_with("::"))
}

impl Rule {
    // None leaves the decision to another rule, a default or a parent module.
    pub fn decide(&self, module: &str, item: &str) -> Option<bool> {
        let hit = self.targets.iter().any(|t| hits(t, module, item));
        if hit {
            self.used.set(true);
        }
        hit.then_some(!matches!(
            self.operation,
            Operation::Deny | Operation::Forbid
        ))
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

fn target(input: ParseStream) -> syn::Result<(String, bool)> {
    if input.peek(Ident) && input.fork().parse::<Ident>()? == "exact" {
        input.parse::<Ident>()?;
        let inner;
        parenthesized!(inner in input);
        let path = pattern(&inner, false)?;
        if !inner.is_empty() {
            return Err(inner.error("expected one path"));
        }
        Ok((path, true))
    } else {
        Ok((pattern(input, false)?, false))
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
    let action = match action.to_string().as_str() {
        "allow" => Action::Allow,
        "deny" => Action::Deny,
        _ => return Err(syn::Error::new(action.span(), "expected allow or deny")),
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
    /// Whether any checked path matched one of the targets.
    pub fn matched(&self) -> bool {
        self.used.get()
    }

    pub fn unused_allow(&self) -> Option<String> {
        (matches!(self.operation, Operation::Allow) && !self.used.get()).then(|| {
            self.targets
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
    }
}

impl Policy {
    pub fn resolve(&mut self, owner: &str) -> Result<(), &'static str> {
        for (target, _) in self
            .rules
            .iter_mut()
            .chain(&mut self.transitive)
            .flat_map(|r| &mut r.targets)
        {
            let mut parts = target.split("::").peekable();
            if !matches!(parts.peek(), Some(&"self" | &"super")) {
                continue;
            }
            let mut base = owner;
            if parts.peek() == Some(&"self") {
                parts.next();
            }
            while parts.peek() == Some(&"super") {
                base = base.rsplit_once("::").ok_or("super above crate root")?.0;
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
                        used: Default::default(),
                        id: 0,
                    });
                    continue;
                }
                let indirect = operation == "deny_transitive";
                let operation = match operation.to_string().as_str() {
                    "allow_only" => Operation::Only,
                    "allow" => Operation::Allow,
                    "deny" => Operation::Deny,
                    "forbid" => Operation::Forbid,
                    "deny_transitive" if directions == [Direction::Outgoing] => Operation::Deny,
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
                if operation == Operation::Only {
                    if targets.is_empty() || targets.iter().any(|(p, _)| !p.starts_with("::")) {
                        domains.push(Domain::Local);
                    }
                    if outgoing
                        && (targets.is_empty() || targets.iter().any(|(p, _)| p.starts_with("::")))
                    {
                        domains.push(Domain::External);
                    }
                }
                let destination = if indirect {
                    if targets.is_empty() || targets.iter().any(|(p, _)| p.starts_with("::")) {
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
                    used: Default::default(),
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

type Target = (String, bool);

pub fn hits(target: &Target, module: &str, item: &str) -> bool {
    let (pattern, exact) = target;
    pattern.starts_with("::") == item.starts_with("::")
        && ((!module.is_empty() && matches_path(pattern, module, true))
            || matches_path(pattern, item, *exact))
}

// An exact module and an item can match the same definition despite disjoint paths.
fn shared_definition(
    allow: &Target,
    forbid: &Target,
    owner: &str,
    definitions: &[crate::Definition],
) -> Option<String> {
    if !(allow.1 || forbid.1) || allow.0.starts_with("::") || forbid.0.starts_with("::") {
        return None;
    }
    definitions.iter().find_map(|(module, item, _)| {
        (!within(module, owner) && hits(allow, module, item) && hits(forbid, module, item))
            .then(|| item.clone())
    })
}

fn describe((path, exact): &Target) -> String {
    if *exact {
        format!("exact({path})")
    } else {
        path.clone()
    }
}

struct Denial<'a> {
    target: &'a Target,
    rule: &'a Rule,
    site: &'a str,
    exceptions: Vec<&'a Target>,
}

/// The rule that decided one layer, with the site of its declaration.
#[derive(Clone, Copy, Debug)]
pub struct Hit<'a> {
    pub site: &'a str,
    pub rule: usize,
}

// Compile once per module and direction, including scopes with no actual references.
#[derive(Default)]
pub struct Layer<'a> {
    positive: Vec<(&'a Rule, &'a str)>,
    negative: Vec<Denial<'a>>,
    /// forbid(...) targets, kept apart so no allow or default can lift them.
    forbidden: Vec<(&'a Target, &'a Rule, &'a str)>,
    defaults: Vec<(Domain, Action, &'a Rule, &'a str)>,
}

// How a rule is spelled in diagnostics, such as allow_only(crate::a) or default(local, deny).
fn spelling(rule: &Rule) -> String {
    match rule.operation {
        Operation::Default(action) if rule.domains.len() == 2 => {
            format!("default({})", action.keyword())
        }
        Operation::Default(action) => format!(
            "default({}, {})",
            rule.domains[0].keyword(),
            action.keyword()
        ),
        _ => {
            let targets = rule.targets.iter().map(describe).collect::<Vec<_>>();
            format!("{}({})", keyword(rule), targets.join(", "))
        }
    }
}

fn keyword(rule: &Rule) -> &'static str {
    match rule.operation {
        Operation::Only => "allow_only",
        Operation::Deny => "deny",
        Operation::Forbid => "forbid",
        _ => "allow",
    }
}

impl<'a> Layer<'a> {
    pub fn compile(
        owner: &str,
        dir: Direction,
        blocks: &'a [(Policy, String)],
        errors: &mut Vec<String>,
    ) -> Self {
        use crate::specificity::{Relation, compare};
        let mut layer = Self::default();
        for (block, site) in blocks {
            for rule in block.rules.iter().filter(|r| r.directions.contains(&dir)) {
                // Equal defaults merge, so allow_only rules form a union in any order.
                if let Some(action) = rule.operation.default() {
                    for &domain in &rule.domains {
                        match layer.defaults.iter().find(|d| d.0 == domain) {
                            Some(&(_, other, first, at)) if other != action => {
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
                            None => layer.defaults.push((domain, action, rule, site)),
                        }
                    }
                }
                match rule.operation {
                    Operation::Default(_) => {}
                    Operation::Deny => {
                        for target in &rule.targets {
                            layer.negative.push(Denial {
                                target,
                                rule,
                                site,
                                exceptions: vec![],
                            });
                        }
                    }
                    Operation::Forbid => {
                        for target in &rule.targets {
                            layer.forbidden.push((target, rule, site));
                        }
                    }
                    Operation::Allow | Operation::Only => layer.positive.push((rule, site)),
                }
            }
        }
        for deny in &mut layer.negative {
            for &(rule, site) in &layer.positive {
                for allow in &rule.targets {
                    match compare(allow, deny.target) {
                        Relation::Narrower => deny.exceptions.push(allow),
                        Relation::Ambiguous {
                            equivalent,
                            witness,
                        } => {
                            let kind = if equivalent {
                                "equivalent"
                            } else {
                                "incomparable"
                            };
                            errors.push(format!(
                                "{owner} {dir:?}: ambiguous architecture rules ({kind}): \
                                 {}({}) at {site} and deny({}) at {}; overlapping path: {witness}",
                                keyword(rule),
                                describe(allow),
                                describe(deny.target),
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
        definitions: &[crate::Definition],
        errors: &mut Vec<String>,
    ) {
        let (at, other) = ancestor;
        let items = if dir == Direction::Outgoing {
            definitions
        } else {
            &[]
        };
        for &(rule, site) in &self.positive {
            for allow in &rule.targets {
                for &(forbid, _, forbid_site) in &other.forbidden {
                    if let Some(path) = crate::specificity::overlap_outside(allow, forbid, at)
                        .or_else(|| shared_definition(allow, forbid, at, items))
                    {
                        errors.push(format!(
                            "{owner} {}: {}({}) at {site} overlaps forbid({}) of {at} at \
                             {forbid_site}, which cannot be overridden; forbidden path: {path}",
                            dir.keyword(),
                            keyword(rule),
                            describe(allow),
                            describe(forbid),
                        ));
                    }
                }
            }
        }
    }

    /// The first forbid of this layer the path matches. Every matching one is recorded.
    pub fn forbid(&self, module: &str, item: &str) -> Option<Hit<'a>> {
        let mut found = None;
        for &(target, rule, site) in &self.forbidden {
            if hits(target, module, item) {
                rule.used.set(true);
                found.get_or_insert(Hit {
                    site,
                    rule: rule.id,
                });
            }
        }
        found
    }

    pub fn decide(&self, module: &str, item: &str) -> Option<Result<Hit<'a>, Hit<'a>>> {
        let mut allowed = None;
        // Visit every rule so each matching one is recorded, not only the deciding one.
        for &(rule, site) in &self.positive {
            if rule.decide(module, item).is_some() {
                allowed.get_or_insert(Hit {
                    site,
                    rule: rule.id,
                });
            }
        }
        let mut denied = None;
        for deny in &self.negative {
            if hits(deny.target, module, item) {
                deny.rule.used.set(true);
                if !deny.exceptions.iter().any(|t| hits(t, module, item)) {
                    denied.get_or_insert(Hit {
                        site: deny.site,
                        rule: deny.rule.id,
                    });
                }
            }
        }
        // Explicit rules first, then the default of the path's domain, else the parent.
        let fallback = || {
            let domain = Domain::of(item);
            let &(_, action, rule, site) = self.defaults.iter().find(|d| d.0 == domain)?;
            let hit = Hit {
                site,
                rule: rule.id,
            };
            Some(match action {
                Action::Allow => Ok(hit),
                Action::Deny => Err(hit),
            })
        };
        denied.map(Err).or(allowed.map(Ok)).or_else(fallback)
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
