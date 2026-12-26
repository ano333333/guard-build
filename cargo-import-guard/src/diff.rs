//! `cargo import-guard diff`: report where a change of the source loosened the
//! constraints. The library compares two analyses ([`import_guard_build::diff`]); this
//! module provides the base tree, parses the arguments and prints the [`Diff`].
use crate::cargo;
use import_guard_build::{Analysis, Cause, Change, Diff, RuleInfo, Strength, Subject};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fmt::Write as _,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

pub const HELP: &str = "\
cargo import-guard diff (--base <REV> | --base-dir <PATH>) [OPTIONS]

Report where the constraints got weaker between a base source tree and the working
tree. Both are analysed and asked the same questions `explain` answers: from every
module to every definition and external path. An answer is forbidden (denied by a
forbid), denied, excused (allowed by an expect that is needed) or free; a question
whose answer got weaker is loosened. deny_transitive and acyclic rules are compared by
their presence. Modules only one tree has are listed and not compared.

The exit status is 0 whatever was found, 3 with --fail-on-loosened when something was
loosened, 2 for bad arguments and invalid declarations, and 1 when the base or the
Cargo target cannot be resolved.

Base:
  --base <REV>                A git revision. The base is its merge base with HEAD, read
                              from the repository without changing it
  --base-dir <PATH>           A source tree: the directory that corresponds to the
                              current directory. --manifest-path must be relative

Output:
  --format <text|json|markdown|github>
                              Output format (default: text). github prints workflow
                              commands that annotate the loosened causes, then the text
  -o, --output <FILE>         Write to a file instead of stdout
  --fail-on-loosened          Exit with 3 when something was loosened

Cargo target (the same in both trees):
  --manifest-path <PATH>      Path to Cargo.toml
  -p, --package <NAME>        Package to analyze
  --lib                       Analyze the library target
  --bin <NAME>                Analyze a binary target
  --features <FEATURES>       Space or comma separated features to activate
  --all-features              Activate all features
  --no-default-features       Do not activate the default feature
  --target <TRIPLE>           Evaluate cfg for this target triple
";

/// The exit status for a loosened constraint under `--fail-on-loosened`. Not 1, which
/// is a target that cannot be resolved.
const LOOSENED: u8 = 3;
/// Questions shown per cause in the text and Markdown output.
const SAMPLES: usize = 5;
/// GitHub shows a limited number of annotations of one level per step. The number is
/// not documented; 10 is what its community forum reports.
const ANNOTATIONS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Json,
    Markdown,
    Github,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    Revision(String),
    Dir(PathBuf),
}

#[derive(Debug)]
pub struct Options {
    pub base: Base,
    pub format: Format,
    pub output: Option<PathBuf>,
    pub fail_on_loosened: bool,
    pub target: cargo::Selection,
}

/// Parse the arguments after `diff`.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let (mut revision, mut dir) = (None, None);
    let mut format = Format::Text;
    let mut output = None;
    let mut fail_on_loosened = false;
    let mut target = cargo::Selection::default();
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
            "--base" => once(&mut revision, take()?)?,
            "--base-dir" => once(&mut dir, take()?)?,
            "--format" => {
                format = match take()?.as_str() {
                    "text" => Format::Text,
                    "json" => Format::Json,
                    "markdown" => Format::Markdown,
                    "github" => Format::Github,
                    other => {
                        return Err(format!(
                            "unknown format {other}: expected text, json, markdown or github"
                        ));
                    }
                }
            }
            "-o" | "--output" => output = Some(take()?.into()),
            "--fail-on-loosened" => fail_on_loosened = true,
            other if target.option(other, &mut take)? => {}
            other => return Err(format!("unknown option {other}\n\n{HELP}")),
        }
    }
    target.validate()?;
    let base = match (revision, dir) {
        (Some(revision), None) => Base::Revision(revision),
        (None, Some(dir)) => Base::Dir(dir.into()),
        (Some(_), Some(_)) => return Err("--base and --base-dir cannot be combined".into()),
        (None, None) => return Err("--base <REV> or --base-dir <PATH> is required".into()),
    };
    // The base tree resolves the same path from its own directory.
    if target
        .manifest_path
        .as_ref()
        .is_some_and(|p| p.is_absolute())
    {
        return Err(
            "--manifest-path must be relative with diff: the base tree reads the same path \
             from its own directory"
                .into(),
        );
    }
    Ok(Options {
        base,
        format,
        output,
        fail_on_loosened,
        target,
    })
}

