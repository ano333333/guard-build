//! `outgoing(kind)`: the using side allows or denies references by the kind of the
//! definition they name, apart from the unclassified `outgoing`.
use import_guard_build::{
    Analysis, Code, Direction, Domain, Kind, Reference, Scope, Side, Status, Verdict, inspect,
};
use std::path::Path;

fn analysis() -> Analysis {
    let analysis = inspect(
        Path::new("tests/outgoing_kinds/lib.rs"),
        &Default::default(),
    );
    assert!(analysis.valid, "{:?}", analysis.errors);
    analysis
}

/// The references of `source`, in extraction order: item, whether it is a qualifier and
/// whether a check denies it.
fn references<'a>(analysis: &'a Analysis, source: &str) -> Vec<(&'a str, bool, bool)> {
    analysis
        .references
        .iter()
        .filter(|r| r.source == source)
        .map(|r| (r.item.as_str(), r.qualifier, r.violates()))
        .collect()
}

fn messages<'a>(analysis: &'a Analysis, source: &str) -> Vec<&'a str> {
    let prefix = format!("{source} -> ");
    analysis
        .errors
        .iter()
        .filter(|e| e.message.starts_with(&prefix))
        .map(|e| e.message.as_str())
        .collect()
}

fn check(reference: &Reference, direction: Direction) -> Option<Verdict> {
    reference
        .checks
        .iter()
        .find(|c| c.direction == direction)
        .map(|c| c.verdict)
}

#[test]
fn types_and_traits_pass_where_inherent_items_and_functions_are_denied() {
    let analysis = analysis();
    assert_eq!(
        references(&analysis, "crate::ui"),
        [
            ("crate::domain::Repository", false, false),
            ("crate::domain::User", false, false),
            ("crate::domain::Repository", false, false),
            ("crate::domain::User", false, false),
            ("crate::domain::User", false, false),
            ("crate::domain::User::new", false, true),
            ("crate::domain::User::save", false, true),
            ("crate::domain::load", false, true),
            // The `User` of `User::new()` is a struct, which the rule leaves alone.
            ("crate::domain::User", true, false),
        ]
    );
    let errors: Vec<_> = analysis
        .errors
        .iter()
        .filter(|e| e.message.starts_with("crate::ui -> "))
        .collect();
    assert_eq!(errors.len(), 3);
    for error in errors {
        assert_eq!(error.code, Code::Outgoing);
        assert!(
            error
                .message
                .ends_with(" violates outgoing(inherent, fn) deny(crate::domain)"),
            "{}",
            error.message
        );
        let reason = error.notes.iter().find(|n| n.label == "reason").unwrap();
        assert_eq!(reason.message, "ドメインロジックは UseCase 経由で実行する");
    }
}

#[test]
fn a_reference_must_pass_outgoing_and_its_outgoing_kind() {
    let analysis = analysis();
    let load = analysis
        .references
        .iter()
        .find(|r| r.source == "crate::both" && r.item == "crate::domain::load")
        .unwrap();
    assert!(matches!(
        check(load, Direction::OUTGOING),
        Some(Verdict::Allowed(_))
    ));
    assert!(matches!(
        check(load, Direction::kind(Side::Outgoing, Kind::Function)),
        Some(Verdict::Denied(_))
    ));
    assert_eq!(
        messages(&analysis, "crate::both"),
        ["crate::both -> crate::domain::load violates outgoing(fn) deny(crate::domain)"]
    );
    // The struct passes: outgoing allows it and no outgoing(struct) rule exists.
    assert_eq!(
        references(&analysis, "crate::both"),
        [
            ("crate::domain::User", false, false),
            ("crate::domain::load", false, true)
        ]
    );
}

#[test]
fn checks_come_in_the_order_of_the_decision_flow() {
    let analysis = analysis();
    let order = |reference: &Reference| -> Vec<_> {
        reference
            .checks
            .iter()
            .map(|c| c.direction.clone())
            .collect()
    };
    let find = |item: &str, qualifier: bool| {
        analysis
            .references
            .iter()
            .find(|r| r.source == "crate::ui" && r.item == item && r.qualifier == qualifier)
            .unwrap()
    };
    assert_eq!(
        order(find("crate::domain::load", false)),
        [
            Direction::OUTGOING,
            Direction::INCOMING,
            Direction::kind(Side::Outgoing, Kind::Function),
            Direction::kind(Side::Incoming, Kind::Function),
        ]
    );
    // A qualifier is checked by the classified directions alone.
    assert_eq!(
        order(find("crate::domain::User", true)),
        [
            Direction::kind(Side::Outgoing, Kind::Struct),
            Direction::kind(Side::Incoming, Kind::Struct),
        ]
    );
    // An external path has no kind.
    let external = analysis
        .references
        .iter()
        .find(|r| r.source == "crate::closed" && r.target.is_none())
        .unwrap();
    assert_eq!(order(external), [Direction::OUTGOING]);
}

#[test]
fn a_child_overrides_its_parent_within_the_same_kind_only() {
    let analysis = analysis();
    assert_eq!(
        messages(&analysis, "crate::parent"),
        ["crate::parent -> crate::domain::load violates outgoing(fn) deny(crate::domain)"]
    );
    // The child's outgoing(fn) allow is nearer than the parent's deny, for `load` alone.
    assert_eq!(
        references(&analysis, "crate::parent::child"),
        [
            ("crate::domain::load", false, false),
            ("crate::domain::store", false, true)
        ]
    );
    // An unclassified allow is another direction and lifts nothing of outgoing(fn).
    assert_eq!(
        messages(&analysis, "crate::parent::plain"),
        ["crate::parent::plain -> crate::domain::load violates outgoing(fn) deny(crate::domain)"]
    );
    // The same holds for a forbid: no conflict with the unclassified allow below it.
    assert_eq!(
        messages(&analysis, "crate::pinned::lower"),
        [
            "crate::pinned::lower -> crate::domain::load violates outgoing(fn) \
             forbid(crate::domain::load)"
        ]
    );
}

