//! Characterization dumps of [`inspect`] for every fixture under `tests/`.
//!
//! Each fixture directory containing a `lib.rs` is a case with the default configuration.
//! [`VARIANTS`] adds further cases for fixtures whose behaviour depends on cfg options.
//! Dumps are built from the public API only, with a stable order and no machine paths.
#![allow(dead_code)]

use import_guard_build::{
    Analysis, CfgOptions, Direction, EffectivePair, Facet, Kind, Operation, Options, RuleInfo,
    Usage, Verdict, cargo_cfg, inspect_with,
};
use std::{
    collections::{BTreeSet, HashMap},
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

/// Fixture directory, variant name, the `CARGO_CFG_*` variables of the variant and the
/// extern crate names of [`Options::externs`], if the variant knows them.
pub type Variant = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
    Option<&'static [&'static str]>,
);

/// Extra configurations, the one table of cfg- and extern-dependent cases. Every fixture
/// also runs once with the default (empty) configuration and no extern set.
pub const VARIANTS: &[Variant] = &[
    ("cycles", "cycle", &[("CARGO_CFG_FEATURE", "cycle")], None),
    (
        "defaults",
        "conflict",
        &[("CARGO_CFG_FEATURE", "conflict")],
        None,
    ),
    (
        "direct",
        "conflict",
        &[("CARGO_CFG_FEATURE", "conflict")],
        None,
    ),
    (
        "extended",
        "native",
        &[
            ("CARGO_CFG_TEST", ""),
            ("CARGO_CFG_FEATURE", "a,native"),
            ("CARGO_CFG_TARGET_OS", "linux"),
        ],
        None,
    ),
    (
        "extern_filter",
        "externs",
        &[],
        Some(&["dep", "renamed", "serde"]),
    ),
    (
        "extern_filter",
        "no_std_externs",
        &[("CARGO_CFG_FEATURE", "core")],
        Some(&["dep", "renamed", "serde"]),
    ),
    (
        "external_names",
        "core",
        &[("CARGO_CFG_FEATURE", "core")],
        None,
    ),
    (
        "external_names",
        "externs",
        &[],
        Some(&["other", "serde", "serde_json", "tokio", "log"]),
    ),
    (
        "expect",
        "conflict",
        &[("CARGO_CFG_FEATURE", "conflict")],
        None,
    ),
    ("forbid", "lint", &[("CARGO_CFG_FEATURE", "lint")], None),
    (
        "forbid",
        "conflict",
        &[("CARGO_CFG_FEATURE", "conflict")],
        None,
    ),
    (
        "forbid_exact",
        "conflict",
        &[("CARGO_CFG_FEATURE", "conflict")],
        None,
    ),
    (
        "healthy",
        "strict",
        &[("CARGO_CFG_FEATURE", "strict")],
        None,
    ),
    ("lints", "extra", &[("CARGO_CFG_FEATURE", "extra")], None),
    (
        "outgoing_kinds",
        "conflict",
        &[("CARGO_CFG_FEATURE", "conflict")],
        None,
    ),
    (
        "positions",
        "broken",
        &[("CARGO_CFG_FEATURE", "broken")],
        None,
    ),
    (
        "reached",
        "conflict",
        &[("CARGO_CFG_FEATURE", "conflict")],
        None,
    ),
    (
        "siblings",
        "registry",
        &[("CARGO_CFG_FEATURE", "registry")],
        None,
    ),
    (
        "transitive",
        "direct_secret",
        &[("CARGO_CFG_FEATURE", "direct,secret")],
        None,
    ),
    (
        "undeclared",
        "rules",
        &[("CARGO_CFG_FEATURE", "rules")],
        None,
    ),
];

pub struct Case {
    /// `fixture` or `fixture@variant`; also the snapshot name stem.
    pub name: String,
    /// Crate root relative to the package directory, as the existing tests pass it.
    pub root: PathBuf,
    pub cfg: CfgOptions,
    pub options: Options,
}

