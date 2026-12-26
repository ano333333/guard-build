//! Run the real binary against a throwaway Cargo package.
use serde_json::Value;
use std::{path::PathBuf, process::Command, sync::OnceLock};

const LIB: &str = r#"
import_guard::architecture! {
    for(entities) { outgoing { deny_transitive(crate::clients, reason = "entities stay pure"); } }
    for(nothing) { outgoing { deny(::std); } }
}
mod domain {
    import_guard::architecture! {
        incoming(inherent) { allow_only(crate::service); }
        incoming(trait) { deny(crate::ui); }
        outgoing { allow_only(); }
    }
    pub struct User;
    impl User { pub fn new() -> Self { Self } }
    pub trait Repo { fn get(&self); }
}
mod service {
    import_guard::architecture! { outgoing { allow(crate::domain); deny(::std::fs); allow(::unused); } }
    use crate::domain::User;
    fn run() { let _ = User::new(); std::fs::read("x"); }
}
mod ui {
    import_guard::architecture! { outgoing { forbid(crate::clients); } }
    use crate::domain::{User, Repo};
    fn show(_: &User) { let _ = User::new(); }
    mod editor { use crate::domain::Repo; }
}
mod open {
    import_guard::architecture! { outgoing { default(local, deny); default(external, allow); } }
}
mod entities { use crate::vos::Id; }
mod vos { pub struct Id; pub use crate::clients::Client; }
mod clients { pub struct Client; }
mod app {
    import_guard::architecture! { acyclic(); }
    mod a { use super::b::B; pub struct A; }
    mod b {
        #[cfg(feature = "cycle")]
        use super::a::A;
        pub struct B;
    }
}
"#;

fn manifest() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli-fixture");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
             [features]\ncycle = []\n\n[workspace]\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/lib.rs"), LIB).unwrap();
        dir.join("Cargo.toml")
    })
}

fn output(args: &str) -> (String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
        .args(["import-guard", "graph", "--manifest-path"])
        .arg(manifest())
        .args(args.split_whitespace())
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{args}: {stderr}");
    (String::from_utf8(output.stdout).unwrap(), stderr)
}

fn run(args: &str) -> String {
    output(args).0
}

#[test]
fn lint_warnings_are_printed_without_failing() {
    let (_, stderr) = output("");
    assert!(
        stderr.contains("warning: unmatched_selector: ")
            && stderr.contains("for(nothing) in crate selects no module"),
        "{stderr}"
    );
    assert!(
        stderr.contains("warning: unused_allow: ") && stderr.contains("unused allow(::unused)"),
        "{stderr}"
    );
}

fn json(args: &str) -> Value {
    serde_json::from_str(&run(&format!("{args} --format json"))).unwrap()
}

fn edge<'a>(doc: &'a Value, from: &str, to: &str, style: &str) -> Option<&'a Value> {
    doc["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["from"] == from && e["to"] == to && e["style"] == style)
}

