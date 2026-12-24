//! `incoming(deep)`: a reference written through a module below the owner is checked,
//! one written through the owner is not.
use import_guard_build::{Analysis, Code, Direction, Reference, Scope, Status, Verdict, inspect};
use std::path::Path;

const ROOT: &str = "tests/deep/lib.rs";

fn analysis() -> Analysis {
    inspect(Path::new(ROOT), &Default::default())
}

/// The line of the fixture that ends with the marker `// @name`.
fn line(marker: &str) -> usize {
    let text = std::fs::read_to_string(ROOT).unwrap();
    let ending = format!("// @{marker}");
    let found: Vec<_> = (text.lines().enumerate())
        .filter(|(_, l)| l.ends_with(&ending))
        .map(|(index, _)| index + 1)
        .collect();
    let [line] = found[..] else {
        panic!("@{marker}: {} lines", found.len());
    };
    line
}

/// The references on the marked line that are no qualifiers and name a local definition.
fn at<'a>(analysis: &'a Analysis, marker: &str) -> Vec<&'a Reference> {
    let line = line(marker);
    (analysis.references.iter())
        .filter(|r| r.location.line == line && !r.qualifier && r.target.is_some())
        .collect()
}

/// The one such reference to `item`.
fn one<'a>(analysis: &'a Analysis, marker: &str, item: &str) -> &'a Reference {
    let found: Vec<_> = (at(analysis, marker).into_iter())
        .filter(|r| r.item == item)
        .collect();
    let [reference] = found[..] else {
        panic!("@{marker} {item}: {} references", found.len());
    };
    reference
}

/// The verdict of incoming(deep) for the reference, None when it was not checked.
fn deep(reference: &Reference) -> Option<Verdict> {
    let found: Vec<_> = (reference.checks.iter())
        .filter(|c| c.direction == Direction::DEEP)
        .collect();
    assert!(found.len() <= 1, "{reference:?}");
    found.first().map(|c| c.verdict)
}

fn denied(reference: &Reference) -> bool {
    matches!(deep(reference), Some(Verdict::Denied(_)))
}

fn messages(analysis: &Analysis, marker: &str) -> Vec<String> {
    let line = line(marker);
    (analysis.errors.iter())
        .filter(|e| e.location.as_ref().is_some_and(|l| l.line == line))
        .map(|e| {
            e.to_string()
                .replace(&format!("{}/", env!("CARGO_MANIFEST_DIR")), "")
        })
        .collect()
}

const USER: &str = "crate::domain::internal::User";
const INTERNAL: &str = "crate::domain::internal";

#[test]
fn paths_through_a_submodule_violate() {
    let analysis = analysis();
    assert!(analysis.valid, "{:?}", analysis.errors);
    for (marker, item) in [
        ("use", USER),
        ("expression", "crate::domain::internal::User::new"),
        ("module", INTERNAL),
        ("glob", INTERNAL),
        ("group", USER),
        ("alias", INTERNAL),
        ("aliased", USER),
    ] {
        let reference = one(&analysis, marker, item);
        assert_eq!(reference.source, "crate::ui");
        assert!(denied(reference), "@{marker}: {reference:?}");
        assert!(reference.named.iter().any(|m| m == INTERNAL), "@{marker}");
        // Nothing else of the fixture constrains it.
        let others = (reference.checks.iter()).filter(|c| c.direction != Direction::DEEP);
        assert!(
            others.clone().all(|c| c.verdict == Verdict::Unconstrained),
            "@{marker}"
        );
        assert_eq!(messages(&analysis, marker).len(), 1, "@{marker}");
    }
    // The written path, outermost module first; an alias names what it stands for.
    let full = ["crate", "crate::domain", INTERNAL];
    for (marker, item) in [
        ("use", USER),
        ("expression", "crate::domain::internal::User::new"),
        ("module", INTERNAL),
        ("glob", INTERNAL),
        ("group", USER),
        ("alias", INTERNAL),
    ] {
        assert_eq!(one(&analysis, marker, item).named, full, "@{marker}");
    }
    assert_eq!(one(&analysis, "aliased", USER).named, [INTERNAL]);
}

