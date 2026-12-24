//! Comparisons with `direct(M)` see every item of M a reference can name.
use import_guard_build::{Verdict, cargo_cfg, inspect};
use std::path::Path;

const ROOT: &str = "tests/reached/lib.rs";

#[test]
fn an_allow_of_a_reached_item_is_narrower_than_a_direct_deny() {
    let analysis = inspect(Path::new(ROOT), &Default::default());
    assert!(analysis.valid, "{:?}", analysis.errors);
    for (source, allowed, denied) in [
        (
            "crate::by_macro",
            "crate::macros::mac",
            "crate::macros::other",
        ),
        (
            "crate::by_block",
            "crate::domain::User::hidden",
            "crate::domain::other",
        ),
        (
            "crate::by_reexport",
            "crate::facade::User::NAME",
            "crate::facade::other",
        ),
    ] {
        let outgoing = |item: &str| {
            let found = analysis
                .references
                .iter()
                .find(|r| r.source == source && r.item == item && !r.qualifier);
            found.unwrap_or_else(|| panic!("{source} {item}")).checks[0].verdict
        };
        assert!(matches!(outgoing(allowed), Verdict::Allowed(_)), "{source}");
        assert!(matches!(outgoing(denied), Verdict::Denied(_)), "{source}");
    }
    // The lints still read modules and definitions only, so a name that exists through
    // a re-export alone is not a known target.
    let warnings: Vec<_> = analysis.warnings.iter().map(|w| &w.message).collect();
    assert_eq!(
        warnings,
        [
            "crate::facade::User::NAME in outgoing allow(crate::facade::User::NAME) of \
          crate::by_reexport matches no active module or definition"
        ]
    );
}

#[test]
fn a_child_allow_of_a_reached_item_overlaps_a_parent_direct_forbid() {
    let cfg = cargo_cfg([("CARGO_CFG_FEATURE".into(), "conflict".into())]);
    let analysis = inspect(Path::new(ROOT), &cfg);
    assert!(!analysis.valid);
    let errors: Vec<_> = analysis.errors.iter().map(ToString::to_string).collect();
    assert_eq!(errors.len(), 3, "{errors:#?}");
    for (owner, path) in [
        ("crate::parent::macro_child", "crate::macros::mac"),
        ("crate::parent::block_child", "crate::domain::User::hidden"),
        ("crate::parent::reexport_child", "crate::facade::User::NAME"),
    ] {
        assert!(
            errors
                .iter()
                .any(|e| e.contains(owner) && e.contains(&format!("forbidden path: {path}"))),
            "{owner}: {errors:#?}"
        );
    }
}