#[test]
fn rules_view_keeps_declared_intent() {
    let text = run("");
    assert!(text.starts_with("flowchart LR\n"), "{text}");
    for expected in [
        "for(entities) outgoing deny_transitive",
        "for(nothing) @ crate",
        "(一致するモジュールなし)",
        "outgoing allow (未使用)",
        "outgoing allow_only()",
        "incoming(inherent) allow_only",
        "crate::app<br/>acyclic()",
    ] {
        assert!(text.contains(expected), "{expected} missing:\n{text}");
    }
    let doc = json("");
    // incoming rules point from the allowed or denied users to the owner.
    assert!(
        edge(&doc, "crate::ui", "crate::domain", "deny").is_some(),
        "{doc}"
    );
    assert!(edge(&doc, "crate::service", "crate::domain", "allow-only").is_some());
    assert!(edge(&doc, "crate::entities", "crate::clients", "transitive").is_some());
    // A reason is part of the JSON rule and of no label.
    let reasons: Vec<_> = doc["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| (rule["operation"].as_str().unwrap(), &rule["reason"]))
        .collect();
    let reason = serde_json::json!("entities stay pure");
    assert!(
        reasons.contains(&("deny_transitive", &reason))
            && reasons.contains(&("forbid", &Value::Null)),
        "{reasons:?}"
    );
    for format in [
        "",
        "--format dot",
        "--view effective",
        "--view dependencies",
    ] {
        assert!(!run(format).contains("entities stay pure"), "{format}");
    }
    let deny_only = json("--deny-only");
    assert!(edge(&deny_only, "crate::service", "::unused", "allow").is_none());
    let kinds = run("--kind trait");
    assert!(kinds.contains("incoming(trait) deny") && !kinds.contains("incoming(inherent)"));
    let kinds = run("--kind inherent,macro");
    assert!(kinds.contains("incoming(inherent) allow_only") && !kinds.contains("incoming(trait)"));
}

#[test]
fn forbid_is_drawn_apart_from_deny_and_decides_unused_pairs() {
    let doc = json("--deny-only");
    let forbid = edge(&doc, "crate::ui", "crate::clients", "forbid").expect("forbid edge");
    assert_eq!(forbid["labels"][0], "outgoing forbid (未使用)", "{forbid}");
    assert!(edge(&doc, "crate::ui", "crate::clients", "deny").is_none());
    let rule = doc["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["operation"] == "forbid")
        .unwrap();
    assert_eq!(rule["owner"], "crate::ui");
    assert!(rule["default"].is_null(), "{rule}");
    // The child editor has no reference to clients, yet the inherited forbid decides it.
    let effective = json("--view effective --deny-only");
    let pair = edge(&effective, "crate::ui::editor", "crate::clients", "deny").expect("pair");
    let description = pair["details"][0]["facets"][0]["rules"][0]["description"].as_str();
    assert!(
        description.is_some_and(|d| d.contains("outgoing forbid(crate::clients)")),
        "{pair}"
    );
}

#[test]
fn dependencies_view_counts_references_and_violations() {
    let doc = json("--view dependencies");
    let ui = edge(&doc, "crate::ui", "crate::domain", "violation").expect("ui violation");
    // `use Repo` violates incoming(trait), `User::new()` violates incoming(inherent).
    assert_eq!(ui["details"][0]["violations"], 2, "{ui}");
    assert_eq!(ui["details"][0]["references"], 4, "{ui}");
    assert!(edge(&doc, "crate::service", "::std::fs", "violation").is_some());
    assert!(edge(&doc, "crate::service", "crate::domain", "reference").is_some());
    let path = edge(&doc, "crate::entities", "crate::vos", "violation").expect("path step");
    assert!(
        path["labels"][0]
            .as_str()
            .unwrap()
            .contains("deny_transitive 違反")
    );
    let only = json("--view dependencies --violations");
    assert!(edge(&only, "crate::service", "crate::domain", "reference").is_none());
    // Cargo features select the analyzed configuration.
    assert!(edge(&doc, "crate::app::b", "crate::app::a", "violation").is_none());
    let cycle = json("--view dependencies --features cycle");
    let back = edge(&cycle, "crate::app::b", "crate::app::a", "violation").expect("cycle");
    assert!(back["labels"][0].as_str().unwrap().contains("acyclic()"));
    let collapsed = json("--view dependencies --features cycle --depth 1");
    assert!(
        collapsed["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["id"] != "crate::app::a")
    );
}

#[test]
fn effective_view_shows_decisions_for_unused_pairs() {
    let doc = json("--view effective");
    assert!(
        edge(&doc, "crate::ui", "crate::domain", "mixed").is_some(),
        "{doc}"
    );
    assert!(edge(&doc, "crate::entities", "crate::clients", "transitive").is_some());
    // domain uses nothing, yet its empty allow_only() denies every local target.
    assert!(edge(&doc, "crate::domain", "crate::clients", "deny").is_some());
    assert!(edge(&doc, "crate::service", "::std::fs", "deny").is_some());
    let structs = json("--view effective --kind struct");
    assert!(edge(&structs, "crate::ui", "crate::domain", "unconstrained").is_some());
    let focused = json("--view effective --focus crate::domain");
    for e in focused["edges"].as_array().unwrap() {
        assert!(
            e["from"] == "crate::domain" || e["to"] == "crate::domain",
            "{e}"
        );
    }
    let denied = json("--view effective --deny-only");
    assert!(denied["edges"].as_array().unwrap().iter().all(|e| {
        ["deny", "mixed", "transitive", "violation"].contains(&e["style"].as_str().unwrap())
    }));
    let dot = run("--view effective --format dot");
    assert!(dot.starts_with("digraph import_guard {"), "{dot}");
}

fn edges(doc: &Value) -> &Vec<Value> {
    doc["edges"].as_array().unwrap()
}

#[test]
fn focus_selects_original_paths_before_depth_collapses_them() {
    let doc = json("--view dependencies --focus crate::ui::editor --depth 1");
    let ui = edge(&doc, "crate::ui", "crate::domain", "violation").expect("collapsed edge");
    // Only editor's reference survives the focus, not those of crate::ui itself.
    assert_eq!(ui["details"][0]["references"], 1, "{doc}");
    let effective = json("--view effective --focus crate::ui::editor --depth 1");
    assert!(
        edge(&effective, "crate::ui", "crate::domain", "mixed").is_some(),
        "{effective}"
    );
}

#[test]
fn violations_are_counted_after_the_kind_filter() {
    // The only violations are trait, inherent and an external fs path: none is a fn reference.
    let doc = json("--kind fn --violations");
    assert!(edges(&doc).is_empty(), "{doc}");
    // The unmatched for(nothing) selector has no violations either.
    assert!(doc["nodes"].as_array().unwrap().is_empty(), "{doc}");
    let traits = json("--kind trait --violations");
    assert!(
        edge(&traits, "crate::ui", "crate::domain", "deny").is_some(),
        "{traits}"
    );
    assert_eq!(edges(&traits).len(), 1, "{traits}");
}

#[test]
fn effective_violations_include_cycles_apart_from_direct_decisions() {
    let doc = json("--view effective --violations --features cycle");
    let back = edge(&doc, "crate::app::b", "crate::app::a", "violation").expect("cycle step");
    assert!(
        back["labels"][0].as_str().unwrap().contains("acyclic()"),
        "{back}"
    );
    assert!(edge(&doc, "crate::entities", "crate::vos", "violation").is_some());
}

#[test]
fn empty_allow_only_is_drawn_as_a_denial() {
    let doc = json("");
    // Outgoing allow_only() denies local and external paths by default.
    for others in ["(境界外の自クレート)", "(外部クレート)"] {
        let e = edge(&doc, "crate::domain", others, "deny").expect("denial");
        assert!(
            e["labels"][0]
                .as_str()
                .unwrap()
                .contains("outgoing allow_only() で禁止"),
            "{e}"
        );
    }
    let rule = doc["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| {
            r["owner"] == "crate::domain"
                && r["operation"] == "allow_only"
                && r["targets"].as_array().unwrap().is_empty()
        })
        .unwrap();
    assert_eq!(
        rule["default"],
        serde_json::json!({"action": "deny", "domains": ["local", "external"]})
    );
    // --local-only keeps the local denial and drops the external one.
    let local = json("--local-only");
    assert!(edge(&local, "crate::domain", "(境界外の自クレート)", "deny").is_some());
    assert!(edge(&local, "crate::domain", "(外部クレート)", "deny").is_none());
}

#[test]
fn defaults_are_drawn_per_domain_and_decide_unused_pairs() {
    let doc = json("");
    let local = edge(&doc, "crate::open", "(境界外の自クレート)", "deny").expect("local");
    assert!(
        local["labels"][0]
            .as_str()
            .unwrap()
            .contains("outgoing default(local, deny)"),
        "{local}"
    );
    let external = edge(&doc, "crate::open", "(外部クレート)", "allow").expect("external");
    assert!(
        external["labels"][0]
            .as_str()
            .unwrap()
            .contains("outgoing default(external, allow)"),
        "{external}"
    );
    let rule = |operation: &str, owner: &str| {
        doc["rules"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["operation"] == operation && r["owner"] == owner)
            .map(|r| r["default"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rule("default", "crate::open"),
        [
            serde_json::json!({"action": "deny", "domains": ["local"]}),
            serde_json::json!({"action": "allow", "domains": ["external"]}),
        ]
    );
    // allow_only keeps its name and reports the default it implies.
    assert_eq!(
        rule("allow_only", "crate::domain")[0],
        serde_json::json!({"action": "deny", "domains": ["local"]})
    );
    assert_eq!(rule("deny", "crate::service")[0], Value::Null);
    let deny_only = json("--deny-only");
    assert!(edge(&deny_only, "crate::open", "(境界外の自クレート)", "deny").is_some());
    assert!(edge(&deny_only, "crate::open", "(外部クレート)", "allow").is_none());
    // open references nothing, yet its defaults decide every target.
    let effective = json("--view effective");
    assert!(edge(&effective, "crate::open", "crate::clients", "deny").is_some());
    assert!(edge(&effective, "crate::open", "::*", "allow").is_some());
}

#[test]
fn local_only_drops_external_paths_in_every_view() {
    for view in ["rules", "dependencies", "effective"] {
        let doc = json(&format!("--view {view} --local-only"));
        let nodes = doc["nodes"].as_array().unwrap();
        assert!(!nodes.is_empty(), "{view}");
        assert!(
            nodes
                .iter()
                .all(|n| !n["id"].as_str().unwrap().starts_with("::")),
            "{view}: {doc}"
        );
    }
}

/// A throwaway Cargo workspace for `cargo import-guard check`, rebuilt from scratch.
fn workspace(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("check-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // Packages depend on the macro crate of this repository by path.
        let guard = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .display()
            .to_string();
        std::fs::write(path, text.replace("GUARD", &guard)).unwrap();
    }
    dir
}

/// A package manifest with the import-guard macro and extra dependency lines.
fn package(name: &str, dependencies: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [dependencies]\nimport-guard = {{ path = 'GUARD' }}\n{dependencies}\n"
    )
}

/// Run `cargo import-guard check` in `dir`; returns success and stderr.
fn check(dir: &std::path::Path, args: &str) -> (bool, String) {
    let (ok, _, stderr) = check_output(dir, args);
    (ok, stderr)
}

/// Like [`check`], with stdout before stderr.
fn check_output(dir: &std::path::Path, args: &str) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
        .args(["import-guard", "check"])
        .args(args.split_whitespace())
        .current_dir(dir)
        .env("CARGO_NET_OFFLINE", "true")
        .env("IMPORT_GUARD_TIMINGS", "1")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET_DIR")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env_remove("RUSTC_WRAPPER")
        .output()
        .unwrap();
    (
        output.status.success(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn check_fails_on_violations_and_reruns_after_an_edit() {
    let dir = workspace(
        "violation",
        &[
            (
                "Cargo.toml",
                &format!("{}[workspace]\n", package("app", "")),
            ),
            (
                "src/lib.rs",
                "pub mod store {\n    import_guard::architecture! { outgoing { deny(::std::fs, reason = \"read through the cache\"); } }\n    \
                 pub fn load() -> usize { std::fs::read(\"x\").map_or(0, |b| b.len()) }\n}\n",
            ),
        ],
    );
    let (ok, stderr) = check(&dir, "");
    assert!(!ok, "{stderr}");
    // The position is the reference, the note the `deny` of the second line, and the
    // reason of that rule follows it.
    assert!(
        stderr.contains(
            "error[import_guard::outgoing]: crate::store -> ::std::fs::read violates outgoing \
             deny(::std::fs)\n  --> src/lib.rs:3:30\n   = note: rule defined at src/lib.rs:2:46\n   \
             = reason: read through the cache\n"
        ) && stderr.contains("could not compile `app` (lib) due to 1 previous error"),
        "{stderr}"
    );
    // --message-format=json passes the diagnostic on with its code and spans.
    let (ok, stdout, _) = check_output(&dir, "--message-format=json");
    assert!(!ok, "{stdout}");
    let messages: Vec<Value> = stdout
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|v| v["reason"] == "compiler-message")
        .map(|v| v["message"].clone())
        .collect();
    let [message] = &messages[..] else {
        panic!("{stdout}");
    };
    assert_eq!(message["code"]["code"], "import_guard::outgoing");
    assert_eq!(message["level"], "error");
    assert_eq!(
        message["message"],
        "crate::store -> ::std::fs::read violates outgoing deny(::std::fs)"
    );
    // `std::fs::read` on line 3, with the byte offsets of the file.
    let span = &message["spans"][0];
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).unwrap();
    let start = source.find("std::fs::read").unwrap();
    assert_eq!(
        [
            &span["file_name"],
            &span["line_start"],
            &span["column_start"],
            &span["line_end"],
            &span["column_end"],
            &span["byte_start"],
            &span["byte_end"],
            &span["is_primary"],
        ],
        [
            &serde_json::json!("src/lib.rs"),
            &serde_json::json!(3),
            &serde_json::json!(30),
            &serde_json::json!(3),
            &serde_json::json!(43),
            &serde_json::json!(start),
            &serde_json::json!(start + "std::fs::read".len()),
            &serde_json::json!(true),
        ],
        "{span}"
    );
    let note = &message["children"][0];
    assert_eq!(note["level"], "note");
    assert_eq!(note["message"], "rule defined at src/lib.rs:2:46");
    assert_eq!(
        [
            &note["spans"][0]["line_start"],
            &note["spans"][0]["column_start"],
            &note["spans"][0]["column_end"]
        ],
        [
            &serde_json::json!(2),
            &serde_json::json!(46),
            &serde_json::json!(50)
        ]
    );
    let reason = &message["children"][1];
    assert_eq!(reason["level"], "note");
    assert_eq!(reason["message"], "reason: read through the cache");
    assert_eq!(reason["spans"], serde_json::json!([]));
    // A failed unit is never fresh: the error comes back without any edit.
    let (ok, stderr) = check(&dir, "");
    assert!(!ok && stderr.contains("violates outgoing"), "{stderr}");
    std::fs::write(
        dir.join("src/lib.rs"),
        "pub mod store {\n    import_guard::architecture! { outgoing { deny(::std::fs); } }\n    \
         pub fn load() -> usize { 0 }\n}\n",
    )
    .unwrap();
    let (ok, stderr) = check(&dir, "");
    assert!(ok && !stderr.contains("import_guard::"), "{stderr}");
    assert!(stderr.contains("app (src/lib.rs): analysed"), "{stderr}");
}

#[test]
fn check_replays_warnings_and_strict_reruns_the_analysis() {
    let dir = workspace(
        "warnings",
        &[
            (
                "Cargo.toml",
                &format!("{}[workspace]\n", package("app", "")),
            ),
            (
                "src/lib.rs",
                "import_guard::architecture! { outgoing { allow(::unused); } }\npub fn f() {}\n",
            ),
        ],
    );
    let warning = "warning[import_guard::unused_allow]: unused allow(::unused) in crate\n  \
                   --> src/lib.rs:1:42\n";
    let (ok, stderr) = check(&dir, "");
    assert!(ok && stderr.contains(warning), "{stderr}");
    assert!(stderr.contains("Checking app"), "{stderr}");
    assert!(
        stderr.contains("`app` (lib) generated 1 warning"),
        "{stderr}"
    );
    // Fresh: Cargo replays the cached diagnostics without running the wrapper.
    let (ok, stderr) = check(&dir, "");
    assert!(ok && stderr.contains(warning), "{stderr}");
    assert!(!stderr.contains("Checking app"), "{stderr}");
    // --strict is tracked like an env! variable, so the crate is analysed again.
    let (ok, stderr) = check(&dir, "--strict");
    assert!(!ok, "{stderr}");
    assert!(
        stderr.contains(
            "error[import_guard::unused_allow]: unused allow(::unused) in crate\n  \
             --> src/lib.rs:1:42\n"
        ),
        "{stderr}"
    );
    let (ok, stderr) = check(&dir, "");
    assert!(ok && stderr.contains(warning), "{stderr}");
}

#[test]
fn check_skips_members_without_declarations_and_test_builds() {
    let dir = workspace(
        "members",
        &[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"guarded\", \"plain\"]\nresolver = \"2\"\n",
            ),
            ("guarded/Cargo.toml", &package("guarded", "")),
            (
                "guarded/src/lib.rs",
                "import_guard::architecture! { outgoing { deny(::std::fs); } }\n\
                 pub fn f() -> bool { std::fs::metadata(\".\").is_ok() }\n",
            ),
            ("guarded/src/main.rs", "fn main() { guarded::f(); }\n"),
            ("plain/Cargo.toml", &package("plain", "")),
            (
                "plain/src/lib.rs",
                "pub fn g() -> bool { std::fs::metadata(\".\").is_ok() }\n",
            ),
        ],
    );
    let (ok, stderr) = check(&dir, "--workspace --all-targets");
    assert!(!ok, "{stderr}");
    assert!(
        stderr.contains("crate -> ::std::fs::metadata violates"),
        "{stderr}"
    );
    assert!(
        stderr.contains("plain (plain/src/lib.rs): skipped, no architecture!"),
        "{stderr}"
    );
    assert!(!stderr.contains("no_declarations"), "{stderr}");
    // The library is analysed once, not again for its --test harness build.
    assert_eq!(
        stderr.matches("guarded (guarded/src/lib.rs): ").count(),
        1,
        "{stderr}"
    );
    let (ok, stderr) = check(&dir, "-p plain");
    assert!(ok, "{stderr}");
}

#[test]
fn check_matches_rules_on_extern_crates_and_their_aliases() {
    let dir = workspace(
        "externs",
        &[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"app\", \"engine\", \"helper\", \"derive\"]\nresolver = \"2\"\n",
            ),
            (
                "app/Cargo.toml",
                &package(
                    "app",
                    "engine = { path = \"../engine\" }\n\
                     alias = { package = \"helper-lib\", path = \"../helper\" }\n\
                     derive = { path = \"../derive\" }\n",
                ),
            ),
            (
                "app/src/lib.rs",
                "pub mod ui {\n    import_guard::architecture! { outgoing { deny(::engine, ::alias, ::ConfigBuilder); } }\n    \
                 pub fn f() { engine::run(); }\n    \
                 pub fn g() { alias::help(); }\n    \
                 #[derive(derive::Builder)]\n    pub struct Config;\n    \
                 pub fn h() { let _ = ConfigBuilder::new(); }\n}\n",
            ),
            ("engine/Cargo.toml", &package("engine", "")),
            ("engine/src/lib.rs", "pub fn run() {}\n"),
            ("helper/Cargo.toml", &package("helper-lib", "")),
            ("helper/src/lib.rs", "pub fn help() {}\n"),
            (
                "derive/Cargo.toml",
                "[package]\nname = \"derive\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\nproc-macro = true\n",
            ),
            (
                "derive/src/lib.rs",
                "use proc_macro::{TokenStream, TokenTree};\n\
                 #[proc_macro_derive(Builder)]\n\
                 pub fn builder(input: TokenStream) -> TokenStream {\n    \
                 let mut tokens = input.into_iter();\n    \
                 let name = loop {\n        \
                 match tokens.next() {\n            \
                 Some(TokenTree::Ident(i)) if i.to_string() == \"struct\" => break tokens.next().unwrap().to_string(),\n            \
                 Some(_) => {}\n            \
                 None => panic!(\"no struct\"),\n        }\n    };\n    \
                 format!(\"pub struct {name}Builder; impl {name}Builder {{ pub fn new() -> Self {{ {name}Builder }} }}\")\n        \
                 .parse()\n        .unwrap()\n}\n",
            ),
        ],
    );
    let (ok, stderr) = check(&dir, "-p app");
    assert!(!ok, "{stderr}");
    assert!(
        stderr.contains("crate::ui -> ::engine::run violates outgoing"),
        "{stderr}"
    );
    assert!(
        stderr.contains("crate::ui -> ::alias::help violates outgoing"),
        "{stderr}"
    );
    // A derive-generated name is not a crate: only the build.rs API reports it.
    assert!(!stderr.contains("ConfigBuilder::new"), "{stderr}");
    assert!(stderr.contains("due to 2 previous errors"), "{stderr}");
    // graph resolves the same extern crate names from cargo metadata and agrees.
    let graph = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
        .args(["import-guard", "graph", "-p", "app", "--format", "json"])
        .current_dir(&dir)
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap();
    let graph = String::from_utf8(graph.stderr).unwrap();
    for expected in ["::engine::run violates", "::alias::help violates"] {
        assert!(graph.contains(expected), "{graph}");
    }
    assert!(
        !graph.contains("-> ::ConfigBuilder") && !graph.contains("declared dependencies"),
        "{graph}"
    );
    let errors = import_guard_build::analyze(
        &dir.join("app/src/lib.rs"),
        &import_guard_build::CfgOptions::default(),
    );
    assert!(
        errors.iter().any(|e| e
            .message
            .contains("crate::ui -> ::ConfigBuilder::new violates")),
        "{errors:?}"
    );
}

#[test]
fn graph_and_check_show_the_targets_a_group_expands_to() {
    let dir = workspace(
        "groups",
        &[
            (
                "Cargo.toml",
                &format!("{}\n[workspace]\n", package("groups", "")),
            ),
            (
                "src/lib.rs",
                "import_guard::architecture! {\n    \
                 for({ui, api::{self, v1}}) { outgoing { deny(crate::infra::{db, http::{self, client}}); } }\n}\n\
                 pub mod infra {\n    pub mod db { pub struct Pool; }\n    \
                 pub mod http { pub struct Server; pub mod client { pub struct Client; } }\n    \
                 pub mod cache { pub struct Lru; }\n}\n\
                 pub mod ui { pub use crate::infra::db::Pool; pub use crate::infra::cache::Lru; }\n\
                 pub mod api {\n    pub use crate::infra::http::Server;\n    \
                 pub mod v1 { pub use crate::infra::http::client::Client; }\n    \
                 pub mod v2 {}\n}\n",
            ),
        ],
    );
    let (ok, stderr) = check(&dir, "");
    assert!(!ok, "{stderr}");
    const RULE: &str =
        "outgoing deny(crate::infra::db, crate::infra::http, crate::infra::http::client)";
    for reference in [
        "crate::ui -> crate::infra::db::Pool",
        "crate::api -> crate::infra::http::Server",
        "crate::api::v1 -> crate::infra::http::client::Client",
    ] {
        assert!(
            stderr.contains(&format!("{reference} violates {RULE}")),
            "{stderr}"
        );
    }
    assert!(!stderr.contains("cache::Lru violates"), "{stderr}");
    let graph = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
        .args(["import-guard", "graph", "--format", "json"])
        .current_dir(&dir)
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap();
    let doc: Value = serde_json::from_slice(&graph.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&graph.stderr)));
    let rules = doc["rules"].as_array().unwrap();
    let owners: Vec<_> = rules.iter().map(|r| r["owner"].as_str().unwrap()).collect();
    assert_eq!(
        owners,
        ["crate::ui", "crate::api", "crate::api::v1"],
        "{doc}"
    );
    for rule in rules {
        assert_eq!(
            rule["targets"],
            serde_json::json!([
                "crate::infra::db",
                "crate::infra::http",
                "crate::infra::http::client"
            ]),
            "{rule}"
        );
        assert_eq!(rule["selector"], "{ui,api::{self,v1}}", "{rule}");
        assert_eq!(
            rule["selectors"],
            serde_json::json!(["ui", "api", "api::v1"]),
            "{rule}"
        );
    }
    // One edge per expanded target, from each owner the selector selects.
    for (from, to) in [
        ("crate::ui", "crate::infra::db"),
        ("crate::ui", "crate::infra::http::client"),
        ("crate::api::v1", "crate::infra::http"),
    ] {
        assert!(edge(&doc, from, to, "deny").is_some(), "{from} {to}: {doc}");
    }
}

