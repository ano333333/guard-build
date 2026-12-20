use ra_ap_syntax::{
    AstNode, SyntaxNode,
    ast::{self, HasName},
};
use std::collections::HashMap;

fn segments(path: &ast::Path) -> Vec<String> {
    path.segments()
        .filter_map(|s| {
            s.name_ref()
                .map(|n| n.to_string().trim_start_matches("r#").to_owned())
        })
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
pub struct Imports {
    aliases: HashMap<SyntaxNode, HashMap<String, String>>,
    globs: HashMap<SyntaxNode, Vec<String>>,
}
impl Imports {
    pub fn record_extern(&mut self, node: ast::ExternCrate) {
        if let (Some(scope), Some(alias), Some(name)) = (
            node.syntax().parent(),
            node.rename().and_then(|r| r.name()),
            node.name_ref(),
        ) {
            self.aliases
                .entry(scope)
                .or_default()
                .insert(alias.to_string(), name.to_string());
        }
    }
    pub fn record(&mut self, tree: ast::UseTree) {
        if tree.use_tree_list().is_some() {
            return;
        }
        let parts = import(&tree);
        if tree.star_token().is_some() {
            if let Some(scope) = tree
                .syntax()
                .ancestors()
                .find_map(ast::Use::cast)
                .and_then(|u| u.syntax().parent())
                && !matches!(
                    parts.first().map(String::as_str),
                    None | Some("crate" | "self" | "super")
                )
            {
                self.globs.entry(scope).or_default().push(parts.join("::"));
            }
            return;
        }
        let alias = match tree.rename() {
            Some(r) => r
                .name()
                .map(|n| n.to_string().trim_start_matches("r#").to_owned()),
            None => parts.last().cloned(),
        };
        if let Some(alias) = alias
            && let Some(scope) = tree
                .syntax()
                .ancestors()
                .find_map(ast::Use::cast)
                .and_then(|u| u.syntax().parent())
        {
            self.aliases
                .entry(scope)
                .or_default()
                .insert(alias, parts.join("::"));
        }
    }
    pub fn resolve(&self, path: &ast::Path) -> Vec<String> {
        let tree = path.syntax().parent().and_then(ast::UseTree::cast);
        let parts = tree.as_ref().map(import).unwrap_or_else(|| segments(path));
        let bare = path
            .syntax()
            .parent()
            .and_then(ast::PathExpr::cast)
            .is_some();
        let absolute = path.to_string().starts_with("::");
        self.expand(
            path.syntax(),
            &parts.join("::"),
            absolute,
            tree.is_some(),
            bare,
        )
    }

    pub fn expand(
        &self,
        node: &SyntaxNode,
        path: &str,
        absolute: bool,
        in_use: bool,
        bare: bool,
    ) -> Vec<String> {
        let first = path.split("::").next().unwrap_or_default();
        if matches!(first, "" | "Self") {
            return vec![];
        }
        if matches!(first, "crate" | "self" | "super") {
            return vec![path.to_owned()];
        }
        let mut candidates = vec![];
        if !absolute {
            for scope in node.ancestors() {
                if let Some(value) = self.aliases.get(&scope).and_then(|m| m.get(first)) {
                    let expanded = format!("{}{}", value, &path[first.len()..]);
                    if matches!(value.split("::").next(), Some("crate" | "self" | "super")) {
                        return vec![expanded];
                    }
                    return vec![format!("::{expanded}")];
                }
                if !in_use && let Some(globs) = self.globs.get(&scope) {
                    for prefix in globs {
                        candidates.push(format!("::{prefix}::{path}"));
                    }
                }
                if ast::ItemList::can_cast(scope.kind()) {
                    break;
                }
            }
        }
        if bare && !absolute && !path.contains("::") {
            return vec![];
        }
        candidates.push(format!("::{path}"));
        candidates
    }
}
