use ra_ap_syntax::{
    AstNode, SyntaxNode,
    ast::{self, HasName},
};
use std::collections::HashMap;

fn segments(path: &ast::Path) -> Vec<String> {
    path.segments()
        .filter_map(|s| s.name_ref().map(|n| n.to_string()))
        .collect()
}

fn import(tree: &ast::UseTree) -> Vec<String> {
    let mut chain = tree
        .syntax()
        .ancestors()
        .filter_map(ast::UseTree::cast)
        .filter_map(|t| t.path())
        .collect::<Vec<_>>();
    chain.reverse();
    let mut parts = chain.iter().flat_map(segments).collect::<Vec<_>>();
    if parts.len() > 1 && parts.last().is_some_and(|s| s == "self") {
        parts.pop();
    }
    parts
}

// Keep block and inline module imports local, independent of declaration order.
#[derive(Default)]
pub struct Imports(HashMap<SyntaxNode, HashMap<String, String>>);
impl Imports {
    pub fn record(&mut self, tree: ast::UseTree) {
        if tree.use_tree_list().is_some() || tree.star_token().is_some() {
            return;
        }
        let parts = import(&tree);
        let alias = match tree.rename() {
            Some(r) => r.name().map(|n| n.to_string()),
            None => parts.last().cloned(),
        };
        if let Some(alias) = alias
            && let Some(scope) = tree
                .syntax()
                .ancestors()
                .find_map(ast::Use::cast)
                .and_then(|u| u.syntax().parent())
        {
            self.0
                .entry(scope)
                .or_default()
                .insert(alias, parts.join("::"));
        }
    }
    pub fn resolve(&self, path: &ast::Path) -> Option<String> {
        let tree = path.syntax().parent().and_then(ast::UseTree::cast);
        let mut parts = tree.as_ref().map(import).unwrap_or_else(|| segments(path));
        let first = parts.first_mut()?;
        let mut imported = false;
        if tree.is_none() && !path.to_string().starts_with("::") {
            for scope in path.syntax().ancestors() {
                if let Some(value) = self.0.get(&scope).and_then(|m| m.get(first)) {
                    *first = value.clone();
                    imported = true;
                    break;
                }
                if ast::ItemList::can_cast(scope.kind()) {
                    break;
                }
            }
        }
        // An unresolved bare expression can be a local binding in incomplete HIR.
        // Imports, macros and explicit absolute paths still have external evidence.
        if !imported
            && tree.is_none()
            && path.qualifier().is_none()
            && !path.to_string().starts_with("::")
            && path
                .syntax()
                .parent()
                .and_then(ast::PathExpr::cast)
                .is_some()
        {
            return None;
        }
        if matches!(
            first.split("::").next(),
            Some("crate" | "self" | "super" | "Self")
        ) {
            return None;
        }
        Some(format!("::{}", parts.join("::")))
    }
}
