//! Parse raw declarations, expand `for(...)` sections over the active modules, resolve
//! them per owner and give every rule instance an id.
use super::{Block, Operation, Policies, RuleInfo, extract::RawDeclaration, policy};
use crate::prelude::Prelude;
use policy::Policy;

pub(crate) struct Declared {
    pub policies: Policies,
    pub blocks: Vec<Block>,
    pub rules: Vec<RuleInfo>,
    /// Parse and resolution errors, unsorted.
    pub errors: Vec<String>,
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
        tokens,
    } in declarations
    {
        let declaration = match syn::parse_str::<policy::Declaration>(&tokens[1..tokens.len() - 1])
        {
            Ok(declaration) => declaration,
            Err(e) => {
                errors.push(format!("{site}: {e}"));
                continue;
            }
        };
        for (selector, block) in declaration.0 {
            let index = blocks.len();
            blocks.push(Block {
                module: owner.clone(),
                site: site.clone(),
                selector: selector.clone(),
                selected: vec![],
            });
            for candidate in modules {
                let selected = match &selector {
                    Some(glob) => policy::selects(owner, candidate, glob),
                    None => candidate == owner,
                };
                if !selected {
                    continue;
                }
                let mut policy = block.clone();
                match policy.resolve(candidate, prelude) {
                    Ok(()) => {
                        register(&mut policy, index, candidate, &mut rules);
                        blocks[index].selected.push(candidate.clone());
                        policies
                            .entry(candidate.clone())
                            .or_default()
                            .push((policy, site.clone()))
                    }
                    Err(e) => errors.push(format!("{site}: {e}")),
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
    let mut push = |operation, rule: Option<&policy::Rule>| {
        let (directions, targets, domains) = rule.map_or_else(Default::default, |r| {
            (r.directions.clone(), r.targets.clone(), r.domains.clone())
        });
        rules.push(RuleInfo {
            id: rules.len(),
            block,
            owner: owner.to_owned(),
            operation,
            directions,
            targets,
            domains,
            decisions: 0,
            violations: 0,
            matched: false,
        });
        rules.len() - 1
    };
    for rule in policy.rules.iter_mut().chain(&mut policy.transitive) {
        rule.id = push(rule.operation, Some(&*rule));
    }
    if policy.acyclic {
        policy.id = push(Operation::Acyclic, None);
    }
}

#[cfg(test)]
mod tests {
    use super::{Prelude, RawDeclaration, declare};

    fn raw(owner: &str, body: &str) -> RawDeclaration {
        RawDeclaration {
            owner: owner.into(),
            site: "lib.rs:1".into(),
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
        assert!(declared.errors[0].starts_with("lib.rs:1: "));
        assert!(declared.blocks.is_empty() && declared.rules.is_empty());
    }
}
