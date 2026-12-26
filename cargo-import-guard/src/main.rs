//! `cargo import-guard graph`: render import-guard rules, references and decisions.
//! `cargo import-guard check`: check them during `cargo check`, as the rustc wrapper.
//! `cargo import-guard explain`: show how one reference would be judged.
//! `cargo import-guard diff`: report where a change loosened the constraints.
mod cargo;
mod cfg;
mod check;
mod diagnostic;
mod diff;
mod explain;
mod invocation;
mod json;
mod model;
mod presentation;
mod render;
mod views;
mod wrapper;

use import_guard_build::{Kind, Scope, Usage};
use std::{io::Write, path::PathBuf, process::ExitCode};

const HELP: &str = "\
cargo import-guard check [OPTIONS] [--] [CARGO CHECK ARGS...]
cargo import-guard graph [OPTIONS]
cargo import-guard explain --from <MODULE> --to <PATH> [OPTIONS]
cargo import-guard diff (--base <REV> | --base-dir <PATH>) [OPTIONS]

`check` runs `cargo check` and fails it on import-guard violations; see
`cargo import-guard check --help`.

`explain` shows how a reference from one module to a path would be judged, layer by
layer; see `cargo import-guard explain --help`.

`diff` reports where the constraints got weaker between a base source tree and the
working tree; see `cargo import-guard diff --help`.

Visualize import-guard rules and references. Arrows point from the user to the definer.

Views and output:
  --view <rules|dependencies|effective>  What to draw (default: rules)
  --format <mermaid|dot|json>            Output format (default: mermaid)
  -o, --output <FILE>                    Write to a file instead of stdout

Filters:
  Filters apply to the original paths before --depth collapses modules.
  --depth <N>                 Collapse modules below N segments from crate
  --focus <PATH>              Keep edges touching PATH or its descendants (e.g. crate::domain)
  --kind <CLASS>              Classification of references: a kind of definition (trait,
                              inherent, fn, struct, enum, union, type, const, static or
                              macro), a kind of usage (implement or construct) or deep
                              (the references an incoming(deep) checked); repeatable or
                              comma separated
  --deny-only                 Only denying rules, denied/mixed pairs or violating references
  --violations                Only rules, pairs and references with actual violations,
                              counted after --kind; dependencies keeps each violating
                              pair's total reference count
  --local-only                Drop external paths (their grouping is a heuristic estimate)
  --include-unconstrained     effective: also draw pairs no rule constrains and nobody uses

Cargo target:
  --manifest-path <PATH>      Path to Cargo.toml
  -p, --package <NAME>        Package to analyze
  --lib                       Analyze the library target
  --bin <NAME>                Analyze a binary target
  --features <FEATURES>       Space or comma separated features to activate
  --all-features              Activate all features
  --no-default-features       Do not activate the default feature
  --target <TRIPLE>           Evaluate cfg for this target triple
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Rules,
    Dependencies,
    Effective,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Mermaid,
    Dot,
    Json,
}

/// Filters and presentation options shared by every view.
#[derive(Clone, Debug, Default)]
pub struct Filters {
    pub depth: Option<usize>,
    pub focus: Option<String>,
    /// The kinds of definition given to --kind.
    pub kinds: Vec<Kind>,
    /// The kinds of usage given to --kind.
    pub usages: Vec<Usage>,
    /// Whether --kind names `deep`.
    pub deep: bool,
    pub deny_only: bool,
    pub violations: bool,
    pub local_only: bool,
    pub include_unconstrained: bool,
}

struct Options {
    view: View,
    format: Format,
    output: Option<PathBuf>,
    filters: Filters,
    target: cargo::Selection,
}

fn value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("{flag} requires a value"))
}