impl Case {
    pub fn inspect(&self) -> Analysis {
        inspect_with(&self.root, &self.cfg, &self.options)
    }
}

pub fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Fixture directory names: every directory under `tests/` with a `lib.rs`, sorted.
pub fn fixtures() -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(manifest_dir().join("tests"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("lib.rs").is_file())
        .map(|p| p.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

pub fn cases() -> Vec<Case> {
    let fixtures = fixtures();
    for (fixture, _, _, _) in VARIANTS {
        assert!(
            fixtures.iter().any(|f| f == fixture),
            "VARIANTS names missing fixture {fixture}"
        );
    }
    let mut cases = vec![];
    for fixture in fixtures {
        let root = PathBuf::from(format!("tests/{fixture}/lib.rs"));
        cases.push(Case {
            name: fixture.clone(),
            root: root.clone(),
            cfg: CfgOptions::default(),
            options: Options::default(),
        });
        for (_, variant, env, externs) in VARIANTS.iter().filter(|v| v.0 == fixture) {
            cases.push(Case {
                name: format!("{fixture}@{variant}"),
                root: root.clone(),
                cfg: cargo_cfg(env.iter().map(|(k, v)| (k.to_string(), v.to_string()))),
                options: Options {
                    externs: externs.map(|names| names.iter().map(|n| n.to_string()).collect()),
                    ..Options::default()
                },
            });
        }
    }
    cases
}

/// Strip the package directory, absolute or canonical, so locations read `tests/x/lib.rs:N`.
pub fn normalize(text: &str) -> String {
    let dir = manifest_dir();
    let mut text = text.to_owned();
    let mut prefixes = vec![dir.clone()];
    if let Ok(canonical) = dir.canonicalize() {
        prefixes.insert(0, canonical);
    }
    for prefix in prefixes {
        text = text.replace(&format!("{}/", prefix.display()), "");
    }
    text
}

/// Order `file:line` locations by file, then numerically by line.
fn location_key(location: &str) -> (String, u64) {
    match location.rsplit_once(':') {
        Some((file, line)) if line.parse::<u64>().is_ok() => {
            (file.to_owned(), line.parse().unwrap())
        }
        _ => (location.to_owned(), 0),
    }
}

fn directions(dirs: &[Direction]) -> String {
    dirs.iter()
        .map(|d| d.keyword())
        .collect::<Vec<_>>()
        .join(",")
}

fn list<T: AsRef<str>>(items: impl IntoIterator<Item = T>) -> String {
    let items: Vec<_> = items.into_iter().map(|s| s.as_ref().to_owned()).collect();
    format!("[{}]", items.join(", "))
}

/// Stable names for rules and blocks, independent of their ids in the API.
struct Names {
    /// Rule id -> `#n`, numbered in sorted label order.
    rules: HashMap<usize, String>,
    /// Sorted `(short, label, id)`.
    rule_order: Vec<(String, String, usize)>,
    blocks: HashMap<usize, String>,
}

fn block_label(analysis: &Analysis, index: usize) -> String {
    let b = &analysis.blocks[index];
    let selector = b
        .selector
        .as_ref()
        .map_or_else(String::new, |s| format!(" for({s})"));
    format!("{} in {}{selector}", normalize(&b.site), b.module)
}

fn rule_label(analysis: &Analysis, rule: &RuleInfo) -> String {
    let dirs = directions(&rule.directions);
    let dirs = if dirs.is_empty() {
        String::new()
    } else {
        format!("{dirs} ")
    };
    format!(
        "{} {dirs}{}({}) @ {}",
        rule.owner,
        rule.operation.keyword(),
        rule.arguments(),
        block_label(analysis, rule.block)
    )
}

/// Append `#2`, `#3`, ... to repeated labels, in API order, so labels stay unique.
fn unique(labels: Vec<(usize, String)>) -> Vec<(usize, String)> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    labels
        .into_iter()
        .map(|(id, label)| {
            let n = seen.entry(label.clone()).or_default();
            *n += 1;
            if *n == 1 {
                (id, label)
            } else {
                (id, format!("{label} (duplicate {n})"))
            }
        })
        .collect()
}

fn names(analysis: &Analysis) -> Names {
    let blocks = unique(
        (0..analysis.blocks.len())
            .map(|i| (i, block_label(analysis, i)))
            .collect(),
    )
    .into_iter()
    .collect();
    let mut labels = unique(
        analysis
            .rules
            .iter()
            .map(|r| (r.id, rule_label(analysis, r)))
            .collect(),
    );
    labels.sort_by(|a, b| a.1.cmp(&b.1));
    let rule_order: Vec<_> = labels
        .into_iter()
        .enumerate()
        .map(|(n, (id, label))| (format!("#{n}"), label, id))
        .collect();
    let rules = rule_order
        .iter()
        .map(|(short, _, id)| (*id, short.clone()))
        .collect();
    Names {
        rules,
        rule_order,
        blocks,
    }
}

impl Names {
    fn rule(&self, id: usize) -> String {
        self.rules
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("<unknown rule id {id}>"))
    }

    fn rules(&self, ids: &[usize]) -> String {
        let mut refs: Vec<_> = ids.iter().map(|id| self.rule(*id)).collect();
        refs.sort_by_key(|r| r.trim_start_matches('#').parse::<usize>().unwrap_or(0));
        list(refs)
    }

    fn verdict(&self, verdict: Verdict) -> String {
        match verdict {
            Verdict::Unconstrained => "unconstrained".into(),
            Verdict::Allowed(id) => format!("allowed {}", self.rule(id)),
            Verdict::Denied(id) => format!("denied {}", self.rule(id)),
        }
    }

    fn facet(&self, facet: &Facet) -> String {
        if facet.rules.is_empty() {
            facet.status.keyword().to_owned()
        } else {
            format!("{} {}", facet.status.keyword(), self.rules(&facet.rules))
        }
    }
}