#[test]
fn the_diagnostic_names_the_rule_and_its_reason() {
    let analysis = analysis();
    assert_eq!(
        messages(&analysis, "use"),
        [format!(
            "tests/deep/lib.rs:{}: crate::ui -> crate::domain::internal::User violates \
             incoming(deep) allow_only(crate::service) at tests/deep/lib.rs:7\n  reason: \
             domain の型は crate::domain から import する",
            line("use")
        )]
    );
    let line = line("use");
    let error = (analysis.errors.iter())
        .find(|e| e.location.as_ref().is_some_and(|l| l.line == line))
        .unwrap();
    assert_eq!(error.code, Code::Incoming);
    let rule = &analysis.rules[error.rule.unwrap()];
    assert_eq!(
        rule.declaration(),
        "incoming(deep) allow_only(crate::service)"
    );
    assert_eq!(rule.directions, [Direction::DEEP]);
    assert_eq!(rule.directions[0].scope, Scope::Deep);
    // Seven denied in ui, one allowed in service.
    assert_eq!(
        (rule.violations, rule.decisions, rule.matched),
        (7, 8, true)
    );
}

#[test]
fn paths_through_the_owner_and_exceptions_pass() {
    let analysis = analysis();
    // Through the owner: nothing below it is named, so no layer applies.
    let facade = one(&analysis, "facade", USER);
    assert_eq!(facade.named, ["crate", "crate::domain"]);
    assert_eq!(deep(facade), None);
    // A name a use brought in names no module at all.
    for marker in ["imported", "after-use"] {
        for reference in at(&analysis, marker) {
            assert!(reference.named.is_empty(), "{reference:?}");
            assert_eq!(deep(reference), None);
        }
        assert!(!at(&analysis, marker).is_empty());
        assert!(messages(&analysis, marker).is_empty());
    }
    // The target of allow_only.
    let service = one(&analysis, "service", USER);
    assert!(matches!(deep(service), Some(Verdict::Allowed(_))));
    assert!(!service.violates());
    // The owner's own re-export names its child but is inside the owner's subtree.
    let own = one(&analysis, "own", USER);
    assert_eq!(own.source, "crate::domain");
    assert_eq!(own.named, [INTERNAL]);
    assert_eq!(deep(own), None);
    for marker in ["facade", "service", "own"] {
        assert!(messages(&analysis, marker).is_empty(), "@{marker}");
    }
}

#[test]
fn method_calls_and_macro_tokens_are_not_deep() {
    let analysis = analysis();
    // `crate::domain::make().save()`: the method has no written path, and the function
    // is named through the owner.
    let save = one(&analysis, "method", "crate::domain::internal::User::save");
    assert!(save.named.is_empty());
    assert_eq!(deep(save), None);
    assert_eq!(deep(one(&analysis, "method", "crate::domain::make")), None);
    // `vec![crate::domain::internal::User::new()]`: read from the tokens, no named modules.
    let tokens = one(&analysis, "tokens", "crate::domain::internal::User::new");
    assert!(tokens.named.is_empty());
    assert_eq!(deep(tokens), None);
    for marker in ["method", "tokens"] {
        assert!(messages(&analysis, marker).is_empty(), "@{marker}");
    }
    // The qualifier of a member the owner defines is left to the member's reference.
    for marker in ["imported", "expression"] {
        let [qualifier] = qualifiers(&analysis, marker)[..] else {
            panic!("@{marker}: one qualifier");
        };
        assert_eq!(deep(qualifier), None, "@{marker}");
    }
    // Neither are external paths.
    for reference in analysis.references.iter().filter(|r| r.target.is_none()) {
        assert!(reference.named.is_empty(), "{reference:?}");
        assert_eq!(deep(reference), None);
    }
}

