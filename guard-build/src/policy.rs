use syn::{
    Ident, Path, Token, braced, parenthesized,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Direction {
    Outgoing,
    Incoming,
    Reexport,
}

pub struct Rule {
    pub direction: Direction,
    operation: Operation,
    targets: Vec<(String, bool)>,
}
enum Operation {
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
        for (target, exact) in &self.targets {
            if target.starts_with("::") != external {
                continue;
            }
            applies = true;
            if target == module || target == item || (!exact && within(item, target)) {
                return Some(!matches!(self.operation, Operation::Deny));
            }
        }
        (applies && matches!(self.operation, Operation::Only)).then_some(false)
    }
}
pub struct Policy(pub Vec<Rule>);

fn target(input: ParseStream) -> syn::Result<(String, bool)> {
    let path = input.call(Path::parse_mod_style)?;
    let exact = path.is_ident("exact");
    let path = if exact {
        let inner;
        parenthesized!(inner in input);
        let path = inner.call(Path::parse_mod_style)?;
        if !inner.is_empty() {
            return Err(inner.error("expected one module"));
        }
        path
    } else {
        path
    };
    let mut parts = path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>();
    if path.leading_colon.is_some() {
        parts.insert(0, String::new());
    } else if !matches!(parts[0].as_str(), "crate" | "self" | "super") {
        return Err(input.error("expected crate::, self::, super:: or ::"));
    }
    Ok((parts.join("::"), exact))
}

impl Policy {
    pub fn resolve(&mut self, owner: &str) -> Result<(), &'static str> {
        for (target, _) in self.0.iter_mut().flat_map(|r| &mut r.targets) {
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
        while !input.is_empty() {
            let name: Ident = input.parse()?;
            let direction = match name.to_string().as_str() {
                "outgoing" => Direction::Outgoing,
                "incoming" => Direction::Incoming,
                "reexport" => Direction::Reexport,
                _ => return Err(input.error("expected outgoing, incoming or reexport")),
            };
            let body;
            braced!(body in input);
            while !body.is_empty() {
                let operation: Ident = body.parse()?;
                let operation = match operation.to_string().as_str() {
                    "allow_only" => Operation::Only,
                    "allow" => Operation::Allow,
                    "deny" => Operation::Deny,
                    _ => return Err(body.error("expected allow, allow_only or deny")),
                };
                let args;
                parenthesized!(args in body);
                let targets = Punctuated::<_, Token![,]>::parse_terminated_with(&args, target)?;
                body.parse::<Token![;]>()?;
                rules.push(Rule {
                    direction,
                    operation,
                    targets: targets.into_iter().collect(),
                });
            }
        }
        Ok(Self(rules))
    }
}
