//! `incoming(item = ...)`: rules for the references to the definitions a range names,
//! declared on the defining side and judged apart from every other direction.
use import_guard_build::{
    Analysis, Code, Direction, Match, Reference, Scope, Status, Target, Verdict, inspect,
};
use std::path::Path;

fn analysis() -> Analysis {
    let analysis = inspect(Path::new("tests/item_scope/lib.rs"), &Default::default());
    assert!(analysis.valid, "{:?}", analysis.errors);
    analysis
}

fn range(targets: &[(&str, Match)]) -> Direction {
    Direction::item(
        targets
            .iter()
            .map(|(path, mode)| Target {
                path: (*path).to_owned(),
                mode: *mode,
            })
            .collect(),
    )
}

fn subtree(path: &str) -> Direction {
    range(&[(path, Match::Subtree)])
}

/// The references from `source` to `item`: whether it is a qualifier and whether a
/// check denies it.
fn references(analysis: &Analysis, source: &str, item: &str) -> Vec<(bool, bool)> {
    analysis
        .references
        .iter()
        .filter(|r| r.source == source && r.item == item)
        .map(|r| (r.qualifier, r.violates()))
        .collect()
}

fn reference<'a>(analysis: &'a Analysis, source: &str, item: &str) -> &'a Reference {
    analysis
        .references
        .iter()
        .find(|r| r.source == source && r.item == item)
        .unwrap_or_else(|| panic!("no reference {source} -> {item}"))
}

fn check(reference: &Reference, direction: &Direction) -> Option<Verdict> {
    reference
        .checks
        .iter()
        .find(|c| &c.direction == direction)
        .map(|c| c.verdict)
}

fn denied_by(analysis: &Analysis, reference: &Reference, direction: &Direction) -> String {
    match check(reference, direction) {
        Some(Verdict::Denied(id)) => analysis.rules[id].declaration(),
        other => panic!("{} is not denied: {other:?}", direction.keyword()),
    }
}

fn messages<'a>(analysis: &'a Analysis, source: &str) -> Vec<&'a str> {
    let prefix = format!("{source} -> ");
    analysis
        .errors
        .iter()
        .filter(|e| e.message.starts_with(&prefix))
        .map(|e| e.message.as_str())
        .collect()
}

#[test]
fn only_the_named_modules_may_use_the_named_functions() {
    let analysis = analysis();
    const NEW: &str = "crate::domain::User::new";
    const DELETE: &str = "crate::domain::User::delete";
    // `User::new()` from the factory passes and from anywhere else does not.
    assert_eq!(
        references(&analysis, "crate::factory", NEW),
        [(false, false)]
    );
    assert_eq!(references(&analysis, "crate::ui", NEW), [(false, true)]);
    // `user.delete()` is a method call: allowed in one use case alone.
    assert_eq!(
        references(&analysis, "crate::usecases::delete_user", DELETE),
        [(false, false)]
    );
    assert_eq!(
        references(&analysis, "crate::usecases::rename_user", DELETE),
        [(false, true)]
    );
    assert_eq!(
        references(&analysis, "crate::factory", DELETE),
        [(false, true)]
    );
    // The type and the other method are outside both ranges.
    for source in [
        "crate::ui",
        "crate::usecases::rename_user",
        "crate::factory",
    ] {
        for reference in analysis.references.iter().filter(|r| {
            r.source == source
                && ["crate::domain::User", "crate::domain::User::name"].contains(&&*r.item)
        }) {
            assert!(!reference.violates(), "{reference:?}");
            assert!(
                reference
                    .checks
                    .iter()
                    .all(|c| !matches!(c.direction.scope, Scope::Item(_))),
                "{reference:?}"
            );
        }
    }
    assert!(!references(&analysis, "crate::ui", "crate::domain::User").is_empty());
    assert!(!references(&analysis, "crate::ui", "crate::domain::User::name").is_empty());
    assert_eq!(
        messages(&analysis, "crate::ui")[0],
        "crate::ui -> crate::domain::User::new violates \
         incoming(item = crate::domain::User::new) allow_only(crate::factory)"
    );
    let error = analysis
        .errors
        .iter()
        .find(|e| {
            e.message
                .starts_with("crate::ui -> crate::domain::User::new ")
        })
        .unwrap();
    assert_eq!(error.code, Code::Incoming);
    assert_eq!(
        error.to_string().lines().nth(1),
        Some("  reason: User の生成は factory に集約する")
    );
    // Inside the declaring subtree nothing is checked.
    for item in [NEW, DELETE] {
        assert_eq!(
            references(&analysis, "crate::domain::inner", item),
            [(false, false)]
        );
        assert!(
            reference(&analysis, "crate::domain::inner", item)
                .checks
                .iter()
                .all(|c| !matches!(c.direction.scope, Scope::Item(_)))
        );
    }
}