#[test]
fn nested_owners_each_judge_what_is_below_them() {
    let analysis = analysis();
    let rule = |verdict: Option<Verdict>| match verdict {
        Some(Verdict::Allowed(id) | Verdict::Denied(id)) => {
            let rule = &analysis.rules[id];
            (rule.owner.as_str(), rule.declaration())
        }
        other => panic!("{other:?}"),
    };
    // Below the child: deep for both, the child's layer decides first.
    let below = one(
        &analysis,
        "below-child",
        "crate::nested::domain::internal::sub::Y",
    );
    assert!(matches!(deep(below), Some(Verdict::Allowed(_))));
    assert_eq!(
        rule(deep(below)),
        (
            "crate::nested::domain::internal",
            "incoming(deep) allow(crate::nested::ui)".to_owned()
        )
    );
    // Ends in the child: not deep for the child, only the parent's layer judges.
    let inside = one(&analysis, "in-child", "crate::nested::domain::internal::X");
    assert!(denied(inside));
    assert_eq!(
        rule(deep(inside)),
        (
            "crate::nested::domain",
            "incoming(deep) deny(crate::nested::ui)".to_owned()
        )
    );
    assert!(messages(&analysis, "below-child").is_empty());
    assert_eq!(messages(&analysis, "in-child").len(), 1);
}

#[test]
fn an_allow_of_incoming_does_not_lift_it() {
    let analysis = analysis();
    let reference = one(
        &analysis,
        "beside",
        "crate::beside_incoming::domain::internal::User",
    );
    let verdict = |direction: Direction| {
        (reference.checks.iter())
            .find(|c| c.direction == direction)
            .map(|c| c.verdict)
    };
    assert!(matches!(
        verdict(Direction::INCOMING),
        Some(Verdict::Allowed(_))
    ));
    assert!(matches!(verdict(Direction::DEEP), Some(Verdict::Denied(_))));
    assert!(reference.violates());
    // incoming(deep) is the last check of a reference.
    assert_eq!(reference.checks.last().unwrap().direction, Direction::DEEP);
    assert_eq!(
        messages(&analysis, "beside"),
        [format!(
            "tests/deep/lib.rs:{}: crate::beside_incoming::ui -> \
             crate::beside_incoming::domain::internal::User violates incoming(deep) \
             default(local, deny) at tests/deep/lib.rs:86",
            line("beside")
        )]
    );
}

#[test]
fn expect_is_fulfilled_by_a_deep_reference_only() {
    let analysis = analysis();
    let expect = |owner: &str| {
        (analysis.rules.iter())
            .find(|r| r.owner == owner && r.declaration().starts_with("incoming(deep) expect("))
            .unwrap()
    };
    let unfulfilled = |id: usize| {
        (analysis.warnings.iter())
            .any(|w| w.code == Code::Lint("unfulfilled_expect") && w.rule == Some(id))
    };
    let needed = expect("crate::expected::domain");
    assert_eq!(needed.excused, 1);
    assert!(!unfulfilled(needed.id));
    let reference = one(
        &analysis,
        "expected",
        "crate::expected::domain::internal::User",
    );
    assert_eq!(deep(reference), Some(Verdict::Allowed(needed.id)));
    assert!(!reference.violates());
    // The only reference of ui goes through the owner: the expect matches nothing.
    let idle = expect("crate::unexpected::domain");
    assert_eq!((idle.excused, idle.matched), (0, false));
    assert!(unfulfilled(idle.id));
    assert_eq!(
        deep(one(
            &analysis,
            "unexpected",
            "crate::unexpected::domain::internal::User"
        )),
        None
    );
    let count = (analysis.warnings.iter())
        .filter(|w| w.code == Code::Lint("unfulfilled_expect"))
        .count();
    assert_eq!(count, 1);
}