#[test]
fn graph_and_check_spell_direct_targets_as_written() {
    let dir = workspace(
        "direct",
        &[
            (
                "Cargo.toml",
                &format!("{}\n[workspace]\n", package("direct", "")),
            ),
            (
                "src/lib.rs",
                "pub mod infra {\n    pub struct Pool;\n    pub mod cache { pub struct Lru; }\n}\n\
                 pub mod ui {\n    \
                 import_guard::architecture! { outgoing { deny(direct(crate::infra), exact(crate::infra)); } }\n    \
                 pub use crate::infra::Pool;\n    pub use crate::infra::cache::Lru;\n}\n",
            ),
        ],
    );
    let (ok, stderr) = check(&dir, "");
    assert!(!ok, "{stderr}");
    assert!(
        stderr.contains(
            "crate::ui -> crate::infra::Pool violates outgoing deny(direct(crate::infra), \
             exact(crate::infra))"
        ),
        "{stderr}"
    );
    assert!(!stderr.contains("cache::Lru violates"), "{stderr}");
    for format in ["json", "mermaid"] {
        let graph = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
            .args(["import-guard", "graph", "--format", format])
            .current_dir(&dir)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        let text = String::from_utf8(graph.stdout).unwrap();
        assert!(
            text.contains("direct(crate::infra)") && text.contains("exact(crate::infra)"),
            "{format}: {text}\n{}",
            String::from_utf8_lossy(&graph.stderr)
        );
        if format == "json" {
            let doc: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(
                doc["rules"][0]["targets"],
                serde_json::json!(["direct(crate::infra)", "exact(crate::infra)"]),
                "{doc}"
            );
            assert!(
                edge(&doc, "crate::ui", "crate::infra", "deny").is_some(),
                "{doc}"
            );
        }
    }
}

#[test]
fn graph_and_check_show_outgoing_kinds() {
    let dir = workspace(
        "outgoing-kinds",
        &[
            (
                "Cargo.toml",
                &format!("{}\n[workspace]\n", package("outgoing-kinds", "")),
            ),
            (
                "src/lib.rs",
                "pub mod domain {\n    \
                 import_guard::architecture! { incoming(trait) { deny(crate::ui); } }\n    \
                 pub struct User;\n    impl User { pub fn new() -> Self { Self } }\n    \
                 pub trait Repository {}\n    pub fn load() {}\n}\n\
                 pub mod ui {\n    \
                 import_guard::architecture! {\n        \
                 outgoing { allow(crate::domain); }\n        \
                 outgoing(inherent, fn) { deny(crate::domain); }\n        \
                 outgoing(struct) { default(deny); }\n    }\n    \
                 pub fn run() { crate::domain::load(); }\n}\n",
            ),
        ],
    );
    let (ok, stderr) = check(&dir, "");
    assert!(!ok, "{stderr}");
    assert!(
        stderr.contains(
            "crate::ui -> crate::domain::load violates outgoing(inherent, fn) deny(crate::domain)"
        ),
        "{stderr}"
    );
    let graph = |args: &str| -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
            .args(["import-guard", "graph", "--format", "json"])
            .args(args.split_whitespace())
            .current_dir(&dir)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("{e}: {text}\n{}", String::from_utf8_lossy(&output.stderr)))
    };
    // Every label of the edges from `from` to `to`.
    let labels = |doc: &Value, from: &str, to: &str| -> Vec<String> {
        edges(doc)
            .iter()
            .filter(|e| e["from"] == from && e["to"] == to)
            .flat_map(|e| e["labels"].as_array().unwrap().clone())
            .map(|l| l.as_str().unwrap().to_owned())
            .collect()
    };
    let has = |labels: &[String], text: &str| labels.iter().any(|l| l.contains(text));

    // The rule is drawn from its owner, the user, to its target, with its kinds.
    let rules = graph("");
    let drawn = labels(&rules, "crate::ui", "crate::domain");
    assert!(has(&drawn, "outgoing(inherent, fn) deny"), "{drawn:?}");
    assert!(has(&drawn, "incoming(trait) deny"), "{drawn:?}");
    assert!(has(&drawn, "outgoing allow"), "{drawn:?}");
    let default = labels(&rules, "crate::ui", "(境界外の自クレート)");
    assert!(
        has(&default, "outgoing(struct) default(local, deny)"),
        "{default:?}"
    );
    assert_eq!(
        rules["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["operation"] == "deny" && r["owner"] == "crate::ui")
            .unwrap()["directions"],
        serde_json::json!(["outgoing(inherent)", "outgoing(fn)"]),
        "{rules}"
    );

    // --kind keeps the unclassified rules and those of the kind, on either side.
    let all = |doc: &Value| -> Vec<String> {
        edges(doc)
            .iter()
            .flat_map(|e| e["labels"].as_array().unwrap().clone())
            .map(|l| l.as_str().unwrap().to_owned())
            .collect()
    };
    let functions = all(&graph("--kind fn"));
    assert!(
        has(&functions, "outgoing(inherent, fn) deny"),
        "{functions:?}"
    );
    assert!(has(&functions, "outgoing allow"), "{functions:?}");
    assert!(!has(&functions, "incoming(trait)"), "{functions:?}");
    assert!(!has(&functions, "outgoing(struct)"), "{functions:?}");
    let traits = all(&graph("--kind trait"));
    assert!(has(&traits, "incoming(trait) deny"), "{traits:?}");
    assert!(has(&traits, "outgoing allow"), "{traits:?}");
    assert!(!has(&traits, "outgoing(inherent, fn)"), "{traits:?}");
    let structs = all(&graph("--kind struct"));
    assert!(has(&structs, "outgoing(struct) default"), "{structs:?}");
    assert!(!has(&structs, "outgoing(inherent, fn)"), "{structs:?}");

    // The effective label tells the two sides of a kind apart.
    let effective = graph("--view effective");
    let decided = labels(&effective, "crate::ui", "crate::domain");
    let [label] = &decided[..] else {
        panic!("{decided:?}");
    };
    assert_eq!(
        label,
        "混在 [out:許可 out(inherent):禁止 out(fn):禁止 out(struct):禁止 in(trait):禁止] \
         参照 1 違反 1"
    );
    let facets: Vec<_> = edges(&effective)
        .iter()
        .find(|e| e["from"] == "crate::ui" && e["to"] == "crate::domain")
        .unwrap()["details"][0]["facets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["direction"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        facets,
        [
            "outgoing",
            "incoming",
            "outgoing(trait)",
            "outgoing(inherent)",
            "outgoing(fn)",
            "outgoing(struct)",
            "incoming(trait)",
            "incoming(inherent)",
            "incoming(fn)",
            "incoming(struct)",
            // The usages the definitions of `domain` are open to, apart from the status.
            "outgoing(implement)",
            "outgoing(construct)",
            "incoming(implement)",
            "incoming(construct)",
        ]
    );
}

