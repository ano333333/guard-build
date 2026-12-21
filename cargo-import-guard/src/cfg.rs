//! The cfg of a compilation, read from the real rustc and converted into the analyzer's
//! [`CfgOptions`]. Shared by `graph`, which knows a target triple and features, and the
//! rustc wrapper, which knows the exact command line.
use import_guard_build::CfgOptions;
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    process::Command,
};

/// Run `rustc --print cfg` with `args`, which may contain `--target`, `--cfg`, `-C` and
/// `--sysroot` options, and return its output: one `name` or `name="value"` per line.
pub fn print(rustc: &OsStr, args: &[OsString]) -> Result<String, String> {
    let output = Command::new(rustc)
        .args(["--print", "cfg"])
        .args(args)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", rustc.to_string_lossy()))?;
    if !output.status.success() {
        return Err(format!(
            "rustc --print cfg failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The rustc of Cargo's environment: `RUSTC`, else `rustc` from PATH.
pub fn default_rustc() -> OsString {
    std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into())
}

/// Group `name` and `name="value"` specs, as `--print cfg` prints them and `--cfg` takes
/// them, into the `CARGO_CFG_*` variables a build script would see.
pub fn cargo_vars<S: AsRef<str>>(specs: impl IntoIterator<Item = S>) -> Vec<(String, String)> {
    let mut values = BTreeMap::<String, Vec<String>>::new();
    for spec in specs {
        let spec = spec.as_ref().trim();
        if spec.is_empty() {
            continue;
        }
        let (key, value) = match spec.split_once('=') {
            Some((k, v)) => (k.trim(), v.trim().trim_matches('"')),
            None => (spec, ""),
        };
        let entry = values.entry(key.to_owned()).or_default();
        if !value.is_empty() && !entry.iter().any(|v| v == value) {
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

/// The analyzer's configuration for these specs.
pub fn options<S: AsRef<str>>(specs: impl IntoIterator<Item = S>) -> CfgOptions {
    import_guard_build::cargo_cfg(cargo_vars(specs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfg_lines_become_cargo_variables() {
        let vars = cargo_vars(
            "debug_assertions\ntarget_os=\"linux\"\ntarget_feature=\"sse\"\ntarget_feature=\"sse2\"\n"
                .lines(),
        );
        assert!(vars.contains(&("CARGO_CFG_DEBUG_ASSERTIONS".into(), String::new())));
        assert!(vars.contains(&("CARGO_CFG_TARGET_OS".into(), "linux".into())));
        assert!(vars.contains(&("CARGO_CFG_TARGET_FEATURE".into(), "sse,sse2".into())));
    }

    #[test]
    fn command_line_cfgs_merge_with_printed_ones() {
        let vars = cargo_vars(["feature=\"a\"", "feature=\"b\"", "feature=\"a\"", "docsrs"]);
        assert_eq!(
            vars,
            [
                ("CARGO_CFG_DOCSRS".to_owned(), String::new()),
                ("CARGO_CFG_FEATURE".to_owned(), "a,b".to_owned()),
            ]
        );
    }
}
