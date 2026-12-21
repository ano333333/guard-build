mod config;
mod embedded;
mod external;
pub use config::cargo_cfg;
pub use ra_ap_cfg::CfgOptions;
use ra_ap_hir::{Adt, AsAssocItem};
mod db;
mod effective;
mod graph;
mod lint;
mod policy;
mod specificity;
pub use effective::{EffectivePair, Facet, OTHER_CRATES, Status};
pub use policy::{Action, Direction, Domain, Kind};
use policy::{Hit, Policy};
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
        && imports.expand(call.syntax(), &path.to_string(), false, true, false)
            == ["::import_guard::architecture"]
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

/// Like check, but fail the build on every warning as well.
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

/// Return violations and non-fatal warnings separately. Each warning starts with its lint
/// name, such as `unused_allow:` or `unknown_target:`, followed by the declaration site.
pub fn analyze_with_warnings(root: &Path, cfg: &CfgOptions) -> (Vec<String>, Vec<String>) {
    let analysis = inspect(root, cfg);
    (analysis.errors, analysis.warnings)
}

/// What a declared rule does. `deny_transitive` and `acyclic` are graph constraints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Operation {
    Allow,
    /// Allows its targets and denies by default in [`RuleInfo::domains`].
    AllowOnly,
    Deny,
    /// Denies its targets in the owner and every descendant, ahead of any allow or default.
    Forbid,
    DenyTransitive,
    Acyclic,
    /// `default(...)`: decides paths of [`RuleInfo::domains`] no explicit rule matches.
    Default(Action),
}

impl Operation {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::AllowOnly => "allow_only",
            Self::Deny => "deny",
            Self::Forbid => "forbid",
            Self::DenyTransitive => "deny_transitive",
            Self::Acyclic => "acyclic",
            Self::Default(_) => "default",
        }
    }

    /// The default this rule sets in its domains, if any.
    pub fn default_action(self) -> Option<Action> {
        match self {
            Self::AllowOnly => Some(Action::Deny),
            Self::Default(action) => Some(action),
            _ => None,
        }
    }
}

impl Direction {
    /// Spelling used in declarations, such as `incoming(trait)`.
    pub fn keyword(self) -> String {
        match self {
            Self::Outgoing => "outgoing".into(),
            Self::Incoming => "incoming".into(),
            Self::Classified(kind) => format!("incoming({})", kind.keyword()),
        }
    }
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Trait,
        Kind::Impl,
        Kind::Function,
        Kind::Struct,
        Kind::Enum,
    ];

    /// Parse the keyword accepted by `incoming(...)`.
    pub fn parse(keyword: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.keyword() == keyword)
    }
}

/// One rule target after `self` and `super` are resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub path: String,
    pub exact: bool,
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.exact {
            write!(f, "exact({})", self.path)
        } else {
            f.write_str(&self.path)
        }
    }
}

/// One plain or `for(...)` section of an `architecture!` invocation.
#[derive(Clone, Debug)]
pub struct Block {
    /// Module containing the macro invocation.
    pub module: String,
    pub site: String,
    /// The relative glob of `for(...)`, if any.
    pub selector: Option<String>,
    /// Modules the section applies to, in the active configuration.
    pub selected: Vec<String>,
}

/// A rule as applied to one owner module. A `for` section yields one per selected module.
#[derive(Clone, Debug)]
pub struct RuleInfo {
    pub id: usize,
    /// Index into [`Analysis::blocks`].
    pub block: usize,
    pub owner: String,
    pub operation: Operation,
    /// Empty for `acyclic()`.
    pub directions: Vec<Direction>,
    /// Empty for `default(...)`.
    pub targets: Vec<Target>,
    /// Domains whose default this rule sets, with [`Operation::default_action`]: those of
    /// `default(...)` and those `allow_only` denies by default. Empty for other rules.
    pub domains: Vec<Domain>,
    /// References whose direct check this rule decided, allowed or denied.
    pub decisions: usize,
    /// Rejected references and reported graph paths.
    pub violations: usize,
    /// Whether a checked reference matched a target or this rule decided one, even when
    /// another rule decided first. False for every rule when the declarations are invalid.
    pub matched: bool,
}

