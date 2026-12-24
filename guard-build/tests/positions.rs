//! Diagnostics carry the positions of references and of single rules.
use import_guard_build::{Code, Diagnostic, Level, Location, cargo_cfg, inspect};
use std::path::Path;

const ROOT: &str = "tests/positions/lib.rs";

fn place(location: &Location) -> (usize, usize, usize, usize) {
    // The analysis reports the path it read, which is absolute here.
    assert!(location.file.ends_with(ROOT), "{}", location.file);
    (
        location.line,
        location.column,
        location.end_line,
        location.end_column,
    )
}

/// The text of a diagnostic with paths relative to the package directory.
fn relative(diagnostic: &Diagnostic) -> String {
    diagnostic
        .to_string()
        .replace(&format!("{}/", env!("CARGO_MANIFEST_DIR")), "")
}

fn find<'a>(diagnostics: &'a [Diagnostic], message: &str) -> Vec<&'a Diagnostic> {
    let found: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.message.contains(message))
        .collect();
    assert!(!found.is_empty(), "{message} missing: {diagnostics:#?}");
    found
}

#[test]
fn violations_point_at_the_reference_and_at_the_rule_that_rejects_it() {
    let analysis = inspect(Path::new(ROOT), &Default::default());
    assert!(analysis.valid, "{:?}", analysis.errors);
    let rule = |d: &Diagnostic| place(d.rule_location().expect("a rule note"));
    // (message, code, reference, rule): the rules of ui's outgoing section sit on lines
    // 6 and 7, and the three of line 7 differ by column.
    for (message, code, reference, at) in [
        (
            "crate::ui -> crate::store::Store violates outgoing deny(crate::store)",
            Code::Outgoing,
            (11, 9, 11, 28),
            (6, 13, 6, 17),
        ),
        (
            "crate::ui -> crate::clients::Client violates outgoing deny(crate::clients)",
            Code::Outgoing,
            (12, 9, 12, 31),
            (7, 30, 7, 34),
        ),
        (
            "crate::ui -> ::std::fs::read violates outgoing forbid(::std::fs)",
            Code::Outgoing,
            (13, 29, 13, 42),
            (7, 52, 7, 58),
        ),
        (
            "crate::store -> crate::ui::read violates incoming deny(crate::store)",
            Code::Incoming,
            (44, 25, 44, 40),
            (9, 20, 9, 24),
        ),
    ] {
        let [d] = find(&analysis.errors, message)[..] else {
            panic!("{message} is not unique");
        };
        assert_eq!(
            (d.level, d.code, &*d.message),
            (Level::Error, code, message)
        );
        assert_eq!(place(d.location.as_ref().unwrap()), reference, "{message}");
        assert_eq!(rule(d), at, "{message}");
        // The rule id and the note agree with the public rule list.
        let info = &analysis.rules[d.rule.unwrap()];
        assert_eq!(place(&info.location), at, "{message}");
        assert_eq!(d.notes[0].message, info.declaration());
    }

    // A for section applies one rule to both modules; every violation names its place.
    let selected = find(&analysis.errors, "violates outgoing deny(crate::store)");
    let places: Vec<_> = selected
        .iter()
        .filter(|d| d.message.starts_with("crate::features::"))
        .map(|d| (place(d.location.as_ref().unwrap()), rule(d)))
        .collect();
    assert_eq!(
        places,
        [
            ((24, 13, 24, 32), (19, 24, 19, 28)),
            // Two references on line 28, ordered by column.
            ((28, 22, 28, 41), (19, 24, 19, 28)),
            ((28, 44, 28, 63), (19, 24, 19, 28)),
        ]
    );
    let owners: Vec<_> = selected
        .iter()
        .map(|d| analysis.rules[d.rule.unwrap()].owner.as_str())
        .filter(|owner| owner.starts_with("crate::features"))
        .collect();
    assert_eq!(
        owners,
        [
            "crate::features::one",
            "crate::features::two",
            "crate::features::two"
        ]
    );
    let block = &analysis.blocks[analysis.rules[selected[1].rule.unwrap()].block];
    assert!(
        block.site.ends_with(&format!("{ROOT}:17")),
        "{}",
        block.site
    );
    assert_eq!(place(&block.location), (18, 9, 18, 12));
}

