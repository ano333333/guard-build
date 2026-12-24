//! `expect(...)` allows like `allow`, and is reported once no reference needs it.
use import_guard_build::{
    Analysis, Code, Diagnostic, Operation, RuleInfo, Status, Verdict, cargo_cfg, inspect,
};
use std::path::Path;

const ROOT: &str = "tests/expect/lib.rs";

fn analysis() -> Analysis {
    let analysis = inspect(Path::new(ROOT), &Default::default());
    assert!(analysis.valid, "{:?}", analysis.errors);
    analysis
}

/// The one expect of `owner` with these targets, in a section spelled `directions`.
fn expect<'a>(analysis: &'a Analysis, owner: &str, declaration: &str) -> &'a RuleInfo {
    let found: Vec<_> = (analysis.rules.iter())
        .filter(|r| r.owner == owner && r.declaration() == declaration)
        .collect();
    let [rule] = found[..] else {
        panic!("{owner} {declaration}: {} found", found.len());
    };
    assert_eq!(rule.operation, Operation::Expect);
    rule
}

fn unfulfilled(analysis: &Analysis) -> Vec<&Diagnostic> {
    (analysis.warnings.iter())
        .filter(|w| w.code == Code::Lint("unfulfilled_expect"))
        .collect()
}

fn warned(analysis: &Analysis, rule: &RuleInfo) -> bool {
    unfulfilled(analysis)
        .iter()
        .any(|w| w.rule == Some(rule.id))
}

#[test]
fn the_six_situations_of_the_specification() {
    let analysis = analysis();
    for (owner, declaration, excused) in [
        // The parent denies, the child expects: one check for each of its two references.
        (
            "crate::parent_denies::child",
            "outgoing expect(crate::legacy)",
            2,
        ),
        // Without the expect the allow_only of the same layer denies by default.
        (
            "crate::beside_allow_only",
            "outgoing expect(crate::legacy)",
            1,
        ),
        // Nothing denies the reference.
        ("crate::nothing_denies", "outgoing expect(crate::legacy)", 0),
        // Denied, but no reference to the excepted path.
        (
            "crate::no_reference",
            "outgoing expect(crate::legacy::x)",
            0,
        ),
        // An allow of the same layer permits it anyway.
        (
            "crate::beside_allow::child",
            "outgoing expect(crate::legacy)",
            0,
        ),
        // The child's allow decides, the parent's expect is not consulted.
        ("crate::child_allows", "outgoing expect(crate::legacy)", 0),
    ] {
        let rule = expect(&analysis, owner, declaration);
        assert_eq!(rule.excused, excused, "{owner}");
        assert_eq!(warned(&analysis, rule), excused == 0, "{owner}");
    }
    // No reference is a violation: an expect allows whether or not it is needed.
    assert!(analysis.errors.is_empty(), "{:?}", analysis.errors);
    assert!(analysis.references.iter().all(|r| !r.violates()));
    // Only expects count, and an expect never gets unused_allow.
    for rule in &analysis.rules {
        assert!(rule.operation == Operation::Expect || rule.excused == 0);
    }
    assert!(
        (analysis.warnings.iter()).all(|w| w.code != Code::Lint("unused_allow")),
        "{:?}",
        analysis.warnings
    );
}

#[test]
fn the_warning_names_the_rule_and_carries_its_reason() {
    let analysis = analysis();
    let rule = expect(
        &analysis,
        "crate::nothing_denies",
        "outgoing expect(crate::legacy)",
    );
    let [warning] = unfulfilled(&analysis)
        .into_iter()
        .filter(|w| w.rule == Some(rule.id))
        .collect::<Vec<_>>()[..]
    else {
        panic!("one warning for the rule");
    };
    let text = warning
        .to_string()
        .replace(&format!("{}/", env!("CARGO_MANIFEST_DIR")), "");
    assert_eq!(
        text,
        "unfulfilled_expect: tests/expect/lib.rs:39: expect(crate::legacy) in \
         crate::nothing_denies: no reference needs this exception\n  reason: nothing forbids this"
    );
    assert_eq!(warning.location.as_ref(), Some(&rule.location));
    // The reference it matched is allowed by it all the same.
    assert_eq!((rule.decisions, rule.matched), (1, true));
    // Without a reason there is no note.
    let rule = expect(
        &analysis,
        "crate::no_reference",
        "outgoing expect(crate::legacy::x)",
    );
    let warning = unfulfilled(&analysis)
        .into_iter()
        .find(|w| w.rule == Some(rule.id))
        .unwrap();
    assert!(warning.notes.is_empty(), "{warning:?}");
    assert!(!rule.matched);
}

#[test]
fn a_fulfilled_expect_allows_silently() {
    let analysis = analysis();
    let rule = expect(
        &analysis,
        "crate::parent_denies::child",
        "outgoing expect(crate::legacy)",
    );
    let decided: Vec<_> = (analysis.references.iter())
        .filter(|r| {
            r.checks
                .iter()
                .any(|c| c.verdict == Verdict::Allowed(rule.id))
        })
        .map(|r| r.item.as_str())
        .collect();
    assert_eq!(decided, ["crate::legacy::Session", "crate::legacy::Old"]);
    assert_eq!((rule.decisions, rule.violations, rule.excused), (2, 0, 2));
    for diagnostic in analysis.errors.iter().chain(&analysis.warnings) {
        assert_ne!(diagnostic.rule, Some(rule.id), "{diagnostic}");
    }
}

