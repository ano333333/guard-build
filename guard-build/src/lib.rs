mod config;
mod embedded;
mod external;
pub use config::cargo_cfg;
pub use ra_ap_cfg::CfgOptions;
use ra_ap_hir::{AsAssocItem, AssocItemContainer};
mod db;
mod graph;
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
    build_check(root.as_ref(), false)
}

/// Like check, but fail the build on unused allow rules as well.
pub fn check_strict(root: impl AsRef<Path>) {
    build_check(root.as_ref(), true)
}

fn build_check(root: &Path, strict: bool) {
    println!(
        "cargo:rerun-if-changed={}",
        root.canonicalize().unwrap().parent().unwrap().display()
    );
    let (mut errors, warnings) = analyze_with_warnings(root, &cargo_cfg(std::env::vars()));
    for warning in warnings {
        if strict {
            errors.push(warning)
        } else {
            println!("cargo:warning={warning}");
        }
    }
    if !errors.is_empty() {
        panic!("architecture violations:\n{}", errors.join("\n"))
    }
}

/// Analyze one crate with explicit feature and target options, without Cargo output.
pub fn analyze(root: &Path, cfg: &CfgOptions) -> Vec<String> {
    analyze_with_warnings(root, cfg).0
}

/// Return violations and non-fatal unused allow diagnostics separately.
pub fn analyze_with_warnings(root: &Path, cfg: &CfgOptions) -> (Vec<String>, Vec<String>) {
    let (db, paths) = db::load(root, cfg);
    let sem = Semantics::new(&db);
    let mut policies = Policies::default();
    let mut edges = vec![];
    let mut errors = vec![];
    let krate = Crate::all(&db)[0];
    let modules = krate.modules(&db);
    let names = modules.iter().map(|m| name(&db, *m)).collect::<Vec<_>>();
    for module in modules {
        let Some(file) = module.as_source_file_id(&db) else {
            continue;
        };
        let path = &paths[file.file_id(&db).index() as usize];
        let source = sem.parse(file);
        let text = source.syntax().text().to_string();
        let newlines: Vec<_> = text.match_indices('\n').map(|(offset, _)| offset).collect();
        let location = |node: &SyntaxNode| {
            let offset = usize::from(node.text_range().start());
            format!(
                "{}:{}",
                path.display(),
                newlines.partition_point(|&pos| pos < offset) + 1
            )
        };
        let nodes = config::active(source.syntax(), cfg);
        let mut imports = external::Imports::default();
        for tree in nodes.iter().cloned().filter_map(ast::UseTree::cast) {
            imports.record(tree)
        }
        for ext in nodes.iter().cloned().filter_map(ast::ExternCrate::cast) {
            imports.record_extern(ext)
        }
        for node in nodes {
            if let Some(call) = ast::MacroCall::cast(node.clone())
                && call
                    .path()
                    .and_then(|p| p.segment())
                    .is_some_and(|s| s.to_string() == "architecture")
                && let Some(tokens) = call.token_tree()
                && let Some(scope) = sem.scope(&node)
            {
                let body = tokens.to_string();
                match syn::parse_str::<policy::Declaration>(&body[1..body.len() - 1]) {
                    Ok(declaration) => {
                        let owner = name(&db, scope.module());
                        for (selector, block) in declaration.0 {
                            for candidate in &names {
                                let selected = match &selector {
                                    Some(glob) => policy::selects(&owner, candidate, glob),
                                    None => candidate == &owner,
                                };
                                if !selected {
                                    continue;
                                }
                                let mut policy = block.clone();
                                match policy.resolve(candidate) {
                                    Ok(()) => policies
                                        .entry(candidate.clone())
                                        .or_default()
                                        .push((policy, location(&node))),
                                    Err(e) => errors.push(format!("{}: {e}", location(&node))),
                                }
                            }
                        }
                    }
                    Err(e) => errors.push(format!("{}: {e}", location(&node))),
                }
                continue;
            }
            for raw in embedded::paths(&node) {
                let Some(scope) = sem.scope(&node) else {
                    continue;
                };
                let source = name(&db, scope.module());
                let raw = raw.replace("r#", "");
                for item in imports.expand(
                    &node,
                    raw.trim_start_matches("::"),
                    raw.starts_with("::"),
                    false,
                    false,
                ) {
                    let (target, item) = if item.starts_with("::") {
                        (String::new(), item)
                    } else if let Some(pair) = embedded::local(&item, &source, &names) {
                        pair
                    } else {
                        continue;
                    };
                    if target != source {
                        edges.push((source.clone(), target, item, false, location(&node)))
                    }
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
            if node.parent().and_then(ast::MacroCall::cast).is_some()
                && p.segment().is_some_and(|s| s.to_string() == "architecture")
            {
                continue;
            }
            let Some(scope) = sem.scope(&node) else {
                continue;
            };
            let source = name(&db, scope.module());
            let (target, item) = match sem.resolve_path(&p) {
                Some(PathResolution::Def(def)) => {
                    let Some(pair) = definition(&db, def) else {
                        continue;
                    };
                    if pair.0 == source {
                        continue;
                    }
                    pair
                }
                None => {
                    for path in imports.resolve(&p) {
                        if path.starts_with("::") {
                            edges.push((
                                source.clone(),
                                String::new(),
                                path,
                                false,
                                location(&node),
                            ));
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            let public = node
                .ancestors()
                .find_map(ast::Use::cast)
                .and_then(|u| u.visibility())
                .is_some();
            edges.push((source, target, item, public, location(&node)));
        }
    }
    graph::check(&policies, &edges, &mut errors);
    for (source, target, item, public, loc) in edges {
        if let Some(site) = violation(&policies, &source, Direction::Outgoing, &target, &item) {
            errors.push(format!(
                "{loc}: {source} -> {item} violates outgoing at {site}"
            ));
        }
        let (dir, label) = if public {
            (Direction::Reexport, "reexport")
        } else {
            (Direction::Incoming, "incoming")
        };
        if !target.is_empty()
            && let Some(site) = violation(&policies, &target, dir, &source, &source)
        {
            errors.push(format!(
                "{loc}: {source} -> {item} violates {label} at {site}"
            ));
        }
    }
    errors.sort();
    errors.dedup();
    let mut warnings = vec![];
    for (owner, blocks) in policies {
        for (block, site) in blocks {
            for rule in block.rules {
                if let Some(paths) = rule.unused_allow() {
                    warnings.push(format!("{site}: unused allow({paths}) in {owner}"));
                }
            }
        }
    }
    warnings.sort();
    (errors, warnings)
}

type Policies = HashMap<String, Vec<(Policy, String)>>;

fn violation<'a>(
    policies: &'a Policies,
    mut owner: &str,
    dir: Direction,
    module: &str,
    item: &str,
) -> Option<&'a str> {
    loop {
        if policy::within(module, owner) {
            return None;
        }
        // Evaluate every peer so matching allow rules are counted even after a denial.
        let mut denied_at = None;
        let mut allowed = false;
        for (policy, site) in policies.get(owner).into_iter().flatten() {
            for rule in policy.rules.iter().filter(|r| r.direction == dir) {
                match rule.decide(module, item) {
                    Some(false) => {
                        denied_at.get_or_insert(site.as_str());
                    }
                    Some(true) => allowed = true,
                    None => {}
                }
            }
        }
        if denied_at.is_some() || allowed {
            return denied_at;
        }
        owner = owner.rsplit_once("::")?.0;
    }
}

fn definition(db: &RootDatabase, def: ModuleDef) -> Option<(String, String)> {
    if let ModuleDef::Module(m) = def {
        let path = name(db, m);
        return Some((path.clone(), path));
    }
    let mut module = def.module(db)?;
    let mut suffix = def.name(db)?.as_str().to_owned();
    let container = if let Some(assoc) = def.as_assoc_item(db) {
        match assoc.container(db) {
            AssocItemContainer::Impl(i) => i.self_ty(db).as_adt().map(ModuleDef::Adt),
            AssocItemContainer::Trait(t) => Some(ModuleDef::Trait(t)),
        }
    } else if let ModuleDef::EnumVariant(v) = def {
        Some(ModuleDef::Adt(v.parent_enum(db).into()))
    } else {
        None
    };
    if let Some(parent) = container {
        module = parent.module(db)?;
        suffix = format!("{}::{suffix}", parent.name(db)?.as_str());
    }
    let path = name(db, module);
    Some((path.clone(), format!("{path}::{suffix}")))
}
