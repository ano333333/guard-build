//! The structured API used by cargo-import-guard shares decisions with `analyze`.
use import_guard_build::{
    Analysis, Direction, EffectivePair, Kind, Operation, Status, Verdict, analyze_with_warnings,
    inspect,
};
use std::path::Path;

fn load(root: &str) -> Analysis {
    inspect(Path::new(root), &Default::default())
}

fn pair<'a>(pairs: &'a [EffectivePair], source: &str, target: &str) -> &'a EffectivePair {
    pairs
        .iter()
        .find(|p| p.source == source && p.target == target)
        .unwrap_or_else(|| panic!("no pair {source} -> {target}"))
}

#[test]
fn structured_results_match_string_diagnostics() {
    for root in [
        "tests/sample/lib.rs",
        "tests/kinds/lib.rs",
        "tests/glob/lib.rs",
        "tests/transitive/lib.rs",
        "tests/conflicts/lib.rs",
    ] {
        let analysis = load(root);
        let (errors, warnings) = analyze_with_warnings(Path::new(root), &Default::default());
        assert_eq!(analysis.errors, errors, "{root}");
        assert_eq!(analysis.warnings, warnings, "{root}");
        if analysis.valid {
            // Every direct violation is reported once per rejected check.
            let denied = analysis
                .references
                .iter()
                .flat_map(|r| &r.checks)
                .filter(|c| matches!(c.verdict, Verdict::Denied(_)))
                .count();
            assert_eq!(denied + analysis.paths.len(), errors.len(), "{root}");
        }
    }
}

#[test]
fn rules_keep_selectors_and_usage() {
    let analysis = load("tests/glob/lib.rs");
    let unused = analysis
        .rules
        .iter()
        .find(|r| r.targets.iter().any(|t| t.path == "::unused"))
        .unwrap();
    assert_eq!(unused.operation, Operation::Allow);
    assert_eq!((unused.decisions, unused.violations), (0, 0));
    let focus = analysis
        .blocks
        .iter()
        .find(|b| b.selector.as_deref() == Some("**::focus_state"))
        .unwrap();
    assert_eq!(focus.module, "crate::ui");
    assert_eq!(focus.selected, ["crate::ui::page::focus_state"]);
    // self and super resolve from each selected module.
    let rule = analysis
        .rules
        .iter()
        .find(|r| r.owner == "crate::ui::page::focus_state")
        .unwrap();
    assert_eq!(
        rule.targets[0].to_string(),
        "exact(crate::ui::page::widget::*::new)"
    );
    assert_eq!(rule.violations, 1);
}

#[test]
fn effective_pairs_combine_kinds_and_directions() {
    let analysis = load("tests/kinds/lib.rs");
    let pairs = analysis.effective(&[]);
    let ui = pair(&pairs, "crate::ui", "crate::domain");
    assert_eq!(ui.status, Status::Mixed);
    let kind = |p: &EffectivePair, k| p.kinds.iter().find(|(x, _)| *x == k).unwrap().1.status;
    assert_eq!(kind(ui, Kind::Impl), Status::Denied);
    assert_eq!(kind(ui, Kind::Trait), Status::Denied);
    assert_eq!(kind(ui, Kind::Struct), Status::Unconstrained);
    assert_eq!(
        pair(&pairs, "crate::service", "crate::domain").status,
        Status::PartlyAllowed
    );
    // A kind-specific allow cannot lift a plain incoming deny.
    let gated = pair(&pairs, "crate::blocked", "crate::gated");
    assert_eq!(gated.status, Status::Denied);
    assert_eq!(kind(gated, Kind::Function), Status::Allowed);
    // Unused pairs are evaluated too.
    assert_eq!(
        pair(&pairs, "crate::caller", "crate::domain").status,
        Status::Mixed
    );

    let structs = analysis.effective(&[Kind::Struct]);
    assert_eq!(
        pair(&structs, "crate::ui", "crate::domain").status,
        Status::Unconstrained
    );
    assert_eq!(
        pair(&structs, "crate::adapter", "crate::domain").status,
        Status::Denied
    );
    // No struct in gated: a hypothetical definition of that kind is evaluated.
    let hypothetical = pair(&structs, "crate::blocked", "crate::gated");
    assert_eq!(
        (hypothetical.status, hypothetical.items),
        (Status::Denied, 1)
    );
    assert!(structs.iter().all(|p| !p.external));
}

