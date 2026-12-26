//! `diff` compares the answers of two analyses to the same questions.
mod common;

use import_guard_build::{
    Analysis, Cause, Change, Diff, DiffError, Operation, Outcome, Query, Scope, Strength, Subject,
    Verdict, diff, inspect,
};
use std::path::PathBuf;

/// Analyse a source written to a directory of its own.
fn analysis(case: &str, side: &str, source: &str) -> Analysis {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("diff")
        .join(case)
        .join(side);
    std::fs::create_dir_all(&dir).unwrap();
    let root = dir.join("lib.rs");
    std::fs::write(&root, source).unwrap();
    inspect(&root, &Default::default())
}

struct Compared {
    base: Analysis,
    head: Analysis,
    diff: Diff,
}

fn compare(case: &str, base: &str, head: &str) -> Compared {
    let base = analysis(case, "base", base);
    let head = analysis(case, "head", head);
    assert!(base.valid, "{case} base: {:?}", base.errors);
    assert!(head.valid, "{case} head: {:?}", head.errors);
    let diff = diff(&base, &head).unwrap();
    agrees_with_explain(&base, &head, &diff, case);
    Compared { base, head, diff }
}

fn line(change: &Change) -> String {
    let assume = match &change.assume {
        Some(scope) => format!(" as {}", scope.keyword().unwrap()),
        None => String::new(),
    };
    format!(
        "{} -> {}{assume}: {} -> {}",
        change.source,
        change.target,
        change.before.keyword(),
        change.after.keyword()
    )
}

fn lines(causes: &[Cause]) -> Vec<String> {
    let mut lines: Vec<_> = (causes.iter())
        .flat_map(|cause| &cause.changes)
        .map(line)
        .collect();
    lines.sort();
    lines
}

/// The declarations of the rules of each cause: `base => head`.
fn reasons(compared: &Compared, causes: &[Cause]) -> Vec<String> {
    let spell = |analysis: &Analysis, rule: Option<usize>| match rule {
        Some(rule) => analysis.rules[rule].declaration(),
        None => "none".to_owned(),
    };
    (causes.iter())
        .map(|cause| {
            format!(
                "{} => {}",
                spell(&compared.base, cause.base),
                spell(&compared.head, cause.head)
            )
        })
        .collect()
}

/// The strength `explain` gives a question.
fn explained(analysis: &Analysis, change: &Change) -> Option<Strength> {
    // `explain` reads no wildcard, and of several definitions with one path it
    // chooses by itself.
    if change.target.contains('*') {
        return None;
    }
    let explanation = analysis
        .explain(&Query {
            source: change.source.clone(),
            target: change.target.clone(),
            assume: change.assume.iter().cloned().collect(),
        })
        .unwrap();
    if !explanation.also.is_empty() || explanation.kind != change.kind {
        return None;
    }
    let forbidden = explanation.checks.iter().any(|check| {
        matches!(check.verdict, Verdict::Denied(rule)
            if analysis.rules[rule].operation == Operation::Forbid)
    });
    let excused = (explanation.checks.iter())
        .any(|check| matches!(check.without_expects, Some(Verdict::Denied(_))));
    Some(match explanation.decision {
        Outcome::Denied if forbidden => Strength::Forbidden,
        Outcome::Denied => Strength::Denied,
        _ if excused => Strength::Excused,
        _ => Strength::Free,
    })
}

/// Every direct change names the strengths `explain` gives the question in each
/// analysis. Returns how many were compared.
fn agrees_with_explain(base: &Analysis, head: &Analysis, diff: &Diff, context: &str) -> usize {
    let mut compared = 0;
    for cause in diff.loosened.iter().chain(&diff.tightened) {
        if cause.subject != Subject::Direct {
            continue;
        }
        for change in &cause.changes {
            let context = format!("{context}: {}", line(change));
            if let Some(before) = explained(base, change) {
                assert_eq!(before, change.before, "{context} (base)");
                compared += 1;
            }
            if let Some(after) = explained(head, change) {
                assert_eq!(after, change.after, "{context} (head)");
            }
        }
    }
    compared
}

fn unchanged(diff: &Diff) -> bool {
    diff.loosened.is_empty()
        && diff.tightened.is_empty()
        && diff.changed.is_empty()
        && diff.added_modules.is_empty()
        && diff.removed_modules.is_empty()
}