/// A base tree read from git into a temporary directory, removed when dropped.
struct Checkout {
    root: PathBuf,
}

impl Drop for Checkout {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn git(dir: Option<&Path>, args: &[&str], index: Option<&Path>) -> Result<String, String> {
    let mut command = Command::new("git");
    command.args(args);
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    let output = command
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Read the merge base of `revision` and HEAD into a temporary directory. Returns the
/// checkout, the directory in it that corresponds to the current one, and the commit.
///
/// The tree goes through an index file of its own, so the index, HEAD, the work tree
/// and the worktree list of the repository stay as they are.
fn checkout(revision: &str) -> Result<(Checkout, PathBuf, String), String> {
    let hint = "fetch more history (fetch-depth: 0 in actions/checkout) or check the base \
                out yourself and pass --base-dir";
    let top = git(None, &["rev-parse", "--show-toplevel"], None)
        .map_err(|e| format!("--base needs a git work tree: {e}"))?;
    let prefix = git(None, &["rev-parse", "--show-prefix"], None)?;
    let commit = git(None, &["merge-base", revision, "HEAD"], None).map_err(|e| {
        let found = git(
            None,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{revision}^{{commit}}"),
            ],
            None,
        );
        match found {
            Ok(_) => format!("{revision} and HEAD have no merge base; {hint}"),
            Err(_) => format!("cannot resolve the revision {revision}: {e}\n{hint}"),
        }
    })?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let root =
        std::env::temp_dir().join(format!("import-guard-diff-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(root.join("tree")).map_err(|e| format!("{}: {e}", root.display()))?;
    let checkout = Checkout { root };
    // The prefix is where the paths start: it ends with a slash.
    let root = checkout
        .root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", checkout.root.display()))?;
    let (index, tree) = (root.join("index"), format!("{}/tree/", root.display()));
    git(Some(Path::new(&top)), &["read-tree", &commit], Some(&index))?;
    git(
        Some(Path::new(&top)),
        &["checkout-index", "--all", &format!("--prefix={tree}")],
        Some(&index),
    )?;
    // Without a trailing slash, so that the paths below it are written relative to it.
    let dir = match prefix.trim_end_matches('/') {
        "" => root.join("tree"),
        prefix => root.join("tree").join(prefix),
    };
    Ok((checkout, dir, commit))
}

fn analyse(target: &cargo::CrateTarget) -> Analysis {
    import_guard_build::inspect_with(
        &target.root,
        &target.cfg,
        &import_guard_build::Options {
            externs: Some(target.externs.clone()),
            ..Default::default()
        },
    )
}

/// 2 when the declarations of a tree are invalid, with the errors on stderr.
fn valid(analysis: &Analysis, side: &str) -> Result<(), ExitCode> {
    if analysis.valid {
        return Ok(());
    }
    eprintln!(
        "import-guard: the declarations of the {side} are invalid; decisions are unavailable"
    );
    for error in import_guard_build::display_lines(&analysis.errors) {
        eprintln!("error: {}", error.replace('\n', "\n       "));
    }
    Err(ExitCode::from(2))
}

pub fn run(options: Options) -> ExitCode {
    let failed = |message: String| {
        eprintln!("error: {message}");
        ExitCode::FAILURE
    };
    let head_target = match cargo::resolve(&options.target) {
        Ok(target) => target,
        Err(message) => return failed(message),
    };
    // Keep the checkout until the comparison is printed.
    let (_checkout, base_dir, described) = match &options.base {
        Base::Dir(dir) => {
            if !dir.is_dir() {
                return failed(format!("--base-dir {}: no such directory", dir.display()));
            }
            let described = format!("base directory {}", dir.display());
            match dir.canonicalize() {
                Ok(dir) => (None, dir, described),
                Err(e) => return failed(format!("{}: {e}", dir.display())),
            }
        }
        Base::Revision(revision) => match checkout(revision) {
            Ok((checkout, dir, commit)) => {
                let short = &commit[..commit.len().min(7)];
                let described = format!("base {short} (merge base of {revision} and HEAD)");
                (Some(checkout), dir, described)
            }
            Err(message) => return failed(message),
        },
    };
    let mut selection = options.target.clone();
    selection.manifest_path = selection.manifest_path.map(|path| base_dir.join(path));
    selection.dir = Some(base_dir.clone());
    let base_target = match cargo::resolve_optional(&selection) {
        Ok(Some(target)) => target,
        Ok(None) => {
            println!(
                "Nothing to compare: the {described} has no {} {}.",
                head_target.package, head_target.name
            );
            return ExitCode::SUCCESS;
        }
        Err(message) => return failed(format!("in the base: {message}")),
    };
    eprintln!(
        "import-guard: {} {} ({}) against {}",
        head_target.package,
        head_target.name,
        head_target.root.display(),
        base_target.root.display()
    );
    if base_target.extern_source != head_target.extern_source {
        let side = match base_target.extern_source {
            cargo::ExternSource::Declared => "base",
            cargo::ExternSource::Resolved => "head",
        };
        eprintln!(
            "import-guard: the dependency graph of the {side} cannot be resolved offline from \
             Cargo.lock; its extern crate names come from the declared dependencies, so the \
             external paths read from the two trees may differ"
        );
    }
    let (base, head) = (analyse(&base_target), analyse(&head_target));
    for (analysis, side) in [(&base, "base"), (&head, "head")] {
        if let Err(code) = valid(analysis, side) {
            return code;
        }
    }
    let diff = match import_guard_build::diff(&base, &head) {
        Ok(diff) => diff,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(2);
        }
    };
    let cwd = std::env::current_dir().ok();
    let printer = Printer {
        base: &base,
        head: &head,
        diff: &diff,
        base_dir: &base_dir,
        cwd: cwd.as_deref(),
        described: &described,
        configuration: configuration(&options.target),
    };
    let text = match options.format {
        Format::Text => printer.text(),
        Format::Markdown => printer.markdown(),
        Format::Github => format!("{}{}", printer.github(), printer.text()),
        Format::Json => {
            let mut text =
                serde_json::to_string_pretty(&printer.json(&options.target)).expect("json");
            text.push('\n');
            text
        }
    };
    let written = match &options.output {
        Some(path) => std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display())),
        None => std::io::stdout()
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string()),
    };
    match written {
        Err(message) => failed(message),
        Ok(()) if options.fail_on_loosened && !diff.loosened.is_empty() => ExitCode::from(LOOSENED),
        Ok(()) => ExitCode::SUCCESS,
    }
}