#[test]
fn a_forbid_cannot_be_lifted_by_an_allow_of_the_same_kind() {
    let cfg = import_guard_build::cargo_cfg([("CARGO_CFG_FEATURE".into(), "conflict".into())]);
    let analysis = inspect(Path::new("tests/outgoing_kinds/lib.rs"), &cfg);
    assert!(!analysis.valid);
    let [error] = &analysis.errors[..] else {
        panic!("{:?}", analysis.errors);
    };
    assert_eq!(error.code, Code::Conflict);
    assert!(
        error
            .message
            .starts_with("crate::pinned::lower outgoing(fn): allow(crate::domain::load) at "),
        "{}",
        error.message
    );
}

#[test]
fn outgoing_struct_denies_the_qualifier_of_an_associated_call() {
    let analysis = analysis();
    // `crate::domain::User::new()`: the `User` is denied, the inherent `new` is not.
    assert_eq!(
        references(&analysis, "crate::qualifier"),
        [
            ("crate::domain::User::new", false, false),
            ("crate::domain::User", true, true)
        ]
    );
    let error = analysis
        .errors
        .iter()
        .find(|e| e.message.starts_with("crate::qualifier -> "))
        .unwrap();
    assert_eq!(
        error.message,
        "crate::qualifier -> crate::domain::User violates outgoing(struct) deny(crate::domain)"
    );
    assert_eq!(error.code, Code::Outgoing);
}

#[test]
fn external_paths_are_out_of_reach() {
    let analysis = analysis();
    let warnings: Vec<_> = analysis
        .warnings
        .iter()
        .map(|w| (w.code, w.message.as_str()))
        .collect();
    assert_eq!(
        warnings,
        [
            (
                Code::Lint("ineffective_rule"),
                "outgoing(fn) deny(::std::fs) in crate::external never applies: outgoing(kind) \
                 rules match definitions of this crate, never external paths"
            ),
            (
                Code::Lint("ineffective_rule"),
                "outgoing(fn) allow_only(::std) in crate::external never applies: \
                 outgoing(kind) rules match definitions of this crate, never external paths"
            ),
        ]
    );
    // Neither rule decides anything: `std::fs::read` and `load` pass, and only the
    // forbid of `store` denies.
    assert_eq!(
        references(&analysis, "crate::external"),
        [
            ("::std::fs::read", false, false),
            ("crate::domain::load", false, false),
            ("crate::domain::store", false, true)
        ]
    );
    // default(deny) and allow_only() cover the definitions of this crate alone.
    for source in ["crate::closed", "crate::sealed"] {
        let external: Vec<_> = references(&analysis, source)
            .into_iter()
            .filter(|r| r.0.starts_with("::"))
            .collect();
        assert_eq!(external, [("::std::fs::read", false, false)], "{source}");
    }
    assert_eq!(
        messages(&analysis, "crate::sealed"),
        ["crate::sealed -> crate::domain::load violates outgoing(fn) allow_only()"]
    );
    // In `closed`, of the kinds fn and struct: the trait passes, and direct(crate::open)
    // allows `free` but not `inner::deep`.
    assert_eq!(
        references(&analysis, "crate::closed"),
        [
            ("crate::domain::User", false, true),
            ("::std::fs::read", false, false),
            ("crate::domain::load", false, true),
            ("crate::open::free", false, false),
            ("crate::open::inner::deep", false, true),
            ("crate::domain::Repository", false, false),
        ]
    );
    // No rule of an outgoing(kind) has an external domain.
    for rule in &analysis.rules {
        if rule.directions.iter().any(|d| d.scope != Scope::All) {
            assert!(!rule.domains.contains(&Domain::External), "{rule:?}");
        }
    }
}

#[test]
fn effective_pairs_have_a_facet_for_each_outgoing_kind() {
    let analysis = analysis();
    let pairs = analysis.effective(&[]);
    let pair = |source: &str, target: &str| {
        pairs
            .iter()
            .find(|p| p.source == source && p.target == target)
            .unwrap()
    };
    let statuses = |source: &str, target: &str| -> Vec<_> {
        pair(source, target)
            .outgoing_kinds
            .iter()
            .map(|(kind, facet)| (*kind, facet.status))
            .collect()
    };
    // No reference from `ui` is needed: the status counts outgoing(kind) by itself.
    assert_eq!(
        statuses("crate::ui", "crate::domain"),
        [
            (Kind::Trait, Status::Unconstrained),
            (Kind::Inherent, Status::Denied),
            (Kind::Function, Status::Denied),
            (Kind::Struct, Status::Unconstrained),
        ]
    );
    assert_eq!(pair("crate::ui", "crate::domain").status, Status::Mixed);
    // One function allowed, the other denied.
    assert_eq!(
        statuses("crate::parent::child", "crate::domain")[2],
        (Kind::Function, Status::Mixed)
    );
    // Restricted to functions, outgoing allows and outgoing(fn) denies: denied.
    let functions = analysis.effective(&[Kind::Function]);
    let both = functions
        .iter()
        .find(|p| p.source == "crate::both" && p.target == "crate::domain")
        .unwrap();
    assert_eq!(both.outgoing.status, Status::Allowed);
    assert_eq!(both.status, Status::Denied);
    // External targets have no kind.
    assert!(
        pairs
            .iter()
            .filter(|p| p.external)
            .all(|p| p.outgoing_kinds.is_empty())
    );
}