#[test]
fn two_expects_of_one_layer_covering_one_reference_are_both_fulfilled() {
    let analysis = analysis();
    for declaration in [
        "outgoing expect(crate::legacy::x)",
        "outgoing expect(crate::legacy::x::X)",
    ] {
        let rule = expect(&analysis, "crate::twins", declaration);
        assert_eq!(rule.excused, 1, "{declaration}");
        assert!(!warned(&analysis, rule), "{declaration}");
    }
}

#[test]
fn expect_works_on_the_incoming_side_and_in_scoped_sections() {
    let analysis = analysis();
    for (owner, declaration, excused) in [
        ("crate::guarded", "incoming expect(crate::legacy_ui)", 1),
        (
            "crate::scoped",
            "outgoing(struct) expect(crate::legacy::Old)",
            1,
        ),
        (
            "crate::scoped",
            "outgoing(implement) expect(crate::legacy::Plugin)",
            1,
        ),
        // Nothing denies traits to crate::scoped.
        (
            "crate::scoped",
            "outgoing(trait) expect(crate::legacy::Plugin)",
            0,
        ),
        (
            "crate::ranged",
            "incoming(item = crate::ranged::Secret) expect(crate::ranged_user)",
            1,
        ),
        // No rule of the range of Open denies anyone.
        (
            "crate::ranged",
            "incoming(item = crate::ranged::Open) expect(crate::ranged_user)",
            0,
        ),
    ] {
        let rule = expect(&analysis, owner, declaration);
        assert_eq!(rule.excused, excused, "{owner} {declaration}");
        assert_eq!(
            warned(&analysis, rule),
            excused == 0,
            "{owner} {declaration}"
        );
    }
    // The effective pairs count an expect as an allow.
    let pairs = analysis.effective(&[]);
    let pair = |source: &str, target: &str| {
        (pairs.iter())
            .find(|p| p.source == source && p.target == target)
            .unwrap()
    };
    let guarded = expect(
        &analysis,
        "crate::guarded",
        "incoming expect(crate::legacy_ui)",
    );
    let allowed = pair("crate::legacy_ui", "crate::guarded");
    assert_eq!(allowed.incoming.status, Status::Allowed);
    assert_eq!(allowed.incoming.rules, [guarded.id]);
    assert_eq!(
        pair("crate::a", "crate::guarded").incoming.status,
        Status::Denied
    );
    assert_eq!(
        pair("crate::parent_denies::child", "crate::legacy").status,
        Status::Allowed
    );
}

#[test]
fn an_expect_another_lint_explains_is_not_reported_twice() {
    let analysis = analysis();
    let lints = |rule: &RuleInfo| -> Vec<&str> {
        let mut names: Vec<_> = (analysis.warnings.iter())
            .filter(|w| w.rule == Some(rule.id))
            .map(|w| w.code.name())
            .collect();
        names.sort();
        names
    };
    let owner = "crate::explained";
    let missing = expect(&analysis, owner, "outgoing expect(crate::missing)");
    assert_eq!(lints(missing), ["unknown_target"]);
    let inner = expect(&analysis, owner, "outgoing expect(crate::explained::inner)");
    assert_eq!(lints(inner), ["ineffective_rule"]);
    // redundant_rule compares expects with each other, and both stay unfulfilled.
    let twice: Vec<_> = (analysis.rules.iter())
        .filter(|r| r.owner == owner && r.declaration() == "outgoing expect(crate::a::b)")
        .collect();
    assert_eq!(twice.len(), 2);
    assert_eq!(lints(twice[0]), ["unfulfilled_expect"]);
    assert_eq!(lints(twice[1]), ["redundant_rule", "unfulfilled_expect"]);
    // An allow and an expect with the same targets are different rules.
    let beside = expect(
        &analysis,
        "crate::beside_allow::child",
        "outgoing expect(crate::legacy)",
    );
    assert_eq!(lints(beside), ["unfulfilled_expect"]);
}

#[test]
fn expect_conflicts_with_forbid_and_with_a_deny_of_the_same_paths() {
    let cfg = cargo_cfg([("CARGO_CFG_FEATURE".into(), "conflict".into())]);
    let analysis = inspect(Path::new(ROOT), &cfg);
    assert!(!analysis.valid);
    let errors: Vec<_> = analysis.errors.iter().map(ToString::to_string).collect();
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert!(
        errors.iter().any(
            |e| e.contains("crate::conflicts::child outgoing: expect(crate::a::b)")
                && e.contains("overlaps forbid(crate::a) of crate::conflicts")
                && e.contains("cannot be overridden")
        ),
        "{errors:#?}"
    );
    assert!(
        errors.iter().any(|e| e.contains(
            "crate::conflicts::same outgoing: ambiguous architecture rules (equivalent): \
             expect(crate::legacy)"
        ) && e.contains("deny(crate::legacy)")),
        "{errors:#?}"
    );
    assert!(analysis.errors.iter().all(|e| e.code == Code::Conflict));
    // Invalid declarations give no warnings and no counts.
    assert!(analysis.warnings.is_empty());
    assert!(analysis.rules.iter().all(|r| r.excused == 0));
}

#[test]
fn strict_mode_rejects_an_unfulfilled_expect() {
    let root = Path::new(ROOT);
    import_guard_build::check(root);
    let panic = std::panic::catch_unwind(|| import_guard_build::check_strict(root)).unwrap_err();
    let message = panic.downcast_ref::<String>().expect("a formatted panic");
    assert!(
        message.contains("unfulfilled_expect: ")
            && message.contains("expect(crate::legacy) in crate::nothing_denies")
            && message.contains("\n  reason: nothing forbids this"),
        "{message}"
    );
    // The fulfilled ones are no part of it.
    assert!(
        !message.contains("crate::parent_denies::child"),
        "{message}"
    );
}
