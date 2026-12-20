#[test]
fn directions() {
    let issues = import_guard_build::analyze(
        std::path::Path::new("tests/sample/lib.rs"),
        &Default::default(),
    );
    for s in &issues {
        println!("{s}");
    }
    assert_eq!(issues.len(), 6);
    for owner in ["leak", "restricted"] {
        assert!(issues.iter().any(|e| e.contains(&format!(
            "crate::{owner} -> crate::data::Value violates incoming"
        ))));
    }
    for (kind, n) in [("incoming", 4), ("outgoing", 2)] {
        assert_eq!(issues.iter().filter(|s| s.contains(kind)).count(), n);
    }
}

fn extended(native: bool) -> Vec<String> {
    let mut env = vec![("CARGO_CFG_TEST".to_owned(), String::new())];
    if native {
        env.push(("CARGO_CFG_FEATURE".into(), "a,native".into()));
        env.push(("CARGO_CFG_TARGET_OS".into(), "linux".into()));
    }
    import_guard_build::analyze(
        std::path::Path::new("tests/extended/lib.rs"),
        &import_guard_build::cargo_cfg(env),
    )
}

#[test]
fn inheritance_items_and_imports() {
    let issues = extended(false);
    let report = issues.join("\n");
    for expected in [
        "::std::io::stdout",
        "::println",
        "::tokio::task",
        "::tokio::time",
        "::tokio::time::sleep",
        "crate::model::Widget::new",
        "violates incoming",
        "crate::leak -> crate::layer::child::Data violates incoming",
        "crate::limited -> crate::layer::child::internal",
        "crate::foreign -> ::tokio::task",
    ] {
        assert!(report.contains(expected), "{expected} missing:\n{report}");
    }
    assert!(report.contains("::image::ImageReader::new") && report.contains("::std::fs::read"));
    assert_eq!(issues.len(), 12, "{report}");
}
#[test]
fn cargo_conditions() {
    let off = extended(false);
    let enabled = extended(true);
    let diff = enabled
        .iter()
        .filter(|s| !off.contains(s))
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        diff.contains("model::run") && diff.contains("model::N"),
        "{diff}"
    );
    assert_eq!(enabled.len(), off.len() + 2);
}

#[test]
fn glob_and_false_positives() {
    let (errors, warnings) = import_guard_build::analyze_with_warnings(
        std::path::Path::new("tests/glob/lib.rs"),
        &Default::default(),
    );
    let report = errors.join("\n");
    assert_eq!(errors.len(), 5, "{report}");
    for expected in [
        "ui::widget -> ::println",
        "ui::page::widget -> ::println",
        "ui::page::widget -> ::dbg",
        "ui::page::focus_state -> crate::ui::page::widget::A::new",
        "ui -> ::image::Decoder",
    ] {
        assert!(report.contains(expected), "{expected} missing: {report}");
    }
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("unused allow(::unused)"));
}

#[test]
fn module_choices_and_precedence() {
    let errors = import_guard_build::analyze(
        std::path::Path::new("tests/choices/lib.rs"),
        &Default::default(),
    );
    let report = errors.join("\n");
    assert_eq!(errors.len(), 5, "{report}");
    for expected in [
        "stores -> ::image::Reader",
        "stores::terminal_image -> ::image::Reader",
        "widgets -> ::image::Reader",
        "stores::widget -> ::println",
        "widgets::ui::panel -> ::println",
    ] {
        assert!(report.contains(expected), "{expected} missing: {report}");
    }
}

#[test]
fn embedded_paths_and_test_exclusions() {
    let root = std::path::Path::new("tests/embedded/lib.rs");
    let errors = import_guard_build::analyze(root, &Default::default());
    let report = errors.join("\n");
    assert_eq!(errors.len(), 9, "{report}");
    for (path, n) in [
        ("::std::fs::metadata", 3),
        ("::std::fs::read", 3),
        ("::println", 1),
        ("crate::stores::T", 1),
        ("crate::stores::probe_default", 1),
    ] {
        assert_eq!(report.matches(path).count(), n, "{report}");
    }
}

#[test]
fn strict_mode_rejects_unused_allow() {
    let root = std::path::Path::new("tests/strict/lib.rs");
    import_guard_build::check(root);
    assert!(std::panic::catch_unwind(|| import_guard_build::check_strict(root)).is_err());
}

