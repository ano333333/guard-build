//! Sibling modules that must not depend on each other: `for(*)` selects every child of
//! `features`, and `deny(super::*)` resolves from each child to `crate::features::*`.
use import_guard_build::{Analysis, Reference, Verdict, cargo_cfg, inspect};
use std::path::Path;

const ROOT: &str = "tests/siblings/lib.rs";
const DECLARATION: &str = "tests/siblings/features/mod.rs";

fn analysis(features: &str) -> Analysis {
    let cfg = cargo_cfg([("CARGO_CFG_FEATURE".to_owned(), features.to_owned())]);
    let analysis = inspect(Path::new(ROOT), &cfg);
    assert!(analysis.valid, "{:?}", analysis.errors);
    analysis
}

/// The line of the declaring file that ends with the marker `// @name`.
fn line(marker: &str) -> usize {
    let text = std::fs::read_to_string(DECLARATION).unwrap();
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

/// The one reference to `item` on the marked line that is no qualifier.
fn one<'a>(analysis: &'a Analysis, marker: &str, item: &str) -> &'a Reference {
    let line = line(marker);
    let found: Vec<_> = (analysis.references.iter())
        .filter(|r| r.location.file.ends_with("features/mod.rs") && r.location.line == line)
        .filter(|r| !r.qualifier && r.item == item)
        .collect();
    let [reference] = found[..] else {
        panic!("@{marker} {item}: {} references", found.len());
    };
    reference
}

fn denied(reference: &Reference) -> bool {
    (reference.checks.iter()).any(|c| matches!(c.verdict, Verdict::Denied(_)))
}

/// The messages with locations relative to the package, as `tests/siblings/...`.
fn relative(diagnostics: &[import_guard_build::Diagnostic]) -> Vec<String> {
    let package = concat!(env!("CARGO_MANIFEST_DIR"), "/");
    (diagnostics.iter())
        .map(|d| d.to_string().replace(package, ""))
        .collect()
}

fn errors(analysis: &Analysis) -> Vec<String> {
    relative(&analysis.errors)
}

const RULE: &str = "violates outgoing deny(crate::features::*) at tests/siblings/features/mod.rs:4";
const REASON: &str = "\n  reason: feature 同士は直接依存しない。共有するものは shared に置く";

#[test]
fn a_feature_may_not_use_another_feature() {
    let analysis = analysis("");
    for (marker, source, item) in [
        (
            "sibling",
            "crate::features::auth",
            "crate::features::billing::Invoice",
        ),
        // A module below a feature is held to the same rule.
        (
            "nested",
            "crate::features::auth::b",
            "crate::features::profile::load",
        ),
        (
            "back",
            "crate::features::billing",
            "crate::features::auth::Session",
        ),
    ] {
        let reference = one(&analysis, marker, item);
        assert_eq!(reference.source, source);
        assert!(denied(reference), "{marker}");
        let message = format!(
            "{DECLARATION}:{}: {source} -> {item} {RULE}{REASON}",
            line(marker)
        );
        assert!(
            errors(&analysis).contains(&message),
            "{message}\n{:?}",
            errors(&analysis)
        );
    }
}

#[test]
fn shared_modules_and_the_feature_itself_stay_open() {
    let analysis = analysis("");
    for (marker, item) in [
        ("shared", "crate::shared::Clock"),
        ("shared_fn", "crate::shared::now"),
        // Inside the subtree of one feature the rule of that feature does not apply.
        ("inside", "crate::features::auth::b::help"),
        ("parent", "crate::features::auth::Session"),
        // `super::*` is one segment below `features`: the module itself is not matched.
        ("module", "crate::features"),
    ] {
        assert!(!denied(one(&analysis, marker, item)), "{marker}");
    }
}

#[test]
fn what_features_defines_itself_is_denied_until_direct_super_allows_it() {
    let registry = [
        ("registry", "crate::features::Registry"),
        ("member", "crate::features::Registry::new"),
    ];
    let plain = analysis("");
    for (marker, item) in registry {
        assert!(denied(one(&plain, marker, item)), "{marker}");
    }
    assert_eq!(errors(&plain).len(), 5, "{:?}", errors(&plain));

    // allow(direct(super)) is narrower than deny(super::*): no conflict, and it lifts
    // the deny for the definitions of `features` only.
    let allowed = analysis("registry");
    for (marker, item) in registry {
        assert!(!denied(one(&allowed, marker, item)), "{marker}");
    }
    assert!(denied(one(
        &allowed,
        "sibling",
        "crate::features::billing::Invoice"
    )));
    assert_eq!(errors(&allowed).len(), 3, "{:?}", errors(&allowed));
    // An allow under for(...) is counted per selected module: the feature that never
    // uses what `features` defines is told so.
    assert_eq!(
        relative(&allowed.warnings),
        [format!(
            "unused_allow: {DECLARATION}:13: unused allow(direct(crate::features)) in \
             crate::features::profile"
        )]
    );
    assert!(plain.warnings.is_empty(), "{:?}", plain.warnings);
}

/// The documents quote the declaration of the fixture, the line the variant adds and a
/// violation the fixture reports. The English documents translate the reason.
#[test]
fn the_documents_show_the_declaration_and_the_output_of_the_fixture() {
    const JAPANESE: &str = "feature 同士は直接依存しない。共有するものは shared に置く";
    const ENGLISH: &str =
        "Features do not depend on each other directly. Put shared code in shared.";
    let fixture = std::fs::read_to_string(DECLARATION).unwrap();
    let end = fixture.find("\n}\n").unwrap() + 3;
    let declaration = &fixture[..end];
    assert!(declaration.starts_with("import_guard::architecture! {\n    for(*) {"));
    assert!(declaration.contains(JAPANESE));
    assert!(fixture.contains("            allow(direct(super));\n"));
    let violation = (errors(&analysis("")).into_iter())
        .find(|e| e.contains("crate::features::auth -> crate::features::billing::Invoice"))
        .unwrap()
        .replace("tests/siblings/", "src/");
    assert!(violation.contains(JAPANESE), "{violation}");
    for (document, reason, article) in [
        ("../README.ja.md", JAPANESE, false),
        ("../docs/ja/for.md", JAPANESE, true),
        ("../README.md", ENGLISH, false),
        ("../docs/for.md", ENGLISH, true),
    ] {
        let text = std::fs::read_to_string(document).unwrap();
        let quoted =
            format!("```rust\n// features/mod.rs\n{declaration}```").replace(JAPANESE, reason);
        assert!(text.contains(&quoted), "{document} lacks:\n{quoted}");
        let output = format!("```text\n{violation}\n```").replace(JAPANESE, reason);
        assert!(text.contains(&output), "{document} lacks:\n{output}");
        if article {
            let extended = quoted.replace(
                &format!("{reason}\");\n"),
                &format!("{reason}\");\n            allow(direct(super));\n"),
            );
            assert!(text.contains(&extended), "{document} lacks:\n{extended}");
            assert!(text.contains("`allow(direct(super));`"), "{document}");
        }
    }
}
