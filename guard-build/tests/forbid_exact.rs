use import_guard_build::{Status, cargo_cfg, inspect};
use std::path::Path;

const ROOT: &str = "tests/forbid_exact/lib.rs";

#[test]
fn exact_module_conflicts_with_its_direct_definitions_without_references() {
    let cfg = cargo_cfg([("CARGO_CFG_FEATURE".into(), "conflict".into())]);
    let analysis = inspect(Path::new(ROOT), &cfg);
    let errors: Vec<_> = analysis.errors.iter().map(ToString::to_string).collect();
    let report = errors.join("\n");
    assert!(!analysis.valid, "{report}");
    assert_eq!(errors.len(), 2, "{report}");
    for owner in ["crate::domain::child", "crate::reverse"] {
        assert!(
            errors.iter().any(|e| e.contains(owner)
                && e.contains("forbid(")
                && e.contains("forbidden path: crate::infra::query")),
            "{report}"
        );
    }
    assert!(analysis.effective(&[]).is_empty());
}

#[test]
fn exact_module_excludes_submodules_and_exact_type_excludes_members() {
    let analysis = inspect(Path::new(ROOT), &Default::default());
    assert!(analysis.valid, "{:?}", analysis.errors);
    let pairs = analysis.effective(&[]);
    for (target, expected) in [
        ("crate::infra", Status::Denied),
        ("crate::infra::sub", Status::Allowed),
    ] {
        assert!(
            pairs
                .iter()
                .any(|pair| pair.source == "crate::domain::child"
                    && pair.target == target
                    && pair.status == expected)
        );
    }
}
