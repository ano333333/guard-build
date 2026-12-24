//! Count rule usage, collect warnings and assemble the public [`Analysis`].
use super::{
    Analysis, Note, Verdict, declare::Declared, diagnostic, evaluate::Evaluation,
    extract::Extraction, lint,
};
use std::path::Path;

pub(crate) fn report(
    root: &Path,
    extraction: Extraction,
    declared: Declared,
    evaluation: Evaluation,
    warn_undeclared: bool,
) -> Analysis {
    let Declared {
        policies,
        blocks,
        rules,
        errors: _,
    } = declared;
    let Evaluation {
        valid,
        references,
        paths,
        errors,
        matched,
        excused,
        layers,
    } = evaluation;
    let mut analysis = Analysis {
        modules: extraction.modules,
        blocks,
        rules,
        references,
        paths,
        errors,
        warnings: vec![],
        valid: false,
        definitions: extraction.definitions,
        referenced: extraction.referenced,
        policies: Default::default(),
        layers,
    };
    // Invalid declarations have no reliable usage counts and no warnings.
    if !valid {
        analysis.policies = policies;
        return analysis;
    }
    let mut warnings = vec![];
    for (owner, blocks) in &policies {
        for rule in blocks.iter().flat_map(|block| &block.rules) {
            if let Some(paths) = rule.unused_allow(&matched) {
                let mut warning = lint::warning(
                    "unused_allow",
                    Some(&rule.location),
                    Some(rule.id),
                    format!("unused allow({paths}) in {owner}"),
                );
                warning
                    .notes
                    .extend(rule.reason.as_deref().map(Note::reason));
                warnings.push(warning);
            }
        }
    }
    // About the whole crate, so the root path is part of the message and no location.
    if warn_undeclared && !extraction.declared {
        warnings.push(lint::warning(
            "no_declarations",
            None,
            None,
            format!(
                "{}: no active architecture! invocation in the crate",
                root.display()
            ),
        ));
    }
    for reference in &analysis.references {
        for check in &reference.checks {
            match check.verdict {
                Verdict::Allowed(id) => analysis.rules[id].decisions += 1,
                Verdict::Denied(id) => {
                    analysis.rules[id].decisions += 1;
                    analysis.rules[id].violations += 1;
                }
                Verdict::Unconstrained => {}
            }
        }
    }
    for path in &analysis.paths {
        analysis.rules[path.rule].violations += 1;
    }
    // acyclic() is not among these, so its matched stays false despite its violations.
    for rule in policies
        .values()
        .flatten()
        .flat_map(|p| p.rules.iter().chain(&p.transitive))
    {
        let info = &mut analysis.rules[rule.id];
        info.matched = matched[rule.id] || info.decisions > 0 || info.violations > 0;
        info.excused = excused[rule.id];
    }
    // The lints read the ranges of the incoming(item = ...) headers from the policies.
    analysis.policies = policies;
    warnings.extend(lint::warnings(&analysis));
    diagnostic::normalize(&mut warnings);
    analysis.warnings = warnings;
    analysis.valid = true;
    analysis
}
