//! Parse raw declarations, expand `for(...)` sections over the active modules, resolve
//! them per owner and give every rule instance an id.
use super::{
    Block, Code, Diagnostic, Level, Location, Operation, Policies, RuleInfo,
    extract::RawDeclaration, policy,
};
use crate::prelude::Prelude;
use policy::Policy;

pub(crate) struct Declared {
    pub policies: Policies,
    pub blocks: Vec<Block>,
    pub rules: Vec<RuleInfo>,
    /// Parse and resolution errors, unsorted.
    pub errors: Vec<Diagnostic>,
}

fn error((location, message): (Location, String)) -> Diagnostic {
    Diagnostic {
        level: Level::Error,
        code: Code::Declaration,
        message,
        location: Some(location),
        rule: None,
        notes: vec![],
    }
}

/// `prelude` decides which std macro a rule target `::name` stands for.
pub(crate) fn declare(
    declarations: &[RawDeclaration],
    modules: &[String],
    prelude: Prelude,
) -> Declared {
    let mut policies = Policies::default();
    let mut blocks = vec![];
    let mut rules = vec![];
    let mut errors = vec![];
    for RawDeclaration {
        owner,
        site,
        open,
        tokens,
    } in declarations
    {
        let declaration = match policy::Declaration::parse(tokens, open) {
            Ok(declaration) => declaration,
            Err(e) => {
                errors.push(error(e));
                continue;
            }
        };
        for section in declaration.0 {
            let index = blocks.len();
            blocks.push(Block {
                module: owner.clone(),
                site: site.clone(),
                location: section.location,
                selector: section.selector.clone(),
                selectors: section.selectors.clone(),
                selected: vec![],
            });
            for candidate in modules {
                let selected = match &section.selector {
                    Some(_) => policy::selects(owner, candidate, &section.selectors),
                    None => candidate == owner,
                };
                if !selected {
                    continue;
                }
                let mut policy = section.policy.clone();
                match policy.resolve(candidate, prelude) {
                    Ok(()) => {
                        register(&mut policy, index, candidate, &mut rules);
                        blocks[index].selected.push(candidate.clone());
                        policies.entry(candidate.clone()).or_default().push(policy)
                    }
                    Err(e) => errors.push(error(e)),
                }
            }
        }
    }
    Declared {
        policies,
        blocks,
        rules,
        errors,
    }
}

