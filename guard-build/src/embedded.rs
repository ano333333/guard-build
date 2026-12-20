//! Paths written in token trees and serde strings have no ordinary HIR path node.
use proc_macro2::{TokenStream, TokenTree};
use ra_ap_syntax::{AstNode, SyntaxNode, ast};
use syn::{Meta, Token, parse::Parser, punctuated::Punctuated, visit::Visit};

#[derive(Default)]
struct Paths(Vec<String>);

impl<'ast> Visit<'ast> for Paths {
    fn visit_path(&mut self, path: &'ast syn::Path) {
        let prefix = if path.leading_colon.is_some() {
            "::"
        } else {
            ""
        };
        let name = path
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect::<Vec<_>>()
            .join("::");
        self.0.push(format!("{prefix}{name}"));
        syn::visit::visit_path(self, path);
    }
}

fn serde_paths(attr: ast::Attr) -> Vec<String> {
    let Some((_, tokens)) = attr.as_simple_call() else {
        return vec![];
    };
    let text = tokens.to_string();
    let Ok(args) =
        Punctuated::<Meta, Token![,]>::parse_terminated.parse_str(&text[1..text.len() - 1])
    else {
        return vec![];
    };
    let mut paths = Paths::default();
    for arg in args {
        let Meta::NameValue(pair) = arg else { continue };
        let syn::Expr::Lit(expr) = pair.value else {
            continue;
        };
        let syn::Lit::Str(value) = expr.lit else {
            continue;
        };
        match pair.path.get_ident().map(ToString::to_string).as_deref() {
            Some(
                "with"
                | "serialize_with"
                | "deserialize_with"
                | "default"
                | "skip_serializing_if"
                | "getter",
            ) => {
                if let Ok(path) = value.parse::<syn::Path>() {
                    paths.visit_path(&path)
                }
            }
            Some("from" | "try_from" | "into" | "remote") => {
                if let Ok(ty) = value.parse::<syn::Type>() {
                    paths.visit_type(&ty)
                }
            }
            _ => {}
        }
    }
    paths.0
}

// Token scanning also works for non-expression grammars such as tokio::select!.
fn scan(tokens: TokenStream, out: &mut Vec<String>) {
    let tokens: Vec<_> = tokens.into_iter().collect();
    let punct = |i, ch| matches!(tokens.get(i),Some(TokenTree::Punct(p)) if p.as_char()==ch);
    let mut i = 0;
    while i < tokens.len() {
        if let TokenTree::Group(group) = &tokens[i] {
            scan(group.stream(), out)
        }
        let absolute = punct(i, ':') && punct(i + 1, ':');
        if absolute {
            i += 2
        }
        let Some(TokenTree::Ident(id)) = tokens.get(i) else {
            i += 1;
            continue;
        };
        let mut path = if absolute {
            format!("::{id}")
        } else {
            id.to_string()
        };
        i += 1;
        while punct(i, ':') && punct(i + 1, ':') {
            let Some(TokenTree::Ident(next)) = tokens.get(i + 2) else {
                break;
            };
            path.push_str("::");
            path.push_str(&next.to_string());
            i += 3;
        }
        if path.contains("::")
            || punct(i, '!')
            || matches!(tokens.get(i),Some(TokenTree::Group(g)) if g.delimiter()==proc_macro2::Delimiter::Parenthesis)
        {
            out.push(path)
        }
    }
}

pub fn paths(node: &SyntaxNode) -> Vec<String> {
    if let Some(attr) = ast::Attr::cast(node.clone()) {
        return serde_paths(attr);
    }
    let mut out = vec![];
    if let Some(call) = ast::MacroCall::cast(node.clone())
        && let Some(tokens) = call.token_tree()
        && let Ok(stream) = tokens.to_string().parse()
    {
        scan(stream, &mut out)
    }
    out
}

pub fn local(path: &str, source: &str, modules: &[String]) -> Option<(String, String)> {
    let mut base = source;
    let mut parts = path.split("::").peekable();
    match parts.next()? {
        "crate" => base = "crate",
        "self" => {}
        "super" => {
            base = base.rsplit_once("::")?.0;
            while parts.peek() == Some(&"super") {
                parts.next();
                base = base.rsplit_once("::")?.0;
            }
        }
        _ => return None,
    }
    let item = std::iter::once(base)
        .chain(parts)
        .collect::<Vec<_>>()
        .join("::");
    let module = modules
        .iter()
        .filter(|m| crate::policy::within(&item, m))
        .max_by_key(|m| m.len())?;
    Some((module.clone(), item))
}
