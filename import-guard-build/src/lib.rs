mod config;
mod declare;
mod diagnostic;
mod embedded;
mod evaluate;
mod explain;
mod external;
mod extract;
mod report;
pub use config::cargo_cfg;
pub use diagnostic::{Code, Diagnostic, Level, Location, Note, display_lines};
pub use ra_ap_cfg::CfgOptions;
mod db;
mod diff;
mod effective;
mod graph;
mod lint;
mod model;
mod path;
mod policy;
mod prelude;
mod specificity;
pub use diff::{Cause, Change, Diff, DiffError, Reshaped, Strength, Subject, diff};
pub use effective::{EffectivePair, Facet, OTHER_CRATES, Status};
pub use explain::{CheckTrace, Effect, Explanation, LayerTrace, Outcome, Query, RuleTrace, Skip};
pub use model::{Action, Direction, Domain, Kind, Match, Operation, Scope, Side, Target, Usage};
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
    if strict {
        errors.extend(warnings)
    } else {
        // Cargo reads one warning per line, so a reason or a path step is a line of its
        // own.
        for line in display_lines(&warnings)
            .iter()
            .flat_map(|text| text.lines())
        {
            println!("cargo:warning={line}");
        }
    }
    if !errors.is_empty() {
        panic!(
            "architecture violations:\n{}",
            display_lines(&errors).join("\n")
        )
    }
}

/// Analyze one crate with explicit feature and target options, without Cargo output.
/// Returns the violations and declaration errors, ordered by file, line, column and
/// message. Each prints as one entry of `check`'s report with `Display`.
pub fn analyze(root: &Path, cfg: &CfgOptions) -> Vec<Diagnostic> {
    analyze_with_warnings(root, cfg).0
}

/// Return errors and non-fatal warnings separately, each ordered like [`analyze`]. A
/// warning has [`Level::Warning`] and a [`Code::Lint`] with its lint name, such as
/// `unused_allow` or `unknown_target`, and is located at the rule it is about.
pub fn analyze_with_warnings(root: &Path, cfg: &CfgOptions) -> (Vec<Diagnostic>, Vec<Diagnostic>) {
    let analysis = inspect(root, cfg);
    (analysis.errors, analysis.warnings)
}

/// One plain or `for(...)` section of an `architecture!` invocation.
#[derive(Clone, Debug)]
pub struct Block {
    /// Module containing the macro invocation.
    pub module: String,
    /// `file:line` of the macro path of the invocation.
    pub site: String,
    /// The `for` keyword, or the first token of a plain section.
    pub location: Location,
    /// The relative glob of `for(...)`, if any, as written but without white space or
    /// trailing commas, such as `{a,b}::**`. For display.
    pub selector: Option<String>,
    /// The globs the `{...}` groups of the selector expand to, such as `a::**` and
    /// `b::**`, each distinct one once. The section applies to the modules any of them
    /// matches. Empty for a plain section.
    pub selectors: Vec<String>,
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
    /// The operation name in the declaration, such as `deny`, `default` or `acyclic`.
    /// The instances a `for` section yields share it.
    pub location: Location,
    /// Empty for `acyclic()`.
    pub directions: Vec<Direction>,
    /// Empty for `default(...)`.
    pub targets: Vec<Target>,
    /// Domains whose default this rule sets, with [`Operation::default_action`]: those of
    /// `default(...)` and those `allow_only` denies by default. Empty for other rules.
    pub domains: Vec<Domain>,
    /// The N of `acyclic(depth = N)`: the levels below the owner whose modules are checked
    /// one by one, while every deeper module counts as its ancestor at that level. None
    /// for `acyclic()` and for every other operation.
    pub depth: Option<usize>,
    /// The text of `reason = "..."`, if the rule has one. It is no part of
    /// [`RuleInfo::arguments`] or [`RuleInfo::declaration`] and decides nothing.
    pub reason: Option<String>,
    /// References whose direct check this rule decided, allowed or denied.
    pub decisions: usize,
    /// Rejected references and reported graph paths.
    pub violations: usize,
    /// Whether a checked reference matched a target or this rule decided one, even when
    /// another rule decided first. False for every rule when the declarations are invalid.
    pub matched: bool,
    /// For an `expect(...)`: the checks (one direction of one reference) it was needed
    /// for, that is, where it matched, the check passed, and the same check with every
    /// `expect` removed is denied. An expect with none is reported as
    /// `unfulfilled_expect`. Always 0 for other operations and when the declarations
    /// are invalid.
    pub excused: usize,
}