/// `target x86_64-unknown-linux-gnu, features: a, b`.
fn configuration(selection: &cargo::Selection) -> String {
    let target = selection.triple.as_deref().unwrap_or("host");
    let mut features = vec![];
    if selection.all_features {
        features.push("all".to_owned());
    } else {
        if !selection.no_default_features {
            features.push("default".to_owned());
        }
        features.extend(selection.features.iter().cloned());
    }
    if features.is_empty() {
        features.push("none".to_owned());
    }
    format!("Target: {target}, features: {}", features.join(", "))
}

/// `1 cause` or `3 causes`.
fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

/// The pair a change belongs to: the using module and the defining module, or the
/// crate of an external path.
fn pair(change: &Change) -> (&str, &str) {
    let target = match &change.module {
        Some(module) => module.as_str(),
        None => {
            let end = change.target[2..]
                .find("::")
                .map_or(change.target.len(), |i| i + 2);
            &change.target[..end]
        }
    };
    (&change.source, target)
}

fn pairs<'a>(changes: impl IntoIterator<Item = &'a Change>) -> usize {
    changes.into_iter().map(pair).collect::<BTreeSet<_>>().len()
}

/// `crate::a -> crate::b::f (fn, as construct)`.
fn question(change: &Change) -> String {
    let mut notes: Vec<String> = change.kind.iter().map(|k| k.keyword().to_owned()).collect();
    if let Some(keyword) = change.assume.as_ref().and_then(|scope| scope.keyword()) {
        notes.push(format!("as {keyword}"));
    }
    let notes = match notes.is_empty() {
        true => String::new(),
        false => format!(" ({})", notes.join(", ")),
    };
    format!("{} -> {}{notes}", change.source, change.target)
}