#[test]
fn path_violations_start_at_their_first_step_and_note_every_step() {
    let analysis = inspect(Path::new(ROOT), &Default::default());
    let [cycle] = find(&analysis.errors, "violates acyclic()")[..] else {
        panic!("one cycle expected");
    };
    assert_eq!(cycle.code, Code::Acyclic);
    assert_eq!(place(cycle.rule_location().unwrap()), (33, 9, 33, 16));
    assert_eq!(place(cycle.location.as_ref().unwrap()), (38, 17, 38, 28));
    let [transitive] = find(&analysis.errors, "deny_transitive")[..] else {
        panic!("one transitive path expected");
    };
    assert_eq!(transitive.code, Code::DenyTransitive);
    // The message names the rule as declared; the matched definition ends the path.
    assert_eq!(
        transitive.message,
        "crate::graph::b -> crate::store -> crate::clients::Client \
         violates outgoing deny_transitive(crate::clients)"
    );
    assert_eq!(place(transitive.rule_location().unwrap()), (35, 13, 35, 28));
    let steps: Vec<_> = transitive
        .notes
        .iter()
        .filter(|n| n.label == "step")
        .map(|n| (n.message.as_str(), place(n.location.as_ref().unwrap())))
        .collect();
    assert_eq!(
        steps,
        [
            ("crate::graph::b -> crate::store", (39, 53, 39, 71)),
            ("crate::store -> crate::clients::Client", (43, 22, 43, 44)),
        ]
    );
    assert_eq!(
        relative(transitive),
        format!(
            "crate::graph::b -> crate::store -> crate::clients::Client violates outgoing \
             deny_transitive(crate::clients) at {ROOT}:35\n  \
             {ROOT}:39: crate::graph::b -> crate::store\n  \
             {ROOT}:43: crate::store -> crate::clients::Client"
        )
    );
    let path = &analysis.paths[analysis
        .paths
        .iter()
        .position(|p| Some(p.rule) == transitive.rule)
        .unwrap()];
    assert_eq!(Some(&path.locations[0]), transitive.location.as_ref());
    // The public path keeps the modules and names the definition apart.
    assert_eq!(path.path.last().unwrap(), "crate::clients");
    assert_eq!(path.item.as_deref(), Some("crate::clients::Client"));
}

#[test]
fn warnings_point_at_their_rule() {
    let analysis = inspect(Path::new(ROOT), &Default::default());
    let warnings: Vec<_> = analysis
        .warnings
        .iter()
        .map(|w| {
            assert_eq!(w.level, Level::Warning);
            (
                w.code.name(),
                place(w.location.as_ref().unwrap()),
                analysis.rules[w.rule.unwrap()].owner.as_str(),
            )
        })
        .collect();
    assert_eq!(
        warnings,
        [
            // The second rule of line 7.
            ("unused_allow", (7, 13, 7, 18), "crate::ui"),
            // One acyclic() of a for section, reported for each module at the same place.
            ("ineffective_rule", (20, 13, 20, 20), "crate::features::one"),
            ("ineffective_rule", (20, 13, 20, 20), "crate::features::two"),
        ]
    );
    assert_eq!(
        relative(&analysis.warnings[0]),
        format!("unused_allow: {ROOT}:7: unused allow(::unused) in crate::ui")
    );
}

#[test]
fn parse_errors_point_at_the_failing_token() {
    let cfg = cargo_cfg([("CARGO_CFG_FEATURE".into(), "broken".into())]);
    let analysis = inspect(Path::new(ROOT), &cfg);
    assert!(!analysis.valid);
    let [error] = &analysis.errors[..] else {
        panic!("{:?}", analysis.errors);
    };
    assert_eq!(error.code, Code::Declaration);
    // `permit` on the fourth line of the invocation at line 53, not the macro path.
    assert_eq!(place(error.location.as_ref().unwrap()), (56, 30, 56, 36));
    assert_eq!(
        relative(error),
        format!("{ROOT}:56: expected allow, allow_only, deny, deny_transitive, expect, forbid or default")
    );
}

#[test]
fn check_prints_two_references_on_one_line_once() {
    // Line 28 of the fixture holds two references to the same item: two diagnostics.
    let analysis = inspect(Path::new(ROOT), &Default::default());
    let twins = find(
        &analysis.errors,
        "crate::features::two -> crate::store::Store",
    );
    assert_eq!(twins.len(), 2);
    assert_eq!(twins[0].to_string(), twins[1].to_string());
    let lines = import_guard_build::display_lines(&analysis.errors);
    assert_eq!(lines.len(), analysis.errors.len() - 1);
    // The build-script report lists that line once, in the order of the diagnostics.
    let panic = std::panic::catch_unwind(|| import_guard_build::check(ROOT)).unwrap_err();
    let report = panic.downcast_ref::<String>().expect("a panic message");
    assert_eq!(
        *report,
        format!("architecture violations:\n{}", lines.join("\n"))
    );
    assert_eq!(
        report
            .matches("crate::features::two -> crate::store::Store")
            .count(),
        1,
        "{report}"
    );
}
