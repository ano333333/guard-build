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
    allow: bool,
    targets: Vec<(String, bool)>,
}
impl Rule {
    pub fn permits(&self, module: &str) -> bool {
        self.allow
            == self.targets.iter().any(|(name, exact)| {
                module == name
                    || (!exact
                        && module
                            .strip_prefix(name)
                            .is_some_and(|tail| tail.starts_with("::")))
            })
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
    if path.leading_colon.is_some() || path.segments[0].ident != "crate" {
        return Err(input.error("expected crate::module or exact(crate::module)"));
    }
    Ok((
        path.segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect::<Vec<_>>()
            .join("::"),
        exact,
    ))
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
                let allow = match operation.to_string().as_str() {
                    "allow_only" => true,
                    "deny" => false,
                    _ => return Err(body.error("expected allow_only or deny")),
                };
                let args;
                parenthesized!(args in body);
                let targets = Punctuated::<_, Token![,]>::parse_terminated_with(&args, target)?;
                body.parse::<Token![;]>()?;
                rules.push(Rule {
                    direction,
                    allow,
                    targets: targets.into_iter().collect(),
                });
            }
        }
        Ok(Self(rules))
    }
}