const GUARD: &str = "import_guard::architecture!";

#[test]
fn a_target_dropped_from_a_deny_group_loosens_its_paths() {
    let source = |targets: &str| {
        format!(
            "mod ui {{ {GUARD} {{ outgoing {{ deny({targets}); }} }} pub mod editor {{}} }}
             mod stores {{ pub struct Store; }}"
        )
    };
    let compared = compare(
        "group",
        &source("::web_sys, crate::stores"),
        &source("crate::stores"),
    );
    assert_eq!(
        lines(&compared.diff.loosened),
        [
            "crate::ui -> ::web_sys: denied -> free",
            "crate::ui -> ::web_sys::*: denied -> free",
            "crate::ui::editor -> ::web_sys: denied -> free",
            "crate::ui::editor -> ::web_sys::*: denied -> free",
        ]
    );
    assert_eq!(
        reasons(&compared, &compared.diff.loosened),
        ["outgoing deny(::web_sys, crate::stores) => none"]
    );
    assert!(compared.diff.tightened.is_empty());
}

#[test]
fn a_narrower_for_selector_loosens_the_modules_it_drops() {
    let source = |selector: &str| {
        format!(
            "{GUARD} {{ for({selector}) {{ outgoing {{ deny(crate::net); }} }} }}
             mod a {{ mod state {{}} mod deep {{ mod state {{}} }} }}
             mod net {{ pub fn send() {{}} }}"
        )
    };
    let compared = compare("for", &source("**::state"), &source("*::state"));
    assert_eq!(
        lines(&compared.diff.loosened),
        [
            "crate::a::deep::state -> crate::net: denied -> free",
            "crate::a::deep::state -> crate::net::send: denied -> free",
        ]
    );
    assert!(compared.diff.tightened.is_empty());
}

#[test]
fn a_kind_dropped_from_a_section_loosens_that_kind_only() {
    let source = |kinds: &str| {
        format!(
            "mod stores {{
                 {GUARD} {{ incoming({kinds}) {{ allow_only(crate::app); }} }}
                 pub struct Store;
                 impl Store {{ pub fn new() -> Store {{ Store }} }}
                 pub fn load() {{}}
             }}
             mod app {{}}
             mod ui {{}}"
        )
    };
    let compared = compare("kinds", &source("inherent, fn"), &source("inherent"));
    assert_eq!(
        lines(&compared.diff.loosened),
        [
            "crate -> crate::stores::load: denied -> free",
            "crate::ui -> crate::stores::load: denied -> free",
        ]
    );
    assert_eq!(
        reasons(&compared, &compared.diff.loosened),
        ["incoming(inherent, fn) allow_only(crate::app) => none"]
    );
    assert!(compared.diff.tightened.is_empty());
}

#[test]
fn a_target_added_to_allow_only_loosens_its_users() {
    let source = |users: &str| {
        format!(
            "mod stores {{ {GUARD} {{ incoming {{ allow_only({users}); }} }} pub struct Store; }}
             mod app {{}}
             mod ui {{}}
             mod other {{}}"
        )
    };
    let compared = compare(
        "allow_only",
        &source("crate::app"),
        &source("crate::app, crate::ui"),
    );
    assert_eq!(
        lines(&compared.diff.loosened),
        [
            "crate::ui -> crate::stores: denied -> free",
            "crate::ui -> crate::stores::Store: denied -> free",
        ]
    );
    assert_eq!(
        reasons(&compared, &compared.diff.loosened),
        ["incoming allow_only(crate::app) => incoming allow_only(crate::app, crate::ui)"]
    );
    assert!(compared.diff.tightened.is_empty());
}

#[test]
fn exact_loosens_what_lies_below_the_path() {
    let source = |target: &str| {
        format!(
            "mod ui {{ {GUARD} {{ outgoing {{ deny({target}); }} }} }}
             mod platform {{ pub mod host {{ pub fn call() {{}} }} }}"
        )
    };
    let compared = compare(
        "exact",
        &source("crate::platform::host"),
        &source("exact(crate::platform::host)"),
    );
    assert_eq!(
        lines(&compared.diff.loosened),
        ["crate::ui -> crate::platform::host::call: denied -> free"]
    );
    assert!(compared.diff.tightened.is_empty());
}

