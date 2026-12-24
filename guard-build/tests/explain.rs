//! `Analysis::explain` gives a reference the verdicts `check` gives it in the code.
mod common;

use import_guard_build::{
    Analysis, CheckTrace, Direction, Effect, Explanation, Outcome, Query, Reference, Scope, Verdict,
};

/// The query that describes an extracted reference, and whether it describes the written
/// path too. A query cannot say which modules a path names, only that it is written
/// through the defining module (`deep`), which names that module and its ancestors.
/// That is exact for a reference that names nothing, and for one that names the defining
/// module and nothing outside the ancestors of it. Any other reference is asked without
/// `deep` and compared without its `incoming(deep)` check.
fn query(reference: &Reference) -> (Query, bool) {
    let target = reference.target.as_deref();
    let through = |module: &str| {
        reference.named.iter().any(|n| n == module)
            && (reference.named.iter())
                .all(|n| module == n || module.starts_with(&format!("{n}::")))
    };
    let deep = target.is_some_and(through);
    let exact = deep || reference.named.is_empty();
    let mut assume: Vec<Scope> = reference.usage.map(Scope::Usage).into_iter().collect();
    if deep {
        assume.push(Scope::Deep);
    }
    let query = Query {
        source: reference.source.clone(),
        target: reference.item.clone(),
        assume,
    };
    (query, exact)
}

fn verdicts(checks: &[(Direction, Verdict)], deep: bool) -> Vec<String> {
    (checks.iter())
        .filter(|(direction, _)| deep || *direction != Direction::DEEP)
        .map(|(direction, verdict)| format!("{} {verdict:?}", direction.keyword()))
        .collect()
}

/// What the trace of a check says the verdict is: the nearest forbid, else the first
/// layer that decided.
fn told(check: &CheckTrace) -> Verdict {
    let applied = || check.layers.iter().filter(|l| l.skipped.is_none());
    let forbid = applied()
        .flat_map(|l| &l.rules)
        .find(|r| r.effect == Effect::Forbids);
    match forbid {
        Some(forbid) => Verdict::Denied(forbid.rule),
        None => applied()
            .find_map(|l| l.outcome)
            .unwrap_or(Verdict::Unconstrained),
    }
}

/// The trace agrees with itself and with the verdict it comes with.
fn coherent(analysis: &Analysis, explanation: &Explanation, context: &str) {
    for check in &explanation.checks {
        let context = format!("{context} {}", check.direction.keyword());
        assert_eq!(told(check), check.verdict, "{context}");
        let mut decided = false;
        for layer in &check.layers {
            let context = format!("{context} at {}", layer.owner);
            if layer.skipped.is_some() {
                assert!(layer.declared && layer.rules.is_empty(), "{context}");
                assert_eq!(layer.outcome, None, "{context}");
                continue;
            }
            assert_eq!(layer.above, decided, "{context}");
            // Each rule is listed once, however many of its targets match.
            for (index, rule) in layer.rules.iter().enumerate() {
                assert!(
                    layer.rules[..index].iter().all(|r| r.rule != rule.rule),
                    "{context}: {}",
                    analysis.rules[rule.rule].declaration()
                );
            }
            assert!(layer.declared || layer.rules.is_empty(), "{context}");
            for rule in &layer.rules {
                let info = &analysis.rules[rule.rule];
                assert_eq!(info.owner, layer.owner, "{context}");
                assert!(info.directions.contains(&check.direction), "{context}");
                assert!(info.matched, "{context}: {}", info.declaration());
                // A default has no target, every other rule the one that matched.
                assert_eq!(
                    rule.target.is_none(),
                    rule.effect == Effect::DefaultUsed,
                    "{context}"
                );
                if let Some(target) = &rule.target {
                    assert!(info.targets.contains(target), "{context}");
                }
                // Above the deciding layer only forbids are asked.
                if layer.above {
                    assert!(
                        matches!(rule.effect, Effect::Forbids | Effect::MatchedOnly),
                        "{context}"
                    );
                }
                // The rule that decides is the one the verdict names.
                if matches!(rule.effect, Effect::Forbids | Effect::Decided) {
                    assert!(
                        matches!(check.verdict, Verdict::Allowed(id) | Verdict::Denied(id) if id == rule.rule),
                        "{context}"
                    );
                }
            }
            decided |= (layer.rules.iter()).any(|r| {
                matches!(r.effect, Effect::Decided | Effect::DefaultUsed)
                    || matches!(r.effect, Effect::Overridden { by } if
                        analysis.rules[by].owner != layer.owner
                            || analysis.rules[by].operation == import_guard_build::Operation::Forbid)
            });
        }
        // An expect that let the check pass says what happens without it.
        assert_eq!(
            check.expects.is_empty(),
            check.without_expects.is_none(),
            "{context}"
        );
    }
    let overall = if explanation
        .checks
        .iter()
        .any(|c| matches!(c.verdict, Verdict::Denied(_)))
    {
        Outcome::Denied
    } else if explanation
        .checks
        .iter()
        .any(|c| matches!(c.verdict, Verdict::Allowed(_)))
    {
        Outcome::Allowed
    } else {
        Outcome::Unconstrained
    };
    assert_eq!(explanation.decision, overall, "{context}");
}

