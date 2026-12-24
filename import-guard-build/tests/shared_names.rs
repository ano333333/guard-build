//! A reference has the kind of the definition it names, also when a macro shares its
//! name with something else.
use import_guard_build::{Analysis, Kind, Side, Verdict, inspect};
use std::path::Path;

fn analysis() -> Analysis {
    let analysis = inspect(Path::new("tests/shared_names/lib.rs"), &Default::default());
    assert!(analysis.valid, "{:?}", analysis.errors);
    analysis
}

/// Each reference of `source` on `line` to a local item: the item, its kind, whether it
/// is a qualifier, and whether its `incoming(kind)` check denies it.
fn at(analysis: &Analysis, source: &str, line: usize) -> Vec<(String, Option<Kind>, bool, bool)> {
    let mut found: Vec<_> = analysis
        .references
        .iter()
        .filter(|r| r.source == source && r.location.line == line && r.target.is_some())
        .map(|r| {
            let denied = r.checks.iter().any(|c| {
                c.direction.side == Side::Incoming
                    && c.direction.scoped()
                    && matches!(c.verdict, Verdict::Denied(_))
            });
            (r.item.clone(), r.kind, r.qualifier, denied)
        })
        .collect();
    found.sort();
    found
}

fn one(item: &str, kind: Option<Kind>, denied: bool) -> (String, Option<Kind>, bool, bool) {
    (item.into(), kind, false, denied)
}

#[test]
fn a_module_import_is_no_macro_reference() {
    let analysis = analysis();
    assert_eq!(
        at(&analysis, "crate::ui", 47),
        [one("crate::defs::m", None, false)]
    );
}

#[test]
fn a_macro_call_names_the_macro_and_a_function_call_the_function() {
    let analysis = analysis();
    assert_eq!(
        at(&analysis, "crate::ui", 49),
        [one("crate::defs::f", Some(Kind::Macro), true)]
    );
    assert_eq!(
        at(&analysis, "crate::ui", 50),
        [one("crate::defs::f", Some(Kind::Function), false)]
    );
}

#[test]
fn a_use_imports_the_macro_beside_the_function() {
    let analysis = analysis();
    assert_eq!(
        at(&analysis, "crate::importer", 57),
        [
            one("crate::defs::dual", Some(Kind::Function), false),
            one("crate::defs::dual", Some(Kind::Macro), true),
        ]
    );
}

#[test]
fn a_path_in_macro_tokens_is_a_macro_only_before_a_bang() {
    let analysis = analysis();
    assert_eq!(
        at(&analysis, "crate::tokens", 61),
        [one("crate::defs::dual", Some(Kind::Function), true)]
    );
    assert_eq!(
        at(&analysis, "crate::tokens", 62),
        [one("crate::defs::dual", Some(Kind::Macro), true)]
    );
}

#[test]
fn a_variant_through_an_alias_also_names_the_alias() {
    let analysis = analysis();
    for (line, variant) in [(51, "Ready"), (52, "Named")] {
        assert_eq!(
            at(&analysis, "crate::ui", line),
            [
                ("crate::defs::S".to_owned(), Some(Kind::Type), true, true),
                one(
                    &format!("crate::defs::Status::{variant}"),
                    Some(Kind::Enum),
                    false
                ),
            ]
        );
    }
}

#[test]
fn a_macro_defined_by_an_expansion_is_a_definition() {
    let analysis = analysis();
    assert_eq!(
        at(&analysis, "crate::ui", 53),
        [one("crate::defs::generated", Some(Kind::Macro), true)]
    );
    let denied: Vec<_> = analysis
        .references
        .iter()
        .filter(|r| r.source == "crate::caller" && r.violates())
        .map(|r| r.item.as_str())
        .collect();
    assert_eq!(denied, ["crate::defs::generated"]);
    assert!(analysis.warnings.is_empty(), "{:?}", analysis.warnings);
}
