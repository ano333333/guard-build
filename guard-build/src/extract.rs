//! The only stage that walks the rust-analyzer database: it turns one crate into owned
//! module names, raw declarations, references and definitions.
use super::{Definition, Kind, Location, config, db, embedded, external, path, prelude::Prelude};
use ra_ap_cfg::CfgOptions;
use ra_ap_hir::{
    Adt, AsAssocItem, Crate, Module, ModuleDef, PathResolution, Semantics, SemanticsScope,
};
use ra_ap_ide_db::RootDatabase;
use ra_ap_syntax::{AstNode, SyntaxNode, ast, ast::make};
use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
};

/// One reference from `source` to a definition in the local module `target`, or to the
/// external path `item` when `target` is None. External paths have no kind.
pub(crate) struct Edge {
    pub source: String,
    pub target: Option<String>,
    pub item: String,
    pub loc: Location,
    pub kind: Option<Kind>,
}

/// An active `architecture!` invocation, not yet parsed.
pub(crate) struct RawDeclaration {
    /// Module containing the invocation.
    pub owner: String,
    /// `file:line` of the macro path.
    pub site: String,
    /// The opening delimiter of the token tree.
    pub open: Location,
    /// The token tree as written, including its delimiters.
    pub tokens: String,
}

pub(crate) struct Extraction {
    /// Every module of the crate, in rust-analyzer order.
    pub modules: Vec<String>,
    /// Invocations with a token tree and a scope, in walk order.
    pub declarations: Vec<RawDeclaration>,
    /// Whether any active `architecture!` invocation exists, even an unusable one.
    pub declared: bool,
    pub edges: Vec<Edge>,
    /// The type in `Type::member`, checked only by `incoming(kind)`.
    pub qualifiers: Vec<Edge>,
    pub definitions: Vec<Definition>,
    /// The prelude the crate root selects, std's or core's.
    pub prelude: Prelude,
}

// `architecture!`, any path ending in it, or a name that a `use` in the same module
// renames from `import_guard::architecture`.
fn is_architecture(call: &ast::MacroCall, imports: &external::Imports) -> bool {
    let Some(path) = call.path() else {
        return false;
    };
    if path
        .segment()
        .is_some_and(|s| s.to_string() == "architecture")
    {
        return true;
    }
    path.qualifier().is_none()
        && imports.candidates(
            call.syntax(),
            &path.to_string(),
            false,
            true,
            external::Single::Root,
            &|_| false,
        ) == ["::import_guard::architecture"]
}