#[test]
fn a_module_without_submodules_cannot_be_named_through() {
    let analysis = analysis();
    let warnings: Vec<_> = (analysis.warnings.iter())
        .filter(|w| w.code == Code::Lint("ineffective_rule"))
        .map(|w| (w.location.as_ref().unwrap().line, w.message.as_str()))
        .collect();
    assert_eq!(
        warnings,
        [
            (
                127,
                "incoming(deep) default(local, deny) in crate::leaf never applies: it has no \
                 submodules"
            ),
            // Only the deep half of a rule in two scopes.
            (
                137,
                "incoming(deep) deny(crate::mixed::ui) in crate::mixed::domain::internal never \
                 applies: it has no submodules"
            ),
        ]
    );
}

#[test]
fn a_rule_in_two_scopes_judges_each_by_itself() {
    let analysis = analysis();
    let item = "crate::mixed::domain::internal::P";
    // Through the owner, no construction: neither scope applies.
    let facade = one(&analysis, "mixed-facade", item);
    assert!(!facade.violates());
    assert_eq!(deep(facade), None);
    // Constructed through an imported name: construct denies, deep does not apply.
    let construct = one(&analysis, "mixed-construct", item);
    assert!(construct.violates());
    assert_eq!(deep(construct), None);
    // Named through the submodule in a type: deep denies, and there is no usage.
    let named = one(&analysis, "mixed-deep", item);
    assert!(denied(named));
    assert_eq!(named.usage, None);
    assert_eq!(
        analysis.rules[match deep(named) {
            Some(Verdict::Denied(id)) => id,
            other => panic!("{other:?}"),
        }]
        .declaration(),
        "incoming(deep, construct) deny(crate::mixed::ui)"
    );
}

#[test]
fn a_definition_outside_the_owner_is_not_checked() {
    let analysis = analysis();
    let reference = one(&analysis, "foreign", "crate::foreign::other::Thing");
    assert!(
        (reference.named.iter()).any(|m| m == "crate::foreign::domain::internal"),
        "{reference:?}"
    );
    assert_eq!(deep(reference), None);
    assert!(!reference.violates());
}

#[test]
fn named_modules_follow_the_path_as_written() {
    let analysis = analysis();
    let (root, domain) = ("crate::spelling", "crate::spelling::domain");
    let internal = "crate::spelling::domain::internal";
    let sub = "crate::spelling::domain::internal::sub";
    let named = |marker: &str, item: &str| one(&analysis, marker, item).named.clone();
    // `super::domain::internal::Other`: super is the module it resolves to.
    assert_eq!(
        named("super", &format!("{internal}::Other")),
        [root, domain, internal]
    );
    // A use group continues the paths around it, however deep.
    assert_eq!(
        named("group-top", &format!("{domain}::Top")),
        ["crate", root, domain]
    );
    assert_eq!(
        named("group-nested", &format!("{sub}::Z")),
        ["crate", root, domain, internal, sub]
    );
    assert_eq!(
        named("group-nested", &format!("{internal}::User")),
        ["crate", root, domain, internal]
    );
    // `self` in a group is the module before it, once.
    assert_eq!(named("group-self", domain), ["crate", root, domain]);
    // An alias as the first segment, then a module below it.
    assert_eq!(
        named("alias-prefix", &format!("{internal}::Other")),
        [domain, internal]
    );
    // The path of a macro call.
    assert_eq!(
        named("macro-call", &format!("{internal}::shout")),
        ["crate", root, domain, internal]
    );
    // The whole path of a macro call is the macro, not the module of the same name.
    assert_eq!(
        named("macro-beside-module", &format!("{domain}::murmur")),
        ["crate", root, domain]
    );
    // A module the path comes back to is listed once, where the path first names it.
    assert_eq!(
        named("repeated", &format!("{domain}::Top")),
        ["crate", root, domain, internal]
    );
    for (marker, item, violates) in [
        ("super", format!("{internal}::Other"), true),
        ("macro-beside-module", format!("{domain}::murmur"), false),
        ("repeated", format!("{domain}::Top"), true),
        ("group-top", format!("{domain}::Top"), false),
        ("group-nested", format!("{sub}::Z"), true),
        ("group-nested", format!("{internal}::User"), true),
        ("group-self", domain.to_owned(), false),
        ("alias-prefix", format!("{internal}::Other"), true),
        ("macro-call", format!("{internal}::shout"), true),
    ] {
        let reference = one(&analysis, marker, &item);
        assert_eq!(denied(reference), violates, "@{marker} {item}");
        assert_eq!(deep(reference).is_some(), violates, "@{marker} {item}");
    }
}

