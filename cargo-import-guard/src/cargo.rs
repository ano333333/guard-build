//! Choose a crate root and its cfg the way a build script of that target would see them.
use crate::cfg;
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
    /// The directory to select in, in place of the current one: where `cargo metadata`
    /// runs and where the nearest package manifest is looked for. `diff` sets it for
    /// its base tree; no option does.
    pub dir: Option<PathBuf>,
}

impl Selection {
    /// Take one of the Cargo target options every subcommand shares: `--manifest-path`,
    /// `-p`, `--lib`, `--bin`, `--features`, `--all-features`, `--no-default-features`
    /// and `--target`. `take` gives the value of the option. False for any other flag.
    pub fn option(
        &mut self,
        flag: &str,
        take: &mut dyn FnMut() -> Result<String, String>,
    ) -> Result<bool, String> {
        match flag {
            "--manifest-path" => self.manifest_path = Some(take()?.into()),
            "-p" | "--package" => self.package = Some(take()?),
            "--lib" => self.lib = true,
            "--bin" => self.bin = Some(take()?),
            "--features" | "-F" => self.features.extend(
                take()?
                    .split([',', ' '])
                    .filter(|s| !s.is_empty())
                    .map(Into::into),
            ),
            "--all-features" => self.all_features = true,
            "--no-default-features" => self.no_default_features = true,
            "--target" => self.triple = Some(take()?),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Reject options that cannot be combined.
    pub fn validate(&self) -> Result<(), String> {
        if self.lib && self.bin.is_some() {
            return Err("--lib and --bin cannot be combined".into());
        }
        Ok(())
    }
}

pub struct CrateTarget {
    pub package: String,
    pub name: String,
    pub root: PathBuf,
    pub cfg: CfgOptions,
    /// The extern crate names paths can use, without the sysroot crates.
    pub externs: BTreeSet<String>,
    pub extern_source: ExternSource,
}

/// `cargo metadata` of the workspace packages only, or with the resolved dependency graph
/// when `resolve` is set. Resolving runs `--offline --locked` with the selected features:
/// it reads the existing Cargo.lock and downloaded sources, never the network, and fails
/// rather than update the lock file.
fn metadata(selection: &Selection, resolve: bool) -> Result<Value, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut command = Command::new(cargo);
    if let Some(dir) = &selection.dir {
        command.current_dir(dir);
    }
    command.args(["metadata", "--format-version", "1"]);
    if resolve {
        command.args(["--offline", "--locked"]);
        if selection.all_features {
            command.arg("--all-features");
        }
        if selection.no_default_features {
            command.arg("--no-default-features");
        }
        if !selection.features.is_empty() {
            command.arg("--features").arg(selection.features.join(","));
        }
    } else {
        command.arg("--no-deps");
    }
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
        None => (selection.dir.clone().map(Ok))
            .unwrap_or_else(std::env::current_dir)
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

/// Where [`CrateTarget::externs`] came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternSource {
    /// The resolved dependency graph: exact names, for the selected features.
    Resolved,
    /// The declared dependencies, when the graph cannot be resolved offline.
    Declared,
}

/// Whether a dependency entry of `cargo metadata` links into the library and binaries.
fn normal(kind: &Value) -> bool {
    kind.is_null() || kind.as_str() == Some("normal")
}

/// The extern crate names of the package's normal dependencies, from the resolved graph.
fn resolved_externs(metadata: &Value, id: &str) -> Option<BTreeSet<String>> {
    let node = metadata["resolve"]["nodes"]
        .as_array()?
        .iter()
        .find(|n| n["id"].as_str() == Some(id))?;
    Some(
        node["deps"]
            .as_array()?
            .iter()
            .filter(|d| {
                d["dep_kinds"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|k| normal(&k["kind"])))
            })
            .filter_map(|d| d["name"].as_str().map(str::to_owned))
            .collect(),
    )
}