/// What one cause did, by subject and by the two strengths: a line to print and the
/// changes it counts.
fn effects(cause: &Cause, loosened: bool) -> Vec<(String, Vec<&Change>)> {
    let changes: Vec<&Change> = cause.changes.iter().collect();
    match cause.subject {
        Subject::Transitive => {
            let what = match loosened {
                true => "no longer forbidden to reach",
                false => "now forbidden to reach",
            };
            vec![(format!("{what}: {}", count(changes.len(), "pair")), changes)]
        }
        Subject::Acyclic => {
            let what = match loosened {
                true => "no longer checked for cycles",
                false => "now checked for cycles",
            };
            let modules: Vec<_> = changes.iter().map(|c| c.source.as_str()).collect();
            vec![(format!("{what}: {}", modules.join(", ")), vec![])]
        }
        Subject::Direct => {
            let mut steps: Vec<(Strength, Strength)> =
                changes.iter().map(|c| (c.before, c.after)).collect();
            steps.sort();
            steps.dedup();
            steps.reverse();
            (steps.into_iter())
                .map(|(before, after)| {
                    let of: Vec<&Change> = (changes.iter().copied())
                        .filter(|c| (c.before, c.after) == (before, after))
                        .collect();
                    let line = format!(
                        "{} -> {}: {} in {}",
                        before.keyword(),
                        after.keyword(),
                        count(of.len(), "question"),
                        count(pairs(of.iter().copied()), "pair")
                    );
                    (line, of)
                })
                .collect()
        }
    }
}

/// GitHub reads `%`, CR and LF in a workflow command as written only when escaped, and
/// `:` and `,` in a property too.
fn escape(text: &str, property: bool) -> String {
    let mut escaped = text
        .replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A");
    if property {
        escaped = escaped.replace(':', "%3A").replace(',', "%2C");
    }
    escaped
}

struct Printer<'a> {
    base: &'a Analysis,
    head: &'a Analysis,
    diff: &'a Diff,
    /// Paths of the base below it are written relative to it.
    base_dir: &'a Path,
    /// Paths of the head below it are written relative to it.
    cwd: Option<&'a Path>,
    described: &'a str,
    configuration: String,
}

