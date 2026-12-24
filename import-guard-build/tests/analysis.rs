//! Each diagnostic is checked as the text `check` prints for it.
use import_guard_build::{CfgOptions, Diagnostic};
use std::path::Path;

fn text(diagnostics: Vec<Diagnostic>) -> Vec<String> {
    diagnostics.iter().map(ToString::to_string).collect()
}

fn analyze(root: &Path, cfg: &CfgOptions) -> Vec<String> {
    text(import_guard_build::analyze(root, cfg))
}

fn analyze_with_warnings(root: &Path, cfg: &CfgOptions) -> (Vec<String>, Vec<String>) {
    let (errors, warnings) = import_guard_build::analyze_with_warnings(root, cfg);
    (text(errors), text(warnings))
}

#[test]
fn directions() {
    let issues = analyze(
        std::path::Path::new("tests/sample/lib.rs"),
        &Default::default(),
    );
    for s in &issues {
        println!("{s}");
    }
    assert_eq!(issues.len(), 6);
    for owner in ["leak", "restricted"] {
        assert!(issues.iter().any(|e| e.contains(&format!(
            "crate::{owner} -> crate::data::Value violates incoming"
        ))));
    }
    for (kind, n) in [("incoming", 4), ("outgoing", 2)] {
        assert_eq!(issues.iter().filter(|s| s.contains(kind)).count(), n);
    }
}

fn extended(native: bool) -> Vec<String> {
    let mut env = vec![("CARGO_CFG_TEST".to_owned(), String::new())];
    if native {
        env.push(("CARGO_CFG_FEATURE".into(), "a,native".into()));
        env.push(("CARGO_CFG_TARGET_OS".into(), "linux".into()));
    }
    analyze(
        std::path::Path::new("tests/extended/lib.rs"),
        &import_guard_build::cargo_cfg(env),
    )
}

#[test]
fn inheritance_items_and_imports() {
    let issues = extended(false);
    let report = issues.join("\n");
    for expected in [
        "::std::io::stdout",
        "::println",
        "::tokio::task",
        "::tokio::time",
        "::tokio::time::sleep",
        "crate::model::Widget::new",
        "violates incoming",
        "crate::leak -> crate::layer::child::Data violates incoming",
        "crate::limited -> crate::layer::child::internal",
        "crate::foreign -> ::tokio::task",
    ] {
        assert!(report.contains(expected), "{expected} missing:\n{report}");
    }
    assert!(report.contains("::image::ImageReader::new") && report.contains("::std::fs::read"));
    assert_eq!(issues.len(), 12, "{report}");
}
#[test]
fn cargo_conditions() {
    let off = extended(false);
    let enabled = extended(true);
    let diff = enabled
        .iter()
        .filter(|s| !off.contains(s))
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        diff.contains("model::run") && diff.contains("model::N"),
        "{diff}"
    );
    assert_eq!(enabled.len(), off.len() + 2);
}

#[test]
fn glob_and_false_positives() {
    let (errors, warnings) = analyze_with_warnings(
        std::path::Path::new("tests/glob/lib.rs"),
        &Default::default(),
    );
    let report = errors.join("\n");
    assert_eq!(errors.len(), 5, "{report}");
    for expected in [
        "ui::widget -> ::std::println",
        "ui::page::widget -> ::std::println",
        "ui::page::widget -> ::std::dbg",
        "ui::page::focus_state -> crate::ui::page::widget::A::new",
        "ui -> ::image::Decoder",
    ] {
        assert!(report.contains(expected), "{expected} missing: {report}");
    }
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings
            .iter()
            .any(|w| w.starts_with("unused_allow: ")
                && w.contains("lib.rs:3: unused allow(::unused)"))
    );
    // ui declares allow_only(crate::domain), but the fixture has no such module.
    assert!(
        warnings
            .iter()
            .any(|w| w.starts_with("unknown_target: ") && w.contains("crate::domain")),
        "{warnings:?}"
    );
}

fn lints(root: &str, features: &str) -> (Vec<String>, String) {
    let cfg = import_guard_build::cargo_cfg([("CARGO_CFG_FEATURE".into(), features.into())]);
    let analysis = import_guard_build::inspect(std::path::Path::new(root), &cfg);
    // Lints need valid declarations; show why when they are not.
    assert!(analysis.valid, "{:?}", analysis.errors);
    let warnings = text(analysis.warnings);
    let report = warnings.join("\n");
    (warnings, report)
}