#[test]
fn a_range_is_judged_apart_from_the_plain_incoming_rules() {
    let analysis = analysis();
    let new = reference(&analysis, "crate::ui", "crate::domain::User::new");
    // `incoming { allow(crate::ui); }` allows the reference; the range still denies it.
    let allowed = check(new, &Direction::INCOMING);
    assert!(matches!(allowed, Some(Verdict::Allowed(_))), "{allowed:?}");
    assert_eq!(
        denied_by(&analysis, new, &subtree("crate::domain::User::new")),
        "incoming(item = crate::domain::User::new) allow_only(crate::factory)"
    );
    // The range comes after the checks of the kind, and only where it names the item.
    let order: Vec<_> = new.checks.iter().map(|c| c.direction.keyword()).collect();
    assert_eq!(
        order,
        [
            "outgoing",
            "incoming",
            "outgoing(inherent)",
            "incoming(inherent)",
            "incoming(item = crate::domain::User::new)"
        ]
    );
}

#[test]
fn a_child_with_the_same_range_decides_before_its_parent() {
    let analysis = analysis();
    const NEW: &str = "crate::tree::user::User::new";
    let dir = subtree(NEW);
    // The parent denies ui, the child allows it: the child is asked first.
    let ui = reference(&analysis, "crate::ui", NEW);
    let Some(Verdict::Allowed(id)) = check(ui, &dir) else {
        panic!("{ui:?}");
    };
    assert_eq!(analysis.rules[id].owner, "crate::tree::user");
    // The child says nothing about app, so the parent decides.
    let app = reference(&analysis, "crate::app", NEW);
    let Some(Verdict::Denied(id)) = check(app, &dir) else {
        panic!("{app:?}");
    };
    assert_eq!(analysis.rules[id].owner, "crate::tree");
    // A sibling is inside the parent, whose rules do not apply, but outside the child.
    let sibling = reference(&analysis, "crate::tree::sibling", NEW);
    assert_eq!(
        denied_by(&analysis, sibling, &dir),
        "incoming(item = crate::tree::user::User::new) deny(crate::tree::sibling)"
    );
    // One check for the range, though two modules declare it.
    assert_eq!(app.checks.iter().filter(|c| c.direction == dir).count(), 1);
}

#[test]
fn a_for_section_resolves_the_range_in_each_selected_module() {
    let analysis = analysis();
    for module in ["a", "b"] {
        let item = format!("crate::ids::{module}::Id");
        let reference = reference(&analysis, "crate::ui", &item);
        assert_eq!(
            denied_by(&analysis, reference, &subtree(&item)),
            format!("incoming(item = {item}) deny(crate::ui)")
        );
    }
    assert!(!reference(&analysis, "crate::ui", "crate::ids::c::Other").violates());
    let unknown: Vec<_> = analysis
        .warnings
        .iter()
        .filter(|w| w.code == Code::Lint("unknown_target"))
        .map(|w| (w.message.as_str(), w.location.as_ref().unwrap().line))
        .collect();
    assert_eq!(
        unknown,
        [
            (
                "crate::ids::c::Id in incoming(item = crate::ids::c::Id) of crate::ids::c \
                 matches no active module or definition",
                73
            ),
            (
                "crate::shapes::Missing::neww in incoming(item = crate::shapes::Missing::neww) \
                 of crate::shapes matches no active module or definition",
                96
            ),
        ]
    );
}