#[test]
fn graph_and_check_show_usages() {
    let dir = workspace(
        "usages",
        &[
            (
                "Cargo.toml",
                &format!("{}\n[workspace]\n", package("usages", "")),
            ),
            (
                "src/lib.rs",
                "pub mod domain {\n    \
                 import_guard::architecture! {\n        \
                 incoming(implement) { allow_only(crate::adapters); }\n        \
                 incoming(construct) { allow_only(crate::factory); }\n        \
                 incoming(fn) { deny(crate::factory); }\n    }\n    \
                 pub trait Repository {}\n    pub struct User { pub id: u32 }\n    \
                 pub fn load() {}\n}\n\
                 pub mod adapters {\n    pub struct Db;\n    \
                 impl crate::domain::Repository for Db {}\n}\n\
                 pub mod factory {\n    \
                 pub fn user() -> crate::domain::User { crate::domain::User { id: 1 } }\n}\n\
                 pub mod ui {\n    pub struct View;\n    \
                 impl crate::domain::Repository for View {}\n    \
                 pub fn bound<T: crate::domain::Repository>() {}\n    \
                 pub fn run(user: crate::domain::User) -> crate::domain::User {\n        \
                 crate::domain::load();\n        \
                 crate::domain::User { id: user.id }\n    }\n}\n",
            ),
        ],
    );
    let (ok, stderr) = check(&dir, "");
    assert!(!ok, "{stderr}");
    for expected in [
        "crate::ui -> crate::domain::Repository violates incoming(implement) \
         allow_only(crate::adapters)",
        "crate::ui -> crate::domain::User violates incoming(construct) \
         allow_only(crate::factory)",
    ] {
        assert!(stderr.contains(expected), "{expected} missing:\n{stderr}");
    }
    let graph = |args: &str| -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
            .args(["import-guard", "graph", "--format", "json"])
            .args(args.split_whitespace())
            .current_dir(&dir)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("{e}: {text}\n{}", String::from_utf8_lossy(&output.stderr)))
    };
    let all = |doc: &Value| -> Vec<String> {
        edges(doc)
            .iter()
            .flat_map(|e| e["labels"].as_array().unwrap().clone())
            .map(|l| l.as_str().unwrap().to_owned())
            .collect()
    };
    let has = |labels: &[String], text: &str| labels.iter().any(|l| l.contains(text));

    // --kind takes a usage and keeps the rules of that usage.
    let rules = all(&graph("--kind implement"));
    assert!(has(&rules, "incoming(implement) allow_only"), "{rules:?}");
    assert!(!has(&rules, "incoming(construct)"), "{rules:?}");
    assert!(!has(&rules, "incoming(fn)"), "{rules:?}");
    let rules = all(&graph("--kind construct,fn"));
    assert!(has(&rules, "incoming(construct) allow_only"), "{rules:?}");
    assert!(has(&rules, "incoming(fn) deny"), "{rules:?}");
    assert!(!has(&rules, "incoming(implement)"), "{rules:?}");

    // dependencies keeps the references with that usage alone, and JSON names it.
    let samples = |doc: &Value, from: &str| -> Vec<(String, Value)> {
        edges(doc)
            .iter()
            .filter(|e| e["from"] == from && e["to"] == "crate::domain")
            .flat_map(|e| e["details"].as_array().unwrap().clone())
            .flat_map(|d| d["samples"].as_array().unwrap().clone())
            .map(|s| (s["item"].as_str().unwrap().to_owned(), s["usage"].clone()))
            .collect()
    };
    let implement = graph("--view dependencies --kind implement");
    assert_eq!(
        samples(&implement, "crate::ui"),
        [("crate::domain::Repository".to_owned(), "implement".into())]
    );
    assert_eq!(
        samples(&implement, "crate::adapters"),
        [("crate::domain::Repository".to_owned(), "implement".into())]
    );
    assert!(samples(&implement, "crate::factory").is_empty());
    let construct = graph("--view dependencies --kind construct");
    assert_eq!(
        samples(&construct, "crate::ui"),
        [("crate::domain::User".to_owned(), "construct".into())]
    );
    assert_eq!(
        samples(&construct, "crate::factory"),
        [("crate::domain::User".to_owned(), "construct".into())]
    );
    // Without --kind every reference is there, most with no usage.
    let every = samples(&graph("--view dependencies"), "crate::ui");
    assert_eq!(every.len(), 6, "{every:?}");
    assert_eq!(
        every.iter().filter(|s| s.1.is_null()).count(),
        4,
        "{every:?}"
    );
    // A usage and a kind together keep the references of either.
    let either = samples(
        &graph("--view dependencies --kind implement,fn"),
        "crate::ui",
    );
    assert_eq!(
        either,
        [
            ("crate::domain::Repository".to_owned(), "implement".into()),
            ("crate::domain::load".to_owned(), Value::Null),
        ]
    );
    // The checks of a reference list the usage directions last.
    let checks: Vec<_> = edges(&implement)
        .iter()
        .find(|e| e["from"] == "crate::ui")
        .unwrap()["details"][0]["samples"][0]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["direction"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        checks,
        [
            "outgoing",
            "incoming",
            "outgoing(trait)",
            "incoming(trait)",
            "outgoing(implement)",
            "incoming(implement)"
        ]
    );

    // effective reports the usages beside the status, which leaves them out.
    let effective = graph("--view effective");
    let labels: Vec<String> = edges(&effective)
        .iter()
        .filter(|e| e["from"] == "crate::ui" && e["to"] == "crate::domain")
        .flat_map(|e| e["labels"].as_array().unwrap().clone())
        .map(|l| l.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        labels,
        ["制約なし [in(implement):禁止 in(construct):禁止] 参照 6 違反 2"]
    );
    let factory: Vec<String> = edges(&effective)
        .iter()
        .filter(|e| e["from"] == "crate::factory" && e["to"] == "crate::domain")
        .flat_map(|e| e["labels"].as_array().unwrap().clone())
        .map(|l| l.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        factory,
        ["混在 [in(fn):禁止 in(implement):禁止 in(construct):許可] 参照 2"]
    );
    // --kind implement evaluates the traits of the target alone.
    let traits = graph("--view effective --kind implement");
    let facets: Vec<_> = edges(&traits)
        .iter()
        .find(|e| e["from"] == "crate::ui" && e["to"] == "crate::domain")
        .unwrap()["details"][0]["facets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["direction"].as_str().unwrap().to_owned(),
                f["status"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let facet = |direction: &str, status: &str| (direction.to_owned(), status.to_owned());
    assert_eq!(
        facets,
        [
            facet("outgoing", "unconstrained"),
            facet("incoming", "unconstrained"),
            facet("outgoing(trait)", "unconstrained"),
            facet("incoming(trait)", "unconstrained"),
            facet("outgoing(implement)", "unconstrained"),
            facet("incoming(implement)", "denied"),
        ]
    );
}

#[test]
fn graph_and_check_show_item_ranges() {
    let dir = workspace(
        "item-ranges",
        &[
            (
                "Cargo.toml",
                &format!("{}\n[workspace]\n", package("item-ranges", "")),
            ),
            (
                "src/lib.rs",
                "pub mod domain {\n    \
                 import_guard::architecture! {\n        \
                 incoming(item = self::User::{new, delete}) {\n            \
                 allow_only(crate::factory, reason = \"made in one place\");\n        }\n        \
                 incoming(fn) { deny(crate::ui); }\n    }\n    \
                 pub struct User;\n    \
                 impl User {\n        pub fn new() -> Self { User }\n        \
                 pub fn delete(&self) {}\n        pub fn name(&self) {}\n    }\n    \
                 pub fn load() {}\n}\n\
                 pub mod factory {\n    \
                 pub fn user() -> crate::domain::User { crate::domain::User::new() }\n}\n\
                 pub mod ui {\n    \
                 pub fn run() {\n        let user = crate::domain::User::new();\n        \
                 user.name();\n        crate::domain::load();\n    }\n}\n",
            ),
        ],
    );
    let (ok, stderr) = check(&dir, "");
    assert!(!ok, "{stderr}");
    let expected = "crate::ui -> crate::domain::User::new violates \
                    incoming(item = crate::domain::User::delete, crate::domain::User::new) \
                    allow_only(crate::factory)";
    assert!(stderr.contains(expected), "{stderr}");
    assert!(stderr.contains("reason: made in one place"), "{stderr}");
    assert_eq!(stderr.matches(" violates ").count(), 2, "{stderr}");

    let graph = |args: &str| -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
            .args(["import-guard", "graph", "--format", "json"])
            .args(args.split_whitespace())
            .current_dir(&dir)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("{e}: {text}\n{}", String::from_utf8_lossy(&output.stderr)))
    };
    let labels = |doc: &Value, from: &str| -> Vec<String> {
        edges(doc)
            .iter()
            .filter(|e| e["from"] == from && e["to"] == "crate::domain")
            .flat_map(|e| e["labels"].as_array().unwrap().clone())
            .map(|l| l.as_str().unwrap().to_owned())
            .collect()
    };

    // rules draws the allowed user to the declaring module, labelled with the range.
    let rules = graph("");
    assert_eq!(
        labels(&rules, "crate::factory"),
        ["incoming(item = crate::domain::User::delete, crate::domain::User::new) allow_only"]
    );
    assert_eq!(labels(&rules, "crate::ui"), ["incoming(fn) deny"]);
    // A range has no kind: --kind leaves its rules out.
    let rules = graph("--kind fn");
    assert_eq!(labels(&rules, "crate::factory"), [] as [&str; 0]);
    assert_eq!(labels(&rules, "crate::ui"), ["incoming(fn) deny"]);

    // The check of a reference names its range after the checks of its kind.
    let dependencies = graph("--view dependencies");
    let checks: Vec<_> = edges(&dependencies)
        .iter()
        .find(|e| e["from"] == "crate::ui")
        .unwrap()["details"][0]["samples"][0]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["direction"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        checks,
        [
            "outgoing",
            "incoming",
            "outgoing(inherent)",
            "incoming(inherent)",
            "incoming(item = crate::domain::User::delete, crate::domain::User::new)"
        ]
    );

    // effective sums the ranges up in one facet, part of the status.
    let effective = graph("--view effective");
    assert_eq!(
        labels(&effective, "crate::ui"),
        ["混在 [in(fn):禁止 in(item):禁止] 参照 3 違反 2"]
    );
    assert_eq!(
        labels(&effective, "crate::factory"),
        ["一部明示許可 [in(item):許可] 参照 2"]
    );
    let facets: Vec<_> = edges(&effective)
        .iter()
        .find(|e| e["from"] == "crate::ui" && e["to"] == "crate::domain")
        .unwrap()["details"][0]["facets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["direction"].as_str().unwrap().to_owned(),
                f["status"].as_str().unwrap().to_owned(),
            )
        })
        .filter(|(_, status)| status != "unconstrained")
        .collect();
    assert_eq!(
        facets,
        [
            ("incoming(fn)".to_owned(), "denied".to_owned()),
            ("incoming(item)".to_owned(), "denied".to_owned())
        ]
    );
}

#[test]
fn graph_and_check_show_expects() {
    let dir = workspace(
        "expects",
        &[
            (
                "Cargo.toml",
                &format!("{}\n[workspace]\n", package("expects", "")),
            ),
            (
                "src/lib.rs",
                "pub mod legacy {\n    pub struct Session;\n    pub mod old {\n        \
                 pub struct Old;\n    }\n}\n\
                 pub mod ui {\n    \
                 import_guard::architecture! {\n        outgoing {\n            \
                 deny(crate::legacy);\n            \
                 expect(crate::legacy::Session, reason = \"until issue 123\");\n            \
                 expect(crate::legacy::old, reason = \"already migrated\");\n        }\n    }\n    \
                 pub fn run(_: crate::legacy::Session) {}\n}\n",
            ),
        ],
    );
    // An unfulfilled expect is a warning, and an error with --strict.
    let warning = "warning[import_guard::unfulfilled_expect]: expect(crate::legacy::old) in \
                   crate::ui: no reference needs this exception\n  --> src/lib.rs:12:13\n";
    let (ok, stderr) = check(&dir, "");
    assert!(ok && stderr.contains(warning), "{stderr}");
    assert!(stderr.contains("reason: already migrated"), "{stderr}");
    assert!(!stderr.contains("crate::legacy::Session"), "{stderr}");
    assert!(!stderr.contains(" violates "), "{stderr}");
    let (ok, stderr) = check(&dir, "--strict");
    assert!(!ok, "{stderr}");
    assert!(
        stderr.contains(&warning.replacen("warning[", "error[", 1)),
        "{stderr}"
    );

    let graph = |args: &str| -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
            .args(["import-guard", "graph"])
            .args(args.split_whitespace())
            .current_dir(&dir)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        assert!(output.status.success(), "{args}");
        String::from_utf8(output.stdout).unwrap()
    };
    let json = |args: &str| -> Value {
        serde_json::from_str(&graph(&format!("--format json {args}"))).unwrap()
    };
    // rules draws an expect with the line of an allow, labelled expect, and marks the
    // one no reference needs.
    let rules = json("");
    let look = |doc: &Value, to: &str| -> Vec<(String, String)> {
        edges(doc)
            .iter()
            .filter(|e| e["from"] == "crate::ui" && e["to"] == to)
            .flat_map(|e| {
                let style = e["style"].as_str().unwrap().to_owned();
                (e["labels"].as_array().unwrap().iter())
                    .map(move |l| (style.clone(), l.as_str().unwrap().to_owned()))
            })
            .collect()
    };
    let allow = |label: &str| ("allow".to_owned(), label.to_owned());
    assert_eq!(
        look(&rules, "crate::legacy::Session"),
        [allow("outgoing expect")]
    );
    assert_eq!(
        look(&rules, "crate::legacy::old"),
        [allow("outgoing expect (未充足)")]
    );
    assert_eq!(
        look(&rules, "crate::legacy"),
        [("deny".to_owned(), "outgoing deny".to_owned())]
    );
    let text = graph("");
    assert!(text.contains("outgoing expect (未充足)"), "{text}");
    assert!(!text.contains("(未使用)"), "{text}");
    // Each rule of the JSON says how many checks needed it.
    let excused: Vec<_> = rules["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["operation"].as_str().unwrap(),
                r["excused"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(excused, [("deny", 0), ("expect", 1), ("expect", 0)]);
    // --deny-only leaves an expect out like an allow.
    let deny_only = json("--deny-only");
    assert_eq!(look(&deny_only, "crate::legacy::Session"), []);
    assert_eq!(look(&deny_only, "crate::legacy::old"), []);
    assert_eq!(look(&deny_only, "crate::legacy").len(), 1);
    // The reference the expect excuses is no violation in the other views.
    let dependencies = json("--view dependencies");
    let details = &edges(&dependencies)[0]["details"][0];
    assert_eq!(
        (&details["references"], &details["violations"]),
        (&1.into(), &0.into())
    );
    let effective = graph("--view effective");
    assert!(effective.contains("crate::ui"), "{effective}");
}

#[test]
fn graph_and_check_show_acyclic_depth() {
    let dir = workspace(
        "layers",
        &[
            (
                "Cargo.toml",
                &format!("{}\n[workspace]\n", package("layers", "")),
            ),
            (
                "src/lib.rs",
                "import_guard::architecture! {\n    acyclic(depth = 1);\n    acyclic();\n}\n\
                 pub mod a;\npub mod b;\n",
            ),
            ("src/a/mod.rs", "pub mod one;\npub mod two;\n"),
            (
                "src/a/one.rs",
                "pub struct One;\n\npub fn f(_: crate::b::one::One) {}\n",
            ),
            ("src/a/two.rs", "pub struct Two;\n"),
            ("src/b/mod.rs", "pub mod one;\npub mod two;\n"),
            ("src/b/one.rs", "pub struct One;\n"),
            (
                "src/b/two.rs",
                "pub struct Unused;\n\n\n\npub fn f(_: crate::a::two::Two) {}\n",
            ),
        ],
    );
    // The layers are a cycle, the modules are not. Without JSON diagnostics the text
    // is that of the library.
    let (ok, stderr) = check(&dir, "");
    assert!(!ok, "{stderr}");
    assert!(
        stderr.contains(
            "crate::a -> crate::b -> crate::a violates acyclic(depth = 1) at src/lib.rs:2\n  \
             src/a/one.rs:3: crate::a::one -> crate::b::one\n  \
             src/b/two.rs:5: crate::b::two -> crate::a::two\n"
        ) || stderr.contains(
            "error[import_guard::acyclic]: crate::a -> crate::b -> crate::a violates \
             acyclic(depth = 1)\n"
        ),
        "{stderr}"
    );
    for step in [
        "src/a/one.rs:3:13: crate::a::one -> crate::b::one",
        "src/b/two.rs:5:13: crate::b::two -> crate::a::two",
    ] {
        assert!(stderr.contains(step), "{step} missing:\n{stderr}");
    }
    assert!(!stderr.contains("violates acyclic()"), "{stderr}");

    let graph = |args: &str| -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
            .args(["import-guard", "graph"])
            .args(args.split_whitespace())
            .current_dir(&dir)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        assert!(output.status.success(), "{args}");
        String::from_utf8(output.stdout).unwrap()
    };
    let json = |args: &str| -> Value {
        serde_json::from_str(&graph(&format!("--format json {args}"))).unwrap()
    };
    // rules notes each acyclic rule on its owner, as declared.
    let rules = json("");
    let root = (rules["nodes"].as_array().unwrap().iter())
        .find(|n| n["id"] == "crate")
        .expect("the owner");
    assert_eq!(
        root["notes"],
        serde_json::json!(["acyclic(depth = 1)", "acyclic()"])
    );
    assert!(graph("").contains("crate<br/>acyclic(depth = 1)<br/>acyclic()"));
    let depths: Vec<_> = (rules["rules"].as_array().unwrap().iter())
        .map(|r| (r["operation"].as_str().unwrap(), r["depth"].clone()))
        .collect();
    assert_eq!(
        depths,
        [("acyclic", serde_json::json!(1)), ("acyclic", Value::Null)]
    );
    // dependencies marks the references that make the steps, between their own modules.
    let dependencies = json("--view dependencies");
    for (from, to) in [
        ("crate::a::one", "crate::b::one"),
        ("crate::b::two", "crate::a::two"),
    ] {
        let step = edge(&dependencies, from, to, "violation").expect("a step");
        assert_eq!(
            step["labels"],
            serde_json::json!(["参照 1 / acyclic(depth = 1) 違反 (crate)"]),
            "{step}"
        );
        let path = &step["details"][0]["paths"][0];
        assert_eq!(
            path["path"],
            serde_json::json!(["crate::a", "crate::b", "crate::a"])
        );
        assert_eq!(
            path["steps"],
            serde_json::json!([
                {"from": "crate::a::one", "to": "crate::b::one"},
                {"from": "crate::b::two", "to": "crate::a::two"},
            ])
        );
    }
    assert_eq!(edges(&dependencies).len(), 2, "{dependencies}");
    // Collapsed to the layers, the steps join the vertices of the report.
    let collapsed = json("--view dependencies --depth 1");
    assert!(edge(&collapsed, "crate::a", "crate::b", "violation").is_some());
    assert!(edge(&collapsed, "crate::b", "crate::a", "violation").is_some());
    // effective shows the steps and the notes too.
    let effective = json("--view effective --violations");
    assert!(edge(&effective, "crate::a::one", "crate::b::one", "violation").is_some());
}