#[test]
fn ineffective_rules_are_reported_by_lint() {
    let (warnings, report) = lints("tests/lints/lib.rs", "");
    // Each warning is on the line of its rule or `for`, inside the root arch! of line 2
    // and domain's guard! of line 10.
    for (lint, line, expected) in [
        (
            "ineffective_rule",
            3,
            "outgoing deny(crate::domain) in crate never applies: \
             crate does not check references within its own subtree",
        ),
        (
            "ineffective_rule",
            4,
            "incoming allow_only(crate::ui) in crate",
        ),
        (
            "unmatched_selector",
            6,
            "for(missing) in crate selects no module",
        ),
        (
            "unknown_target",
            11,
            "crate::typo in outgoing deny(crate::typo) of crate::domain",
        ),
        (
            "ineffective_rule",
            12,
            "outgoing deny(crate::domain::inner) in crate::domain",
        ),
        (
            "unknown_target",
            13,
            "crate::domain::User in incoming deny(crate::domain::User) \
             of crate::domain matches no active module",
        ),
        (
            "ineffective_rule",
            14,
            "incoming deny(::std) in crate::domain never applies: \
             incoming rules match local modules",
        ),
        (
            "ineffective_rule",
            15,
            "incoming(fn) allow_only(::std) in crate::domain",
        ),
        (
            "ineffective_rule",
            5,
            "outgoing default(local, deny) in crate never applies: \
             crate does not check references within its own subtree",
        ),
        ("unknown_target", 18, "exact(crate::app::Missing::new)"),
        ("unknown_target", 19, "crate::extra"),
        (
            "redundant_rule",
            21,
            "incoming(enum, struct) deny(crate::app::**, crate::ui) \
             in crate::domain repeats incoming(struct, enum) deny(crate::ui, crate::app)",
        ),
        (
            "ineffective_rule",
            31,
            "acyclic() in crate::ui::leaf never applies",
        ),
    ] {
        let found = warnings.iter().any(|w| {
            w.starts_with(&format!("{lint}: "))
                && w.contains(&format!("tests/lints/lib.rs:{line}: {expected}"))
        });
        assert!(found, "{lint} {expected} missing:\n{report}");
    }
    assert_eq!(warnings.len(), 13, "{report}");
    // Root rules on external paths are valid, allow_only rules with disjoint targets add
    // up, and other macros are not declarations: an unrelated alias in the same group, a
    // rename in a sibling module, or one shadowed by another crate's architecture.
    for absent in [
        "::std::fs",
        "allow_only(::std) in crate ",
        "default(external, deny) in crate",
        "allow_only() in crate",
        "allow_only(crate::app, ::std)",
        "nowhere",
        "elsewhere",
        "unrelated",
    ] {
        assert!(!report.contains(absent), "{absent}:\n{report}");
    }
    // A target defined under cfg is unknown only while the cfg is off.
    let (_, enabled) = lints("tests/lints/lib.rs", "extra");
    assert!(!enabled.contains("crate::extra"), "{enabled}");
}

#[test]
fn healthy_declarations_have_no_warnings() {
    let root = std::path::Path::new("tests/healthy/lib.rs");
    let (errors, warnings) = analyze_with_warnings(root, &Default::default());
    assert!(errors.is_empty(), "{errors:?}");
    assert!(warnings.is_empty(), "{warnings:?}");
    import_guard_build::check_strict(root);
    // The allow_only enabled by the feature widens the module's allowed paths.
    let (warnings, _) = lints("tests/healthy/lib.rs", "strict");
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn crates_without_active_declarations_are_reported() {
    let (warnings, _) = lints("tests/undeclared/lib.rs", "");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].starts_with("no_declarations: tests/undeclared/lib.rs:"),
        "{warnings:?}"
    );
    let (warnings, _) = lints("tests/undeclared/lib.rs", "rules");
    assert!(warnings.is_empty(), "{warnings:?}");
    // A declaration that fails to parse is an error, not a missing declaration.
    let (errors, warnings) = analyze_with_warnings(
        std::path::Path::new("tests/unparsed/lib.rs"),
        &Default::default(),
    );
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn module_choices_and_precedence() {
    let errors = analyze(
        std::path::Path::new("tests/choices/lib.rs"),
        &Default::default(),
    );
    let report = errors.join("\n");
    assert_eq!(errors.len(), 5, "{report}");
    for expected in [
        "stores -> ::image::Reader",
        "stores::terminal_image -> ::image::Reader",
        "widgets -> ::image::Reader",
        "stores::widget -> ::std::println",
        "widgets::ui::panel -> ::std::println",
    ] {
        assert!(report.contains(expected), "{expected} missing: {report}");
    }
}