impl RuleInfo {
    /// The parenthesized arguments as declared, such as `crate::a, ::std` or
    /// `local, deny`, without the reason. A default covering every domain of its
    /// direction is `deny`.
    pub fn arguments(&self) -> String {
        match self.depth {
            Some(depth) => format!("depth = {depth}"),
            None => model::arguments(self.operation, &self.domains, &self.targets),
        }
    }

    /// The rule as declared, with its directions but without a `for(...)` selector or a
    /// reason, such as `incoming(struct, enum) allow(crate::a)`, `acyclic()` or
    /// `acyclic(depth = 1)`.
    pub fn declaration(&self) -> String {
        match self.depth {
            Some(_) => format!("{}({})", self.operation.keyword(), self.arguments()),
            None => model::declaration(
                &self.directions,
                self.operation,
                &self.domains,
                &self.targets,
            ),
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
    /// From the first token of the referring syntax to its end.
    pub location: Location,
    pub kind: Option<Kind>,
    /// How the reference uses a local definition, if in one of the ways rules can name.
    /// None for external paths, qualifiers and paths read from macro tokens.
    pub usage: Option<Usage>,
    /// The modules the path names as written: every prefix of the path, the whole path
    /// included, that resolves to a module, outermost first and each once. `crate`,
    /// `self`, `super` and an alias count as the module they resolve to, and a path in
    /// a `use` group continues the paths around it. For a qualifier, those of the path
    /// up to the type. Empty for a name a `use` brought in (`User`, `User::new`), and
    /// always for a method call, a path read from macro tokens or an attribute and an
    /// external path. `incoming(deep)` reads it.
    pub named: Vec<String>,
    /// The type in `Type::member`, checked only by `outgoing(kind)`, `incoming(kind)`,
    /// `incoming(item = ...)` and, where the member is defined outside the owner's
    /// subtree or unknown, `incoming(deep)`: the reference of a member defined inside
    /// is checked with the same path instead. Also recorded when the member does not
    /// resolve, as the method of an external trait in `User::default()`.
    pub qualifier: bool,
    /// One per direction that applies, in the order outgoing, incoming, outgoing(kind),
    /// incoming(kind), outgoing(usage), incoming(usage), then one `incoming(item = ...)`
    /// for each range that names the item, sorted by spelling, then `incoming(deep)`
    /// when a layer of it applies to the reference: when the defining module or an
    /// ancestor of it, outside which the using module lies, declares `incoming(deep)`
    /// and has a proper descendant among [`Reference::named`]. Empty when the
    /// declarations are invalid.
    pub checks: Vec<Check>,
}

impl Reference {
    pub fn violates(&self) -> bool {
        self.checks
            .iter()
            .any(|c| matches!(c.verdict, Verdict::Denied(_)))
    }
}

/// A reported acyclic() or deny_transitive path, with one location per step. Its message
/// is the [`Diagnostic`] of [`Analysis::errors`] with the same rule and steps.
#[derive(Clone, Debug)]
pub struct PathViolation {
    pub rule: usize,
    /// The vertices of the path: modules, except that under `acyclic(depth = N)` a
    /// module deeper than N levels below the owner is its ancestor at level N.
    pub path: Vec<String>,
    /// For each step, the reference that makes it.
    pub locations: Vec<Location>,
    /// For each step, the modules the reference of [`PathViolation::locations`] leads
    /// from and to. They are the two vertices of the step, except under
    /// `acyclic(depth = N)`, where they are modules inside those vertices.
    pub steps: Vec<(String, String)>,
    /// The definition in the last module that the deny_transitive rule matched. The
    /// diagnostic ends its path with it. None for acyclic().
    pub item: Option<String>,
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
    /// The usage a reference to the definition can have: `implement` for a trait itself,
    /// `construct` for a struct, a union and an enum variant. None for everything else,
    /// such as an enum (only its variants make values) or a trait's method.
    pub usage: Option<Usage>,
}

/// Structured results shared by `check` and visualization tools.
pub struct Analysis {
    pub modules: Vec<String>,
    pub blocks: Vec<Block>,
    pub rules: Vec<RuleInfo>,
    pub references: Vec<Reference>,
    pub paths: Vec<PathViolation>,
    /// The same diagnostics as [`analyze_with_warnings`].
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
    /// Whether every declaration parsed and compiled without conflicts.
    pub valid: bool,
    definitions: Vec<Definition>,
    /// [`extract::Extraction::referenced`], for the target comparisons of the lints.
    referenced: Vec<(String, String)>,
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
        specificity::Universe {
            modules: &extraction.modules,
            definitions: &extraction.definitions,
            referenced: &extraction.referenced,
        },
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

/// The resolved sections by owner module.
type Policies = HashMap<String, Vec<Policy>>;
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