// Give every rule instance an id and a public description.
fn register(policy: &mut Policy, block: usize, owner: &str, rules: &mut Vec<RuleInfo>) {
    let mut push = |operation,
                    location: &Location,
                    reason: &Option<String>,
                    rule: Result<&policy::Rule, Option<usize>>| {
        let (directions, targets, domains) = rule.map_or_else(
            |_| Default::default(),
            |r| (r.directions.clone(), r.targets.clone(), r.domains.clone()),
        );
        rules.push(RuleInfo {
            id: rules.len(),
            block,
            owner: owner.to_owned(),
            operation,
            location: location.clone(),
            directions,
            targets,
            domains,
            depth: rule.err().flatten(),
            reason: reason.clone(),
            decisions: 0,
            violations: 0,
            matched: false,
            excused: 0,
        });
        rules.len() - 1
    };
    for rule in policy.rules.iter_mut().chain(&mut policy.transitive) {
        rule.id = push(rule.operation, &rule.location, &rule.reason, Ok(&*rule));
    }
    for acyclic in &mut policy.acyclic {
        acyclic.id = push(
            Operation::Acyclic,
            &acyclic.location,
            &acyclic.reason,
            Err(acyclic.depth),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Location, Prelude, RawDeclaration, declare};

    fn raw(owner: &str, body: &str) -> RawDeclaration {
        RawDeclaration {
            owner: owner.into(),
            site: "lib.rs:1".into(),
            // `architecture! {` at the start of line 1.
            open: Location {
                file: "lib.rs".into(),
                line: 1,
                column: 15,
                end_line: 1,
                end_column: 16,
            },
            tokens: format!("{{{body}}}"),
        }
    }

    #[test]
    fn for_sections_register_one_rule_per_selected_module() {
        let modules = ["crate", "crate::a", "crate::a::x", "crate::b"].map(String::from);
        let declared = declare(
            &[raw(
                "crate",
                "outgoing { deny(::std); } for(*) { acyclic(); }",
            )],
            &modules,
            Prelude::default(),
        );
        assert!(declared.errors.is_empty());
        let selected: Vec<_> = declared.blocks.iter().map(|b| b.selected.clone()).collect();
        assert_eq!(
            selected,
            [
                vec!["crate".to_owned()],
                vec!["crate::a".into(), "crate::b".into()]
            ]
        );
        let owners: Vec<_> = declared
            .rules
            .iter()
            .map(|r| (r.id, r.block, r.owner.as_str()))
            .collect();
        assert_eq!(
            owners,
            [(0, 0, "crate"), (1, 1, "crate::a"), (2, 1, "crate::b")]
        );
        assert_eq!(declared.policies.len(), 3);
    }

    #[test]
    fn item_ranges_resolve_inside_each_owner() {
        let modules = [
            "crate",
            "crate::m",
            "crate::m::n",
            "crate::m::o",
            "crate::x",
        ]
        .map(String::from);
        let directions = |owner: &str, body: &str| {
            let declared = declare(&[raw(owner, body)], &modules, Prelude::default());
            assert!(declared.errors.is_empty(), "{:?}", declared.errors);
            declared
                .rules
                .iter()
                .map(|r| (r.owner.clone(), r.declaration()))
                .collect::<Vec<_>>()
        };
        let pair = |owner: &str, text: &str| (owner.to_owned(), text.to_owned());
        // Sorted, each target once, however the range is written.
        assert_eq!(
            directions(
                "crate::m",
                "incoming(item = self::{b, a::{y, x}, b}) { deny(crate::x); } \
                 incoming(item = crate::m::{a::{x, y}, b}) { allow(crate::x); } \
                 incoming(item = exact(self::{b, a})) { deny(crate::x); }"
            ),
            [
                pair(
                    "crate::m",
                    "incoming(item = crate::m::a::x, crate::m::a::y, crate::m::b) deny(crate::x)"
                ),
                pair(
                    "crate::m",
                    "incoming(item = crate::m::a::x, crate::m::a::y, crate::m::b) allow(crate::x)"
                ),
                pair(
                    "crate::m",
                    "incoming(item = exact(crate::m::a), exact(crate::m::b)) deny(crate::x)"
                ),
            ]
        );
        // One range per selected owner; the targets of the rules resolve as ever.
        assert_eq!(
            directions(
                "crate::m",
                "for(*) { incoming(item = self::Id) { deny(super::super::x); } }"
            ),
            [
                pair(
                    "crate::m::n",
                    "incoming(item = crate::m::n::Id) deny(crate::x)"
                ),
                pair(
                    "crate::m::o",
                    "incoming(item = crate::m::o::Id) deny(crate::x)"
                ),
            ]
        );
        // The owner itself, a wildcard below it and anything in the crate root are inside.
        for (owner, body) in [
            ("crate::m", "incoming(item = self) { deny(crate::x); }"),
            (
                "crate::m",
                "incoming(item = direct(self::*)) { deny(crate::x); }",
            ),
            (
                "crate::m",
                "incoming(item = self::**::Id) { deny(crate::x); }",
            ),
            (
                "crate::m::n",
                "incoming(item = super::n::Id) { deny(crate::x); }",
            ),
            ("crate", "incoming(item = crate::*::Id) { deny(crate::x); }"),
            ("crate", "incoming(item = self::**) { deny(crate::x); }"),
        ] {
            assert_eq!(directions(owner, body).len(), 1, "{body}");
        }
        // Outside the owner's subtree: an error at the range, also without rules.
        for (owner, body, message, column) in [
            (
                "crate::m",
                "incoming(item = crate::other::X) {}",
                "item names definitions inside the declaring module: crate::other::X is \
                 outside crate::m",
                32,
            ),
            (
                "crate::m",
                "incoming(item = self::A) {} incoming(item = super::x::A) { deny(crate::x); }",
                "item names definitions inside the declaring module: crate::x::A is outside \
                 crate::m",
                60,
            ),
            (
                "crate::m",
                "incoming(item = exact(crate::mm::A)) {}",
                "item names definitions inside the declaring module: exact(crate::mm::A) is \
                 outside crate::m",
                32,
            ),
            (
                "crate::m",
                "incoming(item = crate::*::A) {}",
                "item names definitions inside the declaring module: crate::*::A is outside \
                 crate::m",
                32,
            ),
            (
                "crate::m",
                "incoming(item = self::{A, super::B}) {}",
                "crate, super and :: go before the group, not inside it",
                42,
            ),
            (
                "crate",
                "incoming(item = super::A) {}",
                "super above crate root",
                32,
            ),
        ] {
            let declared = declare(&[raw(owner, body)], &modules, Prelude::default());
            let errors: Vec<_> = declared
                .errors
                .iter()
                .map(|e| (e.message.as_str(), e.location.as_ref().unwrap().column))
                .collect();
            assert_eq!(errors, [(message, column)], "{body}");
            assert!(declared.rules.is_empty(), "{body}");
        }
        // Each owner a for(...) selects reports its own range.
        let declared = declare(
            &[raw("crate", "for(m::*) { incoming(item = super::Id) {} }")],
            &modules,
            Prelude::default(),
        );
        let messages: Vec<_> = declared.errors.iter().map(|e| &*e.message).collect();
        assert_eq!(
            messages,
            [
                "item names definitions inside the declaring module: crate::m::Id is outside \
                 crate::m::n",
                "item names definitions inside the declaring module: crate::m::Id is outside \
                 crate::m::o"
            ]
        );
    }

    #[test]
    fn group_targets_resolve_self_and_super_from_each_owner() {
        let modules = ["crate", "crate::m", "crate::m::n", "crate::m::o"].map(String::from);
        let targets = |owner: &str, body: &str| {
            let declared = declare(&[raw(owner, body)], &modules, Prelude::default());
            assert!(declared.errors.is_empty(), "{:?}", declared.errors);
            declared
                .rules
                .iter()
                .map(|r| (r.owner.clone(), r.arguments()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            targets(
                "crate::m::n",
                "outgoing { deny(super::{x, y}, self::{self, z::*}, super::super::{a::{b, c}}); }"
            ),
            [(
                "crate::m::n".to_owned(),
                "crate::m::x, crate::m::y, crate::m::n, crate::m::n::z::*, crate::a::b, crate::a::c"
                    .to_owned()
            )]
        );
        // One rule per selected owner, each with its own resolution.
        assert_eq!(
            targets(
                "crate::m",
                "for({n, o}) { outgoing { deny(super::{x, y}); } }"
            ),
            [
                (
                    "crate::m::n".to_owned(),
                    "crate::m::x, crate::m::y".to_owned()
                ),
                (
                    "crate::m::o".to_owned(),
                    "crate::m::x, crate::m::y".to_owned()
                ),
            ]
        );
        // Spellings that resolve to one target are one target, and the std macro alias
        // applies to each expanded target.
        assert_eq!(
            targets(
                "crate::m",
                "outgoing { deny(self::{x, y}, crate::m::{y, z}, ::{println, std::println}); }"
            ),
            [(
                "crate::m".to_owned(),
                "crate::m::x, crate::m::y, crate::m::z, ::std::println".to_owned()
            )]
        );
        let declared = declare(
            &[raw("crate", "outgoing { deny(crate::a, super::{x, y}); }")],
            &modules,
            Prelude::default(),
        );
        assert_eq!(declared.errors.len(), 1);
        assert_eq!(declared.errors[0].message, "super above crate root");
    }

    #[test]
    fn selector_groups_select_the_modules_of_every_expanded_glob() {
        let modules = [
            "crate",
            "crate::a",
            "crate::a::x",
            "crate::a::y",
            "crate::b",
            "crate::b::x",
            "crate::c",
        ]
        .map(String::from);
        let block = |body: &str| {
            let declared = declare(&[raw("crate", body)], &modules, Prelude::default());
            assert!(declared.errors.is_empty(), "{:?}", declared.errors);
            declared.blocks[0].clone()
        };
        let b = block("for({a::{self, x}, b}::{self, x}) { acyclic(); }");
        assert_eq!(b.selector.as_deref(), Some("{a::{self,x},b}::{self,x}"));
        assert_eq!(b.selectors, ["a", "a::x", "a::x::x", "b", "b::x"]);
        assert_eq!(
            b.selected,
            ["crate::a", "crate::a::x", "crate::b", "crate::b::x"]
        );
        let none = block("for(c::{x, y}) { acyclic(); }");
        assert_eq!(none.selectors, ["c::x", "c::y"]);
        assert!(none.selected.is_empty());
        assert!(block("acyclic();").selectors.is_empty());
    }

    #[test]
    fn std_macro_targets_resolve_to_their_std_paths() {
        let body = "outgoing { deny(::println, ::vec, ::matches::m, crate::println); }";
        let modules = ["crate".to_owned()];
        let targets = |prelude| {
            declare(&[raw("crate", body)], &modules, prelude).rules[0]
                .targets
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            targets(Prelude::default()),
            [
                "::std::println",
                "exact(::std::vec)",
                "::matches::m",
                "crate::println"
            ]
        );
        // Without std, println is no std macro and keeps its root path.
        assert_eq!(
            targets(Prelude { no_std: true }),
            ["::println", "::vec", "::matches::m", "crate::println"]
        );
    }

    #[test]
    fn unparsable_declarations_report_their_site() {
        let declared = declare(
            &[raw("crate", "nonsense")],
            &["crate".to_owned()],
            Prelude::default(),
        );
        assert_eq!(declared.errors.len(), 1);
        assert!(declared.errors[0].to_string().starts_with("lib.rs:1: "));
        assert!(declared.blocks.is_empty() && declared.rules.is_empty());
    }

    fn place(location: &Location) -> (usize, usize, usize, usize) {
        (
            location.line,
            location.column,
            location.end_line,
            location.end_column,
        )
    }

    #[test]
    fn rules_and_sections_are_located_at_their_keywords() {
        // The first line follows `architecture! {`; later lines start at column 1.
        let body = " outgoing { deny(::a); allow(::b); }\n    acyclic();\n  for(*) {\n\tincoming { default(deny); }\n  }";
        let modules = ["crate", "crate::a", "crate::b"].map(String::from);
        let declared = declare(&[raw("crate", body)], &modules, Prelude::default());
        assert!(declared.errors.is_empty(), "{:?}", declared.errors);
        let rules: Vec<_> = declared
            .rules
            .iter()
            .map(|r| (r.owner.as_str(), r.operation.keyword(), place(&r.location)))
            .collect();
        assert_eq!(
            rules,
            [
                ("crate", "deny", (1, 28, 1, 32)),
                ("crate", "allow", (1, 39, 1, 44)),
                ("crate", "acyclic", (2, 5, 2, 12)),
                // A for section gives each selected module the same rule location.
                ("crate::a", "default", (4, 13, 4, 20)),
                ("crate::b", "default", (4, 13, 4, 20)),
            ]
        );
        assert!(declared.rules.iter().all(|r| r.location.file == "lib.rs"));
        let blocks: Vec<_> = declared.blocks.iter().map(|b| place(&b.location)).collect();
        // The plain section starts at `outgoing`, the other at `for`.
        assert_eq!(blocks, [(1, 17, 1, 25), (3, 3, 3, 6)]);
    }

    #[test]
    fn parse_errors_are_located_at_the_failing_token() {
        let error = |body: &str| {
            let declared = declare(
                &[raw("crate", body)],
                &["crate".to_owned()],
                Prelude::default(),
            );
            let error = &declared.errors[0];
            assert_eq!(error.code, crate::Code::Declaration);
            (
                place(error.location.as_ref().unwrap()),
                error.message.clone(),
            )
        };
        assert_eq!(
            error(" outgoing { deny(::a); }\n incoming {\n   permit(crate::a);\n }"),
            (
                (3, 4, 3, 10),
                "expected allow, allow_only, deny, deny_transitive, expect, forbid or default"
                    .into()
            )
        );
        // On the first line the column counts from the opening delimiter.
        assert_eq!(error(" sideways { }").0, (1, 17, 1, 25),);
        // Input that ends too early is reported at the closing delimiter.
        assert_eq!(error(" outgoing").0, (1, 25, 1, 26));
        assert_eq!(error("\n outgoing\n").0, (3, 1, 3, 2));
        // An invalid path is reported at the path, even when its list ends on a later line.
        assert_eq!(
            error("\n outgoing {\n  deny(\n    wrong::path\n  );\n }"),
            (
                (4, 5, 4, 10),
                "expected crate::, self::, super:: or ::".into()
            )
        );
        assert_eq!(
            error("\n outgoing {\n  deny_transitive(\n    crate::a,\n    ::std::fs\n  );\n }"),
            (
                (5, 5, 5, 6),
                "deny_transitive requires local crate paths".into()
            )
        );
        // A missing argument is still the end of the list.
        assert_eq!(
            error("\n outgoing {\n  deny_transitive(\n  );\n }"),
            (
                (4, 3, 4, 4),
                "unexpected end of input, deny_transitive requires local crate paths".into()
            )
        );
        // Text that is no Rust token is reported where lexing stops.
        const LEX: &str = "cannot parse string into token stream";
        assert_eq!(
            error("\n outgoing {\n  deny(crate::a)\u{ff1b}\n  deny(::std);\n }\n"),
            ((3, 17, 3, 18), LEX.into())
        );
        assert_eq!(
            error(" outgoing { deny(crate::a); \\ }"),
            ((1, 44, 1, 45), LEX.into())
        );
        // A delimiter closed by the wrong one is reported at that closer.
        assert_eq!(
            error("\n outgoing {\n  deny(crate::a;\n }\n"),
            ((4, 2, 4, 3), LEX.into())
        );
        // A delimiter that is never closed is reported where it opens.
        assert_eq!(
            error("\n outgoing {\n  deny(crate::a);\n"),
            ((2, 11, 2, 12), LEX.into())
        );
        // So is a string that is never terminated.
        assert_eq!(
            error("\n outgoing {\n  deny(\"crate::a);\n }\n"),
            ((3, 8, 3, 9), LEX.into())
        );
        // A target that does not resolve is reported at its rule.
        assert_eq!(
            error("\n outgoing { allow(::a); deny(super::x); }"),
            ((2, 25, 2, 29), "super above crate root".into())
        );
    }
}
