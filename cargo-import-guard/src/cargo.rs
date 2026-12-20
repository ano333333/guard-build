//! Choose a crate root and its cfg the way a build script of that target would see them.
use import_guard_build::CfgOptions;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub manifest_path: Option<PathBuf>,
    pub package: Option<String>,
    pub lib: bool,
    pub bin: Option<String>,
    pub features: Vec<String>,
    pub all_features: bool,
    pub no_default_features: bool,
    pub triple: Option<String>,
}

pub struct CrateTarget {
    pub package: String,
    pub name: String,
    pub root: PathBuf,
    pub cfg: CfgOptions,
}

fn metadata(selection: &Selection) -> Result<Value, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut command = Command::new(cargo);
    command.args(["metadata", "--format-version", "1", "--no-deps"]);
    if let Some(path) = &selection.manifest_path {
        command.arg("--manifest-path").arg(path);
    }
    let output = command
        .output()
        .map_err(|e| format!("cannot run cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    serde_json::from_slice(&output.stdout).map_err(|e| format!("invalid cargo metadata: {e}"))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn package<'a>(metadata: &'a Value, selection: &Selection) -> Result<&'a Value, String> {
    let packages = metadata["packages"]
        .as_array()
        .ok_or("cargo metadata has no packages")?;
    let names = || {
        packages
            .iter()
            .filter_map(|p| p["name"].as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if let Some(name) = &selection.package {
        return packages
            .iter()
            .find(|p| p["name"].as_str() == Some(name))
            .ok_or_else(|| format!("package {name} not found; available: {}", names()));
    }
    let manifest_of = |p: &Value| p["manifest_path"].as_str().map(PathBuf::from);
    // Like cargo: an explicit manifest, else the nearest package manifest above the cwd.
    let manifests: Vec<PathBuf> = match &selection.manifest_path {
        Some(path) => vec![path.clone()],
        None => std::env::current_dir()
            .map_err(|e| e.to_string())?
            .ancestors()
            .map(|dir| dir.join("Cargo.toml"))
            .collect(),
    };
    for manifest in manifests {
        if let Some(p) = packages
            .iter()
            .find(|p| manifest_of(p).is_some_and(|m| same_file(&m, &manifest)))
        {
            return Ok(p);
        }
    }
    match packages.as_slice() {
        [only] => Ok(only),
        _ => Err(format!(
            "several packages in the workspace; choose one with -p: {}",
            names()
        )),
    }
}

const LIB_KINDS: [&str; 6] = ["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"];

fn target<'a>(package: &'a Value, selection: &Selection) -> Result<&'a Value, String> {
    let targets = package["targets"]
        .as_array()
        .ok_or("package has no targets")?;
    let has = |t: &Value, wanted: &[&str]| {
        t["kind"].as_array().is_some_and(|kinds| {
            kinds
                .iter()
                .any(|k| wanted.contains(&k.as_str().unwrap_or("")))
        })
    };
    let libs: Vec<_> = targets.iter().filter(|t| has(t, &LIB_KINDS)).collect();
    let bins: Vec<_> = targets.iter().filter(|t| has(t, &["bin"])).collect();
    let bin_names = || {
        bins.iter()
            .filter_map(|t| t["name"].as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if let Some(name) = &selection.bin {
        return bins
            .iter()
            .find(|t| t["name"].as_str() == Some(name))
            .copied()
            .ok_or_else(|| format!("binary {name} not found; available: {}", bin_names()));
    }
    if selection.lib || !libs.is_empty() {
        return libs
            .first()
            .copied()
            .ok_or_else(|| "package has no library target".into());
    }
    match bins.as_slice() {
        [only] => Ok(only),
        [] => Err("package has no library or binary target".into()),
        _ => Err(format!(
            "several binaries; choose one with --bin: {}",
            bin_names()
        )),
    }
}

/// Resolve features within the package, as Cargo passes them in CARGO_CFG_FEATURE.
/// Dependency features (`dep/feature`, `dep:name`) do not enable local features.
fn features(package: &Value, selection: &Selection) -> Result<BTreeSet<String>, String> {
    let table: BTreeMap<String, Vec<String>> = package["features"]
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| {
                    let values = v
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|s| s.as_str().map(String::from))
                        .collect();
                    (k.clone(), values)
                })
                .collect()
        })
        .unwrap_or_default();
    let name = package["name"].as_str().unwrap_or_default();
    let mut pending: Vec<String> = vec![];
    if selection.all_features {
        pending.extend(table.keys().cloned());
    }
    if !selection.no_default_features && table.contains_key("default") {
        pending.push("default".into());
    }
    for feature in &selection.features {
        let feature = feature
            .strip_prefix(&format!("{name}/"))
            .unwrap_or(feature)
            .to_owned();
        if !table.contains_key(&feature) {
            return Err(format!("package {name} has no feature {feature}"));
        }
        pending.push(feature);
    }
    let mut enabled = BTreeSet::new();
    while let Some(feature) = pending.pop() {
        if let Some(values) = table.get(&feature)
            && enabled.insert(feature)
        {
            pending.extend(values.iter().filter(|v| table.contains_key(*v)).cloned());
        }
    }
    Ok(enabled)
}