#[test]
fn graph_and_check_show_deep() {
    let dir = workspace(
        "deep",
        &[
            (
                "Cargo.toml",
                &format!("{}\n[workspace]\n", package("deep", "")),
            ),
            (
                "src/lib.rs",
                "pub mod domain {\n    \
                 import_guard::architecture! {\n        \
                 incoming(deep) {\n            \
                 allow_only(crate::service, reason = \"import from crate::domain\");\n        }\n        \
                 incoming(fn) { deny(crate::ui); }\n    }\n    \
                 pub mod internal {\n        pub struct User;\n        pub fn load() {}\n    }\n    \
                 pub use internal::User;\n}\n\
                 pub mod service {\n    use crate::domain::internal::User;\n}\n\
                 pub mod ui {\n    \
                 use crate::domain::User;\n    \
                 pub fn run() {\n        let _: Option<crate::domain::internal::User> = None;\n        \
                 let _: Option<User> = None;\n    }\n}\n",
            ),
        ],
    );
    let (ok, stderr) = check(&dir, "");
    assert!(!ok, "{stderr}");
    let expected = "crate::ui -> crate::domain::internal::User violates incoming(deep) \
                    allow_only(crate::service)";
    assert!(stderr.contains(expected), "{stderr}");
    assert!(
        stderr.contains("reason: import from crate::domain"),
        "{stderr}"
    );
    assert_eq!(stderr.matches(" violates ").count(), 1, "{stderr}");

    let graph = |args: &str| -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
            .args(["import-guard", "graph", "--format", "json"])
            .args(args.split_whitespace())
            .current_dir(&dir)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("{e}: {text}\n{}", String::from_utf8_lossy(&output.stderr)))
    };
    let labels = |doc: &Value, from: &str, to: &str| -> Vec<String> {
        edges(doc)
            .iter()
            .filter(|e| e["from"] == from && e["to"] == to)
            .flat_map(|e| e["labels"].as_array().unwrap().clone())
            .map(|l| l.as_str().unwrap().to_owned())
            .collect()
    };
    const NONE: [&str; 0] = [];

    // rules labels the rule with deep; --kind deep keeps it and drops other scopes.
    let rules = graph("");
    assert_eq!(
        labels(&rules, "crate::service", "crate::domain"),
        ["incoming(deep) allow_only"]
    );
    assert_eq!(
        labels(&rules, "crate::ui", "crate::domain"),
        ["incoming(fn) deny (未使用)"]
    );
    let rules = graph("--kind deep");
    assert_eq!(
        labels(&rules, "crate::service", "crate::domain"),
        ["incoming(deep) allow_only"]
    );
    assert_eq!(labels(&rules, "crate::ui", "crate::domain"), NONE);
    let rules = graph("--kind fn");
    assert_eq!(labels(&rules, "crate::service", "crate::domain"), NONE);
    let rules = graph("--kind deep,fn");
    assert_eq!(
        labels(&rules, "crate::ui", "crate::domain"),
        ["incoming(fn) deny (未使用)"]
    );
    assert_eq!(
        labels(&rules, "crate::service", "crate::domain"),
        ["incoming(deep) allow_only"]
    );

    // dependencies --kind deep keeps the references an incoming(deep) checked, not the
    // ones written through the owner.
    let samples = |doc: &Value| -> Vec<Value> {
        edges(doc)
            .iter()
            .flat_map(|e| e["details"].as_array().unwrap().clone())
            .flat_map(|d| d["samples"].as_array().cloned().unwrap_or_default())
            .collect()
    };
    let all = samples(&graph("--view dependencies"));
    let deep = samples(&graph("--view dependencies --kind deep"));
    assert!(all.len() > deep.len(), "{all:?}");
    let seen: Vec<_> = (deep.iter())
        .map(|s| {
            let checks = s["checks"].as_array().unwrap();
            let last = checks.last().unwrap();
            assert_eq!(last["direction"], "incoming(deep)", "{s}");
            assert_eq!(
                s["named"],
                serde_json::json!(["crate", "crate::domain", "crate::domain::internal"])
            );
            (
                s["source"].as_str().unwrap().to_owned(),
                last["verdict"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("crate::service".to_owned(), "allowed".to_owned()),
            ("crate::ui".to_owned(), "denied".to_owned()),
        ]
    );
    // Every reference carries the modules it names, empty for an imported name.
    assert!(all.iter().all(|s| s["named"].is_array()), "{all:?}");
    assert!(
        all.iter()
            .any(|s| s["named"] == serde_json::json!(["crate", "crate::domain"])),
        "{all:?}"
    );
    assert!(all.iter().any(|s| s["named"] == serde_json::json!([])));
    let violations = samples(&graph("--view dependencies --kind deep --violations"));
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0]["source"], "crate::ui");

    // effective shows the facet on the pairs below the owner, beside the status.
    let effective = graph("--view effective");
    assert_eq!(
        labels(&effective, "crate::ui", "crate::domain::internal"),
        ["混在 [in(fn):禁止 in(deep):禁止] 参照 3 違反 1"]
    );
    // No part of the status: the pair stays unconstrained.
    assert_eq!(
        labels(&effective, "crate::service", "crate::domain::internal"),
        ["制約なし [in(deep):許可] 参照 1"]
    );
    // The owner itself is not below an owner.
    assert_eq!(labels(&effective, "crate::ui", "crate::domain"), NONE);
    let facets: Vec<_> = edges(&effective)
        .iter()
        .find(|e| e["from"] == "crate::service" && e["to"] == "crate::domain::internal")
        .unwrap()["details"][0]["facets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["direction"].as_str().unwrap().to_owned(),
                f["status"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        facets.last().unwrap(),
        &("incoming(deep)".to_owned(), "allowed".to_owned())
    );
    // --kind deep alone names no kind of definition: the pairs are judged as without it.
    assert_eq!(
        labels(
            &graph("--view effective --kind deep"),
            "crate::service",
            "crate::domain::internal"
        ),
        ["制約なし [in(deep):許可] 参照 1"]
    );
}

const EXPLAIN_LIB: &str = r#"mod widgets;
mod stores {
    pub struct Store;
    pub fn load() {}
}
mod domain {
    import_guard::architecture! { incoming(deep) { deny(crate::widgets); } }
    pub use internal::User;
    pub mod internal { pub struct User; }
}
mod app {
    import_guard::architecture! {
        outgoing { deny(crate::legacy); forbid(crate::secret, reason = "keys stay out of the app"); }
    }
    pub mod bridge {
        import_guard::architecture! {
            outgoing { allow(crate::legacy); default(local, allow); }
        }
    }
    pub mod vault {
        import_guard::architecture! { outgoing { forbid(crate::legacy::old); } }
    }
}
mod legacy { pub fn old() {} }
mod secret { pub struct Key; }
mod free { pub fn f() {} }
mod pending {
    import_guard::architecture! {
        outgoing {
            deny(crate::legacy);
            expect(crate::legacy::old, reason = "until the migration");
            allow(crate::free);
            expect(crate::free::f);
        }
    }
}
mod entities {
    import_guard::architecture! { outgoing { deny_transitive(crate::secret, reason = "entities stay pure"); } }
}
mod r#type { pub fn make() {} }
mod grouped {
    import_guard::architecture! {
        outgoing {
            deny(crate::stores, crate::stores::Store);
            allow(crate::stores::load, exact(crate::stores::Future));
            deny(direct(crate::legacy));
            allow(exact(crate::legacy::Future));
            forbid(crate::secret, crate::secret::Key);
        }
    }
}
mod shapes {
    pub struct Shape;
    impl Shape { pub fn new() -> Self { Self } }
    pub fn नमस्ते() {}
}
"#;

const EXPLAIN_WIDGETS: &str = r#"import_guard::architecture! {
    outgoing {
        allow_only(crate::stores, crate::domain);
        deny(crate::stores::Store, reason = "状態の変更は Request を経由する");
    }
}
pub mod editor;
"#;

fn explain_fixture() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("explain-fixture");
        std::fs::create_dir_all(dir.join("src/widgets")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/lib.rs"), EXPLAIN_LIB).unwrap();
        std::fs::write(dir.join("src/widgets/mod.rs"), EXPLAIN_WIDGETS).unwrap();
        std::fs::write(dir.join("src/widgets/editor.rs"), "").unwrap();
        dir
    })
}

/// Run `cargo import-guard explain` in `dir`: the exit code, stdout and stderr.
fn explain_in(dir: &std::path::Path, args: &str) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
        .args(["import-guard", "explain"])
        .args(args.split_whitespace())
        .current_dir(dir)
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// The text `explain` prints for a query on the fixture; the query must succeed.
fn explain(args: &str) -> String {
    let (code, stdout, stderr) = explain_in(explain_fixture(), args);
    assert_eq!(code, Some(0), "{args}: {stderr}");
    stdout
}