#[test]
fn effective_pairs_report_deep_beside_the_status() {
    let analysis = analysis();
    let pairs = analysis.effective(&[]);
    let pair = |source: &str, target: &str| {
        (pairs.iter())
            .find(|p| p.source == source && p.target == target)
            .unwrap()
    };
    // Below an owner: what a reference naming the target module gets.
    let ui = pair("crate::ui", INTERNAL);
    assert_eq!(ui.deep.as_ref().unwrap().status, Status::Denied);
    assert_eq!(ui.deep.as_ref().unwrap().rules.len(), 1);
    // No part of the overall status: a reference may also go through the owner.
    assert_eq!(ui.status, Status::Unconstrained);
    let service = pair("crate::service", INTERNAL);
    assert_eq!(service.deep.as_ref().unwrap().status, Status::Allowed);
    // From inside the owner the layer does not apply.
    let own = pair("crate::domain", INTERNAL);
    assert_eq!(own.deep.as_ref().unwrap().status, Status::Unconstrained);
    // The owner itself and modules below no owner have none.
    assert!(pair("crate::ui", "crate::domain").deep.is_none());
    assert!(pair("crate::domain", "crate::ui").deep.is_none());
    assert!(pair("crate::ui", "crate::service").deep.is_none());
    // Nested: naming the child is deep for the parent only, naming its child for both.
    let child = pair("crate::nested::ui", "crate::nested::domain::internal");
    assert_eq!(child.deep.as_ref().unwrap().status, Status::Denied);
    let below = pair("crate::nested::ui", "crate::nested::domain::internal::sub");
    assert_eq!(below.deep.as_ref().unwrap().status, Status::Allowed);
    // External targets never have one.
    assert!(
        pairs
            .iter()
            .filter(|p| p.external)
            .all(|p| p.deep.is_none())
    );
}

/// The qualifiers on the marked line.
fn qualifiers<'a>(analysis: &'a Analysis, marker: &str) -> Vec<&'a Reference> {
    let line = line(marker);
    (analysis.references.iter())
        .filter(|r| r.location.line == line && r.qualifier)
        .collect()
}

