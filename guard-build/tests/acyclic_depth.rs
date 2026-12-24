//! `acyclic(depth = N)` looks for cycles among the modules of the first N levels below
//! the owner, each standing for its subtree.
use import_guard_build::{Analysis, Code, Diagnostic, Operation, RuleInfo, inspect};
use std::path::Path;

const ROOT: &str = "tests/layers/lib.rs";

fn analysis() -> Analysis {
    let analysis = inspect(Path::new(ROOT), &Default::default());
    assert!(analysis.valid, "{:?}", analysis.errors);
    analysis
}

/// The text of a diagnostic with paths relative to the package directory.
fn text(diagnostic: &Diagnostic) -> String {
    diagnostic
        .to_string()
        .replace(&format!("{}/", env!("CARGO_MANIFEST_DIR")), "")
}

/// The acyclic rules of `owner` as declared, each with the vertices of its violations.
fn cycles(analysis: &Analysis, owner: &str) -> Vec<(String, Vec<String>)> {
    (analysis.rules.iter())
        .filter(|r| r.owner == owner && r.operation == Operation::Acyclic)
        .map(|rule| {
            let paths = (analysis.paths.iter())
                .filter(|p| p.rule == rule.id)
                .map(|p| p.path.join(" -> "))
                .collect();
            (rule.declaration(), paths)
        })
        .collect()
}

fn rule<'a>(analysis: &'a Analysis, owner: &str, declaration: &str) -> &'a RuleInfo {
    (analysis.rules.iter())
        .find(|r| r.owner == owner && r.declaration() == declaration)
        .unwrap_or_else(|| panic!("{declaration} of {owner} missing"))
}

#[test]
fn a_cycle_of_layers_shows_only_at_the_depth_of_the_layers() {
    let analysis = analysis();
    assert_eq!(
        cycles(&analysis, "crate::layered"),
        [
            ("acyclic()".to_owned(), vec![]),
            (
                "acyclic(depth = 1)".to_owned(),
                vec!["crate::layered::a -> crate::layered::b -> crate::layered::a".to_owned()]
            ),
            // At depth 2 every module is its own vertex.
            ("acyclic(depth = 2)".to_owned(), vec![]),
        ]
    );
    let depths: Vec<_> = (analysis.rules.iter())
        .filter(|r| r.owner == "crate::layered")
        .map(|r| r.depth)
        .collect();
    assert_eq!(depths, [None, Some(1), Some(2)]);
}

#[test]
fn the_report_names_the_vertices_and_each_step_names_the_modules_of_its_reference() {
    let analysis = analysis();
    let rule = rule(&analysis, "crate::layered", "acyclic(depth = 1)");
    let found: Vec<_> = (analysis.errors.iter())
        .filter(|d| d.rule == Some(rule.id))
        .collect();
    let [d] = found[..] else {
        panic!("one cycle expected: {found:#?}");
    };
    assert_eq!(d.code, Code::Acyclic);
    // a::one and a::two both refer to b::one: the first reference stands for the step.
    assert_eq!(
        text(d),
        "crate::layered::a -> crate::layered::b -> crate::layered::a violates \
         acyclic(depth = 1) at tests/layers/lib.rs:6\n  \
         reason: layers depend one way\n  \
         tests/layers/lib.rs:10: crate::layered::a::one -> crate::layered::b::one\n  \
         tests/layers/lib.rs:15: crate::layered::b::two -> crate::layered::a::two"
    );
    let path = (analysis.paths.iter()).find(|p| p.rule == rule.id).unwrap();
    assert_eq!(
        path.path,
        [
            "crate::layered::a",
            "crate::layered::b",
            "crate::layered::a"
        ]
    );
    let pair = |from: &str, to: &str| (from.to_owned(), to.to_owned());
    assert_eq!(
        path.steps,
        [
            pair("crate::layered::a::one", "crate::layered::b::one"),
            pair("crate::layered::b::two", "crate::layered::a::two"),
        ]
    );
    assert_eq!(path.locations.len(), 2);
    assert_eq!(Some(&path.locations[0]), d.location.as_ref());
    assert_eq!(rule.violations, 1);
}