fn parse(args: Vec<String>) -> Result<Options, String> {
    let mut options = Options {
        view: View::Rules,
        format: Format::Mermaid,
        output: None,
        filters: Filters::default(),
        target: cargo::Selection::default(),
    };
    let mut args = args.into_iter().peekable();
    // `cargo import-guard graph` passes "import-guard" as the first argument.
    if args.peek().map(String::as_str) == Some("import-guard") {
        args.next();
    }
    match args.next().as_deref() {
        Some("graph") => {}
        Some("-h" | "--help") | None => return Err(HELP.to_owned()),
        Some(other) => return Err(format!("unknown command {other}\n\n{HELP}")),
    }
    while let Some(arg) = args.next() {
        // Accept --flag=value as well as --flag value.
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_owned(), Some(v.to_owned())),
            _ => (arg.clone(), None),
        };
        let mut take = || match inline.clone() {
            Some(v) => Ok(v),
            None => value(&mut args, &flag),
        };
        match flag.as_str() {
            "-h" | "--help" => return Err(HELP.to_owned()),
            "--view" => {
                options.view = match take()?.as_str() {
                    "rules" => View::Rules,
                    "dependencies" | "deps" => View::Dependencies,
                    "effective" => View::Effective,
                    other => return Err(format!("unknown view {other}")),
                }
            }
            "--format" => {
                options.format = match take()?.as_str() {
                    "mermaid" => Format::Mermaid,
                    "dot" => Format::Dot,
                    "json" => Format::Json,
                    other => return Err(format!("unknown format {other}")),
                }
            }
            "-o" | "--output" => options.output = Some(take()?.into()),
            "--depth" => {
                let depth = take()?;
                options.filters.depth = Some(
                    depth
                        .parse()
                        .map_err(|_| format!("invalid depth {depth}"))?,
                )
            }
            "--focus" => {
                let focus = take()?;
                if focus != "crate" && !focus.starts_with("crate::") && !focus.starts_with("::") {
                    return Err(format!("focus must start with crate or ::, got {focus}"));
                }
                options.filters.focus = Some(focus)
            }
            "--kind" => {
                for name in take()?.split(',').filter(|s| !s.is_empty()) {
                    let filters = &mut options.filters;
                    match Scope::parse(name.trim()) {
                        Some(Scope::Kind(kind)) if !filters.kinds.contains(&kind) => {
                            filters.kinds.push(kind)
                        }
                        Some(Scope::Usage(usage)) if !filters.usages.contains(&usage) => {
                            filters.usages.push(usage)
                        }
                        Some(Scope::Deep) => filters.deep = true,
                        // Named again.
                        Some(Scope::Kind(_) | Scope::Usage(_)) => {}
                        // No keyword parses to a range or to no scope.
                        Some(Scope::Item(_) | Scope::All) | None => {
                            return Err(format!(
                                "unknown classification {name}: expected {}",
                                Scope::expected()
                            ));
                        }
                    }
                }
            }
            "--deny-only" => options.filters.deny_only = true,
            "--violations" => options.filters.violations = true,
            "--local-only" => options.filters.local_only = true,
            "--include-unconstrained" => options.filters.include_unconstrained = true,
            other if options.target.option(other, &mut take)? => {}
            other => return Err(format!("unknown option {other}\n\n{HELP}")),
        }
    }
    options.target.validate()?;
    Ok(options)
}

fn run(options: Options) -> Result<(), String> {
    let crate_target = cargo::resolve(&options.target)?;
    eprintln!(
        "import-guard: {} {} ({})",
        crate_target.package,
        crate_target.name,
        crate_target.root.display()
    );
    if crate_target.extern_source == cargo::ExternSource::Declared {
        eprintln!(
            "import-guard: the dependency graph cannot be resolved offline from Cargo.lock; \
             extern crate names come from the declared dependencies"
        );
    }
    let analysis = import_guard_build::inspect_with(
        &crate_target.root,
        &crate_target.cfg,
        &import_guard_build::Options {
            externs: Some(crate_target.externs),
            ..Default::default()
        },
    );
    if !analysis.valid {
        eprintln!("import-guard: declarations are invalid; decisions are unavailable");
    }
    for error in import_guard_build::display_lines(&analysis.errors) {
        eprintln!("error: {}", error.replace('\n', "\n       "));
    }
    for warning in import_guard_build::display_lines(&analysis.warnings) {
        eprintln!("warning: {warning}");
    }
    let model = match options.view {
        View::Rules => views::rules(&analysis, &options.filters),
        View::Dependencies => views::dependencies(&analysis, &options.filters),
        View::Effective => views::effective(&analysis, &options.filters),
    };
    let graph = presentation::graph(&analysis, model);
    let text = match options.format {
        Format::Mermaid => render::mermaid(&graph),
        Format::Dot => render::dot(&graph),
        Format::Json => json::document(&graph, &analysis, options.view),
    };
    match options.output {
        Some(path) => std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display())),
        None => std::io::stdout()
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string()),
    }
}