fn operation(op: Operation) -> String {
    match op {
        Operation::Default(action) => format!("default({})", action.keyword()),
        other => other.keyword().to_owned(),
    }
}

/// `out(implement)` or `in(construct)`.
fn short(direction: &Direction) -> String {
    direction
        .keyword()
        .replace("outgoing", "out")
        .replace("incoming", "in")
}

/// One line per pair, sorted by source and target.
fn effective(names: &Names, mut pairs: Vec<EffectivePair>) -> Vec<String> {
    pairs.sort_by(|a, b| (&a.source, &a.target).cmp(&(&b.source, &b.target)));
    pairs
        .iter()
        .map(|p| {
            let mut line = format!(
                "  {} -> {}{}: {} items={} out={} in={}",
                p.source,
                p.target,
                if p.external { " (external)" } else { "" },
                p.status.keyword(),
                p.count,
                names.facet(&p.outgoing),
                names.facet(&p.incoming),
            );
            let mut kinds = p.kinds.clone();
            kinds.sort_by_key(|(k, _)| *k);
            for (kind, facet) in &kinds {
                write!(line, " {}={}", kind.keyword(), names.facet(facet)).unwrap();
            }
            let mut kinds = p.outgoing_kinds.clone();
            kinds.sort_by_key(|(k, _)| *k);
            for (kind, facet) in &kinds {
                write!(line, " out({})={}", kind.keyword(), names.facet(facet)).unwrap();
            }
            for (side, usage, facet) in &p.usages {
                let direction = Direction::usage(*side, *usage);
                write!(line, " {}={}", short(&direction), names.facet(facet)).unwrap();
            }
            // Only where a range of incoming(item = ...) decided something.
            if p.items.status != import_guard_build::Status::Unconstrained {
                write!(line, " in(item)={}", names.facet(&p.items)).unwrap();
            }
            // Only below a module that declares incoming(deep).
            if let Some(deep) = &p.deep {
                write!(line, " in(deep)={}", names.facet(deep)).unwrap();
            }
            if !p.transitive.is_empty() {
                write!(line, " transitive={}", names.rules(&p.transitive)).unwrap();
            }
            line
        })
        .collect()
}

