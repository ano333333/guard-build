//! `cargo import-guard check`: run `cargo check` with this binary as the workspace rustc
//! wrapper, so every workspace member is analysed with the exact inputs of its build.
use crate::wrapper::{MARKER, STRICT};
use std::{
    ffi::OsString,
    process::{Command, ExitCode},
};

pub const HELP: &str = "\
cargo import-guard check [OPTIONS] [--] [CARGO CHECK ARGS...]

Run `cargo check` and check the architecture! rules of every workspace member's
library and binaries with the cfg, features and extern crates of that build.
Violations fail the build like compiler errors; warnings are cached and replayed
by Cargo like compiler warnings.

Options:
  --strict        Treat import-guard warnings as errors
  -h, --help      Print this help

Every other argument is passed to `cargo check`, for example --manifest-path,
-p/--package, --workspace, --features, --all-features, --no-default-features,
--target, --release, --profile, --offline, --locked, --frozen, --message-format.
Set IMPORT_GUARD_TIMINGS=1 to print the time spent on each analysed crate.
";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub strict: bool,
    /// Arguments for `cargo check`.
    pub cargo: Vec<String>,
}

/// Parse the arguments after `check`.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--strict" => options.strict = true,
            "-h" | "--help" => return Err(HELP.to_owned()),
            "--" => {
                options.cargo.extend(args.by_ref());
            }
            _ => options.cargo.push(arg),
        }
    }
    Ok(options)
}

/// A value that changes whenever this binary does, so Cargo re-runs analysed crates
/// after an upgrade.
fn identity(exe: &std::path::Path) -> String {
    let stamp = std::fs::metadata(exe)
        .ok()
        .and_then(|m| {
            let modified = m.modified().ok()?;
            let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
            Some(format!(
                "{}.{}-{}",
                since.as_secs(),
                since.subsec_nanos(),
                m.len()
            ))
        })
        .unwrap_or_default();
    format!("{} {stamp}", env!("CARGO_PKG_VERSION"))
}

pub fn run(options: Options) -> ExitCode {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            eprintln!("error: cannot locate cargo-import-guard: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(previous) = std::env::var_os("RUSTC_WORKSPACE_WRAPPER")
        && previous != exe.as_os_str()
        && !previous.is_empty()
    {
        eprintln!(
            "warning: import-guard: replacing RUSTC_WORKSPACE_WRAPPER={}",
            previous.to_string_lossy()
        );
    }
    let cargo: OsString = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(&cargo)
        .arg("check")
        .args(&options.cargo)
        .env("RUSTC_WORKSPACE_WRAPPER", &exe)
        .env(MARKER, identity(&exe))
        .env(STRICT, if options.strict { "1" } else { "0" })
        .status();
    match status {
        Ok(status) => match status.code() {
            Some(code) => ExitCode::from(code.clamp(0, 255) as u8),
            None => ExitCode::FAILURE,
        },
        Err(error) => {
            eprintln!("error: cannot run {}: {error}", cargo.to_string_lossy());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(Into::into).collect()
    }

    #[test]
    fn own_flags_are_taken_and_the_rest_forwarded() {
        let o = parse(args("-p app --strict --features a,b -- --strict --release")).unwrap();
        assert!(o.strict);
        assert_eq!(o.cargo, args("-p app --features a,b --strict --release"));
        assert!(parse(args("--help")).is_err());
    }
}
