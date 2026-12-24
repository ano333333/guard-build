//! A rule's `reason = "..."` is a note of the diagnostics the rule causes.
use import_guard_build::{Analysis, Code, Diagnostic, Operation, inspect};
use std::path::Path;

const ROOT: &str = "tests/reasons/lib.rs";

fn analysis() -> Analysis {
    let analysis = inspect(Path::new(ROOT), &Default::default());
    assert!(analysis.valid, "{:?}", analysis.errors);
    analysis
}

/// The one diagnostic whose message is `message`.
fn find<'a>(diagnostics: &'a [Diagnostic], message: &str) -> &'a Diagnostic {
    let found: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.message == message)
        .collect();
    let [one] = found[..] else {
        panic!("{message}: {} found in {diagnostics:#?}", found.len());
    };
    one
}

/// The messages of the `reason` notes, each of which has no location.
fn reasons(diagnostic: &Diagnostic) -> Vec<&str> {
    diagnostic
        .notes
        .iter()
        .filter(|n| n.label == "reason")
        .map(|n| {
            assert_eq!(n.location, None);
            n.message.as_str()
        })
        .collect()
}

/// The text of a diagnostic with paths relative to the package directory.
fn text(diagnostic: &Diagnostic) -> String {
    diagnostic
        .to_string()
        .replace(&format!("{}/", env!("CARGO_MANIFEST_DIR")), "")
}

#[test]
fn a_direct_violation_shows_the_reason_of_the_rule_that_decided_it() {
    let analysis = analysis();
    for (message, code, reason) in [
        (
            "crate::ui -> crate::stores::Store violates outgoing deny(crate::stores)",
            Code::Outgoing,
            "change state through a Request",
        ),
        (
            "crate::ui -> ::std::fs::read violates outgoing forbid(::std::fs)",
            Code::Outgoing,
            "file access belongs to clients",
        ),
        (
            "crate::only -> crate::plain::Plain violates outgoing allow_only(crate::vos)",
            Code::Outgoing,
            "only value objects",
        ),
        (
            "crate::defaulted -> crate::plain::Plain violates outgoing default(local, deny)",
            Code::Outgoing,
            "allow dependencies explicitly",
        ),
        (
            "crate::twice -> crate::stores::Store violates incoming deny(crate::twice)",
            Code::Incoming,
            "twice stays away from state",
        ),
        // child has no rule for these paths: the rules of ui decide, with their reasons.
        (
            "crate::ui::child -> crate::stores::Store violates outgoing deny(crate::stores)",
            Code::Outgoing,
            "change state through a Request",
        ),
        (
            "crate::ui::child -> ::std::fs::read violates outgoing forbid(::std::fs)",
            Code::Outgoing,
            "file access belongs to clients",
        ),
    ] {
        let d = find(&analysis.errors, message);
        assert_eq!(d.code, code, "{message}");
        assert_eq!(reasons(d), [reason], "{message}");
        // The reason follows the note of its rule and is the rule's own.
        assert_eq!(
            (d.notes[0].label.as_str(), d.notes[1].label.as_str()),
            ("rule", "reason")
        );
        let rule = &analysis.rules[d.rule.unwrap()];
        assert_eq!(rule.reason.as_deref(), Some(reason), "{message}");
        assert!(!rule.declaration().contains("reason"), "{message}");
        assert!(!rule.arguments().contains("reason"), "{message}");
    }
    let d = find(
        &analysis.errors,
        "crate::ui -> crate::stores::Store violates outgoing deny(crate::stores)",
    );
    assert_eq!(
        text(d),
        format!(
            "{ROOT}:17: crate::ui -> crate::stores::Store violates outgoing deny(crate::stores) \
             at {ROOT}:10\n  reason: change state through a Request"
        )
    );
}

#[test]
fn a_rule_without_a_reason_reports_as_before() {
    let analysis = analysis();
    let d = find(
        &analysis.errors,
        "crate::ui -> crate::plain::Plain violates outgoing deny(crate::plain)",
    );
    assert_eq!(d.notes.len(), 1);
    assert_eq!(d.notes[0].label, "rule");
    assert_eq!(analysis.rules[d.rule.unwrap()].reason, None);
    assert_eq!(
        text(d),
        format!(
            "{ROOT}:18: crate::ui -> crate::plain::Plain violates outgoing deny(crate::plain) \
             at {ROOT}:12"
        )
    );
}

