use crate::prelude::{self, Prelude};
use ra_ap_syntax::{
    AstNode, SyntaxNode,
    ast::{self, HasName},
};
use std::collections::{BTreeSet, HashMap};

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

/// What an unimported, non-absolute single-segment name may stand for.
#[derive(Clone, Copy)]
pub enum Single {
    /// A macro or attribute name: also the crate-root item `::name`.
    Root,
    /// A type, pattern or call: only a candidate from a glob import.
    Glob,
    /// An ordinary expression name: nothing, unless it is a prelude name.
    Nothing,
}

// Keep block and inline module imports local, independent of declaration order.
#[derive(Default)]
pub struct Imports {
    aliases: HashMap<SyntaxNode, HashMap<String, String>>,
    globs: HashMap<SyntaxNode, Vec<String>>,
    prelude: Prelude,
    /// The crates the compilation links, when the caller knows them.
    crates: Option<BTreeSet<String>>,
}
impl Imports {
    pub fn new(prelude: Prelude, crates: Option<BTreeSet<String>>) -> Self {
        Self {
            prelude,
            crates,
            ..Self::default()
        }
    }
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
    /// `local` says whether a first segment names something in the crate at `path`.
    pub fn resolve(&self, path: &ast::Path, local: &dyn Fn(&str) -> bool) -> Vec<String> {
        let tree = path.syntax().parent().and_then(ast::UseTree::cast);
        let parts = tree.as_ref().map(import).unwrap_or_else(|| segments(path));
        let parent = path.syntax().parent();
        let single = match parent.as_ref().map(|p| p.kind()) {
            Some(kind) if ast::MacroCall::can_cast(kind) || ast::Meta::can_cast(kind) => {
                Single::Root
            }
            Some(kind) if ast::PathExpr::can_cast(kind) => Single::Nothing,
            _ => Single::Glob,
        };
        let absolute = path.to_string().starts_with("::");
        self.expand(
            path.syntax(),
            &parts.join("::"),
            absolute,
            tree.is_some(),
            single,
            local,
        )
    }

    /// The external paths an unresolved path may stand for, as [`Imports::candidates`]
    /// finds them. When the linked crates are known, a candidate `::first::...` remains
    /// only if `first` is one of them, if the path was written absolute (`::name`, an
    /// explicit attempt to name a crate) or if it is the `::name` of a bare macro or
    /// attribute name, which `#[macro_use]` can provide without any crate root.
    pub fn expand(
        &self,
        node: &SyntaxNode,
        path: &str,
        absolute: bool,
        in_use: bool,
        single: Single,
        local: &dyn Fn(&str) -> bool,
    ) -> Vec<String> {
        let mut candidates = self.candidates(node, path, absolute, in_use, single, local);
        if let Some(crates) = &self.crates
            && !absolute
        {
            let bare = (!in_use && matches!(single, Single::Root) && !path.contains("::"))
                .then(|| format!("::{path}"));
            candidates.retain(|candidate| {
                let Some(rooted) = candidate.strip_prefix("::") else {
                    return true;
                };
                let first = rooted.split("::").next().unwrap_or_default();
                crates.contains(first) || bare.as_deref() == Some(candidate)
            });
        }
        candidates
    }

    /// The external paths an unresolved path may stand for, in this order: an import
    /// alias of its first segment; nothing when that segment is a primitive type or names
    /// something in the crate (a generic parameter, a local item, macro or binding); the
    /// std path of a prelude name or of a bare std macro name, with glob candidates;
    /// otherwise glob candidates and `::path`.
    pub fn candidates(
        &self,
        node: &SyntaxNode,
        path: &str,
        absolute: bool,
        in_use: bool,
        single: Single,
        local: &dyn Fn(&str) -> bool,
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
            if !in_use {
                if prelude::primitive(first) || local(first) {
                    return vec![];
                }
                let bare = path.len() == first.len();
                // A bare macro or attribute name is looked up among the std macros.
                let std = match single {
                    Single::Root if bare => self.prelude.macro_path(first),
                    _ => self.prelude.item(first),
                };
                if let Some(std) = std {
                    if matches!(single, Single::Nothing) && bare {
                        candidates.clear();
                    }
                    let std = format!("{std}{}", &path[first.len()..]);
                    if !candidates.contains(&std) {
                        candidates.push(std);
                    }
                    return candidates;
                }
            }
        }
        // Only a macro name, an import or a crate-qualified path names an external root
        // item; any other unimported bare type or call is local or generated.
        if !absolute && !in_use && !path.contains("::") {
            match single {
                Single::Root => {}
                Single::Glob => return candidates,
                Single::Nothing => return vec![],
            }
        }
        candidates.push(format!("::{path}"));
        candidates
    }
}