#[test]
fn embedded_paths_and_test_exclusions() {
    let root = std::path::Path::new("tests/embedded/lib.rs");
    let errors = analyze(root, &Default::default());
    let report = errors.join("\n");
    assert_eq!(errors.len(), 9, "{report}");
    for (path, n) in [
        ("::std::fs::metadata", 3),
        ("::std::fs::read", 3),
        ("::println", 1),
        ("crate::stores::T", 1),
        ("crate::stores::probe_default", 1),
    ] {
        let reference = format!("{path} violates");
        assert_eq!(report.matches(&reference).count(), n, "{report}");
    }
}

#[test]
fn strict_mode_rejects_unused_allow() {
    let root = std::path::Path::new("tests/strict/lib.rs");
    import_guard_build::check(root);
    assert!(std::panic::catch_unwind(|| import_guard_build::check_strict(root)).is_err());
}

#[test]
fn declaration_conflicts_are_reported_without_references() {
    let errors = analyze(
        std::path::Path::new("tests/conflicts/lib.rs"),
        &Default::default(),
    );
    assert_eq!(errors.len(), 4, "{errors:?}");
    assert!(
        errors
            .iter()
            .all(|e| e.contains("ambiguous architecture rules"))
    );
    let report = errors.join("\n");
    assert_eq!(report.matches("(equivalent)").count(), 3, "{report}");
    assert!(
        report.contains("incomparable")
            && report.contains("overlapping path: crate::components::widget"),
        "{report}"
    );
}

