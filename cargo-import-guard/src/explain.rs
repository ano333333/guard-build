//! `cargo import-guard explain`: show how a reference from one module to a path would
//! be judged. The library decides and traces ([`Analysis::explain`]); this module parses
//! the arguments and prints the [`Explanation`] as text or JSON.
use crate::cargo;
use import_guard_build::{
    Analysis, CheckTrace, Effect, Explanation, LayerTrace, Location, Operation, Outcome, Query,
    RuleInfo, RuleTrace, Scope, Skip, Verdict,
};
use serde_json::{Value, json};
use std::{io::Write, path::Path, process::ExitCode};

pub const HELP: &str = "\
cargo import-guard explain --from <MODULE> --to <PATH> [OPTIONS]

Show how a reference from one module to a path would be judged: every check that
applies to it and, for each, the rules of each module from the nearest upward. The
verdicts are those `check` gives the same reference written in the code. The exit
status is 0 whatever the decision, and 2 for bad arguments, an unknown --from and
invalid declarations.

Reference:
  --from <MODULE>             The using module, such as crate::widgets::editor
  --to <PATH>                 What it refers to: the path of a definition where it is
                              defined (crate::stores::Store), a module, or an external
                              path starting with :: (::std::fs::read). self and super are
                              read from the using module. A local path that names nothing
                              is judged by the path alone, with a note
  --as <CLASS>                Assume more about the reference: a kind of usage (implement
                              or construct) or deep (written through the defining module,
                              as incoming(deep) checks); repeatable or comma separated

Output:
  --format <text|json>        Output format (default: text)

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
pub enum Format {
    Text,
    Json,
}

#[derive(Debug)]
pub struct Options {
    pub query: Query,
    pub format: Format,
    pub target: cargo::Selection,
}

/// Parse the arguments after `explain`.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let (mut source, mut target) = (None, None);
    let mut options = Options {
        query: Query::default(),
        format: Format::Text,
        target: cargo::Selection::default(),
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        // Accept --flag=value as well as --flag value.
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_owned(), Some(v.to_owned())),
            _ => (arg.clone(), None),
        };
        let mut take = || match inline.clone() {
            Some(v) => Ok(v),
            None => args
                .next()
                .ok_or_else(|| format!("{flag} requires a value")),
        };
        let once = |slot: &mut Option<String>, value: String| match slot.replace(value) {
            Some(_) => Err(format!("{flag} is given twice")),
            None => Ok(()),
        };
        match flag.as_str() {
            "-h" | "--help" => return Err(HELP.to_owned()),
            "--from" => once(&mut source, take()?)?,
            "--to" => once(&mut target, take()?)?,
            "--as" => {
                let names = take()?;
                if names.split(',').all(|name| name.trim().is_empty()) {
                    return Err(
                        "--as requires a classification: implement, construct or deep".into(),
                    );
                }
                for name in names.split(',').filter(|s| !s.trim().is_empty()) {
                    match Scope::parse(name.trim()) {
                        Some(scope @ (Scope::Usage(_) | Scope::Deep)) => {
                            if !options.query.assume.contains(&scope) {
                                options.query.assume.push(scope)
                            }
                        }
                        // The kind is that of the definition --to names.
                        Some(Scope::Kind(_) | Scope::Item(_) | Scope::All) | None => {
                            return Err(format!(
                                "unknown classification {name} for --as: expected implement, \
                                 construct or deep"
                            ));
                        }
                    }
                }
            }
            "--format" => {
                options.format = match take()?.as_str() {
                    "text" => Format::Text,
                    "json" => Format::Json,
                    other => return Err(format!("unknown format {other}: expected text or json")),
                }
            }
            other if options.target.option(other, &mut take)? => {}
            other => return Err(format!("unknown option {other}\n\n{HELP}")),
        }
    }
    options.target.validate()?;
    options.query.source = source.ok_or("--from <MODULE> is required")?;
    options.query.target = target.ok_or("--to <PATH> is required")?;
    Ok(options)
}

