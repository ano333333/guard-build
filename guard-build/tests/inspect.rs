//! The structured API used by cargo-import-guard shares decisions with `analyze`.
use import_guard_build::{
    Action, Analysis, Direction, Domain, EffectivePair, Kind, OTHER_CRATES, Operation, Side,
    Status, Verdict, analyze_with_warnings, inspect,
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
        "tests/defaults/lib.rs",
        "tests/forbid/lib.rs",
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
    assert_eq!(focus.selectors, ["**::focus_state"]);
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
    assert_eq!(kind(ui, Kind::Inherent), Status::Denied);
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
        (hypothetical.status, hypothetical.count),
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
    for group in ["::std", "::image", "::tokio"] {
        assert_eq!(
            pair(&pairs, "crate::combined", group).status,
            Status::Allowed
        );
    }
    // allow_only(::std, ...) denies other external crates by default.
    assert_eq!(
        pair(&pairs, "crate::combined", OTHER_CRATES).status,
        Status::Denied
    );
}

#[test]
fn defaults_are_public_rules_and_decide_unreferenced_pairs() {
    let analysis = load("tests/defaults/lib.rs");
    assert!(analysis.valid, "{:?}", analysis.errors);
    let default = |owner: &str| {
        analysis
            .rules
            .iter()
            .find(|r| r.owner == owner && matches!(r.operation, Operation::Default(_)))
            .unwrap()
    };
    let parent = default("crate::parent");
    assert_eq!(parent.operation, Operation::Default(Action::Deny));
    assert_eq!(parent.domains, [Domain::Local, Domain::External]);
    assert_eq!(parent.arguments(), "deny");
    assert!(parent.targets.is_empty());
    // incoming has no external domain.
    let guarded = default("crate::guarded");
    assert_eq!(guarded.domains, [Domain::Local]);
    assert_eq!(guarded.arguments(), "local, deny");
    // allow_only keeps its identity and reports the default it implies.
    let either = analysis
        .references
        .iter()
        .find(|r| r.source == "crate::either" && r.item == "crate::c::C")
        .unwrap();
    let Verdict::Denied(id) = either.checks[0].verdict else {
        panic!("{either:?}")
    };
    assert_eq!(analysis.rules[id].operation, Operation::AllowOnly);
    assert_eq!(analysis.rules[id].domains, [Domain::Local]);
    // Empty allow_only() covers both domains outgoing, and only the local one incoming.
    let empty = |owner: &str| {
        let rule = analysis
            .rules
            .iter()
            .find(|r| r.owner == owner && r.operation == Operation::AllowOnly)
            .unwrap();
        assert!(rule.targets.is_empty());
        rule.domains.clone()
    };
    assert_eq!(empty("crate::sealed"), [Domain::Local, Domain::External]);
    assert_eq!(empty("crate::closed"), [Domain::Local]);

    let pairs = analysis.effective(&[]);
    let status = |source, target| pair(&pairs, source, target).status;
    // No reference exists for any of these pairs.
    assert_eq!(status("crate::open", "crate::c"), Status::Denied);
    assert_eq!(status("crate::open", OTHER_CRATES), Status::Allowed);
    assert_eq!(status("crate::parent::child", OTHER_CRATES), Status::Denied);
    assert_eq!(status("crate::parent::free", OTHER_CRATES), Status::Allowed);
    assert_eq!(status("crate::either", OTHER_CRATES), Status::Unconstrained);
    assert_eq!(status("crate::c", "crate::guarded"), Status::Denied);
    assert_eq!(status("crate::sealed", OTHER_CRATES), Status::Denied);
    assert_eq!(status("crate::sealed", "crate::c"), Status::Denied);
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
    assert_eq!(rule.directions, [Direction::OUTGOING]);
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
fn forbid_is_a_public_rule_that_decides_ahead_of_defaults() {
    let analysis = load("tests/forbid/lib.rs");
    assert!(analysis.valid, "{:?}", analysis.errors);
    let forbid = |owner: &str, dir: Direction| {
        analysis
            .rules
            .iter()
            .find(|r| {
                r.owner == owner
                    && r.operation == Operation::Forbid
                    && r.directions == [dir.clone()]
            })
            .unwrap()
    };
    let app = forbid("crate::app", Direction::OUTGOING);
    assert_eq!(app.operation.keyword(), "forbid");
    assert_eq!(
        app.arguments(),
        "crate::store, ::std::fs, crate::**::secret"
    );
    assert!(app.domains.is_empty() && app.operation.default_action().is_none());
    // Db and Q. read is decided by core's own nearer forbid, yet app's still matched it.
    assert_eq!((app.decisions, app.violations), (2, 2));
    let core = forbid("crate::app::core", Direction::OUTGOING);
    assert_eq!(
        (core.decisions, core.violations, core.matched),
        (1, 1, true)
    );
    assert!(app.matched);
    let check = |source: &str, item: &str| {
        analysis
            .references
            .iter()
            .find(|r| r.source == source && r.item == item)
            .unwrap()
            .checks[0]
            .verdict
    };
    assert_eq!(
        check("crate::app::core", "crate::store::Db"),
        Verdict::Denied(app.id)
    );
    assert_eq!(
        check("crate::app::core", "::std::fs::read"),
        Verdict::Denied(core.id)
    );
    let fn_forbid = forbid(
        "crate::app",
        Direction::kind(Side::Incoming, Kind::Function),
    );
    assert_eq!(fn_forbid.violations, 1);

    let pairs = analysis.effective(&[]);
    let core_store = pair(&pairs, "crate::app::core", "crate::store");
    assert_eq!(core_store.status, Status::Denied);
    assert_eq!(core_store.outgoing.rules, [app.id]);
    // No reference exists for this pair: the forbid still beats core's default(allow).
    assert_eq!(
        pair(&pairs, "crate::app::core", "crate::store::cache").status,
        Status::Denied
    );
    // Inside app's subtree the forbid never applies.
    assert_eq!(
        pair(&pairs, "crate::app::core", "crate::app::vault::secret").status,
        Status::Allowed
    );
    assert_eq!(
        pair(&pairs, "crate::parent::child", "crate::store").status,
        Status::Allowed
    );
}

#[test]
fn invalid_declarations_keep_references_without_decisions() {
    let analysis = load("tests/conflicts/lib.rs");
    assert!(!analysis.valid);
    assert!(analysis.rules.iter().all(|r| !r.matched));
    assert!(analysis.references.iter().all(|r| r.checks.is_empty()));
    assert!(analysis.effective(&[]).is_empty());
}

#[test]
fn blocks_keep_the_written_selector_and_its_expanded_globs() {
    let analysis = load("tests/choices/lib.rs");
    let selectors: Vec<_> = analysis
        .blocks
        .iter()
        .map(|b| (b.selector.as_deref(), b.selectors.join(" ")))
        .collect();
    assert_eq!(
        selectors,
        [
            (Some("{stores,widgets}"), "stores widgets".to_owned()),
            (Some("stores"), "stores".to_owned()),
            (
                Some("{stores,widgets}::**::{widget,panel}"),
                "stores::**::widget stores::**::panel widgets::**::widget widgets::**::panel"
                    .to_owned()
            ),
            (None, String::new()),
        ]
    );
}

#[test]
fn group_targets_are_listed_expanded_and_resolved() {
    let analysis = load("tests/groups/lib.rs");
    let arguments = |owner: &str, operation: Operation| {
        let rule = analysis
            .rules
            .iter()
            .find(|r| r.owner == owner && r.operation == operation)
            .unwrap();
        rule.arguments()
    };
    assert_eq!(
        arguments("crate::service", Operation::Deny),
        "crate::infra::db, crate::infra::http, crate::infra::filesystem, ::std::fs, ::std::net, \
         ::std::process, ::tokio::fs, ::tokio::net"
    );
    assert_eq!(
        arguments("crate::handler", Operation::AllowOnly),
        "crate::domain::entities, crate::domain::value_objects, crate::application::ports, \
         crate::shared"
    );
    assert_eq!(
        arguments("crate::relative", Operation::Allow),
        "::std::fs, ::tokio"
    );
    // The grouped deny and the same targets written one by one.
    let redundant: Vec<_> = analysis
        .warnings
        .iter()
        .filter(|w| w.to_string().contains("redundant_rule"))
        .map(|w| w.message.clone())
        .collect();
    assert_eq!(redundant.len(), 1, "{redundant:?}");
    assert!(
        redundant[0].contains(
            "deny(crate::infra::http, crate::infra::db) in crate::repeated repeats outgoing \
             deny(crate::infra::db, crate::infra::http)"
        ),
        "{redundant:?}"
    );
}
