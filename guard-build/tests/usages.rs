//! `incoming(usage)` and `outgoing(usage)`: rules for the way a definition is used,
//! `implement` and `construct`, apart from the kind of the definition.
use import_guard_build::{
    Analysis, Code, Direction, Domain, Kind, Reference, Scope, Side, Status, Usage, Verdict,
    inspect,
};
use std::path::Path;

fn analysis() -> Analysis {
    let analysis = inspect(Path::new("tests/usages/lib.rs"), &Default::default());
    assert!(analysis.valid, "{:?}", analysis.errors);
    analysis
}

/// The references of `source` with a usage, in extraction order: line, item, usage and
/// whether a check denies it.
fn used<'a>(analysis: &'a Analysis, source: &str) -> Vec<(usize, &'a str, Usage, bool)> {
    analysis
        .references
        .iter()
        .filter(|r| r.source == source)
        .filter_map(|r| Some((r.location.line, r.item.as_str(), r.usage?, r.violates())))
        .collect()
}

/// The lines of the references of `source` without a usage that name `item`.
fn plain(analysis: &Analysis, source: &str, item: &str) -> Vec<(usize, bool)> {
    analysis
        .references
        .iter()
        .filter(|r| r.source == source && r.item == item && r.usage.is_none())
        .map(|r| (r.location.line, r.violates()))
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

const IMPLEMENT: Usage = Usage::Implement;
const CONSTRUCT: Usage = Usage::Construct;

#[test]
fn only_the_allowed_module_may_implement_the_trait() {
    let analysis = analysis();
    assert_eq!(
        used(&analysis, "crate::adapters"),
        [(22, "crate::domain::Repository", IMPLEMENT, false)]
    );
    // A plain, an unsafe, a generic and a negative impl. The external trait, the impl a
    // macro expands to, the derive and the inherent impl are no such reference.
    assert_eq!(
        used(&analysis, "crate::service"),
        [
            (28, "crate::domain::Repository", IMPLEMENT, true),
            (29, "crate::domain::Risky", IMPLEMENT, true),
            (30, "crate::domain::Convert", IMPLEMENT, true),
            (31, "crate::domain::Repository", IMPLEMENT, true),
        ]
    );
    for message in messages(&analysis, "crate::service") {
        assert!(
            message.ends_with(" violates incoming(implement) allow_only(crate::adapters)"),
            "{message}"
        );
    }
    // The import, the bound `T: Repository`, `dyn Repository`, `impl Repository` and the
    // supertrait use the trait without implementing it, as does the call `repo.get()`.
    assert_eq!(
        plain(&analysis, "crate::service", "crate::domain::Repository"),
        [
            (25, false),
            (34, false),
            (34, false),
            (34, false),
            (35, false)
        ]
    );
    assert_eq!(
        plain(
            &analysis,
            "crate::service",
            "crate::domain::Repository::get"
        ),
        [(34, false)]
    );
    let error = analysis
        .errors
        .iter()
        .find(|e| e.message.starts_with("crate::service -> "))
        .unwrap();
    assert_eq!(error.code, Code::Incoming);
}

#[test]
fn a_usage_needs_the_permission_of_its_kind_as_well() {
    let analysis = analysis();
    // The provider may implement, but incoming(trait) lets only the consumer name the
    // trait at all.
    assert_eq!(
        messages(&analysis, "crate::provider"),
        [
            "crate::provider -> crate::contract::Port violates incoming(trait) \
          allow_only(crate::consumer)"
        ]
    );
    let implementation = analysis
        .references
        .iter()
        .find(|r| r.source == "crate::provider")
        .unwrap();
    assert_eq!(
        implementation
            .checks
            .iter()
            .map(|c| c.direction.clone())
            .collect::<Vec<_>>(),
        [
            Direction::OUTGOING,
            Direction::INCOMING,
            Direction::kind(Side::Outgoing, Kind::Trait),
            Direction::kind(Side::Incoming, Kind::Trait),
            Direction::usage(Side::Outgoing, IMPLEMENT),
            Direction::usage(Side::Incoming, IMPLEMENT),
        ]
    );
    assert!(matches!(
        check(implementation, Direction::kind(Side::Incoming, Kind::Trait)),
        Some(Verdict::Denied(_))
    ));
    assert!(matches!(
        check(implementation, Direction::usage(Side::Incoming, IMPLEMENT)),
        Some(Verdict::Allowed(_))
    ));
    // The consumer may name the trait in a bound, but not implement it.
    assert_eq!(
        messages(&analysis, "crate::consumer"),
        [
            "crate::consumer -> crate::contract::Port violates incoming(implement) \
          allow_only(crate::provider)"
        ]
    );
    assert_eq!(
        plain(&analysis, "crate::consumer", "crate::contract::Port"),
        [(115, false)]
    );
    // One rule placed in a kind and a usage denies the impl in both.
    assert_eq!(
        messages(&analysis, "crate::intruder"),
        [
            "crate::intruder -> crate::shared::Hook violates incoming(trait, implement) \
          deny(crate::intruder)"
        ]
    );
}

#[test]
fn every_expression_that_makes_a_value_is_a_construction() {
    let analysis = analysis();
    // A record expression, one with a base, a tuple struct call, a unit struct, a
    // constructor passed as a function, a union and each form of variant.
    assert_eq!(
        used(&analysis, "crate::app"),
        [
            (52, "crate::domain::User", CONSTRUCT, true),
            (53, "crate::domain::User", CONSTRUCT, true),
            (54, "crate::domain::Id", CONSTRUCT, true),
            (55, "crate::domain::Marker", CONSTRUCT, true),
            (56, "crate::domain::Id", CONSTRUCT, true),
            (57, "crate::domain::Bits", CONSTRUCT, true),
            (58, "crate::domain::Status::Ready", CONSTRUCT, true),
            (59, "crate::domain::Status::Code", CONSTRUCT, true),
            (60, "crate::domain::Status::Failed", CONSTRUCT, true),
            (61, "crate::domain::Status::Code", CONSTRUCT, true),
        ]
    );
    for message in messages(&analysis, "crate::app") {
        assert!(
            message.ends_with(" violates incoming(construct) allow_only(crate::factory)"),
            "{message}"
        );
    }
    // Patterns, type annotations, the factory function, the expression in macro
    // arguments and the record expression of an alias: nothing below line 61 violates.
    let later: Vec<_> = analysis
        .references
        .iter()
        .filter(|r| r.source == "crate::app" && r.location.line > 61)
        .collect();
    assert!(later.len() > 10);
    for reference in later {
        assert_eq!(reference.usage, None, "{reference:?}");
        assert!(!reference.violates(), "{reference:?}");
    }
    assert_eq!(
        plain(&analysis, "crate::app", "crate::domain::User::new"),
        [(74, false)]
    );
    assert_eq!(
        plain(&analysis, "crate::app", "crate::domain::Alias"),
        [(50, false), (76, false)]
    );
    // `Alias::Variant` makes the variant, whatever the alias is.
    assert_eq!(
        used(&analysis, "crate::aliased"),
        [
            (164, "crate::domain::Status::Ready", CONSTRUCT, true),
            (165, "crate::domain::Status::Failed", CONSTRUCT, true),
        ]
    );
    // The left side of a destructuring assignment is a pattern in all but syntax:
    // only the right side of `d = Id(a)` makes a value, and `Self(inner) = self` is no
    // reference.
    assert_eq!(
        used(&analysis, "crate::assigned"),
        [(176, "crate::domain::Id", CONSTRUCT, true)]
    );
    assert_eq!(
        plain(&analysis, "crate::assigned", "crate::domain::Id"),
        [
            (170, false),
            (171, false),
            (171, false),
            (174, false),
            (175, false),
            (179, false)
        ]
    );
    assert_eq!(
        plain(&analysis, "crate::assigned", "crate::domain::User"),
        [(170, false), (171, false), (173, false)]
    );
    // The factory is allowed.
    assert_eq!(
        used(&analysis, "crate::factory"),
        [
            (46, "crate::domain::User", CONSTRUCT, false),
            (47, "crate::domain::Status::Ready", CONSTRUCT, false),
        ]
    );
}

#[test]
fn self_in_an_impl_written_elsewhere_constructs_the_type() {
    let analysis = analysis();
    // `Self { .. }`, `Self(..)`, `Self` passed as a function, `Self` of a unit struct,
    // `Self::Variant` and `Self { .. }` in a trait impl. Neither `Self::new()`, the
    // return type `Self` nor the pattern `Self(inner)` is one.
    assert_eq!(
        used(&analysis, "crate::extension"),
        [
            (82, "crate::domain::User", CONSTRUCT, true),
            (86, "crate::domain::Id", CONSTRUCT, true),
            (87, "crate::domain::Id", CONSTRUCT, true),
            (91, "crate::domain::Marker", CONSTRUCT, true),
            (94, "crate::domain::Status::Ready", CONSTRUCT, true),
            (95, "crate::domain::Status::Failed", CONSTRUCT, true),
            (98, "crate::domain::Bits", CONSTRUCT, true),
        ]
    );
    assert!(messages(&analysis, "crate::extension").contains(
        &"crate::extension -> crate::domain::User violates incoming(construct) \
          allow_only(crate::factory)"
    ));
    // The only other edges to the types are the impl headers.
    assert_eq!(
        plain(&analysis, "crate::extension", "crate::domain::Id"),
        [(85, false)]
    );
    // Inside the defining module, `Self { .. }` is no reference at all.
    assert!(
        analysis
            .references
            .iter()
            .all(|r| r.source != "crate::domain")
    );
}

#[test]
fn the_using_side_denies_the_same_references() {
    let analysis = analysis();
    assert_eq!(
        used(&analysis, "crate::ui"),
        [
            (139, "crate::model::Unit", CONSTRUCT, true),
            (140, "crate::model::Point", CONSTRUCT, true),
            (143, "crate::model::Shape", IMPLEMENT, true),
        ]
    );
    assert_eq!(
        messages(&analysis, "crate::ui"),
        [
            "crate::ui -> crate::model::Unit violates outgoing(construct) deny(crate::model)",
            "crate::ui -> crate::model::Point violates outgoing(construct) deny(crate::model)",
            "crate::ui -> crate::model::Shape violates outgoing(implement) deny(crate::model, \
             ::std::fmt)",
        ]
    );
    let error = analysis
        .errors
        .iter()
        .find(|e| e.message.starts_with("crate::ui -> "))
        .unwrap();
    assert_eq!(error.code, Code::Outgoing);
    // The types of the signature and the bound pass.
    assert_eq!(
        plain(&analysis, "crate::ui", "crate::model::Point"),
        [(138, false), (138, false)]
    );
    assert_eq!(
        plain(&analysis, "crate::ui", "crate::model::Shape"),
        [(142, false)]
    );
    // A nearer allow of the same usage lifts the deny, for the item it names.
    assert_eq!(
        used(&analysis, "crate::ui::inner"),
        [
            (148, "crate::model::Unit", CONSTRUCT, false),
            (149, "crate::model::Point", CONSTRUCT, true),
        ]
    );
}

#[test]
fn external_paths_have_no_usage() {
    let analysis = analysis();
    for reference in &analysis.references {
        if reference.target.is_none() || reference.qualifier {
            assert_eq!(reference.usage, None, "{reference:?}");
        }
    }
    // `impl std::fmt::Debug for View` is not judged, and a rule naming it is dead.
    let debug = analysis
        .references
        .iter()
        .find(|r| r.source == "crate::ui" && r.item == "::std::fmt::Debug")
        .unwrap();
    assert!(!debug.violates());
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
                "outgoing(implement) deny(::std::fmt) in crate::ui never applies: \
                 outgoing(usage) rules match definitions of this crate, never external paths"
            ),
            // Nothing in `idle` constructs a value of `plain`.
            (
                Code::Lint("unused_allow"),
                "unused allow(crate::idle) in crate::plain"
            ),
        ]
    );
    for rule in &analysis.rules {
        if rule.directions.iter().any(|d| d.scope != Scope::All) {
            assert!(!rule.domains.contains(&Domain::External), "{rule:?}");
        }
    }
}