/// The lines of one check, from its `direction: verdict` heading to the next blank line.
fn section<'a>(text: &'a str, heading: &str) -> Vec<&'a str> {
    let found: Vec<_> = text
        .split("\n\n")
        .filter(|s| s.starts_with(heading))
        .collect();
    let [section] = found[..] else {
        panic!("{heading}: {} sections in\n{text}", found.len());
    };
    section.lines().collect()
}

/// The lines of one layer of a check: those under the module's line, up to the next
/// module's.
fn layer<'a>(section: &[&'a str], owner: &str) -> Vec<&'a str> {
    let start = (section.iter())
        .position(|l| *l == format!("  {owner}"))
        .unwrap_or_else(|| panic!("no layer {owner} in {section:#?}"));
    (section[start + 1..].iter())
        .take_while(|l| l.starts_with("    "))
        .map(|l| l.trim())
        .collect()
}

/// Columns are padded, so compare a rule line by its words.
fn words(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn explain_shows_the_rule_that_denies_with_its_place_and_reason() {
    let text = explain("--from crate::widgets::editor --to crate::stores::Store");
    assert_eq!(
        text,
        "\
Decision: DENY

Source: crate::widgets::editor
Target: crate::stores::Store (struct, defined in crate::stores)

outgoing: DENY
  crate::widgets::editor
    no rules
  crate::widgets
    allow_only(crate::stores, crate::domain)   matched, overridden by deny(crate::stores::Store)   src/widgets/mod.rs:3
    deny(crate::stores::Store)                 matched, more specific                              src/widgets/mod.rs:4
    => denied by deny(crate::stores::Store) at src/widgets/mod.rs:4
       reason: 状態の変更は Request を経由する

incoming: unconstrained
  crate::stores
    no rules

outgoing(struct): unconstrained
  crate::widgets::editor
    no rules
  crate::widgets
    no rules

incoming(struct): unconstrained
  crate::stores
    no rules
"
    );
    // The articles on `explain` show exactly this output.
    for article in ["docs/cli-explain.md", "docs/ja/cli-explain.md"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(article);
        let shown = format!("```text\n{text}```");
        assert!(
            std::fs::read_to_string(path).unwrap().contains(&shown),
            "{article} lacks:\n{shown}"
        );
    }
    // A function of the same module is allowed by the allow_only the deny left alone.
    let text = explain("--from crate::widgets::editor --to crate::stores::load");
    assert!(text.starts_with("Decision: ALLOW\n"), "{text}");
    let outgoing = section(&text, "outgoing: ALLOW");
    assert_eq!(
        layer(&outgoing, "crate::widgets")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "allow_only(crate::stores, crate::domain) matched, decides src/widgets/mod.rs:3",
            "=> allowed by allow_only(crate::stores, crate::domain) at src/widgets/mod.rs:3",
        ]
    );
    assert!(
        text.contains("Target: crate::stores::load (fn, defined in crate::stores)"),
        "{text}"
    );
}

#[test]
fn explain_stops_at_the_child_layer_that_decides() {
    // The parent denies crate::legacy; the child's allow decides first.
    let text = explain("--from crate::app::bridge --to crate::legacy::old");
    assert!(text.starts_with("Decision: ALLOW\n"), "{text}");
    let outgoing = section(&text, "outgoing: ALLOW");
    assert_eq!(
        layer(&outgoing, "crate::app::bridge")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "allow(crate::legacy) matched, decides src/lib.rs:17",
            "=> allowed by allow(crate::legacy) at src/lib.rs:17",
        ]
    );
    // The parent's deny is never asked: above the decision only forbid is.
    assert_eq!(
        layer(&outgoing, "crate::app"),
        [
            "decided below: only forbid is checked here",
            "no matching forbid"
        ]
    );
    // Without the child, the parent's deny decides.
    let text = explain("--from crate::app --to crate::legacy::old");
    assert!(text.starts_with("Decision: DENY\n"), "{text}");
    assert!(
        text.contains("=> denied by deny(crate::legacy) at src/lib.rs:13"),
        "{text}"
    );
}

#[test]
fn explain_shows_the_layer_of_a_forbid_that_beats_an_allow() {
    // The child allows local paths by default; the forbid of its parent wins.
    let text = explain("--from crate::app::bridge --to crate::secret::Key");
    assert!(text.starts_with("Decision: DENY\n"), "{text}");
    let outgoing = section(&text, "outgoing: DENY");
    assert_eq!(
        layer(&outgoing, "crate::app::bridge")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "default(local, allow) no explicit rule decides, default used src/lib.rs:17",
            "=> allowed by the default of default(local, allow) at src/lib.rs:17, but \
             forbid(crate::secret) of crate::app denies",
        ]
    );
    assert_eq!(
        layer(&outgoing, "crate::app")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "decided below: only forbid is checked here",
            "forbid(crate::secret) matched, forbid cannot be overridden src/lib.rs:13",
            "=> denied by forbid(crate::secret) at src/lib.rs:13",
            "reason: keys stay out of the app",
        ]
    );
    // A child's forbid beats the explicit allow... of nobody: the parent's deny is not
    // even asked, and the forbid is the rule shown.
    let text = explain("--from crate::app::vault --to crate::legacy::old");
    let outgoing = section(&text, "outgoing: DENY");
    assert_eq!(
        layer(&outgoing, "crate::app::vault")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "forbid(crate::legacy::old) matched, forbid cannot be overridden src/lib.rs:21",
            "=> denied by forbid(crate::legacy::old) at src/lib.rs:21",
        ]
    );
    // The parent's deny matched as well, and gave way to the forbid below it.
    assert_eq!(
        layer(&outgoing, "crate::app")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "deny(crate::legacy) matched, overridden by forbid(crate::legacy::old) of \
             crate::app::vault src/lib.rs:13",
            "=> denied by deny(crate::legacy) at src/lib.rs:13, but forbid(crate::legacy::old) \
             of crate::app::vault denies",
        ]
    );
}

#[test]
fn explain_says_when_a_default_decides() {
    let text = explain("--from crate::widgets --to crate::free::f");
    assert!(text.starts_with("Decision: DENY\n"), "{text}");
    let outgoing = section(&text, "outgoing: DENY");
    assert_eq!(
        layer(&outgoing, "crate::widgets")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "allow_only(crate::stores, crate::domain) no explicit rule decides, default used \
             src/widgets/mod.rs:3",
            "=> denied by the default of allow_only(crate::stores, crate::domain) at \
             src/widgets/mod.rs:3",
        ]
    );
}

#[test]
fn explain_reports_pairs_without_rules_as_unconstrained() {
    let text = explain("--from crate::free --to crate::legacy::old");
    assert_eq!(
        text,
        "\
Decision: UNCONSTRAINED

Source: crate::free
Target: crate::legacy::old (fn, defined in crate::legacy)

outgoing: unconstrained
  crate::free
    no rules

incoming: unconstrained
  crate::legacy
    no rules

outgoing(fn): unconstrained
  crate::free
    no rules

incoming(fn): unconstrained
  crate::legacy
    no rules
"
    );
    // A reference to a module itself has no kind, and one inside a module no checks.
    let text = explain("--from crate::free --to crate::legacy");
    assert!(text.contains("Target: crate::legacy (module)"), "{text}");
    assert!(!text.contains("(fn)"), "{text}");
    let text = explain("--from crate::stores --to crate::stores::Store");
    assert_eq!(
        text,
        "\
Decision: UNCONSTRAINED

Source: crate::stores
Target: crate::stores::Store (struct, defined in crate::stores)

References inside one module are not checked.
"
    );
}

#[test]
fn explain_checks_an_external_path_by_outgoing_alone() {
    let text = explain("--from crate::widgets::editor --to ::std::fs::read");
    assert_eq!(
        text,
        "\
Decision: UNCONSTRAINED

Source: crate::widgets::editor
Target: ::std::fs::read (external path)

outgoing: unconstrained
  crate::widgets::editor
    no rules
  crate::widgets
    no matching rule
  crate
    no rules
"
    );
    // Nothing more can be assumed about it.
    let (code, stdout, stderr) = explain_in(
        explain_fixture(),
        "--from crate::widgets --to ::std::fs::read --as deep",
    );
    assert_eq!((code, stdout.as_str()), (Some(2), ""), "{stderr}");
    assert!(
        stderr.contains("nothing can be assumed about the external path ::std::fs::read"),
        "{stderr}"
    );
}

#[test]
fn explain_checks_incoming_deep_only_when_asked_to_assume_it() {
    let query = "--from crate::widgets --to crate::domain::internal::User";
    let text = explain(&format!("{query} --as deep"));
    assert!(text.starts_with("Decision: DENY\n"), "{text}");
    assert!(
        text.contains("Assumed: deep (written through crate::domain::internal)"),
        "{text}"
    );
    let deep = section(&text, "incoming(deep): DENY");
    assert_eq!(
        layer(&deep, "crate::domain")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "deny(crate::widgets) matched, decides src/lib.rs:7",
            "=> denied by deny(crate::widgets) at src/lib.rs:7",
        ]
    );
    let text = explain(query);
    assert!(text.starts_with("Decision: ALLOW\n"), "{text}");
    assert!(!text.contains("deep"), "{text}");
    // Written through crate::domain itself, the reference is not deep for it.
    let text = explain("--from crate::widgets --to crate::domain::User --as deep");
    assert!(
        text.contains("Note: no definition found for crate::domain::User"),
        "{text}"
    );
    assert!(!text.contains("incoming(deep)"), "{text}");
    // A usage is assumed the same way.
    let text = explain("--from crate::widgets --to crate::stores::Store --as construct,deep");
    assert!(
        text.contains("Assumed: construct, deep (written through crate::stores)"),
        "{text}"
    );
    assert!(
        text.contains("\noutgoing(construct): unconstrained\n"),
        "{text}"
    );
    assert!(
        text.contains("\nincoming(construct): unconstrained\n"),
        "{text}"
    );
}

#[test]
fn explain_rejects_an_unknown_source_and_guesses_an_unknown_target() {
    let fixture = explain_fixture();
    let (code, stdout, stderr) =
        explain_in(fixture, "--from crate::widgets::edit --to crate::stores");
    assert_eq!((code, stdout.as_str()), (Some(2), ""), "{stderr}");
    assert!(
        stderr.contains(
            "error: no module crate::widgets::edit in the crate; the modules of crate::widgets \
             are crate::widgets::editor"
        ),
        "{stderr}"
    );
    let (code, _, stderr) = explain_in(fixture, "--from crate::other::editor --to crate::stores");
    assert_eq!(code, Some(2), "{stderr}");
    assert!(
        stderr.contains(
            "no module crate::other::editor in the crate; did you mean crate::widgets::editor?"
        ),
        "{stderr}"
    );
    // A local path that names nothing is judged as a definition of the innermost module
    // around it, without a kind.
    let text = explain("--from crate::widgets::editor --to crate::stores::Missing::new");
    assert!(text.starts_with("Decision: ALLOW\n"), "{text}");
    assert!(
        text.contains("Target: crate::stores::Missing::new (defined in crate::stores)"),
        "{text}"
    );
    assert!(
        text.contains(
            "Note: no definition found for crate::stores::Missing::new; judged by the path alone"
        ),
        "{text}"
    );
    assert!(
        !text.contains("(struct)") && !text.contains("(fn)"),
        "{text}"
    );
    // Paths are read like rule targets: raw identifiers, self and super.
    let text = explain("--from crate::r#type --to self::make");
    assert!(
        text.contains(
            "Source: crate::type\nTarget: crate::type::make (fn, defined in crate::type)"
        ),
        "{text}"
    );
    assert!(
        text.contains("References inside one module are not checked."),
        "{text}"
    );
    let text = explain("--from crate::widgets::editor --to super::super::stores::Store");
    assert!(text.starts_with("Decision: DENY\n"), "{text}");
}

