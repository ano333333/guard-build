//! The only stage that walks the rust-analyzer database: it turns one crate into owned
//! module names, raw declarations, references and definitions.
use super::{
    Definition, Kind, Location, Usage, config, db, embedded, external, path, prelude::Prelude,
};
use ra_ap_cfg::CfgOptions;
use ra_ap_hir::{
    Adt, AsAssocItem, Crate, Impl, Macro, MacroKind, Module, ModuleDef, PathResolution, Semantics,
    SemanticsScope,
};
use ra_ap_ide_db::RootDatabase;
use ra_ap_syntax::{AstNode, SyntaxNode, ast, ast::make};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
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
    /// Only on an edge to a local definition that comes from a path in the syntax.
    pub usage: Option<Usage>,
    /// The modules the path names as written; see [`named`]. For a qualifier, those
    /// of the path up to the type. Empty for a method call, a path read from macro
    /// tokens and an external or unresolved path.
    pub named: Vec<String>,
    /// Only on a qualifier: the local module that defines the member the path goes on
    /// to, the `new` of `Type::new`. None when the member is external or unresolved,
    /// and on every other edge.
    pub member: Option<String>,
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
    /// The type in `Type::member`, checked only by `outgoing(kind)` and `incoming(kind)`.
    pub qualifiers: Vec<Edge>,
    pub definitions: Vec<Definition>,
    /// The defining module and the path of every local item an edge or a qualifier
    /// names that is neither a module nor among `definitions`, sorted and deduplicated:
    /// a path written in macro tokens that goes through a re-export, for one. Rules are
    /// asked about these too, so target comparisons count them.
    pub referenced: Vec<(String, String)>,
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
    // Written anywhere, also in a block: `const _: () = { impl User { ... } };`.
    let mut impls = vec![];
    let mut macros = vec![];
    // Indices of the edges read from macro tokens and serde strings, with whether the
    // path is the name of a macro call.
    let mut textual = vec![];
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
            if let Some(found) = ast::Impl::cast(node.clone()).and_then(|i| sem.to_impl_def(&i)) {
                impls.push(found);
            }
            if let Some(found) = ast::Macro::cast(node.clone()).and_then(|m| sem.to_macro_def(&m)) {
                macros.push(found);
            }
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
            for (raw, single, call) in embedded::paths(&node) {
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
                        textual.push((edges.len(), call));
                        edges.push(Edge {
                            source: source.clone(),
                            target,
                            item,
                            loc: location(&node),
                            kind: None,
                            usage: None,
                            named: vec![],
                            member: None,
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
                        ..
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
                            usage: None,
                            named: vec![],
                            member: None,
                        });
                    }
                }
                continue;
            }
            // The glob of a group, `use a::b::{*};`, has no path of its own: it stands
            // for the path of the tree around its group, as in `use a::b::*;`.
            let glob = ast::UseTree::cast(node.clone())
                .filter(|tree| tree.star_token().is_some() && tree.path().is_none());
            let p = if glob.is_some() {
                let around = (node.ancestors().skip(1))
                    .take_while(|n| {
                        ast::UseTree::can_cast(n.kind()) || ast::UseTreeList::can_cast(n.kind())
                    })
                    .filter_map(ast::UseTree::cast)
                    .find_map(|tree| tree.path());
                let Some(around) = around else {
                    continue;
                };
                around
            } else {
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
                p
            };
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
            // A macro call names a macro, whatever else has its name.
            let resolution = match node.parent().and_then(ast::MacroCall::cast) {
                Some(call) => sem
                    .resolve_macro_call(&call)
                    .map(|m| PathResolution::Def(ModuleDef::Macro(m))),
                None => sem.resolve_path(&p),
            };
            // A `use` imports the name in every namespace: a macro beside the function
            // or type of the same name is a reference of its own.
            if (glob.is_some()
                || node
                    .parent()
                    .is_some_and(|n| ast::UseTree::can_cast(n.kind())))
                && !matches!(resolution, Some(PathResolution::Def(ModuleDef::Macro(_))))
                && let Some(PathResolution::Def(found @ ModuleDef::Macro(_))) =
                    sem.resolve_path_per_ns(&p).and_then(|r| r.macro_ns)
                && let Some(found) = definition(&db, found)
                && found.module != source
            {
                edges.push(Edge {
                    source: source.clone(),
                    target: Some(found.module),
                    item: found.item,
                    loc: location(&node),
                    kind: found.kind,
                    usage: None,
                    named: named(&sem, &db, &p),
                    member: None,
                });
            }
            // Where the path stands: an expression that makes a value of what it names,
            // or the trait of `impl Trait for Type`. Patterns and types are neither.
            let parent = node.parent();
            let expression = parent.as_ref().is_some_and(|n| {
                (ast::RecordExpr::can_cast(n.kind()) || ast::PathExpr::can_cast(n.kind()))
                    && !assignee(n)
            });
            let implemented = parent.as_ref().is_some_and(|ty| {
                ty.parent()
                    .and_then(ast::Impl::cast)
                    .and_then(|i| i.trait_())
                    .is_some_and(|t| t.syntax() == ty)
            });
            // The edge of the type in `Type::member`, where `def` is what the whole
            // path resolves to, if anything, and `member` its definition. A member of
            // an alias is anything, one of a type an associated item.
            let qualifier = |def: Option<ModuleDef>, member: Option<&Definition>| {
                let prefix = p.qualifier()?;
                let Some(PathResolution::Def(ty)) = sem.resolve_path(&prefix) else {
                    return None;
                };
                let names = ty.as_assoc_item(&db).is_none()
                    && match ty {
                        ModuleDef::Adt(_) => def.is_none_or(|d| d.as_assoc_item(&db).is_some()),
                        ModuleDef::TypeAlias(_) => true,
                        _ => false,
                    };
                let found = definition(&db, ty).filter(|_| names)?;
                (found.module != source).then(|| Edge {
                    source: source.clone(),
                    target: Some(found.module),
                    item: found.item,
                    kind: found.kind,
                    usage: None,
                    loc: location(&node),
                    named: named(&sem, &db, &prefix),
                    member: member.map(|m| m.module.clone()),
                })
            };
            let Definition {
                module: target,
                item,
                kind,
                usage,
            } = match resolution {
                // `Self { .. }` and `Self(..)` name the type of the impl around them. No
                // other `Self` is an edge: a value made where the type is defined is no
                // reference, and `Self::member` names the member.
                Some(PathResolution::SelfType(implementation)) if expression => {
                    let Some(adt @ (Adt::Struct(_) | Adt::Union(_))) =
                        implementation.self_ty(&db).as_adt()
                    else {
                        continue;
                    };
                    let Some(found) = definition(&db, ModuleDef::Adt(adt)) else {
                        continue;
                    };
                    if found.module == source {
                        continue;
                    }
                    found
                }
                Some(PathResolution::Def(def)) => {
                    // Type::member explicitly names a type as well as an operation.
                    // Keep that classification separate from outgoing item matching.
                    // The type is named as written: an alias in `Id::new()` is a
                    // reference to the alias, not to the type it stands for. An alias
                    // is also the only trace of itself in `Alias::Variant`, where the
                    // variant belongs to the enum.
                    let found = definition(&db, def);
                    if let Some(edge) = qualifier(Some(def), found.as_ref()) {
                        qualifiers.push(edge);
                    }
                    let Some(found) = found else {
                        continue;
                    };
                    if found.module == source {
                        continue;
                    }
                    found
                }
                None => {
                    // The member may be unknown, a method of an external trait in
                    // `User::default()`; the type before it is named all the same.
                    if let Some(edge) = qualifier(None, None) {
                        qualifiers.push(edge);
                    }
                    for path in imports.resolve(&p, &|first| local(&scope, first)) {
                        // Importing the declaration macro to rename it is not a dependency.
                        if path::is_external(&path) && path != "::import_guard::architecture" {
                            edges.push(Edge {
                                source: source.clone(),
                                target: None,
                                item: path,
                                loc: location(&node),
                                kind: None,
                                usage: None,
                                named: vec![],
                                member: None,
                            });
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            // The definition says which usage a reference to it can have; the position
            // says whether this reference has it.
            let usage = usage.filter(|usage| match usage {
                Usage::Implement => implemented,
                Usage::Construct => expression,
            });
            edges.push(Edge {
                source,
                target: Some(target),
                item,
                loc: location(&node),
                kind,
                usage,
                named: named(&sem, &db, &p),
                member: None,
            });
        }
    }
    // Macro tokens and serde strings lack HIR path nodes. Only classify a reconstructed
    // path when it matches a known definition, never by guessing from capitalization.
    let definitions = definitions(&db, &modules, impls, macros);
    // A macro may share its path with a module, a function or a type. So the defining
    // module must agree too, and only `path!` names a macro.
    let kinds: HashMap<_, _> = definitions
        .iter()
        .filter_map(|d| {
            let kind = d.kind?;
            let key = (d.module.as_str(), d.item.as_str(), kind == Kind::Macro);
            Some((key, kind))
        })
        .collect();
    for (index, call) in textual {
        let edge = &mut edges[index];
        if let Some(target) = &edge.target {
            edge.kind = kinds
                .get(&(target.as_str(), edge.item.as_str(), call))
                .copied();
        }
    }
    let known: HashSet<_> = names
        .iter()
        .map(String::as_str)
        .chain(definitions.iter().map(|d| d.item.as_str()))
        .collect();
    let referenced: BTreeSet<_> = edges
        .iter()
        .chain(&qualifiers)
        .filter(|edge| !known.contains(edge.item.as_str()))
        .filter_map(|edge| Some((edge.target.clone()?, edge.item.clone())))
        .collect();
    let referenced = referenced.into_iter().collect();
    Extraction {
        modules: names,
        declarations,
        declared,
        edges,
        qualifiers,
        definitions,
        referenced,
        prelude,
    }
}

/// The modules a path names as written: every prefix of the path, the whole path
/// included, that resolves to a module, outermost first and each module once, where the
/// path first names it. A path in a `use` group continues the paths of the trees around
/// it, so `internal::User` in `use crate::domain::{internal::User};` names `crate`,
/// `crate::domain` and `crate::domain::internal`. A module is recorded by its own path,
/// whatever the prefix calls it: `super`, `self`, an alias or a re-exported name.
///
/// The whole path of a macro call names the macro, never a module that shares its
/// name, so only its qualifiers count.
fn named(sem: &Semantics<'_, RootDatabase>, db: &RootDatabase, path: &ast::Path) -> Vec<String> {
    let mut found = vec![];
    // The path this one is a prefix of, which is what stands in a `use` tree.
    let mut top = (path.syntax().ancestors())
        .take_while(|n| ast::Path::can_cast(n.kind()))
        .filter_map(ast::Path::cast)
        .last()
        .unwrap_or_else(|| path.clone());
    let call = (path.syntax().parent()).is_some_and(|n| ast::MacroCall::can_cast(n.kind()));
    let mut current = if call {
        path.qualifier()
    } else {
        Some(path.clone())
    };
    while let Some(prefix) = current {
        if let Some(PathResolution::Def(ModuleDef::Module(module))) = sem.resolve_path(&prefix) {
            found.push(name(db, module));
        }
        current = prefix.qualifier().or_else(|| {
            // The nearest tree around the group this path is in that has a path.
            let outer = (top.syntax().ancestors().skip(2))
                .take_while(|n| {
                    ast::UseTree::can_cast(n.kind()) || ast::UseTreeList::can_cast(n.kind())
                })
                .filter_map(ast::UseTree::cast)
                .find_map(|tree| tree.path())?;
            top = outer.clone();
            Some(outer)
        });
    }
    // Innermost first so far.
    found.reverse();
    let mut seen = HashSet::new();
    found.retain(|module| seen.insert(module.clone()));
    found
}

// Whether an expression is, or is part of, the left side of a destructuring assignment:
// `User { id: a } = user;`, `(Id(b), _) = pair;`. That side is written as an expression
// but takes a value apart like a pattern, and makes none.
fn assignee(expression: &SyntaxNode) -> bool {
    let mut child = expression.clone();
    while let Some(parent) = child.parent() {
        if let Some(binary) = ast::BinExpr::cast(parent.clone()) {
            return matches!(
                binary.op_kind(),
                Some(ast::BinaryOp::Assignment { op: None })
            ) && binary.lhs().is_some_and(|lhs| lhs.syntax() == &child);
        }
        // What an assignee nests in: tuples, slices, parentheses, and the fields of a
        // tuple struct or a record.
        if !(ast::TupleExpr::can_cast(parent.kind())
            || ast::ArrayExpr::can_cast(parent.kind())
            || ast::ParenExpr::can_cast(parent.kind())
            || ast::CallExpr::can_cast(parent.kind())
            || ast::ArgList::can_cast(parent.kind())
            || ast::RecordExpr::can_cast(parent.kind())
            || ast::RecordExprFieldList::can_cast(parent.kind())
            || ast::RecordExprField::can_cast(parent.kind()))
        {
            return false;
        }
        child = parent;
    }
    false
}

fn definition(db: &RootDatabase, def: ModuleDef) -> Option<Definition> {
    if let ModuleDef::Module(m) = def {
        let path = name(db, m);
        return Some(Definition {
            module: path.clone(),
            item: path,
            kind: None,
            usage: None,
        });
    }
    let mut module = def.module(db)?;
    let mut suffix = def.name(db)?.as_str().to_owned();
    // A trait call belongs to the contract, even when HIR resolves it to a concrete impl.
    let usage = match def {
        _ if def.as_assoc_item(db).is_some() => None,
        ModuleDef::Trait(_) => Some(Usage::Implement),
        ModuleDef::Adt(Adt::Struct(_) | Adt::Union(_)) | ModuleDef::EnumVariant(_) => {
            Some(Usage::Construct)
        }
        _ => None,
    };
    let (container, kind) = if let Some(assoc) = def.as_assoc_item(db) {
        if let Some(t) = assoc.container_or_implemented_trait(db) {
            (Some(ModuleDef::Trait(t)), Some(Kind::Trait))
        } else {
            (
                assoc
                    .implementing_ty(db)
                    .and_then(|ty| ty.as_adt())
                    .map(ModuleDef::Adt),
                Some(Kind::Inherent),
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
            ModuleDef::Adt(Adt::Union(_)) => (None, Some(Kind::Union)),
            ModuleDef::Trait(_) => (None, Some(Kind::Trait)),
            ModuleDef::Function(_) => (None, Some(Kind::Function)),
            // The alias itself, never the type it stands for.
            ModuleDef::TypeAlias(_) => (None, Some(Kind::Type)),
            ModuleDef::Const(_) => (None, Some(Kind::Const)),
            ModuleDef::Static(_) => (None, Some(Kind::Static)),
            // `macro_rules!` and `macro`, in the module that writes them even under
            // `#[macro_export]`. Procedural and builtin macros have no kind.
            ModuleDef::Macro(m) if m.kind(db) == MacroKind::Declarative => {
                (None, Some(Kind::Macro))
            }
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
        usage,
    })
}

// Every named definition except modules, sorted and deduplicated. `impls` and `macros`
// are those found in the syntax, which adds what no module scope lists: the impls written
// in a block, and the macros in one or without a path (a `macro_rules!` that is neither
// exported nor re-exported by a `use` is only in textual scope).
fn definitions(
    db: &RootDatabase,
    modules: &[Module],
    mut impls: Vec<Impl>,
    macros: Vec<Macro>,
) -> Vec<Definition> {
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
        impls.extend(module.impl_defs(db));
        // Textual scope also holds the macros a macro expansion defines, which are not
        // in the syntax, beside those inherited from the enclosing modules.
        for found in module.legacy_macros(db) {
            if found.module(db) == module {
                record(ModuleDef::Macro(found))
            }
        }
    }
    for implementation in impls {
        if implementation.trait_(db).is_none() {
            for item in implementation.items(db) {
                record(item.into())
            }
        }
    }
    for found in macros {
        record(ModuleDef::Macro(found))
    }
    found.sort();
    found.dedup();
    found
}