// Whether a first path segment names something of the crate where `scope` is: a generic
// parameter, a local item, module or binding, or a builtin type. A builtin attribute
// such as `test` can also be a crate name.
fn local(scope: &SemanticsScope<'_>, name: &str) -> bool {
    !name.is_empty()
        && scope
            .speculative_resolve(&make::path_from_text(name))
            .is_some_and(|r| !matches!(r, PathResolution::BuiltinAttr(_)))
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

/// Crates of the sysroot a crate may name without `--extern`. Only `core` is in the extern
/// prelude under `#![no_std]`; `std` then needs `extern crate std`. The others need
/// `extern crate` too, but a crate that compiles can only name them after one.
const SYSROOT: &[&str] = &["core", "alloc", "proc_macro", "test"];

/// The crates a compilation links: the given `--extern` names, the sysroot crates and
/// every `extern crate` at the crate root (`extern crate rustc_driver;`).
fn linked(
    externs: &BTreeSet<String>,
    prelude: Prelude,
    root: Option<&SyntaxNode>,
) -> BTreeSet<String> {
    let mut crates = externs.clone();
    crates.extend(SYSROOT.iter().map(|c| c.to_string()));
    if !prelude.no_std {
        crates.insert("std".into());
    }
    crates.extend(
        root.into_iter()
            .flat_map(SyntaxNode::children)
            .filter_map(ast::ExternCrate::cast)
            .filter_map(|e| e.name_ref())
            .map(|n| n.to_string().trim_start_matches("r#").to_owned())
            .filter(|n| n != "self"),
    );
    crates
}

pub(crate) fn extract(
    root: &Path,
    cfg: &CfgOptions,
    externs: Option<&BTreeSet<String>>,
) -> Extraction {
    let (db, files) = db::load(root, cfg);
    let sem = Semantics::new(&db);
    let mut declarations = vec![];
    let mut edges = vec![];
    let mut qualifiers = vec![];
    let mut declared = false;
    let krate = Crate::all(&db)[0];
    let modules = krate.modules(&db);
    let names = modules.iter().map(|m| name(&db, *m)).collect::<Vec<_>>();
    let root_syntax = krate
        .root_module(&db)
        .as_source_file_id(&db)
        .map(|file| sem.parse(file).syntax().clone());
    let prelude = Prelude {
        no_std: root_syntax
            .as_ref()
            .is_some_and(|root| config::no_std(root, cfg)),
    };
    let crates = externs.map(|externs| linked(externs, prelude, root_syntax.as_ref()));
    for &module in &modules {
        let Some(file) = module.as_source_file_id(&db) else {
            continue;
        };
        let path = files.path(file.file_id(&db));
        let source = sem.parse(file);
        let text = source.syntax().text().to_string();
        let newlines: Vec<_> = text.match_indices('\n').map(|(offset, _)| offset).collect();
        // Line and column of a byte offset, both from 1, the column in characters.
        let position = |offset: usize| {
            let line = newlines.partition_point(|&pos| pos < offset);
            let start = line
                .checked_sub(1)
                .map_or(0, |previous| newlines[previous] + 1);
            (line + 1, text[start..offset].chars().count() + 1)
        };
        // Comments directly above an item belong to its node, so start at the first token
        // that is neither whitespace nor a comment. The location ends where the node does.
        let location = |node: &SyntaxNode| {
            let start = node
                .descendants_with_tokens()
                .filter_map(|element| element.into_token())
                .find(|token| !token.kind().is_trivia())
                .map_or(node.text_range().start(), |token| {
                    token.text_range().start()
                });
            let (line, column) = position(start.into());
            let (end_line, end_column) = position(node.text_range().end().into());
            Location {
                file: path.display().to_string(),
                line,
                column,
                end_line,
                end_column,
            }
        };
        let nodes = config::active(source.syntax(), cfg);
        let mut imports = external::Imports::new(prelude, crates.clone());
        for tree in nodes.iter().cloned().filter_map(ast::UseTree::cast) {
            imports.record(tree)
        }
        for ext in nodes.iter().cloned().filter_map(ast::ExternCrate::cast) {
            imports.record_extern(ext)
        }
        for node in nodes {
            if let Some(call) = ast::MacroCall::cast(node.clone())
                && is_architecture(&call, &imports)
            {
                declared = true;
                let (Some(tokens), Some(scope)) = (call.token_tree(), sem.scope(&node)) else {
                    continue;
                };
                // The site is the macro path itself, after any attributes.
                let site = call
                    .path()
                    .map_or_else(|| location(&node), |p| location(p.syntax()))
                    .to_string();
                declarations.push(RawDeclaration {
                    owner: name(&db, scope.module()),
                    site,
                    open: location(tokens.syntax()),
                    tokens: tokens.to_string(),
                });
                continue;
            }
            for (raw, single) in embedded::paths(&node) {
                let Some(scope) = sem.scope(&node) else {
                    continue;
                };
                let source = name(&db, scope.module());
                let raw = raw.replace("r#", "");
                for item in imports.expand(
                    &node,
                    raw.trim_start_matches("::"),
                    path::is_external(&raw),
                    false,
                    single,
                    &|first| local(&scope, first),
                ) {
                    let (target, item) = if path::is_external(&item) {
                        (None, item)
                    } else if let Some((module, item)) = embedded::local(&item, &source, &names) {
                        (Some(module), item)
                    } else {
                        continue;
                    };
                    if target.as_ref() != Some(&source) {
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
                    && let Some(Definition {
                        module: target,
                        item,
                        kind,
                    }) = definition(&db, ModuleDef::Function(function))
                {
                    let source = name(&db, scope.module());
                    if source != target {
                        let loc = call
                            .name_ref()
                            .map_or_else(|| location(&node), |n| location(n.syntax()));
                        edges.push(Edge {
                            source,
                            target: Some(target),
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
            if node
                .parent()
                .and_then(ast::MacroCall::cast)
                .is_some_and(|call| is_architecture(&call, &imports))
            {
                continue;
            }
            let Some(scope) = sem.scope(&node) else {
                continue;
            };
            let source = name(&db, scope.module());
            let Definition {
                module: target,
                item,
                kind,
            } = match sem.resolve_path(&p) {
                Some(PathResolution::Def(def)) => {
                    // Type::member explicitly names a type as well as an operation.
                    // Keep that classification separate from outgoing item matching.
                    if def.as_assoc_item(&db).is_some()
                        && let Some(prefix) = p.qualifier()
                        && let Some(PathResolution::Def(ty @ ModuleDef::Adt(_))) =
                            sem.resolve_path(&prefix)
                        && let Some(Definition {
                            module: target,
                            item,
                            kind,
                        }) = definition(&db, ty)
                        && target != source
                    {
                        qualifiers.push(Edge {
                            source: source.clone(),
                            target: Some(target),
                            item,
                            kind,
                            loc: location(&node),
                        });
                    }
                    let Some(found) = definition(&db, def) else {
                        continue;
                    };
                    if found.module == source {
                        continue;
                    }
                    found
                }
                None => {
                    for path in imports.resolve(&p, &|first| local(&scope, first)) {
                        // Importing the declaration macro to rename it is not a dependency.
                        if path::is_external(&path) && path != "::import_guard::architecture" {
                            edges.push(Edge {
                                source: source.clone(),
                                target: None,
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
                target: Some(target),
                item,
                loc: location(&node),
                kind,
            });
        }
    }
    // Macro tokens and serde strings lack HIR path nodes. Only classify a reconstructed
    // path when it matches a known definition, never by guessing from capitalization.
    let definitions = definitions(&db, &modules);
    let kinds: HashMap<_, _> = definitions
        .iter()
        .filter_map(|d| Some((d.item.as_str(), d.kind?)))
        .collect();
    for edge in &mut edges {
        if edge.kind.is_none() && edge.target.is_some() {
            edge.kind = kinds.get(edge.item.as_str()).copied();
        }
    }
    Extraction {
        modules: names,
        declarations,
        declared,
        edges,
        qualifiers,
        definitions,
        prelude,
    }
}

fn definition(db: &RootDatabase, def: ModuleDef) -> Option<Definition> {
    if let ModuleDef::Module(m) = def {
        let path = name(db, m);
        return Some(Definition {
            module: path.clone(),
            item: path,
            kind: None,
        });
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
    Some(Definition {
        item: format!("{path}::{suffix}"),
        module: path,
        kind,
    })
}

// Every named definition except modules, sorted and deduplicated.
fn definitions(db: &RootDatabase, modules: &[Module]) -> Vec<Definition> {
    let mut found = vec![];
    let mut record = |def| {
        if !matches!(def, ModuleDef::Module(_))
            && let Some(entry) = definition(db, def)
        {
            found.push(entry);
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
    found.sort();
    found.dedup();
    found
}