#[test]
fn a_cycle_inside_one_layer_is_a_cycle_of_modules_only() {
    let analysis = analysis();
    assert_eq!(
        cycles(&analysis, "crate::inner"),
        [
            (
                "acyclic()".to_owned(),
                vec![
                    "crate::inner::a::one -> crate::inner::a::two -> crate::inner::a::one"
                        .to_owned()
                ]
            ),
            ("acyclic(depth = 1)".to_owned(), vec![]),
        ]
    );
    // Without a depth the steps are the vertices.
    let plain = &analysis.paths[(analysis.paths.iter())
        .position(|p| p.path[0] == "crate::inner::a::one")
        .unwrap()];
    let vertices: Vec<_> = (plain.path.windows(2))
        .map(|pair| (pair[0].clone(), pair[1].clone()))
        .collect();
    assert_eq!(plain.steps, vertices);
}

#[test]
fn a_selected_owner_counts_only_references_inside_its_subtree() {
    let analysis = analysis();
    // x -> outside -> z -> x passes a module outside features and is no cycle.
    assert_eq!(
        cycles(&analysis, "crate::scoped::features"),
        [(
            "acyclic(depth = 1)".to_owned(),
            vec![
                "crate::scoped::features::p -> crate::scoped::features::q -> \
                 crate::scoped::features::p"
                    .to_owned()
            ]
        )]
    );
    assert!(cycles(&analysis, "crate::scoped").is_empty());
}

#[test]
fn the_owner_is_a_vertex() {
    let analysis = analysis();
    assert_eq!(
        cycles(&analysis, "crate::rooted"),
        [(
            "acyclic(depth = 1)".to_owned(),
            vec!["crate::rooted -> crate::rooted::a -> crate::rooted".to_owned()]
        )]
    );
}

#[test]
fn lints_tell_depths_apart() {
    let analysis = analysis();
    let warnings: Vec<_> = analysis.warnings.iter().map(text).collect();
    assert_eq!(
        warnings,
        [
            "redundant_rule: tests/layers/lib.rs:56: acyclic(depth = 1) in crate::repeated \
             repeats acyclic(depth = 1) at tests/layers/lib.rs:56",
            "ineffective_rule: tests/layers/lib.rs:60: acyclic(depth = 3) in crate::leaf never \
             applies: it has no submodules",
            // Of three alike, the second and the third each repeat the first.
            "redundant_rule: tests/layers/lib.rs:66: acyclic(depth = 1) in crate::thrice \
             repeats acyclic(depth = 1) at tests/layers/lib.rs:65",
            "redundant_rule: tests/layers/lib.rs:67: acyclic(depth = 1) in crate::thrice \
             repeats acyclic(depth = 1) at tests/layers/lib.rs:65",
        ]
    );
    // The repeated rule is still a rule of its own.
    let declared: Vec<_> = (cycles(&analysis, "crate::repeated").into_iter())
        .map(|(declaration, _)| declaration)
        .collect();
    assert_eq!(
        declared,
        [
            "acyclic(depth = 1)",
            "acyclic(depth = 1)",
            "acyclic(depth = 2)",
            "acyclic()"
        ]
    );
}

#[test]
fn the_cycles_fixture_reports_what_it_did() {
    let cfg = import_guard_build::cargo_cfg([("CARGO_CFG_FEATURE".into(), "cycle".into())]);
    let analysis = inspect(Path::new("tests/cycles/lib.rs"), &cfg);
    let [d] = &analysis.errors[..] else {
        panic!("one cycle expected: {:#?}", analysis.errors);
    };
    assert_eq!(
        text(d),
        "crate::ui::app -> crate::ui::issue -> crate::ui::request -> crate::ui::app violates \
         acyclic() at tests/cycles/lib.rs:1\n  \
         tests/cycles/lib.rs:5: crate::ui::app -> crate::ui::issue\n  \
         tests/cycles/lib.rs:10: crate::ui::issue -> crate::ui::request\n  \
         tests/cycles/lib.rs:15: crate::ui::request -> crate::ui::app"
    );
    assert!(
        inspect(Path::new("tests/cycles/lib.rs"), &Default::default())
            .errors
            .is_empty()
    );
}