#[test]
fn defaults_follow_explicit_rules_and_inherit_by_domain() {
    let root = std::path::Path::new("tests/defaults/lib.rs");
    let (errors, warnings) = analyze_with_warnings(root, &Default::default());
    let report = errors.join("\n");
    for expected in [
        "crate::open -> crate::b::B violates outgoing",
        "crate::open -> ::std::fs::read violates outgoing",
        // allow_only(a) with allow_only(b) or allow(b) allows both, in any order.
        "crate::either -> crate::c::C violates outgoing",
        "crate::mixed -> crate::c::C violates outgoing",
        // The child's own local default wins; it has no external one, so the parent's applies.
        "crate::parent::child -> crate::c::C violates outgoing",
        "crate::parent::child -> ::tokio::task violates outgoing",
        "crate::parent -> crate::a::A violates outgoing",
        "crate::user::nested -> crate::guarded::G violates incoming(struct)",
        "crate::stranger -> crate::guarded::f violates incoming default(local, deny) at",
        "crate::sealed -> crate::b::B violates outgoing",
        "crate::sealed -> ::std::fs::read violates outgoing",
    ] {
        assert!(report.contains(expected), "{expected} missing:\n{report}");
    }
    // allow(...) still lifts the empty allow_only() denial for both kinds of path.
    for allowed in [
        "crate::sealed -> crate::a::A",
        "crate::sealed -> ::std::fmt",
    ] {
        assert!(!report.contains(allowed), "{allowed}:\n{report}");
    }
    assert_eq!(errors.len(), 11, "{report}");
    // Defaults never count as unused allows or unknown targets.
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn empty_allow_only_at_the_root_denies_every_external_path() {
    let root = std::path::Path::new("tests/sealed/lib.rs");
    let (errors, warnings) = analyze_with_warnings(root, &Default::default());
    let report = errors.join("\n");
    // Local paths never leave the crate root; external ones always do.
    assert!(
        report.contains("crate -> ::std::fmt violates outgoing"),
        "{report}"
    );
    assert!(
        report.contains("crate::a -> ::std::fs::read violates outgoing"),
        "{report}"
    );
    assert_eq!(errors.len(), 2, "{report}");
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn conflicting_defaults_are_declaration_errors_without_references() {
    let cfg = import_guard_build::cargo_cfg([("CARGO_CFG_FEATURE".into(), "conflict".into())]);
    let errors = analyze(std::path::Path::new("tests/defaults/lib.rs"), &cfg);
    let report = errors.join("\n");
    assert_eq!(errors.len(), 4, "{report}");
    assert!(
        errors.iter().all(|e| e.contains("conflicting defaults")),
        "{report}"
    );
    for expected in [
        // Empty outgoing allow_only() also denies external paths by default.
        "crate::emptied outgoing: conflicting defaults for external paths: \
         allow_only() at",
        // Separate invocations: allow_only's deny default against an explicit allow.
        "crate::conflicting outgoing: conflicting defaults for local paths: \
         allow_only(crate::a) at",
        "default(local, allow) at",
        // Per incoming kind, with no definition of that kind present.
        "crate::conflicting incoming(enum): conflicting defaults for local paths",
        // A for(...) selector and the module's own declaration.
        "crate::selected::inner outgoing: conflicting defaults for external paths",
    ] {
        assert!(report.contains(expected), "{expected} missing:\n{report}");
    }
}

#[test]
fn narrower_targets_override_broader_ones_in_both_directions() {
    let errors = analyze(
        std::path::Path::new("tests/specificity/lib.rs"),
        &Default::default(),
    );
    assert_eq!(errors.len(), 4, "{errors:?}");
    let report = errors.join("\n");
    for path in [
        "::std::string::String::new",
        "::std::fs::read",
        "::ratatui::Frame",
        "::lib::ui::sub::widget::Denied",
    ] {
        assert!(report.contains(path), "{report}");
    }
    // Two allow_only rules allow the union of their targets.
    assert!(!report.contains("combined"), "{report}");
}

#[test]
fn cycles_require_a_return_path_inside_the_selected_subtree() {
    let root = std::path::Path::new("tests/cycles/lib.rs");
    assert!(analyze(root, &Default::default()).is_empty());
    let cfg = import_guard_build::cargo_cfg([("CARGO_CFG_FEATURE".into(), "cycle".into())]);
    let errors = analyze(root, &cfg);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("crate::ui::app -> crate::ui::issue -> crate::ui::request -> crate::ui::app violates acyclic()"),"{errors:?}");
    assert_eq!(errors[0].matches("lib.rs:").count(), 4);
}

#[test]
fn transitive_paths_are_shortest_and_include_reexports() {
    let root = std::path::Path::new("tests/transitive/lib.rs");
    let errors = analyze(root, &Default::default());
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains(
            "crate::entities::child -> crate::vos -> crate::clients::api::Client \
             violates outgoing deny_transitive(crate::clients, exact(crate::store::Secret)) at"
        ),
        "{errors:?}"
    );
    assert_eq!(errors[0].matches("lib.rs:").count(), 3);
    let cfg = import_guard_build::cargo_cfg([("CARGO_CFG_FEATURE".into(), "direct,secret".into())]);
    let errors = analyze(root, &cfg);
    assert_eq!(errors.len(), 2, "{errors:?}");
    let report = errors.join("\n");
    assert!(
        report.contains(
            "crate::entities::child -> crate::clients::api::Client violates outgoing deny_transitive"
        ),
        "{report}"
    );
    // The path ends with the definition the rule matched.
    assert!(
        report.contains("crate::vos -> crate::store::Secret violates outgoing deny_transitive"),
        "{report}"
    );
}

#[test]
fn classify_incoming_references_by_definition() {
    let errors = analyze(
        std::path::Path::new("tests/kinds/lib.rs"),
        &Default::default(),
    );
    let report = errors.join("\n");
    for expected in [
        "blocked -> crate::gated::run violates incoming deny(crate::blocked) at",
        "crate -> crate::contracts::ports::Save violates incoming(trait)",
        "caller -> crate::embedded::default_id violates incoming(fn, inherent)",
        "caller -> crate::embedded::Id::new violates incoming(fn, inherent)",
        "ui -> crate::domain::User::new violates incoming(inherent)",
        "ui -> crate::domain::User::save violates incoming(inherent)",
        "ui -> crate::domain::User::LIMIT violates incoming(inherent)",
        "ui -> crate::domain::load violates incoming(fn)",
        "ui -> crate::domain::Repository::get violates incoming(trait)",
        "adapter -> crate::domain::User::new violates incoming(inherent)",
        "adapter -> crate::domain::User violates incoming(struct, enum)",
        "adapter -> crate::domain::Status::Ready violates incoming(struct, enum)",
    ] {
        assert!(report.contains(expected), "missing {expected}\n{report}");
    }
    assert_eq!(
        report
            .matches("Repository violates incoming(trait)")
            .count(),
        2,
        "{report}"
    );
    assert_eq!(
        report
            .matches("adapter -> crate::domain::User violates incoming(struct, enum)")
            .count(),
        2,
        "{report}"
    );
    assert_eq!(errors.len(), 15, "{report}");
}