/// Read `rustc --print cfg`, the source of most CARGO_CFG_* variables.
fn rustc_cfg(triple: Option<&str>) -> Result<Vec<(String, String)>, String> {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let mut command = Command::new(rustc);
    command.args(["--print", "cfg"]);
    if let Some(triple) = triple {
        command.args(["--target", triple]);
    }
    let output = command
        .output()
        .map_err(|e| format!("cannot run rustc: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "rustc --print cfg failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(parse_cfg(&String::from_utf8_lossy(&output.stdout)))
}

pub fn parse_cfg(text: &str) -> Vec<(String, String)> {
    let mut values = BTreeMap::<String, Vec<String>>::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (key, value) = match line.split_once('=') {
            Some((k, v)) => (k, v.trim_matches('"')),
            None => (line, ""),
        };
        let entry = values.entry(key.to_owned()).or_default();
        if !value.is_empty() {
            entry.push(value.to_owned());
        }
    }
    values
        .into_iter()
        .map(|(key, vals)| {
            (
                format!("CARGO_CFG_{}", key.to_ascii_uppercase()),
                vals.join(","),
            )
        })
        .collect()
}

pub fn resolve(selection: &Selection) -> Result<CrateTarget, String> {
    let metadata = metadata(selection)?;
    let package = package(&metadata, selection)?;
    let target = target(package, selection)?;
    let root = PathBuf::from(
        target["src_path"]
            .as_str()
            .ok_or("target has no src_path")?,
    );
    let mut vars = rustc_cfg(selection.triple.as_deref())?;
    let features = features(package, selection)?;
    if !features.is_empty() {
        vars.push((
            "CARGO_CFG_FEATURE".into(),
            features.into_iter().collect::<Vec<_>>().join(","),
        ));
    }
    Ok(CrateTarget {
        package: package["name"].as_str().unwrap_or_default().to_owned(),
        name: target["name"].as_str().unwrap_or_default().to_owned(),
        root,
        cfg: import_guard_build::cargo_cfg(vars),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfg_lines_become_cargo_variables() {
        let vars = parse_cfg(
            "debug_assertions\ntarget_os=\"linux\"\ntarget_feature=\"sse\"\ntarget_feature=\"sse2\"\n",
        );
        assert!(vars.contains(&("CARGO_CFG_DEBUG_ASSERTIONS".into(), String::new())));
        assert!(vars.contains(&("CARGO_CFG_TARGET_OS".into(), "linux".into())));
        assert!(vars.contains(&("CARGO_CFG_TARGET_FEATURE".into(), "sse,sse2".into())));
    }

    #[test]
    fn features_follow_local_implications_only() {
        let package = serde_json::json!({
            "name": "demo",
            "features": {
                "default": ["a"],
                "a": ["b", "dep:x", "x/y"],
                "b": [],
                "c": ["b"],
                "x": ["dep:x"]
            }
        });
        let mut selection = Selection::default();
        let enabled = features(&package, &selection).unwrap();
        assert_eq!(
            enabled.into_iter().collect::<Vec<_>>(),
            ["a", "b", "default"]
        );
        selection.no_default_features = true;
        selection.features = vec!["demo/c".into()];
        let enabled = features(&package, &selection).unwrap();
        assert_eq!(enabled.into_iter().collect::<Vec<_>>(), ["b", "c"]);
        selection.features = vec!["missing".into()];
        assert!(features(&package, &selection).is_err());
    }
}