#[test]
fn explain_says_whether_an_expect_is_needed() {
    // Without the expect the deny of the same layer decides.
    let text = explain("--from crate::pending --to crate::legacy::old");
    assert!(text.starts_with("Decision: ALLOW\n"), "{text}");
    let outgoing = section(&text, "outgoing: ALLOW");
    assert_eq!(
        layer(&outgoing, "crate::pending")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "expect(crate::legacy::old) matched, more specific src/lib.rs:31",
            "deny(crate::legacy) matched, lifted by expect(crate::legacy::old) src/lib.rs:30",
            "=> allowed by expect(crate::legacy::old) at src/lib.rs:31",
            "reason: until the migration",
        ]
    );
    assert_eq!(
        outgoing.last().copied(),
        Some(
            "  expect: expect(crate::legacy::old) at src/lib.rs:31 is needed here (fulfilled): \
             without expect this check is DENY, by deny(crate::legacy) at src/lib.rs:30"
        )
    );
    // An allow covers the path anyway.
    let text = explain("--from crate::pending --to crate::free::f");
    let outgoing = section(&text, "outgoing: ALLOW");
    assert_eq!(
        outgoing.last().copied(),
        Some(
            "  expect: expect(crate::free::f) at src/lib.rs:33 is not needed here (unfulfilled): \
             without expect this check is ALLOW"
        )
    );
}

#[test]
fn explain_lists_deny_transitive_apart_from_the_decision() {
    let text = explain("--from crate::entities --to crate::secret::Key");
    assert!(text.starts_with("Decision: UNCONSTRAINED\n"), "{text}");
    assert!(
        text.ends_with(
            "
Apart from the direct decision, rules forbid reaching the target over any path of references:
  crate::entities
    deny_transitive(crate::secret)   src/lib.rs:38
       reason: entities stay pure
"
        ),
        "{text}"
    );
    let text = explain("--from crate::entities --to crate::free::f");
    assert!(!text.contains("Apart from"), "{text}");
}

#[test]
fn explain_json_holds_the_explanation_with_its_rules_spelled_out() {
    let text = explain("--from crate::widgets::editor --to crate::stores::Store --format json");
    let doc: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(doc["decision"], "DENY");
    assert_eq!(doc["source"], "crate::widgets::editor");
    assert_eq!(doc["item"], "crate::stores::Store");
    assert_eq!(doc["module"], "crate::stores");
    assert_eq!(doc["kind"], "struct");
    assert_eq!(doc["guessed"], false);
    assert_eq!(doc["same_module"], false);
    assert_eq!(doc["transitive"], serde_json::json!([]));
    let directions: Vec<_> = (doc["checks"].as_array().unwrap().iter())
        .map(|c| c["direction"].as_str().unwrap())
        .collect();
    assert_eq!(
        directions,
        [
            "outgoing",
            "incoming",
            "outgoing(struct)",
            "incoming(struct)"
        ]
    );
    let outgoing = &doc["checks"][0];
    assert_eq!(outgoing["verdict"]["verdict"], "denied");
    let rule = &outgoing["verdict"]["rule"];
    assert_eq!(rule["declaration"], "outgoing deny(crate::stores::Store)");
    assert_eq!(rule["owner"], "crate::widgets");
    assert_eq!(rule["reason"], "状態の変更は Request を経由する");
    assert_eq!(
        rule["location"],
        serde_json::json!({"file": "src/widgets/mod.rs", "line": 4, "column": 9})
    );
    assert!(rule["id"].is_u64());
    let layers = outgoing["layers"].as_array().unwrap();
    assert_eq!(layers[0]["owner"], "crate::widgets::editor");
    assert_eq!(layers[0]["declared"], false);
    assert_eq!(layers[1]["owner"], "crate::widgets");
    assert_eq!(layers[1]["outcome"], outgoing["verdict"]);
    assert_eq!(layers[1]["skipped"], Value::Null);
    let rules = layers[1]["rules"].as_array().unwrap();
    assert_eq!(
        rules[0]["rule"]["declaration"],
        "outgoing allow_only(crate::stores, crate::domain)"
    );
    assert_eq!(rules[0]["target"], "crate::stores");
    assert_eq!(rules[0]["effect"]["effect"], "overridden");
    assert_eq!(rules[0]["effect"]["by"], *rule);
    assert_eq!(rules[1]["effect"]["effect"], "decided");
    assert_eq!(rules[1]["target"], "crate::stores::Store");
    assert_eq!(
        doc["checks"][1]["verdict"],
        serde_json::json!({"verdict": "unconstrained"})
    );
    // Assumptions and an expect.
    let text = explain("--from crate::pending --to crate::legacy::old --as deep --format=json");
    let doc: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(doc["decision"], "ALLOW");
    assert_eq!(doc["deep"], true);
    assert_eq!(
        doc["checks"][0]["expects"][0]["declaration"],
        "outgoing expect(crate::legacy::old)"
    );
    assert_eq!(doc["checks"][0]["without_expects"]["verdict"], "denied");
}

#[test]
fn explain_exits_with_2_on_bad_arguments_and_invalid_declarations() {
    let fixture = explain_fixture();
    for (args, message) in [
        ("--from crate::widgets", "error: --to <PATH> is required"),
        ("--to crate::widgets", "error: --from <MODULE> is required"),
        (
            "--from crate::widgets --to crate::stores --as struct",
            "error: unknown classification struct for --as: expected implement, construct or deep",
        ),
        (
            "--from crate::widgets --to stores::Store",
            "error: stores::Store: expected a path starting with crate, self, super or ::",
        ),
        (
            "--from widgets --to crate::stores",
            "error: widgets: expected a path starting with crate",
        ),
        (
            "--from crate::widgets --to crate::stores --format mermaid",
            "error: unknown format mermaid",
        ),
        (
            "--from crate::widgets --to crate::stores --depth 1",
            "error: unknown option --depth",
        ),
    ] {
        let (code, stdout, stderr) = explain_in(fixture, args);
        assert_eq!((code, stdout.as_str()), (Some(2), ""), "{args}: {stderr}");
        assert!(stderr.contains(message), "{args}: {stderr}");
    }
    // A denial is an answer, not a failure.
    let (code, _, _) = explain_in(fixture, "--from crate::widgets --to crate::stores::Store");
    assert_eq!(code, Some(0));
    let (code, stdout, _) = explain_in(fixture, "--help");
    assert_eq!(code, Some(0));
    assert!(
        stdout.starts_with("cargo import-guard explain --from <MODULE> --to <PATH>"),
        "{stdout}"
    );
    assert!(
        run("--help").contains("cargo import-guard explain --from <MODULE> --to <PATH> [OPTIONS]")
    );
    // Conflicting defaults: nothing was decided, so there is nothing to explain.
    let dir = workspace(
        "explain-invalid",
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"broken\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
            ),
            (
                "src/lib.rs",
                "mod a {\n    import_guard::architecture! {\n        outgoing { default(local, allow); default(local, deny); }\n    }\n}\nmod b {}\n",
            ),
        ],
    );
    let (code, stdout, stderr) = explain_in(&dir, "--from crate::a --to crate::b");
    assert_eq!((code, stdout.as_str()), (Some(2), ""), "{stderr}");
    assert!(
        stderr.contains("import-guard: declarations are invalid; decisions are unavailable"),
        "{stderr}"
    );
    assert!(
        stderr.contains("error: ") && stderr.contains("conflicting defaults for local paths"),
        "{stderr}"
    );
}