#[test]
fn declaration_conflicts_are_reported_without_references() {
    let errors = import_guard_build::analyze(
        std::path::Path::new("tests/conflicts/lib.rs"),
        &Default::default(),
    );
    assert_eq!(errors.len(), 4, "{errors:?}");
    assert!(
        errors
            .iter()
            .all(|e| e.contains("ambiguous architecture rules"))
    );
    let report = errors.join("\n");
    assert_eq!(report.matches("(equivalent)").count(), 3, "{report}");
    assert!(
        report.contains("incomparable")
            && report.contains("overlapping path: crate::components::widget"),
        "{report}"
    );
}

#[test]
fn narrower_targets_override_broader_ones_in_both_directions() {
    let errors = import_guard_build::analyze(
        std::path::Path::new("tests/specificity/lib.rs"),
        &Default::default(),
    );
    assert_eq!(errors.len(), 6, "{errors:?}");
    let report = errors.join("\n");
    for path in [
        "::std::string::String::new",
        "::std::fs::read",
        "::ratatui::Frame",
        "::lib::ui::sub::widget::Denied",
        "intersection -> ::image::Reader",
        "intersection -> ::tokio::task",
    ] {
        assert!(report.contains(path), "{report}");
    }
}

#[test]
fn cycles_require_a_return_path_inside_the_selected_subtree() {
    let root = std::path::Path::new("tests/cycles/lib.rs");
    assert!(import_guard_build::analyze(root, &Default::default()).is_empty());
    let cfg = import_guard_build::cargo_cfg([("CARGO_CFG_FEATURE".into(), "cycle".into())]);
    let errors = import_guard_build::analyze(root, &cfg);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("crate::ui::app -> crate::ui::issue -> crate::ui::request -> crate::ui::app violates acyclic()"),"{errors:?}");
    assert_eq!(errors[0].matches("lib.rs:").count(), 4);
}

#[test]
fn transitive_paths_are_shortest_and_include_reexports() {
    let root = std::path::Path::new("tests/transitive/lib.rs");
    let errors = import_guard_build::analyze(root, &Default::default());
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains(
            "crate::entities::child -> crate::vos -> crate::clients::api violates deny_transitive"
        ),
        "{errors:?}"
    );
    assert_eq!(errors[0].matches("lib.rs:").count(), 3);
    let cfg = import_guard_build::cargo_cfg([("CARGO_CFG_FEATURE".into(), "direct,secret".into())]);
    let errors = import_guard_build::analyze(root, &cfg);
    assert_eq!(errors.len(), 2, "{errors:?}");
    let report = errors.join("\n");
    assert!(
        report.contains("crate::entities::child -> crate::clients::api violates deny_transitive"),
        "{report}"
    );
    assert!(report.contains("crate::store::Secret"), "{report}");
}

#[test]
fn classify_incoming_references_by_definition() {
    let errors = import_guard_build::analyze(
        std::path::Path::new("tests/kinds/lib.rs"),
        &Default::default(),
    );
    let report = errors.join("\n");
    for expected in [
        "blocked -> crate::gated::run violates incoming at",
        "crate -> crate::contracts::ports::Save violates incoming(trait)",
        "caller -> crate::embedded::default_id violates incoming(fn)",
        "caller -> crate::embedded::Id::new violates incoming(impl)",
        "ui -> crate::domain::User::new violates incoming(impl)",
        "ui -> crate::domain::User::save violates incoming(impl)",
        "ui -> crate::domain::User::LIMIT violates incoming(impl)",
        "ui -> crate::domain::load violates incoming(fn)",
        "ui -> crate::domain::Repository::get violates incoming(trait)",
        "adapter -> crate::domain::User::new violates incoming(impl)",
        "adapter -> crate::domain::User violates incoming(struct)",
        "adapter -> crate::domain::Status::Ready violates incoming(enum)",
    ] {
        assert!(report.contains(expected), "missing {expected}\n{report}");
    }
    assert_eq!(
        report
            .matches("Repository violates incoming(trait)")
            .count(),
        2,
        "{report}"
    );
    assert_eq!(
        report
            .matches("adapter -> crate::domain::User violates incoming(struct)")
            .count(),
        2,
        "{report}"
    );
    assert_eq!(errors.len(), 15, "{report}");
}