#[test]
fn forbid_wins_over_every_allow_and_default_below_it() {
    let root = std::path::Path::new("tests/forbid/lib.rs");
    let (errors, warnings) = analyze_with_warnings(root, &Default::default());
    let report = errors.join("\n");
    for expected in [
        // The ancestor's forbid comes ahead of the child's default(allow).
        "crate::app::core -> crate::store::Db violates outgoing \
         forbid(crate::store, ::std::fs, crate::**::secret) at",
        "crate::app::core -> ::std::fs::read violates outgoing forbid(::std::fs::read) at",
        "crate::app::core -> crate::outer::secret::Q violates outgoing \
         forbid(crate::store, ::std::fs, crate::**::secret) at",
        // An ordinary deny keeps its own provenance.
        "crate::app::core -> crate::model::M violates outgoing deny(crate::model) at",
        "crate::plugins -> crate::app::S violates incoming forbid(crate::plugins) at",
        "crate::ui -> crate::app::run violates incoming(fn) forbid(crate::ui) at",
        "crate::parent::child -> crate::store::cache::Hot violates outgoing \
         forbid(crate::store::cache) at",
    ] {
        assert!(report.contains(expected), "{expected} missing:\n{report}");
    }
    // Paths inside app's subtree, the parent's allow and a sibling's allow stay allowed.
    for allowed in [
        "crate::app::vault::secret::K",
        "crate::parent::child -> crate::store::Db",
        "crate::sibling",
        "::std::fmt",
    ] {
        assert!(!report.contains(allowed), "{allowed}:\n{report}");
    }
    assert_eq!(errors.len(), 7, "{report}");
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn forbids_that_cannot_apply_are_reported_by_lint() {
    let (warnings, report) = lints("tests/forbid/lib.rs", "lint");
    for expected in [
        "outgoing forbid(crate::inert::inner) in crate::inert never applies: \
         crate::inert does not check references within its own subtree",
        "incoming forbid(::std) in crate::inert never applies: \
         incoming rules match local modules, never external paths",
    ] {
        assert!(report.contains(expected), "{expected} missing:\n{report}");
    }
    assert_eq!(warnings.len(), 2, "{report}");
}

#[test]
fn allows_overlapping_a_forbid_are_declaration_errors_without_references() {
    let cfg = import_guard_build::cargo_cfg([("CARGO_CFG_FEATURE".into(), "conflict".into())]);
    let errors = analyze(std::path::Path::new("tests/forbid/lib.rs"), &cfg);
    let report = errors.join("\n");
    for expected in [
        // Narrower, in the same layer.
        "crate::clash outgoing: allow(crate::store::cache) at",
        // Equal, from allow_only in a descendant.
        "crate::clash::kid outgoing: allow_only(crate::store) at",
        // A for(...) selector with a relative path, and a broader external allow.
        "crate::clash::kid outgoing: allow(crate::store::cache) at",
        "crate::clash::kid outgoing: allow(::std) at",
        // Partial overlap of globs.
        "crate::clash::kid incoming: allow(crate::**::extra) at",
    ] {
        assert!(report.contains(expected), "{expected} missing:\n{report}");
    }
    let report = format!("{report}\n");
    for expected in [
        "overlaps forbid(crate::store) of crate::clash at",
        "forbidden path: crate::store\n",
        "forbidden path: crate::store::cache\n",
        "overlaps forbid(::std::fs) of crate::clash at",
        "forbidden path: ::std::fs\n",
        "forbidden path: crate::plugins::extra\n",
    ] {
        assert!(report.contains(expected), "{expected} missing:\n{report}");
    }
    // incoming(struct) is independent of incoming, so allow(crate::plugins) is fine there.
    assert!(!report.contains("incoming(struct)"), "{report}");
    // Both declaration sites are shown.
    assert!(
        errors.iter().all(|e| e.matches("lib.rs:").count() == 2),
        "{report}"
    );
    assert_eq!(errors.len(), 5, "{report}");
}