impl RuleInfo {
    /// The parenthesized arguments as declared, such as `crate::a, ::std` or
    /// `local, deny`. A default covering every domain of its direction is `deny`.
    pub fn arguments(&self) -> String {
        match self.operation {
            Operation::Default(action) if self.domains.len() == 2 => action.keyword().into(),
            Operation::Default(action) => {
                format!("{}, {}", self.domains[0].keyword(), action.keyword())
            }
            _ => self
                .targets
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        }
    }
}

/// The result of one direction's check. The rule ids index [`Analysis::rules`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Unconstrained,
    Allowed(usize),
    Denied(usize),
}

#[derive(Clone, Debug)]
pub struct Check {
    pub direction: Direction,
    pub verdict: Verdict,
}

/// One observed reference from a module to a definition or an external path.
#[derive(Clone, Debug)]
pub struct Reference {
    pub source: String,
    /// Defining module, or None for an external path.
    pub target: Option<String>,
    pub item: String,
    pub location: String,
    pub kind: Option<Kind>,
    /// The type in `Type::member`, checked only by `incoming(kind)`.
    pub qualifier: bool,
    /// Empty when the declarations are invalid.
    pub checks: Vec<Check>,
}

impl Reference {
    pub fn violates(&self) -> bool {
        self.checks
            .iter()
            .any(|c| matches!(c.verdict, Verdict::Denied(_)))
    }
}

/// A reported acyclic() or deny_transitive path, with one location per step.
#[derive(Clone, Debug)]
pub struct PathViolation {
    pub rule: usize,
    pub path: Vec<String>,
    pub locations: Vec<String>,
    pub message: String,
}

type Definition = (String, String, Option<Kind>);

/// Structured results shared by `check` and visualization tools.
pub struct Analysis {
    pub modules: Vec<String>,
    pub blocks: Vec<Block>,
    pub rules: Vec<RuleInfo>,
    pub references: Vec<Reference>,
    pub paths: Vec<PathViolation>,
    /// The same strings as [`analyze_with_warnings`].
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// Whether every declaration parsed and compiled without conflicts.
    pub valid: bool,
    definitions: Vec<Definition>,
    policies: Policies,
}