pub fn run(options: Options) -> ExitCode {
    let crate_target = match cargo::resolve(&options.target) {
        Ok(target) => target,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };
    eprintln!(
        "import-guard: {} {} ({})",
        crate_target.package,
        crate_target.name,
        crate_target.root.display()
    );
    let analysis = import_guard_build::inspect_with(
        &crate_target.root,
        &crate_target.cfg,
        &import_guard_build::Options {
            externs: Some(crate_target.externs),
            ..Default::default()
        },
    );
    // Without valid declarations nothing was decided: say why, as `graph` does.
    if !analysis.valid {
        eprintln!("import-guard: declarations are invalid; decisions are unavailable");
        for error in import_guard_build::display_lines(&analysis.errors) {
            eprintln!("error: {}", error.replace('\n', "\n       "));
        }
        return ExitCode::from(2);
    }
    let explanation = match analysis.explain(&options.query) {
        Ok(explanation) => explanation,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::from(2);
        }
    };
    let cwd = std::env::current_dir().ok();
    let printer = Printer {
        analysis: &analysis,
        cwd: cwd.as_deref(),
    };
    let text = match options.format {
        Format::Text => printer.text(&explanation),
        Format::Json => {
            let mut text = serde_json::to_string_pretty(&printer.json(&explanation)).expect("json");
            text.push('\n');
            text
        }
    };
    match std::io::stdout().write_all(text.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn verdict_keyword(verdict: Verdict) -> &'static str {
    match Outcome::of(verdict) {
        Outcome::Unconstrained => "unconstrained",
        other => other.keyword(),
    }
}

/// `a`, `a and b` or `a, b and c`.
fn list(items: &[String]) -> String {
    match items.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => items.concat(),
    }
}

struct Printer<'a> {
    analysis: &'a Analysis,
    /// Paths below it are written relative to it.
    cwd: Option<&'a Path>,
}

