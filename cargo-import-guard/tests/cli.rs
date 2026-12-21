//! Run the real binary against a throwaway Cargo package.
use serde_json::Value;
use std::{path::PathBuf, process::Command, sync::OnceLock};

const LIB: &str = r#"
import_guard::architecture! {
    for(entities) { outgoing { deny_transitive(crate::clients); } }
    for(nothing) { outgoing { deny(::std); } }
}
mod domain {
    import_guard::architecture! {
        incoming(impl) { allow_only(crate::service); }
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
        "incoming(impl) allow_only",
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
    let deny_only = json("--deny-only");
    assert!(edge(&deny_only, "crate::service", "::unused", "allow").is_none());
    let kinds = run("--kind trait");
    assert!(kinds.contains("incoming(trait) deny") && !kinds.contains("incoming(impl)"));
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
    // `use Repo` violates incoming(trait), `User::new()` violates incoming(impl).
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
    // The only violations are trait, impl and an external fs path: none is a fn reference.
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
