mod db;
mod policy;
use policy::{Direction, Policy};
use ra_ap_hir::{Crate, Module, ModuleDef, PathResolution, Semantics};
use ra_ap_ide_db::RootDatabase;
use ra_ap_syntax::{
    AstNode, SyntaxNode,
    ast::{self, HasVisibility},
};
use std::{collections::HashMap, path::Path};

fn name(db: &RootDatabase, module: Module) -> String {
    let mut result = "crate".to_string();
    for part in module.path_to_root(db).into_iter().rev().skip(1) {
        if let Some(n) = part.name(db) {
            result.push_str("::");
            result.push_str(n.as_str());
        }
    }
    result
}

/// Call from build.rs, once for each crate root.
pub fn check(root: impl AsRef<Path>) {
    let root = root.as_ref();
    println!(
        "cargo:rerun-if-changed={}",
        root.canonicalize().unwrap().parent().unwrap().display()
    );
    let errors = analyze(root);
    if !errors.is_empty() {
        panic!("architecture violations:\n{}", errors.join("\n"))
    }
}

pub fn analyze(root: &Path) -> Vec<String> {
    let (db, paths) = db::load(root);
    let sem = Semantics::new(&db);
    let mut policies = HashMap::new();
    let mut edges = vec![];
    let mut errors = vec![];
    let krate = Crate::all(&db)[0];
    for module in krate.modules(&db) {
        let Some(file) = module.as_source_file_id(&db) else {
            continue;
        };
        let path = &paths[file.file_id(&db).index() as usize];
        let source = sem.parse(file);
        let text = source.syntax().text().to_string();
        let location = |node: &SyntaxNode| {
            let offset = usize::from(node.text_range().start());
            format!(
                "{}:{}",
                path.display(),
                text[..offset].bytes().filter(|b| *b == b'\n').count() + 1
            )
        };
        for node in source.syntax().descendants() {
            if let Some(call) = ast::MacroCall::cast(node.clone())
                && call
                    .path()
                    .and_then(|p| p.segment())
                    .is_some_and(|s| s.to_string() == "architecture")
                && let Some(tokens) = call.token_tree()
                && let Some(scope) = sem.scope(&node)
            {
                let body = tokens.to_string();
                match syn::parse_str::<Policy>(&body[1..body.len() - 1]) {
                    Ok(policy) => policies
                        .entry(scope.module())
                        .or_insert_with(Vec::new)
                        .push((policy, location(&node))),
                    Err(e) => errors.push(format!("{}: {e}", location(&node))),
                }
            }
            let Some(p) = ast::Path::cast(node.clone()) else {
                continue;
            };
            if let Some(parent) = node.parent() {
                if ast::Path::can_cast(parent.kind()) {
                    continue;
                }
                if let Some(tree) = ast::UseTree::cast(parent)
                    && tree.use_tree_list().is_some()
                {
                    continue;
                }
            }
            let Some(PathResolution::Def(def)) = sem.resolve_path(&p) else {
                continue;
            };
            let target = match def {
                ModuleDef::Module(m) => m,
                _ => match def.module(&db) {
                    Some(m) => m,
                    None => continue,
                },
            };
            let Some(scope) = sem.scope(&node) else {
                continue;
            };
            let from = scope.module();
            if target == from || target.krate(&db) != krate {
                continue;
            }
            let public = node
                .ancestors()
                .find_map(ast::Use::cast)
                .and_then(|u| u.visibility())
                .is_some();
            edges.push((from, target, public, location(&node)));
        }
    }
    for (from, to, public, loc) in edges {
        let source = name(&db, from);
        let target = name(&db, to);
        for (owner, dir, other, label) in [
            (from, Direction::Outgoing, &target, "outgoing"),
            (
                to,
                if public {
                    Direction::Reexport
                } else {
                    Direction::Incoming
                },
                &source,
                if public { "reexport" } else { "incoming" },
            ),
        ] {
            for (policy, site) in policies.get(&owner).into_iter().flatten() {
                if policy
                    .0
                    .iter()
                    .any(|r| r.direction == dir && !r.permits(other))
                {
                    errors.push(format!(
                        "{loc}: {source} -> {target} violates {label} at {site}"
                    ))
                }
            }
        }
    }
    errors.sort();
    errors.dedup();
    errors
}