impl Printer<'_> {
    fn relative(file: &str, root: Option<&Path>) -> String {
        let prefix = root.map(|root| format!("{}/", root.display()));
        match prefix.and_then(|prefix| file.strip_prefix(&prefix).map(str::to_owned)) {
            Some(relative) => relative,
            None => file.to_owned(),
        }
    }

    fn base_file(&self, rule: &RuleInfo) -> String {
        Self::relative(&rule.location.file, Some(self.base_dir))
    }

    fn head_file(&self, file: &str) -> String {
        Self::relative(file, self.cwd)
    }

    fn base_rule(&self, cause: &Cause) -> Option<&RuleInfo> {
        cause.base.map(|id| &self.base.rules[id])
    }

    fn head_rule(&self, cause: &Cause) -> Option<&RuleInfo> {
        cause.head.map(|id| &self.head.rules[id])
    }

    /// Where to look in the head for a cause: its rule there; else the rule of the same
    /// owner, operation and directions nearest to the line of the base rule, which is
    /// likely that rule rewritten; else a section of the `architecture!` of the module
    /// the base rule was written in; else the line of the base rule in the same file,
    /// if the head still has it.
    fn position(&self, cause: &Cause) -> Option<(String, usize)> {
        if let Some(rule) = self.head_rule(cause) {
            return Some((self.head_file(&rule.location.file), rule.location.line));
        }
        let rule = self.base_rule(cause)?;
        let rewritten = (self.head.rules.iter())
            .filter(|other| {
                other.owner == rule.owner
                    && other.operation == rule.operation
                    && other.directions == rule.directions
            })
            .min_by_key(|other| other.location.line.abs_diff(rule.location.line));
        if let Some(other) = rewritten {
            return Some((self.head_file(&other.location.file), other.location.line));
        }
        let written = &self.base.blocks[rule.block].module;
        if let Some(block) = self.head.blocks.iter().find(|b| b.module == *written) {
            return Some((self.head_file(&block.location.file), block.location.line));
        }
        let file = self.base_file(rule);
        let here = match self.cwd {
            Some(cwd) => cwd.join(&file),
            None => PathBuf::from(&file),
        };
        (Path::new(&file).is_relative() && here.is_file()).then_some((file, rule.location.line))
    }

    fn place(&self, cause: &Cause) -> String {
        match self.position(cause) {
            Some((file, line)) => format!("{file}:{line}"),
            None => "(no position in the head)".to_owned(),
        }
    }

    fn was(&self, cause: &Cause) -> Option<(String, String)> {
        let rule = self.base_rule(cause)?;
        let place = format!("base:{}:{}", self.base_file(rule), rule.location.line);
        Some((rule.declaration(), place))
    }

    fn now(&self, cause: &Cause) -> Option<(String, String)> {
        let rule = self.head_rule(cause)?;
        let file = self.head_file(&rule.location.file);
        Some((rule.declaration(), format!("{file}:{}", rule.location.line)))
    }

    fn totals(causes: &[Cause]) -> String {
        let changes = || causes.iter().flat_map(|c| &c.changes);
        format!(
            "{}, {}, {}",
            count(causes.len(), "cause"),
            count(pairs(changes()), "module pair"),
            count(changes().count(), "question")
        )
    }

    fn reshaped(&self) -> Vec<String> {
        let spell = |analysis: &Analysis, rules: &[usize]| {
            let declared: Vec<_> = (rules.iter())
                .map(|&id| analysis.rules[id].declaration())
                .collect();
            declared.join(", ")
        };
        (self.diff.changed.iter())
            .map(|reshaped| {
                let rule = &self.head.rules[reshaped.head[0]];
                format!(
                    "{}:{}   {} -> {} at {}",
                    self.head_file(&rule.location.file),
                    rule.location.line,
                    spell(self.base, &reshaped.base),
                    spell(self.head, &reshaped.head),
                    reshaped.owner
                )
            })
            .collect()
    }

    fn text(&self) -> String {
        let diff = self.diff;
        let mut out = format!("Compared with {}\n{}\n", self.described, self.configuration);
        if diff.loosened.is_empty() && diff.tightened.is_empty() && diff.changed.is_empty() {
            out.push_str("\nNo change in constraints.\n");
        }
        if !diff.loosened.is_empty() {
            writeln!(out, "\nLoosened: {}", Self::totals(&diff.loosened)).unwrap();
        }
        for cause in &diff.loosened {
            writeln!(out, "\n{}", self.place(cause)).unwrap();
            let (was, now) = (self.was(cause), self.now(cause));
            if let Some((declaration, place)) = was {
                writeln!(out, "  was: {declaration}   {place}").unwrap();
            }
            match now {
                Some((declaration, place)) => {
                    writeln!(out, "  now: {declaration}   {place}").unwrap()
                }
                None => writeln!(out, "  now: no rule").unwrap(),
            }
            for (line, changes) in effects(cause, true) {
                writeln!(out, "  {line}").unwrap();
                for change in changes.iter().take(SAMPLES) {
                    writeln!(out, "    {}", question(change)).unwrap();
                }
                if changes.len() > SAMPLES {
                    writeln!(out, "    ... {} more", changes.len() - SAMPLES).unwrap();
                }
            }
        }
        if !diff.tightened.is_empty() {
            writeln!(out, "\nTightened: {}", Self::totals(&diff.tightened)).unwrap();
        }
        for cause in &diff.tightened {
            let declaration = self.now(cause).map(|(d, _)| d).unwrap_or_default();
            let effects: Vec<_> = (effects(cause, false).into_iter())
                .map(|(line, _)| line)
                .collect();
            writeln!(
                out,
                "  {}   {declaration}   {}",
                self.place(cause),
                effects.join("; ")
            )
            .unwrap();
        }
        let reshaped = self.reshaped();
        if !reshaped.is_empty() {
            writeln!(out, "\nChanged: {}", reshaped.len()).unwrap();
            for line in reshaped {
                writeln!(out, "  {line}").unwrap();
            }
        }
        for (label, modules) in [
            ("Modules added", &diff.added_modules),
            ("Modules removed", &diff.removed_modules),
        ] {
            if !modules.is_empty() {
                writeln!(out, "\n{label}: {}", modules.len()).unwrap();
                for module in modules {
                    writeln!(out, "  {module}").unwrap();
                }
            }
        }
        out
    }

    fn markdown(&self) -> String {
        let diff = self.diff;
        let code = |text: &str| format!("`{}`", text.replace('|', "\\|"));
        let mut out = String::new();
        if diff.loosened.is_empty() {
            out.push_str("### import-guard: no constraint loosened\n\n");
        } else {
            out.push_str("### import-guard: constraints loosened\n\n");
        }
        writeln!(
            out,
            "Compared with {}. {}.",
            self.described, self.configuration
        )
        .unwrap();
        if !diff.loosened.is_empty() {
            writeln!(out, "\nLoosened: {}.\n", Self::totals(&diff.loosened)).unwrap();
            out.push_str("| Where | Was (base) | Now | Pairs | Questions |\n");
            out.push_str("|---|---|---|---:|---:|\n");
            for cause in &diff.loosened {
                let was = self.was(cause).map(|(d, _)| code(&d)).unwrap_or_default();
                let now = match self.now(cause) {
                    Some((declaration, _)) => code(&declaration),
                    None => "no rule".to_owned(),
                };
                writeln!(
                    out,
                    "| {} | {was} | {now} | {} | {} |",
                    code(&self.place(cause)),
                    pairs(&cause.changes),
                    cause.changes.len()
                )
                .unwrap();
            }
            for cause in &diff.loosened {
                let was = self.was(cause).map(|(d, _)| d).unwrap_or_default();
                writeln!(
                    out,
                    "\n<details><summary>{}: <code>{}</code></summary>\n",
                    self.place(cause),
                    was.replace('&', "&amp;").replace('<', "&lt;")
                )
                .unwrap();
                for (line, changes) in effects(cause, true) {
                    writeln!(out, "- {line}").unwrap();
                    for change in changes.iter().take(SAMPLES) {
                        writeln!(out, "  - {}", code(&question(change))).unwrap();
                    }
                    if changes.len() > SAMPLES {
                        writeln!(out, "  - ... {} more", changes.len() - SAMPLES).unwrap();
                    }
                }
                out.push_str("\n</details>\n");
            }
        }
        if !diff.tightened.is_empty() {
            writeln!(out, "\nTightened: {}.", Self::totals(&diff.tightened)).unwrap();
        }
        let reshaped = self.reshaped();
        if !reshaped.is_empty() {
            writeln!(out, "\nChanged:\n").unwrap();
            for line in reshaped {
                writeln!(out, "- {}", code(&line)).unwrap();
            }
        }
        for (label, modules) in [
            ("Modules added", &diff.added_modules),
            ("Modules removed", &diff.removed_modules),
        ] {
            if !modules.is_empty() {
                let names: Vec<_> = modules.iter().map(|m| code(m)).collect();
                writeln!(out, "\n{label}: {}", names.join(", ")).unwrap();
            }
        }
        out
    }

    /// One warning per loosened cause, at most [`ANNOTATIONS`]: the causes beyond share
    /// the last one. A notice per `acyclic` that changed its depth.
    fn github(&self) -> String {
        let mut out = String::new();
        let title = escape("import-guard: constraint loosened", true);
        let causes = &self.diff.loosened;
        let single = match causes.len() > ANNOTATIONS {
            true => ANNOTATIONS - 1,
            false => causes.len(),
        };
        for cause in &causes[..single] {
            let was = self.was(cause).map(|(d, _)| d).unwrap_or_default();
            let effects: Vec<String> = (effects(cause, true).into_iter())
                .map(|(line, changes)| match changes.first() {
                    Some(change) => format!("{line}, such as {}", question(change)),
                    None => line,
                })
                .collect();
            let message = escape(&format!("{was}: {}", effects.join("; ")), false);
            match self.position(cause) {
                Some((file, line)) => writeln!(
                    out,
                    "::warning file={},line={line},title={title}::{message}",
                    escape(&file, true)
                )
                .unwrap(),
                None => writeln!(out, "::warning title={title}::{message}").unwrap(),
            }
        }
        if single < causes.len() {
            let rest = &causes[single..];
            let message = format!(
                "{} more: {}; see the log of this step",
                count(rest.len(), "cause"),
                Self::totals(rest)
            );
            writeln!(out, "::warning title={title}::{}", escape(&message, false)).unwrap();
        }
        for reshaped in &self.diff.changed {
            let rule = &self.head.rules[reshaped.head[0]];
            let message = format!(
                "{} of {} was {}: cycles are checked over other units",
                rule.declaration(),
                reshaped.owner,
                self.base.rules[reshaped.base[0]].declaration()
            );
            writeln!(
                out,
                "::notice file={},line={},title={}::{}",
                escape(&self.head_file(&rule.location.file), true),
                rule.location.line,
                escape("import-guard: acyclic changed", true),
                escape(&message, false)
            )
            .unwrap();
        }
        out
    }

    fn rule_json(&self, rule: Option<&RuleInfo>, base: bool) -> Value {
        let Some(rule) = rule else {
            return Value::Null;
        };
        let file = match base {
            true => self.base_file(rule),
            false => self.head_file(&rule.location.file),
        };
        json!({
            "side": if base { "base" } else { "head" },
            "id": rule.id,
            "owner": rule.owner,
            "declaration": rule.declaration(),
            "location": {
                "file": file,
                "line": rule.location.line,
                "column": rule.location.column,
            },
            "reason": rule.reason,
        })
    }

    fn cause_json(&self, cause: &Cause) -> Value {
        let subject = match cause.subject {
            Subject::Direct => "direct",
            Subject::Transitive => "transitive",
            Subject::Acyclic => "acyclic",
        };
        let changes: Vec<_> = (cause.changes.iter())
            .map(|change| {
                json!({
                    "source": change.source,
                    "target": change.target,
                    "module": change.module,
                    "kind": change.kind.map(|k| k.keyword()),
                    "assume": change.assume.as_ref().and_then(|scope| scope.keyword()),
                    "before": change.before.keyword(),
                    "after": change.after.keyword(),
                })
            })
            .collect();
        json!({
            "subject": subject,
            "base": self.rule_json(self.base_rule(cause), true),
            "head": self.rule_json(self.head_rule(cause), false),
            "position": self.position(cause).map(|(file, line)| json!({"file": file, "line": line})),
            "pairs": pairs(&cause.changes),
            "changes": changes,
        })
    }

    fn json(&self, selection: &cargo::Selection) -> Value {
        let diff = self.diff;
        let causes = |causes: &[Cause]| {
            causes
                .iter()
                .map(|c| self.cause_json(c))
                .collect::<Vec<_>>()
        };
        let summary = |causes: &[Cause]| {
            let changes = || causes.iter().flat_map(|c| &c.changes);
            json!({
                "causes": causes.len(),
                "pairs": pairs(changes()),
                "questions": changes().count(),
            })
        };
        let changed: Vec<_> = (diff.changed.iter())
            .map(|reshaped| {
                let rules = |analysis: &Analysis, ids: &[usize], base: bool| -> Vec<Value> {
                    (ids.iter())
                        .map(|&id| self.rule_json(Some(&analysis.rules[id]), base))
                        .collect()
                };
                json!({
                    "owner": reshaped.owner,
                    "base": rules(self.base, &reshaped.base, true),
                    "head": rules(self.head, &reshaped.head, false),
                })
            })
            .collect();
        json!({
            "format": 1,
            "base": self.described,
            "configuration": {
                "target": selection.triple,
                "features": selection.features,
                "all_features": selection.all_features,
                "no_default_features": selection.no_default_features,
            },
            "summary": {
                "loosened": summary(&diff.loosened),
                "tightened": summary(&diff.tightened),
            },
            "loosened": causes(&diff.loosened),
            "tightened": causes(&diff.tightened),
            "changed": changed,
            "added_modules": diff.added_modules,
            "removed_modules": diff.removed_modules,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(Into::into).collect()
    }

    #[test]
    fn a_base_is_required_once() {
        let options = parse(args("--base origin/main --format=github -p app")).unwrap();
        assert_eq!(options.base, Base::Revision("origin/main".into()));
        assert_eq!(options.format, Format::Github);
        assert!(!options.fail_on_loosened);
        let options = parse(args("--base-dir ../base --fail-on-loosened -o out.md")).unwrap();
        assert_eq!(options.base, Base::Dir("../base".into()));
        assert!(options.fail_on_loosened);
        for bad in [
            "",
            "--base a --base-dir b",
            "--base a --base b",
            "--base a --format html",
            "--base a --manifest-path /abs/Cargo.toml",
            "--base a --from crate::a",
        ] {
            assert!(parse(args(bad)).is_err(), "{bad}");
        }
        assert!(parse(args("--base a --manifest-path sub/Cargo.toml")).is_ok());
    }

    #[test]
    fn workflow_commands_are_escaped() {
        assert_eq!(escape("a%b\nc: d, e", false), "a%25b%0Ac: d, e");
        assert_eq!(escape("src/a,b.rs: x", true), "src/a%2Cb.rs%3A x");
    }
}