#[test]
fn a_qualifier_stands_in_for_a_member_defined_outside_the_owner() {
    let analysis = analysis();
    let user = "crate::trait_member::domain::internal::User";
    let internal = "crate::trait_member::domain::internal";
    let full = [
        "crate",
        "crate::trait_member",
        "crate::trait_member::domain",
        internal,
    ];
    let denial =
        format!("crate::trait_member::ui -> {user} violates incoming(deep) default(local, deny)");
    // A method of a trait of another module: the member is judged there, where no
    // layer of `domain` is, so the type before it is.
    let method = one(
        &analysis,
        "trait-member",
        "crate::trait_member::traits::Make::make",
    );
    assert_eq!(method.named, full);
    assert_eq!(deep(method), None);
    // A method of an external trait does not resolve: only the qualifier is there.
    assert!(at(&analysis, "external-member").is_empty());
    for marker in ["trait-member", "external-member"] {
        let [qualifier] = qualifiers(&analysis, marker)[..] else {
            panic!("@{marker}: one qualifier");
        };
        assert_eq!(qualifier.item, user);
        assert_eq!(qualifier.named, full, "@{marker}");
        assert!(denied(qualifier), "@{marker}: {qualifier:?}");
        let found = messages(&analysis, marker);
        assert_eq!(found.len(), 1, "@{marker}: {found:?}");
        assert!(found[0].contains(&denial), "{found:?}");
    }
    // A member defined inside the owner: its own reference is denied, the qualifier
    // is left out, and there is one diagnostic.
    let inherent = one(&analysis, "inherent-member", &format!("{user}::new"));
    assert!(denied(inherent));
    let [qualifier] = qualifiers(&analysis, "inherent-member")[..] else {
        panic!("one qualifier");
    };
    assert_eq!(qualifier.named, full);
    assert_eq!(deep(qualifier), None);
    let found = messages(&analysis, "inherent-member");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains(&format!("{user}::new violates incoming(deep)")));
    // Through the owner nothing is deep, whoever defines the member.
    let [qualifier] = qualifiers(&analysis, "facade-member")[..] else {
        panic!("one qualifier");
    };
    assert_eq!(deep(qualifier), None);
    assert!(messages(&analysis, "facade-member").is_empty());
}

#[test]
fn allow_and_expect_decide_a_qualifier_like_any_deep_reference() {
    let analysis = analysis();
    let rule = |start: &str| {
        (analysis.rules.iter())
            .find(|r| {
                r.owner == "crate::trait_member::domain" && r.declaration().starts_with(start)
            })
            .unwrap()
    };
    let [allowed] = qualifiers(&analysis, "allowed-member")[..] else {
        panic!("one qualifier");
    };
    let allow = rule("incoming(deep) allow(");
    assert_eq!(deep(allowed), Some(Verdict::Allowed(allow.id)));
    assert!(allow.matched);
    assert!(messages(&analysis, "allowed-member").is_empty());
    // The only deep reference of legacy is a qualifier: it fulfils the expect.
    let [expected] = qualifiers(&analysis, "expected-member")[..] else {
        panic!("one qualifier");
    };
    let expect = rule("incoming(deep) expect(");
    assert_eq!(deep(expected), Some(Verdict::Allowed(expect.id)));
    assert_eq!(expect.excused, 1);
    assert!(messages(&analysis, "expected-member").is_empty());
    assert!(
        (analysis.warnings.iter()).all(|w| w.rule != Some(expect.id) && w.rule != Some(allow.id)),
        "{:?}",
        analysis.warnings
    );
}

#[test]
fn the_glob_of_a_group_is_the_glob_of_the_path_around_it() {
    let analysis = analysis();
    let (root, domain) = ("crate::group_glob", "crate::group_glob::domain");
    let internal = "crate::group_glob::domain::internal";
    // `use a::b::{*};` is `use a::b::*;`: a reference to the module, named in full.
    for marker in ["glob-alone", "glob-beside"] {
        let glob = one(&analysis, marker, internal);
        assert_eq!(glob.source, "crate::group_glob::ui");
        assert_eq!(glob.named, ["crate", root, domain, internal], "@{marker}");
        assert!(denied(glob), "@{marker}");
    }
    assert_eq!(messages(&analysis, "glob-alone").len(), 1);
    // The glob and the path beside it in the group.
    assert_eq!(messages(&analysis, "glob-beside").len(), 2);
    // The glob of the owner itself names nothing below it.
    let owner = one(&analysis, "glob-owner", domain);
    assert_eq!(owner.named, ["crate", root, domain]);
    assert_eq!(deep(owner), None);
    // An external path is read the same way.
    let line = line("glob-external");
    let external: Vec<_> = (analysis.references.iter())
        .filter(|r| r.location.line == line)
        .map(|r| (r.item.as_str(), r.target.is_none()))
        .collect();
    assert_eq!(external, [("::std::fs", true)]);
}