#[test]
fn a_default_of_a_child_loosens_local_and_external_paths_alike() {
    let source = |child: &str| {
        format!(
            "mod ui {{
                 {GUARD} {{ outgoing {{ deny(crate::stores, ::std::fs); }} }}
                 pub mod editor {{ {child} fn f() {{ let _ = std::fs::read(\"x\"); }} }}
             }}
             mod stores {{}}"
        )
    };
    let compared = compare(
        "child_default",
        &source(""),
        &source(&format!("{GUARD} {{ outgoing {{ default(allow); }} }}")),
    );
    assert_eq!(
        lines(&compared.diff.loosened),
        [
            "crate::ui::editor -> ::std::fs: denied -> free",
            "crate::ui::editor -> ::std::fs::*: denied -> free",
            "crate::ui::editor -> ::std::fs::read: denied -> free",
            "crate::ui::editor -> crate::stores: denied -> free",
        ]
    );
    assert_eq!(
        reasons(&compared, &compared.diff.loosened),
        ["outgoing deny(crate::stores, ::std::fs) => outgoing default(allow)"]
    );
    assert!(compared.diff.tightened.is_empty());
    assert!(compared.diff.added_modules.is_empty() && compared.diff.removed_modules.is_empty());
}

#[test]
fn a_declaration_behind_a_false_cfg_loosens_all_it_denied() {
    let source = |attribute: &str| {
        format!(
            "mod ui {{ {attribute} {GUARD} {{ outgoing {{ deny(crate::stores); }} }} }}
             mod stores {{ pub struct Store; }}"
        )
    };
    let compared = compare("cfg", &source(""), &source("#[cfg(feature = \"never\")]"));
    assert_eq!(
        lines(&compared.diff.loosened),
        [
            "crate::ui -> crate::stores: denied -> free",
            "crate::ui -> crate::stores::Store: denied -> free",
        ]
    );
    assert_eq!(
        reasons(&compared, &compared.diff.loosened),
        ["outgoing deny(crate::stores) => none"]
    );
}

#[test]
fn a_new_module_is_listed_and_loosens_nothing() {
    let base = format!(
        "mod ui {{ {GUARD} {{ outgoing {{ deny(crate::stores); }} }} }}
         mod stores {{}}"
    );
    let compared = compare(
        "added",
        &base,
        &format!("{base} mod extra {{ mod inner {{}} }}"),
    );
    assert!(compared.diff.loosened.is_empty() && compared.diff.tightened.is_empty());
    assert_eq!(
        compared.diff.added_modules,
        ["crate::extra", "crate::extra::inner"]
    );
    assert!(compared.diff.removed_modules.is_empty());
}

#[test]
fn a_renamed_module_is_removed_and_added() {
    let source = |name: &str| {
        format!(
            "mod ui {{ {GUARD} {{ outgoing {{ deny(crate::{name}); }} }} }}
             mod {name} {{}}"
        )
    };
    let compared = compare("renamed", &source("stores"), &source("state"));
    assert!(compared.diff.loosened.is_empty() && compared.diff.tightened.is_empty());
    assert_eq!(compared.diff.added_modules, ["crate::state"]);
    assert_eq!(compared.diff.removed_modules, ["crate::stores"]);
}

#[test]
fn an_expect_excuses_and_an_allow_frees() {
    let source = |exception: &str| {
        format!(
            "mod ui {{ {GUARD} {{ outgoing {{ deny(crate::stores); {exception} }} }} }}
             mod stores {{ pub struct Store; pub struct Other; }}"
        )
    };
    let denied = source("");
    let excused = source("expect(crate::stores::Store);");
    let freed = source("allow(crate::stores::Store);");
    let compared = compare("expect", &denied, &excused);
    assert_eq!(
        lines(&compared.diff.loosened),
        ["crate::ui -> crate::stores::Store: denied -> excused"]
    );
    assert_eq!(
        reasons(&compared, &compared.diff.loosened),
        ["outgoing deny(crate::stores) => outgoing expect(crate::stores::Store)"]
    );
    let compared = compare("expect_allow", &excused, &freed);
    assert_eq!(
        lines(&compared.diff.loosened),
        ["crate::ui -> crate::stores::Store: excused -> free"]
    );
    assert_eq!(
        reasons(&compared, &compared.diff.loosened),
        ["outgoing expect(crate::stores::Store) => outgoing allow(crate::stores::Store)"]
    );
    // And back: an exception taken away tightens.
    let compared = compare("expect_back", &freed, &denied);
    assert!(compared.diff.loosened.is_empty());
    assert_eq!(
        lines(&compared.diff.tightened),
        ["crate::ui -> crate::stores::Store: free -> denied"]
    );
    assert_eq!(
        reasons(&compared, &compared.diff.tightened),
        ["outgoing allow(crate::stores::Store) => outgoing deny(crate::stores)"]
    );
}

#[test]
fn a_forbid_made_a_deny_is_weaker() {
    let source = |operation: &str| {
        format!(
            "mod ui {{ {GUARD} {{ outgoing {{ {operation}(crate::stores); }} }} }}
             mod stores {{}}"
        )
    };
    let compared = compare("forbid", &source("forbid"), &source("deny"));
    assert_eq!(
        lines(&compared.diff.loosened),
        ["crate::ui -> crate::stores: forbidden -> denied"]
    );
    assert_eq!(
        reasons(&compared, &compared.diff.loosened),
        ["outgoing forbid(crate::stores) => outgoing deny(crate::stores)"]
    );
    assert!(compared.diff.tightened.is_empty());
}

#[test]
fn path_constraints_are_compared_by_their_presence() {
    let source = |entities: &str, app: &str| {
        format!(
            "mod entities {{ {GUARD} {{ {entities} }} }}
             mod clients {{ pub struct Client; }}
             mod app {{ {GUARD} {{ outgoing {{ allow(crate::clients); }} {app} }} mod a {{}} }}"
        )
    };
    let transitive = "outgoing { deny_transitive(crate::clients); }";
    let compared = compare(
        "transitive",
        &source(transitive, "acyclic();"),
        &source("", ""),
    );
    assert_eq!(
        lines(&compared.diff.loosened),
        [
            "crate::app -> crate::app: denied -> free",
            "crate::entities -> crate::clients: denied -> free",
        ]
    );
    let subjects: Vec<_> = (compared.diff.loosened.iter())
        .map(|cause| (cause.subject, cause.changes[0].source.as_str()))
        .collect();
    assert!(subjects.contains(&(Subject::Acyclic, "crate::app")));
    assert!(subjects.contains(&(Subject::Transitive, "crate::entities")));
    assert!(compared.diff.tightened.is_empty() && compared.diff.changed.is_empty());

    // A depth is neither weaker nor stronger.
    let compared = compare(
        "depth",
        &source(transitive, "acyclic();"),
        &source(transitive, "acyclic(depth = 1);"),
    );
    assert!(compared.diff.loosened.is_empty() && compared.diff.tightened.is_empty());
    let [reshaped] = &compared.diff.changed[..] else {
        panic!("{:?}", compared.diff.changed);
    };
    assert_eq!(reshaped.owner, "crate::app");
    assert_eq!(
        compared.base.rules[reshaped.base[0]].declaration(),
        "acyclic()"
    );
    assert_eq!(
        compared.head.rules[reshaped.head[0]].declaration(),
        "acyclic(depth = 1)"
    );
}

#[test]
fn rules_rewritten_to_deny_the_same_loosen_nothing() {
    let source = |rules: &str| {
        format!(
            "mod ui {{ {GUARD} {{ outgoing {{ {rules} }} }} }}
             mod a {{}} mod b {{}} mod c {{}}"
        )
    };
    let compared = compare(
        "rewritten",
        &source("deny(crate::a, crate::b);"),
        &source("allow_only(crate::c);"),
    );
    assert!(compared.diff.loosened.is_empty(), "{:?}", compared.diff);
}

#[test]
fn a_second_denial_taken_away_changes_nothing() {
    let source = |incoming: &str| {
        format!(
            "mod ui {{ {GUARD} {{ outgoing {{ deny(crate::stores); }} }} }}
             mod stores {{ {incoming} pub struct Store; }}"
        )
    };
    let compared = compare(
        "redundant",
        &source(&format!("{GUARD} {{ incoming {{ deny(crate::ui); }} }}")),
        &source(""),
    );
    assert!(unchanged(&compared.diff), "{:?}", compared.diff);
}

#[test]
fn a_new_denial_tightens_only() {
    let source = |rules: &str| {
        format!(
            "mod ui {{ {GUARD} {{ outgoing {{ {rules} }} }} }}
             mod stores {{}} mod net {{}}"
        )
    };
    let compared = compare(
        "tightened",
        &source("deny(crate::stores);"),
        &source("deny(crate::stores); deny(crate::net);"),
    );
    assert!(compared.diff.loosened.is_empty());
    assert_eq!(
        lines(&compared.diff.tightened),
        ["crate::ui -> crate::net: free -> denied"]
    );
    assert_eq!(
        reasons(&compared, &compared.diff.tightened),
        ["none => outgoing deny(crate::net)"]
    );
}

#[test]
fn a_usage_rule_changes_the_assumed_question_only() {
    let source = |rules: &str| {
        format!(
            "mod stores {{
                 {GUARD} {{ {rules} }}
                 pub struct Store;
                 pub trait Load {{}}
             }}
             mod ui {{}}"
        )
    };
    let compared = compare(
        "usage",
        &source("incoming(construct) { deny(crate::ui); }"),
        &source(""),
    );
    assert_eq!(
        lines(&compared.diff.loosened),
        ["crate::ui -> crate::stores::Store as construct: denied -> free"]
    );
    assert_eq!(
        compared.diff.loosened[0].changes[0].assume,
        Some(Scope::parse("construct").unwrap())
    );
    // A plain question that changes the same way stands for the assumed one.
    let compared = compare(
        "usage_plain",
        &source("incoming { deny(crate::ui); }"),
        &source(""),
    );
    assert!(
        lines(&compared.diff.loosened)
            .iter()
            .all(|line| !line.contains(" as ")),
        "{:?}",
        compared.diff.loosened
    );
}

#[test]
fn a_deep_rule_changes_the_question_written_through_the_module() {
    let source = |rules: &str| {
        format!(
            "mod domain {{
                 {GUARD} {{ {rules} }}
                 pub mod internal {{ pub struct User; }}
             }}
             mod ui {{}}"
        )
    };
    let compared = compare(
        "deep",
        &source("incoming(deep) { deny(crate::ui); }"),
        &source(""),
    );
    assert_eq!(
        lines(&compared.diff.loosened),
        [
            "crate::ui -> crate::domain::internal as deep: denied -> free",
            "crate::ui -> crate::domain::internal::User as deep: denied -> free",
        ]
    );
}