/// Found by the adversarial review of spec 12.
#[test]
fn explain_prints_each_matching_rule_once() {
    // Both targets of the deny match; the one no allow lifts counts.
    let text = explain("--from crate::grouped --to crate::stores::Store");
    let outgoing = section(&text, "outgoing: DENY");
    assert_eq!(
        layer(&outgoing, "crate::grouped")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "deny(crate::stores, crate::stores::Store) matched, decides src/lib.rs:44",
            "=> denied by deny(crate::stores, crate::stores::Store) at src/lib.rs:44",
        ]
    );
    // One target matches and is lifted.
    let text = explain("--from crate::grouped --to crate::stores::load");
    let outgoing = section(&text, "outgoing: ALLOW");
    assert_eq!(
        layer(&outgoing, "crate::grouped")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "allow(crate::stores::load, exact(crate::stores::Future)) matched, more specific \
             src/lib.rs:45",
            "deny(crate::stores, crate::stores::Store) matched, lifted by \
             allow(crate::stores::load, exact(crate::stores::Future)) src/lib.rs:44",
            "=> allowed by allow(crate::stores::load, exact(crate::stores::Future)) at \
             src/lib.rs:45",
        ]
    );
    let text = explain("--from crate::grouped --to crate::secret::Key");
    let outgoing = section(&text, "outgoing: DENY");
    assert_eq!(
        layer(&outgoing, "crate::grouped")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "forbid(crate::secret, crate::secret::Key) matched, forbid cannot be overridden \
             src/lib.rs:48",
            "=> denied by forbid(crate::secret, crate::secret::Key) at src/lib.rs:48",
        ]
    );
    let json = explain("--from crate::grouped --to crate::secret::Key --format json");
    let doc: Value = serde_json::from_str(&json).unwrap();
    let rules = doc["checks"][0]["layers"][0]["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 1, "{rules:#?}");
    assert_eq!(rules[0]["target"], "crate::secret");
}

/// Found by the adversarial review of spec 12.
#[test]
fn explain_does_not_call_a_deny_more_specific_for_a_path_without_a_definition() {
    // No definition is both in direct(crate::legacy) and exact(crate::legacy::Future),
    // so the allow lifts nothing; neither target is narrower than the other.
    let text = explain("--from crate::grouped --to crate::legacy::Future");
    assert!(text.starts_with("Decision: DENY\n"), "{text}");
    assert!(
        text.contains("Note: no definition found for crate::legacy::Future"),
        "{text}"
    );
    let outgoing = section(&text, "outgoing: DENY");
    assert_eq!(
        layer(&outgoing, "crate::grouped")
            .iter()
            .map(|l| words(l))
            .collect::<Vec<_>>(),
        [
            "allow(exact(crate::legacy::Future)) matched, overridden by \
             deny(direct(crate::legacy)) src/lib.rs:47",
            "deny(direct(crate::legacy)) matched, not lifted by an allow src/lib.rs:46",
            "=> denied by deny(direct(crate::legacy)) at src/lib.rs:46",
        ]
    );
    assert!(!text.contains("more specific"), "{text}");
}

/// Found by the adversarial review of spec 12.
#[test]
fn explain_reads_any_identifier_and_rejects_empty_or_malformed_arguments() {
    let text = explain("--from crate::free --to crate::shapes::नमस्ते");
    assert!(
        text.contains("Target: crate::shapes::नमस्ते (fn, defined in crate::shapes)"),
        "{text}"
    );
    let fixture = explain_fixture();
    for (args, message) in [
        (
            "--from crate::free --to crate::stores --as=",
            "error: --as requires a classification: implement, construct or deep",
        ),
        (
            "--from crate::free --to ::std::super::bad",
            "error: invalid path ::std::super::bad",
        ),
        (
            "--from crate::free --to ::crate::stores",
            "error: invalid path ::crate::stores",
        ),
        (
            "--from crate::free --to crate::a-b",
            "error: invalid path crate::a-b",
        ),
    ] {
        let (code, stdout, stderr) = explain_in(fixture, args);
        assert_eq!((code, stdout.as_str()), (Some(2), ""), "{args}: {stderr}");
        assert!(stderr.contains(message), "{args}: {stderr}");
    }
}

/// Found by the adversarial review of spec 12.
#[test]
fn explain_notes_the_type_a_member_path_also_names() {
    let text = explain("--from crate::free --to crate::shapes::Shape::new");
    assert!(
        text.contains(
            "Target: crate::shapes::Shape::new (inherent, defined in crate::shapes)\n\
             Note: a path written as crate::shapes::Shape::new also names crate::shapes::Shape, \
             which check judges as a reference of its own; see explain --to crate::shapes::Shape\n"
        ),
        "{text}"
    );
    let json = explain("--from crate::free --to crate::shapes::Shape::new --format json");
    let doc: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(doc["qualifier"], "crate::shapes::Shape");
    // A definition of a module is named through the module, which is no such reference.
    for to in [
        "crate::shapes::Shape",
        "crate::shapes",
        "crate::shapes::Shape::missing",
    ] {
        let text = explain(&format!("--from crate::free --to {to}"));
        assert!(!text.contains("also names"), "{text}");
    }
}

const DIFF_BASE: &str = r#"
mod ui {
    import_guard::architecture! { outgoing { deny(crate::stores, ::web_sys); } }
    pub mod editor {}
}
mod stores { pub struct Store; }
mod net {}
mod app { import_guard::architecture! { acyclic(); } mod a {} }
"#;

const DIFF_HEAD: &str = r#"
mod ui {
    import_guard::architecture! { outgoing { deny(crate::stores); forbid(crate::net); } }
    pub mod editor {}
}
mod stores { pub struct Store; }
mod net {}
mod app { import_guard::architecture! { acyclic(depth = 1); } mod a {} }
mod extra {}
"#;

/// A throwaway package `fixture` with one source file, rebuilt from scratch.
fn diff_tree(name: &str, lib: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("diff-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    diff_write(&dir, lib);
    dir
}

fn diff_write(dir: &std::path::Path, lib: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/lib.rs"), lib).unwrap();
}

/// Run `cargo import-guard diff` in `dir`; returns the exit code, stdout and stderr.
fn diff(dir: &std::path::Path, args: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-import-guard"))
        .args(["import-guard", "diff"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

fn diff_git(dir: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {args:?}: {stderr}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn diff_reports_what_changed_against_a_base_directory() {
    let base = diff_tree("dir-base", DIFF_BASE);
    let head = diff_tree("dir-head", DIFF_HEAD);
    let base = base.to_str().unwrap();
    let (code, text, stderr) = diff(&head, &["--base-dir", base]);
    assert_eq!(code, Some(0), "{stderr}");
    println!("{text}");
    let expected = format!(
        "Compared with base directory {base}
Target: host, features: default

Loosened: 1 cause, 2 module pairs, 4 questions

src/lib.rs:3
  was: outgoing deny(crate::stores, ::web_sys)   base:src/lib.rs:3
  now: no rule
  denied -> free: 4 questions in 2 pairs
    crate::ui -> ::web_sys
    crate::ui -> ::web_sys::*
    crate::ui::editor -> ::web_sys
    crate::ui::editor -> ::web_sys::*

Tightened: 1 cause, 2 module pairs, 2 questions
  src/lib.rs:3   outgoing forbid(crate::net)   free -> forbidden: 2 questions in 2 pairs

Changed: 1
  src/lib.rs:8   acyclic() -> acyclic(depth = 1) at crate::app

Modules added: 1
  crate::extra
"
    );
    assert_eq!(text, expected);

    let (code, json, stderr) = diff(&head, &["--base-dir", base, "--format", "json"]);
    assert_eq!(code, Some(0), "{stderr}");
    let doc: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(doc["format"], 1);
    assert_eq!(doc["summary"]["loosened"]["questions"], 4);
    assert_eq!(doc["summary"]["tightened"]["pairs"], 2);
    let cause = &doc["loosened"][0];
    assert_eq!(cause["subject"], "direct");
    assert_eq!(cause["base"]["side"], "base");
    assert_eq!(
        cause["base"]["declaration"],
        "outgoing deny(crate::stores, ::web_sys)"
    );
    assert_eq!(cause["base"]["location"]["file"], "src/lib.rs");
    assert_eq!(cause["head"], Value::Null);
    assert_eq!(cause["position"]["line"], 3);
    assert_eq!(cause["changes"].as_array().unwrap().len(), 4);
    assert_eq!(cause["changes"][0]["before"], "denied");
    assert_eq!(cause["changes"][0]["after"], "free");
    assert_eq!(cause["changes"][0]["module"], Value::Null);
    assert_eq!(
        doc["tightened"][0]["head"]["declaration"],
        "outgoing forbid(crate::net)"
    );
    assert_eq!(doc["changed"][0]["owner"], "crate::app");
    assert_eq!(doc["added_modules"][0], "crate::extra");

    let (_, markdown, _) = diff(&head, &["--base-dir", base, "--format", "markdown"]);
    assert!(
        markdown.starts_with("### import-guard: constraints loosened\n"),
        "{markdown}"
    );
    assert!(
        markdown.contains(
            "| `src/lib.rs:3` | `outgoing deny(crate::stores, ::web_sys)` | no rule | 2 | 4 |"
        ),
        "{markdown}"
    );
    assert!(
        markdown.contains("  - `crate::ui -> ::web_sys`"),
        "{markdown}"
    );
    assert!(
        markdown.contains("Modules added: `crate::extra`"),
        "{markdown}"
    );

    let (_, github, _) = diff(&head, &["--base-dir", base, "--format", "github"]);
    assert!(
        github.starts_with(
            "::warning file=src/lib.rs,line=3,title=import-guard%3A constraint loosened::\
             outgoing deny(crate::stores, ::web_sys): denied -> free: 4 questions in 2 pairs, \
             such as crate::ui -> ::web_sys\n\
             ::notice file=src/lib.rs,line=8,title=import-guard%3A acyclic changed::"
        ),
        "{github}"
    );
    assert!(github.ends_with(&expected), "{github}");

    // The same tree twice.
    let (code, text, _) = diff(&head, &["--base-dir", "."]);
    assert_eq!(code, Some(0));
    assert!(text.ends_with("\n\nNo change in constraints.\n"), "{text}");
    let (_, markdown, _) = diff(&head, &["--base-dir", ".", "--format", "markdown"]);
    assert!(
        markdown.starts_with("### import-guard: no constraint loosened\n"),
        "{markdown}"
    );
}

#[test]
fn diff_exit_codes() {
    let base = diff_tree("exit-base", DIFF_BASE);
    let head = diff_tree("exit-head", DIFF_HEAD);
    let base_dir = base.to_str().unwrap();
    let head_dir = head.to_str().unwrap();
    // Both ways lose a rule: the deny group one way, the forbid the other.
    let (code, _, _) = diff(&head, &["--base-dir", base_dir, "--fail-on-loosened"]);
    assert_eq!(code, Some(3));
    let (code, text, _) = diff(&base, &["--base-dir", head_dir, "--fail-on-loosened"]);
    assert_eq!(code, Some(3), "{text}");
    assert!(
        text.contains("  forbidden -> free: 2 questions in 2 pairs\n"),
        "{text}"
    );
    // Without the flag the status says nothing.
    let (code, _, _) = diff(&head, &["--base-dir", base_dir]);
    assert_eq!(code, Some(0));
    // Only tightened: a forbid added to the same tree. The output goes to the file.
    let plain = diff_tree("exit-plain", &DIFF_HEAD.replace(" forbid(crate::net);", ""));
    let (code, text, stderr) = diff(
        &head,
        &[
            "--base-dir",
            plain.to_str().unwrap(),
            "--fail-on-loosened",
            "-o",
            "out.txt",
        ],
    );
    assert_eq!((code, text.as_str()), (Some(0), ""), "{stderr}");
    let written = std::fs::read_to_string(head.join("out.txt")).unwrap();
    assert!(
        written.contains("free -> forbidden") && !written.contains("Loosened"),
        "{written}"
    );

    for (args, message) in [
        (vec![], "--base <REV> or --base-dir <PATH> is required"),
        (
            vec!["--base", "main", "--base-dir", base_dir],
            "cannot be combined",
        ),
        (
            vec![
                "--base-dir",
                base_dir,
                "--manifest-path",
                "/nowhere/Cargo.toml",
            ],
            "--manifest-path must be relative",
        ),
        (
            vec!["--base-dir", base_dir, "--format", "html"],
            "unknown format html",
        ),
    ] {
        let (code, stdout, stderr) = diff(&head, &args);
        assert_eq!((code, stdout.as_str()), (Some(2), ""), "{args:?}: {stderr}");
        assert!(stderr.contains(message), "{args:?}: {stderr}");
    }
    let (code, _, stderr) = diff(&head, &["--base-dir", "no/such/dir"]);
    assert_eq!(code, Some(1), "{stderr}");

    // Invalid declarations on either side are not compared.
    let broken = diff_tree(
        "exit-broken",
        &DIFF_BASE.replace("acyclic();", "acyclic(); nonsense"),
    );
    let (code, stdout, stderr) = diff(&head, &["--base-dir", broken.to_str().unwrap()]);
    assert_eq!((code, stdout.as_str()), (Some(2), ""), "{stderr}");
    assert!(
        stderr.contains("the declarations of the base are invalid"),
        "{stderr}"
    );
    let (code, _, stderr) = diff(&broken, &["--base-dir", head_dir]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(
        stderr.contains("the declarations of the head are invalid"),
        "{stderr}"
    );

    // A base without the package has nothing to compare.
    let (code, stdout, stderr) = diff(&head, &["--base-dir", base_dir, "-p", "fixture"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stdout.contains("Loosened"), "{stdout}");
    let other = diff_tree("exit-other", DIFF_BASE);
    let manifest = std::fs::read_to_string(other.join("Cargo.toml")).unwrap();
    std::fs::write(
        other.join("Cargo.toml"),
        manifest.replace("fixture", "other"),
    )
    .unwrap();
    let (code, stdout, stderr) = diff(
        &head,
        &["--base-dir", other.to_str().unwrap(), "-p", "fixture"],
    );
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stdout.starts_with("Nothing to compare: "), "{stdout}");
}

#[test]
fn diff_reads_the_merge_base_from_git_and_leaves_the_repository_alone() {
    let dir = diff_tree("git", DIFF_BASE);
    diff_git(&dir, &["init", "--quiet", "--initial-branch", "main"]);
    diff_git(&dir, &["add", "."]);
    diff_git(&dir, &["commit", "--quiet", "-m", "base"]);
    diff_git(&dir, &["branch", "feature"]);
    // main moves on and tightens after the branch point.
    let tighter = DIFF_BASE.replace(
        "deny(crate::stores, ::web_sys)",
        "deny(crate::stores, ::web_sys, crate::net)",
    );
    diff_write(&dir, &tighter);
    diff_git(&dir, &["commit", "--quiet", "-am", "tighten on main"]);
    diff_git(&dir, &["checkout", "--quiet", "feature"]);

    let state = |dir: &std::path::Path| {
        (
            diff_git(dir, &["status", "--porcelain"]),
            diff_git(dir, &["worktree", "list"]),
            diff_git(dir, &["rev-parse", "HEAD"]),
        )
    };
    // Nothing changed on the branch: what main did since is no loosening here.
    let (code, text, stderr) = diff(&dir, &["--base", "main", "--fail-on-loosened"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(text.contains("(merge base of main and HEAD)"), "{text}");
    assert!(text.ends_with("\n\nNo change in constraints.\n"), "{text}");

    // An uncommitted change of the work tree is compared.
    diff_write(&dir, DIFF_HEAD);
    let before = state(&dir);
    let (code, text, stderr) = diff(&dir, &["--base", "main", "--fail-on-loosened"]);
    assert_eq!(code, Some(3), "{stderr}");
    assert!(
        text.contains("Loosened: 1 cause, 2 module pairs, 4 questions"),
        "{text}"
    );
    assert!(
        text.contains("  was: outgoing deny(crate::stores, ::web_sys)   base:src/lib.rs:3\n"),
        "{text}"
    );
    assert_eq!(state(&dir), before);

    // From a directory below the root of the repository.
    let (code, text, stderr) = diff(
        &dir.join("src"),
        &["--base", "main", "--manifest-path", "../Cargo.toml"],
    );
    assert_eq!(code, Some(0), "{stderr}");
    assert!(text.contains("Loosened: 1 cause"), "{text}");
    assert!(text.contains("\nlib.rs:3\n"), "{text}");

    let (code, stdout, stderr) = diff(&dir, &["--base", "no-such-revision"]);
    assert_eq!((code, stdout.as_str()), (Some(1), ""), "{stderr}");
    assert!(
        stderr.contains("cannot resolve the revision no-such-revision"),
        "{stderr}"
    );
    assert!(stderr.contains("--base-dir"), "{stderr}");
    assert_eq!(state(&dir), before);
}

#[test]
fn diff_caps_the_github_annotations() {
    let source = |rules: bool| {
        let mut text = String::from("mod target {}\n");
        for index in 0..12 {
            let rule = match rules {
                true => "import_guard::architecture! { outgoing { deny(crate::target); } }",
                false => "",
            };
            text.push_str(&format!("mod m{index:02} {{ {rule} }}\n"));
        }
        text
    };
    let base = diff_tree("cap-base", &source(true));
    let head = diff_tree("cap-head", &source(false));
    let (code, text, stderr) = diff(
        &head,
        &["--base-dir", base.to_str().unwrap(), "--format", "github"],
    );
    assert_eq!(code, Some(0), "{stderr}");
    let warnings: Vec<_> = text
        .lines()
        .filter(|l| l.starts_with("::warning "))
        .collect();
    assert_eq!(warnings.len(), 10, "{text}");
    // The module of each rule has no declaration left: the base line of the same file.
    assert!(
        warnings[0].starts_with("::warning file=src/lib.rs,line=2,title="),
        "{text}"
    );
    assert_eq!(
        warnings[9],
        "::warning title=import-guard%3A constraint loosened::3 causes more: 3 causes, \
         3 module pairs, 3 questions; see the log of this step"
    );
    assert!(
        text.contains("\nLoosened: 12 causes, 12 module pairs, 12 questions\n"),
        "{text}"
    );
}
