//! `incoming(kind)` for each kind of definition, and macros as definitions.
use import_guard_build::{Analysis, Direction, Kind, Scope, Side, Verdict, inspect};
use std::path::Path;

fn analysis() -> Analysis {
    let analysis = inspect(Path::new("tests/item_kinds/lib.rs"), &Default::default());
    assert!(analysis.valid, "{:?}", analysis.errors);
    analysis
}

/// The items `crate::ui` refers to that `incoming(kind)` denies, sorted, each once.
fn denied(analysis: &Analysis, kind: Kind) -> Vec<&str> {
    let mut items: Vec<_> = analysis
        .references
        .iter()
        .filter(|r| r.source == "crate::ui")
        .filter(|r| {
            r.checks.iter().any(|c| {
                c.direction == Direction::kind(Side::Incoming, kind)
                    && matches!(c.verdict, Verdict::Denied(_))
            })
        })
        .map(|r| r.item.as_str())
        .collect();
    items.sort();
    items.dedup();
    items
}

#[test]
fn each_kind_denies_only_references_to_its_definitions() {
    let analysis = analysis();
    for (kind, items) in [
        (
            Kind::Trait,
            vec!["crate::defs::Shape", "crate::defs::Shape::SIDES"],
        ),
        // The associated constant of a type is inherent, not `const`. `Id::new()` is the
        // function of `User`.
        (
            Kind::Inherent,
            vec!["crate::defs::User::LIMIT", "crate::defs::User::new"],
        ),
        (Kind::Function, vec!["crate::defs::free"]),
        // Not the alias `Id`, which stands for `User`.
        (Kind::Struct, vec!["crate::defs::User"]),
        (Kind::Enum, vec!["crate::defs::Status::Ready"]),
        (Kind::Union, vec!["crate::defs::Bits"]),
        (Kind::Type, vec!["crate::defs::Id"]),
        (Kind::Const, vec!["crate::defs::MAX"]),
        (Kind::Static, vec!["crate::defs::COUNTER"]),
        (
            Kind::Macro,
            vec![
                "crate::defs::exported",
                "crate::defs::m",
                "crate::defs::modern",
                "crate::textual::legacy",
            ],
        ),
    ] {
        assert_eq!(denied(&analysis, kind), items, "{kind:?}");
    }
}

#[test]
fn every_reference_of_the_user_has_exactly_its_own_kind() {
    let analysis = analysis();
    for reference in analysis
        .references
        .iter()
        .filter(|r| r.source == "crate::ui")
    {
        let kinds: Vec<_> = reference
            .checks
            .iter()
            .filter_map(|c| match c.direction {
                Direction {
                    side: Side::Incoming,
                    scope: Scope::Kind(kind),
                } => Some(kind),
                _ => None,
            })
            .collect();
        assert_eq!(kinds, Vec::from_iter(reference.kind), "{reference:?}");
    }
}

#[test]
fn a_type_alias_is_named_as_written() {
    let analysis = analysis();
    let lines = |item: &str, kind, qualifier| -> Vec<usize> {
        analysis
            .references
            .iter()
            .filter(|r| r.source == "crate::ui" && r.item == item)
            .filter(|r| r.kind == Some(kind) && r.qualifier == qualifier)
            .map(|r| r.location.line)
            .collect()
    };
    // `_: crate::defs::Id` and the `Id` of `Id::new()`.
    assert_eq!(lines("crate::defs::Id", Kind::Type, false), [73]);
    assert_eq!(lines("crate::defs::Id", Kind::Type, true), [83]);
    // `_: crate::defs::User` and the `User` of `User::LIMIT` and `<User as Shape>`.
    assert_eq!(lines("crate::defs::User", Kind::Struct, false), [73, 79]);
    assert_eq!(lines("crate::defs::User", Kind::Struct, true), [77]);
}

#[test]
fn macro_calls_by_path_by_use_and_by_textual_scope_are_macro_references() {
    let analysis = analysis();
    let calls: Vec<_> = analysis
        .references
        .iter()
        .filter(|r| r.source == "crate::ui" && r.kind == Some(Kind::Macro))
        .map(|r| (r.location.line, r.item.as_str(), r.target.as_deref()))
        .collect();
    assert_eq!(
        calls,
        [
            (72, "crate::defs::m", Some("crate::defs")),
            (86, "crate::defs::m", Some("crate::defs")),
            (87, "crate::defs::m", Some("crate::defs")),
            (88, "crate::defs::exported", Some("crate::defs")),
            (89, "crate::defs::modern", Some("crate::defs")),
            (90, "crate::textual::legacy", Some("crate::textual")),
        ]
    );
}

#[test]
fn an_outgoing_rule_names_a_macro_without_unknown_target() {
    let analysis = analysis();
    let denied: Vec<_> = analysis
        .references
        .iter()
        .filter(|r| r.source == "crate::caller" && r.violates())
        .map(|r| r.item.as_str())
        .collect();
    assert_eq!(denied, ["crate::defs::m", "crate::textual::legacy"]);
    let errors: Vec<_> = analysis
        .errors
        .iter()
        .filter(|e| e.message.starts_with("crate::caller"))
        .map(|e| e.message.as_str())
        .collect();
    assert_eq!(
        errors,
        [
            "crate::caller -> crate::defs::m violates outgoing deny(exact(crate::defs::m), exact(crate::textual::legacy))",
            "crate::caller -> crate::textual::legacy violates outgoing deny(exact(crate::defs::m), exact(crate::textual::legacy))",
        ]
    );
    assert!(analysis.warnings.is_empty(), "{:?}", analysis.warnings);
}