#[test]
fn effective_pairs_report_usages_beside_the_status() {
    let analysis = analysis();
    let pairs = analysis.effective(&[]);
    let pair = |source: &str, target: &str| {
        pairs
            .iter()
            .find(|p| p.source == source && p.target == target)
            .unwrap()
    };
    let usages = |source: &str, target: &str| -> Vec<_> {
        pair(source, target)
            .usages
            .iter()
            .map(|(side, usage, facet)| (*side, *usage, facet.status))
            .collect()
    };
    // The domain has traits, structs, a union and variants. Its usage rules deny, yet
    // the status stays unconstrained: a hypothetical reference has no usage.
    assert_eq!(
        usages("crate::app", "crate::domain"),
        [
            (Side::Outgoing, IMPLEMENT, Status::Unconstrained),
            (Side::Incoming, IMPLEMENT, Status::Denied),
            (Side::Outgoing, CONSTRUCT, Status::Unconstrained),
            (Side::Incoming, CONSTRUCT, Status::Denied),
        ]
    );
    assert_eq!(
        pair("crate::app", "crate::domain").status,
        Status::Unconstrained
    );
    assert_eq!(
        usages("crate::factory", "crate::domain")[3],
        (Side::Incoming, CONSTRUCT, Status::Allowed)
    );
    assert_eq!(
        usages("crate::adapters", "crate::domain")[1],
        (Side::Incoming, IMPLEMENT, Status::Allowed)
    );
    // Only a trait: no construct. Only a struct: no implement.
    assert_eq!(
        usages("crate::app", "crate::contract"),
        [
            (Side::Outgoing, IMPLEMENT, Status::Unconstrained),
            (Side::Incoming, IMPLEMENT, Status::Denied),
        ]
    );
    assert_eq!(
        usages("crate::idle", "crate::plain"),
        [
            (Side::Outgoing, CONSTRUCT, Status::Unconstrained),
            (Side::Incoming, CONSTRUCT, Status::Allowed),
        ]
    );
    // An enum stands for its variants, even when it has none yet.
    assert_eq!(
        usages("crate::idle", "crate::never"),
        [
            (Side::Outgoing, CONSTRUCT, Status::Unconstrained),
            (Side::Incoming, CONSTRUCT, Status::Denied),
        ]
    );
    assert_eq!(
        pair("crate::idle", "crate::never").status,
        Status::Unconstrained
    );
    // A module that defines neither has no usage to report.
    assert!(pair("crate::app", "crate::factory").usages.is_empty());
    // The using side, one verdict per definition: `Unit` allowed, `Point` denied.
    assert_eq!(
        usages("crate::ui::inner", "crate::model"),
        [
            (Side::Outgoing, IMPLEMENT, Status::Denied),
            (Side::Incoming, IMPLEMENT, Status::Unconstrained),
            (Side::Outgoing, CONSTRUCT, Status::Mixed),
            (Side::Incoming, CONSTRUCT, Status::Unconstrained),
        ]
    );
    assert_eq!(
        pair("crate::ui", "crate::model").status,
        Status::Unconstrained
    );
    // Restricted to a kind, the usage follows the definitions evaluated.
    let traits = analysis.effective(&[Kind::Trait]);
    let ui = traits
        .iter()
        .find(|p| p.source == "crate::ui" && p.target == "crate::model")
        .unwrap();
    assert_eq!(
        ui.usages
            .iter()
            .map(|(side, usage, facet)| (*side, *usage, facet.status))
            .collect::<Vec<_>>(),
        [
            (Side::Outgoing, IMPLEMENT, Status::Denied),
            (Side::Incoming, IMPLEMENT, Status::Unconstrained),
        ]
    );
    // External targets and hypothetical definitions have none.
    assert!(
        pairs
            .iter()
            .filter(|p| p.external)
            .all(|p| p.usages.is_empty())
    );
    let functions = analysis.effective(&[Kind::Function]);
    assert!(functions.iter().all(|p| p.usages.is_empty()));
}