/// The extern crate names of the declared normal dependencies: the rename, else the
/// package name with `-` as `_`. A library whose target name differs from its package
/// name is missed, and optional dependencies count whether enabled or not.
fn declared_externs(package: &Value) -> BTreeSet<String> {
    package["dependencies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| normal(&d["kind"]))
        .filter_map(|d| d["rename"].as_str().or(d["name"].as_str()))
        .map(|name| name.replace('-', "_"))
        .collect()
}

/// The extern crates of the target's compilation, and where they came from. A binary
/// also links its package's library.
fn externs(
    selection: &Selection,
    package: &Value,
    target: &Value,
) -> (BTreeSet<String>, ExternSource) {
    let id = package["id"].as_str().unwrap_or_default();
    let (mut names, source) = match metadata(selection, true)
        .ok()
        .and_then(|m| resolved_externs(&m, id))
    {
        Some(names) => (names, ExternSource::Resolved),
        None => (declared_externs(package), ExternSource::Declared),
    };
    let is_lib = |t: &Value| {
        t["kind"].as_array().is_some_and(|k| {
            k.iter()
                .any(|k| LIB_KINDS.contains(&k.as_str().unwrap_or("")))
        })
    };
    if !is_lib(target)
        && let Some(lib) = package["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| {
                is_lib(t)
                    && !t["kind"]
                        .as_array()
                        .is_some_and(|k| k.iter().any(|k| k == "proc-macro"))
            })
        && let Some(name) = lib["name"].as_str()
    {
        names.insert(name.replace('-', "_"));
    }
    (names, source)
}

pub fn resolve(selection: &Selection) -> Result<CrateTarget, String> {
    let metadata = metadata(selection, false)?;
    let package = package(&metadata, selection)?;
    let target = target(package, selection)?;
    let root = PathBuf::from(
        target["src_path"]
            .as_str()
            .ok_or("target has no src_path")?,
    );
    let mut args = vec![];
    if let Some(triple) = &selection.triple {
        args.extend(["--target".into(), triple.into()]);
    }
    let printed = cfg::print(&cfg::default_rustc(), &args)?;
    let features = features(package, selection)?;
    let specs = printed
        .lines()
        .map(str::to_owned)
        .chain(features.iter().map(|f| format!("feature=\"{f}\"")));
    let cfg = cfg::options(specs);
    let (externs, extern_source) = externs(selection, package, target);
    Ok(CrateTarget {
        package: package["name"].as_str().unwrap_or_default().to_owned(),
        name: target["name"].as_str().unwrap_or_default().to_owned(),
        root,
        cfg,
        externs,
        extern_source,
    })
}

/// Like [`resolve`], but None when the selection names nothing there: no manifest, no
/// such package or no such target. `diff` asks this of its base tree, where the crate
/// may not exist yet.
pub fn resolve_optional(selection: &Selection) -> Result<Option<CrateTarget>, String> {
    let manifest = match (&selection.manifest_path, &selection.dir) {
        (Some(path), _) => path.is_file(),
        (None, Some(dir)) => dir.ancestors().any(|d| d.join("Cargo.toml").is_file()),
        (None, None) => true,
    };
    if !manifest {
        return Ok(None);
    }
    let metadata = metadata(selection, false)?;
    let Ok(package) = package(&metadata, selection) else {
        return Ok(None);
    };
    if target(package, selection).is_err() {
        return Ok(None);
    }
    resolve(selection).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn externs_come_from_normal_dependencies() {
        let metadata = serde_json::json!({"resolve": {"nodes": [{
            "id": "app",
            "deps": [
                {"name": "alias", "dep_kinds": [{"kind": null, "target": null}]},
                {"name": "both", "dep_kinds": [{"kind": "dev"}, {"kind": null}]},
                {"name": "tester", "dep_kinds": [{"kind": "dev"}]},
                {"name": "builder", "dep_kinds": [{"kind": "build"}]}
            ]
        }]}});
        let names = resolved_externs(&metadata, "app").unwrap();
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["alias", "both"]);
        let package = serde_json::json!({"dependencies": [
            {"name": "my-dep", "rename": null, "kind": null},
            {"name": "real-name", "rename": "alias", "kind": null},
            {"name": "insta", "rename": null, "kind": "dev"}
        ]});
        let names = declared_externs(&package);
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["alias", "my_dep"]);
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