/// Everything decided: modules, blocks, rules, references, paths, validity and effective
/// pairs. Message wording lives in [`messages`] instead.
pub fn structured(analysis: &Analysis) -> String {
    let names = names(analysis);
    let mut out = String::new();
    let o = &mut out;
    writeln!(o, "valid: {}", analysis.valid).unwrap();
    writeln!(
        o,
        "errors: {}, warnings: {}",
        analysis.errors.len(),
        analysis.warnings.len()
    )
    .unwrap();

    let mut modules = analysis.modules.clone();
    modules.sort();
    writeln!(o, "\nmodules: {}", modules.len()).unwrap();
    for m in &modules {
        writeln!(o, "  {m}").unwrap();
    }

    let mut blocks: Vec<_> = (0..analysis.blocks.len())
        .map(|i| (names.blocks[&i].clone(), i))
        .collect();
    blocks.sort_by(|a, b| {
        location_key(&a.0)
            .cmp(&location_key(&b.0))
            .then(a.0.cmp(&b.0))
    });
    writeln!(o, "\nblocks: {}", blocks.len()).unwrap();
    for (label, i) in &blocks {
        writeln!(
            o,
            "  {label}\n    selected: {}",
            list(&analysis.blocks[*i].selected)
        )
        .unwrap();
    }

    writeln!(o, "\nrules: {}", analysis.rules.len()).unwrap();
    for (short, label, id) in &names.rule_order {
        let r = &analysis.rules[*id];
        assert_eq!(r.id, *id, "rule ids index Analysis::rules");
        let default = r
            .operation
            .default_action()
            .map_or_else(|| "-".to_owned(), |a| a.keyword().to_owned());
        writeln!(o, "  {short} {label}").unwrap();
        writeln!(
            o,
            "    op={} directions=[{}] targets={} domains={} default_action={default}",
            operation(r.operation),
            directions(&r.directions),
            list(r.targets.iter().map(|t| t.to_string())),
            list(r.domains.iter().map(|d| d.keyword())),
        )
        .unwrap();
        // Only for a rule that has one, so the dump of a rule without a reason stays.
        if let Some(reason) = &r.reason {
            writeln!(o, "    reason={reason:?}").unwrap();
        }
        writeln!(
            o,
            "    decisions={} violations={} matched={}",
            r.decisions, r.violations, r.matched
        )
        .unwrap();
        // Only for an expect, the one operation that counts it.
        if r.operation == Operation::Expect {
            writeln!(o, "    excused={}", r.excused).unwrap();
        }
    }

    // Only in a crate that declares incoming(deep), the one reader of the named modules.
    let deep = (analysis.rules.iter()).any(|r| r.directions.contains(&Direction::DEEP));
    let mut references: Vec<_> = analysis
        .references
        .iter()
        .map(|r| {
            let mut text = format!(
                "  {} {} -> {} target={} kind={}{}{}{}",
                normalize(&r.location.to_string()),
                r.source,
                r.item,
                r.target.as_deref().unwrap_or("<external>"),
                r.kind.map_or("-", |k| k.keyword()),
                // Only for a reference that has one.
                r.usage
                    .map_or_else(String::new, |u| format!(" usage={}", u.keyword())),
                if r.qualifier { " qualifier" } else { "" },
                if deep && !r.named.is_empty() {
                    format!(" named=[{}]", r.named.join(", "))
                } else {
                    String::new()
                },
            );
            if r.violates() {
                text.push_str(" VIOLATES");
            }
            for c in &r.checks {
                write!(
                    text,
                    "\n    {}: {}",
                    c.direction.keyword(),
                    names.verdict(c.verdict)
                )
                .unwrap();
            }
            (location_key(&normalize(&r.location.to_string())), text)
        })
        .collect();
    references.sort();
    writeln!(o, "\nreferences: {}", references.len()).unwrap();
    for (_, text) in &references {
        writeln!(o, "{text}").unwrap();
    }

    let mut paths: Vec<_> = analysis
        .paths
        .iter()
        .map(|p| {
            let mut text = format!(
                "  {} by {}\n    at {}",
                p.path.join(" -> "),
                names.rule(p.rule),
                list(p.locations.iter().map(|l| normalize(&l.to_string())))
            );
            // The modules of each step, where a step is not between its own vertices.
            let vertices = (p.path.windows(2)).map(|pair| (pair[0].clone(), pair[1].clone()));
            if !vertices.eq(p.steps.iter().cloned()) {
                let steps = p.steps.iter().map(|(from, to)| format!("{from} -> {to}"));
                write!(text, "\n    steps {}", list(steps)).unwrap();
            }
            text
        })
        .collect();
    paths.sort();
    writeln!(o, "\npath violations: {}", paths.len()).unwrap();
    for p in &paths {
        writeln!(o, "{p}").unwrap();
    }

    let externals: BTreeSet<_> = analysis
        .references
        .iter()
        .filter(|r| r.target.is_none())
        .map(|r| r.item.as_str())
        .collect();
    writeln!(o, "\nexternal groups: {}", externals.len()).unwrap();
    for item in externals {
        writeln!(o, "  {item} => {}", analysis.external_group(item)).unwrap();
    }

    let all = effective(&names, analysis.effective(&[]));
    writeln!(o, "\neffective(all kinds): {}", all.len()).unwrap();
    for line in &all {
        writeln!(o, "{line}").unwrap();
    }
    // Per single kind, leave out the pairs where nothing constrains one definition.
    for kind in Kind::ALL {
        let lines = effective(&names, analysis.effective(&[kind]));
        let trivial = format!(
            ": unconstrained items=1 out=unconstrained in=unconstrained {0}=unconstrained \
             out({0})=unconstrained",
            kind.keyword()
        );
        // The one definition may also be open to a usage, with unconstrained facets too.
        let usages: Vec<_> = Usage::ALL
            .iter()
            .map(|u| {
                format!(
                    "{trivial} out({0})=unconstrained in({0})=unconstrained",
                    u.keyword()
                )
            })
            .collect();
        let shown: Vec<_> = lines
            .iter()
            .filter(|l| !l.ends_with(&trivial) && !usages.iter().any(|u| l.ends_with(u)))
            .collect();
        writeln!(
            o,
            "\neffective({}): {} pairs, {} not of the form `{}`:",
            kind.keyword(),
            lines.len(),
            shown.len(),
            trivial.trim_start_matches(": ")
        )
        .unwrap();
        for line in shown {
            writeln!(o, "{line}").unwrap();
        }
    }
    out
}

/// The sorted error and warning texts, as `Display` prints them.
pub fn messages(analysis: &Analysis) -> String {
    let mut out = String::new();
    for (title, items) in [
        ("errors", &analysis.errors),
        ("warnings", &analysis.warnings),
    ] {
        let mut items: Vec<_> = items.iter().map(|d| normalize(&d.to_string())).collect();
        items.sort();
        writeln!(out, "{title}: {}", items.len()).unwrap();
        for item in items {
            writeln!(out, "  {item}").unwrap();
        }
    }
    out
}

/// Snapshot file names the cases expect, e.g. `snapshots__forbid@lint.structured.snap`.
pub fn expected_snapshots(cases: &[Case]) -> BTreeSet<String> {
    cases
        .iter()
        .flat_map(|c| {
            ["structured", "messages"].map(|kind| format!("snapshots__{}.{kind}.snap", c.name))
        })
        .collect()
}

pub fn snapshot_dir() -> PathBuf {
    manifest_dir().join("tests/snapshots")
}

pub fn relative(path: &Path) -> String {
    normalize(&path.display().to_string())
}
