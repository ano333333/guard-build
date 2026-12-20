mod config;
mod embedded;
mod external;
pub use config::cargo_cfg;
pub use ra_ap_cfg::CfgOptions;
use ra_ap_hir::{Adt, AsAssocItem};
mod db;
mod graph;
mod policy;
mod specificity;
use policy::{Direction, Kind, Policy};
use ra_ap_hir::{Crate, Module, ModuleDef, PathResolution, Semantics};
use ra_ap_ide_db::RootDatabase;
use ra_ap_syntax::{AstNode, SyntaxNode, ast};
use std::{collections::HashMap, path::Path};

struct Edge {
    source: String,
    target: String,
    item: String,
    loc: String,
    kind: Option<Kind>,
}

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
    let mut qualifiers = vec![];
    let mut errors = vec![];
    let krate = Crate::all(&db)[0];
    let modules = krate.modules(&db);
    let names = modules.iter().map(|m| name(&db, *m)).collect::<Vec<_>>();
    for &module in &modules {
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
                        edges.push(Edge {
                            source: source.clone(),
                            target,
                            item,
                            loc: location(&node),
                            kind: None,
                        })
                    }
                }
            }
            if let Some(call) = ast::MethodCallExpr::cast(node.clone()) {
                if let Some(function) = sem.resolve_method_call(&call)
                    && let Some(scope) = sem.scope(&node)
                    && let Some((target, item, kind)) =
                        definition(&db, ModuleDef::Function(function))
                {
                    let source = name(&db, scope.module());
                    if source != target {
                        let loc = call
                            .name_ref()
                            .map_or_else(|| location(&node), |n| location(n.syntax()));
                        edges.push(Edge {
                            source,
                            target,
                            item,
                            loc,
                            kind,
                        });
                    }
                }
                continue;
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
            let (target, item, kind) = match sem.resolve_path(&p) {
                Some(PathResolution::Def(def)) => {
                    // Type::member explicitly names a type as well as an operation.
                    // Keep that classification separate from outgoing item matching.
                    if def.as_assoc_item(&db).is_some()
                        && let Some(prefix) = p.qualifier()
                        && let Some(PathResolution::Def(ty @ ModuleDef::Adt(_))) =
                            sem.resolve_path(&prefix)
                        && let Some((target, item, kind)) = definition(&db, ty)
                        && target != source
                    {
                        qualifiers.push(Edge {
                            source: source.clone(),
                            target,
                            item,
                            kind,
                            loc: location(&node),
                        });
                    }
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
                            edges.push(Edge {
                                source: source.clone(),
                                target: String::new(),
                                item: path,
                                loc: location(&node),
                                kind: None,
                            });
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            edges.push(Edge {
                source,
                target,
                item,
                loc: location(&node),
                kind,
            });
        }
    }
    let mut layers = HashMap::new();
    for (owner, blocks) in &policies {
        let directions = blocks
            .iter()
            .flat_map(|(block, _)| &block.rules)
            .flat_map(|rule| rule.directions.iter().copied())
            .collect::<std::collections::HashSet<_>>();
        for dir in directions {
            let layer = policy::Layer::compile(owner, dir, blocks, &mut errors);
            layers.insert((owner.as_str(), dir), layer);
        }
    }
    // Invalid declarations have no reliable edge decisions or usage counts.
    if !errors.is_empty() {
        errors.sort();
        errors.dedup();
        return (errors, Vec::new());
    }
    if layers
        .keys()
        .any(|(_, dir)| matches!(dir, Direction::Classified(_)))
    {
        classify_embedded(&db, &modules, &mut edges);
    }
    graph::check(&policies, &edges, &mut errors);
    for Edge {
        source,
        target,
        item,
        loc,
        ..
    } in &edges
    {
        if let Some(site) = violation(&layers, source, Direction::Outgoing, target, item) {
            errors.push(format!(
                "{loc}: {source} -> {item} violates outgoing at {site}"
            ));
        }
        if !target.is_empty()
            && let Some(site) = violation(&layers, target, Direction::Incoming, source, source)
        {
            errors.push(format!(
                "{loc}: {source} -> {item} violates incoming at {site}"
            ));
        }
    }
    for Edge {
        source,
        target,
        item,
        loc,
        kind,
    } in edges.iter().chain(&qualifiers)
    {
        if let Some(kind) = kind
            && let Some(site) = violation(
                &layers,
                target,
                Direction::Classified(*kind),
                source,
                source,
            )
        {
            errors.push(format!(
                "{loc}: {source} -> {item} violates incoming({}) at {site}",
                kind.keyword()
            ));
        }
    }
    errors.sort();
    errors.dedup();
    let mut warnings = vec![];
    for (owner, blocks) in &policies {
        for (block, site) in blocks {
            for rule in &block.rules {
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
    layers: &HashMap<(&str, Direction), policy::Layer<'a>>,
    mut owner: &str,
    dir: Direction,
    module: &str,
    item: &str,
) -> Option<&'a str> {
    loop {
        if policy::within(module, owner) {
            return None;
        }
        if let Some(result) = layers
            .get(&(owner, dir))
            .and_then(|layer| layer.decide(module, item))
        {
            return result.err();
        }
        owner = owner.rsplit_once("::")?.0;
    }
}

fn definition(db: &RootDatabase, def: ModuleDef) -> Option<(String, String, Option<Kind>)> {
    if let ModuleDef::Module(m) = def {
        let path = name(db, m);
        return Some((path.clone(), path, None));
    }
    let mut module = def.module(db)?;
    let mut suffix = def.name(db)?.as_str().to_owned();
    // A trait call belongs to the contract, even when HIR resolves it to a concrete impl.
    let (container, kind) = if let Some(assoc) = def.as_assoc_item(db) {
        if let Some(t) = assoc.container_or_implemented_trait(db) {
            (Some(ModuleDef::Trait(t)), Some(Kind::Trait))
        } else {
            (
                assoc
                    .implementing_ty(db)
                    .and_then(|ty| ty.as_adt())
                    .map(ModuleDef::Adt),
                Some(Kind::Impl),
            )
        }
    } else {
        match def {
            ModuleDef::EnumVariant(v) => (
                Some(ModuleDef::Adt(v.parent_enum(db).into())),
                Some(Kind::Enum),
            ),
            ModuleDef::Adt(Adt::Enum(_)) => (None, Some(Kind::Enum)),
            ModuleDef::Adt(Adt::Struct(_)) => (None, Some(Kind::Struct)),
            ModuleDef::Trait(_) => (None, Some(Kind::Trait)),
            ModuleDef::Function(_) => (None, Some(Kind::Function)),
            _ => (None, None),
        }
    };
    if let Some(parent) = container {
        module = parent.module(db)?;
        suffix = format!("{}::{suffix}", parent.name(db)?.as_str());
    }
    let path = name(db, module);
    Some((path.clone(), format!("{path}::{suffix}"), kind))
}

// Macro tokens and serde strings lack HIR path nodes. Only classify a reconstructed
// path when it matches a known definition, never by guessing from capitalization.
fn classify_embedded(db: &RootDatabase, modules: &[Module], edges: &mut [Edge]) {
    let mut kinds = HashMap::new();
    let mut record = |def| {
        if let Some((_, path, Some(kind))) = definition(db, def) {
            kinds.insert(path, kind);
        }
    };
    for &module in modules {
        for def in module.declarations(db) {
            record(def);
            match def {
                ModuleDef::Trait(t) => {
                    for item in t.items(db) {
                        record(item.into())
                    }
                }
                ModuleDef::Adt(Adt::Enum(e)) => {
                    for variant in e.variants(db) {
                        record(ModuleDef::EnumVariant(variant))
                    }
                }
                _ => {}
            }
        }
        for implementation in module.impl_defs(db) {
            if implementation.trait_(db).is_none() {
                for item in implementation.items(db) {
                    record(item.into())
                }
            }
        }
    }
    for edge in edges {
        if edge.kind.is_none() && !edge.target.is_empty() {
            edge.kind = kinds.get(&edge.item).copied();
        }
    }
}
