#[test]
fn directions() {
    let issues = import_guard_build::analyze(std::path::Path::new("tests/sample/lib.rs"));
    for s in &issues {
        println!("{s}");
    }
    assert_eq!(issues.len(), 5);
    for (kind, n) in [("incoming", 2), ("outgoing", 2), ("reexport", 1)] {
        assert_eq!(issues.iter().filter(|s| s.contains(kind)).count(), n);
    }
}