/// Analyze one crate and keep rules, references and decisions.
pub fn inspect(root: &Path, cfg: &CfgOptions) -> Analysis {
    let (db, paths) = db::load(root, cfg);
    let sem = Semantics::new(&db);
    let mut policies = Policies::default();
    let mut blocks = vec![];
    let mut rules = vec![];
    let mut edges = vec![];
    let mut qualifiers = vec![];
    let mut errors = vec![];
    let mut declared = false;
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
                && is_architecture(&call, &imports)
            {
                declared = true;
                let (Some(tokens), Some(scope)) = (call.token_tree(), sem.scope(&node)) else {
                    continue;
                };
                let body = tokens.to_string();
                match syn::parse_str::<policy::Declaration>(&body[1..body.len() - 1]) {
                    Ok(declaration) => {
                        let owner = name(&db, scope.module());
                        for (selector, block) in declaration.0 {
                            let index = blocks.len();
                            blocks.push(Block {
                                module: owner.clone(),
                                site: location(&node),
                                selector: selector.clone(),
                                selected: vec![],
                            });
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
                                    Ok(()) => {
                                        register(&mut policy, index, candidate, &mut rules);
                                        blocks[index].selected.push(candidate.clone());
                                        policies
                                            .entry(candidate.clone())
                                            .or_default()
                                            .push((policy, location(&node)))
                                    }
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
                        // Importing the declaration macro to rename it is not a dependency.
                        if path.starts_with("::") && path != "::import_guard::architecture" {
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
    // Macro tokens and serde strings lack HIR path nodes. Only classify a reconstructed
    // path when it matches a known definition, never by guessing from capitalization.
    let definitions = definitions(&db, &modules);
    let kinds: HashMap<_, _> = definitions
        .iter()
        .filter_map(|(_, item, kind)| Some((item.as_str(), (*kind)?)))
        .collect();
    for edge in &mut edges {
        if edge.kind.is_none() && !edge.target.is_empty() {
            edge.kind = kinds.get(edge.item.as_str()).copied();
        }
    }
    let mut analysis = Analysis {
        modules: names,
        blocks,
        rules,
        references: vec![],
        paths: vec![],
        errors: vec![],
        warnings: vec![],
        valid: false,
        definitions,
        policies: Policies::default(),
    };
    let unchecked = |edge: &Edge, qualifier| Reference {
        source: edge.source.clone(),
        target: (!edge.target.is_empty()).then(|| edge.target.clone()),
        item: edge.item.clone(),
        location: edge.loc.clone(),
        kind: edge.kind,
        qualifier,
        checks: vec![],
    };
    let layers = compile(&policies, &mut errors);
    check_forbidden(&layers, &analysis.definitions, &mut errors);
    // Invalid declarations have no reliable edge decisions or usage counts.
    if !errors.is_empty() {
        errors.sort();
        errors.dedup();
        drop(layers);
        analysis.references = edges
            .iter()
            .map(|e| unchecked(e, false))
            .chain(qualifiers.iter().map(|e| unchecked(e, true)))
            .collect();
        analysis.errors = errors;
        analysis.policies = policies;
        return analysis;
    }
    graph::check(&policies, &edges, &mut analysis.paths);
    errors.extend(analysis.paths.iter().map(|p| p.message.clone()));
    let mut references = vec![];
    for (edge, qualifier) in edges
        .iter()
        .map(|e| (e, false))
        .chain(qualifiers.iter().map(|e| (e, true)))
    {
        let Edge {
            source,
            target,
            item,
            loc,
            kind,
        } = edge;
        let mut reference = unchecked(edge, qualifier);
        let mut checks = vec![];
        if !qualifier {
            checks.push((
                Direction::Outgoing,
                verdict(&layers, source, Direction::Outgoing, target, item),
            ));
            if !target.is_empty() {
                checks.push((
                    Direction::Incoming,
                    verdict(&layers, target, Direction::Incoming, source, source),
                ));
            }
        }
        if let Some(kind) = kind {
            let dir = Direction::Classified(*kind);
            checks.push((dir, verdict(&layers, target, dir, source, source)));
        }
        for (dir, result) in checks {
            if let Some(Err(Hit { site, rule })) = result {
                let rule = match analysis.rules[rule].operation {
                    Operation::Forbid => format!("{} forbid", dir.keyword()),
                    _ => dir.keyword(),
                };
                errors.push(format!(
                    "{loc}: {source} -> {item} violates {rule} at {site}"
                ));
            }
            reference.checks.push(Check {
                direction: dir,
                verdict: match result {
                    None => Verdict::Unconstrained,
                    Some(Ok(hit)) => Verdict::Allowed(hit.rule),
                    Some(Err(hit)) => Verdict::Denied(hit.rule),
                },
            });
        }
        references.push(reference);
    }
    drop(layers);
    errors.sort();
    errors.dedup();
    let mut warnings = vec![];
    for (owner, blocks) in &policies {
        for (block, site) in blocks {
            for rule in &block.rules {
                if let Some(paths) = rule.unused_allow() {
                    warnings.push(format!(
                        "unused_allow: {site}: unused allow({paths}) in {owner}"
                    ));
                }
            }
        }
    }
    if !declared {
        warnings.push(format!(
            "no_declarations: {}: no active architecture! invocation in the crate",
            root.display()
        ));
    }
    for reference in &references {
        for check in &reference.checks {
            match check.verdict {
                Verdict::Allowed(id) => analysis.rules[id].decisions += 1,
                Verdict::Denied(id) => {
                    analysis.rules[id].decisions += 1;
                    analysis.rules[id].violations += 1;
                }
                Verdict::Unconstrained => {}
            }
        }
    }
    for path in &analysis.paths {
        analysis.rules[path.rule].violations += 1;
    }
    for rule in policies
        .values()
        .flatten()
        .flat_map(|(p, _)| p.rules.iter().chain(&p.transitive))
    {
        let info = &mut analysis.rules[rule.id];
        info.matched = rule.matched() || info.decisions > 0 || info.violations > 0;
    }
    analysis.references = references;
    analysis.errors = errors;
    warnings.extend(lint::warnings(&analysis));
    warnings.sort();
    warnings.dedup();
    analysis.warnings = warnings;
    analysis.valid = true;
    analysis.policies = policies;
    analysis
}

// Give every rule instance an id and a public description.
fn register(policy: &mut Policy, block: usize, owner: &str, rules: &mut Vec<RuleInfo>) {
    let mut push = |operation, rule: Option<&policy::Rule>| {
        let (directions, targets, domains) = rule.map_or_else(Default::default, |r| {
            (r.directions.clone(), r.targets.clone(), r.domains.clone())
        });
        rules.push(RuleInfo {
            id: rules.len(),
            block,
            owner: owner.to_owned(),
            operation,
            directions,
            targets: targets
                .into_iter()
                .map(|(path, exact)| Target { path, exact })
                .collect(),
            domains,
            decisions: 0,
            violations: 0,
            matched: false,
        });
        rules.len() - 1
    };
    for rule in &mut policy.rules {
        let operation = match rule.operation {
            policy::Operation::Allow => Operation::Allow,
            policy::Operation::Only => Operation::AllowOnly,
            policy::Operation::Deny => Operation::Deny,
            policy::Operation::Forbid => Operation::Forbid,
            policy::Operation::Default(action) => Operation::Default(action),
        };
        rule.id = push(operation, Some(&*rule));
    }
    for rule in &mut policy.transitive {
        rule.id = push(Operation::DenyTransitive, Some(&*rule));
    }
    if policy.acyclic {
        policy.id = push(Operation::Acyclic, None);
    }
}

type Policies = HashMap<String, Vec<(Policy, String)>>;
type Layers<'a> = HashMap<(&'a str, Direction), policy::Layer<'a>>;

// Compile once per module and direction, including scopes with no actual references.
fn compile<'a>(policies: &'a Policies, errors: &mut Vec<String>) -> Layers<'a> {
    let mut layers = HashMap::new();
    for (owner, blocks) in policies {
        let directions = blocks
            .iter()
            .flat_map(|(block, _)| &block.rules)
            .flat_map(|rule| rule.directions.iter().copied())
            .collect::<std::collections::HashSet<_>>();
        for dir in directions {
            let layer = policy::Layer::compile(owner, dir, blocks, errors);
            layers.insert((owner.as_str(), dir), layer);
        }
    }
    layers
}

fn check_forbidden(layers: &Layers, definitions: &[Definition], errors: &mut Vec<String>) {
    for (&(owner, dir), layer) in layers {
        let mut at = owner;
        loop {
            if let Some(ancestor) = layers.get(&(at, dir)) {
                layer.check_forbidden(owner, dir, (at, ancestor), definitions, errors);
            }
            let Some((parent, _)) = at.rsplit_once("::") else {
                break;
            };
            at = parent;
        }
    }
}

// A forbid of the owner or an ancestor wins. Otherwise walk from the owner to the crate
// root and take the first layer with a decision. A layer never applies inside its subtree.
fn verdict<'a>(
    layers: &Layers<'a>,
    owner: &str,
    dir: Direction,
    module: &str,
    item: &str,
) -> Option<Result<Hit<'a>, Hit<'a>>> {
    let (mut forbidden, mut decided) = (None, None);
    let mut at = owner;
    while !policy::within(module, at) {
        if let Some(layer) = layers.get(&(at, dir)) {
            // Keep matching forbids above the nearest one, so each is recorded as matched.
            if let Some(hit) = layer.forbid(module, item) {
                forbidden.get_or_insert(hit);
            }
            if decided.is_none() {
                decided = layer.decide(module, item);
            }
        }
        let Some((parent, _)) = at.rsplit_once("::") else {
            break;
        };
        at = parent;
    }
    forbidden.map(Err).or(decided)
}

fn definition(db: &RootDatabase, def: ModuleDef) -> Option<Definition> {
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

// Every named definition except modules, as (module, item path, kind).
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