#[test]
fn a_group_makes_one_range_of_several_definitions() {
    let analysis = analysis();
    let dir = range(&[
        ("crate::grouped::User::new", Match::Subtree),
        ("crate::grouped::User::delete", Match::Subtree),
    ]);
    assert_eq!(
        dir.keyword(),
        "incoming(item = crate::grouped::User::delete, crate::grouped::User::new)"
    );
    let rule = analysis
        .rules
        .iter()
        .find(|r| r.owner == "crate::grouped")
        .unwrap();
    assert_eq!(rule.directions, std::slice::from_ref(&dir));
    assert_eq!(
        rule.declaration(),
        "incoming(item = crate::grouped::User::delete, crate::grouped::User::new) \
         allow_only(crate::factory)"
    );
    for item in ["crate::grouped::User::new", "crate::grouped::User::delete"] {
        let reference = reference(&analysis, "crate::ui", item);
        assert_eq!(denied_by(&analysis, reference, &dir), rule.declaration());
    }
    assert!(!reference(&analysis, "crate::ui", "crate::grouped::User::name").violates());
}

#[test]
fn a_range_takes_exact_direct_and_module_targets() {
    let analysis = analysis();
    const THING: &str = "crate::shapes::Thing";
    // exact(self::Thing) is the type alone: as a type and as the qualifier of
    // `Thing::make()`, but not the function.
    assert_eq!(
        references(&analysis, "crate::ui", THING),
        [(false, true), (true, true)]
    );
    assert_eq!(
        references(&analysis, "crate::ui", "crate::shapes::Thing::make"),
        [(false, false)]
    );
    // self::internal is everything below the child module.
    for item in [
        "crate::shapes::internal::helper",
        "crate::shapes::internal::deep::Deep",
    ] {
        let reference = reference(&analysis, "crate::ui", item);
        assert_eq!(
            denied_by(&analysis, reference, &subtree("crate::shapes::internal")),
            "incoming(item = crate::shapes::internal) deny(crate::ui)"
        );
    }
    // direct(self) is what the module defines itself, not its child modules.
    let direct = range(&[("crate::shapes", Match::Direct)]);
    let free = reference(&analysis, "crate::app", "crate::shapes::free");
    assert_eq!(
        denied_by(&analysis, free, &direct),
        "incoming(item = direct(crate::shapes)) deny(crate::app)"
    );
    let helper = reference(&analysis, "crate::app", "crate::shapes::internal::helper");
    assert_eq!(check(helper, &direct), None);
    assert!(!helper.violates());
}

#[test]
fn effective_pairs_count_the_ranges_that_name_a_definition() {
    let analysis = analysis();
    let pairs = analysis.effective(&[]);
    let pair = |source: &str, target: &str| {
        pairs
            .iter()
            .find(|p| p.source == source && p.target == target)
            .unwrap()
    };
    // ui may use the module, the type and `name`, but neither `new` nor `delete`.
    let ui = pair("crate::ui", "crate::domain");
    assert_eq!((ui.status, ui.count), (Status::Mixed, 5));
    assert_eq!(ui.incoming.status, Status::Allowed);
    assert_eq!(ui.items.status, Status::Denied);
    let owners: Vec<_> = (ui.items.rules.iter())
        .map(|&id| analysis.rules[id].declaration())
        .collect();
    assert_eq!(
        owners,
        [
            "incoming(item = crate::domain::User::new) allow_only(crate::factory)",
            "incoming(item = crate::domain::User::delete) allow_only(crate::usecases::delete_user)",
        ]
    );
    // The factory is allowed one of the two.
    assert_eq!(
        pair("crate::factory", "crate::domain").items.status,
        Status::Mixed
    );
    // No range names anything of app, and none applies inside the declaring subtree.
    let none = pair("crate::ui", "crate::app");
    assert_eq!(
        (none.items.status, none.items.rules.len()),
        (Status::Unconstrained, 0)
    );
    let inner = pair("crate::domain::inner", "crate::domain");
    assert_eq!(inner.items.status, Status::Unconstrained);
    assert_eq!(inner.status, Status::Unconstrained);
}

#[test]
fn a_raw_identifier_in_a_range_names_the_module_without_its_prefix() {
    let analysis = analysis();
    let user = reference(&analysis, "crate::raw", "crate::type::User");
    assert_eq!(
        denied_by(&analysis, user, &subtree("crate::type::User")),
        "incoming(item = crate::type::User) deny(crate::raw)"
    );
}
