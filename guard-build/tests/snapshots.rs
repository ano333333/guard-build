//! Characterization snapshots: every fixture directory under `tests/` (plus the cfg and
//! extern-set variants in `common::VARIANTS`) is run through `inspect` and dumped twice:
//! `<case>.structured` for decisions and `<case>.messages` for error and warning text.
//!
//! Review changes with `cargo insta review` or regenerate with
//! `INSTA_UPDATE=always cargo test -p import-guard-build --test snapshots`.
mod common;

use common::{Case, cases, expected_snapshots, messages, relative, snapshot_dir, structured};
use std::{collections::BTreeSet, fs, panic};

/// Dump every case on its own thread; the analysis itself stays on that thread.
fn dumps(cases: &[Case]) -> Vec<(String, String)> {
    std::thread::scope(|scope| {
        let handles: Vec<_> = cases
            .iter()
            .map(|case| {
                scope.spawn(move || {
                    let analysis = case.inspect();
                    (structured(&analysis), messages(&analysis))
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    })
}

#[test]
fn fixtures_match_snapshots() {
    let cases = cases();
    let dumps = dumps(&cases);
    let mut failed = vec![];
    for (case, (structured, messages)) in cases.iter().zip(dumps) {
        let mut settings = insta::Settings::clone_current();
        let variant = match (case.name.split_once('@'), &case.options.externs) {
            (None, _) => "the default cfg".to_owned(),
            (Some((_, v)), None) => format!("cfg variant {v}"),
            (Some((_, v)), Some(externs)) => format!(
                "variant {v} and the extern crates {}",
                externs.iter().cloned().collect::<Vec<_>>().join(", ")
            ),
        };
        settings.set_description(format!("inspect({}) with {variant}", relative(&case.root)));
        settings.set_omit_expression(true);
        settings.set_prepend_module_to_snapshot(true);
        for (kind, text) in [("structured", structured), ("messages", messages)] {
            let name = format!("{}.{kind}", case.name);
            let result = panic::catch_unwind(panic::AssertUnwindSafe(|| {
                settings.bind(|| insta::assert_snapshot!(name.clone(), text));
            }));
            if result.is_err() {
                failed.push(name);
            }
        }
    }
    assert!(failed.is_empty(), "snapshot mismatches: {failed:?}");
}

/// Every case needs committed snapshots and every snapshot needs a case.
#[test]
fn snapshots_and_fixtures_correspond() {
    let expected = expected_snapshots(&cases());
    let present: BTreeSet<_> = fs::read_dir(snapshot_dir())
        .map(|dir| {
            dir.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".snap"))
                .collect()
        })
        .unwrap_or_default();
    let orphans: Vec<_> = present.difference(&expected).collect();
    assert!(
        orphans.is_empty(),
        "snapshots without a fixture: {orphans:?}"
    );
    // While insta is writing snapshots, fixtures_match_snapshots reports missing ones.
    if std::env::var_os("INSTA_UPDATE").is_none() || std::env::var_os("CI").is_some() {
        let missing: Vec<_> = expected.difference(&present).collect();
        assert!(
            missing.is_empty(),
            "fixtures without snapshots: {missing:?}"
        );
    }
}