enum Subcommand {
    Graph(Box<Options>),
    Check(check::Options),
    Explain(Box<explain::Options>),
    Diff(Box<diff::Options>),
}

fn subcommand(args: Vec<String>) -> Result<Subcommand, String> {
    let skip = usize::from(args.first().map(String::as_str) == Some("import-guard"));
    if args.get(skip).map(String::as_str) == Some("check") {
        return check::parse(args.into_iter().skip(skip + 1)).map(Subcommand::Check);
    }
    if args.get(skip).map(String::as_str) == Some("explain") {
        return explain::parse(args.into_iter().skip(skip + 1))
            .map(|options| Subcommand::Explain(Box::new(options)));
    }
    if args.get(skip).map(String::as_str) == Some("diff") {
        return diff::parse(args.into_iter().skip(skip + 1))
            .map(|options| Subcommand::Diff(Box::new(options)));
    }
    parse(args).map(|options| Subcommand::Graph(Box::new(options)))
}

fn main() -> ExitCode {
    let raw: Vec<_> = std::env::args_os().collect();
    if wrapper::active(&raw) {
        return wrapper::main(raw);
    }
    let options = match subcommand(std::env::args().skip(1).collect()) {
        Ok(Subcommand::Check(options)) => return check::run(options),
        Ok(Subcommand::Explain(options)) => return explain::run(*options),
        Ok(Subcommand::Diff(options)) => return diff::run(*options),
        Ok(Subcommand::Graph(options)) => *options,
        Err(message)
            if message == check::HELP || message == explain::HELP || message == diff::HELP =>
        {
            print!("{message}");
            return ExitCode::SUCCESS;
        }
        Err(message) if message == HELP => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::from(2);
        }
    };
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(Into::into).collect()
    }

    #[test]
    fn parses_cargo_subcommand_form() {
        let o = parse(args(
            "import-guard graph --view=effective --format dot --kind trait,fn --kind fn --depth 2",
        ))
        .unwrap();
        assert_eq!(o.view, View::Effective);
        assert_eq!(o.format, Format::Dot);
        assert_eq!(o.filters.kinds, vec![Kind::Trait, Kind::Function]);
        assert_eq!(o.filters.depth, Some(2));
    }

    #[test]
    fn accepts_every_kind() {
        let o = parse(args("graph --kind inherent,macro")).unwrap();
        assert_eq!(o.filters.kinds, vec![Kind::Inherent, Kind::Macro]);
        let all = Kind::ALL.map(Kind::keyword).join(",");
        let o = parse(args(&format!("graph --kind {all}"))).unwrap();
        assert_eq!(o.filters.kinds, Kind::ALL);
        let error = parse(args("graph --kind impl")).err().unwrap();
        assert_eq!(
            error,
            "unknown classification impl: expected trait, inherent, fn, struct, enum, union, \
             type, const, static, macro, implement, construct or deep"
        );
    }

    #[test]
    fn kind_takes_deep() {
        let o = parse(args("graph --kind deep")).unwrap();
        assert!(o.filters.deep);
        assert!(o.filters.kinds.is_empty() && o.filters.usages.is_empty());
        let o = parse(args("graph --kind fn,deep --kind deep")).unwrap();
        assert!(o.filters.deep);
        assert_eq!(o.filters.kinds, vec![Kind::Function]);
        assert!(!parse(args("graph --kind fn")).unwrap().filters.deep);
        assert!(HELP.contains("or deep"));
    }

    #[test]
    fn kind_takes_usages_beside_kinds() {
        let o = parse(args("graph --kind construct,fn,implement --kind construct")).unwrap();
        assert_eq!(o.filters.kinds, vec![Kind::Function]);
        assert_eq!(o.filters.usages, vec![Usage::Construct, Usage::Implement]);
        let o = parse(args("graph --kind implement")).unwrap();
        assert!(o.filters.kinds.is_empty());
        assert_eq!(o.filters.usages, vec![Usage::Implement]);
        assert!(HELP.contains("a kind of usage (implement or construct)"));
        assert!(!o.filters.deep);
    }

    #[test]
    fn rejects_bad_arguments() {
        for line in [
            "graph --view html",
            "graph --kind impl",
            "graph --kind mod",
            "graph --focus domain",
            "graph --lib --bin x",
            "graph --from crate::a",
            "lint",
        ] {
            assert!(parse(args(line)).is_err(), "{line}");
        }
    }
}