#[test]
fn effective_external_groups_follow_specificity() {
    let analysis = load("tests/specificity/lib.rs");
    let pairs = analysis.effective(&[]);
    assert_eq!(
        analysis.external_group("::std::string::String"),
        "::std::string"
    );
    assert_eq!(analysis.external_group("::ratatui::Frame"), "::ratatui");
    let example = |target| pair(&pairs, "crate::example", target).status;
    assert_eq!(example("::std"), Status::Denied);
    assert_eq!(example("::std::string"), Status::Allowed);
    assert_eq!(example("::std::string::String::new"), Status::Denied);
    assert_eq!(example("::ratatui"), Status::Unconstrained);
    let limited = pair(&pairs, "crate::limited", "::ratatui");
    assert_eq!(limited.status, Status::Denied);
    assert_eq!(limited.incoming.status, Status::Unconstrained);
    // allow(::lib::*::widget) is narrower than deny(::lib::**::widget).
    assert_eq!(pair(&pairs, "crate::glob", "::lib").status, Status::Mixed);
    assert_eq!(
        pair(&pairs, "crate::intersection", "::std").status,
        Status::Allowed
    );
}

#[test]
fn transitive_constraints_are_separate_from_direct_decisions() {
    let analysis = load("tests/transitive/lib.rs");
    let rule = analysis
        .rules
        .iter()
        .find(|r| r.operation == Operation::DenyTransitive && r.owner == "crate::entities")
        .unwrap();
    assert_eq!(
        analysis.blocks[rule.block].selector.as_deref(),
        Some("entities")
    );
    assert_eq!(rule.directions, [Direction::Outgoing]);
    assert_eq!(rule.violations, 1);
    assert_eq!(analysis.paths.len(), 1);
    assert_eq!(
        analysis.paths[0].path,
        [
            "crate::entities::child",
            "crate::vos",
            "crate::clients::api"
        ]
    );
    let pairs = analysis.effective(&[]);
    let direct = pair(&pairs, "crate::entities::child", "crate::clients::api");
    assert_eq!(direct.status, Status::Unconstrained);
    assert_eq!(direct.transitive, [rule.id]);
    // Only Secret is covered in store; the module pair still carries the constraint.
    assert_eq!(
        pair(&pairs, "crate::entities", "crate::store").transitive,
        [rule.id]
    );
    assert!(
        pair(&pairs, "crate::vos", "crate::clients::api")
            .transitive
            .is_empty()
    );
    assert_eq!(
        pair(&pairs, "crate::entities::child", "crate::vos").status,
        Status::Allowed
    );
}

#[test]
fn every_rule_matching_a_reference_counts_as_matched() {
    let analysis = load("tests/matched/lib.rs");
    let matched = |path: &str| {
        analysis
            .rules
            .iter()
            .find(|r| r.targets[0].path == path)
            .unwrap()
            .matched
    };
    // Both allows match ::std::fs::read, though only one decides it.
    assert!(matched("::std::fs") && matched("::std::fs::read"));
    // The broad deny matched but was overridden; the write deny never matched.
    assert!(matched("::std") && !matched("::std::fs::write"));
    assert!(analysis.warnings.is_empty(), "{:?}", analysis.warnings);
}

#[test]
fn invalid_declarations_keep_references_without_decisions() {
    let analysis = load("tests/conflicts/lib.rs");
    assert!(!analysis.valid);
    assert!(analysis.rules.iter().all(|r| !r.matched));
    assert!(analysis.references.iter().all(|r| r.checks.is_empty()));
    assert!(analysis.effective(&[]).is_empty());
}
