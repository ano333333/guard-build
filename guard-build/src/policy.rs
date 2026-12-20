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

#[derive(Clone)]
pub struct Rule {
    pub directions: Vec<Direction>,
    pub operation: Operation,
    pub targets: Vec<(String, bool)>,
    used: std::cell::Cell<bool>,
    /// Index into the analysis rule list, assigned after selector expansion.
    pub id: usize,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Operation {
    Allow,
    Deny,
    Only,
}

pub fn within(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|tail| tail.starts_with("::"))
}

impl Rule {
    // None leaves the decision to another rule or a parent module.
    pub fn decide(&self, module: &str, item: &str) -> Option<bool> {
        let external = item.starts_with("::");
        let mut applies = self.targets.is_empty() && !external;
        for target in &self.targets {
            applies |= target.0.starts_with("::") == external;
            if hits(target, module, item) {
                self.used.set(true);
                return Some(!matches!(self.operation, Operation::Deny));
            }
        }
        (applies && matches!(self.operation, Operation::Only)).then_some(false)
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
            let body;
            braced!(body in input);
            while !body.is_empty() {
                let operation: Ident = body.parse()?;
                let indirect = operation == "deny_transitive";
                let operation = match operation.to_string().as_str() {
                    "allow_only" => Operation::Only,
                    "allow" => Operation::Allow,
                    "deny" => Operation::Deny,
                    "deny_transitive" if directions == [Direction::Outgoing] => Operation::Deny,
                    "deny_transitive" => {
                        return Err(syn::Error::new(
                            operation.span(),
                            "deny_transitive requires outgoing",
                        ));
                    }
                    _ => {
                        return Err(
                            body.error("expected allow, allow_only, deny or deny_transitive")
                        );
                    }
                };
                let args;
                parenthesized!(args in body);
                let targets = Punctuated::<_, Token![,]>::parse_terminated_with(&args, target)?;
                body.parse::<Token![;]>()?;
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
                    targets: targets.into_iter().collect(),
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
                if matches!(rule.operation, Operation::Deny) {
                    for target in &rule.targets {
                        layer.negative.push(Denial {
                            target,
                            rule,
                            site,
                            exceptions: vec![],
                        });
                    }
                } else {
                    layer.positive.push((rule, site))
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
                            let op = if matches!(rule.operation, Operation::Only) {
                                "allow_only"
                            } else {
                                "allow"
                            };
                            errors.push(format!(
                                "{owner} {dir:?}: ambiguous architecture rules ({kind}): \
                                 {op}({}) at {site} and deny({}) at {}; overlapping path: {witness}",
                                describe(allow), describe(deny.target), deny.site
                            ));
                        }
                        Relation::Disjoint | Relation::Broader => {}
                    }
                }
            }
        }
        layer
    }

    pub fn decide(&self, module: &str, item: &str) -> Option<Result<Hit<'a>, Hit<'a>>> {
        let mut allowed = None;
        let mut excluded = None;
        for &(rule, site) in &self.positive {
            let hit = Hit {
                site,
                rule: rule.id,
            };
            match rule.decide(module, item) {
                Some(false) => {
                    excluded.get_or_insert(hit);
                }
                Some(true) => {
                    allowed.get_or_insert(hit);
                }
                None => {}
            }
        }
        let mut denied = None;
        // Visit every deny so each matching rule is recorded, not only the deciding one.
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
        // Each allow_only remains an independent bound on its path kind.
        excluded.or(denied).map(Err).or(allowed.map(Ok))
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