#[test]
fn path_violations_show_the_reason_of_their_rule_before_the_steps() {
    let analysis = analysis();
    for (message, code, reason, steps) in [
        (
            "crate::ui -> crate::requests -> crate::clients::Client violates outgoing \
             deny_transitive(crate::clients)",
            Code::DenyTransitive,
            "ui reaches clients only through requests",
            2,
        ),
        (
            "crate::cyclic::a -> crate::cyclic::b -> crate::cyclic::a violates acyclic()",
            Code::Acyclic,
            // A raw string keeps its quotes.
            "keep \"cyclic\" one-way",
            2,
        ),
    ] {
        let d = find(&analysis.errors, message);
        assert_eq!(d.code, code);
        assert_eq!(reasons(d), [reason], "{message}");
        let labels: Vec<_> = d.notes.iter().map(|n| n.label.as_str()).collect();
        assert_eq!(labels[..2], ["rule", "reason"]);
        assert_eq!(labels[2..], vec!["step"; steps]);
        assert_eq!(
            analysis.rules[d.rule.unwrap()].reason.as_deref(),
            Some(reason)
        );
        assert_eq!(
            text(d).lines().nth(1),
            Some(&*format!("  reason: {reason}"))
        );
    }
    let acyclic = analysis
        .rules
        .iter()
        .find(|r| r.operation == Operation::Acyclic)
        .unwrap();
    assert_eq!(acyclic.declaration(), "acyclic()");
}

#[test]
fn a_shared_default_shows_the_first_reason_in_declaration_order() {
    let analysis = analysis();
    // allow_only(crate::vos), default(deny, reason) and default(local, deny, reason) all
    // deny local paths by default: the first rule is reported, with the first reason.
    let local = find(
        &analysis.errors,
        "crate::merged -> crate::plain::Plain violates outgoing allow_only(crate::vos)",
    );
    assert_eq!(reasons(local), ["the first reason of the shared default"]);
    assert_eq!(analysis.rules[local.rule.unwrap()].reason, None);
    // Only default(deny) covers external paths.
    let external = find(
        &analysis.errors,
        "crate::merged -> ::serde::Serialize violates outgoing default(deny)",
    );
    assert_eq!(
        reasons(external),
        ["the first reason of the shared default"]
    );
}

#[test]
fn unused_allow_shows_the_reason_of_the_allow_and_other_warnings_none() {
    let analysis = analysis();
    let unused = find(&analysis.warnings, "unused allow(::unused) in crate::ui");
    assert_eq!(reasons(unused), ["kept for the next migration"]);
    assert_eq!(
        text(unused),
        format!(
            "unused_allow: {ROOT}:13: unused allow(::unused) in crate::ui\n  \
             reason: kept for the next migration"
        )
    );
    let plain = find(
        &analysis.warnings,
        "unused allow(::unexplained) in crate::ui",
    );
    assert!(plain.notes.is_empty());
    // Two denies that differ only by their reason are one rule written twice, and the
    // warning about them carries neither reason.
    let redundant: Vec<_> = analysis
        .warnings
        .iter()
        .filter(|w| w.code == Code::Lint("redundant_rule"))
        .collect();
    let [redundant] = redundant[..] else {
        panic!("{:#?}", analysis.warnings);
    };
    assert_eq!(
        text(redundant),
        format!(
            "redundant_rule: {ROOT}:59: outgoing deny(crate::plain) in crate::twice repeats \
             outgoing deny(crate::plain) at {ROOT}:58"
        )
    );
    assert!(redundant.notes.is_empty());
    let twice: Vec<_> = analysis
        .rules
        .iter()
        .filter(|r| r.owner == "crate::twice")
        .map(|r| r.reason.as_deref())
        .collect();
    assert_eq!(twice, [Some("one"), Some("another")]);
}