impl Printer<'_> {
    fn rule(&self, id: usize) -> &RuleInfo {
        &self.analysis.rules[id]
    }

    /// The rule without its direction, which the check it stands under names:
    /// `allow_only(crate::a)`, `default(local, deny)`.
    fn call(&self, id: usize) -> String {
        let rule = self.rule(id);
        format!("{}({})", rule.operation.keyword(), rule.arguments())
    }

    fn file(&self, location: &Location) -> String {
        let prefix = self.cwd.map(|cwd| format!("{}/", cwd.display()));
        match prefix.and_then(|prefix| location.file.strip_prefix(&prefix).map(str::to_owned)) {
            Some(relative) => relative,
            None => location.file.clone(),
        }
    }

    /// `file:line` of the rule.
    fn place(&self, id: usize) -> String {
        let location = &self.rule(id).location;
        format!("{}:{}", self.file(location), location.line)
    }

    fn target(&self, explanation: &Explanation) -> String {
        let Explanation {
            item, module, kind, ..
        } = explanation;
        match (module, kind) {
            (None, _) => "external path".to_owned(),
            (Some(module), None) if module == item && !explanation.guessed => "module".to_owned(),
            (Some(module), None) => format!("defined in {module}"),
            (Some(module), Some(kind)) => format!("{}, defined in {module}", kind.keyword()),
        }
    }

    fn effect(&self, layer: &LayerTrace, trace: &RuleTrace, guessed: bool) -> String {
        // The rule another gave way to in this layer was the more specific one.
        let gave_way = |other: &RuleTrace| match other.effect {
            Effect::Lifted { by } => by == trace.rule,
            // A deny stands against an allow that is not narrower. For a path no
            // definition has, that need not make the deny the narrower one: targets
            // are compared over the definitions that exist.
            Effect::Overridden { by } => by == trace.rule && !guessed,
            _ => false,
        };
        let prevailed = layer.rules.iter().any(gave_way);
        let stands = (layer.rules.iter())
            .any(|other| matches!(other.effect, Effect::Overridden { by } if by == trace.rule));
        match trace.effect {
            Effect::Forbids => "matched, forbid cannot be overridden".to_owned(),
            Effect::Decided if prevailed => "matched, more specific".to_owned(),
            Effect::Decided if stands => "matched, not lifted by an allow".to_owned(),
            Effect::Decided => "matched, decides".to_owned(),
            Effect::MatchedOnly => "matched".to_owned(),
            Effect::Lifted { by } => format!("matched, lifted by {}", self.call(by)),
            Effect::Overridden { by } if self.rule(by).operation == Operation::Forbid => {
                format!(
                    "matched, overridden by {} of {}",
                    self.call(by),
                    self.rule(by).owner
                )
            }
            Effect::Overridden { by } => format!("matched, overridden by {}", self.call(by)),
            Effect::DefaultUsed => "no explicit rule decides, default used".to_owned(),
        }
    }

    fn layer(&self, check: &CheckTrace, layer: &LayerTrace, guessed: bool, out: &mut Vec<String>) {
        out.push(format!("  {}", layer.owner));
        match layer.skipped {
            Some(Skip::Subtree) => {
                out.push("    skipped: reference stays inside this module's subtree".to_owned());
                return;
            }
            Some(Skip::NotDeep) => {
                out.push("    skipped: not a deep reference for this module".to_owned());
                return;
            }
            None => {}
        }
        if layer.above {
            out.push("    decided below: only forbid is checked here".to_owned());
        }
        let rows: Vec<_> = (layer.rules.iter())
            .map(|trace| {
                (
                    self.call(trace.rule),
                    self.effect(layer, trace, guessed),
                    self.place(trace.rule),
                )
            })
            .collect();
        let width = |column: fn(&(String, String, String)) -> &String| {
            rows.iter()
                .map(|row| column(row).chars().count())
                .max()
                .unwrap_or(0)
        };
        let (calls, effects) = (width(|row| &row.0), width(|row| &row.1));
        for (call, effect, place) in &rows {
            out.push(format!("    {call:calls$}   {effect:effects$}   {place}"));
        }
        if rows.is_empty() {
            out.push(match (layer.declared, layer.above) {
                (false, _) => "    no rules".to_owned(),
                (true, false) => "    no matching rule".to_owned(),
                (true, true) => "    no matching forbid".to_owned(),
            });
        }
        let (rule, verb) = match layer.outcome {
            Some(Verdict::Allowed(rule)) => (rule, "allowed"),
            Some(Verdict::Denied(rule)) => (rule, "denied"),
            Some(Verdict::Unconstrained) | None => return,
        };
        let by_default = (layer.rules.iter())
            .any(|trace| trace.rule == rule && trace.effect == Effect::DefaultUsed);
        let how = if by_default {
            "by the default of"
        } else {
            "by"
        };
        // A forbid of another layer denies whatever this one decided.
        let overridden = match check.verdict {
            Verdict::Denied(forbid) if forbid != rule => format!(
                ", but {} of {} denies",
                self.call(forbid),
                self.rule(forbid).owner
            ),
            _ => String::new(),
        };
        out.push(format!(
            "    => {verb} {how} {} at {}{overridden}",
            self.call(rule),
            self.place(rule)
        ));
        let reason = layer
            .explained_by
            .and_then(|id| self.rule(id).reason.as_deref());
        if let Some(reason) = reason {
            out.push(format!(
                "       reason: {}",
                reason.replace('\n', "\n               ")
            ));
        }
    }

    fn expects(&self, check: &CheckTrace, out: &mut Vec<String>) {
        let Some(without) = check.without_expects else {
            return;
        };
        let expects: Vec<_> = (check.expects.iter())
            .map(|&id| format!("{} at {}", self.call(id), self.place(id)))
            .collect();
        let expects = list(&expects);
        out.push(match without {
            Verdict::Denied(rule) => format!(
                "  expect: {expects} is needed here (fulfilled): without expect this check is \
                 DENY, by {} at {}",
                self.call(rule),
                self.place(rule)
            ),
            other => format!(
                "  expect: {expects} is not needed here (unfulfilled): without expect this \
                 check is {}",
                verdict_keyword(other)
            ),
        });
    }

    fn text(&self, explanation: &Explanation) -> String {
        let mut out = vec![
            format!("Decision: {}", explanation.decision.keyword()),
            String::new(),
            format!("Source: {}", explanation.source),
            format!(
                "Target: {} ({})",
                explanation.item,
                self.target(explanation)
            ),
        ];
        let mut assumed: Vec<_> = (explanation.usages.iter())
            .map(|usage| usage.keyword().to_owned())
            .collect();
        if explanation.deep {
            let through = explanation.module.as_deref().unwrap_or_default();
            assumed.push(format!("deep (written through {through})"));
        }
        if !assumed.is_empty() {
            out.push(format!("Assumed: {}", assumed.join(", ")));
        }
        if explanation.guessed {
            out.push(format!(
                "Note: no definition found for {}; judged by the path alone",
                explanation.item
            ));
            out.push(
                "      (a re-exported name is checked as the definition it names: give that \
                 definition's own path)"
                    .to_owned(),
            );
        }
        if let Some(qualifier) = &explanation.qualifier {
            out.push(format!(
                "Note: a path written as {} also names {qualifier}, which check judges as a \
                 reference of its own; see explain --to {qualifier}",
                explanation.item
            ));
        }
        if !explanation.also.is_empty() {
            let mut others: Vec<String> = (explanation.also.iter())
                .map(|kind| match kind {
                    Some(kind) => format!("a definition of kind {}", kind.keyword()),
                    None => "a module".to_owned(),
                })
                .collect();
            others.dedup();
            out.push(format!(
                "Note: {} is also the path of {}, not explained here",
                explanation.item,
                list(&others)
            ));
        }
        if explanation.same_module {
            out.push(String::new());
            out.push("References inside one module are not checked.".to_owned());
        }
        for check in &explanation.checks {
            out.push(String::new());
            out.push(format!(
                "{}: {}",
                check.direction.keyword(),
                verdict_keyword(check.verdict)
            ));
            for layer in &check.layers {
                self.layer(check, layer, explanation.guessed, &mut out);
            }
            self.expects(check, &mut out);
        }
        if !explanation.transitive.is_empty() {
            out.push(String::new());
            out.push(
                "Apart from the direct decision, rules forbid reaching the target over any path \
                 of references:"
                    .to_owned(),
            );
            for &id in &explanation.transitive {
                let rule = self.rule(id);
                out.push(format!("  {}", rule.owner));
                out.push(format!("    {}   {}", self.call(id), self.place(id)));
                if let Some(reason) = &rule.reason {
                    out.push(format!(
                        "       reason: {}",
                        reason.replace('\n', "\n               ")
                    ));
                }
            }
        }
        let mut text = out.join("\n");
        text.push('\n');
        text
    }

    /// A rule by id, with what a reader needs to find it.
    fn rule_json(&self, id: usize) -> Value {
        let rule = self.rule(id);
        json!({
            "id": id,
            "owner": rule.owner,
            "declaration": rule.declaration(),
            "location": {
                "file": self.file(&rule.location),
                "line": rule.location.line,
                "column": rule.location.column,
            },
            "reason": rule.reason,
        })
    }

    fn verdict_json(&self, verdict: Verdict) -> Value {
        match verdict {
            Verdict::Unconstrained => json!({"verdict": "unconstrained"}),
            Verdict::Allowed(rule) => json!({"verdict": "allowed", "rule": self.rule_json(rule)}),
            Verdict::Denied(rule) => json!({"verdict": "denied", "rule": self.rule_json(rule)}),
        }
    }

    fn effect_json(&self, effect: Effect) -> Value {
        match effect {
            Effect::Forbids => json!({"effect": "forbids"}),
            Effect::Decided => json!({"effect": "decided"}),
            Effect::MatchedOnly => json!({"effect": "matched_only"}),
            Effect::DefaultUsed => json!({"effect": "default_used"}),
            Effect::Overridden { by } => {
                json!({"effect": "overridden", "by": self.rule_json(by)})
            }
            Effect::Lifted { by } => json!({"effect": "lifted", "by": self.rule_json(by)}),
        }
    }

    /// The [`Explanation`] field by field, each rule id replaced by [`Self::rule_json`].
    fn json(&self, explanation: &Explanation) -> Value {
        let layer = |layer: &LayerTrace| {
            json!({
                "owner": layer.owner,
                "declared": layer.declared,
                "above": layer.above,
                "skipped": layer.skipped.map(|skip| match skip {
                    Skip::Subtree => "subtree",
                    Skip::NotDeep => "not_deep",
                }),
                "rules": layer.rules.iter().map(|trace| json!({
                    "rule": self.rule_json(trace.rule),
                    "target": trace.target.as_ref().map(ToString::to_string),
                    "effect": self.effect_json(trace.effect),
                })).collect::<Vec<_>>(),
                "outcome": layer.outcome.map(|verdict| self.verdict_json(verdict)),
                "explained_by": layer.explained_by.map(|id| self.rule_json(id)),
            })
        };
        let check = |check: &CheckTrace| {
            json!({
                "direction": check.direction.keyword(),
                "verdict": self.verdict_json(check.verdict),
                "layers": check.layers.iter().map(layer).collect::<Vec<_>>(),
                "expects": check.expects.iter().map(|&id| self.rule_json(id)).collect::<Vec<_>>(),
                "without_expects": check.without_expects.map(|verdict| self.verdict_json(verdict)),
            })
        };
        json!({
            "source": explanation.source,
            "item": explanation.item,
            "module": explanation.module,
            "kind": explanation.kind.map(|kind| kind.keyword()),
            "guessed": explanation.guessed,
            "qualifier": explanation.qualifier,
            "also": explanation.also.iter().map(|kind| kind.map(|k| k.keyword())).collect::<Vec<_>>(),
            "same_module": explanation.same_module,
            "usages": explanation.usages.iter().map(|usage| usage.keyword()).collect::<Vec<_>>(),
            "deep": explanation.deep,
            "decision": explanation.decision.keyword(),
            "checks": explanation.checks.iter().map(check).collect::<Vec<_>>(),
            "transitive": explanation.transitive.iter().map(|&id| self.rule_json(id)).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use import_guard_build::Usage;

    fn args(line: &str) -> Result<Options, String> {
        parse(line.split_whitespace().map(Into::into))
    }

    #[test]
    fn parses_a_query_with_assumptions_and_a_cargo_target() {
        let o = args(
            "--from crate::a --to=crate::b::X --as construct,deep --as deep --format json -p app \
             --features x,y",
        )
        .unwrap();
        assert_eq!(o.query.source, "crate::a");
        assert_eq!(o.query.target, "crate::b::X");
        assert_eq!(
            o.query.assume,
            [Scope::Usage(Usage::Construct), Scope::Deep]
        );
        assert_eq!(o.format, Format::Json);
        assert_eq!(o.target.package.as_deref(), Some("app"));
        assert_eq!(o.target.features, ["x", "y"]);
        let o = args("--to ::std::fs::read --from crate").unwrap();
        assert_eq!(o.format, Format::Text);
        assert!(o.query.assume.is_empty());
    }

    #[test]
    fn rejects_bad_arguments() {
        for (line, message) in [
            ("--to crate::b", "--from <MODULE> is required"),
            ("--from crate::a", "--to <PATH> is required"),
            ("--from crate::a --to", "--to requires a value"),
            (
                "--from crate::a --to crate::b --as=",
                "--as requires a classification: implement, construct or deep",
            ),
            (
                "--from crate::a --to crate::b --as ,",
                "--as requires a classification: implement, construct or deep",
            ),
            (
                "--from crate::a --from crate::b --to crate::c",
                "--from is given twice",
            ),
            (
                "--from crate::a --to crate::b --as struct",
                "unknown classification struct for --as: expected implement, construct or deep",
            ),
            (
                "--from crate::a --to crate::b --as call",
                "unknown classification call for --as: expected implement, construct or deep",
            ),
            (
                "--from crate::a --to crate::b --format dot",
                "unknown format dot: expected text or json",
            ),
            (
                "--from crate::a --to crate::b --lib --bin x",
                "--lib and --bin cannot be combined",
            ),
        ] {
            assert_eq!(args(line).unwrap_err(), message, "{line}");
        }
        assert!(
            args("--from crate::a --to crate::b --view rules")
                .unwrap_err()
                .starts_with("unknown option --view")
        );
        assert_eq!(args("--help").unwrap_err(), HELP);
    }

    #[test]
    fn lists_read_as_prose() {
        let items = |n: usize| {
            ["a", "b", "c"][..n]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(list(&items(0)), "");
        assert_eq!(list(&items(1)), "a");
        assert_eq!(list(&items(2)), "a and b");
        assert_eq!(list(&items(3)), "a, b and c");
    }
}