#[test]
fn invalid_declarations_are_not_compared() {
    let valid = format!("mod a {{ {GUARD} {{ outgoing {{ deny(crate::b); }} }} }} mod b {{}}");
    let invalid = format!("mod a {{ {GUARD} {{ outgoing {{ deny(); }} nonsense }} }} mod b {{}}");
    let valid = analysis("invalid", "valid", &valid);
    let invalid = analysis("invalid", "invalid", &invalid);
    assert!(valid.valid && !invalid.valid);
    assert_eq!(diff(&invalid, &valid).err(), Some(DiffError::InvalidBase));
    assert_eq!(diff(&valid, &invalid).err(), Some(DiffError::InvalidHead));
}

#[test]
fn every_fixture_equals_itself_and_its_variants_agree_with_explain() {
    let cases = common::cases();
    let fixture = |case: &common::Case| case.name.split('@').next().unwrap().to_owned();
    let (mut same, mut compared) = (0, 0);
    for case in &cases {
        let analysis = case.inspect();
        if !analysis.valid {
            continue;
        }
        let diff = diff(&analysis, &analysis).unwrap();
        assert!(unchanged(&diff), "{}: {diff:?}", case.name);
        same += 1;
        // The same source under another configuration: declarations, modules and
        // definitions that differ by cfg.
        for other in &cases {
            if fixture(other) != fixture(case) || other.name == case.name {
                continue;
            }
            let head = other.inspect();
            if !head.valid {
                continue;
            }
            let diff = import_guard_build::diff(&analysis, &head).unwrap();
            let context = format!("{} -> {}", case.name, other.name);
            compared += agrees_with_explain(&analysis, &head, &diff, &context);
        }
    }
    assert!(same > 20, "{same}");
    assert!(compared > 20, "{compared}");
}
