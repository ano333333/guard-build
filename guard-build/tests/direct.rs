//! `exact(P)` is the path alone and `direct(P)` what the module `P` defines itself.
use import_guard_build::{Analysis, Verdict, cargo_cfg, inspect};
use std::path::Path;

const ROOT: &str = "tests/direct/lib.rs";

fn analysis() -> Analysis {
    let analysis = inspect(Path::new(ROOT), &Default::default());
    assert!(analysis.valid, "{:?}", analysis.errors);
    analysis
}

/// The items `source` refers to whose outgoing check has the wanted outcome.
fn outgoing(analysis: &Analysis, source: &str, denied: bool) -> Vec<String> {
    let mut items: Vec<_> = analysis
        .references
        .iter()
        .filter(|r| r.source == source && !r.qualifier)
        .filter(|r| {
            let verdict = r.checks[0].verdict;
            denied == matches!(verdict, Verdict::Denied(_))
        })
        .map(|r| r.item.clone())
        .collect();
    items.sort();
    items
}

const MODULE: &str = "crate::domain";
const USER: &str = "crate::domain::User";
const NEW: &str = "crate::domain::User::new";
const LOAD: &str = "crate::domain::load";
const F: &str = "crate::domain::sub::f";

#[test]
fn each_form_denies_its_part_of_the_module() {
    let analysis = analysis();
    for (source, denied) in [
        ("crate::exact_module", vec![MODULE]),
        ("crate::direct_module", vec![USER, NEW, LOAD]),
        ("crate::members", vec![NEW]),
        ("crate::lifted", vec![MODULE, F]),
        ("crate::narrowed", vec![USER, NEW]),
        ("crate::apart", vec![F]),
        ("crate::globbed", vec![F]),
    ] {
        assert_eq!(outgoing(&analysis, source, true), denied, "{source}");
        // Every module makes the same five references.
        let mut rest: Vec<_> = [MODULE, USER, NEW, LOAD, F]
            .into_iter()
            .filter(|item| !denied.contains(item))
            .collect();
        rest.sort();
        assert_eq!(outgoing(&analysis, source, false), rest, "{source}");
    }
}

#[test]
fn a_direct_allow_decides_the_direct_definitions_only() {
    let analysis = analysis();
    let allowed = |source: &str| -> Vec<&str> {
        let mut items: Vec<_> = analysis
            .references
            .iter()
            .filter(|r| r.source == source && !r.qualifier)
            .filter(|r| matches!(r.checks[0].verdict, Verdict::Allowed(_)))
            .map(|r| r.item.as_str())
            .collect();
        items.sort();
        items
    };
    assert_eq!(allowed("crate::lifted"), [USER, NEW, LOAD]);
    assert_eq!(allowed("crate::narrowed"), [LOAD]);
    assert_eq!(allowed("crate::apart"), [USER, NEW, LOAD]);
}

#[test]
fn deny_transitive_takes_a_direct_target() {
    let analysis = analysis();
    let paths: Vec<_> = analysis.paths.iter().map(|p| p.path.join(" -> ")).collect();
    assert_eq!(paths, ["crate::entry -> crate::hop -> crate::domain::sub"]);
    assert_eq!(analysis.paths[0].item.as_deref(), Some(F));
}

#[test]
fn a_forbid_and_an_allow_overlap_in_a_shared_definition() {
    let cfg = cargo_cfg([("CARGO_CFG_FEATURE".into(), "conflict".into())]);
    let analysis = inspect(Path::new(ROOT), &cfg);
    assert!(!analysis.valid);
    let errors: Vec<_> = analysis.errors.iter().map(|e| e.message.as_str()).collect();
    assert_eq!(errors.len(), 2, "{errors:#?}");
    let find = |start: &str| {
        let found = errors.iter().find(|e| e.starts_with(start));
        *found.unwrap_or_else(|| panic!("{start}: {errors:#?}"))
    };
    let forbidden = find("crate::parent::child");
    let ambiguous = find("crate::ambiguous");
    assert!(
        forbidden.starts_with("crate::parent::child outgoing: allow(crate::domain::User) at ")
            && forbidden.contains(" overlaps forbid(direct(crate::domain)) of crate::parent at ")
            && forbidden.ends_with("forbidden path: crate::domain::User"),
        "{forbidden}"
    );
    assert!(
        ambiguous.starts_with(
            "crate::ambiguous outgoing: ambiguous architecture rules (incomparable): \
             allow(direct(crate::**)) at "
        ) && ambiguous.contains(" and deny(crate::**::sub) at ")
            && ambiguous.ends_with("overlapping path: crate::domain::sub::f"),
        "{ambiguous}"
    );
}

#[test]
fn lints_read_direct_targets_as_modules() {
    let analysis = analysis();
    let warnings: Vec<_> = analysis
        .warnings
        .iter()
        .map(|w| w.message.clone())
        .filter(|w| w.contains("crate::lints"))
        .collect();
    let mut expected = vec![
        "direct(crate::missing) in outgoing deny(direct(crate::missing)) of crate::lints matches \
         no active module (direct targets name the defining module)"
            .to_owned(),
        "outgoing deny(direct(crate::lints)) in crate::lints never applies: crate::lints does \
         not check references within its own subtree"
            .to_owned(),
    ];
    let redundant = warnings
        .iter()
        .filter(|w| w.contains(" repeats "))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(redundant.len(), 1, "{warnings:#?}");
    assert!(
        redundant[0].starts_with(
            "outgoing allow(direct(crate::domain::**::**)) in crate::lints repeats outgoing \
             allow(direct(crate::domain::**)) at "
        ),
        "{redundant:?}"
    );
    expected.extend(redundant);
    let mut found: Vec<_> = warnings
        .into_iter()
        .filter(|w| !w.starts_with("unused allow("))
        .collect();
    found.sort();
    expected.sort();
    assert_eq!(found, expected);
}
