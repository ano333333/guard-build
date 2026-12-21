mod config;
mod declare;
mod embedded;
mod evaluate;
mod external;
mod extract;
mod report;
pub use config::cargo_cfg;
pub use ra_ap_cfg::CfgOptions;
mod db;
mod effective;
mod graph;
mod lint;
mod model;
mod path;
mod policy;
mod prelude;
mod specificity;
pub use effective::{EffectivePair, Facet, OTHER_CRATES, Status};
pub use model::{Action, Direction, Domain, Kind, Operation, Target};
use policy::Policy;
use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
};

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
        model::arguments(self.operation, &self.domains, &self.targets)
    }

    /// The rule as declared, with its directions but without a `for(...)` selector, such
    /// as `incoming(struct, enum) allow(crate::a)` or `acyclic()`.
    pub fn declaration(&self) -> String {
        model::declaration(
            &self.directions,
            self.operation,
            &self.domains,
            &self.targets,
        )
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

/// A named definition of the crate. Ordered by module, then item, then kind.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Definition {
    /// The module the definition belongs to, the trait's or type's for an associated
    /// item and the enum's for a variant.
    pub module: String,
    /// The full path, such as `crate::a::Type::method`. A module's own path for a module.
    pub item: String,
    /// None for modules and kinds that rules cannot name.
    pub kind: Option<Kind>,
}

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
    /// Kept for the deny_transitive rules of [`Analysis::effective`].
    policies: Policies,
    /// The layers `check` decided with, reused by [`Analysis::effective`].
    layers: Layers,
}

/// What a caller knows about the compilation beyond the crate root and its cfg, for
/// [`inspect_with`]. The default reproduces [`inspect`].
#[derive(Clone, Debug)]
pub struct Options {
    /// The crates the compilation links, as paths name them: the `--extern` names of the
    /// rustc invocation, renames applied. The sysroot crates (`std` unless `#![no_std]`,
    /// `core`, `alloc`, `proc_macro`, `test`) and the root's `extern crate` items are
    /// added. When given, an unresolved path is an external reference only if it is
    /// rooted at one of these crates, written absolute (`::name::...`), or a bare macro or
    /// attribute name (`::name`, as `#[macro_use]` provides). None keeps the guessing of
    /// [`inspect`], where any unresolved crate-qualified path is external.
    pub externs: Option<BTreeSet<String>>,
    /// Warn with `no_declarations` when the crate has no active `architecture!`.
    pub warn_undeclared: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            externs: None,
            warn_undeclared: true,
        }
    }
}

/// Analyze one crate and keep rules, references and decisions.
pub fn inspect(root: &Path, cfg: &CfgOptions) -> Analysis {
    inspect_with(root, cfg, &Options::default())
}

/// Like [`inspect`], with what the caller knows about the compilation.
pub fn inspect_with(root: &Path, cfg: &CfgOptions, options: &Options) -> Analysis {
    let extraction = extract::extract(root, cfg, options.externs.as_ref());
    let mut declared = declare::declare(
        &extraction.declarations,
        &extraction.modules,
        extraction.prelude,
    );
    let errors = std::mem::take(&mut declared.errors);
    let evaluation = evaluate::evaluate(
        &declared.policies,
        &declared.rules,
        &extraction.definitions,
        &extraction.edges,
        &extraction.qualifiers,
        errors,
    );
    report::report(
        root,
        extraction,
        declared,
        evaluation,
        options.warn_undeclared,
    )
}

type Policies = HashMap<String, Vec<(Policy, String)>>;
/// Compiled layers by owner module and direction.
type Layers = HashMap<String, HashMap<Direction, policy::Layer>>;

#[cfg(test)]
mod tests {
    #[test]
    fn analysis_is_send_and_sync() {
        fn shareable<T: Send + Sync>() {}
        shareable::<super::Analysis>();
    }
}