/// Every reference of every fixture that is no qualifier gets from `explain` the checks
/// and verdicts `check` gave it. A qualifier (the `Type` of `Type::member`) is no
/// reference a query can describe.
#[test]
fn explain_agrees_with_check_on_every_reference_of_every_fixture() {
    let (mut compared, mut partly, mut denied, mut cases_compared) = (0, 0, 0, 0);
    let mut ambiguous = 0;
    for case in common::cases() {
        let analysis = case.inspect();
        if !analysis.valid {
            let error = analysis
                .explain(&Query {
                    source: "crate".into(),
                    target: "crate".into(),
                    assume: vec![],
                })
                .unwrap_err();
            assert_eq!(error, "declarations are invalid; decisions are unavailable");
            continue;
        }
        cases_compared += 1;
        for reference in analysis.references.iter().filter(|r| !r.qualifier) {
            let (query, exact) = query(reference);
            let context = format!("{}: {reference:?}", case.name);
            let explanation = analysis
                .explain(&query)
                .unwrap_or_else(|e| panic!("{context}: {e}"));
            assert_eq!(explanation.source, reference.source, "{context}");
            assert_eq!(explanation.item, reference.item, "{context}");
            // Several things have the path and the code names another than explain
            // reads it as: a module beside a macro, a macro beside a function.
            if !explanation.also.is_empty()
                && (explanation.module != reference.target || explanation.kind != reference.kind)
            {
                let other = match reference.target == Some(reference.item.clone()) {
                    true => None,
                    false => reference.kind,
                };
                assert!(explanation.also.contains(&other), "{context}");
                ambiguous += 1;
                continue;
            }
            assert!(!explanation.same_module, "{context}");
            assert_eq!(explanation.module, reference.target, "{context}");
            // A path no definition has, read from macro tokens through a re-export, has
            // its kind in the code only.
            if explanation.guessed {
                assert_eq!(explanation.kind, None, "{context}");
            } else {
                assert_eq!(explanation.kind, reference.kind, "{context}");
            }
            let real: Vec<_> = (reference.checks.iter())
                .filter(|c| !explanation.guessed || !matches!(c.direction.scope, Scope::Kind(_)))
                .map(|c| (c.direction.clone(), c.verdict))
                .collect();
            let explained: Vec<_> = (explanation.checks.iter())
                .map(|c| (c.direction.clone(), c.verdict))
                .collect();
            assert_eq!(
                verdicts(&explained, exact),
                verdicts(&real, exact),
                "{context}"
            );
            coherent(&analysis, &explanation, &context);
            compared += 1;
            partly += usize::from(!exact || explanation.guessed);
            denied += usize::from(reference.violates());
            if exact && !explanation.guessed {
                assert_eq!(
                    explanation.decision == Outcome::Denied,
                    reference.violates(),
                    "{context}"
                );
            }
        }
    }
    // The fixtures are worth the comparison.
    assert!(cases_compared > 30, "{cases_compared}");
    assert!(compared > 900, "{compared}");
    assert!(denied > 100, "{denied}");
    assert!(partly * 20 < compared, "{partly} of {compared}");
    assert!(ambiguous * 100 < compared, "{ambiguous} of {compared}");
    println!("compared {compared} ({partly} partly, {denied} denied), ambiguous {ambiguous}");
}
